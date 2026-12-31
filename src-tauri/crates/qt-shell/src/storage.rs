//! Private session persistence. Restoration never opens an audio device or sends
//! listening feedback until the user explicitly resumes.
use super::*;
use neisora_player::queue_owner::QueueSnapshot;

pub(super) fn restored_radio<T: std::borrow::Borrow<Queue>>(snapshot: &QueueSnapshot<T>) -> bool {
    snapshot
        .queue
        .as_ref()
        .is_some_and(|q| q.borrow().dynamic && q.borrow().context["restored"] == true)
}

fn reconnect_tail(mut saved: Queue, index: usize, page: &Queue) -> Option<Queue> {
    use neisora_core::queue::{queue_item_id, queue_position, refresh_radio};
    let anchor = saved.items.get_mut(index)?;
    // The checkpoint strips provider endpoints. The next explicit skip must
    // report the fresh server occurrence, not the visible row number.
    if anchor.source.as_deref() != Some("local") {
        let selected = page
            .items
            .get(page.selected)
            .filter(|i| i.id == anchor.id)
            .map(|item| (page.selected, item))
            .or_else(|| {
                page.items
                    .iter()
                    .enumerate()
                    .find(|(_, i)| i.id == anchor.id)
            });
        if let Some((at, item)) = selected {
            anchor.endpoint = item.endpoint.clone();
            anchor.queue_position = Some(queue_position(item, at as u64));
        }
    }
    let first = page
        .items
        .iter()
        .map(queue_item_id)
        .max()
        .unwrap_or_default()
        .saturating_add(1);
    refresh_radio(&saved, index, page, first).map(|(queue, _, _)| queue)
}

#[derive(Default)]
pub(super) struct HistoryProgress {
    generation: u64,
    last: Option<std::time::Instant>,
    playing: bool,
    heard: f64,
    recorded: bool,
}
impl HistoryProgress {
    fn observe(&mut self, generation: u64, playing: bool) -> bool {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Self::default()
            };
        }
        let now = std::time::Instant::now();
        if self.playing && playing {
            self.heard += self
                .last
                .map_or(0.0, |last| now.duration_since(last).as_secs_f64().min(1.0));
        }
        self.last = Some(now);
        self.playing = playing;
        if self.heard >= 5.0 && !self.recorded {
            self.recorded = true;
            true
        } else {
            false
        }
    }
}

pub(super) fn read_repeat(directory: &std::path::Path) -> usize {
    use std::io::Read;
    let mut value = String::new();
    if let Ok(file) = std::fs::File::open(directory.join("repeat.txt")) {
        let _ = file.take(16).read_to_string(&mut value);
    }
    match value.as_str() {
        "all" => 1,
        "one" => 2,
        _ => 0,
    }
}

pub(super) fn read_lyrics_visible(directory: &std::path::Path) -> bool {
    use std::io::Read;
    let mut value = String::new();
    if let Ok(file) = std::fs::File::open(directory.join("lyrics-visible.txt")) {
        let _ = file.take(16).read_to_string(&mut value);
    }
    value != "false"
}

#[derive(serde::Deserialize)]
struct Checkpoint {
    queue: Queue,
    position: f64,
    duration: f64,
    #[serde(default)]
    partial: bool,
}
pub(super) struct ResumePoint {
    pub generation: u64,
    pub position: f64,
    pub duration: f64,
}
impl Backend {
    pub(super) async fn initialize_session(self: &Arc<Self>) -> Result<(), String> {
        // Initialization must not supersede a user action received during disk I/O.
        let intent = self.playback.load(Ordering::Acquire);
        let initial = self.owner.shared_snapshot();
        let account = self.api.session_generation();
        if let Some(saved) = self.session.read().await {
            let saved: Checkpoint =
                serde_json::from_str(&saved).map_err(|_| "Не удалось прочитать очередь")?;
            if self.playback.load(Ordering::Acquire) != intent
                || self.api.session_generation() != account
                || initial.queue.is_some()
            {
                return Ok(());
            }
            if self
                .owner
                .replace_if_current(
                    initial.queue_generation,
                    initial.playback_generation,
                    saved.queue,
                )
                .is_some()
            {
                let snapshot = self.owner.shared_snapshot();
                let position = if saved.duration > 0.0 && saved.position >= saved.duration - 0.5 {
                    0.0
                } else {
                    saved.position
                };
                *self.restored.lock().unwrap() = Some(ResumePoint {
                    generation: snapshot.playback_generation,
                    position,
                    duration: saved.duration,
                });
                if let Some(item) = snapshot
                    .queue
                    .as_ref()
                    .and_then(|q| q.items.get(snapshot.index))
                {
                    self.now(item, snapshot.playback_generation);
                }
                self.queue();
                #[cfg(target_os = "linux")]
                self.media_resume_point(snapshot.playback_generation, position, saved.duration);
                self.play_state(snapshot.playback_generation,
                    json!({"position":position,"duration":saved.duration,"active":false,"paused":true,"buffering":false,"resolving":false,"playerStatus":"","restoredPartial":saved.partial}),
                );
            }
        }
        Ok(())
    }
    pub(super) async fn save_checkpoint(&self) -> Result<(), String> {
        // Serialize both snapshot creation and the write. An old state event may
        // otherwise finish writing after a newer queue selection.
        let _guard = self.checkpoint_gate.lock().await;
        if self.multi.is_guest() {
            return Ok(());
        }
        let snapshot = self.owner.shared_snapshot();
        let player = self.player.snapshot().await;
        if !self.owner.matches_snapshot(&snapshot) {
            return Ok(());
        }
        if let Some(queue) = &snapshot.queue {
            let (position, duration) = {
                let restored = self.restored.lock().unwrap();
                let (position, duration) =
                    if snapshot.player_generation == Some(self.player.generation()) {
                        (player.position, player.duration)
                    } else if let Some(point) = restored
                        .as_ref()
                        .filter(|p| p.generation == snapshot.playback_generation)
                    {
                        (point.position, point.duration)
                    } else {
                        return Ok(());
                    };
                (position, duration)
            };
            self.session
                .save_native(queue, snapshot.index, position, duration)
                .await
        } else {
            self.session.save(None).await
        }
    }
    pub(super) fn observe_playback(
        self: &Arc<Self>,
        value: &neisora_player::player::PlayerState,
        generation: u64,
        item: Option<&Item>,
    ) {
        if value.active && value.duration > 0.0 {
            self.upgrade_cover(value.duration);
        }
        let record = self.history_progress.lock().unwrap().observe(
            generation,
            value.active && !value.paused && !value.buffering && value.duration > 0.0,
        );
        if record {
            if let Some(item) = item.cloned() {
                let backend = self.clone();

                self.runtime.spawn(async move {
                    if backend
                        .history
                        .record(item, format!("qt-{}-{generation}", std::process::id()))
                        .await
                        .is_ok()
                    {
                        let history_visible = backend.navigation.lock().unwrap().showing_history();
                        if history_visible {
                            let request = backend.page.load(Ordering::Acquire);
                            let _ = backend
                                .clone()
                                .load_feed("history", json!({}), request)
                                .await;
                        }
                    }
                });
            }
        }
        let save = {
            let mut clock = self.checkpoint_clock.lock().unwrap();
            if clock.0.elapsed().as_secs() >= 20 || clock.1 != value.paused {
                *clock = (std::time::Instant::now(), value.paused);
                true
            } else {
                false
            }
        };
        if save {
            let backend = self.clone();
            self.runtime.spawn(async move {
                let _ = backend.save_checkpoint().await;
            });
        }
    }
    pub(super) async fn reconnect_radio(
        self: &Arc<Self>,
        mut saved: QueueSnapshot,
        intent: u64,
    ) -> Result<bool, String> {
        let account = self.api.session_generation();
        let Some(mut queue) = saved.queue.take() else {
            return Ok(false);
        };
        let Some(track) = queue.items.get(saved.index) else {
            return Ok(false);
        };
        let radio = queue.context["playlistId"].as_str();
        let local = track.source.as_deref() == Some("local");
        if local && radio.is_none() {
            queue.dynamic = false;
        } else {
            let endpoint = if local {
                json!({"watchPlaylistEndpoint":{"playlistId":radio}})
            } else {
                let mut endpoint = json!({"watchEndpoint":{"videoId":track.id}});
                if let Some(id) = radio {
                    endpoint["watchEndpoint"]["playlistId"] = json!(id);
                }
                endpoint
            };
            let page = self.api.next(endpoint).await;
            if self.playback.load(Ordering::Acquire) != intent
                || self.api.session_generation() != account
            {
                return Ok(false);
            }
            let Some(refreshed) = page
                .ok()
                .and_then(|page| reconnect_tail(queue, saved.index, &page))
            else {
                if self.owner.queue_generation() == saved.queue_generation {
                    self.play_state(saved.playback_generation, json!({
                        "notice":"Не удалось продолжить микс. Очередь сохранена. Проверь подключение и повтори попытку."
                    }));
                }
                return Ok(false);
            };
            queue = refreshed;
        }
        saved.index = queue.selected;
        saved.queue = Some(queue);
        // Keep the paused checkpoint and generation until Play/Next/selection
        // actually starts. Reject edits or a newer selection during the request.
        if self.playback.load(Ordering::Acquire) != intent
            || self.api.session_generation() != account
            || !self.owner.restore_queue_if_current(
                saved.queue_generation,
                saved.playback_generation,
                saved,
            )
        {
            return Ok(false);
        }
        self.queue();
        Ok(self.playback.load(Ordering::Acquire) == intent
            && self.api.session_generation() == account)
    }

    pub(super) async fn resume(self: &Arc<Self>, intent: u64) -> Result<(), String> {
        let snapshot = self.owner.shared_snapshot();
        let index = snapshot.index;
        let generation = snapshot.playback_generation;
        if restored_radio(&snapshot) {
            if !self.reconnect_radio(snapshot.into_owned(), intent).await? {
                return Ok(());
            }
        } else {
            drop(snapshot);
        }
        let position = self
            .restored
            .lock()
            .unwrap()
            .as_ref()
            .filter(|p| p.generation == generation)
            .map_or(0.0, |p| p.position);
        let request = self.owner.select(index);
        if let Some(request) = request {
            self.execute_at(QueueAction::Play(Box::new(request)), intent, position)
                .await?;
            let mut point = self.restored.lock().unwrap();
            if point.as_ref().is_some_and(|p| p.generation == generation) {
                point.take();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_radio_next_uses_fresh_anchor_and_keeps_manual_repeats() {
        let row = |id: &str, manual: bool, index: usize| {
            json!({
                "id":id,"title":"Track","subtitle":"","image":"","kind":"song",
                "endpoint":{"watchEndpoint":{"videoId":id,"index":index}},
                "play":null,"duration":"","selected":false,"manual":manual
            })
        };
        let saved: Queue = serde_json::from_value(json!({
            "title":"Saved","selected":0,"dynamic":true,"context":{"restored":true},
            "items":[row("test0000000",false,0),row("test0000001",true,1),
                     row("test0000001",true,2)]
        }))
        .unwrap();
        let page: Queue = serde_json::from_value(json!({
            "title":"Live","selected":0,"dynamic":true,"context":{"playlistId":"RDtest"},
            "items":[row("test0000000",false,42),row("test0000001",false,43),
                     row("test0000002",false,44),row("test0000002",false,45)]
        }))
        .unwrap();
        let owner = QueueOwner::default();
        owner.replace(saved.clone()).unwrap();
        let mut snapshot = owner.snapshot();
        assert!(restored_radio(&snapshot));
        let queue = reconnect_tail(saved, 0, &page).unwrap();
        assert_eq!(queue.items.len(), 4);
        assert!(queue.items[1].manual && queue.items[2].manual);
        assert_eq!(queue.items[3].id, "test0000002");
        assert_eq!(queue.items[3].queue_position, Some(43));
        snapshot.queue = Some(queue);
        assert!(owner.restore_queue_if_current(
            snapshot.queue_generation,
            snapshot.playback_generation,
            snapshot,
        ));
        assert!(!restored_radio(&owner.snapshot()));
        let QueueAction::Play(play) = owner.advance(AdvanceReason::ExplicitSkip, RepeatMode::One)
        else {
            panic!("expected the first manual occurrence")
        };
        assert_eq!(play.item.id, "test0000001");
        assert!(play.radio_skip.is_none());
        let next = || match owner.advance(AdvanceReason::ExplicitSkip, RepeatMode::Off) {
            QueueAction::Play(play) => play,
            _ => panic!("missing radio successor"),
        };
        assert!(next().radio_skip.is_none());
        let target = next();
        assert_eq!(target.item.id, "test0000002");
        let skip = target.radio_skip.unwrap();
        assert_eq!(skip.video_id, "test0000000");
        assert_eq!(skip.queue_position, 42);
        assert_eq!(skip.endpoint, target.item.endpoint);
        assert_eq!(skip.context["playlistId"], "RDtest");
    }
}
