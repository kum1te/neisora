//! Framework-neutral playback engine and its desktop integration seams.
//!
//! The Tauri and Slint shells own this service and adapt `PlayerEvents`; queue
//! ownership, stream extraction, timers and libmpv lifetimes stay here.

pub use neisora_core::{api, diagnostics, local_music, network, platform};

pub mod audio_output;
#[cfg(feature = "native-mpv")]
mod embedded_transport;
#[cfg(feature = "native-mpv")]
pub mod equalizer;
pub mod listening;
#[cfg(feature = "native-mpv")]
pub mod media_relay;
pub mod mpv_ipc;
#[cfg(feature = "native-mpv")]
use embedded_transport as transport;
#[cfg(not(feature = "native-mpv"))]
use mpv_ipc as transport;
#[cfg(feature = "native-mpv")]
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

#[cfg(all(target_os = "linux", feature = "linux-mpris"))]
pub mod media;
