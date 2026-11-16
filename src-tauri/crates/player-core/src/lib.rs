//! Framework-neutral playback engine and its desktop integration seams.
//!
//! The Tauri and Slint shells own this service and adapt `PlayerEvents`; queue
//! ownership, stream extraction, timers and libmpv lifetimes stay here.

pub use neisora_core::{api, diagnostics, local_music, network, platform};

pub mod audio_output;
pub mod listening;
#[cfg(all(feature = "native-mpv", target_os = "linux"))]
pub mod media_relay;
pub mod mpv_ipc;
#[cfg(all(feature = "native-mpv", target_os = "linux"))]
pub mod native_mpv_ipc;
pub mod player;
pub mod player_events;
pub mod process;
pub mod queue_owner;
pub mod runtime;
pub mod sleep_timer;
pub mod visualizer;
pub mod youtube_extractor;

pub use player::Player;
