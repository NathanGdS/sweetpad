//! Opening and saving `.txt` files outside the app (Open, Save, Save As).

use std::path::{Path, PathBuf};

use futures::channel::oneshot;
use gpui::{App, Global, PathPromptOptions};

/// Native file picker abstraction so tests can supply paths without opening OS dialogs.
pub trait PathPrompt: Send + Sync + 'static {
    fn pick_open(&self, cx: &App) -> oneshot::Receiver<Option<PathBuf>>;
    fn pick_save(
        &self,
        dir: &Path,
        suggested_name: &str,
        cx: &App,
    ) -> oneshot::Receiver<Option<PathBuf>>;
}

/// The active [`PathPrompt`], stored as a GPUI global (defaults to the OS file dialog).
#[derive(Clone)]
pub struct ActivePathPrompt(pub std::sync::Arc<dyn PathPrompt>);

impl Global for ActivePathPrompt {}

pub struct SystemPathPrompt;

impl PathPrompt for SystemPathPrompt {
    fn pick_open(&self, cx: &App) -> oneshot::Receiver<Option<PathBuf>> {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let (tx, out) = oneshot::channel();
        cx.background_executor()
            .spawn(async move {
                let picked = rx
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .flatten()
                    .and_then(|mut v| v.pop());
                let _ = tx.send(picked);
            })
            .detach();
        out
    }

    fn pick_save(
        &self,
        dir: &Path,
        suggested_name: &str,
        cx: &App,
    ) -> oneshot::Receiver<Option<PathBuf>> {
        let rx = cx.prompt_for_new_path(dir, Some(suggested_name));
        let (tx, out) = oneshot::channel();
        cx.background_executor()
            .spawn(async move {
                let picked = rx.await.ok().and_then(|r| r.ok()).flatten();
                let _ = tx.send(picked);
            })
            .detach();
        out
    }
}

pub fn pick_open(cx: &App) -> oneshot::Receiver<Option<PathBuf>> {
    let prompt = cx
        .try_global::<ActivePathPrompt>()
        .map(|g| g.0.clone())
        .unwrap_or_else(|| std::sync::Arc::new(SystemPathPrompt));
    prompt.pick_open(cx)
}

pub fn pick_save(dir: &Path, suggested_name: &str, cx: &App) -> oneshot::Receiver<Option<PathBuf>> {
    let prompt = cx
        .try_global::<ActivePathPrompt>()
        .map(|g| g.0.clone())
        .unwrap_or_else(|| std::sync::Arc::new(SystemPathPrompt));
    prompt.pick_save(dir, suggested_name, cx)
}

/// Turns a note title into a safe `<title>.txt` filename (invalid filename characters
/// become `_`).
pub fn suggested_filename(title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = clean.trim().trim_end_matches('.');
    let stem = if trimmed.is_empty() {
        "Untitled"
    } else {
        trimmed
    };
    format!("{stem}.txt")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use crate::views::workspace::Workspace;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use sweetpad_core::note::LineEnding;
    use sweetpad_core::textfile::MAX_OPEN_BYTES;

    #[derive(Clone, Default)]
    struct FakePrompts {
        opens: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
        saves: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
        suggested: Arc<Mutex<Vec<String>>>,
    }

    impl FakePrompts {
        fn install(cx: &mut TestAppContext) -> Self {
            let fake = FakePrompts::default();
            let clone = fake.clone();
            cx.update(|cx| cx.set_global(ActivePathPrompt(Arc::new(clone))));
            fake
        }

        fn push_open(&self, path: Option<PathBuf>) {
            self.opens.lock().unwrap().push_back(path);
        }

        fn push_save(&self, path: Option<PathBuf>) {
            self.saves.lock().unwrap().push_back(path);
        }

        fn last_suggested(&self) -> Option<String> {
            self.suggested.lock().unwrap().last().cloned()
        }
    }

    impl PathPrompt for FakePrompts {
        fn pick_open(&self, _: &App) -> oneshot::Receiver<Option<PathBuf>> {
            let (tx, rx) = oneshot::channel();
            let next = self.opens.lock().unwrap().pop_front().flatten();
            let _ = tx.send(next);
            rx
        }

        fn pick_save(
            &self,
            _: &Path,
            suggested_name: &str,
            _: &App,
        ) -> oneshot::Receiver<Option<PathBuf>> {
            self.suggested
                .lock()
                .unwrap()
                .push(suggested_name.to_string());
            let (tx, rx) = oneshot::channel();
            let next = self.saves.lock().unwrap().pop_front().flatten();
            let _ = tx.send(next);
            rx
        }
    }

    fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.executor().allow_parking();
        let (ws, cx) = cx.add_window_view(Workspace::new);
        cx.run_until_parked();
        (ws, cx)
    }

    #[test]
    fn suggested_filename_sanitizes_invalid_chars() {
        assert_eq!(suggested_filename("Shopping list"), "Shopping list.txt");
        assert_eq!(
            suggested_filename("a/b:c*d?e\"f<g>h|i\\j"),
            "a_b_c_d_e_f_g_h_i_j.txt"
        );
        assert_eq!(suggested_filename("   ...  "), "Untitled.txt");
    }

    #[gpui::test]
    fn open_creates_linked_note(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let file = dir.path().join("notes.txt");
        std::fs::write(&file, "First line\nSecond line").unwrap();
        prompts.push_open(Some(file.clone()));

        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();

        let (text, meta, status_path) = ws.read_with(cx, |ws, cx| {
            let doc = ws.active_document().unwrap().read(cx);
            let text = doc.editor.read(cx).text().to_string();
            let meta = ws.notes.read(cx).get(&doc.note).unwrap().clone();
            let path = ws.active_linked_path(cx);
            (text, meta, path)
        });
        assert_eq!(text, "First line\nSecond line");
        assert_eq!(meta.linked_path.as_deref(), Some(file.as_path()));
        assert_eq!(meta.line_ending, LineEnding::Lf);
        assert!(meta.file_stamp.is_some());
        assert!(!meta.file_dirty);
        assert_eq!(
            status_path.as_deref(),
            Some(file.to_string_lossy().as_ref())
        );
    }

    #[gpui::test]
    fn open_same_path_focuses_tab(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let file = dir.path().join("hello.txt");
        std::fs::write(&file, "Hello file").unwrap();
        prompts.push_open(Some(file.clone()));
        prompts.push_open(Some(file.clone()));

        let (ws, cx) = workspace(cx);
        cx.simulate_input("scratch");
        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();
        let tab_count = ws.read_with(cx, |ws, _| ws.tabs.len());
        assert_eq!(tab_count, 2);
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 1);

        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.activate_tab(0, window, cx)));
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 0);

        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();
        assert_eq!(
            ws.read_with(cx, |ws, _| ws.tabs.len()),
            2,
            "no duplicate note"
        );
        assert_eq!(
            ws.read_with(cx, |ws, _| ws.active),
            1,
            "focused existing tab"
        );
    }

    #[gpui::test]
    fn open_binary_shows_error(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let bin = dir.path().join("app.bin");
        std::fs::write(&bin, b"MZ\x00\x01\x02").unwrap();
        let big = dir.path().join("big.txt");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(MAX_OPEN_BYTES + 1)
            .unwrap();
        prompts.push_open(Some(bin));
        prompts.push_open(Some(big));

        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();
        assert_eq!(
            ws.read_with(cx, |ws, cx| ws.save_notice(cx)),
            Some("This looks like a binary file, not text.".into())
        );
        assert_eq!(ws.read_with(cx, |ws, _| ws.tabs.len()), 1);

        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();
        assert_eq!(
            ws.read_with(cx, |ws, cx| ws.save_notice(cx)),
            Some("This file is larger than 10 MB.".into())
        );
    }

    #[gpui::test]
    fn save_unlinked_prompts_save_as(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let out = dir.path().join("My note.txt");
        prompts.push_save(Some(out.clone()));

        let (ws, cx) = workspace(cx);
        cx.simulate_input("My note\nbody");
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();

        assert_eq!(prompts.last_suggested().as_deref(), Some("My note.txt"));
        assert_eq!(std::fs::read(&out).unwrap(), b"My note\r\nbody");
        let meta = ws.read_with(cx, |ws, cx| {
            let id = &ws.active_document().unwrap().read(cx).note;
            ws.notes.read(cx).get(id).unwrap().clone()
        });
        assert_eq!(meta.linked_path.as_deref(), Some(out.as_path()));
        assert!(!meta.file_dirty);
    }

    #[gpui::test]
    fn save_as_writes_crlf_and_links(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let out = dir.path().join("saved.txt");
        prompts.push_save(Some(out.clone()));

        let (ws, cx) = workspace(cx);
        cx.simulate_input("Title: test\nline 2");
        cx.simulate_keystrokes("ctrl-shift-s");
        cx.run_until_parked();

        assert_eq!(prompts.last_suggested().as_deref(), Some("Title_ test.txt"));
        assert_eq!(std::fs::read(&out).unwrap(), b"Title: test\r\nline 2");
        let meta = ws.read_with(cx, |ws, cx| {
            let id = &ws.active_document().unwrap().read(cx).note;
            ws.notes.read(cx).get(id).unwrap().clone()
        });
        assert_eq!(meta.linked_path.as_deref(), Some(out.as_path()));
        assert_eq!(meta.line_ending, LineEnding::Crlf);
        assert!(meta.file_stamp.is_some());
        assert!(!meta.file_dirty);
    }

    #[gpui::test]
    fn edit_marks_file_dirty_and_save_clears(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let file = dir.path().join("linked.txt");
        std::fs::write(&file, "v1\nline").unwrap();
        prompts.push_open(Some(file.clone()));

        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();

        let is_dirty = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            ws.read_with(cx, |ws, cx| {
                let id = &ws.active_document().unwrap().read(cx).note;
                ws.notes.read(cx).get(id).unwrap().file_dirty
            })
        };
        assert!(!is_dirty(&ws, cx));
        cx.simulate_input("!");
        assert!(is_dirty(&ws, cx));

        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(!is_dirty(&ws, cx));
        assert_eq!(
            std::fs::read(&file).unwrap(),
            b"!v1\nline",
            "LF file keeps LF on save"
        );
    }

    #[gpui::test]
    fn saves_land_in_the_order_they_were_made(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let file = dir.path().join("linked.txt");
        std::fs::write(&file, "v1").unwrap();
        prompts.push_open(Some(file.clone()));
        let (_ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();
        // A slow disk: the writer is busy for a while (renaming onto a folder is retried
        // for about a second), with an older save of this file queued behind that.
        let writer = sweetpad_core::writer::DiskWriter::spawn_with_retry(
            0,
            std::time::Duration::from_millis(1),
        );
        cx.update(|_, cx| {
            cx.global_mut::<crate::app_state::AppState>().writer = writer.clone();
        });
        let blocked = dir.path().join("blocked");
        std::fs::create_dir(&blocked).unwrap();
        writer.write(blocked, b"x".to_vec());
        writer.write(file.clone(), b"older save".to_vec());

        cx.simulate_input("!");
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(writer.flush(std::time::Duration::from_secs(15)));

        assert_eq!(
            std::fs::read(&file).unwrap(),
            b"!v1",
            "the newest save wins"
        );
    }

    #[gpui::test]
    fn save_asks_when_changed_on_disk(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let file = dir.path().join("shared.txt");
        std::fs::write(&file, "original").unwrap();
        prompts.push_open(Some(file.clone()));

        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();

        cx.simulate_input("mine ");
        std::fs::write(&file, "external change that is longer").unwrap();

        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(
            ws.read_with(cx, |ws, _| ws.dialog.is_some()),
            "asks before overwriting external change"
        );
        // Cancel keeps external file intact and note dirty.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "external change that is longer"
        );
        let dirty = ws.read_with(cx, |ws, cx| {
            let id = &ws.active_document().unwrap().read(cx).note;
            ws.notes.read(cx).get(id).unwrap().file_dirty
        });
        assert!(dirty);

        // Save again and confirm -> overwrites.
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine original");
        let dirty = ws.read_with(cx, |ws, cx| {
            let id = &ws.active_document().unwrap().read(cx).note;
            ws.notes.read(cx).get(id).unwrap().file_dirty
        });
        assert!(!dirty);
    }

    #[gpui::test]
    fn save_when_file_deleted_prompts_save_as(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let old = dir.path().join("old.txt");
        let new = dir.path().join("new.txt");
        std::fs::write(&old, "moved content").unwrap();
        prompts.push_open(Some(old.clone()));
        prompts.push_save(Some(new.clone()));

        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-o");
        cx.run_until_parked();

        std::fs::remove_file(&old).unwrap();
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();

        assert!(new.exists(), "wrote to the new Save As path");
        let linked = ws.read_with(cx, |ws, cx| {
            let id = &ws.active_document().unwrap().read(cx).note;
            ws.notes.read(cx).get(id).unwrap().linked_path.clone()
        });
        assert_eq!(linked.as_deref(), Some(new.as_path()));
    }

    #[gpui::test]
    fn protected_note_cannot_save_as(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let prompts = FakePrompts::install(cx);
        let out = dir.path().join("nope.txt");
        prompts.push_save(Some(out.clone()));

        let (ws, cx) = workspace(cx);
        cx.simulate_input("secret");
        ws.update(cx, |ws, cx| {
            let id = ws.active_document().unwrap().read(cx).note.clone();
            ws.notes.update(cx, |n, cx| {
                n.update_meta(&id, cx, |m| {
                    m.protected = true;
                    m.title = None;
                });
            });
        });

        cx.simulate_keystrokes("ctrl-shift-s");
        cx.run_until_parked();
        assert!(!out.exists());
        assert_eq!(
            ws.read_with(cx, |ws, cx| ws.save_notice(cx)),
            Some("Remove protection to save as a text file".into())
        );

        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(!out.exists());
    }
}
