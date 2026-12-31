//! Typed diagnostics: never retain network error strings, invitations or names.
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    error::Error,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;

pub const CAPACITY: usize = 768;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    HostRequested,
    JoinRequested,
    CommandRejected,
    Settings,
    Invitation,
    Bind,
    Relay,
    RelayReady,
    InviteReady,
    Accept,
    Connect,
    Frame,
    Stream,
    Hello,
    Welcome,
    FirstState,
    Route,
    Retry,
    Synchronize,
    Worker,
    LocalQueue,
    LocalStop,
    Restore,
    Suspend,
    Leave,
    Closed,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Started,
    Ready,
    Failed,
    Waiting,
    Cancelled,
    Changed,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    Timeout,
    Dns,
    Tls,
    TlsExpired,
    TlsUntrusted,
    Permission,
    Refused,
    NoRoute,
    AddressInUse,
    NoAddress,
    SelfConnect,
    FrameSize,
    Io,
    Connection,
    Closed,
    RelayAuth,
    RelayProtocol,
    NoRelay,
    InvitePrefix,
    InviteSize,
    InviteEncoding,
    InviteSchema,
    InviteVersion,
    InviteToken,
    InviteAddress,
    Version,
    Authentication,
    RoomFull,
    Removed,
    Protocol,
    WorkerStopped,
    InvalidCommand,
    InvalidSettings,
    Cancelled,
    Unknown,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Detail {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<Fault>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_count: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected_relays: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct_addresses: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_slot: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<u64>,
}
impl Detail {
    pub fn fault(fault: Fault) -> Self {
        Self {
            fault: Some(fault),
            ..Self::default()
        }
    }
    pub fn error(error: &(dyn Error + 'static)) -> Self {
        let mut detail = Self::fault(Fault::Unknown);
        let mut next = Some(error);
        for _ in 0..12 {
            let Some(error) = next else { break };
            if let Some(io) = error.downcast_ref::<std::io::Error>() {
                detail.os_code = io.raw_os_error();
                detail.fault = Some(match io.kind() {
                    std::io::ErrorKind::PermissionDenied => Fault::Permission,
                    std::io::ErrorKind::TimedOut => Fault::Timeout,
                    std::io::ErrorKind::ConnectionRefused => Fault::Refused,
                    std::io::ErrorKind::AddrInUse => Fault::AddressInUse,
                    std::io::ErrorKind::NotConnected
                    | std::io::ErrorKind::UnexpectedEof
                    | std::io::ErrorKind::BrokenPipe => Fault::Closed,
                    _ => Fault::Io,
                });
            }
            // Inspect library-private chains solely to select a closed enum.
            // No substring, formatted message, URL or dynamic type is exported.
            let text = error.to_string().to_ascii_lowercase();
            let class = if text.contains("unknownissuer") || text.contains("unknown issuer") {
                Some(Fault::TlsUntrusted)
            } else if text.contains("expired") && text.contains("cert") {
                Some(Fault::TlsExpired)
            } else if text.contains("dns")
                || text.contains("name resolution")
                || text.contains("resolve host")
            {
                Some(Fault::Dns)
            } else if text.contains("certificate") || text.contains("tls") {
                Some(Fault::Tls)
            } else if text.contains("timed out") || text.contains("timeout") {
                Some(Fault::Timeout)
            } else if text.contains("no route") || text.contains("unreachable") {
                Some(Fault::NoRoute)
            } else if text.contains("connection refused") {
                Some(Fault::Refused)
            } else if text.contains("no addressing information") {
                Some(Fault::NoAddress)
            } else if text.contains("to ourself") {
                Some(Fault::SelfConnect)
            } else {
                None
            };
            if let Some(class) = class {
                detail.fault = Some(class);
            }
            if let Some(fault) = detail.fault {
                if detail.causes.last() != Some(&fault) && detail.causes.len() < 8 {
                    detail.causes.push(fault);
                }
            }
            next = error.source();
        }
        detail
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub sequence: u64,
    pub session: u64,
    pub timestamp_ms: u64,
    pub elapsed_ms: u64,
    pub stage: Stage,
    pub outcome: Outcome,
    pub detail: Detail,
}
struct Inner {
    start: Instant,
    timestamp: u64,
    sequence: AtomicU64,
    sessions: AtomicU64,
    entries: Mutex<VecDeque<Event>>,
    changed: watch::Sender<u64>,
}
#[derive(Clone)]
pub struct Trace {
    inner: Arc<Inner>,
    session: u64,
}
impl Default for Trace {
    fn default() -> Self {
        Self {
            session: 0,
            inner: Arc::new(Inner {
                start: Instant::now(),
                timestamp: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
                sequence: AtomicU64::new(0),
                sessions: AtomicU64::new(0),
                entries: Mutex::default(),
                changed: watch::channel(0).0,
            }),
        }
    }
}
impl Trace {
    pub fn session(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            session: self.inner.sessions.fetch_add(1, Ordering::Relaxed) + 1,
        }
    }
    pub fn record(&self, stage: Stage, outcome: Outcome, detail: Detail) {
        let mut entries = self.inner.entries.lock().unwrap_or_else(|e| e.into_inner());
        let sequence = self.inner.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let elapsed_ms = self.inner.start.elapsed().as_millis() as u64;
        if entries.len() == CAPACITY {
            entries.pop_front();
        }
        entries.push_back(Event {
            sequence,
            session: self.session,
            timestamp_ms: self.inner.timestamp.saturating_add(elapsed_ms),
            elapsed_ms,
            stage,
            outcome,
            detail,
        });
        drop(entries);
        self.inner.changed.send_replace(sequence);
    }
    pub fn event(&self, stage: Stage, outcome: Outcome) {
        self.record(stage, outcome, Detail::default())
    }
    pub fn fail(&self, stage: Stage, fault: Fault) {
        self.record(stage, Outcome::Failed, Detail::fault(fault))
    }
    pub fn error(&self, stage: Stage, error: &(dyn Error + 'static)) {
        self.record(stage, Outcome::Failed, Detail::error(error))
    }
    pub fn recent_failure(&self) -> Option<Detail> {
        let elapsed = self.inner.start.elapsed().as_millis() as u64;
        self.inner
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .rev()
            .find(|e| {
                e.session == self.session
                    && e.outcome == Outcome::Failed
                    && elapsed.saturating_sub(e.elapsed_ms) <= 1000
            })
            .map(|e| e.detail.clone())
    }
    pub fn snapshot(&self) -> Vec<Event> {
        self.inner
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.inner.changed.subscribe()
    }
    pub fn clear(&self) {
        self.inner
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.inner.changed.send_modify(|n| *n = n.wrapping_add(1));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_structured_trace_never_exports_error_contents() {
        let trace = Trace::default().session();
        let secret = "neisora://listen/private https://host/?cookie=secret";
        trace.error(
            Stage::Connect,
            &std::io::Error::new(std::io::ErrorKind::ConnectionRefused, secret),
        );
        let text = serde_json::to_string(&trace.snapshot()).unwrap();
        assert!(!text.contains("secret") && !text.contains("https:") && !text.contains("neisora:"));
        assert_eq!(trace.snapshot()[0].detail.fault, Some(Fault::Refused));
        for _ in 0..CAPACITY + 10 {
            trace.event(Stage::Retry, Outcome::Started);
        }
        assert_eq!(trace.snapshot().len(), CAPACITY);
        trace.clear();
        assert!(trace.snapshot().is_empty());
    }
}
