//! Mobile static library entry point. Desktop builds keep the Qt executable.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[path = "../../qt-shell/src/main.rs"]
mod shell;
