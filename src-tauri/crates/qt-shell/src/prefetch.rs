//! Warm only the immediate remote successor through the existing native resolver.
//! Keep a promoted request alive so Play joins its flight rather than restarting it.
use super::*;
use neisora_player::queue_owner::QueueSnapshot;

#[derive(Clone, PartialEq, Eq)]
struct Target {
    account: u64,
    playback: u64,
    id: String,
}

#[derive(Default)]
pub(super) struct Slot {
    work: Option<(Target, tokio::task::JoinHandle<()>)>,
}
impl Slot {
    fn update(
        &mut self,
        account: u64,
        current: Option<&str>,
        next: Option<Target>,
        start: impl FnOnce(&Target) -> tokio::task::JoinHandle<()>,
    ) {
        if self.work.as_ref().is_some_and(|(key, _)| {
            next.as_ref() == Some(key)
                || (next.is_none() && key.account == account && current == Some(key.id.as_str()))
        }) {
            return;
        }
        if let Some((_, task)) = self.work.take() {
            task.abort();
        }
        if let Some(key) = next {
            let task = start(&key);
            self.work = Some((key, task));
        }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        if let Some((_, task)) = self.work.take() {
            task.abort();
        }
    }
}
impl Backend {
    pub(super) fn warm_next(self: &Arc<Self>, snapshot: &QueueSnapshot<Arc<Queue>>) {
        let account = self.api.session_generation();
        let player_generation = self.player.generation();
        let current = snapshot
            .queue
            .as_ref()
            .and_then(|q| q.items.get(snapshot.index));
        let next = snapshot
            .queue
            .as_ref()
            .filter(|_| snapshot.player_generation == Some(player_generation))
            .and_then(|q| q.items.get(snapshot.index + 1))
            .filter(|item| item.source.as_deref() != Some("local") && !self.blocked(item))
            .map(|item| Target {
                account,
                playback: snapshot.playback_generation,
                id: item.id.clone(),
            });
        let player = self.player.clone();
        let api = self.api.clone();
        self.prefetch.lock().unwrap().update(
            account,
            current.map(|i| i.id.as_str()),
            next,
            |key| {
                let key = key.clone();
                self.runtime.spawn(async move {
                    if api.session_generation() == key.account
                        && player.generation() == player_generation
                    {
                        // A speculative failure must not change playback or surface
                        // an error for a track the user has not selected.
                        let _ = player.prefetch_audio(&key.id).await;
                    }
                })
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;
    struct Cancelled(Option<oneshot::Sender<()>>);
    impl Drop for Cancelled {
        fn drop(&mut self) {
            if let Some(tx) = self.0.take() {
                let _ = tx.send(());
            }
        }
    }
    fn work() -> (
        tokio::task::JoinHandle<()>,
        oneshot::Receiver<()>,
        oneshot::Receiver<()>,
    ) {
        let (started, ready) = oneshot::channel();
        let (cancelled, stopped) = oneshot::channel();
        let task = tokio::spawn(async move {
            let _guard = Cancelled(Some(cancelled));
            let _ = started.send(());
            std::future::pending::<()>().await;
        });
        (task, ready, stopped)
    }
    fn key(account: u64, id: &str) -> Target {
        Target {
            account,
            playback: 1,
            id: id.into(),
        }
    }
    #[tokio::test]
    async fn deduplicates_promotes_and_cancels_obsolete_prefetches() {
        let mut slot = Slot::default();
        let (a, ready, stopped_a) = work();
        slot.update(1, Some("current"), Some(key(1, "a")), |_| a);
        ready.await.unwrap();
        slot.update(1, Some("current"), Some(key(1, "a")), |_| {
            panic!("duplicate extraction")
        });
        slot.update(1, Some("a"), None, |_| {
            panic!("promotion restarted extraction")
        });
        assert!(!slot.work.as_ref().unwrap().1.is_finished());
        let (b, ready, stopped_b) = work();
        slot.update(1, Some("a"), Some(key(1, "b")), |_| b);
        ready.await.unwrap();
        stopped_a.await.unwrap();
        slot.update(1, Some("local"), None, |_| {
            panic!("local file was prefetched")
        });
        stopped_b.await.unwrap();
        let (c, ready, stopped_c) = work();
        slot.update(1, Some("local"), Some(key(1, "c")), |_| c);
        ready.await.unwrap();
        slot.update(2, Some("c"), None, |_| {
            panic!("account reset started extraction")
        });
        stopped_c.await.unwrap();
    }
}
