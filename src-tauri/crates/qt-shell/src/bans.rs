use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    title: String,
    artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct List {
    enabled: bool,
    entries: Vec<Entry>,
}

#[derive(Default)]
pub(super) struct Search {
    pub catalog: Catalog,
    pub account: u64,
    pub request: u64,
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
    fn add(&mut self, item: &Item, artist_name: Option<&str>) -> Result<(), String> {
        if item.title.trim().is_empty()
            || item.title.chars().any(char::is_control)
            || item.title.len() > 2048
            || item.subtitle.len() > 2048
            || self.entries.len() >= 500
        {
            return Err("Банлист заполнен".into());
        }
        if artist_name.is_some() {
            let (name, channel) = if item.kind == "artist" {
                if !(neisora_core::model::Credit {
                    id: item.id.clone(),
                    name: item.title.clone(),
                })
                .valid()
                    || artist_name != Some(item.title.as_str())
                    || !(item.id.starts_with("UC") || item.id.starts_with("MPLA"))
                {
                    return Err("Список обновился".into());
                }
                (item.title.clone(), Some(item.id.clone()))
            } else if item.kind == "song" {
                let names = if item.artist_links.is_empty() {
                    artists(&item.subtitle)
                } else {
                    item.artist_links.iter().map(|a| a.name.clone()).collect()
                };
                let name = names
                    .into_iter()
                    .find(|n| artist_name == Some(n.as_str()))
                    .ok_or("Список обновился")?;
                let channel = item
                    .artist_links
                    .iter()
                    .find(|a| a.name == name)
                    .map(|a| a.id.clone());
                (name, channel)
            } else {
                return Err("Выбери артиста".into());
            };
            let id = format!(
                "artist:{}",
                channel
                    .as_deref()
                    .map(str::to_owned)
                    .unwrap_or_else(|| normalize(&name))
            );
            if !self.entries.iter().any(|e| e.id == id) {
                self.entries.push(Entry {
                    id,
                    title: name,
                    artist: String::new(),
                    channel,
                })
            }
        } else {
            if item.kind != "song"
                || !(neisora_core::local_music::valid_id(&item.id)
                    || (item.id.len() == 11
                        && item
                            .id
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))))
            {
                return Err("Выбери трек".into());
            }
            if !self.entries.iter().any(|e| e.id == item.id) {
                self.entries.push(Entry {
                    id: item.id.clone(),
                    title: item.title.clone(),
                    artist: artist(&item.subtitle),
                    channel: None,
                })
            }
        }
        Ok(())
    }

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
        let names = if item.artist_links.is_empty() {
            artists(&item.subtitle)
        } else {
            item.artist_links.iter().map(|a| a.name.clone()).collect()
        };
        for entry in self.entries.iter().filter(|e| e.id.starts_with("artist:")) {
            if let Some(channel) = &entry.channel {
                if !item.artist_links.is_empty() {
                    if item.artist_links.iter().any(|a| &a.id == channel) {
                        return true;
                    }
                    continue;
                }
            }
            if names
                .iter()
                .any(|name| normalize(name) == normalize(&entry.title))
            {
                return true;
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
    pub(super) fn ban_state(&self, request: u64, account: u64, patch: Value) {
        publish(
            json!({"type":"state","banGeneration":request.to_string(),"accountGeneration":account.to_string(),"state":patch}),
        );
    }

    pub(super) async fn search_bans(
        self: &Arc<Self>,
        args: &Value,
        request: u64,
    ) -> Result<(), String> {
        let account = self.api.session_generation();
        if self.ban_request.load(Ordering::Acquire) != request {
            return Ok(());
        }
        let query = args["query"].as_str().unwrap_or_default().trim();
        {
            let mut active = self.ban_search.lock().unwrap();
            // A newer query can register between the outer check and this lock.
            if self.ban_request.load(Ordering::Acquire) != request
                || self.api.session_generation() != account
            {
                return Ok(());
            }
            *active = Search {
                account,
                request,
                ..Search::default()
            };
        }
        self.ban_state(request,account,
            json!({"banResults":[],"banSearchLoading":!query.is_empty(),"banSearchError":"","banSearchDone":false}),
        );
        if query.is_empty() {
            return Ok(());
        }
        let filter = serde_json::from_value(args["filter"].clone())
            .unwrap_or(neisora_core::search::Filter::Songs);
        let result = self.api.search_filtered(query.into(), filter).await;
        let mut active = self.ban_search.lock().unwrap();
        if self.ban_request.load(Ordering::Acquire) != request
            || self.api.session_generation() != account
            || active.request != request
        {
            return Ok(());
        }
        match result {
            Ok(feed) => {
                let mut results = Vec::new();
                let mut seen = HashSet::new();
                for item in feed
                    .sections
                    .into_iter()
                    .flat_map(|s| s.items)
                    .filter(|i| {
                        if filter == neisora_core::search::Filter::Artists {
                            i.kind == "artist"
                        } else {
                            i.kind == "song"
                        }
                    })
                    .filter(|i| seen.insert(i.id.clone()))
                    .take(40)
                {
                    let key = format!("ban:{request}:{}", results.len());
                    results.push(present(&item, &key));
                    active.catalog.insert(key, item);
                }
                self.ban_state(request,account,json!({"banResults":results,"banSearchLoading":false,"banSearchDone":true}));
            }
            Err(_) => self.ban_state(request,account,
                json!({"banResults":[],"banSearchLoading":false,"banSearchDone":true,"banSearchError":"Поиск не загрузился. Повтори запрос."}),
            ),
        }
        Ok(())
    }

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
                list.add(
                    &item,
                    if action == "ban-artist" {
                        Some(args["artist"].as_str().ok_or("Выбери артиста")?)
                    } else {
                        None
                    },
                )?;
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
            channel: None,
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
            channel: None,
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

#[test]
fn artist_channel_distinguishes_namesakes_and_keeps_legacy_names() {
    let mut list:List=serde_json::from_value(json!({"enabled":true,"entries":[{"id":"artist:UCfirst","title":"Band","artist":"","channel":"UCfirst"}]})).unwrap();
    let mut item:Item=serde_json::from_value(json!({"id":"abcdefghijk","title":"Synthetic","subtitle":"Band","image":"","kind":"song","endpoint":{},"duration":"","selected":false,"artistLinks":[{"id":"UCsecond","name":"Band"}]})).unwrap();
    assert!(!list.blocks(&item));
    item.artist_links[0].id = "UCfirst".into();
    item.artist_links[0].name = "Renamed band".into();
    assert!(list.blocks(&item));
    item.artist_links.clear();
    assert!(list.blocks(&item), "fallback when provider omitted credits");
    list.entries[0].channel = None;
    list.entries[0].id = "artist:band".into();
    assert!(list.blocks(&item), "old files remain supported");
    list.enabled = false;
    assert!(!list.blocks(&item));
}

#[test]
fn search_candidates_can_be_blocked_without_playback_and_reject_wrong_types() {
    let mut list = List {
        enabled: true,
        entries: vec![],
    };
    let artist:Item=serde_json::from_value(json!({"id":"UCartist","title":"Synthetic Artist","subtitle":"Artist","image":"","kind":"artist","endpoint":{"browseEndpoint":{"browseId":"UCartist"}},"duration":"","selected":false})).unwrap();
    assert!(
        list.add(&artist, None).is_err(),
        "artist cannot become a track ban"
    );
    assert!(list.add(&artist, Some("Forged name")).is_err());
    list.add(&artist, Some(&artist.title)).unwrap();
    list.add(&artist, Some(&artist.title)).unwrap();
    assert_eq!(list.entries.len(), 1);
    assert_eq!(list.entries[0].channel.as_deref(), Some("UCartist"));
    let mut song = artist.clone();
    song.kind = "song".into();
    song.id = "abcdefghijk".into();
    song.subtitle = "Synthetic Artist".into();
    assert!(list.blocks(&song));
    list.add(&song, None).unwrap();
    assert_eq!(list.entries.len(), 2);
    let restored: List = serde_json::from_slice(&serde_json::to_vec(&list).unwrap()).unwrap();
    assert!(restored.blocks(&song));
}
