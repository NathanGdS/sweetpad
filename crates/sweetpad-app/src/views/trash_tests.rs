//! Window-level tests for closing vs. trashing, the note context menu, renaming and
//! the trash view.

use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use sweetpad_core::store::Store;

use super::workspace::Workspace;
use crate::test_support;

fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    (ws, cx)
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> gpui::Bounds<gpui::Pixels> {
    let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is on screen"))
}

fn shown(cx: &mut VisualTestContext, selector: &str) -> bool {
    let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
    cx.debug_bounds(selector).is_some()
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let b = bounds(cx, selector);
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn right_click(cx: &mut VisualTestContext, selector: &str) -> gpui::Point<gpui::Pixels> {
    let at = bounds(cx, selector).center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    at
}

fn trash_count(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    ws.read_with(cx, |ws, cx| ws.notes.read(cx).trashed(cx).len())
}

fn recent_ids(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |ws, cx| {
        ws.notes
            .read(cx)
            .recents()
            .iter()
            .map(|m| m.id.to_string())
            .collect()
    })
}

/// A workspace with two notes typed in, the second one active.
fn two_notes(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = workspace(cx);
    cx.simulate_input("First note");
    cx.simulate_keystrokes("ctrl-n");
    cx.simulate_input("Second note");
    cx.run_until_parked();
    (ws, cx)
}

#[gpui::test]
fn closing_a_tab_never_trashes_the_note(cx: &mut TestAppContext) {
    let dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    click(cx, "close-tab-1");
    cx.update(|_, cx| test_support::flush_app(cx));

    assert_eq!(ws.read_with(cx, |ws, _| ws.tabs.len()), 1);
    assert_eq!(recent_ids(&ws, cx).len(), 2, "still in recent notes");
    assert_eq!(trash_count(&ws, cx), 0);
    let trash_dir = Store::new(dir.path().to_path_buf()).trash_dir();
    assert!(!trash_dir.exists() || std::fs::read_dir(trash_dir).unwrap().count() == 0);
}

#[gpui::test]
fn right_clicking_a_tab_opens_the_note_menu_where_clicked(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    let at = right_click(cx, "tab-0");

    assert!(ws.read_with(cx, |ws, _| ws.menu.is_some()));
    assert!(shown(cx, "menu-item-rename-note"));
    assert!(shown(cx, "menu-danger-trash-note"));
    let panel = bounds(cx, "menu-panel");
    assert!(
        (panel.origin.x - at.x).abs() < gpui::px(4.)
            && (panel.origin.y - at.y).abs() < gpui::px(4.),
        "opens at the mouse: {panel:?} vs {at:?}"
    );
}

#[gpui::test]
fn move_to_trash_from_the_tab_menu_trashes_that_note_without_asking(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    let first = recent_ids(&ws, cx)[1].clone();
    right_click(cx, "tab-0");
    click(cx, "menu-item-trash-note");

    assert!(
        ws.read_with(cx, |ws, _| ws.dialog.is_none()),
        "no question: it can be restored"
    );
    assert_eq!(ws.read_with(cx, |ws, _| ws.tabs.len()), 1);
    assert_eq!(trash_count(&ws, cx), 1);
    assert!(
        !recent_ids(&ws, cx).contains(&first),
        "the right-clicked note, not the active one"
    );
}

#[gpui::test]
fn right_clicking_a_recent_note_trashes_it_even_when_not_open(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    ws.update_in(cx, |ws, window, cx| ws.close_tab(0, window, cx));
    cx.run_until_parked();
    // Recents are newest first: the closed "First note" is row 1.
    right_click(cx, "recent-1");
    click(cx, "menu-item-trash-note");

    assert_eq!(trash_count(&ws, cx), 1);
    assert_eq!(recent_ids(&ws, cx).len(), 1);
    assert_eq!(
        ws.read_with(cx, |ws, _| ws.tabs.len()),
        1,
        "open tab untouched"
    );
}

#[gpui::test]
fn rename_from_the_menu_names_the_note_everywhere(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    right_click(cx, "tab-1");
    click(cx, "menu-item-rename-note");
    assert!(shown(cx, "rename-field"), "asks for the name");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Groceries");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert!(!shown(cx, "rename-field"));
    ws.read_with(cx, |ws, cx| {
        let doc = ws.tabs[1].clone();
        assert_eq!(ws.doc_title(&doc, cx), "Groceries");
        assert_eq!(ws.notes.read(cx).recents()[0].label(), Some("Groceries"));
    });
    assert_eq!(
        ws.read_with(cx, |ws, cx| ws.title_for_window(cx)),
        "Groceries — SweetPad"
    );
}

#[gpui::test]
fn rename_prompt_starts_with_the_current_name_and_esc_keeps_it(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    right_click(cx, "tab-1");
    click(cx, "menu-item-rename-note");
    let preset = ws.read_with(cx, |ws, cx| ws.rename_text(cx));
    assert_eq!(preset.as_deref(), Some("Second note"));
    cx.simulate_input("zzz");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!shown(cx, "rename-field"));
    ws.read_with(cx, |ws, cx| {
        assert_eq!(ws.notes.read(cx).recents()[0].name, None);
    });
}

#[gpui::test]
fn a_protected_note_cant_be_renamed_from_the_menu(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    ws.update(cx, |ws, cx| {
        let id = ws.tabs[0].read(cx).note.clone();
        ws.notes
            .update(cx, |n, cx| n.update_meta(&id, cx, |m| m.protected = true));
    });
    right_click(cx, "tab-0");
    click(cx, "menu-item-rename-note");
    assert!(!shown(cx, "rename-field"), "the row is disabled");
}

#[gpui::test]
fn protecting_a_named_note_drops_the_name(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    cx.executor().allow_parking();
    let (ws, cx) = two_notes(cx);
    ws.update_in(cx, |ws, window, cx| {
        let doc = ws.tabs[1].clone();
        let id = doc.read(cx).note.clone();
        assert!(ws.notes.update(cx, |n, cx| n.rename(&id, "Diary", cx)));
        ws.protect_document(doc, "pw".into(), window, cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |ws, cx| {
        let id = ws.tabs[1].read(cx).note.clone();
        let meta = ws.notes.read(cx).get(&id).unwrap().clone();
        assert!(meta.protected);
        assert_eq!(
            meta.name, None,
            "a name would sit in index.json in plain text"
        );
    });
}

/// Trashes the active note through the `⋯` menu and opens the trash view.
fn trash_active_and_show_trash(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    click(cx, "menu-button");
    click(cx, "menu-item-delete-note");
    assert!(ws.read_with(cx, |ws, _| ws.dialog.is_none()), "no question");
    click(cx, "sidebar-trash");
    assert!(shown(cx, "trash-row-0"));
}

#[gpui::test]
fn the_trash_view_lists_trashed_notes_and_restores_them(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    let second = recent_ids(&ws, cx)[0].clone();
    trash_active_and_show_trash(&ws, cx);
    assert!(shown(cx, "trash-title-0-Second note"));

    right_click(cx, "trash-row-0");
    click(cx, "menu-item-restore-note");
    assert_eq!(trash_count(&ws, cx), 0);
    assert!(recent_ids(&ws, cx).contains(&second));
    assert!(shown(cx, "trash-empty-state"), "says the trash is empty");

    click(cx, "trash-back");
    assert!(shown(cx, "recent-0"), "back to recent notes");
}

#[gpui::test]
fn text_typed_just_before_trashing_comes_back_on_restore(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = workspace(cx);
    // Trashed before the autosave debounce ran.
    cx.simulate_input("Fresh words");
    let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
    click(cx, "menu-button");
    click(cx, "menu-item-delete-note");
    cx.update(|_, cx| test_support::flush_app(cx));
    click(cx, "sidebar-trash");
    click(cx, "trash-restore-0");
    cx.update(|_, cx| test_support::flush_app(cx));
    ws.update_in(cx, |ws, window, cx| ws.open_note(&id, window, cx));
    cx.run_until_parked();
    let text = ws.read_with(cx, |ws, cx| {
        ws.tabs[0].read(cx).editor.read(cx).text().to_string()
    });
    assert_eq!(text, "Fresh words");
}

#[gpui::test]
fn trashing_an_untouched_note_just_drops_it(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = workspace(cx);
    // Never typed in: like closing it, nothing worth keeping.
    let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
    ws.update_in(cx, |ws, window, cx| ws.delete_note(&id, window, cx));
    cx.run_until_parked();
    assert_eq!(trash_count(&ws, cx), 0);
    assert!(recent_ids(&ws, cx).is_empty());
}

#[gpui::test]
fn restore_button_on_a_trash_row(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    trash_active_and_show_trash(&ws, cx);
    click(cx, "trash-restore-0");
    assert_eq!(trash_count(&ws, cx), 0);
    assert_eq!(recent_ids(&ws, cx).len(), 2);
}

#[gpui::test]
fn delete_forever_asks_then_wipes_the_file(cx: &mut TestAppContext) {
    let dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    trash_active_and_show_trash(&ws, cx);
    click(cx, "trash-delete-0");
    assert!(ws.read_with(cx, |ws, _| ws.dialog.is_some()), "asks first");
    click(cx, "dialog-cancel");
    assert_eq!(trash_count(&ws, cx), 1, "cancel keeps it");

    click(cx, "trash-delete-0");
    click(cx, "dialog-confirm");
    cx.update(|_, cx| test_support::flush_app(cx));
    assert_eq!(trash_count(&ws, cx), 0);
    let trash_dir = Store::new(dir.path().to_path_buf()).trash_dir();
    assert_eq!(std::fs::read_dir(trash_dir).unwrap().count(), 0);
}

#[gpui::test]
fn empty_trash_asks_then_deletes_everything(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = two_notes(cx);
    click(cx, "menu-button");
    click(cx, "menu-item-delete-note");
    trash_active_and_show_trash(&ws, cx);
    assert_eq!(trash_count(&ws, cx), 2);
    click(cx, "trash-empty");
    assert!(ws.read_with(cx, |ws, _| ws.dialog.is_some()), "asks first");
    click(cx, "dialog-confirm");
    assert_eq!(trash_count(&ws, cx), 0);
}

#[gpui::test]
fn show_trash_from_the_menu_opens_the_sidebar_on_the_trash(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx);
    let (ws, cx) = workspace(cx);
    ws.update(cx, |ws, cx| {
        ws.sidebar_open = false;
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "menu-button");
    click(cx, "menu-item-show-trash");
    assert!(ws.read_with(cx, |ws, _| ws.sidebar_open));
    assert!(shown(cx, "trash-empty-state"));
}
