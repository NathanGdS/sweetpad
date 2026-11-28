//! The main window: tab bar, recents sidebar, the active note's editor, status bar.

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    Window, div, prelude::FluentBuilder, px,
};
use sweetpad_core::ids::NoteId;
use sweetpad_core::session::{Session, TabState, WindowState};
use sweetpad_core::settings::{DEFAULT_FONT_SIZE, Settings};

use super::dialog::{ConfirmDialog, DialogEvent};
use super::find_bar::{FindBar, FindBarEvent, FindNext, FindPrev, OpenFind};
use super::menu::{Menu, MenuEvent, MenuItem};
use super::password_prompt::{PasswordPrompt, PasswordPromptEvent, PromptKind};
use super::quick_switcher::{QuickSwitcher, QuickSwitcherEvent};
use super::rename_prompt::{RenamePrompt, RenamePromptEvent};
use super::sidebar::SidebarView;
use super::{
    UI_FONT, UI_TEXT_SIZE, editor_style, sidebar, status_bar, tab_bar, ui_input_style, update_bar,
};
use crate::actions::{
    ChangePassword, CheckForUpdates, CloseTab, DeleteNote, DeleteNoteForever, DismissUpdate,
    EmptyTrash, InstallUpdate, LockNote, NewNote, NextTab, OpenFile, OpenPluginsFolder, PrevTab,
    ProtectNote, QuickSwitch, ReloadPlugins, RenameNote, RestoreNote, Save, SaveAs, SelectTheme,
    ShowAbout, ShowTrash, ToggleMenu, ToggleSidebar, ToggleWordWrap, TrashNote, UnprotectNote,
    ZoomIn, ZoomOut, ZoomReset,
};
use crate::app_state::{AppState, app_state};
use crate::document::{Document, DocumentEvent, Protection};
use crate::notes::Notes;
use crate::theme::{ActiveTheme, hsla};

pub use crate::keymap::WORKSPACE_CONTEXT;

/// Font size change per zoom step, in pixels.
const ZOOM_STEP: f32 = 1.0;

pub struct Workspace {
    focus_handle: FocusHandle,
    pub(crate) notes: Entity<Notes>,
    pub(crate) tabs: Vec<Entity<Document>>,
    pub(crate) active: usize,
    pub(crate) sidebar_open: bool,
    /// Snapshot of `Notes::recents()` for the sidebar rows, refreshed each render.
    pub(crate) recents: Vec<sweetpad_core::index::NoteMeta>,
    /// Which list the sidebar shows.
    pub(crate) sidebar_view: SidebarView,
    /// Snapshot of `Notes::trashed()` for the trash rows, refreshed each render.
    pub(crate) trash: Vec<sweetpad_core::index::TrashedNote>,
    pub(crate) quick_switcher: Option<(Entity<QuickSwitcher>, Subscription)>,
    pub(crate) menu: Option<(Entity<Menu>, Subscription)>,
    /// Where the open menu is drawn: None under the `⋯` button, Some at the mouse.
    menu_at: Option<gpui::Point<gpui::Pixels>>,
    pub(crate) rename_prompt: Option<(Entity<RenamePrompt>, Subscription)>,
    pub(crate) dialog: Option<(Entity<ConfirmDialog>, Subscription)>,
    pub(crate) password_prompt: Option<(Entity<PasswordPrompt>, Subscription)>,
    pub(crate) find_bar: Option<(Entity<FindBar>, Subscription)>,
    /// The last find query, for F3 with the bar closed.
    last_query: String,
    /// Temporary status bar message (file errors or protection hints).
    file_notice: Option<String>,
    /// The active note's last write failed.
    save_failed: bool,
    /// Poll ticks each open note has been failing for (retry every other tick).
    failing_ticks: std::collections::HashMap<NoteId, u32>,
    /// Closed tabs whose last write is still queued or failed: kept so the text is
    /// retried (and reused if the note is reopened) until it is on disk.
    closed: Vec<Entity<Document>>,
    /// Poll ticks the index or session file has been failing for.
    failing_meta_ticks: u32,
    /// Protect key derivations still running; closing waits for them, or the note would
    /// silently stay unprotected.
    protecting: u32,
    /// The window was asked to close while a note was being protected.
    close_after_protect: bool,
    _save_poll: Task<()>,
    /// Last known window placement, for the session file.
    window_state: Option<WindowState>,
    /// Throttles session writes: while set, a save is already scheduled.
    session_task: Option<Task<()>>,
    window_title: String,
    _subscriptions: Vec<Subscription>,
    /// Per-tab subscriptions, dropped when the tab closes.
    pub(crate) doc_subscriptions: std::collections::HashMap<gpui::EntityId, [Subscription; 2]>,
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
        let notes = cx.new(|cx| {
            let mut notes = Notes::load(cx);
            // Write back an index repaired on load (no-op when nothing changed).
            notes.flush(cx);
            notes
        });
        let notes_changed = cx.observe(&notes, |_, _, cx| cx.notify());
        let mut subscriptions = vec![theme_changed, notes_changed];
        if let Some(crate::updater::GlobalUpdater(updater)) =
            cx.try_global::<crate::updater::GlobalUpdater>().cloned()
        {
            subscriptions.push(cx.observe(&updater, |_, _, cx| cx.notify()));
        }
        let mut ws = Workspace {
            focus_handle: cx.focus_handle(),
            notes,
            tabs: Vec::new(),
            active: 0,
            sidebar_open: app_state(cx).settings.sidebar_open,
            recents: Vec::new(),
            sidebar_view: SidebarView::default(),
            trash: Vec::new(),
            quick_switcher: None,
            menu: None,
            menu_at: None,
            rename_prompt: None,
            dialog: None,
            password_prompt: None,
            find_bar: None,
            last_query: String::new(),
            file_notice: None,
            save_failed: false,
            failing_ticks: Default::default(),
            closed: Vec::new(),
            failing_meta_ticks: 0,
            protecting: 0,
            close_after_protect: false,
            _save_poll: Task::ready(()),
            window_state: Some(crate::persistence::window_state(window.window_bounds())),
            session_task: None,
            window_title: String::new(),
            _subscriptions: subscriptions,
            doc_subscriptions: Default::default(),
        };
        let session = crate::persistence::load_session(ws.notes.read(cx).index(), cx);
        ws.restore(session, window, cx);
        if ws.tabs.is_empty() {
            ws.new_note(window, cx);
        }
        if app_state(cx).settings.theme.is_none() {
            let id = sweetpad_core::theme::builtin_for(crate::theme::os_appearance(cx)).id;
            crate::theme::set_theme(&id, cx);
            let state = cx.global_mut::<AppState>();
            state.settings.theme = Some(id);
            state.save_settings();
        }
        let bounds_changed = cx.observe_window_bounds(window, |ws, window, cx| {
            ws.window_state = Some(crate::persistence::window_state(window.window_bounds()));
            ws.session_changed(cx);
        });
        ws._subscriptions.push(bounds_changed);
        crate::persistence::register(&cx.entity(), cx);
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let protecting = this
                .update(cx, |ws, _| {
                    ws.close_after_protect = ws.protecting > 0;
                    ws.close_after_protect
                })
                .unwrap_or(false);
            if protecting {
                // Closes once the note is sealed (see `finish_protect`).
                return false;
            }
            if crate::persistence::flush_and_check(cx) {
                return true;
            }
            // Something isn't on disk: ask instead of losing it silently.
            this.update(cx, |ws, cx| ws.confirm_close(window, cx))
                .is_err()
        });
        ws._save_poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(crate::persistence::SAVE_POLL)
                    .await;
                if this.update(cx, |ws, cx| ws.check_saves(cx)).is_err() {
                    break;
                }
            }
        });
        ws
    }

    /// Queues every open note, the index and the session for writing now.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        for doc in self.tabs.iter().chain(&self.closed) {
            doc.update(cx, |doc, cx| doc.flush(cx));
        }
        self.notes.update(cx, |notes, cx| notes.flush(cx));
        self.save_session(cx);
    }

    /// Reopens the session's tabs. Only the active tab's text is read now; the others
    /// load in the background so the first frame is not delayed. Protected notes always
    /// restore locked.
    fn restore(&mut self, session: Session, window: &mut Window, cx: &mut Context<Self>) {
        let active = session.active.unwrap_or(0);
        let store = app_state(cx).store.clone();
        for (ix, tab) in session.tabs.into_iter().enumerate() {
            let note = tab.note.clone();
            let is_protected = self.notes.read(cx).get(&note).is_some_and(|m| m.protected);
            if is_protected {
                let doc = self.new_locked_document(note, Some(tab), cx);
                self.tabs.push(doc);
                if ix == active {
                    self.active = self.tabs.len() - 1;
                }
                continue;
            }
            if ix == active {
                match read_note(&store, &note) {
                    Ok(text) => {
                        let doc = self.new_document(note, &text, cx);
                        doc.update(cx, |doc, cx| doc.apply_state(&tab, cx));
                        self.tabs.push(doc);
                        self.active = self.tabs.len() - 1;
                    }
                    Err(e) => log::warn!("can't open note {}: {e}", note.as_str()),
                }
                continue;
            }
            let doc = self.new_loading_document(note.clone(), tab, cx);
            self.tabs.push(doc);
            let store = store.clone();
            cx.spawn(async move |this, cx| {
                let read = {
                    let note = note.clone();
                    cx.background_spawn(async move { read_note(&store, &note) })
                        .await
                };
                this.update(cx, |ws, cx| ws.finish_loading(&note, read, cx))
                    .ok();
            })
            .detach();
        }
        self.focus_active(window, cx);
    }

    fn finish_loading(
        &mut self,
        note: &NoteId,
        read: std::io::Result<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.tab_index(note, cx) else {
            return;
        };
        match read {
            Ok(text) => {
                let doc = self.tabs[ix].clone();
                doc.update(cx, |doc, cx| doc.finish_loading(&text, cx));
            }
            Err(e) => {
                // The file stays where it is; the note can be reopened from recents.
                log::warn!("can't open note {}: {e}", note.as_str());
                let doc = self.tabs.remove(ix);
                self.doc_subscriptions.remove(&doc.entity_id());
                if self.active > ix {
                    self.active -= 1;
                }
                self.active = self.active.min(self.tabs.len().saturating_sub(1));
            }
        }
        cx.notify();
    }

    /// The session as it is now.
    pub fn capture_session(&self, cx: &gpui::App) -> Session {
        Session {
            tabs: self.tabs.iter().map(|d| d.read(cx).tab_state(cx)).collect(),
            active: (!self.tabs.is_empty()).then_some(self.active),
            window: self.window_state,
        }
    }

    /// Schedules a session write (at most one every `AUTOSAVE_DEBOUNCE`).
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        if self.session_task.is_some() {
            return;
        }
        self.session_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::persistence::AUTOSAVE_DEBOUNCE)
                .await;
            this.update(cx, |ws, cx| ws.save_session(cx)).ok();
        }));
    }

    fn save_session(&mut self, cx: &mut Context<Self>) {
        self.session_task = None;
        let session = self.capture_session(cx);
        let state = app_state(cx);
        match serde_json::to_vec_pretty(&session) {
            Ok(bytes) => state.writer.write(state.store.session_path(), bytes),
            Err(e) => log::error!("can't serialize the session: {e}"),
        }
    }

    /// "Not saved — retrying" while the active note's last write failed, or the latest file
    /// notice.
    pub fn save_notice(&self, _: &gpui::App) -> Option<String> {
        if self.save_failed {
            return Some("Not saved \u{2014} retrying".to_string());
        }
        self.file_notice.clone()
    }

    /// Linked file path of the active note, if any.
    pub fn active_linked_path(&self, cx: &gpui::App) -> Option<String> {
        let doc = self.active_document()?;
        let id = &doc.read(cx).note;
        self.notes
            .read(cx)
            .get(id)
            .and_then(|m| m.linked_path.as_ref())
            .map(|p| p.to_string_lossy().into_owned())
    }

    /// Runs every `SAVE_POLL`: retries failed notes every other tick and updates the notice.
    fn check_saves(&mut self, cx: &mut Context<Self>) {
        let writer = app_state(cx).writer.clone();
        let failures = writer.failures();
        let mut ticks = std::mem::take(&mut self.failing_ticks);
        for doc in self
            .tabs
            .iter()
            .chain(&self.closed)
            .cloned()
            .collect::<Vec<_>>()
        {
            let (id, path) = {
                let doc = doc.read(cx);
                (doc.note.clone(), doc.path(cx))
            };
            if !failures.iter().any(|(p, _)| *p == path) {
                continue;
            }
            let n = ticks.remove(&id).unwrap_or(0) + 1;
            if n.is_multiple_of(2) {
                doc.update(cx, |doc, cx| doc.write(cx));
            }
            self.failing_ticks.insert(id, n);
        }
        let failed = |path: &std::path::Path| failures.iter().any(|(p, _)| p == path);
        let state = app_state(cx);
        let (index_path, session_path) = (state.store.index_path(), state.store.session_path());
        if failed(&index_path) || failed(&session_path) {
            self.failing_meta_ticks += 1;
            if self.failing_meta_ticks.is_multiple_of(2) {
                if failed(&index_path) {
                    self.notes.update(cx, |notes, cx| notes.flush(cx));
                }
                if failed(&session_path) {
                    self.save_session(cx);
                }
            }
        } else {
            self.failing_meta_ticks = 0;
        }
        self.notes.update(cx, |notes, cx| notes.retry_trash(cx));
        self.closed.retain(|doc| {
            let path = doc.read(cx).path(cx);
            writer.pending(&path) || writer.failures().iter().any(|(p, _)| *p == path)
        });
        let failed = self
            .active_document()
            .is_some_and(|doc| doc.read(cx).save_failed(cx));
        if failed != self.save_failed {
            if failed {
                log::warn!("the active note could not be saved; retrying");
            }
            self.save_failed = failed;
            cx.notify();
        }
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
        self.refresh_find(cx);
        self.session_changed(cx);
        cx.notify();
    }

    /// Focuses the note's tab, or opens it from disk in a new tab.
    pub fn open_note(&mut self, id: &NoteId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.tab_index(id, cx) {
            self.activate_tab(ix, window, cx);
            return;
        }
        // Closed but not saved yet: its text is newer than the file.
        if let Some(pos) = self.closed.iter().position(|d| d.read(cx).note == *id) {
            let doc = self.closed.remove(pos);
            // Same as a note read from disk: caret at the start.
            let editor = doc.read(cx).editor.clone();
            editor.update(cx, |e, cx| {
                e.set_selection(sweetpad_core::selection::Selection::caret(0), cx);
                e.set_scroll_y(gpui::px(0.), cx);
            });
            let doc = self.wire_document(doc, cx);
            self.insert_tab(doc, window, cx);
            return;
        }
        let Some(meta) = self.notes.read(cx).get(id).cloned() else {
            return;
        };
        if meta.protected {
            let doc = self.new_locked_document(id.clone(), None, cx);
            self.insert_tab(doc, window, cx);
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

    /// Real title of a protected note if it is currently open and unlocked in memory.
    pub fn unlocked_title(&self, id: &NoteId, cx: &gpui::App) -> Option<SharedString> {
        let doc = self.tabs.iter().find(|d| d.read(cx).note == *id)?;
        let d = doc.read(cx);
        matches!(d.protection, Protection::Unlocked(_)).then(|| d.title(cx))
    }

    /// Recents with in-memory titles populated for any currently unlocked protected note.
    pub fn display_recents(&self, cx: &gpui::App) -> Vec<sweetpad_core::index::NoteMeta> {
        self.notes
            .read(cx)
            .recents()
            .into_iter()
            .map(|mut m| {
                if m.protected
                    && let Some(t) = self.unlocked_title(&m.id, cx)
                {
                    m.protected = false;
                    m.title = Some(t.to_string());
                }
                m
            })
            .collect()
    }

    fn tab_index(&self, id: &NoteId, cx: &gpui::App) -> Option<usize> {
        self.tabs.iter().position(|doc| doc.read(cx).note == *id)
    }

    /// Closes a tab. A note that is empty and was never typed in is forgotten.
    pub fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.remove_tab(ix, window, cx) else {
            return;
        };
        doc.update(cx, |doc, cx| doc.flush(cx));
        let (id, untouched) = {
            let doc = doc.read(cx);
            let empty = doc.editor.read(cx).text().is_empty();
            (doc.note.clone(), doc.loaded && empty && !doc.ever_edited)
        };
        if untouched {
            self.notes.update(cx, |notes, cx| notes.discard(&id, cx));
        } else if doc.read(cx).loaded {
            // Dropped by the next save check once its write is on disk.
            self.closed.push(doc);
        }
    }

    /// Closes the note's tab (if open) and moves the note to the trash.
    pub fn delete_note(&mut self, id: &NoteId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.tab_index(id, cx)
            && let Some(doc) = self.remove_tab(ix, window, cx)
        {
            let untouched = {
                let d = doc.read(cx);
                d.loaded && d.editor.read(cx).text().is_empty() && !d.ever_edited
            };
            if untouched {
                // Nothing worth restoring, as when its tab is closed.
                self.closed.retain(|d| d.read(cx).note != *id);
                self.notes.update(cx, |notes, cx| notes.discard(id, cx));
                return;
            }
            // Saved first so a restore brings back the latest text (the writer runs the
            // write before the move to trash/).
            doc.update(cx, |doc, cx| doc.flush(cx));
        }
        self.closed.retain(|d| d.read(cx).note != *id);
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
        self.doc_subscriptions.remove(&doc.entity_id());
        if self.active > ix || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.session_changed(cx);
        self.focus_active(window, cx);
        self.refresh_find(cx);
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

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        let state = cx.global_mut::<AppState>();
        state.settings.sidebar_open = self.sidebar_open;
        state.save_settings();
        cx.notify();
    }

    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_sidebar(cx);
    }

    /// Changes the editor settings, saves them and restyles every open editor.
    fn update_editor_settings(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        let state = cx.global_mut::<AppState>();
        f(&mut state.settings);
        state.settings = state.settings.clone().clamped();
        state.save_settings();
        let style = editor_style(cx);
        for doc in &self.tabs {
            let editor = doc.read(cx).editor.clone();
            editor.update(cx, |editor, cx| editor.set_style(style.clone(), cx));
        }
        cx.notify();
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.update_editor_settings(cx, |s| s.font_size += ZOOM_STEP);
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.update_editor_settings(cx, |s| s.font_size -= ZOOM_STEP);
    }

    fn on_zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.update_editor_settings(cx, |s| s.font_size = DEFAULT_FONT_SIZE);
    }

    fn on_toggle_word_wrap(&mut self, _: &ToggleWordWrap, _: &mut Window, cx: &mut Context<Self>) {
        self.update_editor_settings(cx, |s| s.word_wrap = !s.word_wrap);
    }

    /// Opens the quick switcher, or closes it if it is open.
    pub fn toggle_quick_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_switcher.is_some() {
            self.close_quick_switcher(window, cx);
            return;
        }
        let notes = self.display_recents(cx);
        let switcher = cx.new(|cx| QuickSwitcher::new(notes, window, cx));
        let sub = cx.subscribe_in(&switcher, window, |ws, _, event, window, cx| match event {
            QuickSwitcherEvent::Open(id) => {
                let id = id.clone();
                ws.quick_switcher = None;
                ws.open_note(&id, window, cx);
                ws.focus_active(window, cx);
                cx.notify();
            }
            QuickSwitcherEvent::Dismissed => ws.close_quick_switcher(window, cx),
        });
        self.quick_switcher = Some((switcher, sub));
        cx.notify();
    }

    fn close_quick_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_switcher.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn menu_items(&self, cx: &App) -> Vec<MenuItem> {
        let wrap_label = if app_state(cx).settings.word_wrap {
            "Turn off word wrap"
        } else {
            "Turn on word wrap"
        };
        let no_note = self
            .active_document()
            .is_none()
            .then_some(SharedString::from("No note open"));
        let is_protected = self
            .active_document()
            .and_then(|d| self.notes.read(cx).get(&d.read(cx).note))
            .is_some_and(|m| m.protected);
        let is_locked = self
            .active_document()
            .is_some_and(|d| d.read(cx).protection.is_locked());
        let save_disabled = if no_note.is_some() {
            no_note.clone()
        } else if is_protected {
            Some(SharedString::from(
                "Remove protection to save as a text file",
            ))
        } else {
            None
        };
        let mut items = vec![
            MenuItem::new("new-note", "New note", NewNote).shortcut("Ctrl+N"),
            MenuItem::new("open-file", "Open\u{2026}", OpenFile).shortcut("Ctrl+O"),
            MenuItem::new("save", "Save", Save)
                .shortcut("Ctrl+S")
                .disabled(save_disabled.clone()),
            MenuItem::new("save-as", "Save as\u{2026}", SaveAs)
                .shortcut("Ctrl+Shift+S")
                .disabled(save_disabled),
            MenuItem::new("find", "Find in note\u{2026}", OpenFind)
                .shortcut("Ctrl+F")
                .disabled(no_note.clone())
                .section(),
            MenuItem::new("go-to-note", "Go to note\u{2026}", QuickSwitch).shortcut("Ctrl+P"),
        ];
        let mut protection = Vec::new();
        if !is_protected {
            protection.push(
                MenuItem::new("protect-note", "Protect note\u{2026}", ProtectNote)
                    .disabled(no_note.clone()),
            );
        } else {
            if !is_locked {
                protection.push(MenuItem::new("lock-note", "Lock note", LockNote));
            }
            protection.push(MenuItem::new(
                "change-password",
                "Change password\u{2026}",
                ChangePassword,
            ));
            protection.push(MenuItem::new(
                "unprotect-note",
                "Remove protection\u{2026}",
                UnprotectNote,
            ));
        }
        protection[0].section_start = true;
        items.extend(protection);
        items.push(
            MenuItem::new("word-wrap", wrap_label, ToggleWordWrap)
                .shortcut("Alt+Z")
                .section(),
        );
        let active_theme = cx.theme().id.clone();
        for (ix, theme) in cx
            .global::<crate::theme::ThemeRegistry>()
            .all()
            .into_iter()
            .enumerate()
        {
            let item = MenuItem::new(
                format!("theme-{}", theme.id),
                format!("{} theme", theme.name),
                SelectTheme {
                    id: theme.id.clone(),
                },
            )
            .checked(theme.id == active_theme);
            items.push(if ix == 0 { item.section() } else { item });
        }
        items.push(MenuItem::new("reload-plugins", "Reload plugins", ReloadPlugins).section());
        items.push(MenuItem::new(
            "open-plugins-folder",
            "Open plugins folder",
            OpenPluginsFolder,
        ));
        for (ix, err) in cx
            .global::<crate::theme::ThemeRegistry>()
            .errors()
            .iter()
            .enumerate()
        {
            items.push(
                MenuItem::new(format!("plugin-error-{ix}"), "Plugin error", gpui::NoAction)
                    .disabled(Some(crate::theme::format_plugin_error(err).into())),
            );
        }
        items.push(MenuItem::new("check-updates", "Check for updates", CheckForUpdates).section());
        items.push(MenuItem::new("about", "About SweetPad", ShowAbout));
        items.push(MenuItem::new("show-trash", "Show trash", ShowTrash).section());
        items.push(
            MenuItem::new("delete-note", "Move to trash", DeleteNote)
                .disabled(no_note)
                .danger(),
        );
        items
    }

    /// Opens the `⋯` menu, or closes it if it is open.
    pub fn toggle_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.close_menu(window, cx);
            return;
        }
        let items = self.menu_items(cx);
        self.open_menu(items, None, window, cx);
    }

    /// Right click on a tab: the menu for that tab's note.
    pub fn open_tab_menu(
        &mut self,
        ix: usize,
        at: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(doc) = self.tabs.get(ix) {
            let id = doc.read(cx).note.clone();
            self.open_note_menu(id, at, window, cx);
        }
    }

    /// The context menu for a note: rename it or move it to the trash.
    pub fn open_note_menu(
        &mut self,
        id: NoteId,
        at: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let protected = self.notes.read(cx).get(&id).is_some_and(|m| m.protected);
        let items = vec![
            MenuItem::new(
                "rename-note",
                "Rename\u{2026}",
                RenameNote { id: id.to_string() },
            )
            .disabled(protected.then(|| SharedString::from("Remove protection to rename"))),
            MenuItem::new(
                "trash-note",
                "Move to trash",
                TrashNote { id: id.to_string() },
            )
            .danger(),
        ];
        self.open_menu(items, Some(at), window, cx);
    }

    /// The context menu for a trashed note: restore it or delete it for good.
    pub fn open_trash_menu(
        &mut self,
        id: NoteId,
        at: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = vec![
            MenuItem::new(
                "restore-note",
                "Restore",
                RestoreNote { id: id.to_string() },
            ),
            MenuItem::new(
                "delete-forever",
                "Delete forever\u{2026}",
                DeleteNoteForever { id: id.to_string() },
            )
            .danger()
            .section(),
        ];
        self.open_menu(items, Some(at), window, cx);
    }

    fn open_menu(
        &mut self,
        items: Vec<MenuItem>,
        at: Option<gpui::Point<gpui::Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = at.map(|at| Self::fit_menu(at, items.len(), window));
        self.menu_at = at;
        let menu = cx.new(|cx| {
            let menu = Menu::new(items, window, cx);
            match at {
                Some(at) => menu.with_top(f32::from(at.y)),
                None => menu,
            }
        });
        let sub = cx.subscribe_in(&menu, window, |ws, _, event, window, cx| match event {
            MenuEvent::Picked(action) => {
                let action = action.boxed_clone();
                ws.close_menu(window, cx);
                window.dispatch_action(action, cx);
            }
            MenuEvent::Dismissed => ws.close_menu(window, cx),
        });
        self.menu = Some((menu, sub));
        cx.notify();
    }

    /// Keeps a context menu of `rows` rows opened at `at` inside the window.
    fn fit_menu(
        at: gpui::Point<gpui::Pixels>,
        rows: usize,
        window: &Window,
    ) -> gpui::Point<gpui::Pixels> {
        let viewport = window.viewport_size();
        let height = px(rows as f32 * 30. + 16.);
        let x =
            at.x.min(viewport.width - px(super::menu::WIDTH + 4.))
                .max(px(4.));
        let y = at.y.min(viewport.height - height - px(4.)).max(px(4.));
        gpui::point(x, y)
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// Asked when the window is closing while a note isn't on disk (the disk is full or
    /// the folder is blocked). Closing anyway loses what wasn't saved.
    fn confirm_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_some() {
            return;
        }
        let dialog = cx.new(|cx| {
            ConfirmDialog::new(
                "Some changes aren't saved",
                "SweetPad couldn't write them to disk and is still retrying. Closing now loses them.",
                "Close anyway",
                true,
                window,
                cx,
            )
        });
        let sub = cx.subscribe_in(&dialog, window, |ws, _, event, window, cx| {
            ws.dialog = None;
            match event {
                DialogEvent::Confirmed => window.remove_window(),
                DialogEvent::Cancelled => ws.focus_active(window, cx),
            }
            cx.notify();
        });
        self.dialog = Some((dialog, sub));
        cx.notify();
    }

    /// Moves the active note to the trash. No question: it can be restored.
    pub fn trash_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.active_document() {
            let id = doc.read(cx).note.clone();
            self.delete_note(&id, window, cx);
        }
    }

    /// Asks a yes/no question with a red confirm button; `on_confirm` runs on yes.
    fn ask(
        &mut self,
        title: &'static str,
        message: String,
        confirm: &'static str,
        on_confirm: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = cx.new(|cx| ConfirmDialog::new(title, message, confirm, true, window, cx));
        let sub = cx.subscribe_in(&dialog, window, move |ws, _, event, window, cx| {
            ws.dialog = None;
            if *event == DialogEvent::Confirmed {
                on_confirm(ws, window, cx);
            }
            ws.focus_active(window, cx);
            cx.notify();
        });
        self.dialog = Some((dialog, sub));
        cx.notify();
    }

    /// Asks, then deletes a trashed note for good.
    pub fn confirm_delete_forever(
        &mut self,
        id: NoteId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .notes
            .read(cx)
            .trashed(cx)
            .into_iter()
            .find(|t| t.meta.id == id)
        else {
            return;
        };
        let title = sidebar::row_title(&entry.meta);
        let message = format!("\u{201c}{title}\u{201d} is deleted for good. This can't be undone.");
        self.ask(
            "Delete forever?",
            message,
            "Delete forever",
            move |ws, _, cx| ws.notes.update(cx, |n, cx| n.delete_forever(&id, cx)),
            window,
            cx,
        );
    }

    /// Asks, then deletes every trashed note for good.
    pub fn confirm_empty_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.notes.read(cx).trashed(cx).len();
        if n == 0 {
            return;
        }
        let what = if n == 1 {
            "1 note is".to_string()
        } else {
            format!("{n} notes are")
        };
        self.ask(
            "Empty trash?",
            format!("{what} deleted for good. This can't be undone."),
            "Empty trash",
            |ws, _, cx| ws.notes.update(cx, |n, cx| n.empty_trash(cx)),
            window,
            cx,
        );
    }

    /// Asks for a new name for a note. Protected notes can't be renamed.
    pub fn start_rename(&mut self, id: NoteId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(meta) = self.notes.read(cx).get(&id).cloned() else {
            return;
        };
        if meta.protected {
            return;
        }
        let current = meta.label().unwrap_or_default().to_string();
        let prompt = cx.new(|cx| RenamePrompt::new(&current, window, cx));
        let sub = cx.subscribe_in(&prompt, window, move |ws, _, event, window, cx| {
            ws.rename_prompt = None;
            // Enter on the unchanged first line must not freeze it as the name.
            if let RenamePromptEvent::Submitted(name) = event
                && (name.trim() != current.trim() || meta.name.is_some())
            {
                ws.notes.update(cx, |n, cx| n.rename(&id, name, cx));
            }
            ws.focus_active(window, cx);
            cx.notify();
        });
        self.rename_prompt = Some((prompt, sub));
        cx.notify();
    }

    /// The text in the open rename prompt.
    pub fn rename_text(&self, cx: &App) -> Option<String> {
        self.rename_prompt
            .as_ref()
            .map(|(p, _)| p.read(cx).text(cx))
    }

    /// Shows the trash in the sidebar, opening the sidebar if needed.
    pub fn show_trash(&mut self, cx: &mut Context<Self>) {
        self.sidebar_view = SidebarView::Trash;
        if !self.sidebar_open {
            self.toggle_sidebar(cx);
        }
        cx.notify();
    }

    /// Back to the recent notes in the sidebar.
    pub fn show_recent(&mut self, cx: &mut Context<Self>) {
        self.sidebar_view = SidebarView::Recent;
        cx.notify();
    }

    fn on_rename_note(&mut self, a: &RenameNote, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = NoteId::parse(&a.id) {
            self.start_rename(id, window, cx);
        }
    }

    fn on_trash_note(&mut self, a: &TrashNote, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = NoteId::parse(&a.id) {
            self.delete_note(&id, window, cx);
        }
    }

    fn on_restore_note(&mut self, a: &RestoreNote, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = NoteId::parse(&a.id) {
            self.notes.update(cx, |n, cx| n.restore(&id, cx));
        }
    }

    fn on_delete_note_forever(
        &mut self,
        a: &DeleteNoteForever,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = NoteId::parse(&a.id) {
            self.confirm_delete_forever(id, window, cx);
        }
    }

    fn on_show_trash(&mut self, _: &ShowTrash, _: &mut Window, cx: &mut Context<Self>) {
        self.show_trash(cx);
    }

    fn on_empty_trash(&mut self, _: &EmptyTrash, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_empty_trash(window, cx);
    }

    fn on_toggle_menu(&mut self, _: &ToggleMenu, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_menu(window, cx);
    }

    fn on_delete_note(&mut self, _: &DeleteNote, window: &mut Window, cx: &mut Context<Self>) {
        self.trash_active(window, cx);
    }

    /// Prompts for a text file and opens it in a tab (or focuses the tab already linked to it).
    pub fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = crate::files::pick_open(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(path)) = rx.await else {
                return;
            };
            let existing = this
                .read_with(cx, |ws, cx| {
                    ws.notes
                        .read(cx)
                        .find_by_linked_path(&path)
                        .map(|m| m.id.clone())
                })
                .ok()
                .flatten();
            if let Some(id) = existing {
                this.update_in(cx, |ws, window, cx| {
                    ws.file_notice = None;
                    ws.open_note(&id, window, cx);
                })
                .ok();
                return;
            }
            let read_path = path.clone();
            let read = cx
                .background_spawn(
                    async move { sweetpad_core::textfile::read_text_file(&read_path) },
                )
                .await;
            this.update_in(cx, |ws, window, cx| match read {
                Ok(file) => {
                    ws.file_notice = None;
                    let id = ws
                        .notes
                        .update(cx, |notes, cx| notes.create_linked(path, &file, cx));
                    let doc = ws.new_document(id.clone(), &file.content, cx);
                    doc.update(cx, |doc, cx| {
                        doc.ever_edited = true;
                        doc.write(cx);
                    });
                    ws.insert_tab(doc, window, cx);
                }
                Err(e) => {
                    ws.file_notice = Some(e.to_string());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Writes the active note to its linked file, or opens Save As if unlinked or missing.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.active_document().cloned() else {
            return;
        };
        let id = doc.read(cx).note.clone();
        let Some(meta) = self.notes.read(cx).get(&id).cloned() else {
            return;
        };
        if meta.protected {
            self.file_notice = Some("Remove protection to save as a text file".into());
            cx.notify();
            return;
        }
        let Some(path) = meta.linked_path.clone() else {
            self.save_as(window, cx);
            return;
        };
        if !path.exists() {
            self.save_as(window, cx);
            return;
        }
        if let Some(stamp) = &meta.file_stamp
            && sweetpad_core::textfile::changed_on_disk(&path, stamp)
        {
            let dialog = cx.new(|cx| {
                ConfirmDialog::new(
                    "File changed on disk",
                    "The file changed on disk. Overwrite it?",
                    "Overwrite",
                    true,
                    window,
                    cx,
                )
            });
            let line_ending = meta.line_ending;
            let sub = cx.subscribe_in(&dialog, window, move |ws, _, event, window, cx| {
                ws.dialog = None;
                match event {
                    DialogEvent::Confirmed => {
                        ws.write_linked_file(doc.clone(), path.clone(), line_ending, cx);
                        ws.focus_active(window, cx);
                    }
                    DialogEvent::Cancelled => ws.focus_active(window, cx),
                }
                cx.notify();
            });
            self.dialog = Some((dialog, sub));
            cx.notify();
            return;
        }
        self.write_linked_file(doc, path, meta.line_ending, cx);
    }

    /// Prompts for a `.txt` path, writes the active note with CRLF and links it.
    pub fn save_as(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.active_document().cloned() else {
            return;
        };
        let (id, title) = {
            let doc = doc.read(cx);
            (doc.note.clone(), doc.title(cx).to_string())
        };
        let Some(meta) = self.notes.read(cx).get(&id).cloned() else {
            return;
        };
        if meta.protected {
            self.file_notice = Some("Remove protection to save as a text file".into());
            cx.notify();
            return;
        }
        let dir = meta
            .linked_path
            .as_deref()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| app_state(cx).store.root().to_path_buf());
        let suggested = crate::files::suggested_filename(&title);
        let rx = crate::files::pick_save(&dir, &suggested, cx);
        cx.spawn(async move |this, cx| {
            let Ok(Some(path)) = rx.await else {
                return;
            };
            this.update(cx, |ws, cx| {
                ws.write_linked_file(doc, path, sweetpad_core::note::LineEnding::Crlf, cx);
            })
            .ok();
        })
        .detach();
    }

    fn write_linked_file(
        &mut self,
        doc: Entity<Document>,
        path: std::path::PathBuf,
        line_ending: sweetpad_core::note::LineEnding,
        cx: &mut Context<Self>,
    ) {
        let (id, content) = {
            let doc = doc.read(cx);
            (doc.note.clone(), doc.editor.read(cx).text().to_string())
        };
        let write_path = path.clone();
        // Through the writer queue, so saves of one file land in the order they were made.
        let done = app_state(cx).writer.write_notify(
            path.clone(),
            sweetpad_core::textfile::encode(&content, line_ending),
        );
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    done.recv()
                        .unwrap_or_else(|_| Err("the disk writer stopped".into()))?;
                    sweetpad_core::textfile::file_stamp(&write_path).map_err(|e| e.to_string())
                })
                .await;
            this.update(cx, |ws, cx| match res {
                Ok(stamp) => {
                    ws.file_notice = None;
                    ws.notes.update(cx, |notes, cx| {
                        notes.update_meta(&id, cx, |m| {
                            m.linked_path = Some(path);
                            m.line_ending = line_ending;
                            m.file_stamp = Some(stamp);
                            m.file_dirty = false;
                        });
                    });
                    cx.notify();
                }
                Err(e) => {
                    ws.file_notice = Some(format!("Couldn't save the file: {e}"));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn on_open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file(window, cx);
    }

    fn on_save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        self.save(window, cx);
    }

    fn on_save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.save_as(window, cx);
    }

    pub fn select_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        crate::theme::set_theme(id, cx);
        let applied = cx.theme().id.clone();
        let state = cx.global_mut::<AppState>();
        state.settings.theme = Some(applied);
        state.save_settings();
        cx.notify();
    }

    /// Switches to the theme after the active one (wrapping around).
    pub fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = cx
            .global::<crate::theme::ThemeRegistry>()
            .all()
            .into_iter()
            .map(|t| t.id.clone())
            .collect();
        let current = cx.theme().id.clone();
        let next = ids
            .iter()
            .position(|id| *id == current)
            .map_or(0, |ix| (ix + 1) % ids.len());
        if let Some(id) = ids.get(next) {
            self.select_theme(&id.clone(), cx);
        }
    }

    fn on_select_theme(&mut self, action: &SelectTheme, _: &mut Window, cx: &mut Context<Self>) {
        self.select_theme(&action.id, cx);
    }

    fn on_reload_plugins(&mut self, _: &ReloadPlugins, _: &mut Window, cx: &mut Context<Self>) {
        crate::theme::scan_plugins_async(cx);
    }

    fn on_open_plugins_folder(
        &mut self,
        _: &OpenPluginsFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = app_state(cx).store.plugins_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("can't create plugins folder {}: {e}", dir.display());
            return;
        }
        cx.open_with_system(&dir);
    }

    /// Opens the password modal for protecting the active plain note.
    pub fn open_protect_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.active_document().cloned() else {
            return;
        };
        if doc.read(cx).protection.is_protected() {
            return;
        }
        let prompt = cx.new(|cx| PasswordPrompt::new(PromptKind::Protect, window, cx));
        let sub = cx.subscribe_in(
            &prompt,
            window,
            move |ws, _, event, window, cx| match event {
                PasswordPromptEvent::Submitted { new_password, .. } => {
                    let pw = new_password.clone();
                    ws.password_prompt = None;
                    ws.protect_document(doc.clone(), pw, window, cx);
                    cx.notify();
                }
                PasswordPromptEvent::Cancelled => ws.close_password_prompt(window, cx),
            },
        );
        self.password_prompt = Some((prompt, sub));
        cx.notify();
    }

    /// Opens the password modal to remove protection from the active note.
    pub fn open_unprotect_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.active_document().cloned() else {
            return;
        };
        let id = doc.read(cx).note.clone();
        if !self.notes.read(cx).get(&id).is_some_and(|m| m.protected) {
            return;
        }
        let prompt = cx.new(|cx| PasswordPrompt::new(PromptKind::Unprotect, window, cx));
        let sub = cx.subscribe_in(
            &prompt,
            window,
            move |ws, prompt, event, window, cx| match event {
                PasswordPromptEvent::Submitted { new_password, .. } => {
                    let pw = new_password.clone();
                    ws.unprotect_document(doc.clone(), prompt.clone(), pw, window, cx);
                }
                PasswordPromptEvent::Cancelled => ws.close_password_prompt(window, cx),
            },
        );
        self.password_prompt = Some((prompt, sub));
        cx.notify();
    }

    /// Opens the password modal to change the active protected note's password.
    pub fn open_change_password_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.active_document().cloned() else {
            return;
        };
        let id = doc.read(cx).note.clone();
        if !self.notes.read(cx).get(&id).is_some_and(|m| m.protected) {
            return;
        }
        let prompt = cx.new(|cx| PasswordPrompt::new(PromptKind::ChangePassword, window, cx));
        let sub = cx.subscribe_in(
            &prompt,
            window,
            move |ws, prompt, event, window, cx| match event {
                PasswordPromptEvent::Submitted {
                    current,
                    new_password,
                } => {
                    let cur = current.clone().unwrap_or_default();
                    let new_pw = new_password.clone();
                    ws.change_document_password(
                        doc.clone(),
                        prompt.clone(),
                        cur,
                        new_pw,
                        window,
                        cx,
                    );
                }
                PasswordPromptEvent::Cancelled => ws.close_password_prompt(window, cx),
            },
        );
        self.password_prompt = Some((prompt, sub));
        cx.notify();
    }

    fn close_password_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.password_prompt.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// Derives a key on a background thread, writes `.spad` (then wipes `.txt`), clears the
    /// index title.
    pub(crate) fn protect_document(
        &mut self,
        doc: Entity<Document>,
        password: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let params = app_state(cx).kdf_params;
        let (id, text) = {
            let d = doc.read(cx);
            (d.note.clone(), d.editor.read(cx).text().to_string())
        };
        let sealed_text = text.clone();
        self.protecting += 1;
        cx.spawn_in(window, async move |this, cx| {
            let derived = cx
                .background_spawn(async move {
                    let key = sweetpad_core::crypto::new_key(&password, params)?;
                    let sealed = sweetpad_core::crypto::seal(&key, &text);
                    Ok::<_, sweetpad_core::crypto::CryptoError>((key, sealed))
                })
                .await;
            this.update_in(cx, |ws, window, cx| match derived {
                Ok((key, sealed)) => {
                    let (sealed_path, plain_path, writer) = {
                        let state = app_state(cx);
                        (
                            state.store.sealed_path(&id),
                            state.store.plain_path(&id),
                            state.writer.clone(),
                        )
                    };
                    // The .txt is wiped only once the .spad is on disk; if the app stops
                    // between the two, loading keeps the newer file.
                    writer.write_then_wipe(sealed_path, sealed, plain_path);
                    ws.notes.update(cx, |notes, cx| {
                        notes.update_meta(&id, cx, |m| {
                            m.protected = true;
                            m.title = None;
                            // Like the title, a name would sit in index.json in plain text.
                            m.name = None;
                        });
                        notes.flush(cx);
                    });
                    doc.update(cx, |doc, cx| {
                        doc.cancel_autosave();
                        doc.protection = Protection::Unlocked(key);
                        // Typed while the key was derived: seal that too.
                        if doc.editor.read(cx).text() != sealed_text {
                            doc.write(cx);
                        }
                        cx.notify();
                    });
                    ws.focus_active(window, cx);
                    cx.notify();
                }
                Err(e) => {
                    ws.file_notice = Some(e.to_string());
                    ws.focus_active(window, cx);
                    cx.notify();
                }
            })
            .ok();
            this.update_in(cx, |ws, window, cx| ws.finish_protect(window, cx))
                .ok();
        })
        .detach();
    }

    /// One protect derivation ended; closes the window if that was asked meanwhile.
    fn finish_protect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.protecting = self.protecting.saturating_sub(1);
        if self.protecting > 0 || !self.close_after_protect {
            return;
        }
        self.close_after_protect = false;
        let this = cx.entity().downgrade();
        // Outside this update: flushing updates every workspace.
        window.defer(cx, move |window, cx| {
            if crate::persistence::flush_and_check(cx) {
                window.remove_window();
            } else {
                this.update(cx, |ws, cx| ws.confirm_close(window, cx)).ok();
            }
        });
    }

    /// Flushes and locks the active protected document (wipes text and key from memory).
    pub fn lock_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.active_document().cloned() else {
            return;
        };
        if !doc.read(cx).protection.is_protected() {
            return;
        }
        doc.update(cx, |doc, cx| doc.lock(cx));
        self.focus_active(window, cx);
        self.refresh_find(cx);
        cx.notify();
    }

    /// Attempts to unlock `doc` using the password typed into `doc.unlock_input`.
    pub fn unlock_document(
        &mut self,
        doc: Entity<Document>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let (id, password) = {
            let d = doc.read(cx);
            let pw = d.unlock_input.read(cx).text().to_string();
            (d.note.clone(), pw)
        };
        if password.is_empty() {
            return;
        }
        let store = app_state(cx).store.clone();
        // Flush any queued writes first so the latest .spad is on disk.
        let writer = app_state(cx).writer.clone();
        let _ = window;
        cx.spawn(async move |this, cx| {
            let opened = cx
                .background_spawn(async move {
                    let _ = writer.flush(std::time::Duration::from_secs(2));
                    let bytes = store
                        .read_sealed(&id)
                        .map_err(|_| sweetpad_core::crypto::CryptoError::BadFormat)?;
                    sweetpad_core::crypto::open(&password, &bytes)
                })
                .await;
            this.update(cx, |ws, cx| match opened {
                Ok((text, key)) => {
                    doc.update(cx, |doc, cx| doc.unlock(&text, key, cx));
                    ws.refresh_find(cx);
                    cx.notify();
                }
                Err(e) => {
                    doc.update(cx, |doc, cx| {
                        doc.unlock_error = Some(e.to_string().into());
                        doc.unlock_input.update(cx, |inp, cx| inp.set_text("", cx));
                        cx.notify();
                    });
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn unprotect_document(
        &mut self,
        doc: Entity<Document>,
        prompt: Entity<PasswordPrompt>,
        password: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        doc.update(cx, |d, cx| d.flush(cx));
        let id = doc.read(cx).note.clone();
        let store = app_state(cx).store.clone();
        let writer = app_state(cx).writer.clone();
        let id_read = id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let opened = cx
                .background_spawn(async move {
                    let _ = writer.flush(std::time::Duration::from_secs(2));
                    let bytes = store
                        .read_sealed(&id_read)
                        .map_err(|_| sweetpad_core::crypto::CryptoError::BadFormat)?;
                    sweetpad_core::crypto::open(&password, &bytes)
                })
                .await;
            this.update_in(cx, |ws, window, cx| match opened {
                Ok((disk_text, _)) => {
                    ws.password_prompt = None;
                    let text = if doc.read(cx).protection.is_locked() {
                        disk_text
                    } else {
                        doc.read(cx).editor.read(cx).text().to_string()
                    };
                    let title = sweetpad_core::note::title_from_content(&text);
                    let (plain_path, sealed_path, writer) = {
                        let state = app_state(cx);
                        (
                            state.store.plain_path(&id),
                            state.store.sealed_path(&id),
                            state.writer.clone(),
                        )
                    };
                    writer.write_then_wipe(plain_path, text.as_bytes().to_vec(), sealed_path);
                    ws.notes.update(cx, |notes, cx| {
                        notes.update_meta(&id, cx, |m| {
                            m.protected = false;
                            m.title = Some(title);
                        });
                        notes.flush(cx);
                    });
                    doc.update(cx, |doc, cx| {
                        doc.cancel_autosave();
                        doc.protection = Protection::None;
                        doc.unlock_error = None;
                        if !doc.loaded {
                            doc.finish_loading(&text, cx);
                        }
                        cx.notify();
                    });
                    ws.focus_active(window, cx);
                    cx.notify();
                }
                Err(e) => {
                    prompt.update(cx, |p, cx| p.set_error(e.to_string(), window, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn change_document_password(
        &mut self,
        doc: Entity<Document>,
        prompt: Entity<PasswordPrompt>,
        current_password: String,
        new_password: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        doc.update(cx, |d, cx| d.flush(cx));
        let id = doc.read(cx).note.clone();
        let current_text = (!doc.read(cx).protection.is_locked())
            .then(|| doc.read(cx).editor.read(cx).text().to_string());
        let store = app_state(cx).store.clone();
        let writer = app_state(cx).writer.clone();
        let params = app_state(cx).kdf_params;
        let id_read = id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let rekeyed = cx
                .background_spawn(async move {
                    let _ = writer.flush(std::time::Duration::from_secs(2));
                    let bytes = store
                        .read_sealed(&id_read)
                        .map_err(|_| sweetpad_core::crypto::CryptoError::BadFormat)?;
                    let (disk_text, _) = sweetpad_core::crypto::open(&current_password, &bytes)?;
                    let plaintext = current_text.unwrap_or(disk_text);
                    let new_key = sweetpad_core::crypto::new_key(&new_password, params)?;
                    let sealed = sweetpad_core::crypto::seal(&new_key, &plaintext);
                    Ok::<_, sweetpad_core::crypto::CryptoError>((new_key, sealed))
                })
                .await;
            this.update_in(cx, |ws, window, cx| match rekeyed {
                Ok((new_key, sealed)) => {
                    ws.password_prompt = None;
                    let state = app_state(cx);
                    state.writer.write(state.store.sealed_path(&id), sealed);
                    doc.update(cx, |doc, cx| {
                        if !doc.protection.is_locked() {
                            doc.protection = Protection::Unlocked(new_key);
                        }
                        cx.notify();
                    });
                    ws.focus_active(window, cx);
                    cx.notify();
                }
                Err(e) => {
                    prompt.update(cx, |p, cx| p.set_error(e.to_string(), window, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    fn on_protect_note(&mut self, _: &ProtectNote, window: &mut Window, cx: &mut Context<Self>) {
        self.open_protect_prompt(window, cx);
    }

    fn on_unprotect_note(
        &mut self,
        _: &UnprotectNote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_unprotect_prompt(window, cx);
    }

    fn on_lock_note(&mut self, _: &LockNote, window: &mut Window, cx: &mut Context<Self>) {
        self.lock_active(window, cx);
    }

    fn on_change_password(
        &mut self,
        _: &ChangePassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_change_password_prompt(window, cx);
    }

    pub(crate) fn on_check_for_updates(
        &mut self,
        _: &CheckForUpdates,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let updater = match cx.try_global::<crate::updater::GlobalUpdater>() {
            Some(g) => g.0.clone(),
            None => {
                let u = cx.new(|cx| crate::updater::Updater::new(cx));
                self._subscriptions
                    .push(cx.observe(&u, |_, _, cx| cx.notify()));
                cx.set_global(crate::updater::GlobalUpdater(u.clone()));
                u
            }
        };
        updater.update(cx, |u, cx| u.check(true, cx));
    }

    pub(crate) fn on_install_update(
        &mut self,
        _: &InstallUpdate,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(g) = cx.try_global::<crate::updater::GlobalUpdater>().cloned() {
            g.0.update(cx, |u, cx| u.install(cx));
        }
    }

    pub(crate) fn on_dismiss_update(
        &mut self,
        _: &DismissUpdate,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(g) = cx.try_global::<crate::updater::GlobalUpdater>().cloned() {
            g.0.update(cx, |u, cx| u.dismiss(cx));
        }
    }

    fn on_show_about(&mut self, _: &ShowAbout, window: &mut Window, cx: &mut Context<Self>) {
        let version = app_state(cx).version;
        let dialog = cx.new(|cx| {
            ConfirmDialog::new(
                "About SweetPad",
                format!("SweetPad {version}"),
                "OK",
                false,
                window,
                cx,
            )
            .info()
        });
        let sub = cx.subscribe_in(&dialog, window, |ws, _, _, window, cx| {
            ws.dialog = None;
            ws.focus_active(window, cx);
            cx.notify();
        });
        self.dialog = Some((dialog, sub));
        cx.notify();
    }

    /// Opens the find bar (or refocuses it), prefilled with a one-line selection.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.active_document().and_then(|doc| {
            let editor = doc.read(cx).editor.read(cx);
            let text = &editor.text()[editor.selection().range()];
            (!text.is_empty() && !text.contains('\n')).then(|| text.to_string())
        });
        let initial = selected.unwrap_or_else(|| self.last_query.clone());
        if let Some((bar, _)) = &self.find_bar {
            bar.update(cx, |bar, cx| bar.focus(&initial, window, cx));
        } else {
            let bar = cx.new(|cx| FindBar::new(&initial, window, cx));
            let sub = cx.subscribe_in(&bar, window, |ws, _, event, window, cx| match event {
                FindBarEvent::QueryChanged => ws.search(Search::FromCaret, cx),
                FindBarEvent::Next => ws.search(Search::Next, cx),
                FindBarEvent::Close => ws.close_find(window, cx),
            });
            self.find_bar = Some((bar, sub));
        }
        self.search(Search::FromCaret, cx);
        cx.notify();
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_bar.take().is_some() {
            self.clear_highlights(cx);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn clear_highlights(&mut self, cx: &mut Context<Self>) {
        for doc in &self.tabs {
            let editor = doc.read(cx).editor.clone();
            if !editor.read(cx).highlights().is_empty() {
                editor.update(cx, |e, cx| e.set_highlights(Vec::new(), cx));
            }
        }
    }

    /// Runs the query against the active note and moves to a match as `how` says.
    fn search(&mut self, how: Search, cx: &mut Context<Self>) {
        let bar = self.find_bar.as_ref().map(|(bar, _)| bar.clone());
        let query = match &bar {
            Some(bar) => bar.read(cx).query(cx),
            None => self.last_query.clone(),
        };
        self.last_query = query.clone();
        let Some(doc) = self.active_document() else {
            return;
        };
        let editor = doc.read(cx).editor.clone();
        let (matches, selection) = {
            let editor = editor.read(cx);
            let matches = if query.is_empty() {
                Vec::new()
            } else {
                sweetpad_core::find::find_all(editor.text(), &query, false)
            };
            (matches, editor.selection().range())
        };
        let active = if matches.is_empty() {
            None
        } else {
            match how {
                Search::FromCaret => Some(
                    matches
                        .iter()
                        .position(|m| m.start >= selection.start)
                        .unwrap_or(0),
                ),
                Search::Next => sweetpad_core::find::next_match(&matches, selection.start),
                Search::Prev => sweetpad_core::find::prev_match(&matches, selection.start),
                Search::Keep => matches.iter().position(|m| *m == selection),
            }
        };
        let show = bar.is_some();
        editor.update(cx, |editor, cx| {
            if let Some(m) = active.and_then(|i| matches.get(i))
                && how != Search::Keep
            {
                editor.set_selection(
                    sweetpad_core::selection::Selection {
                        anchor: m.start,
                        head: m.end,
                    },
                    cx,
                );
            }
            if show {
                editor.set_highlights(matches.clone(), cx);
            }
        });
        if let Some(bar) = bar {
            bar.update(cx, |bar, cx| bar.set_results(&matches, active, cx));
        }
    }

    /// After the active tab changed: move highlights and counts to the new note.
    fn refresh_find(&mut self, cx: &mut Context<Self>) {
        if self.find_bar.is_some() {
            self.clear_highlights(cx);
            self.search(Search::Keep, cx);
        }
    }

    fn on_open_find(&mut self, _: &OpenFind, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(window, cx);
    }

    fn on_find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_bar.is_none() && self.last_query.is_empty() {
            self.open_find(window, cx);
        } else {
            self.search(Search::Next, cx);
        }
    }

    fn on_find_prev(&mut self, _: &FindPrev, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_bar.is_none() && self.last_query.is_empty() {
            self.open_find(window, cx);
        } else {
            self.search(Search::Prev, cx);
        }
    }

    fn on_quick_switch(&mut self, _: &QuickSwitch, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_quick_switcher(window, cx);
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
        let doc = cx.new(|cx| Document::new(note, text, cx));
        self.wire_document(doc, cx)
    }

    pub(crate) fn new_loading_document(
        &mut self,
        note: NoteId,
        state: TabState,
        cx: &mut Context<Self>,
    ) -> Entity<Document> {
        let doc = cx.new(|cx| Document::loading(note, state, cx));
        self.wire_document(doc, cx)
    }

    pub(crate) fn new_locked_document(
        &mut self,
        note: NoteId,
        state: Option<TabState>,
        cx: &mut Context<Self>,
    ) -> Entity<Document> {
        let doc = cx.new(|cx| Document::locked(note, state, cx));
        self.wire_document(doc, cx)
    }

    /// Styles the document's editor and subscribes to its changes.
    fn wire_document(&mut self, doc: Entity<Document>, cx: &mut Context<Self>) -> Entity<Document> {
        let style = editor_style(cx);
        let input_style = ui_input_style(cx);
        doc.read(cx)
            .editor
            .clone()
            .update(cx, |editor, cx| editor.set_style(style, cx));
        doc.read(cx)
            .unlock_input
            .clone()
            .update(cx, |editor, cx| editor.set_style(input_style, cx));
        let observe = cx.observe(&doc, |ws, _, cx| {
            ws.session_changed(cx);
            cx.notify();
        });
        let edited = cx.subscribe(&doc, |ws, doc, event, cx| match event {
            DocumentEvent::Edited => {
                ws.file_notice = None;
                let (id, title) = {
                    let doc = doc.read(cx);
                    (doc.note.clone(), doc.title(cx).to_string())
                };
                ws.notes
                    .update(cx, |notes, cx| notes.touch(&id, Some(title), cx));
                if ws.active_document() == Some(&doc) {
                    ws.refresh_find(cx);
                }
            }
            DocumentEvent::UnlockRequested => {
                ws.unlock_document(doc, None, cx);
            }
        });
        self.doc_subscriptions
            .insert(doc.entity_id(), [observe, edited]);
        doc
    }

    pub fn active_document(&self) -> Option<&Entity<Document>> {
        self.tabs.get(self.active)
    }

    pub fn activate_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix < self.tabs.len() {
            if ix != self.active
                && let Some(doc) = self.active_document().cloned()
            {
                doc.update(cx, |doc, cx| doc.flush(cx));
            }
            self.active = ix;
            self.focus_active(window, cx);
            self.refresh_find(cx);
            self.session_changed(cx);
            cx.notify();
        }
    }

    pub(crate) fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_document() {
            Some(doc) => {
                let d = doc.read(cx);
                let handle = if d.protection.is_locked() {
                    d.unlock_input.focus_handle(cx)
                } else {
                    d.editor.focus_handle(cx)
                };
                window.focus(&handle, cx);
            }
            None => window.focus(&self.focus_handle, cx),
        }
    }

    fn apply_editor_style(&mut self, cx: &mut Context<Self>) {
        let style = editor_style(cx);
        let input_style = ui_input_style(cx);
        for doc in &self.tabs {
            let (editor, unlock_input) = {
                let d = doc.read(cx);
                (d.editor.clone(), d.unlock_input.clone())
            };
            editor.update(cx, |editor, cx| editor.set_style(style.clone(), cx));
            unlock_input.update(cx, |editor, cx| editor.set_style(input_style.clone(), cx));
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

    /// A tab's title: the note's name if it has one, else its first line.
    pub fn doc_title(&self, doc: &Entity<Document>, cx: &App) -> SharedString {
        let d = doc.read(cx);
        if !d.protection.is_locked()
            && let Some(name) = self
                .notes
                .read(cx)
                .get(&d.note)
                .and_then(|m| m.name.as_deref())
                .filter(|n| !n.trim().is_empty())
        {
            return name.to_string().into();
        }
        d.title(cx)
    }

    pub(crate) fn title_for_window(&self, cx: &gpui::App) -> String {
        match self.active_document() {
            Some(doc) => format!("{} — SweetPad", self.doc_title(doc, cx)),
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
            .when_some(
                self.find_bar.as_ref().map(|(bar, _)| bar.clone()),
                |d, bar| d.child(bar),
            )
            .map(|d| match self.active_document() {
                Some(doc) if doc.read(cx).protection.is_locked() => {
                    let doc_entity = doc.clone();
                    let (unlock_input, unlock_error) = {
                        let d = doc.read(cx);
                        (d.unlock_input.clone(), d.unlock_error.clone())
                    };
                    d.items_center()
                        .justify_center()
                        .gap(px(10.))
                        .on_action(cx.listener({
                            let doc_entity = doc_entity.clone();
                            move |ws, _: &crate::actions::Confirm, window, cx| {
                                ws.unlock_document(doc_entity.clone(), Some(window), cx)
                            }
                        }))
                        .child(
                            div()
                                .w(px(300.))
                                .p(px(16.))
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .border_1()
                                .border_color(hsla(c.border))
                                .rounded(px(6.))
                                .child(
                                    div()
                                        .text_color(hsla(c.foreground))
                                        .child("Protected note \u{1F512}"),
                                )
                                .child(
                                    div()
                                        .debug_selector(|| "unlock-input".into())
                                        .px(px(10.))
                                        .py(px(6.))
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(hsla(c.border))
                                        .bg(hsla(c.background))
                                        .child(unlock_input),
                                )
                                .when_some(unlock_error, |d, err| {
                                    d.child(
                                        div()
                                            .debug_selector(|| "unlock-error".into())
                                            .text_size(px(12.))
                                            .text_color(hsla(c.danger))
                                            .child(err),
                                    )
                                })
                                .child(
                                    div()
                                        .id("unlock-button")
                                        .debug_selector(|| "unlock-button".into())
                                        .px(px(12.))
                                        .py(px(6.))
                                        .rounded(px(4.))
                                        .bg(hsla(c.accent))
                                        .text_color(hsla(c.background))
                                        .flex()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.9))
                                        .on_click(cx.listener(move |ws, _, window, cx| {
                                            ws.unlock_document(doc_entity.clone(), Some(window), cx)
                                        }))
                                        .child("Unlock"),
                                ),
                        )
                }
                Some(doc) => d
                    .pl(px(16.))
                    .pr(px(8.))
                    .py(px(10.))
                    .child(doc.read(cx).editor.clone()),
                None => {
                    let hint = |keys: &'static str, what: &'static str| {
                        div()
                            .flex()
                            .justify_between()
                            .gap(px(24.))
                            .child(div().child(what))
                            .child(div().text_color(hsla(c.foreground)).child(keys))
                    };
                    d.items_center()
                        .justify_center()
                        .gap(px(14.))
                        .text_color(hsla(c.muted))
                        .child(
                            div()
                                .text_size(px(15.))
                                .text_color(hsla(c.foreground))
                                .child("No open notes"),
                        )
                        .child(
                            div()
                                .id("empty-new-note")
                                .debug_selector(|| "empty-new-note".into())
                                .px(px(14.))
                                .py(px(6.))
                                .rounded(px(4.))
                                .bg(hsla(c.accent))
                                .text_color(hsla(c.background))
                                .hover(|s| s.opacity(0.9))
                                .cursor_pointer()
                                .on_click(cx.listener(|ws, _, window, cx| ws.new_note(window, cx)))
                                .child("New note"),
                        )
                        .child(
                            div()
                                .w(px(220.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .text_size(px(12.))
                                .child(hint("Ctrl+N", "New note"))
                                .child(hint("Ctrl+O", "Open a file"))
                                .child(hint("Ctrl+P", "Go to note")),
                        )
                }
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Search {
    /// The first match at or after the caret (typing in the query).
    FromCaret,
    Next,
    Prev,
    /// Recount without moving the caret (the note or the tab changed).
    Keep,
}

/// A note's text; a note that was never saved is empty.
fn read_note(store: &sweetpad_core::store::Store, note: &NoteId) -> std::io::Result<String> {
    match store.read_plain(note) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title_for_window(cx);
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        if self.sidebar_open {
            self.trash = self.notes.read(cx).trashed(cx);
            if self.sidebar_view == SidebarView::Recent {
                self.recents = self.notes.read(cx).recents();
            }
        }
        let recents = self.recents.len();
        let trashed = self.trash.len();
        let c = cx.theme().colors.clone();
        let notes_ref = self.notes.read(cx);
        let tabs = self
            .tabs
            .iter()
            .map(|doc| {
                let d = doc.read(cx);
                let meta = notes_ref.get(&d.note);
                tab_bar::TabInfo {
                    title: self.doc_title(doc, cx),
                    protected: meta.is_some_and(|m| m.protected),
                    dirty: meta.is_some_and(|m| m.linked_path.is_some() && m.file_dirty),
                }
            })
            .collect();
        let status = status_bar::StatusBar {
            position: SharedString::from(self.status_text(cx)),
            path: self.active_linked_path(cx).map(SharedString::from),
            notice: self.save_notice(cx).map(SharedString::from),
        };
        div()
            .key_context(WORKSPACE_CONTEXT)
            .relative()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_new_note))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_select_theme))
            .on_action(cx.listener(Self::on_reload_plugins))
            .on_action(cx.listener(Self::on_open_plugins_folder))
            .on_action(cx.listener(Self::on_protect_note))
            .on_action(cx.listener(Self::on_unprotect_note))
            .on_action(cx.listener(Self::on_lock_note))
            .on_action(cx.listener(Self::on_change_password))
            .on_action(cx.listener(Self::on_check_for_updates))
            .on_action(cx.listener(Self::on_install_update))
            .on_action(cx.listener(Self::on_dismiss_update))
            .on_action(cx.listener(Self::on_show_about))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_toggle_word_wrap))
            .on_action(cx.listener(Self::on_quick_switch))
            .on_action(cx.listener(Self::on_toggle_menu))
            .on_action(cx.listener(Self::on_delete_note))
            .on_action(cx.listener(Self::on_rename_note))
            .on_action(cx.listener(Self::on_trash_note))
            .on_action(cx.listener(Self::on_restore_note))
            .on_action(cx.listener(Self::on_delete_note_forever))
            .on_action(cx.listener(Self::on_show_trash))
            .on_action(cx.listener(Self::on_empty_trash))
            .on_action(cx.listener(Self::on_open_find))
            .on_action(cx.listener(Self::on_find_next))
            .on_action(cx.listener(Self::on_find_prev))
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
                    .when(self.sidebar_open, |d| {
                        d.child(sidebar::render(self.sidebar_view, recents, trashed, cx))
                    })
                    .child(self.render_editor_area(cx)),
            )
            .when_some(update_bar::render(cx), |d, bar| d.child(bar))
            .child(status_bar::render(status, cx))
            .when_some(
                self.quick_switcher.as_ref().map(|(s, _)| s.clone()),
                |d, switcher| {
                    d.child(
                        div()
                            .id("switcher-backdrop")
                            .absolute()
                            .inset_0()
                            .flex()
                            .justify_center()
                            .items_start()
                            .pt(px(64.))
                            .bg(gpui::black().opacity(0.12))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    ws.close_quick_switcher(window, cx)
                                }),
                            )
                            .child(switcher),
                    )
                },
            )
            .when_some(self.menu.as_ref().map(|(m, _)| m.clone()), |d, menu| {
                d.child(
                    div()
                        .id("menu-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|ws, _, window, cx| ws.close_menu(window, cx)),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(|ws, _, window, cx| ws.close_menu(window, cx)),
                        )
                        .child(match self.menu_at {
                            None => div()
                                .absolute()
                                .top(px(super::menu::TOP_OFFSET))
                                .right(px(4.))
                                .child(menu),
                            Some(at) => div().absolute().left(at.x).top(at.y).child(menu),
                        }),
                )
            })
            .when_some(self.dialog.as_ref().map(|(d, _)| d.clone()), |d, dialog| {
                d.child(
                    div()
                        .id("dialog-backdrop")
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::black().opacity(0.25))
                        // Swallow clicks: the dialog must be answered.
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(dialog),
                )
            })
            .when_some(
                self.rename_prompt.as_ref().map(|(p, _)| p.clone()),
                |d, prompt| {
                    d.child(
                        div()
                            .id("rename-backdrop")
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(gpui::black().opacity(0.25))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(prompt),
                    )
                },
            )
            .when_some(
                self.password_prompt.as_ref().map(|(p, _)| p.clone()),
                |d, prompt| {
                    d.child(
                        div()
                            .id("password-backdrop")
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(gpui::black().opacity(0.25))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(prompt),
                    )
                },
            )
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
    fn closing_while_protecting_waits_for_the_seal(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        cx.executor().allow_parking();
        let store = sweetpad_core::store::Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("secret");
        cx.update(|_, cx| assert!(crate::persistence::flush_all(cx)));
        let doc = ws.read_with(cx, |ws, _| ws.tabs[0].clone());
        let id = doc.read_with(cx, |d, _| d.note.clone());

        ws.update_in(cx, |ws, window, cx| {
            ws.protect_document(doc.clone(), "pw".into(), window, cx)
        });
        // Closed before the key is derived.
        let writer = cx.update(|_, cx| app_state(cx).writer.clone());
        assert!(!cx.simulate_close(), "waits for protection to finish");
        cx.run_until_parked();
        assert!(writer.flush(std::time::Duration::from_secs(15)));

        assert!(cx.windows().is_empty(), "then closes");
        assert!(!store.plain_path(&id).exists(), "no plain copy left");
        let sealed = store.read_sealed(&id).unwrap();
        assert_eq!(
            sweetpad_core::crypto::open("pw", &sealed).unwrap().0,
            "secret"
        );
    }

    #[gpui::test]
    fn typing_while_protecting_is_sealed_too(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        cx.executor().allow_parking();
        let store = sweetpad_core::store::Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("before");
        let doc = ws.read_with(cx, |ws, _| ws.tabs[0].clone());
        let id = doc.read_with(cx, |d, _| d.note.clone());

        ws.update_in(cx, |ws, window, cx| {
            ws.protect_document(doc.clone(), "pw".into(), window, cx);
            // Typed while the key is still being derived.
            let editor = doc.read(cx).editor.clone();
            editor.update(cx, |e, cx| {
                e.replace_selection(" after", sweetpad_core::history::EditKind::Insert, cx)
            });
        });
        cx.run_until_parked();
        cx.executor()
            .advance_clock(crate::persistence::AUTOSAVE_DEBOUNCE * 2);
        cx.run_until_parked();
        cx.update(|_, cx| test_support::flush_app(cx));

        let sealed = store.read_sealed(&id).unwrap();
        let (text, _) = sweetpad_core::crypto::open("pw", &sealed).unwrap();
        assert_eq!(text, "before after");
        assert!(!store.plain_path(&id).exists(), "no plain copy left");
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

    fn sidebar_titles(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
        ws.read_with(cx, |ws, cx| {
            ws.notes
                .read(cx)
                .recents()
                .iter()
                .map(sidebar::row_title)
                .map(|t| t.to_string())
                .collect()
        })
    }

    #[gpui::test]
    fn sidebar_lists_recents_newest_first(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("older");
        test_support::advance_clock(1000);
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("newer");
        test_support::advance_clock(1000);
        // A protected note never shows its title.
        let locked = ws.update(cx, |ws, cx| {
            ws.notes.update(cx, |n, cx| {
                let id = n.create(cx);
                n.update_meta(&id, cx, |m| m.protected = true);
                id
            })
        });
        let _ = locked;
        assert_eq!(
            sidebar_titles(&ws, cx),
            ["Protected note", "newer", "older"]
        );
        cx.run_until_parked();
        assert!(cx.debug_bounds("recent-0").is_some(), "rows are rendered");
        assert!(cx.debug_bounds("recent-2").is_some());
    }

    #[gpui::test]
    fn clicking_recent_opens_tab(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("first");
        test_support::advance_clock(1000);
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("second");
        // Stand-in for autosave (Task 27) writing the note before it is closed.
        let id = ws.read_with(cx, |ws, cx| ws.tabs[1].read(cx).note.clone());
        let store = sweetpad_core::store::Store::new(dir.path().to_path_buf());
        std::fs::create_dir_all(store.notes_dir()).unwrap();
        std::fs::write(store.plain_path(&id), "second").unwrap();
        cx.simulate_keystrokes("ctrl-w");
        assert_eq!(open_titles(&ws, cx), ["first"]);
        // Recents: second (newest), first.
        cx.run_until_parked();
        let row = cx.debug_bounds("recent-0").expect("row rendered");
        cx.simulate_click(row.center(), gpui::Modifiers::none());
        assert_eq!(open_titles(&ws, cx), ["first", "second"]);
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 1);
        // Clicking an open note focuses its tab instead of opening it twice.
        cx.run_until_parked();
        let row = cx.debug_bounds("recent-1").expect("row rendered");
        cx.simulate_click(row.center(), gpui::Modifiers::none());
        assert_eq!(open_titles(&ws, cx).len(), 2);
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 0);
    }

    #[gpui::test]
    fn toggle_sidebar_hides_it(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("x");
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, _| ws.sidebar_open));
        assert!(cx.debug_bounds("recent-0").is_some());
        cx.simulate_keystrokes("ctrl-b");
        cx.run_until_parked();
        assert!(!ws.read_with(cx, |ws, _| ws.sidebar_open));
        assert!(cx.debug_bounds("recent-0").is_none());
        let saved = cx.update(|_, cx| app_state(cx).settings.sidebar_open);
        assert!(!saved, "the setting follows the toggle");
        // Typing still goes to the editor.
        cx.simulate_input("y");
        assert_eq!(open_titles(&ws, cx), ["xy"]);
        cx.simulate_keystrokes("ctrl-b");
        cx.run_until_parked();
        assert!(cx.debug_bounds("recent-0").is_some());
    }

    fn switcher_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
        ws.read_with(cx, |ws, _| ws.quick_switcher.is_some())
    }

    /// Notes "alpha", "beta", "gamma" (newest last); only "gamma" stays open.
    fn three_notes(dir: &std::path::Path, ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
        let store = sweetpad_core::store::Store::new(dir.to_path_buf());
        std::fs::create_dir_all(store.notes_dir()).unwrap();
        for (i, title) in ["alpha", "beta", "gamma"].iter().enumerate() {
            if i > 0 {
                cx.simulate_keystrokes("ctrl-n");
            }
            cx.simulate_input(title);
            let id = ws.read_with(cx, |ws, cx| {
                ws.active_document().unwrap().read(cx).note.clone()
            });
            std::fs::write(store.plain_path(&id), title).unwrap();
            test_support::advance_clock(1000);
        }
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.close_tab(0, window, cx);
                ws.close_tab(0, window, cx);
            })
        });
        assert_eq!(open_titles(ws, cx), ["gamma"]);
    }

    #[gpui::test]
    fn ctrl_p_opens_and_enter_opens_note(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        three_notes(dir.path(), &ws, cx);
        cx.simulate_keystrokes("ctrl-p");
        assert!(switcher_open(&ws, cx));
        cx.simulate_input("ALP");
        cx.simulate_keystrokes("enter");
        assert!(!switcher_open(&ws, cx));
        assert_eq!(open_titles(&ws, cx), ["gamma", "alpha"]);
        // Focus is in the opened note, caret at the start.
        cx.simulate_input("!");
        assert_eq!(open_titles(&ws, cx), ["gamma", "!alpha"]);
    }

    #[gpui::test]
    fn arrows_pick_a_match(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        three_notes(dir.path(), &ws, cx);
        cx.simulate_keystrokes("ctrl-p");
        // Order is most recent first: gamma, beta, alpha.
        cx.simulate_keystrokes("down down down"); // stops at the last row
        cx.simulate_keystrokes("up");
        cx.simulate_keystrokes("enter");
        assert_eq!(open_titles(&ws, cx), ["gamma", "beta"]);
    }

    #[gpui::test]
    fn clicking_a_match_opens_it(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        three_notes(dir.path(), &ws, cx);
        cx.simulate_keystrokes("ctrl-p");
        cx.run_until_parked();
        let row = cx.debug_bounds("switcher-2").expect("row rendered");
        cx.simulate_click(row.center(), gpui::Modifiers::none());
        assert!(!switcher_open(&ws, cx));
        assert_eq!(open_titles(&ws, cx), ["gamma", "alpha"]);
    }

    #[gpui::test]
    fn escape_closes_switcher(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("note");
        cx.simulate_keystrokes("ctrl-p");
        cx.simulate_input("zz");
        cx.simulate_keystrokes("escape");
        assert!(!switcher_open(&ws, cx));
        // Typing goes back to the note, not the switcher.
        cx.simulate_input("s");
        assert_eq!(open_titles(&ws, cx), ["notes"]);
        // Enter with no match just closes it.
        cx.simulate_keystrokes("ctrl-p");
        cx.simulate_input("nothing matches");
        cx.simulate_keystrokes("enter");
        assert!(!switcher_open(&ws, cx));
        assert_eq!(open_titles(&ws, cx), ["notes"]);
    }

    #[gpui::test]
    fn clicking_outside_switcher_closes_it(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-p");
        cx.run_until_parked();
        // Inside the panel: stays open.
        let row = cx.debug_bounds("switcher-0").expect("row rendered");
        cx.simulate_event(gpui::MouseDownEvent {
            position: row.center(),
            button: gpui::MouseButton::Left,
            modifiers: gpui::Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        assert!(switcher_open(&ws, cx));
        cx.simulate_event(gpui::MouseUpEvent {
            position: gpui::point(gpui::px(5.), gpui::px(5.)),
            button: gpui::MouseButton::Left,
            modifiers: gpui::Modifiers::none(),
            click_count: 1,
        });
        // Outside: closes.
        cx.simulate_click(
            gpui::point(gpui::px(5.), gpui::px(300.)),
            gpui::Modifiers::none(),
        );
        assert!(!switcher_open(&ws, cx));
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.run_until_parked();
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} not rendered"));
        cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    }

    fn menu_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
        ws.read_with(cx, |ws, _| ws.menu.is_some())
    }

    fn dialog_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
        ws.read_with(cx, |ws, _| ws.dialog.is_some())
    }

    #[gpui::test]
    fn menu_opens_and_dispatches_new_note(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("one");
        click(cx, "menu-button");
        assert!(menu_open(&ws, cx));
        click(cx, "menu-item-new-note");
        assert!(!menu_open(&ws, cx));
        cx.simulate_input("two");
        assert_eq!(open_titles(&ws, cx), ["one", "two"]);
    }

    #[gpui::test]
    fn menu_keyboard_and_escape(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("one");
        click(cx, "menu-button");
        cx.simulate_keystrokes("escape");
        assert!(!menu_open(&ws, cx));
        cx.simulate_input("!");
        assert_eq!(open_titles(&ws, cx), ["one!"], "focus returns to the note");
        // First item is New note.
        click(cx, "menu-button");
        cx.simulate_keystrokes("enter");
        assert!(!menu_open(&ws, cx));
        assert_eq!(open_titles(&ws, cx).len(), 2);
    }

    #[gpui::test]
    fn move_to_trash_needs_no_question(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("bye");
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        let store = sweetpad_core::store::Store::new(dir.path().to_path_buf());
        std::fs::create_dir_all(store.notes_dir()).unwrap();
        std::fs::write(store.plain_path(&id), "bye").unwrap();

        click(cx, "menu-button");
        click(cx, "menu-item-delete-note");
        assert!(!dialog_open(&ws, cx), "it can be restored from the trash");
        assert!(open_titles(&ws, cx).is_empty());
        cx.update(|_, cx| test_support::flush_app(cx));
        assert!(!store.plain_path(&id).exists());
        assert_eq!(std::fs::read_dir(store.trash_dir()).unwrap().count(), 1);
    }

    #[gpui::test]
    fn delete_is_disabled_without_open_note(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-w");
        click(cx, "menu-button");
        click(cx, "menu-item-delete-note");
        assert!(!dialog_open(&ws, cx), "disabled rows do nothing");
        assert!(menu_open(&ws, cx), "and keep the menu open");
    }

    #[gpui::test]
    fn menu_arrows_move_between_items(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("x");
        click(cx, "menu-button");
        for _ in 0..20 {
            cx.simulate_keystrokes("down"); // stops at the last item: Move to trash
        }
        cx.simulate_keystrokes("enter");
        assert!(
            open_titles(&ws, cx).is_empty(),
            "the note went to the trash"
        );
        click(cx, "menu-button");
        cx.simulate_keystrokes("down up enter"); // back to New note
        assert!(!dialog_open(&ws, cx));
        assert_eq!(open_titles(&ws, cx).len(), 1);
    }

    #[gpui::test]
    fn list_rows_fill_their_panel(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (_ws, cx) = workspace(cx);
        cx.simulate_input("x");
        cx.run_until_parked();
        let row = cx.debug_bounds("recent-0").expect("sidebar row");
        assert!(
            row.size.width >= px(sidebar::SIDEBAR_WIDTH - 2.),
            "sidebar row is {:?} wide",
            row.size.width
        );
        cx.simulate_keystrokes("ctrl-p");
        cx.run_until_parked();
        let panel = cx.debug_bounds("switcher-panel").expect("switcher panel");
        let row = cx.debug_bounds("switcher-0").expect("switcher row");
        assert!(
            row.size.width >= panel.size.width - px(2.),
            "{row:?} in {panel:?}"
        );
        // One row: the panel hugs its content instead of filling the window.
        assert!(
            panel.size.height < px(120.),
            "panel is {:?} tall",
            panel.size.height
        );
    }

    #[gpui::test]
    fn closed_tab_drops_its_subscriptions(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("a");
        let base = ws.read_with(cx, |ws, _| ws.doc_subscriptions.len());
        for _ in 0..5 {
            cx.simulate_keystrokes("ctrl-n");
            cx.simulate_input("b");
            cx.simulate_keystrokes("ctrl-w");
        }
        assert_eq!(ws.read_with(cx, |ws, _| ws.doc_subscriptions.len()), base);
    }

    fn editor_styles(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(f32, bool)> {
        ws.read_with(cx, |ws, cx| {
            ws.tabs
                .iter()
                .map(|d| {
                    let style = d.read(cx).editor.read(cx).style();
                    (style.font_size.as_f32(), style.wrap)
                })
                .collect()
        })
    }

    fn saved_settings(cx: &mut VisualTestContext) -> sweetpad_core::settings::Settings {
        let path = cx.update(|_, cx| {
            test_support::flush_app(cx);
            app_state(cx).store.settings_path()
        });
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[gpui::test]
    fn zoom_in_out_reset_clamped(cx: &mut TestAppContext) {
        use sweetpad_core::settings::{DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-n");
        let size = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            let styles = editor_styles(ws, cx);
            assert!(styles.windows(2).all(|w| w[0] == w[1]), "all tabs agree");
            styles[0].0
        };
        assert_eq!(size(&ws, cx), DEFAULT_FONT_SIZE);
        cx.simulate_keystrokes("ctrl-=");
        assert_eq!(size(&ws, cx), DEFAULT_FONT_SIZE + 1.);
        cx.simulate_keystrokes("ctrl-+");
        assert_eq!(size(&ws, cx), DEFAULT_FONT_SIZE + 2.);
        cx.simulate_keystrokes("ctrl--");
        assert_eq!(size(&ws, cx), DEFAULT_FONT_SIZE + 1.);
        // A tab opened now gets the zoomed size too.
        cx.simulate_keystrokes("ctrl-n");
        assert_eq!(size(&ws, cx), DEFAULT_FONT_SIZE + 1.);
        assert_eq!(saved_settings(cx).font_size, DEFAULT_FONT_SIZE + 1.);
        for _ in 0..60 {
            cx.simulate_keystrokes("ctrl-=");
        }
        assert_eq!(size(&ws, cx), MAX_FONT_SIZE);
        for _ in 0..60 {
            cx.simulate_keystrokes("ctrl--");
        }
        assert_eq!(size(&ws, cx), MIN_FONT_SIZE);
        cx.simulate_keystrokes("ctrl-0");
        assert_eq!(size(&ws, cx), DEFAULT_FONT_SIZE);
        assert_eq!(saved_settings(cx).font_size, DEFAULT_FONT_SIZE);
    }

    #[gpui::test]
    fn toggle_wrap_applies_to_all_tabs_and_persists(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_keystrokes("ctrl-n");
        assert!(
            editor_styles(&ws, cx).iter().all(|s| s.1),
            "wrap is on by default"
        );
        cx.simulate_keystrokes("alt-z");
        assert!(editor_styles(&ws, cx).iter().all(|s| !s.1));
        assert!(!saved_settings(cx).word_wrap);
        cx.simulate_keystrokes("ctrl-n");
        assert!(
            editor_styles(&ws, cx).iter().all(|s| !s.1),
            "new tabs follow"
        );
        // The menu entry toggles it back.
        cx.simulate_keystrokes("ctrl-n");
        ws.update_in(cx, |ws, window, cx| ws.toggle_menu(window, cx));
        cx.run_until_parked();
        let item = cx
            .debug_bounds("menu-item-word-wrap")
            .expect("menu has word wrap");
        cx.simulate_click(item.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(editor_styles(&ws, cx).iter().all(|s| s.1));
        assert!(saved_settings(cx).word_wrap);
    }
}
