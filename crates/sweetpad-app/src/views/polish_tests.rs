//! Window-level tests for the usability and visual polish: placeholders, menu sections,
//! info dialogs, status bar shortcuts, empty states and tab strip gestures.

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

use super::workspace::Workspace;
use crate::app_state::app_state;
use crate::test_support;
use crate::theme::ActiveTheme;

fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    (ws, cx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn inputs_show_placeholders_until_typed_in(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (_ws, cx) = workspace(cx);
    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    assert!(cx.debug_bounds("placeholder-Search notes").is_some());
    cx.simulate_input("x");
    assert!(cx.debug_bounds("placeholder-Search notes").is_none());
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    assert!(cx.debug_bounds("placeholder-Find in note").is_some());
}

#[gpui::test]
fn switcher_says_when_nothing_matches(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (_ws, cx) = workspace(cx);
    cx.simulate_input("hello");
    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    assert!(cx.debug_bounds("switcher-empty").is_none());
    cx.simulate_input("zzz");
    cx.run_until_parked();
    assert!(cx.debug_bounds("switcher-empty").is_some());
}

#[gpui::test]
fn menu_is_split_in_sections_and_marks_delete(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = workspace(cx);
    ws.update_in(cx, |ws, window, cx| ws.toggle_menu(window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("menu-separator-1").is_some());
    assert!(cx.debug_bounds("menu-item-find").is_some());
    assert!(cx.debug_bounds("menu-item-go-to-note").is_some());
    assert!(cx.debug_bounds("menu-danger-delete-note").is_some());
    let active = cx.update(|_, cx| cx.theme().id.clone());
    let selector: &'static str = Box::leak(format!("menu-checked-theme-{active}").into_boxed_str());
    assert!(
        cx.debug_bounds(selector).is_some(),
        "active theme is checked"
    );
}

#[gpui::test]
fn about_has_a_single_button(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (_ws, cx) = workspace(cx);
    cx.dispatch_action(crate::actions::ShowAbout);
    cx.run_until_parked();
    assert!(cx.debug_bounds("dialog-confirm").is_some());
    assert!(cx.debug_bounds("dialog-cancel").is_none());
}

#[gpui::test]
fn zoom_indicator_appears_and_click_resets(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (_ws, cx) = workspace(cx);
    assert!(cx.debug_bounds("status-zoom").is_none(), "hidden at 100%");
    cx.simulate_keystrokes("ctrl-= ctrl-=");
    cx.run_until_parked();
    click(cx, "status-zoom");
    let size = cx.update(|_, cx| app_state(cx).settings.font_size);
    assert_eq!(size, sweetpad_core::settings::DEFAULT_FONT_SIZE);
    assert!(cx.debug_bounds("status-zoom").is_none());
}

#[gpui::test]
fn zoom_label_is_percent_of_default() {
    assert_eq!(super::status_bar::zoom_label(14.0), None);
    assert_eq!(super::status_bar::zoom_label(21.0).as_deref(), Some("150%"));
    assert_eq!(super::status_bar::zoom_label(15.0).as_deref(), Some("107%"));
}

#[gpui::test]
fn clicking_theme_name_cycles_themes(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (_ws, cx) = workspace(cx);
    let ids = ["white", "dark", "dracula", "white"];
    for pair in ids.windows(2) {
        assert_eq!(cx.update(|_, cx| cx.theme().id.clone()), pair[0]);
        click(cx, "status-theme");
        assert_eq!(cx.update(|_, cx| cx.theme().id.clone()), pair[1]);
    }
}

#[gpui::test]
fn empty_sidebar_and_editor_explain_what_to_do(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (_ws, cx) = workspace(cx);
    // The untouched note is discarded on close, leaving no notes at all.
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert!(cx.debug_bounds("sidebar-empty").is_some());
    assert!(cx.debug_bounds("empty-new-note").is_some());
    click(cx, "empty-new-note");
    cx.simulate_input("a");
    cx.run_until_parked();
    assert!(cx.debug_bounds("sidebar-empty").is_none());
}

#[gpui::test]
fn double_click_on_empty_tab_strip_opens_a_note(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = workspace(cx);
    let bounds = cx
        .debug_bounds("tab-strip-empty")
        .expect("empty strip area");
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |ws, _| ws.tabs.len()),
        1,
        "single click does nothing"
    );
    cx.simulate_event(gpui::MouseDownEvent {
        position: bounds.center(),
        button: gpui::MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        position: bounds.center(),
        button: gpui::MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |ws, _| ws.tabs.len()), 2);
}

#[gpui::test]
fn menu_fits_in_a_short_window(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = workspace(cx);
    cx.simulate_resize(gpui::size(gpui::px(700.), gpui::px(360.)));
    ws.update_in(cx, |ws, window, cx| ws.toggle_menu(window, cx));
    cx.run_until_parked();
    let panel = cx.debug_bounds("menu-panel").expect("menu is open");
    let window = cx.update(|window, _| window.viewport_size());
    assert!(
        panel.bottom() <= window.height,
        "menu bottom {:?} is inside the window {:?}",
        panel.bottom(),
        window.height
    );
}

#[gpui::test]
fn arrow_keys_keep_the_menu_selection_in_view(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = workspace(cx);
    cx.simulate_resize(gpui::size(gpui::px(700.), gpui::px(300.)));
    ws.update_in(cx, |ws, window, cx| ws.toggle_menu(window, cx));
    cx.run_until_parked();
    for _ in 0..30 {
        cx.simulate_keystrokes("down");
    }
    cx.run_until_parked();
    let panel = cx.debug_bounds("menu-panel").unwrap();
    let last = cx.debug_bounds("menu-item-delete-note").unwrap();
    assert!(
        last.bottom() <= panel.bottom() + gpui::px(1.),
        "the last row {:?} is scrolled into the panel {:?}",
        last,
        panel
    );
}
