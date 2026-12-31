use super::*;
use neisora_player::media::{self, Command};
impl Backend {
    pub(super) fn media_queue(&self) -> neisora_player::queue_owner::QueueSnapshot<Arc<Queue>> {
        let mut state = self
            .media_state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let queue = self.owner.shared_snapshot();
        let new_playback = self
            .media_generation
            .swap(queue.playback_generation, Ordering::AcqRel)
            != queue.playback_generation;
        if let Some(item) = queue.queue.as_ref().and_then(|q| q.items.get(queue.index)) {
            // Replaying the same ID is another playback attempt. Until it opens,
            // the old entry's Playing status/clock do not belong to this request.
            // Queue edits keep the playback generation and retain its position.
            if new_playback || state.id != item.id {
                state.position = 0.0;
                state.duration = 0.0;
                state.active = false;
                state.paused = true;
            }
            if state.id != item.id {
                state.cover.clear();
            }
            state.id = item.id.clone();
            state.title = item.title.clone();
            state.artist = item
                .subtitle
                .split('•')
                .next()
                .unwrap_or_default()
                .trim()
                .into();
            state.can_next = queue.queue.as_ref().is_some_and(|q| {
                queue.index + 1 < q.items.len()
                    || q.continuation.is_some()
                    || storage::restored_radio(&queue)
                    || !q.dynamic && self.repeat.load(Ordering::Acquire) == 1
            });
            state.can_previous = true;
        } else {
            let volume = state.volume;
            *state = Default::default();
            state.volume = volume;
        }
        state.repeat = ["off", "all", "one"][self.repeat.load(Ordering::Acquire)].into();
        queue
    }
    pub(super) fn media_playback(
        &self,
        generation: u64,
        player: &neisora_player::player::PlayerState,
    ) {
        let mut state = self
            .media_state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.media_generation.load(Ordering::Acquire) != generation
            || self.owner.playback_generation() != generation
        {
            return;
        }
        state.position = player.position;
        state.duration = player.duration;
        state.volume = player.volume;
        state.paused = player.paused;
        state.active = player.active;
    }
    pub(super) fn media_resume_point(&self, generation: u64, position: f64, duration: f64) {
        let mut state = self
            .media_state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.media_generation.load(Ordering::Acquire) != generation
            || self.owner.playback_generation() != generation
        {
            return;
        }
        state.position = position;
        state.duration = duration;
        state.active = false;
        state.paused = true;
    }
    pub(super) fn media_volume(&self, volume: f64) {
        self.media_state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .volume = volume;
    }
    pub(super) fn start_media(self: &Arc<Self>) -> Result<(), String> {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        media::start(self.media_state.clone(), sender)?;
        let backend = self.clone();
        self.runtime.spawn(async move {
            while let Some(command) = receiver.recv().await {
                let intent = match command {
                    Command::Raise => {
                        publish(json!({"type":"window","action":"raise"}));
                        continue;
                    }
                    Command::Quit => {
                        publish(json!({"type":"window","action":"quit"}));
                        continue;
                    }
                    Command::PlayPause => json!({"action":"toggle"}),
                    Command::Next => json!({"action":"next"}),
                    Command::Previous => json!({"action":"previous"}),
                    Command::Seek(value) => json!({"action":"seek","value":value,"generation":backend.owner.playback_generation().to_string()}),
                    Command::Volume(value) => json!({"action":"volume","value":value}),
                    Command::Play => {
                        let player = backend.player.snapshot().await;
                        if player.active && !player.paused {
                            continue;
                        }
                        json!({"action":"toggle"})
                    }
                    Command::Pause => {
                        if backend.multi.is_guest() {
                            backend.multi.suspended.store(true,Ordering::Release);
                            backend.multi.patch(json!({"suspended":true}));
                        }
                        let _ = backend.player.control("pause".into(), None).await;
                        continue;
                    }
                    Command::Stop => json!({"action":"stop"}),
                    Command::Repeat(value) => {
                        json!({"action":"repeat-mode","mode":match value.as_str(){"Playlist"=>"all","Track"=>"one",_=>"off"}})
                    }
                };
                // System controls enter the same validated intent path as QML.
                if let Ok(bytes) = serde_json::to_vec(&intent) {
                    dispatch(bytes.as_ptr().cast(), bytes.len());
                }
            }
        });
        Ok(())
    }
}
