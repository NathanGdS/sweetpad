//! Process-wide state shared by every view: where notes live, the disk writer and the
//! settings. Installed once as a GPUI global.

use std::path::PathBuf;

use gpui::{App, Global};
use sweetpad_core::crypto::KdfParams;
use sweetpad_core::settings::Settings;
use sweetpad_core::store::Store;
use sweetpad_core::writer::DiskWriter;

pub struct AppState {
    pub store: Store,
    pub writer: DiskWriter,
    pub settings: Settings,
    pub version: &'static str,
    /// Wall clock in unix ms (tests replace it).
    pub now_ms: fn() -> i64,
    pub kdf_params: KdfParams,
}

impl Global for AppState {}

impl AppState {
    /// State for the real app rooted at `root`; reads `settings.json`.
    pub fn new(root: PathBuf) -> AppState {
        let store = Store::new(root);
        let settings: Settings =
            sweetpad_core::fsio::read_json_or_default::<Settings>(&store.settings_path()).clamped();
        AppState {
            store,
            writer: DiskWriter::spawn(),
            settings,
            version: crate::VERSION,
            now_ms: system_now_ms,
            kdf_params: KdfParams::PRODUCTION,
        }
    }

    pub fn now(&self) -> i64 {
        (self.now_ms)()
    }

    /// Queues `settings.json` for writing.
    pub fn save_settings(&self) {
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.settings) {
            self.writer.write(self.store.settings_path(), bytes);
        }
    }
}

pub fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Shorthand for the global.
pub fn app_state(cx: &App) -> &AppState {
    cx.global::<AppState>()
}
