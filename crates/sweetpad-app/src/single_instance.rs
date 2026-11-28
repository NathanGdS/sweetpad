//! One SweetPad per data folder: a second launch brings the first window forward and exits.
//!
//! A named mutex says whether an instance already runs; a named pipe carries the
//! "activate" request from the second launch to the first.

use std::ffi::c_void;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    GetLastError, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_INBOUND, ReadFile};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

const ACTIVATE: &[u8] = b"activate\n";
/// How long a second launch keeps trying a busy pipe.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

pub enum Acquired {
    First(SingleInstance),
    Second,
}

/// Holds the instance mutex; dropping it lets another instance start.
pub struct SingleInstance {
    mutex: Handle,
    pipe_name: String,
    /// Created with the lock, so a second launch can connect while this one is still
    /// opening its window; requests wait in it until `listen` serves them.
    pipe: Option<Handle>,
}

/// A raw handle that may move to the pipe thread.
struct Handle(*mut c_void);

// SAFETY: kernel handles are process-wide and usable from any thread.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: we own this handle and close it once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// 16 hex chars from the data folder, the same however the path is spelled.
pub fn instance_id(data_dir: &Path) -> String {
    let canonical = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let text = canonical.to_string_lossy().to_lowercase();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let text = text.trim_end_matches(['\\', '/']);
    sweetpad_core::update::sha256_hex(text.as_bytes())[..16].to_string()
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

fn pipe_name(data_dir: &Path) -> String {
    format!(r"\\.\pipe\SweetPad-{}", instance_id(data_dir))
}

impl SingleInstance {
    /// Takes the per-data-folder lock. If the OS refuses the mutex, this instance runs
    /// anyway (better two windows than none).
    pub fn acquire(data_dir: &Path) -> Acquired {
        let _ = std::fs::create_dir_all(data_dir);
        let name = wide(&format!(r"Local\SweetPad-{}", instance_id(data_dir)));
        // SAFETY: valid NUL-terminated name; default security; not initially owned.
        let (mutex, err) = unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            (h, GetLastError())
        };
        let mutex = Handle(mutex);
        if mutex.0.is_null() {
            log::warn!("can't create the instance mutex (error {err})");
        } else if err == ERROR_ALREADY_EXISTS {
            return Acquired::Second;
        }
        let pipe_name = pipe_name(data_dir);
        let pipe = match create_pipe(&wide(&pipe_name)) {
            Ok(pipe) => Some(pipe),
            Err(e) => {
                log::warn!("can't create the instance pipe: {e}");
                None
            }
        };
        Acquired::First(SingleInstance {
            mutex,
            pipe_name,
            pipe,
        })
    }

    /// Serves activation requests on a background thread for the rest of the process.
    pub fn listen(mut self, on_activate: impl Fn() + Send + 'static) {
        let name = wide(&self.pipe_name);
        let mut pipe = self.pipe.take();
        let spawned = std::thread::Builder::new()
            .name("sweetpad-instance".into())
            .spawn(move || {
                let _lock = self.mutex;
                loop {
                    let current = match pipe.take() {
                        Some(p) => p,
                        None => match create_pipe(&name) {
                            Ok(p) => p,
                            Err(e) => {
                                log::warn!("can't create the instance pipe: {e}");
                                std::thread::sleep(Duration::from_millis(500));
                                continue;
                            }
                        },
                    };
                    match serve_one(&current, || {
                        // Open the next instance before this one closes, so there is no
                        // moment without a pipe to connect to.
                        pipe = create_pipe(&name).ok();
                    }) {
                        Ok(true) => on_activate(),
                        Ok(false) => {}
                        Err(e) => log::warn!("instance pipe failed: {e}"),
                    }
                }
            });
        if let Err(e) = spawned {
            log::warn!("can't start the instance listener: {e}");
        }
    }
}

/// Waits for one client on `pipe` and reads its request; `connected` runs as soon as a
/// client is attached. Returns whether it asked to activate.
fn serve_one(pipe: &Handle, connected: impl FnOnce()) -> io::Result<bool> {
    // SAFETY: `pipe` is a valid pipe handle; synchronous connect.
    let ok = unsafe { ConnectNamedPipe(pipe.0, std::ptr::null_mut()) } != 0
        // A client that already wrote and hung up leaves its bytes readable.
        || matches!(unsafe { GetLastError() }, ERROR_PIPE_CONNECTED | ERROR_NO_DATA);
    if !ok {
        return Err(io::Error::last_os_error());
    }
    connected();
    let mut buf = [0u8; 64];
    let mut read = 0u32;
    // SAFETY: `buf` outlives the synchronous read; `read` receives the byte count.
    let ok = unsafe {
        ReadFile(
            pipe.0,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut read,
            std::ptr::null_mut(),
        )
    } != 0;
    // SAFETY: valid connected pipe.
    unsafe { DisconnectNamedPipe(pipe.0) };
    Ok(ok && buf[..read as usize].starts_with(ACTIVATE.trim_ascii_end()))
}

/// A new listening instance of the activation pipe.
fn create_pipe(name: &[u16]) -> io::Result<Handle> {
    // SAFETY: valid name; inbound byte pipe that refuses remote clients.
    let pipe = Handle(unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_INBOUND,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            0,
            64,
            0,
            std::ptr::null(),
        )
    });
    if pipe.0 == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(pipe)
}

/// Asks the running instance to come to the front. Fails if none is listening.
pub fn signal_first(data_dir: &Path) -> io::Result<()> {
    // Let the first instance take the foreground (we are the process the user just
    // started, so we are allowed to grant it).
    // SAFETY: plain Win32 call.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let name = pipe_name(data_dir);
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        match std::fs::OpenOptions::new().write(true).open(&name) {
            Ok(mut pipe) => return pipe.write_all(ACTIVATE),
            Err(e)
                if (e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    || e.kind() == io::ErrorKind::NotFound)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn first_acquire_wins_second_sees_second() {
        let dir = tempfile::tempdir().unwrap();
        let first = SingleInstance::acquire(dir.path());
        assert!(matches!(first, Acquired::First(_)));
        assert!(matches!(
            SingleInstance::acquire(dir.path()),
            Acquired::Second
        ));
        drop(first);
        assert!(
            matches!(SingleInstance::acquire(dir.path()), Acquired::First(_)),
            "the lock is released with the first instance"
        );
    }

    #[test]
    fn second_launch_reaches_the_first_before_it_listens() {
        // The first instance is still opening its window: listen() hasn't run yet.
        let dir = tempfile::tempdir().unwrap();
        let first = SingleInstance::acquire(dir.path());
        assert!(matches!(first, Acquired::First(_)));
        signal_first(dir.path()).expect("the pipe exists right after acquire");
        drop(first);
    }

    #[test]
    fn different_data_dirs_are_independent() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let _a = SingleInstance::acquire(a.path());
        assert!(matches!(
            SingleInstance::acquire(b.path()),
            Acquired::First(_)
        ));
    }

    #[test]
    fn names_ignore_path_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let plain = instance_id(dir.path());
        let dotted = instance_id(&dir.path().join("."));
        let upper = instance_id(std::path::Path::new(
            &dir.path().to_string_lossy().to_uppercase(),
        ));
        assert_eq!(plain, dotted);
        assert_eq!(plain, upper, "Windows paths are case-insensitive");
        assert_eq!(plain.len(), 16);
        // A folder that doesn't exist yet can't be canonicalized; case still doesn't matter.
        let missing = dir.path().join("Not-Yet");
        assert_eq!(
            instance_id(&missing),
            instance_id(&dir.path().join("not-yet"))
        );
    }

    #[test]
    fn second_instance_signals_first() {
        let dir = tempfile::tempdir().unwrap();
        let Acquired::First(first) = SingleInstance::acquire(dir.path()) else {
            panic!("expected to be first");
        };
        let activated = Arc::new(AtomicBool::new(false));
        let flag = activated.clone();
        first.listen(move || flag.store(true, Ordering::SeqCst));
        assert!(
            matches!(SingleInstance::acquire(dir.path()), Acquired::Second),
            "listening keeps the lock"
        );
        signal_first(dir.path()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while !activated.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            activated.load(Ordering::SeqCst),
            "first instance was activated"
        );
        // A second signal works too (the server keeps listening).
        activated.store(false, Ordering::SeqCst);
        signal_first(dir.path()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while !activated.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(activated.load(Ordering::SeqCst));
    }

    #[test]
    fn request_sent_before_the_server_connects_is_read() {
        // The client may connect, write and hang up before the server thread gets to
        // ConnectNamedPipe; the request must still count.
        let dir = tempfile::tempdir().unwrap();
        let name = wide(&pipe_name(dir.path()));
        let pipe = create_pipe(&name).unwrap();
        signal_first(dir.path()).unwrap();
        assert!(serve_one(&pipe, || {}).unwrap());
    }

    #[test]
    fn signal_without_first_instance_fails() {
        let dir = tempfile::tempdir().unwrap();
        assert!(signal_first(dir.path()).is_err());
    }
}
