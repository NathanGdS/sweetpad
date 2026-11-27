//! One open note: its id and the editor that holds its text.

use std::path::PathBuf;

use gpui::{AppContext, Context, Entity, EventEmitter, SharedString, Subscription, Task};
use sweetpad_core::ids::NoteId;
use sweetpad_core::note::title_from_content;
use sweetpad_core::selection::Selection;
use sweetpad_core::session::TabState;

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
    /// The text is in the editor. A restored background tab is read-only and empty until
    /// its file has been read; it is never discarded or written while loading.
    pub loaded: bool,
    /// Cursor and scroll from the session, kept until the text has loaded.
    pending_state: Option<TabState>,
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
            loaded: true,
            pending_state: None,
            dirty: false,
            autosave: None,
            char_count: text.chars().count(),
            _subscription: subscription,
        }
    }

    /// A tab whose text is still being read from disk.
    pub fn loading(note: NoteId, state: TabState, cx: &mut Context<Self>) -> Document {
        let mut doc = Document::new(note, "", cx);
        doc.loaded = false;
        doc.pending_state = Some(state);
        doc.editor
            .update(cx, |editor, _| editor.set_read_only(true));
        doc
    }

    /// Puts the loaded text in the editor and restores cursor and scroll.
    pub fn finish_loading(&mut self, text: &str, cx: &mut Context<Self>) {
        let state = self.pending_state.take();
        self.editor.update(cx, |editor, cx| {
            editor.set_text(text, cx);
            editor.set_read_only(false);
        });
        self.char_count = text.chars().count();
        self.loaded = true;
        if let Some(state) = state {
            self.apply_state(&state, cx);
        }
        cx.notify();
    }

    /// Restores a saved cursor and scroll position.
    pub fn apply_state(&mut self, state: &TabState, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.set_selection(
                Selection {
                    anchor: state.anchor,
                    head: state.head,
                },
                cx,
            );
            editor.set_scroll_y(gpui::px(state.scroll_y), cx);
        });
    }

    /// Cursor and scroll for the session file.
    pub fn tab_state(&self, cx: &gpui::App) -> TabState {
        if let Some(state) = &self.pending_state {
            return state.clone();
        }
        let editor = self.editor.read(cx);
        let selection = editor.selection();
        TabState {
            note: self.note.clone(),
            anchor: selection.anchor,
            head: selection.head,
            scroll_y: f32::from(editor.scroll_offset().y),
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
        if self.dirty && self.loaded {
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
