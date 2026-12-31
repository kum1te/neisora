use serde::{Deserialize, Serialize};

pub const VERSION: u16 = 1;
pub const MAX_FRAME: usize = 65536;
pub const MAX_GUESTS: usize = 8;
pub const MAX_QUEUE: usize = 20;
pub const MAX_POSITION: f64 = 604800.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration: f64,
}
impl Track {
    pub fn valid(&self) -> bool {
        self.id.len() == 11
            && self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            && text_valid(&self.title, 256)
            && text_valid(&self.artist, 256)
            && position_valid(self.duration)
    }
}
pub fn text_valid(value: &str, max_chars: usize) -> bool {
    value.chars().count() <= max_chars && !value.chars().any(char::is_control)
}
fn position_valid(value: f64) -> bool {
    value.is_finite() && (0.0..=MAX_POSITION).contains(&value)
}

/// Generation identifies a playback occurrence, including repeats of one video.
/// Sequence is monotonic for the room, independent of track or queue edits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub sequence: u64,
    pub generation: u64,
    pub track: Option<Track>,
    pub position: f64,
    pub paused: bool,
    pub buffering: bool,
    pub active: bool,
}
impl Snapshot {
    pub fn valid(&self) -> bool {
        position_valid(self.position)
            && self.track.as_ref().is_none_or(Track::valid)
            && (!self.active || (self.track.is_some() && self.generation > 0))
    }
    pub fn advancing(&self) -> bool {
        self.active && !self.paused && !self.buffering
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub id: String,
    pub name: String,
}
impl Member {
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && text_valid(&self.id, 64)
            && !self.name.trim().is_empty()
            && text_valid(&self.name, 32)
    }
}

// Deliberately no Debug: Hello contains the invitation's private capability.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ClientMessage {
    Hello {
        version: u16,
        token: String,
        name: String,
    },
    Ping {
        nonce: u64,
    },
    Leave,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ServerMessage {
    Welcome {
        version: u16,
        host: String,
        members: Vec<Member>,
    },
    Sync {
        nonce: Option<u64>,
        state: Snapshot,
        age_ms: u64,
    },
    Queue {
        revision: u64,
        tracks: Vec<Track>,
    },
    Members {
        members: Vec<Member>,
    },
    Ended,
    Rejected {
        reason: Rejection,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rejection {
    Version,
    Invitation,
    Full,
    Removed,
}

impl ServerMessage {
    pub fn valid(&self) -> bool {
        match self {
            Self::Welcome {
                version,
                host,
                members,
            } => {
                *version == VERSION
                    && !host.trim().is_empty()
                    && text_valid(host, 32)
                    && members_valid(members)
            }
            Self::Sync { state, age_ms, .. } => state.valid() && *age_ms <= 30000,
            Self::Queue { tracks, .. } => {
                tracks.len() <= MAX_QUEUE && tracks.iter().all(Track::valid)
            }
            Self::Members { members } => members_valid(members),
            Self::Ended | Self::Rejected { .. } => true,
        }
    }
}
fn members_valid(members: &[Member]) -> bool {
    let ids: std::collections::HashSet<_> = members.iter().map(|m| &m.id).collect();
    members.len() <= MAX_GUESTS && members.iter().all(Member::valid) && ids.len() == members.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track() -> Track {
        Track {
            id: "abcdefghijk".into(),
            title: "Тест".into(),
            artist: "Исполнитель".into(),
            duration: 180.0,
        }
    }
    #[test]
    fn only_provider_ids_and_bounded_plain_text_are_accepted() {
        let mut t = track();
        assert!(t.valid());
        for id in ["../somefile", "local:abcd", "https://x.y", "abcdefghi/j"] {
            t.id = id.into();
            assert!(!t.valid());
        }
        t = track();
        t.artist = "a\0b".into();
        assert!(!t.valid());
        t = track();
        t.title = "я".repeat(257);
        assert!(!t.valid());
        t = track();
        t.duration = f64::NAN;
        assert!(!t.valid());
    }
    #[test]
    fn schema_rejects_unknown_commands_and_arbitrary_urls() {
        assert!(serde_json::from_str::<ClientMessage>(r#"{"type":"seek","value":12}"#).is_err());
        assert!(serde_json::from_str::<ClientMessage>(
            r#"{"type":"ping","nonce":1,"url":"http://x"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<Track>(
            r#"{"id":"abcdefghijk","title":"A","artist":"B","duration":12,"url":"http://x"}"#
        )
        .is_err());
    }
    #[test]
    fn collection_and_clock_bounds_apply_after_deserialization() {
        assert!(!ServerMessage::Queue {
            revision: 0,
            tracks: vec![track(); MAX_QUEUE + 1]
        }
        .valid());
        let state = Snapshot {
            track: Some(track()),
            active: true,
            generation: 1,
            ..Default::default()
        };
        assert!(state.valid());
        assert!(!ServerMessage::Sync {
            nonce: None,
            state,
            age_ms: 30001
        }
        .valid());
    }
}
