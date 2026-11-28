//! Every note's metadata (the index) as an entity. Each change is queued to `index.json`
//! through the disk writer.

use std::path::Path;

use gpui::{App, Context, EventEmitter, Task};
use sweetpad_core::ids::NoteId;
use sweetpad_core::index::{Index, NoteMeta};
use sweetpad_core::note::title_from_content;
use sweetpad_core::textfile::TextFile;

use crate::app_state::app_state;
use crate::persistence::AUTOSAVE_DEBOUNCE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotesEvent {
    IndexChanged,
}

pub struct Notes {
    index: Index,
    /// The index changed since it was last queued for writing.
    dirty: bool,
    save_task: Option<Task<()>>,
    /// Moves to `trash/` not known to be done yet: (from, to). A failed move is retried
    /// so the file isn't left in `notes/` without an index entry.
    trashing: Vec<(std::path::PathBuf, std::path::PathBuf)>,
}

impl EventEmitter<NotesEvent> for Notes {}

impl Notes {
    /// Reads `index.json` (rebuilt from `notes/` when missing or corrupt).
    /// A rebuilt or repaired index is marked dirty so the next flush writes it.
    pub fn load(cx: &App) -> Notes {
        let (index, repaired) = app_state(cx).store.load_index_repaired();
        Notes {
            index,
            dirty: repaired,
            save_task: None,
            trashing: Vec::new(),
        }
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    pub fn get(&self, id: &NoteId) -> Option<&NoteMeta> {
        self.index.get(id)
    }

    /// The note linked to `path`, if any (case-insensitive on Windows).
    pub fn find_by_linked_path(&self, path: &Path) -> Option<&NoteMeta> {
        self.index.find_by_linked_path(path)
    }

    /// Creates a note seeded from an external text file and linked to `path`.
    pub fn create_linked(
        &mut self,
        path: std::path::PathBuf,
        file: &TextFile,
        cx: &mut Context<Self>,
    ) -> NoteId {
        let id = NoteId::generate();
        let now = app_state(cx).now();
        let mut meta = NoteMeta::new(id.clone(), now, Some(title_from_content(&file.content)));
        meta.linked_path = Some(path);
        meta.line_ending = file.line_ending;
        meta.file_stamp = Some(file.stamp);
        meta.file_dirty = false;
        self.index.upsert(meta);
        self.changed(cx);
        id
    }

    /// Newest first.
    pub fn recents(&self) -> Vec<NoteMeta> {
        self.index.recents().into_iter().cloned().collect()
    }

    /// A new, empty note.
    pub fn create(&mut self, cx: &mut Context<Self>) -> NoteId {
        let id = NoteId::generate();
        let now = app_state(cx).now();
        self.index.upsert(NoteMeta::new(id.clone(), now, None));
        self.changed(cx);
        id
    }

    /// The note was edited: bump `updated` and refresh the title (never stored for
    /// protected notes). If the note is linked to a file, marks `file_dirty = true`.
    pub fn touch(&mut self, id: &NoteId, title: Option<String>, cx: &mut Context<Self>) {
        let now = app_state(cx).now();
        if let Some(meta) = self.index.get_mut(id) {
            meta.updated = now;
            if !meta.protected {
                meta.title = title;
            }
            if meta.linked_path.is_some() {
                meta.file_dirty = true;
            }
            self.changed(cx);
        }
    }

    /// Applies `f` to a note's metadata and saves the index.
    pub fn update_meta(
        &mut self,
        id: &NoteId,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut NoteMeta),
    ) {
        if let Some(meta) = self.index.get_mut(id) {
            f(meta);
            self.changed(cx);
        }
    }

    /// Forgets a note that was never typed in (its file, if any, is removed).
    pub fn discard(&mut self, id: &NoteId, cx: &mut Context<Self>) {
        if self.index.remove(id).is_some() {
            let state = app_state(cx);
            state.writer.remove(state.store.plain_path(id));
            self.changed(cx);
        }
    }

    /// Moves the note's file to `trash/` (purged after 30 days) and drops it from the index.
    pub fn delete(&mut self, id: &NoteId, cx: &mut Context<Self>) {
        let Some(meta) = self.index.remove(id) else {
            return;
        };
        let state = app_state(cx);
        let now = state.now();
        let (from, ext) = if meta.protected {
            (state.store.sealed_path(id), "spad")
        } else {
            (state.store.plain_path(id), "txt")
        };
        let to = state.store.trash_path(id, ext, now);
        state.writer.rename(from.clone(), to.clone());
        self.trashing.push((from, to));
        self.changed(cx);
    }

    /// Re-queues moves to the trash that failed; forgets the ones that are done.
    pub fn retry_trash(&mut self, cx: &mut Context<Self>) {
        let writer = app_state(cx).writer.clone();
        let failures = writer.failures();
        self.trashing.retain(|(from, to)| {
            if writer.pending(from) {
                return true;
            }
            if failures.iter().any(|(p, _)| p == from) {
                writer.rename(from.clone(), to.clone());
                return true;
            }
            false
        });
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DEBOUNCE).await;
            this.update(cx, |notes, cx| notes.flush(cx)).ok();
        }));
        cx.emit(NotesEvent::IndexChanged);
        cx.notify();
    }

    /// Queues `index.json` now if it changed.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        self.save_task = None;
        let state = app_state(cx);
        let index_path = state.store.index_path();
        // A failed write is retried even without new changes.
        let failed = || {
            state
                .writer
                .failures()
                .iter()
                .any(|(p, _)| *p == index_path)
        };
        if !self.dirty && !failed() {
            return;
        }
        self.dirty = false;
        match serde_json::to_vec_pretty(&self.index) {
            Ok(bytes) => state.writer.write(state.store.index_path(), bytes),
            Err(e) => log::error!("can't serialize the index: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use gpui::{AppContext, TestAppContext};

    #[gpui::test]
    fn create_touch_and_persist(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let notes = cx.update(|cx| cx.new(|cx| Notes::load(cx)));
        let id = notes.update(cx, |n, cx| n.create(cx));
        test_support::advance_clock(1000);
        notes.update(cx, |n, cx| {
            n.touch(&id, Some("Hello".into()), cx);
            n.flush(cx);
        });
        test_support::flush(cx);
        let on_disk = sweetpad_core::store::Store::new(dir.path().to_path_buf()).load_index();
        let meta = on_disk.get(&id).expect("saved");
        assert_eq!(meta.title.as_deref(), Some("Hello"));
        assert!(meta.updated > meta.created);
    }

    #[gpui::test]
    fn touch_never_stores_title_of_protected_note(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let notes = cx.update(|cx| cx.new(|cx| Notes::load(cx)));
        let id = notes.update(cx, |n, cx| n.create(cx));
        notes.update(cx, |n, cx| {
            n.update_meta(&id, cx, |m| {
                m.protected = true;
                m.title = None;
            });
            n.touch(&id, Some("secret".into()), cx);
            assert_eq!(n.get(&id).unwrap().title, None);
        });
    }

    #[gpui::test]
    fn delete_trashes_and_discard_forgets(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let notes = cx.update(|cx| cx.new(|cx| Notes::load(cx)));
        let kept = notes.update(cx, |n, cx| n.create(cx));
        let gone = notes.update(cx, |n, cx| n.create(cx));
        let store = sweetpad_core::store::Store::new(dir.path().to_path_buf());
        std::fs::create_dir_all(store.notes_dir()).unwrap();
        std::fs::write(store.plain_path(&kept), "text").unwrap();
        notes.update(cx, |n, cx| {
            n.delete(&kept, cx);
            n.discard(&gone, cx);
            assert!(n.recents().is_empty());
        });
        test_support::flush(cx);
        assert!(!store.plain_path(&kept).exists());
        let trashed: Vec<_> = std::fs::read_dir(store.trash_dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(trashed.len(), 1);
        assert!(trashed[0].starts_with(kept.as_str()) && trashed[0].ends_with(".txt"));
    }
}
