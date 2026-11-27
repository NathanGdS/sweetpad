//! One open note: its id and the editor that holds its text.

use gpui::{AppContext, Context, Entity, EventEmitter, SharedString, Subscription};
use sweetpad_core::ids::NoteId;
use sweetpad_core::note::title_from_content;

use crate::editor::{Editor, EditorEvent, EditorMode};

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
}
