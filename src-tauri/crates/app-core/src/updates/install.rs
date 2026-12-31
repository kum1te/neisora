//! Installer handoff and bounded extraction. The helper is copied outside the
//! installation before replacement and only accepts publisher-signed packages.
use super::{signed, Available, Package};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub package: Package,
    pub path: PathBuf,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    schema: u32,
    package: Package,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    schema: u32,
    pub target: Target,
    pub available: Available,
    parent: u32,
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| "Не удалось прочитать данные обновления")?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Не удалось прочитать данные обновления")?;
    if bytes.len() as u64 > limit {
        return Err("Слишком большой файл обновления".into());
    }
    Ok(bytes)
}
pub fn detect() -> Option<Target> {
    let executable = std::env::current_exe().ok()?.canonicalize().ok()?;
    #[cfg(target_os = "linux")]
    if let (Some(image), Some(appdir)) = (std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"))
    {
        let image = PathBuf::from(image).canonicalize().ok()?;
        let appdir = PathBuf::from(appdir).canonicalize().ok()?;
        if executable.starts_with(appdir) && cfg!(target_arch = "x86_64") && image.is_file() {
            return Some(Target {
                package: Package::LinuxAppImage,
                path: image,
            });
        }
    }
    let dir = executable.parent()?;
    let marker: Marker =
        serde_json::from_slice(&read(&dir.join("neisora-install.json"), 1024).ok()?).ok()?;
    if marker.schema != 1 {
        return None;
    }
    let valid = match marker.package {
        Package::LinuxPortable => {
            cfg!(all(target_os = "linux", target_arch = "x86_64"))
                && executable.file_name()? == "neisora-qt"
        }
        Package::WindowsPortable | Package::WindowsInstaller => {
            cfg!(all(windows, target_arch = "x86_64")) && executable.file_name()? == "neisora.exe"
        }
        Package::MacArm => {
            cfg!(all(target_os = "macos", target_arch = "aarch64"))
                && executable.file_name()? == "neisora-qt"
        }
        Package::LinuxAppImage => false,
    };
    if !valid {
        return None;
    }
    #[cfg(windows)]
    let package = if dir.join("unins000.dat").is_file() {
        Package::WindowsInstaller
    } else {
        marker.package
    };
    #[cfg(not(windows))]
    let package = marker.package;
    let path = if package == Package::MacArm {
        dir.parent()?.parent()?.to_path_buf()
    } else {
        dir.to_path_buf()
    };
    Some(Target { package, path })
}
pub fn preferred() -> Package {
    if cfg!(windows) {
        Package::WindowsInstaller
    } else if cfg!(target_os = "macos") {
        Package::MacArm
    } else {
        Package::LinuxAppImage
    }
}
fn safe_id(id: &str) -> bool {
    id.starts_with("job-")
        && (8..=96).contains(&id.len())
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}
fn update_guard(profile: &Path) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(profile.join("update.guard"))
        .map_err(|_| "Не удалось проверить состояние установки".to_owned())
}
/// Keep a normal second launch out while files are being replaced. The new
/// version may start only with its matching handoff ID and installation path.
pub fn may_start(profile: &Path, updated: Option<&str>, version: &str) -> Result<bool, String> {
    let guard = update_guard(profile)?;
    match guard.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => {
            let Some(id) = updated.filter(|id| safe_id(id)) else {
                return Ok(false);
            };
            let directory = profile.join("updates").join(id);
            if !directory.join("executed").is_file() {
                return Ok(false);
            }
            let job: Job = serde_json::from_slice(&read(&directory.join("job.json"), 16384)?)
                .map_err(|_| "Некорректное задание обновления")?;
            Ok(job.available.version == version
                && detect().is_some_and(|target| {
                    target.package == job.target.package && target.path == job.target.path
                }))
        }
        Err(_) => Err("Не удалось проверить состояние установки".into()),
    }
}
pub fn acknowledge(profile: &Path, id: &str, current: &str) -> Result<(), String> {
    if !safe_id(id) {
        return Err("Некорректное подтверждение обновления".into());
    }
    let dir = profile.join("updates").join(id);
    let job: Job = serde_json::from_slice(&read(&dir.join("job.json"), 16384)?)
        .map_err(|_| "Некорректное подтверждение обновления")?;
    if job.schema != 1 || job.available.version != current {
        return Err("Некорректная версия обновления".into());
    }
    crate::api::private_write(&dir.join("ready"), b"ready")
}
pub fn staging(profile: &Path) -> Result<tempfile::TempDir, String> {
    let parent = profile.join("updates");
    std::fs::create_dir_all(&parent).map_err(|_| "Не удалось подготовить обновление")?;
    crate::platform::private_directory(&parent).map_err(|_| "Не удалось подготовить обновление")?;
    tempfile::Builder::new()
        .prefix("job-")
        .tempdir_in(parent)
        .map_err(|_| "Не удалось подготовить обновление".into())
}
pub struct Pending {
    directory: tempfile::TempDir,
}
impl Pending {
    pub fn new(
        directory: tempfile::TempDir,
        target: Target,
        available: Available,
    ) -> Result<Self, String> {
        let parent = target
            .path
            .parent()
            .ok_or("Некорректный каталог приложения")?;
        let _permission_probe = tempfile::Builder::new()
            .prefix(".neisora-check-")
            .tempdir_in(parent)
            .map_err(|_| "Нет прав на обновление. Установи новую версию вручную.")?;
        let helper = std::env::current_exe()
            .map_err(|_| "Не найден помощник обновления")?
            .parent()
            .ok_or("Не найден помощник обновления")?
            .join(if cfg!(windows) {
                "neisora-update.exe"
            } else {
                "neisora-update"
            });
        if !helper.is_file() {
            return Err("Для этой сборки нужно обновление вручную".into());
        }
        let copy = directory.path().join(if cfg!(windows) {
            "install-helper.exe"
        } else {
            "install-helper"
        });
        std::fs::copy(helper, &copy).map_err(|_| "Не удалось подготовить помощник обновления")?;
        let job = Job {
            schema: 1,
            target,
            available,
            parent: std::process::id(),
        };
        let bytes = serde_json::to_vec(&job).map_err(|_| "Не удалось подготовить обновление")?;
        crate::api::private_write(&directory.path().join("job.json"), &bytes)?;
        Ok(Self { directory })
    }
    /// Called only after checkpointing and shutting down the old audio engine.
    pub fn launch(self) -> Result<(), String> {
        let helper = self.directory.path().join(if cfg!(windows) {
            "install-helper.exe"
        } else {
            "install-helper"
        });
        let mut command = Command::new(helper);
        command
            .arg("--job")
            .arg(self.directory.path().join("job.json"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .spawn()
            .map_err(|_| "Не удалось запустить помощник обновления")?;
        let started = Instant::now();
        loop {
            if self.directory.path().join("helper-ready").is_file() {
                break;
            }
            if child.try_wait().ok().flatten().is_some()
                || started.elapsed() > Duration::from_secs(8)
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Не удалось запустить помощник обновления".into());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.directory.keep();
        Ok(())
    }
}
fn file_hash(path: &Path) -> Result<(u64, String), String> {
    let mut input = std::fs::File::open(path).map_err(|_| "Пакет обновления отсутствует")?;
    let mut hash = Sha256::new();
    let mut count = 0u64;
    let mut buffer = [0; 65536];
    loop {
        let n = input
            .read(&mut buffer)
            .map_err(|_| "Не удалось проверить пакет обновления")?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > 2 * 1024 * 1024 * 1024 {
            return Err("Слишком большой пакет обновления".into());
        }
        hash.update(&buffer[..n]);
    }
    Ok((count, format!("{:x}", hash.finalize())))
}
fn archive_path(raw: &Path, root: &str) -> Result<PathBuf, String> {
    use std::path::Component;
    // Archive names use forward slashes. Windows treats a backslash as a
    // separator, so reject it before components() hides it inside a boundary.
    if raw.to_str().is_none_or(|name| name.contains('\\')) {
        return Err("Недопустимый путь в обновлении".into());
    }
    let mut parts = raw.components();
    if parts.next() != Some(Component::Normal(std::ffi::OsStr::new(root))) {
        return Err("Неожиданный каталог в обновлении".into());
    }
    let mut relative = PathBuf::new();
    for part in parts {
        let Component::Normal(name) = part else {
            return Err("Недопустимый путь в обновлении".into());
        };
        let name_text = name.to_str().ok_or("Недопустимый путь в обновлении")?;
        let stem = name_text
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(stem.as_bytes()[3], b'1'..=b'9'));
        if device {
            return Err("Недопустимый путь в обновлении".into());
        }
        if name_text.contains(['\\', ':'])
            || name_text.chars().any(char::is_control)
            || name_text.ends_with(['.', ' '])
        {
            return Err("Недопустимый путь в обновлении".into());
        }
        relative.push(name);
    }
    Ok(relative)
}
fn unpack(package: &Path, target: &Path, root: &str, zip: bool) -> Result<(), String> {
    const LIMIT: u64 = 4 * 1024 * 1024 * 1024;
    let mut count = 0u32;
    let mut total = 0u64;
    let mut seen = std::collections::HashSet::new();
    if zip {
        let file = std::fs::File::open(package).map_err(|_| "Не удалось открыть обновление")?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|_| "Некорректный архив обновления")?;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|_| "Некорректный архив обновления")?;
            let name = entry.name().map_err(|_| "Некорректный путь обновления")?;
            let relative = archive_path(Path::new(name.as_ref()), root)?;
            if relative.as_os_str().is_empty() {
                continue;
            }
            if entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
                return Err("Ссылки в архиве обновления запрещены".into());
            }
            count += 1;
            total = total
                .checked_add(entry.size())
                .ok_or("Слишком большой архив")?;
            if count > 50000 || total > LIMIT || !seen.insert(relative.clone()) {
                return Err("Некорректный архив обновления".into());
            }
            let dest = target.join(relative);
            if entry.is_dir() {
                std::fs::create_dir_all(dest).map_err(|_| "Не удалось распаковать обновление")?;
            } else {
                std::fs::create_dir_all(dest.parent().ok_or("Некорректный архив")?)
                    .map_err(|_| "Не удалось распаковать обновление")?;
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(dest)
                    .map_err(|_| "Не удалось распаковать обновление")?;
                let size = entry.size();
                if std::io::copy(&mut entry.by_ref().take(size + 1), &mut file)
                    .map_err(|_| "Не удалось распаковать обновление")?
                    != size
                {
                    return Err("Некорректный размер файла обновления".into());
                }
                file.sync_all()
                    .map_err(|_| "Не удалось сохранить обновление")?;
            }
        }
    } else {
        let file = std::fs::File::open(package).map_err(|_| "Не удалось открыть обновление")?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for entry in archive
            .entries()
            .map_err(|_| "Некорректный архив обновления")?
        {
            let mut entry = entry.map_err(|_| "Некорректный архив обновления")?;
            let relative = archive_path(
                &entry.path().map_err(|_| "Некорректный путь обновления")?,
                root,
            )?;
            if relative.as_os_str().is_empty() {
                continue;
            }
            let ty = entry.header().entry_type();
            if !ty.is_file() && !ty.is_dir() {
                return Err("Ссылки и специальные файлы в обновлении запрещены".into());
            }
            let size = entry.size();
            count += 1;
            total = total.checked_add(size).ok_or("Слишком большой архив")?;
            if count > 50000 || total > LIMIT || !seen.insert(relative.clone()) {
                return Err("Некорректный архив обновления".into());
            }
            let dest = target.join(relative);
            if ty.is_dir() {
                std::fs::create_dir_all(dest).map_err(|_| "Не удалось распаковать обновление")?;
            } else {
                std::fs::create_dir_all(dest.parent().ok_or("Некорректный архив")?)
                    .map_err(|_| "Не удалось распаковать обновление")?;
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&dest)
                    .map_err(|_| "Не удалось распаковать обновление")?;
                if std::io::copy(&mut entry.by_ref().take(size + 1), &mut file)
                    .map_err(|_| "Не удалось распаковать обновление")?
                    != size
                {
                    return Err("Некорректный размер файла обновления".into());
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let executable = entry.header().mode().unwrap_or(0) & 0o111 != 0;
                    file.set_permissions(std::fs::Permissions::from_mode(if executable {
                        0o755
                    } else {
                        0o644
                    }))
                    .map_err(|_| "Не удалось установить права обновления")?;
                }
                file.sync_all()
                    .map_err(|_| "Не удалось сохранить обновление")?;
            }
        }
    }
    Ok(())
}
fn launcher(target: &Target) -> PathBuf {
    match target.package {
        Package::LinuxAppImage => target.path.clone(),
        Package::WindowsInstaller | Package::WindowsPortable => target.path.join("neisora.exe"),
        Package::MacArm => target.path.join("Contents/MacOS/neisora-qt"),
        Package::LinuxPortable => target.path.join("neisora"),
    }
}
fn wait_parent(pid: u32) -> Result<(), String> {
    if pid == 0 || pid == std::process::id() {
        return Err("Некорректный процесс обновления".into());
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
        let handle = OpenProcess(0x00100000, 0, pid);
        if handle.is_null() {
            return Ok(());
        }
        let result = WaitForSingleObject(handle, 90000);
        CloseHandle(handle);
        if result != 0 {
            return Err("Плеер ещё работает. Обновление отложено.".into());
        }
    }
    #[cfg(unix)]
    {
        let start = Instant::now();
        while unsafe { libc::kill(pid as i32, 0) } == 0 {
            if start.elapsed() > Duration::from_secs(90) {
                return Err("Плеер ещё работает. Обновление отложено.".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}
fn start(target: &Target, dir: &Path) -> Result<bool, String> {
    let mut command = Command::new(launcher(target));
    let id = dir
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Некорректный каталог обновления")?;
    command
        .arg("--updated")
        .arg(id)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in [
        "APPIMAGE",
        "APPDIR",
        "OWD",
        "LD_LIBRARY_PATH",
        "DYLD_LIBRARY_PATH",
        "DYLD_FRAMEWORK_PATH",
        "QT_PLUGIN_PATH",
        "QML_IMPORT_PATH",
        "QML2_IMPORT_PATH",
        "QT_QPA_PLATFORM_PLUGIN_PATH",
    ] {
        command.env_remove(name);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(_) => return Ok(false),
    };
    let start = Instant::now();
    loop {
        if dir.join("ready").is_file() {
            return Ok(true);
        }
        if start.elapsed() > Duration::from_secs(40) {
            break;
        }
        // AppImage runtimes can delegate to another process. Keep waiting for
        // the application-level acknowledgement even if that parent exits.
        if child.try_wait().ok().flatten().is_some() && target.package != Package::LinuxAppImage {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(false)
}
fn swap(
    target: &Target,
    replacement: &Path,
    backup: &Path,
    check: impl FnOnce() -> Result<bool, String>,
) -> Result<bool, String> {
    std::fs::rename(&target.path, backup).map_err(|_| "Не удалось сохранить предыдущую версию")?;
    if std::fs::rename(replacement, &target.path).is_err() {
        let _ = std::fs::rename(backup, &target.path);
        return Err("Не удалось установить обновление".into());
    }
    let ready = check().unwrap_or(false);
    if !ready {
        let failed = replacement.with_extension("failed");
        std::fs::rename(&target.path, &failed)
            .map_err(|_| "Не удалось убрать неработающее обновление")?;
        std::fs::rename(backup, &target.path)
            .map_err(|_| "Не удалось восстановить предыдущую версию")?;
    }
    Ok(ready)
}
#[cfg(windows)]
fn copy_installation(source: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir(dest).map_err(|_| "Не удалось сохранить предыдущую версию")?;
    let mut pending = vec![(source.to_path_buf(), dest.to_path_buf())];
    let mut bytes = 0u64;
    let mut count = 0u32;
    while let Some((source, dest)) = pending.pop() {
        for entry in
            std::fs::read_dir(source).map_err(|_| "Не удалось сохранить предыдущую версию")?
        {
            let entry = entry.map_err(|_| "Не удалось сохранить предыдущую версию")?;
            let ty = entry
                .file_type()
                .map_err(|_| "Не удалось сохранить предыдущую версию")?;
            let target = dest.join(entry.file_name());
            count += 1;
            if count > 50000 {
                return Err("Слишком большой каталог приложения".into());
            }
            if ty.is_dir() {
                std::fs::create_dir(&target)
                    .map_err(|_| "Не удалось сохранить предыдущую версию")?;
                pending.push((entry.path(), target));
            } else if ty.is_file() {
                bytes = bytes.saturating_add(
                    entry
                        .metadata()
                        .map_err(|_| "Не удалось сохранить предыдущую версию")?
                        .len(),
                );
                if bytes > 4 * 1024 * 1024 * 1024 {
                    return Err("Слишком большой каталог приложения".into());
                }
                std::fs::copy(entry.path(), target)
                    .map_err(|_| "Не удалось сохранить предыдущую версию")?;
            } else {
                return Err("Установка содержит ссылки. Обнови приложение вручную.".into());
            }
        }
    }
    Ok(())
}
#[cfg(any(windows, target_os = "macos"))]
fn run_status(command: &mut Command, seconds: u64) -> Result<bool, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|_| "Не удалось запустить установщик")?;
    let start = Instant::now();
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|_| "Не удалось дождаться установщика")?
        {
            return Ok(status.success());
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
pub fn run(job_path: &Path) -> Result<(), String> {
    let directory = job_path
        .parent()
        .ok_or("Некорректное задание обновления")?
        .canonicalize()
        .map_err(|_| "Некорректное задание обновления")?;
    let id = directory
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| safe_id(s))
        .ok_or("Некорректное задание обновления")?;
    let job: Job = serde_json::from_slice(&read(job_path, 16384)?)
        .map_err(|_| "Некорректное задание обновления")?;
    if job.schema != 1
        || job.available.filename.contains(['/', '\\'])
        || job.available.filename.len() > 160
    {
        return Err("Некорректное задание обновления".into());
    }
    if job.available.filename
        != format!(
            "neisora-{}-{}",
            job.available.version,
            job.target.package.suffix()
        )
    {
        return Err("Пакет обновления не подходит этой установке".into());
    }
    let profile = directory
        .parent()
        .and_then(Path::parent)
        .ok_or("Некорректный профиль обновления")?;
    let update_guard = update_guard(profile)?;
    update_guard
        .try_lock()
        .map_err(|_| "Обновление уже выполняется")?;
    crate::api::private_write(&directory.join("helper-ready"), b"ready")?;
    // Prevent a second helper from applying the same job.
    let _lock = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("executed"))
        .map_err(|_| "Обновление уже выполняется")?;
    let metadata = read(&directory.join("manifest.json"), 128 * 1024)?;
    let file = signed::verify(&metadata, &job.available.version, &job.available.filename)?;
    let package = directory.join(&job.available.filename);
    let (size, digest) = file_hash(&package)?;
    if size != file.size || digest != file.sha256.to_lowercase() {
        return Err("Проверка целостности обновления не пройдена".into());
    }
    let target = &job.target;
    let parent = target
        .path
        .parent()
        .ok_or("Некорректный каталог приложения")?;
    if std::fs::symlink_metadata(&target.path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("Обновление через ссылку не поддерживается".into());
    }
    let stage = tempfile::Builder::new()
        .prefix(".neisora-install-")
        .tempdir_in(parent)
        .map_err(|_| "Нет прав на обновление. Установи новую версию вручную.")?;
    let replacement = stage.path().join("application");
    let backup = parent.join(format!(".neisora-backup-{id}"));
    if backup.exists() {
        return Err("Предыдущая копия обновления уже существует".into());
    }
    match target.package {
        Package::LinuxPortable | Package::WindowsPortable => {
            std::fs::create_dir(&replacement).map_err(|_| "Не удалось подготовить установку")?;
            unpack(
                &package,
                &replacement,
                &format!("neisora-{}", job.available.version),
                target.package == Package::WindowsPortable,
            )?;
            let staged = Target {
                package: target.package,
                path: replacement.clone(),
            };
            if !launcher(&staged).is_file() || !replacement.join("neisora-install.json").is_file() {
                return Err("Неполный комплект обновления".into());
            }
        }
        Package::LinuxAppImage => {
            std::fs::copy(&package, &replacement)
                .map_err(|_| "Не удалось подготовить обновление")?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&replacement, std::fs::Permissions::from_mode(0o755))
                    .map_err(|_| "Не удалось установить права обновления")?;
            }
        }
        Package::WindowsInstaller => {}
        Package::MacArm => {
            #[cfg(target_os = "macos")]
            {
                let mount = stage.path().join("volume");
                let attached = run_status(
                    Command::new("/usr/bin/hdiutil")
                        .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
                        .arg(&mount)
                        .arg(&package),
                    60,
                )?;
                if !attached {
                    return Err("Не удалось открыть обновление".into());
                }
                let copied = run_status(
                    Command::new("/usr/bin/ditto")
                        .arg(mount.join("neisora.app"))
                        .arg(&replacement),
                    180,
                );
                let _ = run_status(
                    Command::new("/usr/bin/hdiutil").arg("detach").arg(&mount),
                    30,
                );
                if !copied.unwrap_or(false) {
                    return Err("Не удалось подготовить обновление".into());
                }
                if !run_status(
                    Command::new("/usr/bin/codesign")
                        .args(["--verify", "--deep", "--strict"])
                        .arg(&replacement),
                    60,
                )? {
                    return Err("Проверка приложения не пройдена".into());
                }
            }
            #[cfg(not(target_os = "macos"))]
            return Err("Пакет обновления не подходит этой платформе".into());
        }
    }
    wait_parent(job.parent)?;
    let result = if target.package == Package::WindowsInstaller {
        #[cfg(windows)]
        {
            copy_installation(&target.path, &backup)?;
            let installed = run_status(
                Command::new(&package)
                    .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
                    .arg(format!("/DIR={}", target.path.display())),
                300,
            )
            .unwrap_or(false);
            let ready = installed && start(target, &directory).unwrap_or(false);
            if !ready {
                if target.path.exists() {
                    std::fs::rename(&target.path, stage.path().join("failed"))
                        .map_err(|_| "Не удалось убрать неработающее обновление")?;
                }
                std::fs::rename(&backup, &target.path)
                    .map_err(|_| "Не удалось восстановить предыдущую версию")?;
            }
            ready
        }
        #[cfg(not(windows))]
        {
            return Err("Пакет обновления не подходит этой платформе".into());
        }
    } else {
        swap(target, &replacement, &backup, || start(target, &directory))?
    };
    let status = if result { "updated" } else { "rolled_back" };
    let profile = directory
        .parent()
        .and_then(Path::parent)
        .ok_or("Некорректный профиль обновления")?;
    crate::api::private_write(
        &profile.join("update-result.json"),
        serde_json::to_string(&serde_json::json!({"state":status,"version":job.available.version}))
            .unwrap()
            .as_bytes(),
    )?;
    drop(update_guard);
    if !result {
        let _ = Command::new(launcher(target))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    // Keep the previous application for recovery. Downloaded packages contain
    // no profile data and can be removed after the helper exits on Windows.
    let _ = std::fs::remove_file(package);
    Ok(())
}
pub fn report_failure(job_path: &Path) {
    if let Some(profile) = job_path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
    {
        let _ = crate::api::private_write(
            &profile.join("update-result.json"),
            br#"{"state":"failed"}"#,
        );
        if let Ok(bytes) = read(job_path, 16384) {
            if let Ok(job) = serde_json::from_slice::<Job>(&bytes) {
                let _ = wait_parent(job.parent);
                let target = &job.target;
                let marker = if target.package == Package::MacArm {
                    target.path.join("Contents/MacOS/neisora-install.json")
                } else {
                    target.path.join("neisora-install.json")
                };
                if (marker.is_file() || target.package == Package::LinuxAppImage)
                    && launcher(target).is_file()
                {
                    let mut command = Command::new(launcher(target));
                    for key in [
                        "APPIMAGE",
                        "APPDIR",
                        "LD_LIBRARY_PATH",
                        "DYLD_LIBRARY_PATH",
                        "DYLD_FRAMEWORK_PATH",
                    ] {
                        command.env_remove(key);
                    }
                    let _ = command
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_start_is_blocked_while_an_update_owns_the_guard() {
        let dir = tempfile::tempdir().unwrap();
        assert!(may_start(dir.path(), None, "2.1.0").unwrap());
        let guard = update_guard(dir.path()).unwrap();
        guard.try_lock().unwrap();
        assert!(!may_start(dir.path(), None, "2.1.0").unwrap());
        assert!(!may_start(dir.path(), Some("../bad"), "2.1.0").unwrap());
        drop(guard);
        assert!(may_start(dir.path(), None, "2.1.0").unwrap());
    }
    #[test]
    fn windows_zip_extracts_files_and_rejects_symbolic_links() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join("package.zip");
        let target = temp.path().join("decoded");
        std::fs::create_dir(&target).unwrap();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("neisora-2.1.0/Тест/file.txt", options)
            .unwrap();
        zip.write_all(b"synthetic update").unwrap();
        std::fs::write(&package, zip.finish().unwrap().into_inner()).unwrap();
        unpack(&package, &target, "neisora-2.1.0", true).unwrap();
        assert_eq!(
            std::fs::read(target.join("Тест/file.txt")).unwrap(),
            b"synthetic update"
        );
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.add_symlink("neisora-2.1.0/link", "../../outside", options)
            .unwrap();
        std::fs::write(&package, zip.finish().unwrap().into_inner()).unwrap();
        assert!(unpack(&package, &target, "neisora-2.1.0", true).is_err());
        assert!(!temp.path().join("outside").exists());
    }
    #[test]
    fn rejects_paths_and_preserves_a_working_install_on_failed_start() {
        assert!(archive_path(Path::new("other/a"), "neisora-2.1.0").is_err());
        assert!(archive_path(Path::new("neisora-2.1.0/NUL.txt"), "neisora-2.1.0").is_err());
        assert!(archive_path(Path::new("neisora-2.1.0/COM1"), "neisora-2.1.0").is_err());
        assert!(archive_path(Path::new("neisora-2.1.0/../a"), "neisora-2.1.0").is_err());
        assert!(archive_path(Path::new("neisora-2.1.0/C:bad"), "neisora-2.1.0").is_err());
        assert!(archive_path(Path::new("neisora-2.1.0/a\\b"), "neisora-2.1.0").is_err());
        assert!(archive_path(Path::new(r"neisora-2.1.0\a\b"), "neisora-2.1.0").is_err());
        let dir = tempfile::tempdir().unwrap();
        let target = Target {
            package: Package::LinuxPortable,
            path: dir.path().join("installed"),
        };
        let replacement = dir.path().join("replacement");
        let backup = dir.path().join("backup");
        std::fs::create_dir(&target.path).unwrap();
        std::fs::write(target.path.join("version"), "old").unwrap();
        std::fs::create_dir(&replacement).unwrap();
        std::fs::write(replacement.join("version"), "new").unwrap();
        assert!(!swap(&target, &replacement, &backup, || Ok(false)).unwrap());
        assert_eq!(
            std::fs::read_to_string(target.path.join("version")).unwrap(),
            "old"
        );
        let replacement = dir.path().join("second");
        std::fs::create_dir(&replacement).unwrap();
        std::fs::write(replacement.join("version"), "new").unwrap();
        assert!(swap(&target, &replacement, &backup, || Ok(true)).unwrap());
        assert_eq!(
            std::fs::read_to_string(target.path.join("version")).unwrap(),
            "new"
        );
        assert_eq!(
            std::fs::read_to_string(backup.join("version")).unwrap(),
            "old"
        );
    }
}
