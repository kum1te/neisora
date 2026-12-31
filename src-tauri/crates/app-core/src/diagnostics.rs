//! Bounded, in-memory diagnostics. Raw provider errors and media metadata never enter it.
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Mutex, time::Instant};
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Search,
    Browse,
    Queue,
    Login,
    Listening,
    Resolve,
    PlayerTimestamp,
    PublicPlayer,
    MusicWeb,
    MusicMobile,
    OpenAudio,
    AlternateAudio,
    Playback,
    Recovery,
    Control,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Started,
    Ready,
    Failed,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Network,
    Http403,
    Http400,
    Http5xx,
    HttpRedirect,
    AudioOpen,
    RateLimit,
    Timeout,
    AccessDenied,
    Unavailable,
    Unplayable,
    PlayerError,
    MissingAudioFormats,
    ProviderRejected,
    Component,
    Unknown,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub timestamp_ms: u64,
    pub milliseconds_ago: u128,
    pub seconds_ago: u64,
    pub stage: Stage,
    pub outcome: Outcome,
    pub code: Option<Code>,
}
struct Entry {
    timestamp_ms: u64,
    time: Instant,
    stage: Stage,
    outcome: Outcome,
    code: Option<Code>,
}
pub struct Diagnostics {
    events: Mutex<VecDeque<Entry>>,
    changed: tokio::sync::watch::Sender<u64>,
}
impl Default for Diagnostics {
    fn default() -> Self {
        Self {
            events: Mutex::default(),
            changed: tokio::sync::watch::channel(0).0,
        }
    }
}
impl Diagnostics {
    pub fn record(&self, stage: Stage, outcome: Outcome, error: Option<&str>) {
        let code = error.map(classify);
        let mut events = self.events.lock().unwrap_or_else(|e| e.into_inner());
        if events.len() == 256 {
            events.pop_front();
        }
        events.push_back(Entry {
            timestamp_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            time: Instant::now(),
            stage,
            outcome,
            code,
        });
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }
    pub fn failure<T>(&self, stage: Stage, result: Result<T, String>) -> Result<T, String> {
        if let Err(error) = &result {
            self.record(stage, Outcome::Failed, Some(error));
        }
        result
    }
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed.subscribe()
    }
    pub fn clear(&self) {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }
    pub fn snapshot(&self) -> Vec<Event> {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|e| Event {
                timestamp_ms: e.timestamp_ms,
                milliseconds_ago: e.time.elapsed().as_millis(),
                seconds_ago: e.time.elapsed().as_secs(),
                stage: e.stage,
                outcome: e.outcome,
                code: e.code,
            })
            .collect()
    }
}
fn classify(error: &str) -> Code {
    // The string is inspected only to produce an enum; never retained or serialized.
    match error {
        "media:403" | "native_extractor:http_403" => return Code::Http403,
        "media:400" | "native_extractor:http_400" => return Code::Http400,
        "media:5xx" => return Code::Http5xx,
        "media:redirect" => return Code::HttpRedirect,
        "YouTube не отдал рабочий аудиопоток" => return Code::AudioOpen,
        _ => {}
    }
    let error = error.to_lowercase();
    // The native extractor deliberately returns allowlisted classes instead of
    // raw provider errors. Preserve their meaning in the shared report as well.
    if let Some(native) = error.strip_prefix("native_extractor:") {
        match native {
            "session_verification_required" | "login_required" => {
                return Code::AccessDenied;
            }
            "rate_limited" => return Code::RateLimit,
            "network_or_http" => return Code::Network,
            "offline" => return Code::Unavailable,
            "unplayable" => return Code::Unplayable,
            "player_error" => return Code::PlayerError,
            "missing_audio_formats" => return Code::MissingAudioFormats,
            "provider_rejected" => return Code::ProviderRejected,
            "player_script_unavailable"
            | "challenge_unavailable"
            | "youtube_config_unavailable"
            | "response_mismatch" => return Code::Component,
            _ => {}
        }
    }
    if error.contains("429") || error.contains("лимит запросов") {
        return Code::RateLimit;
    }
    if error.contains("timeout") || error.contains("вовремя") || error.contains("ожидания")
    {
        Code::Timeout
    } else if [
        "сет",
        "network",
        "connect",
        "dns",
        "запрос к youtube",
        "не удалось отправить",
    ]
    .iter()
    .any(|e| error.contains(e))
    {
        Code::Network
    } else if ["403", "401", "sign in", "вход", "denied"]
        .iter()
        .any(|s| error.contains(s))
    {
        Code::AccessDenied
    } else if ["not available", "недоступ", "не отдал"]
        .iter()
        .any(|s| error.contains(s))
    {
        Code::Unavailable
    } else if ["не найден", "запустить", "завершился"]
        .iter()
        .any(|s| error.contains(s))
    {
        Code::Component
    } else {
        Code::Unknown
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_extractor_classes_keep_the_reason_without_provider_details() {
        let log = Diagnostics::default();
        for class in [
            "session_verification_required",
            "login_required",
            "unplayable",
            "missing_audio_formats",
            "challenge_unavailable",
            "response_mismatch",
        ] {
            log.record(
                Stage::Resolve,
                Outcome::Failed,
                Some(&format!("native_extractor:{class}")),
            );
        }
        let report = serde_json::to_value(log.snapshot()).unwrap();
        let codes: Vec<_> = report
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["code"].as_str().unwrap())
            .collect();
        assert_eq!(
            codes,
            [
                "access_denied",
                "access_denied",
                "unplayable",
                "missing_audio_formats",
                "component",
                "component"
            ]
        );
        let report = report.to_string();
        assert!(!report.contains("native_extractor"));
        assert!(!report.contains("session_verification"));
        assert!(matches!(
            classify("native_extractor:unrecognized https://example.test/PRIVATE"),
            Code::Unknown
        ));
    }
    #[test]
    fn report_is_bounded_and_drops_private_error_details() {
        let log = Diagnostics::default();
        for _ in 0..300 {
            log.record(Stage::Resolve,Outcome::Failed,Some("HTTP 403 https://googlevideo.com/?sig=PRIVATE_COOKIE /home/user/secret Song Name"));
        }
        let events = log.snapshot();
        assert_eq!(events.len(), 256);
        let text = serde_json::to_string(&events).unwrap();
        assert!(text.contains("access_denied"));
        for secret in ["PRIVATE", "googlevideo", "secret", "Song", "HTTP"] {
            assert!(!text.contains(secret));
        }
        log.clear();
        assert!(log.snapshot().is_empty());
    }
}
