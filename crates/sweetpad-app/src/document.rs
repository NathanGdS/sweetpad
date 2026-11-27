//! One open note: its id and the editor that holds its text.

use std::path::PathBuf;

use gpui::{AppContext, Context, Entity, EventEmitter, SharedString, Subscription, Task};
use sweetpad_core::ids::NoteId;
use sweetpad_core::note::title_from_content;

use crate::app_state::app_state;
use crate::editor::{Editor, EditorEvent, EditorMode};
use crate::persistence::AUTOSAVE_DEBOUNCE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentEvent {
    /// The text changed (autosave listens).
    Edited,
}

pub struct Document {
    pub note: NoteId,
    pub editor: Entity<Editor>,
    /// The user typed in this note since it was opened (an untouched new note is discarded
    /// on close).
    pub ever_edited: bool,
    /// Edits not yet queued for writing.
    dirty: bool,
    autosave: Option<Task<()>>,
    char_count: usize,
    _subscription: Subscription,
}

impl EventEmitter<DocumentEvent> for Document {}

impl Document {
    pub fn new(note: NoteId, text: &str, cx: &mut Context<Self>) -> Document {
        let editor = cx.new(|cx| Editor::new(EditorMode::MultiLine, text, cx));
        let subscription = cx.subscribe(&editor, |doc, editor, event, cx| {
            if *event == EditorEvent::Edited {
                doc.ever_edited = true;
                doc.dirty = true;
                doc.schedule_autosave(cx);
                doc.char_count = editor.read(cx).text().chars().count();
                cx.emit(DocumentEvent::Edited);
                cx.notify();
            } else if *event == EditorEvent::SelectionChanged {
                cx.notify();
            }
        });
        Document {
            note,
            editor,
            ever_edited: false,
            dirty: false,
            autosave: None,
            char_count: text.chars().count(),
            _subscription: subscription,
        }
    }

    /// First non-empty line, up to 60 chars, or "Untitled".
    pub fn title(&self, cx: &gpui::App) -> SharedString {
        title_from_content(self.editor.read(cx).text()).into()
    }

    pub fn char_count(&self) -> usize {
        self.char_count
    }

    /// Where the note's text is written.
    pub fn path(&self, cx: &gpui::App) -> PathBuf {
        app_state(cx).store.plain_path(&self.note)
    }

    /// Restarts the debounce timer (dropping the old task cancels it).
    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DEBOUNCE).await;
            this.update(cx, |doc, cx| doc.flush(cx)).ok();
        }));
    }

    /// Queues the text for writing now if it changed.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        self.autosave = None;
        if self.dirty {
            self.write(cx);
        }
    }

    /// Queues the current text regardless of `dirty` (retry after a failed write).
    pub fn write(&mut self, cx: &mut Context<Self>) {
        self.dirty = false;
        let bytes = self.editor.read(cx).text().as_bytes().to_vec();
        let state = app_state(cx);
        state.writer.write(self.path(cx), bytes);
    }

    /// Drops pending edits without writing (the note is being deleted).
    pub fn cancel_autosave(&mut self) {
        self.autosave = None;
        self.dirty = false;
    }

    /// The last write of this note failed (after the writer's own retries).
    pub fn save_failed(&self, cx: &gpui::App) -> bool {
        let path = self.path(cx);
        app_state(cx)
            .writer
            .failures()
            .iter()
            .any(|(p, _)| *p == path)
    }
}
