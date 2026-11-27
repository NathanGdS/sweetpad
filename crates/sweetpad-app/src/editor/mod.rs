//! The text editor view: one buffer, one selection, undo history and IME input.
//!
//! Every change to the text goes through [`Editor::apply_edit`], which records history,
//! emits [`EditorEvent::Edited`] and repaints.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, Pixels, UTF16Selection, Window, canvas, div, prelude::*,
};
use sweetpad_core::buffer::Buffer;
use sweetpad_core::history::{EditKind, History};
use sweetpad_core::selection::{Motion, Selection, move_selection};

use crate::actions::*;
use crate::keymap::EDITOR_CONTEXT;

/// Spaces inserted by Tab.
const TAB: &str = "    ";
/// Lines moved by PageUp/PageDown until the editor knows its visible height.
const FALLBACK_PAGE_LINES: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorMode {
    /// A note: Enter inserts a newline, Tab inserts spaces.
    MultiLine,
    /// A one-line field: Enter confirms, Esc cancels.
    SingleLine,
    /// Like `SingleLine`, shown as bullets, and never copied to the clipboard.
    Password,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    Edited,
    SelectionChanged,
    Confirm,
    Cancel,
}

pub struct Editor {
    pub(crate) focus_handle: FocusHandle,
    mode: EditorMode,
    buffer: Buffer,
    selection: Selection,
    /// IME composition range (bytes), underlined while the user composes.
    marked_range: Option<Range<usize>>,
    history: History,
    read_only: bool,
    /// Column (in chars) that Up/Down try to keep.
    goal_column: Option<usize>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Editor {
    pub fn new(mode: EditorMode, text: &str, cx: &mut Context<Self>) -> Editor {
        Editor {
            focus_handle: cx.focus_handle(),
            mode,
            buffer: Buffer::new(text),
            selection: Selection::caret(0),
            marked_range: None,
            history: History::default(),
            read_only: false,
            goal_column: None,
        }
    }

    pub fn mode(&self) -> EditorMode {
        self.mode
    }

    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    /// Replaces the whole text and forgets undo history (a different note was loaded).
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer = Buffer::new(text);
        self.selection = Selection::caret(0);
        self.marked_range = None;
        self.history = History::default();
        self.goal_column = None;
        cx.notify();
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    pub fn set_selection(&mut self, selection: Selection, cx: &mut Context<Self>) {
        let selection = Selection {
            anchor: self.buffer.clip(selection.anchor),
            head: self.buffer.clip(selection.head),
        };
        self.goal_column = None;
        self.select(selection, cx);
    }

    /// Replaces the selection with `text` (used by find/replace and other commands).
    pub fn replace_selection(&mut self, text: &str, kind: EditKind, cx: &mut Context<Self>) {
        self.history.break_group();
        self.apply_edit(self.selection.range(), text, kind, cx);
        self.history.break_group();
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// What is drawn: the text, or one bullet per char in password mode.
    pub fn display_text(&self) -> String {
        match self.mode {
            EditorMode::Password => "•".repeat(self.buffer.text().chars().count()),
            _ => self.buffer.text().to_string(),
        }
    }

    // ---- editing core -------------------------------------------------------------

    /// The one place the text changes. Returns false when nothing was applied.
    fn apply_edit(
        &mut self,
        range: Range<usize>,
        text: &str,
        kind: EditKind,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.read_only {
            return false;
        }
        let range = self.buffer.clip(range.start)..self.buffer.clip(range.end);
        if range.is_empty() && text.is_empty() {
            return false;
        }
        let before = self.selection;
        let edit = self.buffer.replace(range.clone(), text);
        self.selection = Selection::caret(range.start + text.len());
        self.marked_range = None;
        self.goal_column = None;
        self.history
            .record(edit, before, self.selection, kind, now_ms());
        cx.emit(EditorEvent::Edited);
        cx.notify();
        true
    }

    /// An edit made by a key binding, not by the IME: tell the platform input so its
    /// view of the text stays in step.
    fn edit_from_action(
        &mut self,
        range: Range<usize>,
        text: &str,
        kind: EditKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.apply_edit(range, text, kind, cx) {
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    fn select(&mut self, selection: Selection, cx: &mut Context<Self>) {
        if selection != self.selection {
            self.selection = selection;
            self.history.break_group();
            cx.emit(EditorEvent::SelectionChanged);
        }
        cx.notify();
    }

    fn select_from_action(
        &mut self,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select(selection, cx);
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn motion(
        &mut self,
        motion: Motion,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.goal_column = None;
        let selection = move_selection(&self.buffer, self.selection, motion, extend);
        self.select_from_action(selection, window, cx);
    }

    /// Moves `lines` logical lines up (negative) or down, keeping the goal column.
    fn vertical(
        &mut self,
        lines: isize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !extend && !self.selection.is_empty() && lines != 0 {
            let edge = if lines < 0 {
                self.selection.range().start
            } else {
                self.selection.range().end
            };
            self.selection = Selection::caret(edge);
        }
        let head = self.selection.head;
        let point = self.buffer.offset_to_point(head);
        let line_start = self.buffer.line_range(point.line).start;
        let goal = *self
            .goal_column
            .get_or_insert_with(|| self.buffer.slice(line_start..head).chars().count());
        let last_line = self.buffer.line_count() - 1;
        let target_line = point.line as isize + lines;
        let new_head = if target_line < 0 {
            0
        } else if target_line as usize > last_line {
            self.buffer.len()
        } else {
            let range = self.buffer.line_range(target_line as usize);
            let line = self.buffer.slice(range.clone());
            let column = line.char_indices().nth(goal).map_or(line.len(), |(i, _)| i);
            self.buffer.clip(range.start + column)
        };
        let selection = if extend {
            Selection {
                anchor: self.selection.anchor,
                head: new_head,
            }
        } else {
            Selection::caret(new_head)
        };
        self.select_from_action(selection, window, cx);
    }

    fn delete_to(
        &mut self,
        target: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        kind: EditKind,
    ) {
        let range = if self.selection.is_empty() {
            let caret = self.selection.head;
            caret.min(target)..caret.max(target)
        } else {
            self.selection.range()
        };
        self.edit_from_action(range, "", kind, window, cx);
    }

    fn is_single_line(&self) -> bool {
        self.mode != EditorMode::MultiLine
    }

    // ---- actions ------------------------------------------------------------------

    fn move_left(&mut self, _: &MoveLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::Left, false, w, cx);
    }
    fn move_right(&mut self, _: &MoveRight, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::Right, false, w, cx);
    }
    fn move_up(&mut self, _: &MoveUp, w: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, false, w, cx);
    }
    fn move_down(&mut self, _: &MoveDown, w: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, false, w, cx);
    }
    fn move_word_left(&mut self, _: &MoveWordLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::WordLeft, false, w, cx);
    }
    fn move_word_right(&mut self, _: &MoveWordRight, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::WordRight, false, w, cx);
    }
    fn move_line_start(&mut self, _: &MoveLineStart, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::LineStart, false, w, cx);
    }
    fn move_line_end(&mut self, _: &MoveLineEnd, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::LineEnd, false, w, cx);
    }
    fn move_doc_start(&mut self, _: &MoveDocStart, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::DocStart, false, w, cx);
    }
    fn move_doc_end(&mut self, _: &MoveDocEnd, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::DocEnd, false, w, cx);
    }
    fn page_up(&mut self, _: &PageUp, w: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-(FALLBACK_PAGE_LINES as isize), false, w, cx);
    }
    fn page_down(&mut self, _: &PageDown, w: &mut Window, cx: &mut Context<Self>) {
        self.vertical(FALLBACK_PAGE_LINES as isize, false, w, cx);
    }
    fn select_left(&mut self, _: &SelectLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::Left, true, w, cx);
    }
    fn select_right(&mut self, _: &SelectRight, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::Right, true, w, cx);
    }
    fn select_up(&mut self, _: &SelectUp, w: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, true, w, cx);
    }
    fn select_down(&mut self, _: &SelectDown, w: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, true, w, cx);
    }
    fn select_word_left(&mut self, _: &SelectWordLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::WordLeft, true, w, cx);
    }
    fn select_word_right(&mut self, _: &SelectWordRight, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::WordRight, true, w, cx);
    }
    fn select_line_start(&mut self, _: &SelectLineStart, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::LineStart, true, w, cx);
    }
    fn select_line_end(&mut self, _: &SelectLineEnd, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::LineEnd, true, w, cx);
    }
    fn select_doc_start(&mut self, _: &SelectDocStart, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::DocStart, true, w, cx);
    }
    fn select_doc_end(&mut self, _: &SelectDocEnd, w: &mut Window, cx: &mut Context<Self>) {
        self.motion(Motion::DocEnd, true, w, cx);
    }
    fn select_page_up(&mut self, _: &SelectPageUp, w: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-(FALLBACK_PAGE_LINES as isize), true, w, cx);
    }
    fn select_page_down(&mut self, _: &SelectPageDown, w: &mut Window, cx: &mut Context<Self>) {
        self.vertical(FALLBACK_PAGE_LINES as isize, true, w, cx);
    }
    fn select_all(&mut self, _: &SelectAll, w: &mut Window, cx: &mut Context<Self>) {
        self.goal_column = None;
        let all = Selection {
            anchor: 0,
            head: self.buffer.len(),
        };
        self.select_from_action(all, w, cx);
    }

    fn backspace(&mut self, _: &Backspace, w: &mut Window, cx: &mut Context<Self>) {
        let target = self.buffer.prev_grapheme(self.selection.head);
        self.delete_to(target, w, cx, EditKind::Delete);
    }
    fn delete(&mut self, _: &Delete, w: &mut Window, cx: &mut Context<Self>) {
        let target = self.buffer.next_grapheme(self.selection.head);
        self.delete_to(target, w, cx, EditKind::Delete);
    }
    fn delete_word_left(&mut self, _: &DeleteWordLeft, w: &mut Window, cx: &mut Context<Self>) {
        let target = self.buffer.prev_word_start(self.selection.head);
        self.delete_to(target, w, cx, EditKind::Other);
    }
    fn delete_word_right(&mut self, _: &DeleteWordRight, w: &mut Window, cx: &mut Context<Self>) {
        let target = self.buffer.next_word_end(self.selection.head);
        self.delete_to(target, w, cx, EditKind::Other);
    }

    fn newline(&mut self, _: &Newline, w: &mut Window, cx: &mut Context<Self>) {
        if self.is_single_line() {
            cx.emit(EditorEvent::Confirm);
        } else {
            self.edit_from_action(self.selection.range(), "\n", EditKind::Insert, w, cx);
        }
    }

    fn tab(&mut self, _: &Tab, w: &mut Window, cx: &mut Context<Self>) {
        if self.is_single_line() {
            // Let the surrounding view move focus.
            cx.propagate();
        } else {
            self.edit_from_action(self.selection.range(), TAB, EditKind::Insert, w, cx);
        }
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Confirm);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Cancel);
        cx.propagate();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.mode == EditorMode::Password || self.selection.is_empty() {
            return;
        }
        let text = self.buffer.slice(self.selection.range()).to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn cut(&mut self, _: &Cut, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode == EditorMode::Password || self.selection.is_empty() || self.read_only {
            return;
        }
        self.copy(&Copy, w, cx);
        self.history.break_group();
        self.edit_from_action(self.selection.range(), "", EditKind::Other, w, cx);
    }

    fn paste(&mut self, _: &Paste, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.history.break_group();
            self.edit_from_action(self.selection.range(), &text, EditKind::Other, w, cx);
        }
    }

    fn undo(&mut self, _: &Undo, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(selection) = self.history.undo(&mut self.buffer) {
            self.after_history_step(selection, w, cx);
        }
    }

    fn redo(&mut self, _: &Redo, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(selection) = self.history.redo(&mut self.buffer) {
            self.after_history_step(selection, w, cx);
        }
    }

    fn after_history_step(&mut self, selection: Selection, w: &mut Window, cx: &mut Context<Self>) {
        self.selection = Selection {
            anchor: self.buffer.clip(selection.anchor),
            head: self.buffer.clip(selection.head),
        };
        self.marked_range = None;
        self.goal_column = None;
        cx.emit(EditorEvent::Edited);
        cx.notify();
        w.notify_text_input_changed(&self.focus_handle);
    }

    // ---- UTF-16 helpers (the platform input speaks UTF-16) --------------------------

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.buffer.offset_to_utf16(range.start)..self.buffer.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.buffer.offset_from_utf16(range.start)..self.buffer.offset_from_utf16(range.end)
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.buffer.slice(range).to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selection.range()),
            reversed: self.selection.reversed(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = if self.is_single_line() {
            text.replace(['\r', '\n'], " ")
        } else {
            text.to_string()
        };
        let range = range_utf16
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selection.range());
        self.apply_edit(range, &text, EditKind::Insert, cx);
        self.marked_range = None;
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selection.range());
        let start = self.buffer.clip(range.start);
        if !self.apply_edit(range, new_text, EditKind::Insert, cx) {
            self.marked_range = None;
            return;
        }
        self.marked_range = (!new_text.is_empty()).then(|| start..start + new_text.len());
        if let Some(selected) = new_selected_range_utf16 {
            let base = self.buffer.offset_to_utf16(start);
            let inserted = new_text.encode_utf16().count();
            let r = self.range_from_utf16(
                &(base + selected.start.min(inserted)..base + selected.end.min(inserted)),
            );
            self.selection = Selection {
                anchor: r.start,
                head: r.end,
            };
        }
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        None
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_from_utf16(&range_utf16);
        self.goal_column = None;
        self.select(
            Selection {
                anchor: range.start,
                head: range.end,
            },
            cx,
        );
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.buffer.offset_to_utf16(self.buffer.len()))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.read_only
    }
}

impl Render for Editor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let focus = self.focus_handle.clone();
        div()
            .id("editor")
            .key_context(EDITOR_CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::move_word_left))
            .on_action(cx.listener(Self::move_word_right))
            .on_action(cx.listener(Self::move_line_start))
            .on_action(cx.listener(Self::move_line_end))
            .on_action(cx.listener(Self::move_doc_start))
            .on_action(cx.listener(Self::move_doc_end))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_line_start))
            .on_action(cx.listener(Self::select_line_end))
            .on_action(cx.listener(Self::select_doc_start))
            .on_action(cx.listener(Self::select_doc_end))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .child(self.display_text())
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests;
