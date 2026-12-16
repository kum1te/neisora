//! Bounded private playback checkpoint, independent of WebKit's delayed storage flush.
use crate::model::Queue;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};
use tokio::sync::Mutex;
const MAX_BYTES: usize = 3_000_000;
const ITEM_LIMIT: usize = 2000;
const PAST_LIMIT: usize = 40;

/// Build a private, bounded checkpoint from the active queue. Dynamic radio
/// queues retain only the current occurrence and intentional manual/local tail;
/// finite queues retain a window around the selected occurrence.
pub fn checkpoint(
    queue: &Queue,
    index: usize,
    position: f64,
    duration: f64,
) -> Result<Option<String>, String> {
    checkpoint_value(queue, index, position, duration)?
        .map(encode)
        .transpose()
}

fn checkpoint_value(
    queue: &Queue,
    index: usize,
    position: f64,
    duration: f64,
) -> Result<Option<Value>, String> {
    if queue.items.get(index).is_none() {
        return Ok(None);
    }
    let dynamic = queue.dynamic;
    let first = if dynamic {
        index
    } else {
        index
            .saturating_sub(PAST_LIMIT)
            .min(queue.items.len().saturating_sub(ITEM_LIMIT))
    };
    let items: Vec<_> = if dynamic {
        std::iter::once(&queue.items[index])
            .chain(
                queue.items[index + 1..]
                    .iter()
                    .filter(|item| item.manual || item.source.as_deref() == Some("local")),
            )
            .take(ITEM_LIMIT)
            .collect()
    } else {
        queue.items[first..(first + ITEM_LIMIT).min(queue.items.len())]
            .iter()
            .collect()
    };
    let selected = if dynamic { 0 } else { index - first };
    let partial = !dynamic
        && (queue.items.len() > ITEM_LIMIT
            || queue.continuation.is_some()
            || queue.context["restoredPartial"].as_bool() == Some(true));
    let radio_id = queue.context["playlistId"].as_str().filter(|id| {
        dynamic
            && id.starts_with("RD")
            && id.len() <= 200
            && id.len() > 2
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    });
    let raw = json!({
        "version": 1,
        "queue": {"title":queue.title.chars().take(300).collect::<String>(),"items":items,"selected":selected,"dynamic":dynamic,"shuffled":queue.shuffled},
        "position": bounded(position),
        "duration": bounded(duration),
        "radioId": radio_id,
        "partial": partial
    })
    .to_string();
    clean_value(&raw).map(Some)
}

fn bounded(value: f64) -> f64 {
    if (0.0..=604800.0).contains(&value) {
        value
    } else {
        0.0
    }
}

struct Saved {
    queue: Weak<Queue>,
    index: usize,
    fingerprint: String,
    layout: String,
    /// Set when the clock file overrides the selection stored in the queue file.
    selected: Option<u64>,
}

/// Hash of a cleaned checkpoint without its selection and clock. Two
/// checkpoints with the same layout differ only in what the small position
/// file can carry, so moving to another track in the same window does not
/// rewrite the whole queue.
fn layout(data: &mut Value) -> Option<(String, u64)> {
    let selected = data["queue"]["selected"].as_u64()?;
    // Hash the cleaned value directly before encoding it for disk. Avoid
    // parsing a potentially large queue again just to mask three numbers.
    let position = data["position"].take();
    let duration = data["duration"].take();
    data["queue"]["selected"] = json!(0);
    let digest = Sha1::digest(data.to_string().as_bytes());
    data["queue"]["selected"] = json!(selected);
    data["position"] = position;
    data["duration"] = duration;
    Some((format!("{digest:x}"), selected))
}

pub struct Session {
    path: PathBuf,
    gate: Mutex<Option<Saved>>,
}
fn clean(raw: &str) -> Result<String, String> {
    encode(clean_value(raw)?)
}

fn clean_value(raw: &str) -> Result<Value, String> {
    if raw.len() > MAX_BYTES {
        return Err("Слишком большая сохранённая очередь".into());
    }
    let data: Value = serde_json::from_str(raw).map_err(|_| "Некорректная сохранённая очередь")?;
    let queue = &data["queue"];
    let items = queue["items"]
        .as_array()
        .filter(|i| !i.is_empty() && i.len() <= 2000)
        .ok_or("Некорректная очередь")?;
    let selected = queue["selected"]
        .as_u64()
        .filter(|n| (*n as usize) < items.len())
        .ok_or("Некорректная позиция очереди")?;
    if data["version"] != 1 {
        return Err("Неизвестная версия очереди".into());
    }
    let bounded = |key: &str| {
        data[key]
            .as_f64()
            .filter(|v| v.is_finite() && (0.0..=604800.0).contains(v))
            .ok_or_else(|| "Некорректная позиция трека".to_owned())
    };
    let dynamic = queue["dynamic"].as_bool().unwrap_or(false);
    let radio_id = data["radioId"].as_str().filter(|id| {
        dynamic
            && id.starts_with("RD")
            && id.len() <= 200
            && id.len() > 2
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    });
    let mut cleaned = Vec::with_capacity(items.len());
    for value in items {
        let item: crate::model::Item =
            serde_json::from_value(value.clone()).map_err(|_| "Некорректный трек очереди")?;
        let mut item = crate::history::clean(item)?;
        item.set_video_id = None;
        item.liked = None;
        item.source = if item.source.as_deref() == Some("local") {
            Some("local".into())
        } else {
            None
        };
        if let Ok(mut url) = reqwest::Url::parse(&item.image) {
            url.set_query(None);
            url.set_fragment(None);
            item.image = url.to_string();
        }
        let mut item = serde_json::to_value(item).map_err(|e| e.to_string())?;
        item["manual"] = json!(value["manual"].as_bool().unwrap_or(false));
        if let Some(order) = value["shuffleOrder"].as_u64().filter(|n| *n <= 100_000) {
            item["shuffleOrder"] = json!(order);
        }
        if let Some(key) = value["queueKey"].as_str().filter(|s| {
            s.len() <= 80
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }) {
            item["queueKey"] = json!(key);
        }
        cleaned.push(item);
    }
    let title: String = queue["title"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    let partial = data["partial"].as_bool().unwrap_or(false);
    let result = json!({"version":1,"queue":{"title":title,"items":cleaned,"selected":selected,"dynamic":dynamic,"shuffled":!dynamic&&queue["shuffled"].as_bool().unwrap_or(false),"context":{"restored":true,"restoredPartial":partial,"playlistId":radio_id},"continuation":null},"position":bounded("position")?,"duration":bounded("duration")?,"radioId":radio_id,"partial":partial});
    Ok(result)
}

fn encode(data: Value) -> Result<String, String> {
    let result = data.to_string();
    if result.len() > MAX_BYTES {
        return Err("Слишком большая сохранённая очередь".into());
    }
    Ok(result)
}
impl Session {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            path: directory.join("playback-session.json"),
            gate: Mutex::new(None),
        }
    }
    pub async fn read(&self) -> Option<String> {
        let _guard = self.gate.lock().await;
        self.read_locked()
    }

    /// Materialize the selected track once at clean shutdown for older clients.
    pub async fn commit_selection(&self) -> Result<(), String> {
        let mut saved = self.gate.lock().await;
        if saved.as_ref().and_then(|s| s.selected).is_none() {
            return Ok(());
        }
        let raw = self.read_locked().ok_or("Не удалось прочитать очередь")?;
        crate::api::private_write(&self.path, raw.as_bytes())?;
        *saved = None;
        self.invalidate()
    }

    fn read_locked(&self) -> Option<String> {
        let size = std::fs::metadata(&self.path).ok()?.len();
        if size > MAX_BYTES as u64 {
            return None;
        }
        let raw = std::fs::read_to_string(&self.path).ok()?;
        let path = self.position_path();
        if std::fs::metadata(&path).is_ok_and(|m| m.len() <= 256) {
            if let Some(point) = std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            {
                // 2.0.1 only understands position changes. A different key
                // keeps it from applying a new track's time to the old track.
                let key = if point["selected"].is_null() {
                    "fingerprint"
                } else {
                    "selectionFingerprint"
                };
                if point[key] == format!("{:x}", Sha1::digest(raw.as_bytes()))
                    && ["position", "duration"]
                        .iter()
                        .all(|k| point[*k].as_f64().is_some_and(|v| bounded(v) == v))
                    && (point["selected"].is_null() || point["selected"].is_u64())
                {
                    let mut data: Value = serde_json::from_str(&raw).ok()?;
                    if let Some(selected) = point["selected"].as_u64() {
                        // clean() rejects an index outside the saved items.
                        *data.get_mut("queue")?.get_mut("selected")? = json!(selected);
                    }
                    if let Some(map) = data.as_object_mut() {
                        for key in ["position", "duration"] {
                            map.insert(key.into(), point[key].clone());
                        }
                        if let Ok(result) = clean(&data.to_string()) {
                            return Some(result);
                        }
                    }
                }
            }
        }
        clean(&raw).ok()
    }
    fn position_path(&self) -> PathBuf {
        self.path.with_file_name("playback-position.json")
    }
    fn invalidate(&self) -> Result<(), String> {
        match std::fs::remove_file(self.position_path()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
    // A weak reference neither retains the tracks nor forces a deep copy on
    // mutation. Arc::make_mut dissociates it even for an in-place queue edit.
    pub async fn save_native(
        &self,
        queue: &Arc<Queue>,
        index: usize,
        position: f64,
        duration: f64,
    ) -> Result<(), String> {
        let mut saved = self.gate.lock().await;
        let identity = Arc::downgrade(queue);
        if let Some(last) = saved
            .as_ref()
            .filter(|s| s.index == index && s.queue.ptr_eq(&identity))
        {
            return self.write_clock(&last.fingerprint, last.selected, position, duration);
        }
        let mut data = checkpoint_value(queue, index, position, duration)?
            .ok_or("Некорректная позиция очереди")?;
        let (current, selected) = layout(&mut data).ok_or("Некорректная сохранённая очередь")?;
        // Starting a track replaces the queue allocation, so compare content.
        if let Some(last) = saved.as_mut().filter(|s| s.layout == current) {
            self.write_clock(&last.fingerprint, Some(selected), position, duration)?;
            last.queue = identity;
            last.index = index;
            last.selected = Some(selected);
            return Ok(());
        }
        let raw = encode(data)?;
        *saved = None;
        self.invalidate()?;
        crate::api::private_write(&self.path, raw.as_bytes())?;
        *saved = Some(Saved {
            queue: identity,
            index,
            fingerprint: format!("{:x}", Sha1::digest(raw.as_bytes())),
            layout: current,
            selected: None,
        });
        Ok(())
    }
    /// The clock may lose its latest update after a power cut; it is never
    /// the only copy of the queue, so it does not force a flush.
    fn write_clock(
        &self,
        fingerprint: &str,
        selected: Option<u64>,
        position: f64,
        duration: f64,
    ) -> Result<(), String> {
        let mut delta = json!({"position":bounded(position),"duration":bounded(duration)});
        if let Some(selected) = selected {
            delta["selected"] = json!(selected);
            delta["selectionFingerprint"] = json!(fingerprint);
        } else {
            delta["fingerprint"] = json!(fingerprint);
        }
        crate::api::private_cache_write(&self.position_path(), delta.to_string().as_bytes())
    }
    pub async fn save(&self, raw: Option<String>) -> Result<(), String> {
        let raw = raw.map(|s| clean(&s)).transpose()?;
        let mut saved = self.gate.lock().await;
        *saved = None;
        self.invalidate()?;
        match raw {
            Some(raw) => crate::api::private_write(&self.path, raw.as_bytes()),
            None => match std::fs::remove_file(&self.path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.to_string()),
            },
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Item;
    fn fixture() -> Value {
        json!({"version":1,"queue":{"title":"Test","items":[{"id":"abcdefghijk","title":"Track","subtitle":"Artist","image":"https://i.ytimg.com/x?secret=token","kind":"song","duration":"3:20","selected":false,"endpoint":{"watchEndpoint":{"queueContextParams":"secret"}},"play":{"url":"private"},"manual":true,"shuffleOrder":2}],"selected":0,"dynamic":true},"position":12.5,"duration":200,"radioId":"RDtest"})
    }

    fn item(id: &str, source: Option<&str>, manual: bool) -> Item {
        serde_json::from_value(json!({
            "id":id,"title":"Track","subtitle":"Artist","image":"https://i.ytimg.com/x?token=secret",
            "kind":"song","duration":"3:20","endpoint":{"watchEndpoint":{"videoId":id,"queueContextParams":"secret"}},
            "play":{"url":"private"},"source":source,"manual":manual,"selected":false
        }))
        .unwrap()
    }

    #[test]
    fn checkpoint_keeps_radio_anchor_and_manual_tail_without_provider_tokens() {
        let mut queue = Queue {
            update_section: None,
            title: "Radio".into(),
            items: vec![
                item("abcdefghijk", None, false),
                item("bcdefghijkl", None, false),
                item("cdefghijklm", None, true),
                item(&format!("local:{}", "a".repeat(40)), Some("local"), true),
            ],
            continuation: Some(json!({"continuation":"secret"})),
            context: json!({"playlistId":"RDtest","queueContextParams":"secret"}),
            selected: 1,
            dynamic: true,
            shuffled: false,
            excluded: vec!["secret-id".into()],
        };
        let raw = checkpoint(&queue, 1, 12.5, 200.0).unwrap().unwrap();
        let saved: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved["queue"]["selected"], 0);
        assert_eq!(saved["queue"]["items"].as_array().unwrap().len(), 3);
        assert_eq!(saved["queue"]["items"][0]["id"], "bcdefghijkl");
        assert_eq!(saved["queue"]["items"][1]["manual"], true);
        assert_eq!(saved["queue"]["items"][2]["source"], "local");
        assert_eq!(saved["radioId"], "RDtest");
        assert!(saved["queue"]["continuation"].is_null());
        assert!(!raw.contains("secret"));
        assert!(!raw.contains("private"));

        queue.items.clear();
        assert!(checkpoint(&queue, 0, 0.0, 0.0).unwrap().is_none());
    }

    #[test]
    fn finite_checkpoint_keeps_a_bounded_window_around_the_selected_occurrence() {
        let items = (0..2_100)
            .map(|index| {
                let id = format!("{:011}", index);
                item(&id, None, false)
            })
            .collect::<Vec<_>>();
        let queue = Queue {
            update_section: None,
            title: "Long playlist".into(),
            items,
            continuation: Some(json!({"continuation":"secret"})),
            context: json!({}),
            selected: 2_050,
            dynamic: false,
            shuffled: true,
            excluded: Vec::new(),
        };
        let raw = checkpoint(&queue, 2_050, f64::NAN, f64::INFINITY)
            .unwrap()
            .unwrap();
        let saved: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            saved["queue"]["items"].as_array().unwrap().len(),
            ITEM_LIMIT
        );
        assert_eq!(saved["queue"]["selected"], 1_950);
        assert_eq!(saved["queue"]["items"][1_950]["id"], "00000002050");
        assert_eq!(saved["position"], 0.0);
        assert_eq!(saved["duration"], 0.0);
        assert_eq!(saved["partial"], true);
        assert_eq!(saved["queue"]["shuffled"], true);
    }
    #[tokio::test]
    async fn native_clock_is_bound_to_the_exact_saved_queue() {
        let dir = std::env::temp_dir().join(format!("neisora-clock-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let store = Session::new(dir.clone());
        let mut queue=Arc::new(serde_json::from_value::<Queue>(json!({"title":"Queue","items":[item("abcdefghijk",None,false)],"context":{},"selected":0,"dynamic":false})).unwrap());
        store.save_native(&queue, 0, 1.0, 33.0).await.unwrap();
        let base = std::fs::read(&store.path).unwrap();
        store.save_native(&queue, 0, 12.0, 33.0).await.unwrap();
        assert_eq!(base, std::fs::read(&store.path).unwrap());
        let clock = std::fs::read(store.position_path()).unwrap();
        assert!(clock.len() <= 256);
        let read = || async {
            serde_json::from_str::<Value>(&Session::new(dir.clone()).read().await.unwrap()).unwrap()
        };
        assert_eq!(read().await["position"], 12.0);
        Arc::make_mut(&mut queue).title = "Different".into();
        store.save_native(&queue, 0, 4.0, 33.0).await.unwrap();
        assert!(!store.position_path().exists());
        std::fs::write(store.position_path(), clock).unwrap();
        assert_eq!(read().await["position"], 4.0);
        std::fs::write(store.position_path(), b"{").unwrap();
        assert_eq!(read().await["position"], 4.0);
        store.save(None).await.unwrap();
        assert!(!store.position_path().exists());
        std::fs::remove_dir(dir).unwrap();
    }
    fn finite(title: &str, count: usize) -> Queue {
        serde_json::from_value(json!({
            "title":title,
            "items":(0..count).map(|i| item(&format!("{:011}", i), None, false)).collect::<Vec<_>>(),
            "context":{},"selected":0,"dynamic":false
        }))
        .unwrap()
    }
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "neisora-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        dir
    }
    #[tokio::test]
    async fn track_change_in_a_saved_window_writes_only_the_clock() {
        let dir = scratch("window");
        let store = Session::new(dir.clone());
        let queue = Arc::new(finite("Playlist", 300));
        store.save_native(&queue, 0, 50.0, 200.0).await.unwrap();
        let base = std::fs::read(&store.path).unwrap();
        // Starting a track gives the queue a new allocation with the same content.
        let next = Arc::new((*queue).clone());
        store.save_native(&next, 2, 3.0, 180.0).await.unwrap();
        assert_eq!(base, std::fs::read(&store.path).unwrap());
        assert!(std::fs::metadata(store.position_path()).unwrap().len() <= 256);
        let read = || async {
            serde_json::from_str::<Value>(&Session::new(dir.clone()).read().await.unwrap()).unwrap()
        };
        let restored = read().await;
        assert_eq!(restored["queue"]["selected"], 2);
        assert_eq!(restored["queue"]["items"][2]["id"], "00000000002");
        assert_eq!(restored["position"], 3.0);
        // A later clock tick for the same track keeps the overridden selection.
        store.save_native(&next, 2, 9.0, 180.0).await.unwrap();
        let restored = read().await;
        assert_eq!(restored["queue"]["selected"], 2);
        assert_eq!(restored["position"], 9.0);
        assert_eq!(base, std::fs::read(&store.path).unwrap());
        let delta: Value =
            serde_json::from_slice(&std::fs::read(store.position_path()).unwrap()).unwrap();
        assert!(delta.get("fingerprint").is_none());
        store.commit_selection().await.unwrap();
        assert!(!store.position_path().exists());
        let legacy: Value = serde_json::from_slice(&std::fs::read(&store.path).unwrap()).unwrap();
        assert_eq!(legacy["queue"]["selected"], 2);
        assert_eq!(legacy["position"], 9.0);
        assert_eq!(read().await, restored);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn queue_edits_and_radio_advances_rewrite_the_checkpoint() {
        let dir = scratch("rewrite");
        let store = Session::new(dir.clone());
        let mut queue = Arc::new(finite("Playlist", 10));
        store.save_native(&queue, 1, 5.0, 100.0).await.unwrap();
        let base = std::fs::read(&store.path).unwrap();
        Arc::make_mut(&mut queue).items.remove(5);
        store.save_native(&queue, 1, 6.0, 100.0).await.unwrap();
        assert_ne!(base, std::fs::read(&store.path).unwrap());
        assert!(!store.position_path().exists());

        let mut radio = finite("Radio", 4);
        radio.dynamic = true;
        radio.context = json!({"playlistId":"RDtest"});
        let radio = Arc::new(radio);
        store.save_native(&radio, 0, 1.0, 100.0).await.unwrap();
        let base = std::fs::read(&store.path).unwrap();
        store.save_native(&radio, 1, 0.0, 100.0).await.unwrap();
        assert_ne!(base, std::fs::read(&store.path).unwrap());
        assert!(!store.position_path().exists());
        let restored: Value =
            serde_json::from_str(&Session::new(dir.clone()).read().await.unwrap()).unwrap();
        assert_eq!(restored["queue"]["items"].as_array().unwrap().len(), 1);
        assert_eq!(restored["queue"]["items"][0]["id"], "00000000001");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn invalid_clock_selection_falls_back_to_the_saved_queue() {
        let dir = scratch("selection");
        let store = Session::new(dir.clone());
        let queue = Arc::new(finite("Playlist", 3));
        store.save_native(&queue, 1, 5.0, 100.0).await.unwrap();
        let raw = std::fs::read(&store.path).unwrap();
        let fingerprint = format!("{:x}", Sha1::digest(&raw));
        for selected in [json!(7), json!(-1), json!("2")] {
            std::fs::write(
                store.position_path(),
                json!({"selectionFingerprint":fingerprint,"selected":selected,"position":40.0,"duration":100.0}).to_string(),
            )
            .unwrap();
            let restored: Value =
                serde_json::from_str(&Session::new(dir.clone()).read().await.unwrap()).unwrap();
            assert_eq!(restored["queue"]["selected"], 1);
            assert_eq!(restored["position"], 5.0);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn strips_commands_and_tokens_and_rejects_invalid_checkpoints() {
        let raw = clean(&fixture().to_string()).unwrap();
        assert!(!raw.contains("secret"));
        assert!(!raw.contains("private"));
        let data: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(data["queue"]["items"][0]["manual"], true);
        assert_eq!(data["radioId"], "RDtest");
        let mut bad = fixture();
        bad["position"] = json!(-1);
        assert!(clean(&bad.to_string()).is_err());
        let mut bad = fixture();
        bad["queue"]["items"][0]["id"] = json!("../../etc/passwd");
        assert!(clean(&bad.to_string()).is_err());
        let mut bad = fixture();
        bad["queue"]["selected"] = json!(99);
        assert!(clean(&bad.to_string()).is_err());
        assert!(clean(&"x".repeat(MAX_BYTES + 1)).is_err());
        assert!(clean("null").is_err());
    }
    #[tokio::test]
    async fn persists_private_checkpoint_across_store_instances_and_clears() {
        let dir = std::env::temp_dir().join(format!(
            "neisora-session-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let store = Session::new(dir.clone());
        store.save(Some(fixture().to_string())).await.unwrap();
        assert!(Session::new(dir.clone()).read().await.is_some());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(dir.join("playback-session.json"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        store.save(None).await.unwrap();
        assert!(store.read().await.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
