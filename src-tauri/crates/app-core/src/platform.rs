//! Filesystem and process primitives with explicit native security behavior.
use std::{io, path::Path};
#[cfg(windows)]
pub mod windows;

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

        let lock = match ProfileLock::acquire(directory) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                let socket = UnixDatagram::unbound()?;
                socket.set_write_timeout(Some(std::time::Duration::from_millis(100)))?;
                let endpoint = directory.join("instance.sock");
                // The owner may still be binding after acquiring the lock.
                for _ in 0..20 {
                    if socket.send_to(&[1], &endpoint).is_ok() {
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

        let path = directory.join("instance.sock");
        match std::fs::remove_file(&path) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        let socket = UnixDatagram::bind(&path)?;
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
        let _ = std::fs::remove_file(&self.path);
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
