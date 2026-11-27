use std::cell::RefCell;
use std::rc::Rc;

use gpui::{ClipboardItem, Entity, EntityInputHandler, TestAppContext, VisualTestContext};
use sweetpad_core::selection::Selection;

use super::*;

fn editor<'a>(
    cx: &'a mut TestAppContext,
    mode: EditorMode,
    text: &str,
) -> (Entity<Editor>, &'a mut VisualTestContext) {
    cx.update(|cx| cx.bind_keys(crate::keymap::bindings()));
    let text = text.to_string();
    let (view, cx) = cx.add_window_view(move |_, cx| Editor::new(mode, &text, cx));
    let handle = view.read_with(cx, |e, _| e.focus_handle.clone());
    cx.update(|window, cx| handle.focus(window, cx));
    cx.run_until_parked();
    (view, cx)
}

fn text(view: &Entity<Editor>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |e, _| e.text().to_string())
}

fn events(view: &Entity<Editor>, cx: &mut VisualTestContext) -> Rc<RefCell<Vec<EditorEvent>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, e: &EditorEvent, _| {
            sink.borrow_mut().push(e.clone())
        })
        .detach()
    });
    log
}

#[gpui::test]
fn typing_inserts_text(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    cx.simulate_input("hello");
    assert_eq!(text(&view, cx), "hello");
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(5)
    );
}

#[gpui::test]
fn typing_emits_edited(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    let log = events(&view, cx);
    cx.simulate_input("a");
    assert!(log.borrow().contains(&EditorEvent::Edited));
}

#[gpui::test]
fn enter_inserts_newline_multiline(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    cx.simulate_input("a");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("b");
    assert_eq!(text(&view, cx), "a\nb");
}

#[gpui::test]
fn enter_confirms_single_line(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::SingleLine, "x");
    let log = events(&view, cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(text(&view, cx), "x");
    assert_eq!(*log.borrow(), vec![EditorEvent::Confirm]);
    cx.simulate_keystrokes("escape");
    assert_eq!(log.borrow().last(), Some(&EditorEvent::Cancel));
}

#[gpui::test]
fn backspace_and_word_delete(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    cx.simulate_input("foo bar");
    cx.simulate_keystrokes("ctrl-backspace");
    assert_eq!(text(&view, cx), "foo ");
    cx.simulate_keystrokes("backspace");
    assert_eq!(text(&view, cx), "foo");
    cx.simulate_keystrokes("home delete");
    assert_eq!(text(&view, cx), "oo");
    cx.simulate_keystrokes("ctrl-delete");
    assert_eq!(text(&view, cx), "");
    cx.simulate_keystrokes("backspace");
    assert_eq!(text(&view, cx), "", "backspace at start does nothing");
}

#[gpui::test]
fn backspace_removes_whole_grapheme(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "a👍🏽");
    cx.simulate_keystrokes("ctrl-end backspace");
    assert_eq!(text(&view, cx), "a");
}

#[gpui::test]
fn shift_arrows_select(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "abc");
    cx.simulate_keystrokes("home shift-right shift-right");
    assert_eq!(view.read_with(cx, |e, _| e.selection().range()), 0..2);
    cx.simulate_keystrokes("right");
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(2)
    );
    cx.simulate_keystrokes("ctrl-a");
    assert_eq!(view.read_with(cx, |e, _| e.selection().range()), 0..3);
}

#[gpui::test]
fn up_down_keep_column(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "abcd\nx\nabcd");
    cx.simulate_keystrokes("ctrl-home right right right down");
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(6)
    );
    cx.simulate_keystrokes("down");
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(10)
    );
    cx.simulate_keystrokes("up up");
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(3)
    );
    cx.simulate_keystrokes("up");
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(0)
    );
}

#[gpui::test]
fn typing_replaces_selection(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "hello world");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("x");
    assert_eq!(text(&view, cx), "x");
}

#[gpui::test]
fn tab_inserts_four_spaces(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    cx.simulate_keystrokes("tab");
    assert_eq!(text(&view, cx), "    ");
}

#[gpui::test]
fn undo_redo_keys(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    cx.simulate_input("hi there");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&view, cx), "hi");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(text(&view, cx), "hi there");
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(text(&view, cx), "");
    cx.simulate_keystrokes("ctrl-shift-z");
    assert_eq!(text(&view, cx), "hi");
}

#[gpui::test]
fn set_text_resets_history(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    cx.simulate_input("abc");
    view.update(cx, |e, cx| e.set_text("new", cx));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&view, cx), "new");
}

#[gpui::test]
fn read_only_ignores_edits(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "keep");
    view.update(cx, |e, _| e.set_read_only(true));
    cx.simulate_input("x");
    cx.simulate_keystrokes("backspace enter tab ctrl-a ctrl-x");
    assert_eq!(text(&view, cx), "keep");
}

#[gpui::test]
fn ime_marked_text_replaced(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    view.update_in(cx, |e, window, cx| {
        e.replace_and_mark_text_in_range(None, "kan", None, window, cx);
        assert_eq!(e.marked_text_range(window, cx), Some(0..3));
        e.replace_text_in_range(None, "漢", window, cx);
        assert_eq!(e.marked_text_range(window, cx), None);
    });
    assert_eq!(text(&view, cx), "漢");
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(3)
    );
}

#[gpui::test]
fn utf16_selection_round_trip(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "e🙂漢");
    view.update_in(cx, |e, window, cx| {
        assert_eq!(e.text_length_utf16(window, cx), Some(4));
        e.set_selected_text_range(1..3, window, cx);
        assert_eq!(e.selection().range(), 1..5);
        assert_eq!(
            e.selected_text_range(false, window, cx).unwrap().range,
            1..3
        );
        e.set_selected_text_range(3..99, window, cx);
        assert_eq!(e.selection().range(), 5..8);
        let mut actual = None;
        assert_eq!(
            e.text_for_range(1..3, &mut actual, window, cx).as_deref(),
            Some("🙂")
        );
        assert_eq!(actual, Some(1..3));
    });
}

#[gpui::test]
fn ime_marked_selection_is_relative(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "A🙂Z");
    view.update_in(cx, |e, window, cx| {
        e.replace_and_mark_text_in_range(Some(1..3), "é🙂", Some(1..3), window, cx);
        assert_eq!(e.text(), "Aé🙂Z");
        assert_eq!(e.selection().range(), 3..7);
        e.replace_and_mark_text_in_range(None, "", Some(0..0), window, cx);
        assert_eq!(e.text(), "AZ");
        assert_eq!(e.marked_text_range(window, cx), None);
    });
}

#[gpui::test]
fn password_mode_blocks_copy(cx: &mut TestAppContext) {
    let (_view, cx) = editor(cx, EditorMode::Password, "secret");
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("before")
    );
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("before")
    );
}

#[gpui::test]
fn password_mode_displays_bullets(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::Password, "ab🙂");
    assert_eq!(view.read_with(cx, |e, _| e.display_text()), "•••");
}

#[gpui::test]
fn replace_selection_api(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "one two");
    view.update(cx, |e, cx| {
        e.set_selection(Selection { anchor: 4, head: 7 }, cx);
        e.replace_selection("2", EditKind::Other, cx);
    });
    assert_eq!(text(&view, cx), "one 2");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&view, cx), "one two");
}
