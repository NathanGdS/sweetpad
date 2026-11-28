//! Ctrl+F: find in the active note. Enter / F3 next, Shift+Enter / Shift+F3 previous.
//!
//! The bar holds the query and shows the result count; `Workspace` runs the search
//! against the active note.

use std::ops::Range;

use gpui::{
    AppContext, Context, Entity, EventEmitter, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, actions, div,
    px,
};

use super::{icons, tooltip, ui_input_style};
use crate::editor::{Editor, EditorEvent, EditorMode};
use crate::theme::{ActiveTheme, hsla};

actions!(find, [OpenFind, FindNext, FindPrev, CloseFind]);

pub const FIND_BAR_CONTEXT: &str = "FindBar";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindBarEvent {
    QueryChanged,
    Next,
    Close,
}

pub struct FindBar {
    query: Entity<Editor>,
    matches: usize,
    active: Option<usize>,
    has_query: bool,
    _subscription: Subscription,
}

impl EventEmitter<FindBarEvent> for FindBar {}

impl FindBar {
    pub fn new(initial: &str, window: &mut Window, cx: &mut Context<Self>) -> FindBar {
        let style = ui_input_style(cx);
        let query = cx.new(|cx| {
            let mut editor = Editor::new(EditorMode::SingleLine, initial, cx);
            editor.set_style(style, cx);
            editor.set_placeholder("Find in note", cx);
            editor
        });
        let subscription = cx.subscribe(&query, |_, _, event, cx| match event {
            EditorEvent::Edited => cx.emit(FindBarEvent::QueryChanged),
            EditorEvent::Confirm => cx.emit(FindBarEvent::Next),
            EditorEvent::Cancel => cx.emit(FindBarEvent::Close),
            EditorEvent::SelectionChanged => {}
        });
        let mut bar = FindBar {
            query,
            matches: 0,
            active: None,
            has_query: false,
            _subscription: subscription,
        };
        bar.focus(initial, window, cx);
        bar
    }

    /// Focuses the field with its text selected (typing replaces it).
    pub fn focus(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |editor, cx| {
            if editor.text() != text {
                editor.set_text(text, cx);
            }
            let end = editor.text().len();
            editor.set_selection(
                sweetpad_core::selection::Selection {
                    anchor: 0,
                    head: end,
                },
                cx,
            );
        });
        window.focus(&self.query.read(cx).focus_handle(cx), cx);
    }

    pub fn query(&self, cx: &gpui::App) -> String {
        self.query.read(cx).text().to_string()
    }

    pub fn set_results(
        &mut self,
        matches: &[Range<usize>],
        active: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.matches = matches.len();
        self.active = active;
        self.has_query = !self.query.read(cx).text().is_empty();
        cx.notify();
    }

    /// "2 of 5", "5 matches" when the caret is not on one, "No results", or "" with no query.
    pub fn counter_text(&self) -> String {
        if self.matches == 0 {
            return if self.has_query {
                "No results".into()
            } else {
                String::new()
            };
        }
        match self.active {
            Some(i) => format!("{} of {}", i + 1, self.matches),
            None if self.matches == 1 => "1 match".into(),
            None => format!("{} matches", self.matches),
        }
    }
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.theme().colors.clone();
        let button = |id: &'static str, glyph: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded(px(4.))
                .text_color(hsla(c.muted))
                .hover(|s| s.text_color(hsla(c.foreground)).bg(hsla(c.background)))
                .cursor_pointer()
                .child(icons::icon(glyph, 11.))
        };
        let no_results = self.has_query && self.matches == 0;
        div()
            .key_context(FIND_BAR_CONTEXT)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(hsla(c.border))
            .bg(hsla(c.tab_inactive_background))
            .child(
                div()
                    .w(px(260.))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(hsla(if no_results { c.danger } else { c.accent }))
                    .bg(hsla(c.background))
                    .child(self.query.clone()),
            )
            .child(
                div()
                    .min_w(px(84.))
                    .px(px(6.))
                    .text_size(px(12.))
                    .text_color(hsla(if no_results { c.danger } else { c.muted }))
                    .child(self.counter_text()),
            )
            .child(
                button("find-prev", icons::UP)
                    .tooltip(tooltip::text("Previous match (Shift+F3)"))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(FindPrev), cx)),
            )
            .child(
                button("find-next", icons::DOWN)
                    .tooltip(tooltip::text("Next match (F3)"))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(FindNext), cx)),
            )
            .child(div().flex_1())
            .child(
                button("find-close", icons::CLOSE)
                    .tooltip(tooltip::text("Close (Esc)"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(FindBarEvent::Close))),
            )
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support;
    use crate::views::workspace::Workspace;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use sweetpad_core::selection::Selection;

    fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        let (ws, cx) = cx.add_window_view(Workspace::new);
        cx.run_until_parked();
        (ws, cx)
    }

    fn selection(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (usize, usize) {
        ws.read_with(cx, |ws, cx| {
            let s = ws
                .active_document()
                .unwrap()
                .read(cx)
                .editor
                .read(cx)
                .selection();
            (s.anchor, s.head)
        })
    }

    fn select(ws: &Entity<Workspace>, cx: &mut VisualTestContext, anchor: usize, head: usize) {
        let editor = ws.read_with(cx, |ws, cx| {
            ws.active_document().unwrap().read(cx).editor.clone()
        });
        editor.update(cx, |e, cx| e.set_selection(Selection { anchor, head }, cx));
    }

    fn counter(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
        ws.read_with(cx, |ws, cx| {
            ws.find_bar
                .as_ref()
                .map(|(bar, _)| bar.read(cx).counter_text())
                .unwrap_or_default()
        })
    }

    fn highlights(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
        ws.read_with(cx, |ws, cx| {
            ws.active_document()
                .unwrap()
                .read(cx)
                .editor
                .read(cx)
                .highlights()
                .len()
        })
    }

    // "cat dog cat bird cat": matches of "cat" at 0, 8, 17.
    const TEXT: &str = "cat dog cat bird cat";

    #[gpui::test]
    fn ctrl_f_opens_with_selection_prefilled(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input(TEXT);
        select(&ws, cx, 4, 7); // "dog"
        cx.simulate_keystrokes("ctrl-f");
        assert!(ws.read_with(cx, |ws, _| ws.find_bar.is_some()));
        let query = ws.read_with(cx, |ws, cx| {
            ws.find_bar.as_ref().unwrap().0.read(cx).query(cx)
        });
        assert_eq!(query, "dog");
        assert_eq!(counter(&ws, cx), "1 of 1");
        // Typing replaces the prefilled query (it is selected).
        cx.simulate_input("bird");
        assert_eq!(counter(&ws, cx), "1 of 1");
        assert_eq!(selection(&ws, cx), (12, 16));
    }

    #[gpui::test]
    fn multi_line_selection_is_not_prefilled(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("one\ntwo");
        select(&ws, cx, 0, 7);
        cx.simulate_keystrokes("ctrl-f");
        let query = ws.read_with(cx, |ws, cx| {
            ws.find_bar.as_ref().unwrap().0.read(cx).query(cx)
        });
        assert_eq!(query, "");
        assert_eq!(counter(&ws, cx), "");
    }

    #[gpui::test]
    fn enter_and_f3_cycle_matches(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input(TEXT);
        select(&ws, cx, 0, 0);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("CAT"); // case-insensitive
        assert_eq!(counter(&ws, cx), "1 of 3");
        assert_eq!(selection(&ws, cx), (0, 3));
        assert_eq!(highlights(&ws, cx), 3);
        cx.simulate_keystrokes("enter");
        assert_eq!(counter(&ws, cx), "2 of 3");
        assert_eq!(selection(&ws, cx), (8, 11));
        cx.simulate_keystrokes("f3");
        assert_eq!(selection(&ws, cx), (17, 20));
        cx.simulate_keystrokes("f3");
        assert_eq!(counter(&ws, cx), "1 of 3", "wraps to the first match");
        assert_eq!(selection(&ws, cx), (0, 3));
    }

    #[gpui::test]
    fn shift_f3_goes_back(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input(TEXT);
        select(&ws, cx, 0, 0);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("cat");
        cx.simulate_keystrokes("shift-f3");
        assert_eq!(counter(&ws, cx), "3 of 3", "wraps to the last match");
        cx.simulate_keystrokes("shift-enter");
        assert_eq!(counter(&ws, cx), "2 of 3");
        assert_eq!(selection(&ws, cx), (8, 11));
    }

    #[gpui::test]
    fn counter_text(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input(TEXT);
        cx.simulate_keystrokes("ctrl-f");
        assert_eq!(counter(&ws, cx), "");
        cx.simulate_input("zebra");
        assert_eq!(counter(&ws, cx), "No results");
        assert_eq!(highlights(&ws, cx), 0);
    }

    #[gpui::test]
    fn escape_closes_and_refocuses_editor(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input(TEXT);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("dog");
        cx.simulate_keystrokes("escape");
        assert!(ws.read_with(cx, |ws, _| ws.find_bar.is_none()));
        assert_eq!(highlights(&ws, cx), 0, "highlights are cleared");
        // The match stays selected and typing goes to the note.
        cx.simulate_input("cow");
        let text = ws.read_with(cx, |ws, cx| {
            ws.active_document()
                .unwrap()
                .read(cx)
                .editor
                .read(cx)
                .text()
                .to_string()
        });
        assert_eq!(text, "cat cow cat bird cat");
    }

    #[gpui::test]
    fn f3_with_bar_closed_reuses_last_query(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input(TEXT);
        select(&ws, cx, 0, 0);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("cat");
        cx.simulate_keystrokes("escape");
        cx.simulate_keystrokes("f3");
        assert_eq!(selection(&ws, cx), (8, 11));
    }

    #[gpui::test]
    fn matches_update_after_edit(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input(TEXT);
        select(&ws, cx, 0, 0);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("cat");
        assert_eq!(counter(&ws, cx), "1 of 3");
        // Edit the note while the bar is open.
        let editor = ws.read_with(cx, |ws, cx| {
            ws.active_document().unwrap().read(cx).editor.clone()
        });
        editor.update(cx, |e, cx| {
            e.set_selection(
                Selection {
                    anchor: 20,
                    head: 20,
                },
                cx,
            );
            e.replace_selection(" cat", sweetpad_core::history::EditKind::Other, cx);
        });
        cx.run_until_parked();
        // The caret is not on a match any more, so none is current.
        assert_eq!(counter(&ws, cx), "4 matches");
        assert_eq!(highlights(&ws, cx), 4);
    }

    #[gpui::test]
    fn switching_tabs_moves_the_search(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("cat cat");
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("cat");
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("cat");
        assert_eq!(counter(&ws, cx), "1 of 1");
        cx.simulate_keystrokes("ctrl-tab");
        assert_eq!(
            counter(&ws, cx),
            "2 matches",
            "switching tabs doesn't move the caret"
        );
        // The note left behind has no stale highlights.
        let old = ws.read_with(cx, |ws, cx| {
            ws.tabs[1].read(cx).editor.read(cx).highlights().len()
        });
        assert_eq!(old, 0);
    }

    #[gpui::test]
    fn typing_keeps_the_current_match(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("ab ab ab");
        select(&ws, cx, 3, 3);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("a");
        assert_eq!(selection(&ws, cx), (3, 4));
        cx.simulate_input("b");
        assert_eq!(selection(&ws, cx), (3, 5), "still the match at the caret");
        assert_eq!(counter(&ws, cx), "2 of 3");
    }
}
