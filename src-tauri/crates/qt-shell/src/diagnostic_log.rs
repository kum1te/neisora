//! A bounded, private JSONL journal. Imported history is deserialized into the
//! same closed schemas as current events; arbitrary log text is never exported.
use super::*;
use neisora_core::diagnostics::Event as PlayerEventRecord;
use neisora_multilistening::trace::Event as MultiEvent;
#[cfg(test)]
use neisora_multilistening::trace::Trace;
use serde::{Deserialize, Serialize};
use std::io::Read;

const LIMIT: usize = 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Platform {
    Windows,
    Linux,
    Macos,
    Other,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Architecture {
    X86_64,
    Aarch64,
    Other,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "subsystem", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Line {
    Application {
        schema: u8,
        version: String,
        run: u64,
        production: bool,
        platform: Platform,
        architecture: Architecture,
    },
    Player {
        event: PlayerEventRecord,
    },
    MultiListening {
        event: MultiEvent,
    },
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn encode(lines: &[Line]) -> Result<Vec<u8>, ()> {
    let mut bytes = Vec::new();
    for line in lines {
        serde_json::to_writer(&mut bytes, line).map_err(|_| ())?;
        bytes.push(b'\n');
        if bytes.len() > LIMIT {
            return Err(());
        }
    }
    Ok(bytes)
}
fn load(path: &std::path::Path) -> Vec<Line> {
    let mut bytes = Vec::new();
    let Ok(file) = std::fs::File::open(path) else {
        return vec![];
    };
    if file.take(LIMIT as u64 + 1).read_to_end(&mut bytes).is_err() || bytes.len() > LIMIT {
        return vec![];
    }
    let mut lines = vec![];
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            return vec![];
        };
        if let Line::Application {
            schema, version, ..
        } = &line
        {
            if *schema != 1
                || version.len() > 128
                || !version
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c))
            {
                return vec![];
            }
        }
        lines.push(line);
        if lines.len() > 1100 {
            return vec![];
        }
    }
    lines
}
pub(super) struct Logs {
    directory: PathBuf,
    previous: Mutex<Vec<Line>>,
    write: Mutex<()>,
    run: u64,
    production: bool,
    saved: AtomicBool,
}
impl Logs {
    pub fn new(directory: &std::path::Path, production: bool) -> Self {
        let directory = directory.join("logs");
        let previous = load(&directory.join("diagnostics-current.jsonl"));
        let previous = if previous.is_empty() {
            load(&directory.join("diagnostics-previous.jsonl"))
        } else {
            previous
        };
        if std::fs::create_dir_all(&directory).is_ok() {
            if let Ok(bytes) = encode(&previous) {
                if !previous.is_empty() {
                    let _ = neisora_core::api::private_write(
                        &directory.join("diagnostics-previous.jsonl"),
                        &bytes,
                    );
                }
            }
        }
        Self {
            directory,
            previous: Mutex::new(previous),
            write: Mutex::new(()),
            run: now(),
            production,
            saved: AtomicBool::new(false),
        }
    }
    fn current(&self, events: Vec<PlayerEventRecord>, multi: Vec<MultiEvent>) -> Vec<Line> {
        let header = Line::Application {
            schema: 1,
            version: env!("CARGO_PKG_VERSION").into(),
            run: self.run,
            production: self.production,
            platform: match std::env::consts::OS {
                "windows" => Platform::Windows,
                "linux" => Platform::Linux,
                "macos" => Platform::Macos,
                _ => Platform::Other,
            },
            architecture: match std::env::consts::ARCH {
                "x86_64" => Architecture::X86_64,
                "aarch64" => Architecture::Aarch64,
                _ => Architecture::Other,
            },
        };
        let mut lines: Vec<(u64, Line)> = events
            .into_iter()
            .map(|event| (event.timestamp_ms, Line::Player { event }))
            .chain(
                multi
                    .into_iter()
                    .map(|event| (event.timestamp_ms, Line::MultiListening { event })),
            )
            .collect();
        lines.sort_by_key(|(stamp, _)| *stamp);
        std::iter::once(header)
            .chain(lines.into_iter().map(|(_, l)| l))
            .collect()
    }
    pub fn flush(&self, events: Vec<PlayerEventRecord>, multi: Vec<MultiEvent>) {
        let _guard = self.write.lock().unwrap();
        let data = encode(&self.current(events, multi));
        let ok = data.ok().is_some_and(|bytes| {
            neisora_core::api::private_write(
                &self.directory.join("diagnostics-current.jsonl"),
                &bytes,
            )
            .is_ok()
        });
        self.saved.store(ok, Ordering::Release);
    }
    pub fn export(
        &self,
        events: Vec<PlayerEventRecord>,
        multi: Vec<MultiEvent>,
    ) -> Result<Vec<u8>, ()> {
        let mut lines = self.previous.lock().unwrap().clone();
        lines.extend(self.current(events, multi));
        // Two individually bounded runs.
        let mut bytes = Vec::new();
        for line in lines {
            serde_json::to_writer(&mut bytes, &line).map_err(|_| ())?;
            bytes.push(b'\n');
        }
        if bytes.len() > LIMIT * 2 {
            return Err(());
        }
        Ok(bytes)
    }
    pub fn previous(&self) -> Vec<Line> {
        self.previous.lock().unwrap().clone()
    }
    pub fn saved(&self) -> bool {
        self.saved.load(Ordering::Acquire)
    }
    pub fn clear(&self) {
        self.previous.lock().unwrap().clear();
        let _ = std::fs::remove_file(self.directory.join("diagnostics-previous.jsonl"));
    }
}
impl Backend {
    pub(super) fn start_diagnostic_log(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let weak = Arc::downgrade(self);
        let mut player = self.player.diagnostics.subscribe();
        let mut multi = self.multi.trace.subscribe();
        self.runtime.spawn(async move {
            loop {
                let Some(this) = weak.upgrade() else { break };
                this.logs.flush(
                    this.player.diagnostics.snapshot(),
                    this.multi.trace.snapshot(),
                );
                if let Some(last) = this.multi.trace.snapshot().last() {
                    this.multi.patch(json!({"phase":last.stage}));
                }
                drop(this);
                tokio::select! {
                    changed=player.changed()=>if changed.is_err(){break},
                    changed=multi.changed()=>if changed.is_err(){break},
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_rotation_is_typed_bounded_and_excludes_arbitrary_fields() {
        let dir = std::env::temp_dir().join(format!("neisora-jsonl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let trace = Trace::default();
        trace.event(
            neisora_multilistening::trace::Stage::Connect,
            neisora_multilistening::trace::Outcome::Started,
        );
        let log = Logs::new(&dir, false);
        log.flush(vec![], trace.snapshot());
        assert!(log.saved());
        let next = Logs::new(&dir, false);
        assert_eq!(next.previous().len(), 2);
        let exported = next.export(vec![], vec![]).unwrap();
        assert!(exported.ends_with(b"\n"));
        let path = dir.join("logs/diagnostics-current.jsonl");
        std::fs::write(&path,br#"{"subsystem":"application","schema":1,"version":"2.1.0","run":1,"production":false,"cookie":"secret"}"#).unwrap();
        assert!(load(&path).is_empty());
        next.clear();
        assert!(next.previous().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
