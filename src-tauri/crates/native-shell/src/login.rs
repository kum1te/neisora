//! Temporary, isolated authentication process. No cookie values are logged.
use std::process::Stdio;
use tokio::io::AsyncReadExt;

struct ProcessGroup(Option<u32>);
impl ProcessGroup {
    fn terminate(&mut self) {
        if let Some(pid) = self.0.take() {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
    }
}
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        // The helper is in its own process group; close its WebKit descendants
        // as well on success, cancellation, timeout, or parent shutdown.
        self.terminate();
    }
}

pub async fn session(mut cancelled: tokio::sync::watch::Receiver<bool>) -> Result<String, String> {
    if *cancelled.borrow() {
        return Err("Вход отменён".into());
    }
    let executable = std::env::current_exe()
        .map_err(|_| "Не найден каталог приложения")?
        .parent()
        .ok_or("Не найден каталог приложения")?
        .join("neisora-login");
    let mut child = tokio::process::Command::new(executable)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| {
            "Не удалось открыть вход Google. Установи компонент neisora-login и WebKitGTK."
        })?;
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
    group.terminate();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await;
    result
}
