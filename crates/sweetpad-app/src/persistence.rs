//! Autosave timing and flushing everything to disk (tab switch, close, quit).

use std::time::Duration;

use gpui::{App, Bounds, Entity, Global, WeakEntity, WindowBounds, point, px, size};
use sweetpad_core::index::Index;
use sweetpad_core::session::{Session, WindowState};

use crate::app_state::app_state;
use crate::views::workspace::Workspace;

/// Quiet time after the last keystroke before a note is written.
pub const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(500);
/// How often the save status is checked.
pub const SAVE_POLL: Duration = Duration::from_secs(1);
/// How long `flush_all` waits for the disk.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

/// The saved session with notes that no longer exist dropped.
pub fn load_session(index: &Index, cx: &App) -> Session {
    let path = app_state(cx).store.session_path();
    let mut session: Session = sweetpad_core::fsio::read_json_or_default(&path);
    session.sanitize(index);
    session
}

/// The saved window placement, read before the window opens.
pub fn saved_window(cx: &App) -> Option<WindowState> {
    let path = app_state(cx).store.session_path();
    let mut session: Session = sweetpad_core::fsio::read_json_or_default(&path);
    // Only the window matters here; sanitize also drops a window too small to be real.
    session.sanitize(&Index::default());
    session.window
}

pub fn window_state(bounds: WindowBounds) -> WindowState {
    let (b, maximized) = match bounds {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    WindowState {
        x: f32::from(b.origin.x),
        y: f32::from(b.origin.y),
        width: f32::from(b.size.width),
        height: f32::from(b.size.height),
        maximized,
    }
}

pub fn window_bounds(state: WindowState) -> WindowBounds {
    let b = Bounds::new(
        point(px(state.x), px(state.y)),
        size(px(state.width), px(state.height)),
    );
    if state.maximized {
        WindowBounds::Maximized(b)
    } else {
        WindowBounds::Windowed(b)
    }
}

/// Work that must not delay the first frame: deleting trash older than 30 days and
/// scanning `plugins/`.
pub fn start_background_jobs(cx: &mut App) {
    let state = app_state(cx);
    let store = state.store.clone();
    let now = state.now();
    cx.background_executor()
        .spawn(async move {
            match store.purge_trash(now) {
                Ok(0) => {}
                Ok(n) => log::info!("purged {n} expired notes from the trash"),
                Err(e) => log::warn!("can't purge the trash: {e}"),
            }
        })
        .detach();
    crate::theme::scan_plugins_async(cx);
}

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

/// Flushes everything and reports whether it all reached the disk (no write still
/// queued or failed).
pub fn flush_and_check(cx: &mut App) -> bool {
    flush_all(cx) && app_state(cx).writer.failures().is_empty()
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
        // One write each of the note, index.json and session.json.
        assert_eq!(writer.completed_ops() - before, 3);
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

    /// Makes every note write fail (a file where notes/ should be), types `text` and
    /// lets the autosave fail. Returns the blocker to remove later.
    fn failing_note(dir: &tempfile::TempDir, text: &str, cx: &mut VisualTestContext) -> PathBuf {
        let notes_dir = Store::new(dir.path().to_path_buf()).notes_dir();
        std::fs::write(&notes_dir, b"").unwrap();
        cx.simulate_input(text);
        advance(cx, 501);
        wait_writes(cx);
        notes_dir
    }

    #[gpui::test]
    fn flush_retries_a_failed_note_without_new_edits(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        let blocker = failing_note(&dir, "precious", cx);
        let path = note_path(&ws, 0, cx);
        std::fs::remove_file(&blocker).unwrap();

        cx.update(|_, cx| assert!(flush_all(cx)));

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "precious");
    }

    #[gpui::test]
    fn closing_a_tab_keeps_retrying_a_failed_save(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        let blocker = failing_note(&dir, "precious", cx);
        let path = note_path(&ws, 0, cx);
        cx.simulate_keystrokes("ctrl-w");
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, _| ws.tabs.is_empty()));
        std::fs::remove_file(&blocker).unwrap();

        for _ in 0..2 {
            advance(cx, 1000);
            wait_writes(cx);
        }

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "precious");
    }

    #[gpui::test]
    fn reopening_a_closed_unsaved_note_shows_its_latest_text(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        let _blocker = failing_note(&dir, "not on disk yet", cx);
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        cx.simulate_keystrokes("ctrl-w");
        cx.run_until_parked();

        ws.update_in(cx, |ws, window, cx| ws.open_note(&id, window, cx));

        let text = ws.read_with(cx, |ws, cx| {
            ws.tabs[0].read(cx).editor.read(cx).text().to_string()
        });
        assert_eq!(text, "not on disk yet");
    }

    /// Blocks `file` with a folder while a note is typed, then unblocks it and lets the
    /// save checks run; returns the file's text.
    fn retried_after_failing(file: PathBuf, cx: &mut VisualTestContext) -> String {
        std::fs::create_dir(&file).unwrap();
        cx.simulate_input("kept");
        advance(cx, 501);
        wait_writes(cx);
        let failed = cx.update(|_, cx| crate::app_state::app_state(cx).writer.failures());
        assert!(failed.iter().any(|(p, _)| *p == file), "{failed:?}");
        std::fs::remove_dir(&file).unwrap();
        for _ in 0..2 {
            advance(cx, 1000);
            wait_writes(cx);
        }
        std::fs::read_to_string(&file).expect("written on a later try")
    }

    #[gpui::test]
    fn failed_index_write_is_retried(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        let index = Store::new(dir.path().to_path_buf()).index_path();
        let text = retried_after_failing(index, cx);
        assert!(text.contains(id.as_str()), "{text}");
    }

    #[gpui::test]
    fn failed_session_write_is_retried(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        let session = Store::new(dir.path().to_path_buf()).session_path();
        let text = retried_after_failing(session, cx);
        assert!(text.contains(id.as_str()), "{text}");
    }

    #[gpui::test]
    fn failed_move_to_trash_is_retried(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("to be deleted");
        wait_writes(cx);
        cx.update(|_, cx| assert!(flush_all(cx)));
        let path = note_path(&ws, 0, cx);
        assert!(path.exists());
        // A file where trash/ should be: the move fails.
        std::fs::write(store.trash_dir(), b"").unwrap();
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        ws.update_in(cx, |ws, window, cx| ws.delete_note(&id, window, cx));
        wait_writes(cx);
        assert!(path.exists(), "still in notes/ after the failed move");

        std::fs::remove_file(store.trash_dir()).unwrap();
        for _ in 0..2 {
            advance(cx, 1000);
            wait_writes(cx);
        }

        assert!(!path.exists(), "moved on a later try");
        let trashed = std::fs::read_dir(store.trash_dir()).unwrap().count();
        assert_eq!(trashed, 1);
        assert!(
            cx.update(|_, cx| crate::app_state::app_state(cx).writer.failures())
                .is_empty()
        );
    }

    #[gpui::test]
    fn startup_saves_an_index_repaired_on_load(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        std::fs::create_dir_all(store.notes_dir()).unwrap();
        let id = sweetpad_core::ids::NoteId::generate();
        std::fs::write(store.sealed_path(&id), b"SPAD").unwrap();
        let mut index = sweetpad_core::index::Index::default();
        index.upsert(sweetpad_core::index::NoteMeta::new(
            id,
            1,
            Some("Secret title".into()),
        ));
        sweetpad_core::fsio::write_json(&store.index_path(), &index).unwrap();

        let (_ws, cx) = workspace(cx);
        wait_writes(cx);

        let on_disk = std::fs::read_to_string(store.index_path()).unwrap();
        assert!(!on_disk.contains("Secret title"), "{on_disk}");
    }

    #[gpui::test]
    fn closing_window_with_unsaved_notes_asks_first(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (_ws, cx) = workspace(cx);
        let _blocker = failing_note(&dir, "precious", cx);

        assert!(!cx.simulate_close(), "the window stays open");
        cx.run_until_parked();
        let bounds = cx.debug_bounds("dialog-confirm").expect("asks first");
        cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        cx.run_until_parked();

        assert!(cx.windows().is_empty(), "Close anyway closes the window");
    }

    #[gpui::test]
    fn closing_window_with_everything_saved_just_closes(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (_ws, cx) = workspace(cx);
        cx.simulate_input("saved");
        assert!(cx.simulate_close());
    }

    fn titles(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
        ws.read_with(cx, |ws, cx| {
            ws.tabs
                .iter()
                .map(|d| d.read(cx).editor.read(cx).text().to_string())
                .collect()
        })
    }

    #[gpui::test]
    fn restart_restores_tabs_active_and_cursor(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        {
            let (ws, cx) = workspace(cx);
            cx.simulate_input("alpha text");
            cx.simulate_keystrokes("ctrl-n");
            cx.simulate_input("beta text");
            cx.simulate_keystrokes("ctrl-n");
            cx.simulate_input("gamma text");
            cx.update(|window, cx| ws.update(cx, |ws, cx| ws.activate_tab(1, window, cx)));
            let editor = ws.read_with(cx, |ws, cx| ws.tabs[1].read(cx).editor.clone());
            editor.update(cx, |e, cx| {
                e.set_selection(
                    sweetpad_core::selection::Selection { anchor: 2, head: 4 },
                    cx,
                )
            });
            cx.update(|_, cx| assert!(flush_all(cx)));
        }
        let (ws, cx) = workspace(cx);
        assert_eq!(titles(&ws, cx), ["alpha text", "beta text", "gamma text"]);
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 1);
        let selection = ws.read_with(cx, |ws, cx| ws.tabs[1].read(cx).editor.read(cx).selection());
        assert_eq!((selection.anchor, selection.head), (2, 4));
        // The restored note is editable and keeps its id (no duplicate in recents).
        cx.simulate_input("!");
        assert_eq!(
            titles(&ws, cx)[1],
            "be! text",
            "typing replaced the restored selection"
        );
        assert_eq!(
            ws.read_with(cx, |ws, cx| ws.notes.read(cx).recents().len()),
            3
        );
    }

    #[gpui::test]
    fn restore_skips_deleted_notes(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let kept = {
            let (ws, cx) = workspace(cx);
            cx.simulate_input("kept");
            cx.update(|_, cx| assert!(flush_all(cx)));
            ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone())
        };
        let missing = sweetpad_core::ids::NoteId::generate();
        let session = sweetpad_core::session::Session {
            tabs: [missing.clone(), kept.clone()]
                .into_iter()
                .map(|note| sweetpad_core::session::TabState {
                    note,
                    anchor: 0,
                    head: 0,
                    scroll_y: 0.,
                })
                .collect(),
            active: Some(0),
            window: None,
        };
        std::fs::write(store.session_path(), serde_json::to_vec(&session).unwrap()).unwrap();
        let (ws, cx) = workspace(cx);
        assert_eq!(titles(&ws, cx), ["kept"]);
        assert_eq!(
            ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone()),
            kept
        );
    }

    #[gpui::test]
    fn unloaded_tab_is_never_discarded(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("background");
        cx.simulate_keystrokes("ctrl-w");
        cx.update(|_, cx| assert!(flush_all(cx)));
        let id = ws.read_with(cx, |ws, cx| ws.notes.read(cx).recents()[0].id.clone());
        // A restored tab whose text is still being read.
        let state = sweetpad_core::session::TabState {
            note: id.clone(),
            anchor: 3,
            head: 3,
            scroll_y: 0.,
        };
        ws.update(cx, |ws, cx| {
            let doc = ws.new_loading_document(id.clone(), state.clone(), cx);
            ws.tabs.insert(0, doc);
            ws.active = 0;
        });
        let (read_only, saved) = ws.read_with(cx, |ws, cx| {
            let doc = ws.tabs[0].read(cx);
            (doc.editor.read(cx).is_read_only(), doc.tab_state(cx))
        });
        assert!(read_only, "a loading tab can't be typed in");
        assert_eq!(saved, state, "the session keeps its saved cursor meanwhile");
        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.close_tab(0, window, cx)));
        cx.update(|_, cx| assert!(flush_all(cx)));
        assert_eq!(
            std::fs::read_to_string(store.plain_path(&id)).unwrap(),
            "background"
        );
        assert!(ws.read_with(cx, |ws, cx| ws.notes.read(cx).get(&id).is_some()));
    }

    #[gpui::test]
    fn session_is_saved_after_tab_change(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (_ws, cx) = workspace(cx);
        cx.simulate_input("one");
        cx.simulate_keystrokes("ctrl-n");
        advance(cx, 600);
        wait_writes(cx);
        let path = Store::new(dir.path().to_path_buf()).session_path();
        let session: sweetpad_core::session::Session =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(session.tabs.len(), 2);
        assert_eq!(session.active, Some(1));

        cx.simulate_keystrokes("ctrl-w");
        advance(cx, 600);
        wait_writes(cx);
        let session: sweetpad_core::session::Session =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(session.tabs.len(), 1, "closing a tab is saved too");
    }

    #[gpui::test]
    fn startup_purges_expired_trash(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let day = 24 * 60 * 60 * 1000;
        let now = test_support::START_MS;
        let old = store.trash_path(
            &sweetpad_core::ids::NoteId::generate(),
            "txt",
            now - 31 * day,
        );
        let fresh = store.trash_path(&sweetpad_core::ids::NoteId::generate(), "txt", now - day);
        std::fs::create_dir_all(store.trash_dir()).unwrap();
        std::fs::write(&old, "old").unwrap();
        std::fs::write(&fresh, "fresh").unwrap();
        cx.update(start_background_jobs);
        cx.run_until_parked();
        assert!(!old.exists(), "older than 30 days is deleted");
        assert!(fresh.exists());
    }

    #[test]
    fn window_state_round_trips() {
        use gpui::{Bounds, WindowBounds, point, px, size};
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(800.), px(500.)));
        for wb in [
            WindowBounds::Windowed(bounds),
            WindowBounds::Maximized(bounds),
        ] {
            let state = window_state(wb);
            assert_eq!(window_bounds(state), wb);
        }
        assert!(window_state(WindowBounds::Maximized(bounds)).maximized);
    }
}
