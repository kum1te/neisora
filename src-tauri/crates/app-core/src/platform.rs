//! Filesystem and process primitives with explicit native security behavior.
use std::{io, path::Path};
#[cfg(windows)]
mod instance_windows;
#[cfg(windows)]
pub mod windows;
#[cfg(unix)]
pub fn effective_uid() -> u32 {
    unsafe { libc::geteuid() }
}
#[cfg(windows)]
pub use instance_windows::{ProfileInstance, ProfileLock};

/// Call before GTK or worker threads start, in the process hosting WebKit.
/// Qt rendering does not use this flag. Other GPUs retain WebKit defaults.
/// See https://bugs.webkit.org/show_bug.cgi?id=324551.
pub fn configure_webkit_graphics() {
    let mode = std::env::var("NEISORA_RENDERER").unwrap_or_else(|_| "auto".into());
    match mode.as_str() {
        "native" => std::env::remove_var("WEBKIT_DISABLE_DMABUF_RENDERER"),
        "safe" => std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
        _ if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
            && std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::path::Path::new("/sys/module/nvidia").exists() =>
        {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
        }
        _ => (),
    }
}
pub fn safe_webkit_renderer() -> bool {
    std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").is_ok_and(|v| v == "1")
}

/// Holds exclusive write ownership of a profile for the lifetime of a shell.
/// Keep the lock inode after drop so another process cannot lock a replacement
/// inode while this one is still owned.
#[cfg(unix)]
pub struct ProfileLock {
    _file: std::fs::File,
}

#[cfg(unix)]
impl ProfileLock {
    pub fn acquire(directory: &Path) -> io::Result<Self> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(directory.join("instance.lock"))?;
        let metadata = file.metadata()?;
        if !metadata.is_file()
            || metadata.nlink() != 1
            || metadata.uid() != unsafe { libc::geteuid() }
        {
            return Err(io::Error::other("Небезопасный файл блокировки профиля"));
        }
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        use std::os::fd::AsRawFd;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::WouldBlock {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "Профиль уже открыт в другом экземпляре neisora",
                ));
            }
            return Err(error);
        }
        Ok(Self { _file: file })
    }
}

/// Keep the directory open until bind/connect completes. On Linux the kernel
/// resolves this short alias to the same private socket even for deep profiles.
/// Only use it inside this process, never as a path passed to a child.
#[cfg(unix)]
pub struct SocketPath<'a> {
    path: std::borrow::Cow<'a, Path>,
    _parent: Option<std::fs::File>,
    #[cfg(any(target_os = "macos", test))]
    _alias: Option<tempfile::TempDir>,
}

#[cfg(unix)]
impl<'a> SocketPath<'a> {
    pub fn new(path: &'a Path) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        if path.as_os_str().len() >= 108 {
            use std::os::fd::AsRawFd;
            let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
            let dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let parent = std::fs::File::open(dir)?;
            let alias = std::path::PathBuf::from(format!("/proc/self/fd/{}", parent.as_raw_fd()))
                .join(name);
            return Ok(Self {
                path: alias.into(),
                _parent: Some(parent),
                #[cfg(test)]
                _alias: None,
            });
        }
        #[cfg(target_os = "macos")]
        if path.as_os_str().len() >= 104 {
            return Self::short_alias(path);
        }
        Ok(Self {
            path: path.into(),
            _parent: None,
            #[cfg(any(target_os = "macos", test))]
            _alias: None,
        })
    }

    // Darwin limits sun_path to 104 bytes. Bind and connect through a
    // short-lived directory link. The socket itself stays in the profile.
    #[cfg(any(target_os = "macos", test))]
    fn short_alias(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let dir = path
            .parent()
            .ok_or(io::ErrorKind::InvalidInput)?
            .canonicalize()?;
        let temp = tempfile::Builder::new()
            .prefix("neisora-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let link = temp.path().join("p");
        symlink(dir, &link)?;
        Ok(Self {
            path: link.join(name).into(),
            _parent: None,
            _alias: Some(temp),
        })
    }
    pub fn as_path(&self) -> &Path {
        self.path.as_ref()
    }
}

/// Owns one profile and its fixed local activation endpoint. A second launch
/// sends exactly one byte to the owner and returns `Ok(None)` without opening
/// another application window.
#[cfg(unix)]
pub struct ProfileInstance {
    _lock: ProfileLock,
    socket: Option<std::os::unix::net::UnixDatagram>,
    path: std::path::PathBuf,
}

#[cfg(unix)]
impl ProfileInstance {
    pub fn acquire(directory: &Path) -> io::Result<Option<Self>> {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixDatagram;

        let path = directory.join("instance.sock");
        let address = SocketPath::new(&path)?;
        let endpoint = address.as_path();
        let lock = match ProfileLock::acquire(directory) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                let socket = UnixDatagram::unbound()?;
                socket.set_write_timeout(Some(std::time::Duration::from_millis(100)))?;
                // The owner may still be binding after acquiring the lock.
                for _ in 0..20 {
                    if socket.send_to(&[1], endpoint).is_ok() {
                        return Ok(None);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                return Err(io::Error::other(
                    "neisora уже запущена, но окно пока не отвечает",
                ));
            }
            Err(error) => return Err(error),
        };

        use std::os::unix::fs::FileTypeExt;
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_socket() => std::fs::remove_file(&path)?,
            Ok(_) => return Err(io::Error::other("Путь сокета занят другим файлом")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        let socket = UnixDatagram::bind(endpoint)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        socket.set_nonblocking(true)?;
        Ok(Some(Self {
            _lock: lock,
            socket: Some(socket),
            path,
        }))
    }

    pub fn take_socket(&mut self) -> Option<std::os::unix::net::UnixDatagram> {
        self.socket.take()
    }
}

#[cfg(unix)]
impl Drop for ProfileInstance {
    fn drop(&mut self) {
        // The profile lock remains held until this endpoint has been removed.
        use std::os::unix::fs::FileTypeExt;
        if std::fs::symlink_metadata(&self.path).is_ok_and(|m| m.file_type().is_socket()) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(all(test, unix))]
mod profile_lock_tests {
    use super::{ProfileInstance, ProfileLock};

    fn test_dir(label: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "neisora-core-profile-lock-{label}-{}-{nonce}",
            std::process::id(),
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn lock_is_exclusive_and_inode_is_preserved_for_reuse() {
        let dir = test_dir("exclusive");
        let first = ProfileLock::acquire(&dir).unwrap();
        assert_eq!(
            ProfileLock::acquire(&dir).err().unwrap().kind(),
            std::io::ErrorKind::WouldBlock
        );
        drop(first);
        assert!(ProfileLock::acquire(&dir).is_ok());
        assert!(dir.join("instance.lock").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_symlink_and_hardlink_without_touching_the_target() {
        use std::os::unix::fs::symlink;

        let dir = test_dir("links");
        let target = dir.join("unrelated");
        std::fs::write(&target, b"untouched").unwrap();
        symlink(&target, dir.join("instance.lock")).unwrap();
        assert!(ProfileLock::acquire(&dir).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"untouched");
        std::fs::remove_file(dir.join("instance.lock")).unwrap();
        std::fs::hard_link(&target, dir.join("instance.lock")).unwrap();
        assert!(ProfileLock::acquire(&dir).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"untouched");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn activation_never_deletes_an_unrelated_file() {
        let dir = test_dir("occupied");
        let path = dir.join("instance.sock");
        std::fs::write(&path, b"keep").unwrap();
        assert!(ProfileInstance::acquire(&dir).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        std::fs::remove_file(&path).unwrap();
        let first = ProfileInstance::acquire(&dir).unwrap().unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, b"keep").unwrap();
        drop(first);
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn short_alias_is_private_and_disposable() {
        use std::os::unix::{fs::PermissionsExt, net::UnixDatagram};
        let dir = test_dir(&"ü".repeat(60));
        let path = dir.join("instance.sock");
        let alias = super::SocketPath::short_alias(&path).unwrap();
        let base = alias
            .as_path()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_owned();
        assert_eq!(
            std::fs::metadata(&base).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let socket = UnixDatagram::bind(alias.as_path()).unwrap();
        drop(alias);
        assert!(!base.exists());
        assert!(path.exists());
        let next = super::SocketPath::short_alias(&path).unwrap();
        UnixDatagram::unbound()
            .unwrap()
            .send_to(&[1], next.as_path())
            .unwrap();
        socket.set_nonblocking(true).unwrap();
        assert_eq!(socket.recv(&mut [0; 2]).unwrap(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn long_profile_path_keeps_activation_inside_profile() {
        let dir = test_dir(&"ю".repeat(55));
        assert!(dir.as_os_str().len() > 108);
        let mut first = ProfileInstance::acquire(&dir).unwrap().unwrap();
        assert!(dir.join("instance.sock").exists());
        assert!(ProfileInstance::acquire(&dir).unwrap().is_none());
        let mut message = [0; 2];
        assert_eq!(first.take_socket().unwrap().recv(&mut message).unwrap(), 1);
        assert_eq!(message, [1, 0]);
        drop(first);
        assert!(!dir.join("instance.sock").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn second_instance_sends_only_fixed_activation_byte_and_owner_cleans_endpoint() {
        use std::os::unix::fs::PermissionsExt;

        let dir = test_dir("activation");
        let mut first = ProfileInstance::acquire(&dir).unwrap().unwrap();
        assert_eq!(
            std::fs::metadata(dir.join("instance.sock"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert!(ProfileInstance::acquire(&dir).unwrap().is_none());
        let mut message = [0; 2];
        assert_eq!(first.take_socket().unwrap().recv(&mut message).unwrap(), 1);
        assert_eq!(message[0], 1);
        drop(first);
        assert!(!dir.join("instance.sock").exists());
        let released = ProfileLock::acquire(&dir).expect("profile lock should release with owner");
        drop(released);
        drop(ProfileInstance::acquire(&dir).unwrap().unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

pub fn private_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(windows)]
    {
        windows::private_directory(path)
    }
}
pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::rename(from, to)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        if unsafe {
            MoveFileExW(
                windows::wide(from).as_ptr(),
                windows::wide(to).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}
pub fn process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // kill(pid, 0) also succeeds for a zombie. Container PID 1 may leave
        // a terminated app unreaped; its abandoned IPC/cookie files are stale.
        // If /proc is unavailable, retain the conservative Unix behavior.
        #[cfg(target_os = "linux")]
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            if matches!(
                stat.rsplit_once(") ")
                    .and_then(|(_, fields)| fields.as_bytes().first()),
                Some(b'Z' | b'X')
            ) {
                return false;
            }
        }
        !(unsafe { libc::kill(pid as i32, 0) } == -1
            && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH))
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, STILL_ACTIVE},
            System::Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        };
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return io::Error::last_os_error().raw_os_error()
                != Some(ERROR_INVALID_PARAMETER as i32);
        }
        let mut code = 0;
        let ok = unsafe { GetExitCodeProcess(handle, &mut code) };
        unsafe { CloseHandle(handle) };
        ok == 0 || code == STILL_ACTIVE as u32
    }
}

#[allow(clippy::unnecessary_cast)] // statvfs f_fsid differs between Unix ABIs.
pub fn volume(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
            return None;
        }
        Some(unsafe { stat.assume_init() }.f_fsid as u64)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
        let mut root = vec![0u16; 32768];
        let mut serial = 0;
        if unsafe {
            GetVolumePathNameW(
                windows::wide(path).as_ptr(),
                root.as_mut_ptr(),
                root.len() as u32,
            )
        } == 0
        {
            return None;
        }
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                &mut serial,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        (ok != 0).then_some(serial as u64)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn unreaped_process_does_not_preserve_abandoned_session_files() {
        use std::{process::Command, time::Duration};
        assert!(process_alive(std::process::id()));
        let mut child = Command::new("sh").args(["-c", "exit 0"]).spawn().unwrap();
        let pid = child.id();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while process_alive(pid) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        // Do not reap until after the checks: this reproduces a container's
        // dead parent that still passes the old kill(pid, 0) liveness check.
        let dead = !process_alive(pid);
        let still_has_pid = unsafe { libc::kill(pid as i32, 0) } == 0;
        let directory =
            std::env::temp_dir().join(format!("neisora-zombie-{}-{pid}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let abandoned = directory.join(format!("mpv-{pid}.sock"));
        let snapshot = directory.join(format!("stream-session-{pid}-123.txt"));
        let live = directory.join(format!("mpv-{}.sock", std::process::id()));
        for path in [&abandoned, &snapshot, &live] {
            std::fs::write(path, b"fixture").unwrap();
        }
        crate::api::cleanup_temporary_files(&directory, false);
        let cleaned = !abandoned.exists() && !snapshot.exists() && live.exists();
        child.wait().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
        assert!(
            dead && still_has_pid,
            "test must exercise a real unreaped child"
        );
        assert!(
            cleaned,
            "remove dead-session files and preserve the live instance"
        );
    }
}
