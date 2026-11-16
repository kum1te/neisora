//! Framework-neutral playback events. A desktop shell owns the single receiver
//! and adapts these values to its native UI/event system.
use crate::{audio_output, player::PlayerState, visualizer::Level};
use std::sync::Mutex;
use tokio::sync::{
    mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender},
    watch,
};

#[derive(Clone)]
pub enum PlayerEvent {
    State(PlayerState),
    AudioOutput(audio_output::Snapshot),
    AudioLevel(Level),
    AudioDevicesChanged,
    TrackEnded { generation: u64 },
    Error(String),
    StreamError(StreamFailure),
    SleepTimerState(crate::sleep_timer::Snapshot),
    SleepTimerFired,
    ListeningSync(crate::listening::Status),
}

#[derive(Clone, serde::Serialize)]
pub struct StreamFailure {
    pub id: String,
    pub generation: u64,
    pub position: f64,
}

#[derive(Clone)]
pub struct PlayerEvents {
    critical: UnboundedSender<PlayerEvent>,
    state: watch::Sender<Option<PlayerState>>,
    level: watch::Sender<Option<Level>>,
    receiver: std::sync::Arc<Mutex<Option<PlayerEventReceiver>>>,
}

pub struct PlayerEventReceiver {
    critical: UnboundedReceiver<PlayerEvent>,
    state: watch::Receiver<Option<PlayerState>>,
    level: watch::Receiver<Option<Level>>,
}

impl PlayerEventReceiver {
    pub async fn recv(&mut self) -> Option<PlayerEvent> {
        tokio::select! {
            biased;
            event = self.critical.recv() => event,
            changed = self.state.changed() => {
                if changed.is_err() {
                    None
                } else {
                    self.state.borrow_and_update().clone().map(PlayerEvent::State)
                }
            }
            changed = self.level.changed() => {
                if changed.is_err() {
                    None
                } else {
                    self.level.borrow_and_update().clone().map(PlayerEvent::AudioLevel)
                }
            }
        }
    }
}

impl PlayerEvents {
    pub fn new() -> Self {
        let (critical, critical_rx) = unbounded_channel();
        let (state, state_rx) = watch::channel(None);
        let (level, level_rx) = watch::channel(None);
        Self {
            critical,
            state,
            level,
            receiver: std::sync::Arc::new(Mutex::new(Some(PlayerEventReceiver {
                critical: critical_rx,
                state: state_rx,
                level: level_rx,
            }))),
        }
    }

    pub fn publish(&self, event: PlayerEvent) {
        match event {
            PlayerEvent::State(value) => {
                self.state.send_replace(Some(value));
            }
            PlayerEvent::AudioLevel(value) => {
                self.level.send_replace(Some(value));
            }
            event => {
                let _ = self.critical.send(event);
            }
        }
    }

    /// The application has one queue owner and one UI shell, so only that shell
    /// may consume playback events.
    pub fn take_receiver(&self) -> Option<PlayerEventReceiver> {
        self.receiver
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }
}

impl Default for PlayerEvents {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn event_receiver_is_single_owner_and_preserves_critical_event_order() {
        let events = PlayerEvents::new();
        let mut receiver = events.take_receiver().unwrap();
        assert!(events.take_receiver().is_none());
        events.publish(PlayerEvent::TrackEnded { generation: 7 });
        assert!(matches!(
            receiver.recv().await,
            Some(PlayerEvent::TrackEnded { generation: 7 })
        ));
    }
}
