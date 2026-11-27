//! Autosave timing and flushing everything to disk (tab switch, close, quit).

use std::time::Duration;

use gpui::{App, Entity, Global, WeakEntity};

use crate::app_state::app_state;
use crate::views::workspace::Workspace;

/// Quiet time after the last keystroke before a note is written.
pub const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(500);
/// How often the save status is checked.
pub const SAVE_POLL: Duration = Duration::from_secs(1);
/// How long `flush_all` waits for the disk.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

/// Open workspaces, so quit and window-close can flush them without a window handle
/// (the closing window is borrowed while its close callback runs).
#[derive(Default)]
struct Workspaces(Vec<WeakEntity<Workspace>>);

impl Global for Workspaces {}

pub fn register(workspace: &Entity<Workspace>, cx: &mut App) {
    let list = &mut cx.default_global::<Workspaces>().0;
    list.retain(|ws| ws.upgrade().is_some());
    list.push(workspace.downgrade());
}

/// Queues every pending note, the index and settings, then waits for the disk.
/// Returns false if the disk did not finish in time.
pub fn flush_all(cx: &mut App) -> bool {
    let workspaces: Vec<Entity<Workspace>> = cx
        .try_global::<Workspaces>()
        .map(|w| w.0.iter().filter_map(|ws| ws.upgrade()).collect())
        .unwrap_or_default();
    for ws in workspaces {
        ws.update(cx, |ws, cx| ws.flush(cx));
    }
    let state = app_state(cx);
    state.save_settings();
    let done = state.writer.flush(FLUSH_TIMEOUT);
    if !done {
        log::error!("disk writes did not finish within {FLUSH_TIMEOUT:?}");
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use crate::views::workspace::Workspace;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::path::PathBuf;
    use std::time::Duration;
    use sweetpad_core::store::Store;

    fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        let (ws, cx) = cx.add_window_view(Workspace::new);
        cx.run_until_parked();
        (ws, cx)
    }

    fn note_path(ws: &Entity<Workspace>, ix: usize, cx: &mut VisualTestContext) -> PathBuf {
        ws.read_with(cx, |ws, cx| {
            crate::app_state::app_state(cx)
                .store
                .plain_path(&ws.tabs[ix].read(cx).note)
        })
    }

    fn advance(cx: &mut VisualTestContext, ms: u64) {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    }

    fn wait_writes(cx: &mut VisualTestContext) {
        cx.update(|_, cx| test_support::flush_app(cx));
    }

    #[gpui::test]
    fn edit_is_written_after_debounce(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("hello");
        let path = note_path(&ws, 0, cx);
        advance(cx, 499);
        wait_writes(cx);
        assert!(!path.exists(), "not written before the debounce");
        advance(cx, 2);
        wait_writes(cx);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello");
    }

    #[gpui::test]
    fn rapid_typing_writes_once(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (_ws, cx) = workspace(cx);
        let writer = cx.update(|_, cx| crate::app_state::app_state(cx).writer.clone());
        wait_writes(cx);
        let before = writer.completed_ops();
        for _ in 0..20 {
            cx.simulate_input("a");
            advance(cx, 20);
            wait_writes(cx);
        }
        advance(cx, AUTOSAVE_DEBOUNCE.as_millis() as u64);
        wait_writes(cx);
        // One write of the note plus one of index.json.
        assert_eq!(writer.completed_ops() - before, 2);
    }

    #[gpui::test]
    fn index_is_debounced_and_flushed(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (_ws, cx) = workspace(cx);
        cx.simulate_input("Title");
        wait_writes(cx);
        let index = Store::new(dir.path().to_path_buf()).index_path();
        assert!(!index.exists(), "index.json waits for the debounce");
        cx.update(|_, cx| assert!(flush_all(cx)));
        let on_disk = Store::new(dir.path().to_path_buf()).load_index();
        assert_eq!(on_disk.recents()[0].title.as_deref(), Some("Title"));
    }

    #[gpui::test]
    fn closing_window_flushes(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("last words");
        let path = note_path(&ws, 0, cx);
        assert!(cx.simulate_close(), "the window closes");
        // No clock advance: the close itself wrote the note.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "last words");
    }

    #[gpui::test]
    fn closing_tab_saves_immediately(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("keep");
        let path = note_path(&ws, 0, cx);
        cx.simulate_keystrokes("ctrl-w");
        wait_writes(cx);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
    }

    #[gpui::test]
    fn switching_tab_saves_previous(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("one");
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("two");
        let second = note_path(&ws, 1, cx);
        cx.simulate_keystrokes("ctrl-tab");
        wait_writes(cx);
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "two");
    }

    #[gpui::test]
    fn deleted_note_is_not_written_back(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("gone");
        let path = note_path(&ws, 0, cx);
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.delete_note(&id, window, cx)));
        advance(cx, 1000);
        cx.update(|_, cx| assert!(flush_all(cx)));
        assert!(!path.exists(), "a pending autosave must not recreate it");
    }

    #[gpui::test]
    fn failed_save_is_shown_and_retried(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        // A file where notes/ should be makes every note write fail.
        let notes_dir = Store::new(dir.path().to_path_buf()).notes_dir();
        std::fs::write(&notes_dir, b"").unwrap();
        cx.simulate_input("precious");
        let path = note_path(&ws, 0, cx);
        advance(cx, 501);
        wait_writes(cx);
        advance(cx, 1000);
        let notice = ws.read_with(cx, |ws, cx| ws.save_notice(cx));
        assert_eq!(notice.as_deref(), Some("Not saved — retrying"));

        std::fs::remove_file(&notes_dir).unwrap();
        for _ in 0..2 {
            advance(cx, 1000);
            wait_writes(cx);
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "precious");
        advance(cx, 1000);
        assert_eq!(ws.read_with(cx, |ws, cx| ws.save_notice(cx)), None);
    }
}
