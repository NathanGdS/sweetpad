//! A single background thread that performs every disk write, in order.
//!
//! Routing every write through one queue means two saves never race on the same file
//! (two autosaves writing `index.json` at once, or a note being trashed while it is
//! still being saved), and the app can wait for everything to reach disk before quitting.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::fsio::atomic_write;

#[derive(Debug)]
enum Op {
    Write(PathBuf, Vec<u8>),
    Remove(PathBuf),
    WipeAndRemove(PathBuf),
    Rename(PathBuf, PathBuf),
}

impl Op {
    /// The path a failure of this op is reported under.
    fn key(&self) -> &Path {
        match self {
            Op::Write(p, _) | Op::Remove(p) | Op::WipeAndRemove(p) | Op::Rename(p, _) => p,
        }
    }

    fn touches(&self, path: &Path) -> bool {
        match self {
            Op::Rename(from, to) => from == path || to == path,
            other => other.key() == path,
        }
    }

    fn run(&self) -> io::Result<()> {
        match self {
            Op::Write(path, bytes) => atomic_write(path, bytes),
            Op::Remove(path) => ignore_missing(fs::remove_file(path)),
            Op::WipeAndRemove(path) => ignore_missing(wipe_and_remove(path)),
            Op::Rename(from, to) => {
                if !from.exists() {
                    // Nothing to move (a note deleted before its first save).
                    return Ok(());
                }
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::rename(from, to)
            }
        }
    }
}

#[derive(Default)]
struct State {
    queue: VecDeque<Op>,
    busy: bool,
    stopped: bool,
    failures: HashMap<PathBuf, String>,
    completed: usize,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    retries: u32,
    retry_delay: Duration,
}

impl Drop for DiskWriter {
    fn drop(&mut self) {
        // When the last handle to a writer is dropped (e.g. a test finishes), stop its
        // worker thread so it stops touching the temp directory.
        if Arc::strong_count(&self.shared) == 2 {
            self.lock().stopped = true;
            self.shared.changed.notify_all();
        }
    }
}

/// Handle to the writer thread. Cheap to clone; all clones share the same queue.
#[derive(Clone)]
pub struct DiskWriter {
    shared: Arc<Shared>,
}

impl DiskWriter {
    /// Starts the writer thread. A failing op is retried 3 times, 100 ms apart.
    pub fn spawn() -> DiskWriter {
        Self::spawn_with_retry(3, Duration::from_millis(100))
    }

    /// Like [`DiskWriter::spawn`] with a custom retry policy (tests use a short one).
    pub fn spawn_with_retry(retries: u32, retry_delay: Duration) -> DiskWriter {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            retries,
            retry_delay,
        });
        let worker = shared.clone();
        thread::Builder::new()
            .name("sweetpad-disk-writer".into())
            .spawn(move || worker_loop(&worker))
            .expect("failed to start the disk writer thread");
        DiskWriter { shared }
    }

    /// Queues a write of `bytes` to `path`. If the latest queued op on `path` is a write
    /// that has not started yet, its bytes are replaced instead (order is kept).
    pub fn write(&self, path: PathBuf, bytes: Vec<u8>) {
        let mut state = self.lock();
        let latest = state.queue.iter_mut().rev().find(|op| op.touches(&path));
        if let Some(Op::Write(pending, pending_bytes)) = latest
            && *pending == path
        {
            *pending_bytes = bytes;
            return;
        }
        state.queue.push_back(Op::Write(path, bytes));
        self.shared.changed.notify_all();
    }

    /// Queues deleting `path` (a missing file is fine).
    pub fn remove(&self, path: PathBuf) {
        self.push(Op::Remove(path));
    }

    /// Queues overwriting `path` with zeros, syncing it, then deleting it.
    pub fn wipe_and_remove(&self, path: PathBuf) {
        self.push(Op::WipeAndRemove(path));
    }

    /// Queues moving `from` to `to` (parent directories are created).
    pub fn rename(&self, from: PathBuf, to: PathBuf) {
        self.push(Op::Rename(from, to));
    }

    /// Waits until every queued op has run. Returns false on timeout.
    pub fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.lock();
        while !state.queue.is_empty() || state.busy {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    /// Paths whose latest op failed (after retries), with the error.
    pub fn failures(&self) -> Vec<(PathBuf, String)> {
        let mut failures: Vec<_> = self
            .lock()
            .failures
            .iter()
            .map(|(p, e)| (p.clone(), e.clone()))
            .collect();
        failures.sort();
        failures
    }

    /// Number of ops that finished (succeeded or failed). Used by tests.
    pub fn completed_ops(&self) -> usize {
        self.lock().completed
    }

    fn push(&self, op: Op) {
        self.lock().queue.push_back(op);
        self.shared.changed.notify_all();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn worker_loop(shared: &Shared) {
    loop {
        let op = {
            let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if state.stopped {
                    return;
                }
                if let Some(op) = state.queue.pop_front() {
                    state.busy = true;
                    break op;
                }
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };

        let mut result = op.run();
        for _ in 0..shared.retries {
            if result.is_ok() {
                break;
            }
            thread::sleep(shared.retry_delay);
            result = op.run();
        }

        let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(()) => {
                state.failures.remove(op.key());
            }
            Err(e) => {
                log::warn!("disk write failed for {}: {e}", op.key().display());
                state.failures.insert(op.key().to_path_buf(), e.to_string());
            }
        }
        state.completed += 1;
        state.busy = false;
        shared.changed.notify_all();
    }
}

fn wipe_and_remove(path: &Path) -> io::Result<()> {
    let len = fs::metadata(path)?.len();
    {
        let mut file = OpenOptions::new().write(true).open(path)?;
        let zeros = vec![0u8; 64 * 1024];
        let mut left = len;
        while left > 0 {
            let n = left.min(zeros.len() as u64) as usize;
            file.write_all(&zeros[..n])?;
            left -= n as u64;
        }
        file.sync_all()?;
    }
    fs::remove_file(path)
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const T: Duration = Duration::from_secs(5);

    #[test]
    fn writer_applies_ops_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        let w = DiskWriter::spawn();
        w.write(a.clone(), b"v1".to_vec());
        w.rename(a.clone(), b.clone());
        w.write(a.clone(), b"v2".to_vec());
        assert!(w.flush(T));
        assert_eq!(std::fs::read(&b).unwrap(), b"v1");
        assert_eq!(std::fs::read(&a).unwrap(), b"v2");
    }

    #[test]
    fn rename_of_missing_file_is_not_a_failure() {
        // Trashing a note that was never saved has nothing to move.
        let dir = tempfile::tempdir().unwrap();
        let w = DiskWriter::spawn_with_retry(0, Duration::from_millis(1));
        w.rename(
            dir.path().join("nope.txt"),
            dir.path().join("trash/nope.txt"),
        );
        assert!(w.flush(T));
        assert!(w.failures().is_empty(), "{:?}", w.failures());
    }

    #[test]
    fn writer_coalesces_pending_writes() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let w = DiskWriter::spawn();
        for i in 0..100 {
            w.write(a.clone(), format!("{i}").into_bytes());
        }
        assert!(w.flush(T));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "99");
        assert!(
            w.completed_ops() < 100,
            "pending writes to one path coalesce"
        );
    }

    #[test]
    fn writer_reports_and_clears_failures() {
        let dir = tempfile::tempdir().unwrap();
        // A file where a directory should be makes every write under it fail.
        let blocker = dir.path().join("notes");
        std::fs::write(&blocker, b"").unwrap();
        let target = blocker.join("n.txt");
        let w = DiskWriter::spawn_with_retry(1, Duration::from_millis(1));
        w.write(target.clone(), b"x".to_vec());
        assert!(w.flush(T));
        let failures = w.failures();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].0, target);

        std::fs::remove_file(&blocker).unwrap();
        w.write(target.clone(), b"x".to_vec());
        assert!(w.flush(T));
        assert!(w.failures().is_empty());
        assert_eq!(std::fs::read(&target).unwrap(), b"x");
    }

    #[test]
    fn wipe_and_remove_deletes_file() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("secret.txt");
        std::fs::write(&a, b"plaintext").unwrap();
        let w = DiskWriter::spawn();
        w.wipe_and_remove(a.clone());
        w.remove(dir.path().join("missing.txt"));
        assert!(w.flush(T));
        assert!(!a.exists());
        assert!(
            w.failures().is_empty(),
            "removing a missing file is not a failure"
        );
    }

    #[cfg(windows)]
    #[test]
    fn flush_times_out_returns_false() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, b"old").unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&a)
            .unwrap();
        let w = DiskWriter::spawn();
        w.write(a.clone(), b"new".to_vec());
        assert!(!w.flush(Duration::from_millis(50)));
        drop(lock);
        assert!(w.flush(T));
        assert_eq!(std::fs::read(&a).unwrap(), b"new");
    }
}
