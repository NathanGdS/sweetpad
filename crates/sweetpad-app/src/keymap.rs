//! Default key bindings. Editor keys apply inside `key_context("Editor")`.

use gpui::KeyBinding;

use crate::actions::*;
use crate::views::dialog::DIALOG_CONTEXT;
use crate::views::find_bar::{FIND_BAR_CONTEXT, FindNext, FindPrev, OpenFind};
use crate::views::menu::{self, MENU_CONTEXT};
use crate::views::password_prompt::{NextField, PASSWORD_PROMPT_CONTEXT};
use crate::views::quick_switcher::{QUICK_SWITCHER_CONTEXT, SelectNext, SelectPrev};

/// Key context of the editor element.
pub const EDITOR_CONTEXT: &str = "Editor";
/// Key context of the main window.
pub const WORKSPACE_CONTEXT: &str = "Workspace";

pub fn bindings() -> Vec<KeyBinding> {
    let e = Some(EDITOR_CONTEXT);
    let w = Some(WORKSPACE_CONTEXT);
    // Arrows in the switcher's query field move through matches. Listed after the editor
    // bindings so they win over Editor's up/down.
    let switcher_query = format!("{QUICK_SWITCHER_CONTEXT} > {EDITOR_CONTEXT}");
    let q = Some(switcher_query.as_str());
    let m = Some(MENU_CONTEXT);
    let d = Some(DIALOG_CONTEXT);
    let find_query = format!("{FIND_BAR_CONTEXT} > {EDITOR_CONTEXT}");
    let f = Some(find_query.as_str());
    let pw_query = format!("{PASSWORD_PROMPT_CONTEXT} > {EDITOR_CONTEXT}");
    let p = Some(pw_query.as_str());
    vec![
        KeyBinding::new("left", MoveLeft, e),
        KeyBinding::new("right", MoveRight, e),
        KeyBinding::new("up", MoveUp, e),
        KeyBinding::new("down", MoveDown, e),
        KeyBinding::new("ctrl-left", MoveWordLeft, e),
        KeyBinding::new("ctrl-right", MoveWordRight, e),
        KeyBinding::new("home", MoveLineStart, e),
        KeyBinding::new("end", MoveLineEnd, e),
        KeyBinding::new("ctrl-home", MoveDocStart, e),
        KeyBinding::new("ctrl-end", MoveDocEnd, e),
        KeyBinding::new("pageup", PageUp, e),
        KeyBinding::new("pagedown", PageDown, e),
        KeyBinding::new("shift-left", SelectLeft, e),
        KeyBinding::new("shift-right", SelectRight, e),
        KeyBinding::new("shift-up", SelectUp, e),
        KeyBinding::new("shift-down", SelectDown, e),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, e),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, e),
        KeyBinding::new("shift-home", SelectLineStart, e),
        KeyBinding::new("shift-end", SelectLineEnd, e),
        KeyBinding::new("ctrl-shift-home", SelectDocStart, e),
        KeyBinding::new("ctrl-shift-end", SelectDocEnd, e),
        KeyBinding::new("shift-pageup", SelectPageUp, e),
        KeyBinding::new("shift-pagedown", SelectPageDown, e),
        KeyBinding::new("ctrl-a", SelectAll, e),
        KeyBinding::new("backspace", Backspace, e),
        KeyBinding::new("shift-backspace", Backspace, e),
        KeyBinding::new("delete", Delete, e),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, e),
        KeyBinding::new("ctrl-delete", DeleteWordRight, e),
        KeyBinding::new("enter", Newline, e),
        KeyBinding::new("shift-enter", Newline, e),
        KeyBinding::new("tab", Tab, e),
        KeyBinding::new("ctrl-c", Copy, e),
        KeyBinding::new("ctrl-insert", Copy, e),
        KeyBinding::new("ctrl-x", Cut, e),
        KeyBinding::new("shift-delete", Cut, e),
        KeyBinding::new("ctrl-v", Paste, e),
        KeyBinding::new("shift-insert", Paste, e),
        KeyBinding::new("ctrl-z", Undo, e),
        KeyBinding::new("ctrl-y", Redo, e),
        KeyBinding::new("ctrl-shift-z", Redo, e),
        KeyBinding::new("escape", Cancel, e),
        KeyBinding::new("ctrl-n", NewNote, w),
        KeyBinding::new("ctrl-t", NewNote, w),
        KeyBinding::new("ctrl-o", OpenFile, w),
        KeyBinding::new("ctrl-s", Save, w),
        KeyBinding::new("ctrl-shift-s", SaveAs, w),
        KeyBinding::new("ctrl-w", CloseTab, w),
        KeyBinding::new("ctrl-tab", NextTab, w),
        KeyBinding::new("ctrl-shift-tab", PrevTab, w),
        KeyBinding::new("ctrl-b", ToggleSidebar, w),
        KeyBinding::new("ctrl-=", ZoomIn, w),
        KeyBinding::new("ctrl-+", ZoomIn, w),
        KeyBinding::new("ctrl--", ZoomOut, w),
        KeyBinding::new("ctrl-0", ZoomReset, w),
        KeyBinding::new("alt-z", ToggleWordWrap, w),
        KeyBinding::new("ctrl-p", QuickSwitch, w),
        KeyBinding::new("down", SelectNext, q),
        KeyBinding::new("up", SelectPrev, q),
        KeyBinding::new("down", menu::SelectNext, m),
        KeyBinding::new("up", menu::SelectPrev, m),
        KeyBinding::new("enter", Confirm, m),
        KeyBinding::new("escape", Cancel, m),
        KeyBinding::new("ctrl-f", OpenFind, w),
        KeyBinding::new("f3", FindNext, w),
        KeyBinding::new("shift-f3", FindPrev, w),
        KeyBinding::new("shift-enter", FindPrev, f),
        KeyBinding::new("enter", Confirm, d),
        KeyBinding::new("escape", Cancel, d),
        KeyBinding::new("tab", NextField, p),
    ]
}
