use super::*;
use neisora_player::queue_owner::QueueSnapshot;
pub(super) fn occurrence(item: &Item, fallback: usize) -> String {
    format!(
        "{}:{}:{}:{}",
        item.id,
        item.queue_key.as_deref().unwrap_or(""),
        item.set_video_id.as_deref().unwrap_or(""),
        neisora_core::queue::queue_position(item, fallback as u64)
    )
}
// The dialog count and the provider write must describe the same occurrences.
pub(super) fn export_ids(queue: &Queue) -> impl Iterator<Item = &str> {
    queue.items.iter().filter_map(|item| {
        let id = item.id.as_str();
        (item.source.as_deref() != Some("local")
            && id.len() == 11
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
        .then_some(id)
    })
}

pub(super) fn presentation(snapshot: &QueueSnapshot<Arc<Queue>>, can_undo: bool) -> Value {
    let queue = snapshot.queue.as_ref();
    let items = queue.map_or(&[][..], |q| q.items.as_slice());
    let more = queue.is_some_and(|q| q.continuation.is_some());
    // A checkpoint keeps the partial marker but drops expiring continuation tokens.
    let partial = more || queue.is_some_and(|q| q.context["restoredPartial"] == true);
    json!({
        "playingPlaylist":queue.and_then(|q|q.context["playlistId"].as_str()).unwrap_or_default(),
        "queueTitle": queue.map_or("Текущая очередь", |q| q.title.as_str()),
        "queueCount": items.len(),
        "queueExportCount": queue.map_or(0, |q| export_ids(q).count()),
        "queueLocalCount": items.iter().filter(|i| i.source.as_deref() == Some("local")).count(),
        "queuePartial": partial,
        "queueGeneration": snapshot.queue_generation.to_string(),
        "queueHasMore": more,
        "queueMoreLoading": false,
        "shuffleBusy": false,
        "dynamic": queue.is_some_and(|q| q.dynamic),
        "queueIndex": snapshot.index,
        "canUndoQueue": can_undo,
        "shuffled": queue.is_some_and(|q| q.shuffled)
    })
}

pub(super) struct Undo {
    prior: QueueSnapshot,
    queue_generation: u64,
    playback_generation: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restored_partial_export_preserves_order_and_repeats_without_local_files() {
        let row = |id: &str, source: &str| {
            json!({
                "id":id,"source":source,"title":"Track","subtitle":"","image":"",
                "kind":"song","endpoint":{},"play":null,"duration":"","selected":false
            })
        };
        let queue: Queue = serde_json::from_value(json!({
            "title":"Queue","selected":0,"dynamic":false,"context":{"restoredPartial":true},
            "items":[row("test0000000","youtube"),row("test0000001","local"),
                     row("test000000!","youtube"),row("test0000002","youtube"),
                     row("test0000000","youtube")]
        }))
        .unwrap();
        assert_eq!(
            export_ids(&queue).collect::<Vec<_>>(),
            ["test0000000", "test0000002", "test0000000"]
        );
        let owner = QueueOwner::default();
        owner.replace(queue).unwrap();
        let view = presentation(&owner.shared_snapshot(), false);
        assert_eq!(view["queueExportCount"], 3);
        assert_eq!(view["queueLocalCount"], 1);
        assert_eq!(view["queuePartial"], true);
        assert_eq!(view["queueHasMore"], false);
    }

    #[test]
    fn distinct_playlist_entries_keep_distinct_stable_view_identity() {
        let mut a: Item = serde_json::from_value(json!({
            "id":"test0000000","title":"Track","subtitle":"Artist","image":"",
            "kind":"song","endpoint":{"watchEndpoint":{"videoId":"test0000000","index":7}},
            "play":null,"duration":"3:20","selected":false
        }))
        .unwrap();
        a.set_video_id = Some("first-entry".into());
        let mut b = a.clone();
        b.set_video_id = Some("second-entry".into());
        assert_ne!(occurrence(&a, 0), occurrence(&b, 1));
        assert_eq!(occurrence(&a, 0), occurrence(&a, 8));
        let mut manual = a.clone();
        manual.manual = true;
        manual.queue_key = Some("manual-repeat".into());
        assert_ne!(occurrence(&a, 0), occurrence(&manual, 2));
    }
}
impl Undo {
    pub(super) fn valid<T>(&self, snapshot: &QueueSnapshot<T>) -> bool {
        self.queue_generation == snapshot.queue_generation
            && self.playback_generation == snapshot.playback_generation
    }
}
impl Backend {
    pub(super) async fn queue_command(
        self: &Arc<Self>,
        action: &str,
        args: &Value,
        intent: u64,
    ) -> Result<(), String> {
        if action == "more-queue" {
            let Ok(_guard) = self.queue_pages.try_lock() else {
                return Ok(());
            };
            let Some(token) = self.owner.queue_continuation() else {
                return Ok(());
            };
            if args["generation"].as_str() != Some(token.queue_generation.to_string().as_str()) {
                return Ok(());
            }
            self.play_state(token.playback_generation, json!({"queueMoreLoading":true}));
            let result = if token.endpoint["localLibrary"] == true {
                self.local_continuation(&token.endpoint, 100)
            } else {
                self.api.next(token.endpoint.clone()).await
            };
            self.play_state(token.playback_generation, json!({"queueMoreLoading":false}));
            let current = self.owner.shared_snapshot();
            if current.queue_generation != token.queue_generation
                || current.playback_generation != token.playback_generation
            {
                return Ok(());
            }
            drop(current);
            self.owner.apply_queue_continuation(token, result?);
        } else if action == "undo-queue" {
            if let Some(undo) = self.queue_undo.lock().unwrap().take() {
                self.owner.restore_queue_if_current(
                    undo.queue_generation,
                    undo.playback_generation,
                    undo.prior,
                );
            }
        } else if action == "shuffle" {
            let _guard = self.queue_pages.lock().await;
            let playback = self.owner.playback_generation();
            // A finite queue must be complete before shuffling; otherwise later
            // pages would silently resume the original order.
            for _ in 0..1000 {
                let Some(token) = self.owner.shuffle_continuation() else {
                    break;
                };
                if self.playback.load(Ordering::Acquire) != intent {
                    return Ok(());
                }
                let page = if token.endpoint["localLibrary"] == true {
                    self.local_continuation(&token.endpoint, 50_000)?
                } else {
                    self.api.next(token.endpoint.clone()).await?
                };
                if !self.owner.apply_shuffle_continuation(token, page) {
                    return Ok(());
                }
            }
            let current = self.owner.shared_snapshot();
            if current.playback_generation == playback
                && self.playback.load(Ordering::Acquire) == intent
            {
                self.owner
                    .shuffle_if_current(current.queue_generation, current.playback_generation);
            }
        } else {
            let snapshot = self.owner.snapshot();
            if args["generation"].as_str() != Some(snapshot.queue_generation.to_string().as_str()) {
                return Ok(());
            }
            let changed = match action {
                "remove-queued" => self.owner.remove_many_if_current(
                    snapshot.queue_generation,
                    &args["positions"]
                        .as_array()
                        .ok_or("Не выбраны треки")?
                        .iter()
                        .filter_map(|v| v.as_u64().map(|i| i as usize))
                        .collect::<Vec<_>>(),
                ),
                "move-queued" => self.owner.move_queued_if_current(
                    snapshot.queue_generation,
                    args["from"].as_u64().unwrap_or_default() as usize,
                    args["to"].as_u64().unwrap_or_default() as usize,
                ),
                "clear-following" => self
                    .owner
                    .clear_following_if_current(
                        snapshot.queue_generation,
                        snapshot.playback_generation,
                    )
                    .is_some(),
                _ => false,
            };
            if changed {
                let now = self.owner.shared_snapshot();
                *self.queue_undo.lock().unwrap() = Some(Undo {
                    prior: snapshot,
                    queue_generation: now.queue_generation,
                    playback_generation: now.playback_generation,
                });
            }
        }
        let current = self.owner.shared_snapshot();
        let undo = self.queue_undo.lock().unwrap().as_ref().is_some_and(|u| {
            u.queue_generation == current.queue_generation
                && u.playback_generation == current.playback_generation
        });
        state(json!({"canUndoQueue":undo}));
        self.queue();
        Ok(())
    }
}
