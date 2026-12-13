use neisora_core::platform::ProfileInstance;
pub use neisora_core::platform::ProfileLock;
use std::{io, path::Path};
use tauri::Manager;
pub struct Instance(ProfileInstance);
impl Instance {
    pub fn acquire(directory: &Path) -> io::Result<Option<Self>> {
        tauri::async_runtime::block_on(ProfileInstance::acquire(directory))
            .map(|instance| instance.map(Self))
    }
    pub fn listen(&mut self, app: tauri::AppHandle) {
        tauri::async_runtime::spawn(self.0.listener(move || {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_lock_is_exclusive_reusable_and_refuses_hardlinks() {
        let root =
            std::env::temp_dir().join(format!("neisora-windows-lock-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        crate::platform::private_directory(&root).unwrap();
        let lock = ProfileLock::acquire(&root).unwrap();
        assert!(
            matches!(ProfileLock::acquire(&root),Err(e) if e.kind()==io::ErrorKind::WouldBlock)
        );
        drop(lock);
        drop(ProfileLock::acquire(&root).unwrap());
        let target = root.join("untouched");
        std::fs::write(&target, b"original").unwrap();
        std::fs::remove_file(root.join("instance.lock")).unwrap();
        std::fs::hard_link(&target, root.join("instance.lock")).unwrap();
        assert!(ProfileLock::acquire(&root).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        std::fs::remove_dir_all(root).unwrap();
    }
}
