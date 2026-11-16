//! Bounded private playback checkpoint, independent of WebKit's delayed storage flush.
use crate::model::Queue;
use serde_json::{json, Value};
use std::path::PathBuf;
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
        std::iter::once(queue.items[index].clone())
            .chain(
                queue.items[index + 1..]
                    .iter()
                    .filter(|item| item.manual || item.source.as_deref() == Some("local"))
                    .cloned(),
            )
            .take(ITEM_LIMIT)
            .collect()
    } else {
        queue.items[first..(first + ITEM_LIMIT).min(queue.items.len())].to_vec()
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
    let mut saved_queue = queue.clone();
    saved_queue.title = queue.title.chars().take(300).collect();
    saved_queue.items = items;
    saved_queue.selected = selected;
    saved_queue.continuation = None;
    saved_queue.context = json!({"restored":true,"restoredPartial":partial,"playlistId":radio_id});
    let bounded = |value: f64| {
        if value.is_finite() && (0.0..=604800.0).contains(&value) {
            value
        } else {
            0.0
        }
    };
    let raw = json!({
        "version": 1,
        "queue": saved_queue,
        "position": bounded(position),
        "duration": bounded(duration),
        "radioId": radio_id,
        "partial": partial
    })
    .to_string();
    clean(&raw).map(Some)
}

pub struct Session {
    path: PathBuf,
    gate: Mutex<()>,
}
fn clean(raw: &str) -> Result<String, String> {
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
    let result=json!({"version":1,"queue":{"title":title,"items":cleaned,"selected":selected,"dynamic":dynamic,"shuffled":!dynamic&&queue["shuffled"].as_bool().unwrap_or(false),"context":{"restored":true,"restoredPartial":partial,"playlistId":radio_id},"continuation":null},"position":bounded("position")?,"duration":bounded("duration")?,"radioId":radio_id,"partial":partial}).to_string();
    if result.len() > MAX_BYTES {
        return Err("Слишком большая сохранённая очередь".into());
    }
    Ok(result)
}
impl Session {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            path: directory.join("playback-session.json"),
            gate: Mutex::new(()),
        }
    }
    pub async fn read(&self) -> Option<String> {
        let _guard = self.gate.lock().await;
        let size = std::fs::metadata(&self.path).ok()?.len();
        if size > MAX_BYTES as u64 {
            return None;
        }
        clean(&std::fs::read_to_string(&self.path).ok()?).ok()
    }
    pub async fn save(&self, raw: Option<String>) -> Result<(), String> {
        let raw = raw.map(|s| clean(&s)).transpose()?;
        let _guard = self.gate.lock().await;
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
