//! The main window: tab bar, recents sidebar, the active note's editor, status bar.

use gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    div, prelude::FluentBuilder, px,
};
use sweetpad_core::ids::NoteId;

use super::{UI_FONT, UI_TEXT_SIZE, editor_style, sidebar, status_bar, tab_bar};
use crate::actions::{CloseTab, NewNote, NextTab, PrevTab};
use crate::app_state::app_state;
use crate::document::{Document, DocumentEvent};
use crate::notes::Notes;
use crate::theme::{ActiveTheme, hsla};

pub use crate::keymap::WORKSPACE_CONTEXT;

pub struct Workspace {
    focus_handle: FocusHandle,
    pub(crate) notes: Entity<Notes>,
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
        let notes = cx.new(|cx| Notes::load(cx));
        let notes_changed = cx.observe(&notes, |_, _, cx| cx.notify());
        let mut ws = Workspace {
            focus_handle: cx.focus_handle(),
            notes,
            tabs: Vec::new(),
            active: 0,
            sidebar_open: app_state(cx).settings.sidebar_open,
            window_title: String::new(),
            _subscriptions: vec![theme_changed, notes_changed],
        };
        ws.new_note(window, cx);
        ws
    }

    /// Creates an empty note in a tab right after the active one and focuses it.
    pub fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.notes.update(cx, |notes, cx| notes.create(cx));
        let doc = self.new_document(id, "", cx);
        self.insert_tab(doc, window, cx);
    }

    fn insert_tab(&mut self, doc: Entity<Document>, window: &mut Window, cx: &mut Context<Self>) {
        let ix = if self.tabs.is_empty() {
            0
        } else {
            self.active + 1
        };
        self.tabs.insert(ix, doc);
        self.active = ix;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Focuses the note's tab, or opens it from disk in a new tab.
    pub fn open_note(&mut self, id: &NoteId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.tab_index(id, cx) {
            self.activate_tab(ix, window, cx);
            return;
        }
        if self.notes.read(cx).get(id).is_none() {
            return;
        }
        let text = match app_state(cx).store.read_plain(id) {
            Ok(text) => text,
            // Created but never saved: it is empty.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                log::warn!("can't open note {}: {e}", id.as_str());
                return;
            }
        };
        let doc = self.new_document(id.clone(), &text, cx);
        self.insert_tab(doc, window, cx);
    }

    fn tab_index(&self, id: &NoteId, cx: &gpui::App) -> Option<usize> {
        self.tabs.iter().position(|doc| doc.read(cx).note == *id)
    }

    /// Closes a tab. A note that is empty and was never typed in is forgotten.
    pub fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.remove_tab(ix, window, cx) else {
            return;
        };
        let (id, untouched) = {
            let doc = doc.read(cx);
            let empty = doc.editor.read(cx).text().is_empty();
            (doc.note.clone(), empty && !doc.ever_edited)
        };
        if untouched {
            self.notes.update(cx, |notes, cx| notes.discard(&id, cx));
        }
    }

    /// Closes the note's tab (if open) and moves the note to the trash.
    pub fn delete_note(&mut self, id: &NoteId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.tab_index(id, cx) {
            self.remove_tab(ix, window, cx);
        }
        self.notes.update(cx, |notes, cx| notes.delete(id, cx));
    }

    fn remove_tab(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Document>> {
        if ix >= self.tabs.len() {
            return None;
        }
        let doc = self.tabs.remove(ix);
        if self.active > ix || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.focus_active(window, cx);
        cx.notify();
        Some(doc)
    }

    fn cycle_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.tabs.len();
        if n == 0 {
            return;
        }
        let ix = if forward {
            (self.active + 1) % n
        } else {
            (self.active + n - 1) % n
        };
        self.activate_tab(ix, window, cx);
    }

    fn on_new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        self.new_note(window, cx);
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab(self.active, window, cx);
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle_tab(true, window, cx);
    }

    fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle_tab(false, window, cx);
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
        let observe = cx.observe(&doc, |_, _, cx| cx.notify());
        let edited = cx.subscribe(&doc, |ws, doc, event, cx| match event {
            DocumentEvent::Edited => {
                let (id, title) = {
                    let doc = doc.read(cx);
                    (doc.note.clone(), doc.title(cx).to_string())
                };
                ws.notes
                    .update(cx, |notes, cx| notes.touch(&id, Some(title), cx));
            }
        });
        self._subscriptions.extend([observe, edited]);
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
                    .gap(px(10.))
                    .text_color(hsla(c.muted))
                    .child("No open notes")
                    .child(
                        div()
                            .id("empty-new-note")
                            .px(px(12.))
                            .py(px(6.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(hsla(c.border))
                            .text_color(hsla(c.foreground))
                            .hover(|s| s.bg(hsla(c.tab_inactive_background)))
                            .cursor_pointer()
                            .on_click(cx.listener(|ws, _, window, cx| ws.new_note(window, cx)))
                            .child("New note"),
                    ),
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
            .on_action(cx.listener(Self::on_new_note))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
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

    fn open_titles(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
        ws.read_with(cx, |ws, cx| {
            ws.tabs
                .iter()
                .map(|d| d.read(cx).title(cx).to_string())
                .collect()
        })
    }

    #[gpui::test]
    fn new_note_opens_focused_tab(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("first");
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("second");
        assert_eq!(open_titles(&ws, cx), ["first", "second"]);
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 1);
        let indexed = ws.read_with(cx, |ws, cx| ws.notes.read(cx).recents().len());
        assert_eq!(indexed, 2);
    }

    #[gpui::test]
    fn new_note_is_inserted_after_active_tab(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("a");
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("c");
        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.activate_tab(0, window, cx)));
        cx.simulate_keystrokes("ctrl-t");
        cx.simulate_input("b");
        assert_eq!(open_titles(&ws, cx), ["a", "b", "c"]);
    }

    #[gpui::test]
    fn close_untouched_note_discards_it(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("kept");
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_keystrokes("ctrl-w");
        assert_eq!(open_titles(&ws, cx), ["kept"]);
        let indexed = ws.read_with(cx, |ws, cx| ws.notes.read(cx).recents().len());
        assert_eq!(indexed, 1, "the empty note is forgotten");
    }

    #[gpui::test]
    fn close_edited_note_keeps_it(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("keep me");
        cx.simulate_keystrokes("ctrl-w");
        assert!(open_titles(&ws, cx).is_empty());
        let recents = ws.read_with(cx, |ws, cx| ws.notes.read(cx).recents());
        assert_eq!(recents.len(), 1);
        assert_eq!(recents[0].title.as_deref(), Some("keep me"));
    }

    #[gpui::test]
    fn closing_last_tab_shows_empty_state_and_ctrl_n_still_works(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-w");
        assert!(ws.read_with(cx, |ws, _| ws.active_document().is_none()));
        assert_eq!(
            ws.read_with(cx, |ws, cx| ws.title_for_window(cx)),
            "SweetPad"
        );
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("again");
        assert_eq!(open_titles(&ws, cx), ["again"]);
    }

    #[gpui::test]
    fn ctrl_tab_cycles_and_wraps(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("a");
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("b");
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("c");
        let active = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            ws.read_with(cx, |ws, _| ws.active)
        };
        cx.simulate_keystrokes("ctrl-tab");
        assert_eq!(active(&ws, cx), 0, "wraps to the first tab");
        cx.simulate_keystrokes("ctrl-shift-tab");
        assert_eq!(active(&ws, cx), 2, "wraps to the last tab");
        cx.simulate_keystrokes("ctrl-shift-tab");
        assert_eq!(active(&ws, cx), 1);
        // Typing goes to the newly focused tab.
        cx.simulate_input("!");
        assert_eq!(open_titles(&ws, cx), ["a", "b!", "c"]);
    }

    #[gpui::test]
    fn open_note_focuses_existing_tab_or_reads_file(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("open one");
        let first = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        // A note on disk that is not open.
        let other = ws.update(cx, |ws, cx| ws.notes.update(cx, |n, cx| n.create(cx)));
        let store = sweetpad_core::store::Store::new(dir.path().to_path_buf());
        std::fs::create_dir_all(store.notes_dir()).unwrap();
        std::fs::write(store.plain_path(&other), "from disk").unwrap();

        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.open_note(&other, window, cx)));
        assert_eq!(open_titles(&ws, cx), ["open one", "from disk"]);
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 1);

        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.open_note(&first, window, cx)));
        assert_eq!(open_titles(&ws, cx).len(), 2, "no duplicate tab");
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 0);
    }

    #[gpui::test]
    fn editing_updates_index_title(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Shopping list");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("milk");
        let recents = ws.read_with(cx, |ws, cx| ws.notes.read(cx).recents());
        assert_eq!(recents[0].title.as_deref(), Some("Shopping list"));
    }

    #[gpui::test]
    fn delete_note_moves_file_to_trash(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("bye");
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        let store = sweetpad_core::store::Store::new(dir.path().to_path_buf());
        std::fs::create_dir_all(store.notes_dir()).unwrap();
        std::fs::write(store.plain_path(&id), "bye").unwrap();

        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.delete_note(&id, window, cx)));
        assert!(open_titles(&ws, cx).is_empty());
        cx.update(|_, cx| test_support::flush_app(cx));
        assert!(!store.plain_path(&id).exists());
        let trashed = std::fs::read_dir(store.trash_dir()).unwrap().count();
        assert_eq!(trashed, 1);
    }
}
