use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    title: String,
    artist: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct List {
    enabled: bool,
    entries: Vec<Entry>,
}

fn normalize(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
pub(super) fn artists(credit: &str) -> Vec<String> {
    let value = credit.replace(['·', '‧'], "•");
    let mut names = neisora_core::lyrics::performer(&value).to_owned();
    for sep in [
        " & ", " и ", " feat. ", " feat ", " ft. ", " ft ", " x ", "; ",
    ] {
        names = names.replace(sep, ", ");
    }
    names
        .split(", ")
        .map(|s| s.trim().trim_end_matches(" - Topic").trim())
        .filter(|s| !normalize(s).is_empty() && s.len() <= 256)
        .take(16)
        .map(str::to_owned)
        .collect()
}
fn artist(s: &str) -> String {
    let mut parts = s.split(['•', '·', '‧']).map(str::trim);
    let first = parts.next().unwrap_or_default();
    let name = match normalize(first).as_str() {
        "song" | "video" | "трек" | "песня" | "клип" | "видео" => {
            parts.next().unwrap_or_default()
        }
        _ => first,
    };
    normalize(
        name.trim_end_matches(" - Topic")
            .split([',', '&'])
            .next()
            .unwrap_or_default(),
    )
}
fn title(s: &str, artist: &str) -> String {
    let mut base = s.trim();
    if let Some((prefix, rest)) = base.split_once(" - ") {
        if normalize(prefix) == artist {
            base = rest
        }
    }
    while let Some(at) = base.rfind(['(', '[']).or_else(|| base.rfind(" - ")) {
        let tag = normalize(&base[at..]);
        if !tag.split_whitespace().any(|w| {
            matches!(
                w,
                "live"
                    | "mix"
                    | "remix"
                    | "remaster"
                    | "remastered"
                    | "acoustic"
                    | "version"
                    | "edit"
                    | "official"
                    | "audio"
                    | "lyrics"
                    | "instrumental"
                    | "slowed"
                    | "sped"
                    | "feat"
                    | "ремикс"
                    | "версия"
                    | "акустика"
                    | "концерт"
                    | "клип"
            )
        }) {
            break;
        }
        if at == 0 {
            break;
        }
        base = base[..at].trim_end();
    }
    normalize(base)
}
impl List {
    pub(super) fn load(dir: &std::path::Path) -> Result<Self, String> {
        let path = dir.join("blocked-tracks.json");
        let err = "Не удалось прочитать банлист";
        match std::fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self {
                enabled: true,
                entries: vec![],
            }),
            Ok(meta) if meta.len() <= 4 * 1024 * 1024 => {
                serde_json::from_slice(&std::fs::read(path).map_err(|_| err)?)
                    .map_err(|_| err.into())
            }
            _ => Err(err.into()),
        }
    }
    pub(super) fn blocks(&self, item: &Item) -> bool {
        if !self.enabled || self.entries.is_empty() {
            return false;
        }
        if self.entries.iter().any(|e| e.id.starts_with("artist:")) {
            for name in artists(&item.subtitle) {
                let key = format!("artist:{}", normalize(&name));
                if self.entries.iter().any(|e| e.id == key) {
                    return true;
                }
            }
        }
        let a = artist(&item.subtitle);
        let t = title(&item.title, &a);
        self.entries.iter().any(|e| {
            e.id == item.id
                || (!a.is_empty()
                    && !t.is_empty()
                    && !e.id.starts_with("artist:")
                    && e.artist == a
                    && title(&e.title, &a) == t)
        })
    }
}
impl Backend {
    pub(super) fn blocked(&self, item: &Item) -> bool {
        self.bans.lock().unwrap().blocks(item)
    }
    pub(super) async fn change_bans(
        self: &Arc<Self>,
        action: &str,
        args: &Value,
        intent: u64,
    ) -> Result<(), String> {
        let guard = self.transitions.lock().await;
        if args["_account"] != self.api.session_generation().to_string() {
            return Ok(());
        }
        let mut list = self.bans.lock().unwrap().clone();
        match action {
            "ban-track" | "ban-artist" => {
                if args["key"] == "current"
                    && args["generation"] != self.owner.playback_generation().to_string()
                {
                    return Ok(());
                }
                let item = self
                    .item_for_key(args["key"].as_str().unwrap_or_default())
                    .ok_or("Список обновился")?;
                if item.kind != "song"
                    || !(neisora_core::local_music::valid_id(&item.id)
                        || (item.id.len() == 11
                            && item
                                .id
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))))
                    || item.title.len() > 2048
                    || item.subtitle.len() > 2048
                    || list.entries.len() >= 500
                {
                    return Err("Не удалось добавить трек".into());
                }
                if action == "ban-artist" {
                    let names = artists(&item.subtitle);
                    let name = names
                        .iter()
                        .find(|name| args["artist"] == name.as_str())
                        .ok_or("Список обновился")?;
                    let id = format!("artist:{}", normalize(name));
                    if !list.entries.iter().any(|e| e.id == id) {
                        list.entries.push(Entry {
                            id,
                            title: name.clone(),
                            artist: String::new(),
                        });
                    }
                } else if !list.entries.iter().any(|e| e.id == item.id) {
                    list.entries.push(Entry {
                        id: item.id,
                        title: item.title,
                        artist: artist(&item.subtitle),
                    });
                }
            }
            "unban-track" => list.entries.retain(|e| args["id"] != e.id),
            "enable-bans" => list.enabled = args["enabled"] == true,
            _ => return Err("Неизвестная команда".into()),
        }
        let bytes = serde_json::to_vec(&list).map_err(|_| "Не удалось сохранить банлист")?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("Банлист заполнен".into());
        }
        neisora_core::api::private_write(&self.api.directory.join("blocked-tracks.json"), &bytes)?;
        *self.bans.lock().unwrap() = list.clone();
        self.navigation.lock().unwrap().invalidate_tabs();
        state(json!({"bans":list}));
        let view = self.owner.shared_snapshot();
        if view
            .queue
            .as_ref()
            .and_then(|q| q.items.get(view.index))
            .is_some_and(|i| list.blocks(i))
            && view.player_generation == Some(self.player.generation())
        {
            let player = self.player.snapshot().await;
            self.player.control("stop".into(), None).await?;
            self.play_state(
                view.playback_generation,
                json!({"active":false,"paused":true,"buffering":false,"resolving":false}),
            );
            if player.active && !player.paused && self.playback.load(Ordering::Acquire) == intent {
                let next = self.owner.advance_if_current(
                    view.playback_generation,
                    AdvanceReason::Unavailable,
                    RepeatMode::Off,
                );
                drop(guard);
                self.execute(next, intent).await?;
            }
        }
        Ok(())
    }
}
#[test]
fn alternative_versions_require_artist_and_title() {
    let mut list = List {
        enabled: true,
        entries: vec![Entry {
            id: "first".into(),
            title: "Night (Live)".into(),
            artist: "band".into(),
        }],
    };
    let mut item:Item=serde_json::from_value(json!({"id":"second","title":"Band - NIGHT (Official Video)","subtitle":"Песня • Band • Album","image":"","kind":"song","endpoint":{},"duration":"","selected":false})).unwrap();
    assert!(list.blocks(&item));
    item.title = "Night - 2025 Remaster".into();
    assert!(list.blocks(&item));
    item.subtitle = "Another band".into();
    assert!(!list.blocks(&item));
    item.id = "first".into();
    assert!(list.blocks(&item));
    list.enabled = false;
    assert!(!list.blocks(&item));
}

#[test]
fn artist_bans_match_credits_but_not_album_or_substrings() {
    let mut list = List {
        enabled: true,
        entries: vec![Entry {
            id: "artist:band".into(),
            title: "Band".into(),
            artist: String::new(),
        }],
    };
    let mut item:Item=serde_json::from_value(json!({"id":"abcdefghijk","title":"Any","subtitle":"Трек • Other & BAND • Album","image":"","kind":"song","endpoint":{},"duration":"","selected":false})).unwrap();
    assert!(list.blocks(&item));
    item.subtitle = "Another Band · Band".into();
    assert!(!list.blocks(&item));
    item.subtitle = "Band - Topic".into();
    assert!(list.blocks(&item));
    list.enabled = false;
    assert!(!list.blocks(&item));
}
