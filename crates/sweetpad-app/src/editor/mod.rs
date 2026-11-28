//! The text editor view: one buffer, one selection, undo history and IME input.
//!
//! Every change to the text goes through [`Editor::apply_edit`], which records history,
//! emits [`EditorEvent::Edited`] and repaints.

use std::ops::Range;

mod element;
mod layout;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollEvent, SharedString, UTF16Selection, Window, div, point, prelude::*, px,
    rgba,
};
use sweetpad_core::buffer::Buffer;
use sweetpad_core::history::{EditKind, History};
use sweetpad_core::selection::{Motion, Selection, move_selection};

use crate::actions::*;
use crate::keymap::EDITOR_CONTEXT;
use element::{CARET_WIDTH, EditorElement};
use layout::LineLayouts;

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

/// How the editor draws text. Themes and zoom set it.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorStyle {
    pub font_family: SharedString,
    pub font_size: Pixels,
    pub wrap: bool,
    pub text: Hsla,
    pub selection: Hsla,
    pub cursor: Hsla,
    pub find_match: Hsla,
}

impl Default for EditorStyle {
    fn default() -> Self {
        EditorStyle {
            font_family: sweetpad_core::settings::DEFAULT_FONT_FAMILY.into(),
            font_size: px(sweetpad_core::settings::DEFAULT_FONT_SIZE),
            wrap: true,
            text: rgba(0x1f2328ff).into(),
            selection: rgba(0xb6d7ffff).into(),
            cursor: rgba(0x1f2328ff).into(),
            find_match: rgba(0xffd33d66).into(),
        }
    }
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
    /// x that Up/Down try to keep (sticky across short lines).
    goal_x: Option<Pixels>,
    style: EditorStyle,
    layouts: LineLayouts,
    scroll: Point<Pixels>,
    last_bounds: Option<Bounds<Pixels>>,
    /// Keep the caret in view on the next frame (set by edits and motions).
    autoscroll_pending: bool,
    /// Ranges drawn with the find-match color.
    highlights: Vec<Range<usize>>,
    /// The left button is down inside the editor (drag extends the selection).
    selecting: bool,
    /// Hint shown while the text is empty (one-line fields).
    placeholder: Option<SharedString>,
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
            goal_x: None,
            style: EditorStyle::default(),
            layouts: LineLayouts::default(),
            scroll: Point::default(),
            last_bounds: None,
            autoscroll_pending: false,
            highlights: Vec::new(),
            selecting: false,
            placeholder: None,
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
        self.goal_x = None;
        self.layouts.invalidate_all();
        self.scroll = Point::default();
        self.highlights.clear();
        cx.notify();
    }

    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = Some(text.into());
        cx.notify();
    }

    pub fn style(&self) -> &EditorStyle {
        &self.style
    }

    pub fn set_style(&mut self, style: EditorStyle, cx: &mut Context<Self>) {
        if style != self.style {
            self.style = style;
            self.layouts.invalidate_all();
            self.goal_x = None;
            self.autoscroll_pending = true;
            cx.notify();
        }
    }

    /// Ranges painted as find matches.
    pub fn set_highlights(&mut self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        self.highlights = ranges;
        cx.notify();
    }

    /// Ranges drawn with the find-match color (sorted, non-overlapping).
    pub fn highlights(&self) -> &[Range<usize>] {
        &self.highlights
    }

    pub fn scroll_offset(&self) -> Point<Pixels> {
        self.scroll
    }

    /// Restores a vertical scroll position (clamped on the next layout) instead of
    /// scrolling to the caret.
    pub fn set_scroll_y(&mut self, y: Pixels, cx: &mut Context<Self>) {
        self.scroll.y = y.max(px(0.));
        self.autoscroll_pending = false;
        cx.notify();
    }

    /// Where the text area was last painted (window coordinates).
    pub fn last_bounds(&self) -> Option<Bounds<Pixels>> {
        self.last_bounds
    }

    /// Lines shaped so far; a repaint with unchanged text must not add to it.
    pub fn shape_count(&self) -> usize {
        self.layouts.shape_count()
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    pub fn set_selection(&mut self, selection: Selection, cx: &mut Context<Self>) {
        let selection = Selection {
            anchor: self.buffer.clip_grapheme(selection.anchor),
            head: self.buffer.clip_grapheme(selection.head),
        };
        self.goal_x = None;
        self.autoscroll_pending = true;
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
        let text = clean_input(self.mode, text);
        let text = text.as_str();
        if range.is_empty() && text.is_empty() {
            return false;
        }
        let before = self.selection;
        let first_line = self.buffer.offset_to_point(range.start).line;
        let old_last_line = self.buffer.offset_to_point(range.end).line;
        let edit = self.buffer.replace(range.clone(), text);
        let new_last_line = self.buffer.offset_to_point(range.start + text.len()).line;
        self.layouts.splice(
            &self.buffer,
            first_line..old_last_line + 1,
            new_last_line - first_line + 1,
        );
        self.selection = Selection::caret(range.start + text.len());
        self.marked_range = None;
        self.goal_x = None;
        self.autoscroll_pending = true;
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
        self.goal_x = None;
        self.autoscroll_pending = true;
        let selection = move_selection(&self.buffer, self.selection, motion, extend);
        self.select_from_action(selection, window, cx);
    }

    /// Moves `rows` visual rows up (negative) or down, keeping the goal x.
    fn vertical(&mut self, rows: isize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !extend && !self.selection.is_empty() {
            let edge = if rows < 0 {
                self.selection.range().start
            } else {
                self.selection.range().end
            };
            self.selection = Selection::caret(edge);
        }
        self.sync_layouts(window);
        let goal = match self.goal_x {
            Some(x) => x,
            None => self.caret_x(self.selection.head, window),
        };
        let mut head = self.selection.head;
        for _ in 0..rows.unsigned_abs() {
            let next = self.visual_step(head, rows > 0, goal, window);
            if next == head {
                break;
            }
            head = next;
        }
        let selection = if extend {
            Selection {
                anchor: self.selection.anchor,
                head,
            }
        } else {
            Selection::caret(head)
        };
        self.autoscroll_pending = true;
        self.select_from_action(selection, window, cx);
        self.goal_x = Some(goal);
    }

    fn page(&mut self, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.page_rows();
        let delta = self.line_height() * rows as f32;
        self.scroll.y += if down { delta } else { -delta };
        self.clamp_scroll();
        let signed = if down {
            rows as isize
        } else {
            -(rows as isize)
        };
        self.vertical(signed, extend, window, cx);
    }

    /// Buffer offset under a window position.
    fn offset_at(&mut self, position: Point<Pixels>, window: &Window) -> usize {
        let Some(bounds) = self.last_bounds else {
            return self.selection.head;
        };
        self.sync_layouts(window);
        let local = position - bounds.origin + self.scroll;
        self.offset_for_position(local, window)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        let offset = self.offset_at(event.position, window);
        self.goal_x = None;
        self.autoscroll_pending = true;
        let selection = match event.click_count {
            1 if event.modifiers.shift => Selection {
                anchor: self.selection.anchor,
                head: offset,
            },
            1 => Selection::caret(offset),
            2 => {
                let word = self.buffer.word_range_at(offset);
                Selection {
                    anchor: word.start,
                    head: word.end,
                }
            }
            _ => {
                let line = self.buffer.offset_to_point(offset).line;
                let range = self.buffer.line_range(line);
                Selection {
                    anchor: range.start,
                    head: (range.end + 1).min(self.buffer.len()),
                }
            }
        };
        self.selecting = event.click_count == 1;
        self.select_from_action(selection, window, cx);
    }

    pub(super) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selecting || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let head = self.offset_at(event.position, window);
        self.autoscroll_pending = true;
        let selection = Selection {
            anchor: self.selection.anchor,
            head,
        };
        self.select_from_action(selection, window, cx);
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(self.line_height());
        self.scroll = point(self.scroll.x - delta.x, self.scroll.y - delta.y);
        self.clamp_scroll();
        cx.notify();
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
        self.page(false, false, w, cx);
    }
    fn page_down(&mut self, _: &PageDown, w: &mut Window, cx: &mut Context<Self>) {
        self.page(true, false, w, cx);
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
        self.page(false, true, w, cx);
    }
    fn select_page_down(&mut self, _: &SelectPageDown, w: &mut Window, cx: &mut Context<Self>) {
        self.page(true, true, w, cx);
    }
    fn select_all(&mut self, _: &SelectAll, w: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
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
            self.paste_text(&text, w, cx);
        }
    }

    /// A paste is always its own undo step, however large.
    fn paste_text(&mut self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.history.break_group();
        self.edit_from_action(self.selection.range(), text, EditKind::Other, w, cx);
        self.history.break_group();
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
            anchor: self.buffer.clip_grapheme(selection.anchor),
            head: self.buffer.clip_grapheme(selection.head),
        };
        self.marked_range = None;
        self.goal_x = None;
        self.layouts.invalidate_all();
        self.autoscroll_pending = true;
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
        let range = range_utf16
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selection.range());
        self.apply_edit(range, text, EditKind::Insert, cx);
        self.marked_range = None;
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.paste_text(&text, window, cx);
        }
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
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let lh = self.line_height();
        let origin = element_bounds.origin - self.scroll;
        let start = self.position_for_offset(range.start, window);
        let end = self.position_for_offset(range.end, window);
        let end_x = if end.y == start.y { end.x } else { start.x };
        Some(Bounds::from_corners(
            origin + start,
            origin + point(end_x, start.y + lh),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        let local = point - bounds.origin + self.scroll;
        let offset = self.offset_for_position(local, window);
        Some(self.buffer.offset_to_utf16(offset))
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_from_utf16(&range_utf16);
        self.goal_x = None;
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
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(EditorElement::new(cx.entity()))
            .when_some(
                self.placeholder
                    .clone()
                    .filter(|_| self.buffer.text().is_empty() && self.marked_range.is_none()),
                |d, hint| {
                    let selector = format!("placeholder-{hint}");
                    d.child(
                        div()
                            .debug_selector(move || selector.clone())
                            .absolute()
                            .top_0()
                            .left(px(CARET_WIDTH + 1.))
                            .h(self.line_height())
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .font_family(self.style.font_family.clone())
                            .text_size(self.style.font_size)
                            .text_color(self.style.text.opacity(0.45))
                            .child(hint),
                    )
                },
            )
    }
}

/// Text as it enters the buffer: LF newlines, and no newlines at all in one-line fields.
fn clean_input(mode: EditorMode, text: &str) -> String {
    let text = sweetpad_core::textfile::normalize_newlines(text);
    match mode {
        EditorMode::MultiLine => text,
        _ => text.replace('\n', " "),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests;
