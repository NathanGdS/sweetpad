//! `logs/sweetpad.log` with one rotated backup. Never log note text or passwords.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const LOG_FILE: &str = "sweetpad.log";
/// A log past this size is moved to `sweetpad.log.1` (replacing the old backup).
pub const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// Renames `path` to `<path>.1` when it is at least `MAX_LOG_BYTES`. Returns whether it did.
pub fn rotate_if_needed(path: &Path) -> io::Result<bool> {
    let len = match fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if len < MAX_LOG_BYTES {
        return Ok(false);
    }
    let backup = backup_path(path);
    match fs::remove_file(&backup) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::rename(path, backup)?;
    Ok(true)
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

/// `RUST_LOG` (a single level such as `warn`) overrides `default`.
pub fn level_from(rust_log: Option<&str>, default: log::LevelFilter) -> log::LevelFilter {
    rust_log
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

pub struct FileLogger {
    path: PathBuf,
    level: log::LevelFilter,
    file: Mutex<Option<(File, u64)>>,
}

impl FileLogger {
    /// Opens (appending) `logs_dir/sweetpad.log`, rotating it first if it is too big.
    pub fn open(logs_dir: &Path, level: log::LevelFilter) -> io::Result<FileLogger> {
        fs::create_dir_all(logs_dir)?;
        let path = logs_dir.join(LOG_FILE);
        rotate_if_needed(&path)?;
        let file = open_append(&path)?;
        Ok(FileLogger {
            path,
            level,
            file: Mutex::new(Some(file)),
        })
    }
}

fn open_append(path: &Path) -> io::Result<(File, u64)> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let len = file.metadata()?.len();
    Ok((file, len))
}

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} {} {}: {}\n",
            chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z"),
            record.level(),
            record.target(),
            record.args()
        );
        let mut slot = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(_, len)| *len >= MAX_LOG_BYTES) {
            *slot = None;
            if rotate_if_needed(&self.path).is_ok() {
                *slot = open_append(&self.path).ok();
            }
        }
        if let Some((file, len)) = slot.as_mut()
            && file.write_all(line.as_bytes()).is_ok()
        {
            *len += line.len() as u64;
        }
    }

    fn flush(&self) {
        if let Some((file, _)) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = file.flush();
        }
    }
}

/// Installs the file logger: `Info` in release builds, `Debug` in debug builds.
pub fn init(logs_dir: &Path) {
    let default = if cfg!(debug_assertions) {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    };
    let level = level_from(std::env::var("RUST_LOG").ok().as_deref(), default);
    match FileLogger::open(logs_dir, level) {
        Ok(logger) => {
            if log::set_boxed_logger(Box::new(logger)).is_ok() {
                log::set_max_level(level);
            }
        }
        // No log file is not a reason to refuse to start.
        Err(e) => eprintln!("can't open the log file: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_rotates_at_one_megabyte() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("sweetpad.log");
        let backup = dir.path().join("sweetpad.log.1");
        std::fs::write(&log, vec![b'a'; MAX_LOG_BYTES as usize - 1]).unwrap();
        assert!(!rotate_if_needed(&log).unwrap(), "under the limit");
        assert!(!backup.exists());

        std::fs::write(&log, vec![b'b'; MAX_LOG_BYTES as usize]).unwrap();
        assert!(rotate_if_needed(&log).unwrap());
        assert!(!log.exists());
        assert_eq!(std::fs::read(&backup).unwrap()[0], b'b');

        // Only one backup: the next rotation replaces it.
        std::fs::write(&log, vec![b'c'; MAX_LOG_BYTES as usize]).unwrap();
        assert!(rotate_if_needed(&log).unwrap());
        assert_eq!(std::fs::read(&backup).unwrap()[0], b'c');
    }

    #[test]
    fn missing_log_does_not_rotate() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!rotate_if_needed(&dir.path().join("none.log")).unwrap());
    }

    #[test]
    fn logger_writes_level_target_and_message() {
        let dir = tempfile::tempdir().unwrap();
        let logger = FileLogger::open(dir.path(), log::LevelFilter::Info).unwrap();
        log::Log::log(
            &logger,
            &log::Record::builder()
                .level(log::Level::Warn)
                .target("sweetpad::test")
                .args(format_args!("disk is slow"))
                .build(),
        );
        log::Log::log(
            &logger,
            &log::Record::builder()
                .level(log::Level::Debug)
                .target("sweetpad::test")
                .args(format_args!("hidden"))
                .build(),
        );
        log::Log::flush(&logger);
        let text = std::fs::read_to_string(dir.path().join(LOG_FILE)).unwrap();
        assert!(text.contains("WARN sweetpad::test: disk is slow"), "{text}");
        assert!(!text.contains("hidden"), "below the level");
    }

    #[test]
    fn rust_log_overrides_level() {
        assert_eq!(
            level_from(Some("warn"), log::LevelFilter::Info),
            log::LevelFilter::Warn
        );
        assert_eq!(
            level_from(Some("nonsense"), log::LevelFilter::Info),
            log::LevelFilter::Info
        );
        assert_eq!(
            level_from(None, log::LevelFilter::Debug),
            log::LevelFilter::Debug
        );
    }
}
