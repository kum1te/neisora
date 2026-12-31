//! Process-scoped host for the shared command adapter. See mobile/native/neisora.h.
use std::{ffi::c_char, path::Path, sync::OnceLock};

type Dispatch = extern "C" fn(*const c_char, usize);
type Serve = extern "C" fn(Dispatch) -> i32;
type Publish = extern "C" fn(*const u8, usize);
static HOST: OnceLock<Publish> = OnceLock::new();

pub(super) fn allowed(action: &str) -> bool {
    matches!(
        action,
        "initialize"
            | "home"
            | "overview"
            | "artwork"
            | "search"
            | "browse"
            | "more-feed"
            | "library"
            | "liked"
            | "history"
            | "mixes"
            | "local"
            | "more-local"
            | "scan-local"
            | "play"
            | "toggle"
            | "stop"
            | "previous"
            | "next"
            | "seek"
            | "volume"
            | "repeat-mode"
            | "shuffle"
            | "select"
            | "enqueue"
            | "more-queue"
            | "move-queued"
            | "remove-queued"
            | "clear-following"
            | "undo-queue"
            | "sleep"
            | "lyrics"
            | "lyrics-visibility"
            | "lyric-offset"
            | "like"
            | "refresh"
            | "back"
            | "forward"
            | "dismiss-notice"
    )
}

pub(super) fn publish(bytes: &[u8]) {
    if let Some(send) = HOST.get() {
        send(bytes.as_ptr(), bytes.len());
    }
}

/// # Safety
/// The native host supplies a readable UTF-8 private directory slice and
/// process-lifetime callbacks. Never expose this entry point to remote content.
#[no_mangle]
pub unsafe extern "C" fn neisora_mobile_run(
    root: *const u8,
    length: usize,
    run: Option<Serve>,
    send: Option<Publish>,
) -> i32 {
    let (Some(run), Some(send)) = (run, send) else {
        return 1;
    };
    if root.is_null() || !(1..=4096).contains(&length) {
        return 1;
    }
    let bytes = unsafe { std::slice::from_raw_parts(root, length) };
    let Ok(path) = std::str::from_utf8(bytes) else {
        return 1;
    };
    let directory = Path::new(path);
    if !directory.is_absolute() || path.contains('\0') || !directory.is_dir() {
        return 1;
    }
    if HOST.set(send).is_err() {
        return 2;
    }
    match super::run_backend(
        directory.join("local.kumite.vesper"),
        Vec::new(),
        false,
        true,
        || run(super::dispatch),
    ) {
        Ok(()) => 0,
        Err(_) => 3,
    }
}
