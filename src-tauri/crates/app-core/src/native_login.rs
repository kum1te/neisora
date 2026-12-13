//! Temporary, isolated authentication process. No cookie values are logged.
use std::process::Stdio;
use tokio::io::AsyncReadExt;

#[cfg(unix)]
struct ProcessGroup(Option<u32>);
#[cfg(unix)]
impl ProcessGroup {
    fn terminate(&mut self) {
        if let Some(pid) = self.0.take() {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
    }
}
#[cfg(unix)]
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        // The helper is in its own process group; close its WebKit descendants
        // as well on success, cancellation, timeout, or parent shutdown.
        self.terminate();
    }
}

pub async fn session(cancelled: tokio::sync::watch::Receiver<bool>) -> Result<String, String> {
    localized_session(cancelled, false).await
}
pub async fn localized_session(
    mut cancelled: tokio::sync::watch::Receiver<bool>,
    english: bool,
) -> Result<String, String> {
    if *cancelled.borrow() {
        return Err("Вход отменён".into());
    }
    let executable = std::env::current_exe()
        .map_err(|_| "Не найден каталог приложения")?
        .parent()
        .ok_or("Не найден каталог приложения")?
        .join(format!("neisora-login{}", std::env::consts::EXE_SUFFIX));
    let mut command = tokio::process::Command::new(executable);
    #[cfg(unix)]
    command.process_group(0);
    // Keep WebView2 data outside the installation, including on runtimes
    // without private controller support. The parent owns cleanup on cancel.
    #[cfg(windows)]
    let profile = {
        let dir = tempfile::Builder::new()
            .prefix("neisora-signin-")
            .tempdir()
            .map_err(|_| "Не удалось создать временный профиль")?;
        crate::platform::private_directory(dir.path())
            .map_err(|_| "Не удалось защитить временный профиль")?;
        command
            .creation_flags(0x08000000)
            .env("NEISORA_LOGIN_DATA", dir.path())
            .env("WEBVIEW2_USER_DATA_FOLDER", dir.path());
        dir
    };
    let mut child = command
        .env("NEISORA_LANGUAGE", if english { "en" } else { "ru" })
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "Не удалось открыть вход Google. Установи компонент neisora-login.")?;
    #[cfg(unix)]
    let mut group = ProcessGroup(Some(child.id().ok_or("Не удалось запустить вход Google")?));
    let mut pipe = child
        .stdout
        .take()
        .ok_or("Не удалось создать канал входа")?;
    let transfer = async {
        let mut header = [0u8; 4];
        pipe.read_exact(&mut header)
            .await
            .map_err(|_| "Вход отменён или не завершён")?;
        let length = u32::from_le_bytes(header) as usize;
        if length == 0 || length > 1024 * 1024 + 2048 {
            return Err("Ответ окна входа слишком большой".into());
        }
        let mut bytes = vec![0; length];
        pipe.read_exact(&mut bytes)
            .await
            .map_err(|_| "Не удалось получить сессию")?;
        let mut response: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| "Некорректный ответ окна входа")?;
        if response["protocol"] != 1 {
            return Err("Несовместимая версия окна входа".into());
        }
        response["cookies"]
            .take()
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "В ответе нет сессии YouTube".into())
    };
    let result = tokio::select! {
        biased;
        _ = cancelled.changed() => Err("Вход отменён".to_owned()),
        result = tokio::time::timeout(std::time::Duration::from_secs(610), transfer) => {
            result.unwrap_or_else(|_| Err("Время ожидания входа Google истекло".to_owned()))
        }
    };
    // Clean up before reaping the group leader, preventing PID reuse between
    // group termination and wait. Cancellation returns only after this wait.
    #[cfg(unix)]
    group.terminate();
    #[cfg(windows)]
    let _ = child.start_kill();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await;
    #[cfg(windows)]
    drop(profile);
    result
}
