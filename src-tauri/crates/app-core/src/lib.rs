//! Tauri-independent application services shared by desktop shells.
//!
//! Keep provider state, response parsing, account-bound playlist mutations,
//! bounded networking and private storage here. UI frameworks should adapt to
//! these APIs rather than own the domain logic.

pub mod api;
pub mod appearance;
pub mod artwork;
pub mod auth;
pub mod catalog;
pub mod diagnostics;
pub mod history;
pub mod karaoke;
pub mod library;
pub mod local_music;
pub mod lyric_choices;
pub mod lyrics;
pub mod model;
pub mod native_login;
pub mod network;
pub mod platform;
pub mod playlists;
pub mod queue;
pub mod search;
pub mod session;
pub mod sharing;
#[cfg(target_os = "linux")]
pub mod ui_migration;
pub mod wallpaper;

pub mod updates;
