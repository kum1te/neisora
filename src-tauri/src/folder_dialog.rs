//! Tauri desktop adapter for choosing a local music folder.

use std::path::PathBuf;

#[cfg(target_os = "linux")]
pub async fn choose(window: tauri::WebviewWindow) -> Result<Option<PathBuf>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .with_webview(move |webview| {
            use gtk::prelude::*;
            let parent = webview
                .inner()
                .toplevel()
                .and_then(|w| w.downcast::<gtk::Window>().ok());
            let dialog = gtk::FileChooserNative::new(
                Some("Папка с музыкой — neisora"),
                parent.as_ref(),
                gtk::FileChooserAction::SelectFolder,
                Some("Подключить"),
                Some("Отмена"),
            );
            if let Some(folder) = dirs::audio_dir()
                .filter(|p| p.is_dir())
                .or_else(dirs::home_dir)
            {
                dialog.set_current_folder(folder);
            }
            dialog.set_modal(true);
            dialog.set_local_only(true);
            let keep_alive = std::rc::Rc::new(std::cell::RefCell::new(Some(dialog.clone())));
            let sender = std::cell::RefCell::new(Some(tx));
            dialog.connect_response(move |dialog, response| {
                if let Some(tx) = sender.borrow_mut().take() {
                    let _ = tx.send(if response == gtk::ResponseType::Accept {
                        dialog.filename()
                    } else {
                        None
                    });
                }
                dialog.destroy();
                keep_alive.borrow_mut().take();
            });
            dialog.show();
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|_| "Выбор папки отменён".into())
}

#[cfg(windows)]
pub async fn choose(window: tauri::WebviewWindow) -> Result<Option<PathBuf>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let parent = window.clone();
    window
        .run_on_main_thread(move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Папка с музыкой")
                .set_parent(&parent);
            if let Some(folder) = dirs::audio_dir() {
                dialog = dialog.set_directory(folder);
            }
            let _ = tx.send(dialog.pick_folder());
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|_| "Выбор папки отменён".into())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn choose(_: tauri::WebviewWindow) -> Result<Option<PathBuf>, String> {
    Err("Выбор папок на этой платформе пока не поддерживается".into())
}
