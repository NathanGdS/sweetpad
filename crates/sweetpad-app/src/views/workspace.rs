//! The main window: tab bar, recents sidebar, the active note's editor, status bar.

use gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Window, div, prelude::FluentBuilder,
    px,
};
use sweetpad_core::ids::NoteId;

use super::{UI_FONT, UI_TEXT_SIZE, editor_style, sidebar, status_bar, tab_bar};
use crate::app_state::app_state;
use crate::document::Document;
use crate::theme::{ActiveTheme, hsla};

/// Key context of the workspace (window-level shortcuts).
pub const WORKSPACE_CONTEXT: &str = "Workspace";

pub struct Workspace {
    focus_handle: FocusHandle,
    pub(crate) tabs: Vec<Entity<Document>>,
    pub(crate) active: usize,
    pub(crate) sidebar_open: bool,
    window_title: String,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Workspace {
        let theme_changed = cx
            .observe_global_in::<crate::theme::CurrentTheme>(window, |ws, _, cx| {
                ws.apply_editor_style(cx)
            });
        let mut ws = Workspace {
            focus_handle: cx.focus_handle(),
            tabs: Vec::new(),
            active: 0,
            sidebar_open: app_state(cx).settings.sidebar_open,
            window_title: String::new(),
            _subscriptions: vec![theme_changed],
        };
        let doc = ws.new_document(NoteId::generate(), "", cx);
        ws.tabs.push(doc);
        ws.focus_active(window, cx);
        ws
    }

    pub(crate) fn new_document(
        &mut self,
        note: NoteId,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Entity<Document> {
        let style = editor_style(cx);
        let doc = cx.new(|cx| Document::new(note, text, cx));
        doc.read(cx)
            .editor
            .clone()
            .update(cx, |editor, cx| editor.set_style(style, cx));
        let sub = cx.observe(&doc, |_, _, cx| cx.notify());
        self._subscriptions.push(sub);
        doc
    }

    pub fn active_document(&self) -> Option<&Entity<Document>> {
        self.tabs.get(self.active)
    }

    pub fn activate_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix < self.tabs.len() {
            self.active = ix;
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_document() {
            Some(doc) => {
                let handle = doc.read(cx).editor.focus_handle(cx);
                window.focus(&handle, cx);
            }
            None => window.focus(&self.focus_handle, cx),
        }
    }

    fn apply_editor_style(&mut self, cx: &mut Context<Self>) {
        let style = editor_style(cx);
        for doc in &self.tabs {
            let editor = doc.read(cx).editor.clone();
            editor.update(cx, |editor, cx| editor.set_style(style.clone(), cx));
        }
        cx.notify();
    }

    /// `Ln 2, Col 5 · 120 chars` for the active note.
    pub fn status_text(&self, cx: &gpui::App) -> String {
        let Some(doc) = self.active_document() else {
            return String::new();
        };
        let doc = doc.read(cx);
        let editor = doc.editor.read(cx);
        let text = editor.text();
        let head = editor.selection().head;
        let line_start = text[..head].rfind('\n').map_or(0, |i| i + 1);
        let line = text[..line_start].matches('\n').count();
        let col = text[line_start..head].chars().count();
        status_bar::position_text(line, col, doc.char_count())
    }

    fn title_for_window(&self, cx: &gpui::App) -> String {
        match self.active_document() {
            Some(doc) => format!("{} — SweetPad", doc.read(cx).title(cx)),
            None => "SweetPad".to_string(),
        }
    }

    fn render_editor_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.theme().colors.clone();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(hsla(c.background))
            .map(|d| match self.active_document() {
                Some(doc) => d
                    .pl(px(16.))
                    .pr(px(8.))
                    .py(px(10.))
                    .child(doc.read(cx).editor.clone()),
                None => d
                    .items_center()
                    .justify_center()
                    .text_color(hsla(c.muted))
                    .child("No open notes"),
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title_for_window(cx);
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        let c = cx.theme().colors.clone();
        let tabs = self
            .tabs
            .iter()
            .map(|doc| tab_bar::TabInfo {
                title: doc.read(cx).title(cx),
                protected: false,
                dirty: false,
            })
            .collect();
        let status = status_bar::StatusBar {
            position: SharedString::from(self.status_text(cx)),
            path: None,
            notice: None,
        };
        div()
            .key_context(WORKSPACE_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(hsla(c.background))
            .text_color(hsla(c.foreground))
            .font_family(UI_FONT)
            .text_size(UI_TEXT_SIZE)
            .child(tab_bar::render(tabs, self.active, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.sidebar_open, |d| d.child(sidebar::frame(div(), cx)))
                    .child(self.render_editor_area(cx)),
            )
            .child(status_bar::render(status, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use gpui::{TestAppContext, VisualTestContext};

    fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        let (ws, cx) = cx.add_window_view(Workspace::new);
        cx.run_until_parked();
        (ws, cx)
    }

    #[gpui::test]
    fn workspace_renders_with_builtin_theme(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        assert_eq!(cx.update(|_, cx| cx.theme().id.clone()), "white");
        assert_eq!(ws.read_with(cx, |ws, _| ws.tabs.len()), 1);
    }

    #[gpui::test]
    fn status_bar_shows_line_and_column(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("ab");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("c");
        let status = ws.read_with(cx, |ws, cx| ws.status_text(cx));
        assert!(status.contains("Ln 2, Col 2"), "{status}");
        assert!(status.contains("4 chars"), "{status}");
    }

    #[gpui::test]
    fn window_title_follows_active_note(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Groceries");
        let title = ws.read_with(cx, |ws, cx| ws.title_for_window(cx));
        assert_eq!(title, "Groceries — SweetPad");
    }

    #[gpui::test]
    fn theme_change_restyles_editors(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.update(|_, cx| crate::theme::set_theme("dracula", cx));
        cx.run_until_parked();
        let text_color = ws.read_with(cx, |ws, cx| {
            ws.tabs[0].read(cx).editor.read(cx).style().text
        });
        let dracula_fg = sweetpad_core::theme::builtin_themes()
            .into_iter()
            .find(|t| t.id == "dracula")
            .unwrap()
            .colors
            .foreground;
        assert_eq!(text_color, hsla(dracula_fg));
    }
}
