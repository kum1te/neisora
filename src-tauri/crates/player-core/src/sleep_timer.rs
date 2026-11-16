//! Playback timers run natively, including when the webview is hidden or throttled.
use serde::{Deserialize, Serialize};
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, Mutex, Notify};
#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    Off {},
    Track {},
    Minutes { minutes: u32 },
}
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub mode: String,
    pub deadline_ms: Option<u64>,
}
struct Data {
    snapshot: Snapshot,
    revision: u64,
    hold: bool,
}
pub struct SleepTimer {
    data: Mutex<Data>,
    changed: Notify,
    expiration_tx: mpsc::UnboundedSender<()>,
    expiration_rx: std::sync::Mutex<Option<mpsc::UnboundedReceiver<()>>>,
}
impl Default for SleepTimer {
    fn default() -> Self {
        let (expiration_tx, expiration_rx) = mpsc::unbounded_channel();
        Self {
            data: Mutex::new(Data {
                snapshot: Snapshot {
                    mode: "off".into(),
                    deadline_ms: None,
                },
                revision: 0,
                hold: false,
            }),
            changed: Notify::new(),
            expiration_tx,
            expiration_rx: std::sync::Mutex::new(Some(expiration_rx)),
        }
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn plan(request: Request, time: u64) -> Result<Snapshot, String> {
    match request {
        Request::Off {} => Ok(Snapshot {
            mode: "off".into(),
            deadline_ms: None,
        }),
        Request::Track {} => Ok(Snapshot {
            mode: "track".into(),
            deadline_ms: None,
        }),
        Request::Minutes { minutes } if (1..=1440).contains(&minutes) => Ok(Snapshot {
            mode: "minutes".into(),
            deadline_ms: Some(time + u64::from(minutes) * 60_000),
        }),
        _ => Err("Таймер: от 1 до 1440 минут".into()),
    }
}
impl SleepTimer {
    pub async fn snapshot(&self) -> Snapshot {
        self.data.lock().await.snapshot.clone()
    }
    pub async fn set(&self, request: Request) -> Result<Snapshot, String> {
        let snapshot = plan(request, now())?;
        {
            let mut data = self.data.lock().await;
            data.revision = data.revision.wrapping_add(1);
            data.snapshot = snapshot.clone();
        }
        self.changed.notify_one();
        Ok(snapshot)
    }
    /// EOF suppression happens before the frontend can apply repeat or radio Next.
    pub async fn on_track_end(&self) -> bool {
        let mut data = self.data.lock().await;
        if data.hold {
            return true;
        }
        if data.snapshot.mode != "track"
            && data.snapshot.deadline_ms.is_none_or(|time| time > now())
        {
            return false;
        }
        data.hold = true;
        data.snapshot = Snapshot {
            mode: "off".into(),
            deadline_ms: None,
        };
        data.revision = data.revision.wrapping_add(1);
        drop(data);
        self.changed.notify_one();
        let _ = self.expiration_tx.send(());
        true
    }
    pub async fn allow_play(&self, automatic: bool) -> bool {
        let mut data = self.data.lock().await;
        if automatic && data.hold {
            return false;
        }
        data.hold = false;
        true
    }
    /// Reserve a playback generation while checking the expiration gate atomically.
    pub async fn begin_play(
        &self,
        automatic: bool,
        generation: &std::sync::atomic::AtomicU64,
    ) -> Option<u64> {
        let mut data = self.data.lock().await;
        if automatic && data.hold {
            return None;
        }
        data.hold = false;
        Some(generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1)
    }
    pub fn take_expiration_receiver(&self) -> Option<mpsc::UnboundedReceiver<()>> {
        self.expiration_rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }
    pub fn start(self: &Arc<Self>) {
        let timer = self.clone();
        tokio::spawn(async move {
            loop {
                let changed = timer.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                let (deadline, revision) = {
                    let data = timer.data.lock().await;
                    (data.snapshot.deadline_ms, data.revision)
                };
                let Some(deadline) = deadline else {
                    changed.await;
                    continue;
                };
                tokio::select! {_=tokio::time::sleep(Duration::from_millis(deadline.saturating_sub(now()).min(1000)))=>{},_=changed=>continue}
                let mut data = timer.data.lock().await;
                if data.revision != revision
                    || data.snapshot.deadline_ms.is_none_or(|time| time > now())
                {
                    continue;
                }
                data.hold = true;
                data.snapshot = Snapshot {
                    mode: "off".into(),
                    deadline_ms: None,
                };
                data.revision = data.revision.wrapping_add(1);
                drop(data);
                let _ = timer.expiration_tx.send(());
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn expiration_gate_blocks_automatic_replay_until_manual_play() {
        let timer = SleepTimer::default();
        {
            let mut data = timer.data.lock().await;
            data.hold = true;
        }
        let generation = std::sync::atomic::AtomicU64::new(4);
        assert!(timer.begin_play(true, &generation).await.is_none());
        assert_eq!(generation.load(std::sync::atomic::Ordering::SeqCst), 4);
        assert!(!timer.allow_play(true).await);
        assert!(timer.allow_play(false).await);
        assert!(timer.allow_play(true).await);
        assert_eq!(timer.snapshot().await.mode, "off");
    }
    #[tokio::test]
    async fn track_expiration_signals_the_player_and_blocks_automatic_advance() {
        let timer = SleepTimer::default();
        timer.set(Request::Track {}).await.unwrap();
        let mut expired = timer.take_expiration_receiver().unwrap();

        assert!(timer.on_track_end().await);
        assert!(expired.recv().await.is_some());
        assert_eq!(timer.snapshot().await.mode, "off");
        assert!(!timer.allow_play(true).await);
        assert!(timer.allow_play(false).await);
    }
    #[tokio::test]
    async fn deadline_expiration_is_reported_to_the_player_owner() {
        let timer = Arc::new(SleepTimer::default());
        timer.set(Request::Minutes { minutes: 1 }).await.unwrap();
        {
            let mut data = timer.data.lock().await;
            data.snapshot.deadline_ms = Some(now().saturating_sub(1));
            data.revision = data.revision.wrapping_add(1);
        }
        let mut expired = timer.take_expiration_receiver().unwrap();
        timer.start();

        tokio::time::timeout(Duration::from_secs(1), expired.recv())
            .await
            .expect("timer should expire promptly")
            .expect("expiration receiver should stay open");
        assert_eq!(timer.snapshot().await.mode, "off");
    }
    #[test]
    fn validates_and_calculates_deadlines() {
        assert!(plan(Request::Minutes { minutes: 0 }, 0).is_err());
        assert!(plan(Request::Minutes { minutes: 1441 }, 0).is_err());
        assert_eq!(
            plan(Request::Minutes { minutes: 15 }, 1000)
                .unwrap()
                .deadline_ms,
            Some(901000)
        );
        assert!(plan(Request::Track {}, 0).unwrap().deadline_ms.is_none());
        for raw in [
            r#"{"mode":"run"}"#,
            r#"{"mode":"off","minutes":3}"#,
            r#"{"mode":"minutes","minutes":-1}"#,
        ] {
            assert!(serde_json::from_str::<Request>(raw).is_err());
        }
    }
}
