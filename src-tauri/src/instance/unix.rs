//! Tauri UI adapter for the framework-neutral profile activation endpoint.
use neisora_core::platform::ProfileInstance;
pub use neisora_core::platform::ProfileLock;
use std::os::unix::net::UnixDatagram;
use std::{io, path::Path};
use tauri::Manager;

pub struct Instance {
    _owner: ProfileInstance,
    socket: Option<UnixDatagram>,
}
impl Instance {
    pub fn acquire(directory: &Path) -> io::Result<Option<Self>> {
        let Some(mut owner) = ProfileInstance::acquire(directory)? else {
            return Ok(None);
        };
        let socket = owner
            .take_socket()
            .ok_or_else(|| io::Error::other("Не удалось получить activation socket"))?;
        Ok(Some(Self {
            _owner: owner,
            socket: Some(socket),
        }))
    }
    pub fn listen(&mut self, app: tauri::AppHandle) {
        let socket = self
            .socket
            .take()
            .expect("Instance listener already started");
        tauri::async_runtime::spawn(async move {
            let Ok(socket) = tokio::net::UnixDatagram::from_std(socket) else {
                return;
            };
            let mut message = [0; 2];
            while let Ok(size) = socket.recv(&mut message).await {
                // Only one fixed activation byte is accepted. No arguments, URLs or commands.
                if size == 1 && message[0] == 1 {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.unminimize();
                        let _ = window.set_focus();
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn second_instance_only_sends_activation_and_owner_cleans_endpoint() {
        let dir = std::env::temp_dir().join(format!("neisora-activation-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = Instance::acquire(&dir).unwrap().unwrap();
        assert_eq!(
            std::fs::metadata(dir.join("instance.sock"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert!(Instance::acquire(&dir).unwrap().is_none());
        let mut message = [0; 2];
        assert_eq!(
            first.socket.as_ref().unwrap().recv(&mut message).unwrap(),
            1
        );
        assert_eq!(message[0], 1);
        drop(first);
        assert!(!dir.join("instance.sock").exists());
        assert!(Instance::acquire(&dir).unwrap().is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
