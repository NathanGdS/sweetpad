//! Startup time: from the first line of `main` to the first painted frame.

use std::sync::OnceLock;
use std::time::Instant;

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// Call first thing in `main`.
pub fn mark_process_start() {
    PROCESS_START.get_or_init(Instant::now);
}

#[derive(Clone, Copy, Debug)]
pub struct StartupTimer {
    start: Instant,
}

impl StartupTimer {
    /// From `mark_process_start` (or now, if it was never called).
    pub fn from_process_start() -> StartupTimer {
        StartupTimer::starting_at(*PROCESS_START.get_or_init(Instant::now))
    }

    pub fn starting_at(start: Instant) -> StartupTimer {
        StartupTimer { start }
    }

    pub fn elapsed_ms(&self) -> u128 {
        self.start.elapsed().as_millis()
    }

    /// The line `scripts/measure-startup.ps1` parses.
    pub fn report_line(ms: u128) -> String {
        format!("startup_ms={ms}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_is_measured_from_mark() {
        let timer = StartupTimer::starting_at(
            std::time::Instant::now() - std::time::Duration::from_millis(40),
        );
        let ms = timer.elapsed_ms();
        assert!((40..1000).contains(&ms), "{ms}");
        assert_eq!(StartupTimer::report_line(123), "startup_ms=123");
    }
}
