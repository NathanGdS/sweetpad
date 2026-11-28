//! Shared setup for app tests: a temp data dir, fast KDF and a controllable clock.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use gpui::TestAppContext;
use sweetpad_core::crypto::KdfParams;
use sweetpad_core::settings::Settings;
use sweetpad_core::store::Store;
use sweetpad_core::writer::DiskWriter;

use crate::app_state::AppState;

/// 2026-11-27T00:00:00Z.
pub const START_MS: i64 = 1_795_737_600_000;

static CLOCK: AtomicI64 = AtomicI64::new(START_MS);

fn test_now() -> i64 {
    CLOCK.load(Ordering::SeqCst)
}

/// Moves the test clock (shared by every test in the process; only use for relative
/// checks).
pub fn advance_clock(ms: i64) {
    CLOCK.fetch_add(ms, Ordering::SeqCst);
}

/// Installs `AppState` on a fresh temp dir, the theme registry and the key bindings.
/// Keep the returned dir alive for the whole test.
pub fn init(cx: &mut TestAppContext) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    init_with(cx, dir.path().to_path_buf(), Settings::default());
    dir
}

pub fn init_with(cx: &mut TestAppContext, root: std::path::PathBuf, settings: Settings) {
    cx.update(|cx| {
        let state = AppState {
            store: Store::new(root),
            writer: DiskWriter::spawn_with_retry(2, Duration::from_millis(5)),
            settings,
            version: "0.0.0",
            now_ms: test_now,
            kdf_params: KdfParams::FAST,
        };
        crate::theme::init(Vec::new(), state.settings.theme.as_deref(), cx);
        cx.set_global(state);
        cx.bind_keys(crate::keymap::bindings());
    });
}

/// Waits for queued disk writes.
pub fn flush(cx: &mut TestAppContext) {
    let writer = cx.update(|cx| crate::app_state::app_state(cx).writer.clone());
    assert!(
        writer.flush(Duration::from_secs(15)),
        "disk writes timed out"
    );
}

/// Waits for queued disk writes (from inside an `update`).
pub fn flush_app(cx: &gpui::App) {
    let writer = crate::app_state::app_state(cx).writer.clone();
    assert!(
        writer.flush(Duration::from_secs(15)),
        "disk writes timed out"
    );
}
