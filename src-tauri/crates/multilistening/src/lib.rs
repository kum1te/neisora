//! Ephemeral listening rooms. Only track identifiers and playback commands cross
//! the connection; media, provider credentials and local paths never do.
pub mod protocol;
pub mod sync;
pub mod trace;
pub mod transport;
