use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    ClipboardItem, Context, Entity, EntityInputHandler, Pixels, TestAppContext, VisualTestContext,
    Window, div, point, px,
};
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
fn restored_caret_inside_a_letter_snaps_to_its_start(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::new(EditorMode::MultiLine, "e\u{301}x", cx));
    editor.update(cx, |e, cx| {
        e.set_selection(sweetpad_core::selection::Selection::caret(1), cx)
    });
    assert_eq!(editor.read_with(cx, |e, _| e.selection().head), 0);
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

// ---- layout, painting and scrolling (Task 18) -------------------------------------

struct Host {
    editor: Entity<Editor>,
    width: Pixels,
    height: Pixels,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(self.width)
            .h(self.height)
            .child(self.editor.clone())
    }
}

/// An editor in a fixed-size box, focused, with the default key bindings.
fn hosted<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    width: f32,
    height: f32,
) -> (Entity<Editor>, &'a mut VisualTestContext) {
    cx.update(|cx| cx.bind_keys(crate::keymap::bindings()));
    let text = text.to_string();
    let (host, cx) = cx.add_window_view(move |_, cx| Host {
        editor: cx.new(|cx| Editor::new(EditorMode::MultiLine, &text, cx)),
        width: px(width),
        height: px(height),
    });
    let view = host.read_with(cx, |h, _| h.editor.clone());
    let handle = view.read_with(cx, |e, _| e.focus_handle.clone());
    cx.update(|window, cx| handle.focus(window, cx));
    cx.run_until_parked();
    (view, cx)
}

fn caret(view: &Entity<Editor>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |e, _| e.selection().head)
}

#[gpui::test]
fn paints_and_reports_bounds(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "hello", 400., 300.);
    let bounds = view.read_with(cx, |e, _| e.last_bounds());
    let bounds = bounds.expect("editor was painted");
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
}

#[gpui::test]
fn down_moves_by_visual_row_with_wrap(cx: &mut TestAppContext) {
    let text = format!("{}\nb", "a".repeat(200));
    let (view, cx) = hosted(cx, &text, 200., 300.);
    cx.simulate_keystrokes("ctrl-home down");
    let after = caret(&view, cx);
    assert!(
        after > 0 && after < 200,
        "stayed on the wrapped line: {after}"
    );
    cx.simulate_keystrokes("up");
    assert_eq!(caret(&view, cx), 0);
}

#[gpui::test]
fn goal_column_is_sticky(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "long line\nx\nlong line", 400., 300.);
    cx.simulate_keystrokes("ctrl-home");
    for _ in 0..8 {
        cx.simulate_keystrokes("right");
    }
    cx.simulate_keystrokes("down");
    assert_eq!(caret(&view, cx), 11, "clamped to the end of \"x\"");
    cx.simulate_keystrokes("down");
    assert_eq!(caret(&view, cx), 20, "back to column 8");
}

#[gpui::test]
fn typing_at_bottom_autoscrolls(cx: &mut TestAppContext) {
    let text: Vec<String> = (0..200).map(|i| format!("line {i}")).collect();
    let (view, cx) = hosted(cx, &text.join("\n"), 400., 200.);
    assert_eq!(view.read_with(cx, |e, _| e.scroll_offset().y), px(0.));
    cx.simulate_keystrokes("ctrl-end");
    cx.simulate_input("x");
    let (scroll, bounds) = view.read_with(cx, |e, _| (e.scroll_offset(), e.last_bounds().unwrap()));
    assert!(scroll.y > px(0.), "scrolled down");
    let caret_bounds = view.update_in(cx, |e, window, cx| {
        let len = e.text_length_utf16(window, cx).unwrap();
        e.bounds_for_range(len..len, bounds, window, cx)
    });
    let caret_bounds = caret_bounds.expect("caret has bounds");
    assert!(
        caret_bounds.top() >= bounds.top() && caret_bounds.bottom() <= bounds.bottom(),
        "caret {caret_bounds:?} inside {bounds:?}"
    );
}

#[gpui::test]
fn wheel_scroll_is_clamped(cx: &mut TestAppContext) {
    let text: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
    let (view, cx) = hosted(cx, &text.join("\n"), 400., 200.);
    let bounds = view.read_with(cx, |e, _| e.last_bounds().unwrap());
    let scroll = |cx: &mut VisualTestContext, dy: f32| {
        cx.simulate_event(gpui::ScrollEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        });
    };
    scroll(cx, -100_000.);
    let (y, max) = view.update(cx, |e, _| (e.scroll_offset().y, e.max_scroll().y));
    assert!(max > px(0.));
    assert_eq!(y, max, "clamped at the bottom");
    scroll(cx, 100_000.);
    assert_eq!(view.read_with(cx, |e, _| e.scroll_offset().y), px(0.));
}

#[gpui::test]
fn long_single_line_lays_out_once(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, &"a".repeat(200_000), 400., 300.);
    let first = view.read_with(cx, |e, _| e.shape_count());
    assert!(first >= 1);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |e, _| e.shape_count()),
        first,
        "cache hit"
    );
}

#[gpui::test]
fn edit_reshapes_only_changed_line(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "one\ntwo\nthree", 400., 300.);
    let before = view.read_with(cx, |e, _| e.shape_count());
    cx.simulate_keystrokes("ctrl-home");
    cx.simulate_input("x");
    assert_eq!(view.read_with(cx, |e, _| e.shape_count()), before + 1);
}

#[gpui::test]
fn wrap_off_scrolls_horizontally(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, &"a".repeat(300), 200., 300.);
    view.update(cx, |e, cx| {
        let style = EditorStyle {
            wrap: false,
            ..e.style().clone()
        };
        e.set_style(style, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-end");
    let scroll = view.read_with(cx, |e, _| e.scroll_offset());
    assert!(scroll.x > px(0.), "{scroll:?}");
    cx.simulate_keystrokes("ctrl-home");
    assert_eq!(view.read_with(cx, |e, _| e.scroll_offset().x), px(0.));
}

#[gpui::test]
fn page_down_moves_a_screen(cx: &mut TestAppContext) {
    let text: Vec<String> = (0..100).map(|i| format!("{i}")).collect();
    let (view, cx) = hosted(cx, &text.join("\n"), 400., 200.);
    cx.simulate_keystrokes("ctrl-home pagedown");
    let line = view.read_with(cx, |e, _| e.buffer.offset_to_point(e.selection().head).line);
    let lh = view.read_with(cx, |e, _| e.line_height());
    let bounds = view.read_with(cx, |e, _| e.last_bounds().unwrap());
    let expected = ((bounds.size.height - lh) / lh).floor() as usize;
    assert_eq!(line, expected.max(1));
    cx.simulate_keystrokes("pageup");
    assert_eq!(caret(&view, cx), 0);
}

// ---- mouse (Task 19) ---------------------------------------------------------------

/// Window position of the middle of char `col` on visual row `row`.
fn char_pos(
    view: &Entity<Editor>,
    cx: &mut VisualTestContext,
    row: usize,
    col: f32,
) -> Point<Pixels> {
    let (bounds, lh) = view.read_with(cx, |e, _| (e.last_bounds().unwrap(), e.line_height()));
    // The test text system draws every ASCII char 0.6 em wide.
    let em = px(DEFAULT_TEST_EM);
    point(
        bounds.left() + em * col,
        bounds.top() + lh * row as f32 + lh / 2.,
    )
}

const DEFAULT_TEST_EM: f32 = sweetpad_core::settings::DEFAULT_FONT_SIZE * 0.6;

fn mouse_down(cx: &mut VisualTestContext, position: Point<Pixels>, clicks: usize, shift: bool) {
    cx.simulate_event(gpui::MouseDownEvent {
        position,
        button: gpui::MouseButton::Left,
        modifiers: gpui::Modifiers {
            shift,
            ..Default::default()
        },
        click_count: clicks,
        first_mouse: false,
    });
}

fn mouse_up(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_event(gpui::MouseUpEvent {
        position,
        button: gpui::MouseButton::Left,
        modifiers: Default::default(),
        click_count: 1,
    });
}

#[gpui::test]
fn click_places_caret(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "hello world\nsecond", 400., 300.);
    let p = char_pos(&view, cx, 0, 3.);
    mouse_down(cx, p, 1, false);
    mouse_up(cx, p);
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(3)
    );
    let p = char_pos(&view, cx, 1, 2.);
    mouse_down(cx, p, 1, false);
    mouse_up(cx, p);
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(14)
    );
    // Past the end of a line lands at its end.
    let p = char_pos(&view, cx, 0, 30.);
    mouse_down(cx, p, 1, false);
    mouse_up(cx, p);
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(11)
    );
}

#[gpui::test]
fn click_focuses_editor(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "abc", 400., 300.);
    cx.update(|window, cx| window.blur(cx));
    let p = char_pos(&view, cx, 0, 1.);
    mouse_down(cx, p, 1, false);
    mouse_up(cx, p);
    let focused = cx.update(|window, cx| view.read(cx).focus_handle.is_focused(window));
    assert!(focused);
}

#[gpui::test]
fn drag_selects(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "hello world", 400., 300.);
    let from = char_pos(&view, cx, 0, 1.);
    let to = char_pos(&view, cx, 0, 5.);
    mouse_down(cx, from, 1, false);
    cx.simulate_mouse_move(to, gpui::MouseButton::Left, Default::default());
    mouse_up(cx, to);
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection { anchor: 1, head: 5 }
    );
    // Moving afterwards without the button does not change the selection.
    let away = char_pos(&view, cx, 0, 8.);
    cx.simulate_mouse_move(away, None, Default::default());
    assert_eq!(view.read_with(cx, |e, _| e.selection().head), 5);
}

#[gpui::test]
fn shift_click_extends(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "hello world", 400., 300.);
    let a = char_pos(&view, cx, 0, 2.);
    mouse_down(cx, a, 1, false);
    mouse_up(cx, a);
    let b = char_pos(&view, cx, 0, 7.);
    mouse_down(cx, b, 1, true);
    mouse_up(cx, b);
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection { anchor: 2, head: 7 }
    );
}

#[gpui::test]
fn double_click_selects_word(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "hello world", 400., 300.);
    let p = char_pos(&view, cx, 0, 8.);
    mouse_down(cx, p, 1, false);
    mouse_up(cx, p);
    mouse_down(cx, p, 2, false);
    mouse_up(cx, p);
    assert_eq!(view.read_with(cx, |e, _| e.selection().range()), 6..11);
}

#[gpui::test]
fn triple_click_selects_line(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "one two\nthree", 400., 300.);
    let p = char_pos(&view, cx, 0, 1.);
    mouse_down(cx, p, 3, false);
    mouse_up(cx, p);
    assert_eq!(
        view.read_with(cx, |e, _| e.selection().range()),
        0..8,
        "includes the newline"
    );
    let p = char_pos(&view, cx, 1, 1.);
    mouse_down(cx, p, 3, false);
    mouse_up(cx, p);
    assert_eq!(view.read_with(cx, |e, _| e.selection().range()), 8..13);
}

#[gpui::test]
fn drag_below_view_selects_and_scrolls(cx: &mut TestAppContext) {
    let text: Vec<String> = (0..100).map(|i| format!("line {i}")).collect();
    let (view, cx) = hosted(cx, &text.join("\n"), 400., 200.);
    let bounds = view.read_with(cx, |e, _| e.last_bounds().unwrap());
    let from = char_pos(&view, cx, 0, 0.);
    mouse_down(cx, from, 1, false);
    let below = point(bounds.left() + px(10.), bounds.bottom() + px(40.));
    cx.simulate_mouse_move(below, gpui::MouseButton::Left, Default::default());
    mouse_up(cx, below);
    let (sel, scroll) = view.read_with(cx, |e, _| (e.selection(), e.scroll_offset()));
    assert_eq!(sel.anchor, 0);
    assert!(sel.head > 0);
    assert!(scroll.y > px(0.), "follows the drag");
}

// ---- clipboard (Task 20) -----------------------------------------------------------

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.text())
}

#[gpui::test]
fn copy_puts_selection_on_clipboard(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "hello world");
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("old"),
        "empty selection copies nothing"
    );
    cx.simulate_keystrokes(
        "ctrl-home shift-right shift-right shift-right shift-right shift-right ctrl-c",
    );
    assert_eq!(clipboard(cx).as_deref(), Some("hello"));
    assert_eq!(text(&view, cx), "hello world");
}

#[gpui::test]
fn cut_removes_and_undo_restores(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    cx.simulate_input("abc def");
    cx.simulate_keystrokes("shift-home ctrl-x");
    assert_eq!(text(&view, cx), "");
    assert_eq!(clipboard(cx).as_deref(), Some("abc def"));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&view, cx), "abc def");
}

#[gpui::test]
fn paste_crlf_normalized(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    cx.write_to_clipboard(ClipboardItem::new_string("a\r\nb\rc".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(text(&view, cx), "a\nb\nc");
    assert_eq!(
        view.read_with(cx, |e, _| e.selection()),
        Selection::caret(5)
    );
}

#[gpui::test]
fn paste_newlines_in_single_line_become_spaces(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::SingleLine, "");
    cx.write_to_clipboard(ClipboardItem::new_string("one\r\ntwo\nthree".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(text(&view, cx), "one two three");
}

#[gpui::test]
fn platform_paste_is_normalized(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "");
    view.update_in(cx, |e, window, cx| {
        EntityInputHandler::paste(e, ClipboardItem::new_string("x\r\ny".into()), window, cx)
    });
    assert_eq!(text(&view, cx), "x\ny");
}

#[gpui::test]
fn paste_replaces_selection(cx: &mut TestAppContext) {
    let (view, cx) = editor(cx, EditorMode::MultiLine, "keep REPLACE keep");
    view.update(cx, |e, cx| {
        e.set_selection(
            Selection {
                anchor: 5,
                head: 12,
            },
            cx,
        )
    });
    cx.write_to_clipboard(ClipboardItem::new_string("new".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(text(&view, cx), "keep new keep");
}

#[gpui::test]
fn large_paste_is_one_undo(cx: &mut TestAppContext) {
    let (view, cx) = hosted(cx, "", 400., 300.);
    let big = "0123456789abcdef\n".repeat(5 * 1024 * 1024 / 17);
    cx.write_to_clipboard(ClipboardItem::new_string(big.clone()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(view.read_with(cx, |e, _| e.text().len()), big.len());
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&view, cx), "");
}

#[test]
fn highlights_on_line_picks_only_touching_ranges() {
    use super::element::highlights_on_line;
    let h = [0..3, 5..8, 10..12, 20..25, 30..31];
    // Line 4..12 holds 5..8 and 10..12.
    assert_eq!(highlights_on_line(&h, &(4..12)), &[5..8, 10..12]);
    // A range ending where the line starts doesn't touch it.
    assert_eq!(
        highlights_on_line(&h, &(12..19)),
        &[] as &[std::ops::Range<usize>]
    );
    // A range starting at the line end (the newline) does.
    assert_eq!(highlights_on_line(&h, &(13..20)), &h[3..4]);
    assert_eq!(highlights_on_line(&h, &(0..40)).len(), 5);
    assert!(highlights_on_line(&[], &(0..10)).is_empty());
}
