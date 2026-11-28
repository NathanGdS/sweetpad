//! Modal prompt for setting, changing or removing a note's password.

use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, actions, div, prelude::FluentBuilder, px,
};

use super::ui_input_style;
use crate::editor::{Editor, EditorEvent, EditorMode};
use crate::theme::{ActiveTheme, hsla};

actions!(password_prompt, [NextField]);

pub const PASSWORD_PROMPT_CONTEXT: &str = "PasswordPrompt";
pub const RECOVERY_WARNING: &str = "If you forget this password, the note can't be recovered.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    /// Setting a password on a plain note (new + confirm).
    Protect,
    /// Unlocking or removing protection (current password only).
    Unlock,
    /// Removing protection (current password only).
    Unprotect,
    /// Changing an existing password (current + new + confirm).
    ChangePassword,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordPromptEvent {
    Submitted {
        current: Option<String>,
        new_password: String,
    },
    Cancelled,
}

pub struct PasswordPrompt {
    kind: PromptKind,
    fields: Vec<(&'static str, Entity<Editor>)>,
    active_field: usize,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PasswordPromptEvent> for PasswordPrompt {}

impl Focusable for PasswordPrompt {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.fields[self.active_field].1.focus_handle(cx)
    }
}

impl PasswordPrompt {
    pub fn new(kind: PromptKind, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let labels: &[&'static str] = match kind {
            PromptKind::Protect => &["Password", "Confirm password"],
            PromptKind::Unlock | PromptKind::Unprotect => &["Password"],
            PromptKind::ChangePassword => &["Current password", "New password", "Confirm password"],
        };
        let style = ui_input_style(cx);
        let mut fields = Vec::with_capacity(labels.len());
        let mut subs = Vec::with_capacity(labels.len());
        for (ix, &label) in labels.iter().enumerate() {
            let editor = cx.new(|cx| {
                let mut e = Editor::new(EditorMode::Password, "", cx);
                e.set_style(style.clone(), cx);
                e
            });
            let sub = cx.subscribe_in(
                &editor,
                window,
                move |this, _, event, window, cx| match event {
                    EditorEvent::Edited => {
                        this.active_field = ix;
                        this.error = None;
                        cx.notify();
                    }
                    EditorEvent::Confirm => this.on_enter(ix, window, cx),
                    EditorEvent::Cancel => cx.emit(PasswordPromptEvent::Cancelled),
                    EditorEvent::SelectionChanged => {
                        this.active_field = ix;
                    }
                },
            );
            fields.push((label, editor));
            subs.push(sub);
        }
        window.focus(&fields[0].1.focus_handle(cx), cx);
        PasswordPrompt {
            kind,
            fields,
            active_field: 0,
            error: None,
            _subscriptions: subs,
        }
    }

    pub fn set_error(
        &mut self,
        msg: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = Some(msg.into());
        self.fields[0].1.update(cx, |e, cx| e.set_text("", cx));
        self.active_field = 0;
        window.focus(&self.fields[0].1.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn on_enter(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix + 1 < self.fields.len() {
            self.active_field = ix + 1;
            window.focus(&self.fields[self.active_field].1.focus_handle(cx), cx);
            cx.notify();
        } else {
            self.submit(cx);
        }
    }

    fn next_field(&mut self, _: &NextField, window: &mut Window, cx: &mut Context<Self>) {
        self.active_field = (self.active_field + 1) % self.fields.len();
        window.focus(&self.fields[self.active_field].1.focus_handle(cx), cx);
        cx.notify();
    }

    fn all_non_empty(&self, cx: &gpui::App) -> bool {
        self.fields
            .iter()
            .all(|(_, e)| !e.read(cx).text().is_empty())
    }

    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.all_non_empty(cx) {
            return;
        }
        match self.kind {
            PromptKind::Protect => {
                let pw = self.fields[0].1.read(cx).text().to_string();
                let confirm = self.fields[1].1.read(cx).text().to_string();
                if pw != confirm {
                    self.error = Some("Passwords don't match.".into());
                    cx.notify();
                    return;
                }
                cx.emit(PasswordPromptEvent::Submitted {
                    current: None,
                    new_password: pw,
                });
            }
            PromptKind::Unlock | PromptKind::Unprotect => {
                let pw = self.fields[0].1.read(cx).text().to_string();
                cx.emit(PasswordPromptEvent::Submitted {
                    current: Some(pw.clone()),
                    new_password: pw,
                });
            }
            PromptKind::ChangePassword => {
                let current = self.fields[0].1.read(cx).text().to_string();
                let pw = self.fields[1].1.read(cx).text().to_string();
                let confirm = self.fields[2].1.read(cx).text().to_string();
                if pw != confirm {
                    self.error = Some("Passwords don't match.".into());
                    cx.notify();
                    return;
                }
                cx.emit(PasswordPromptEvent::Submitted {
                    current: Some(current),
                    new_password: pw,
                });
            }
        }
    }
}

impl Render for PasswordPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.theme().colors.clone();
        let (title, confirm_label, show_warning) = match self.kind {
            PromptKind::Protect => ("Protect note", "Protect", true),
            PromptKind::Unlock => ("Unlock note", "Unlock", false),
            PromptKind::Unprotect => ("Remove protection", "Remove protection", false),
            PromptKind::ChangePassword => ("Change password", "Change password", true),
        };
        let can_submit = self.all_non_empty(cx);
        let field_rows = self.fields.iter().enumerate().map(|(ix, (label, editor))| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(hsla(c.muted))
                        .child(*label),
                )
                .child(
                    div()
                        .debug_selector(move || format!("password-field-{ix}"))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(hsla(c.border))
                        .bg(hsla(c.background))
                        .child(editor.clone()),
                )
        });

        div()
            .key_context(PASSWORD_PROMPT_CONTEXT)
            .on_action(cx.listener(Self::next_field))
            .occlude()
            .w(px(380.))
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .bg(hsla(c.background))
            .text_color(hsla(c.foreground))
            .border_1()
            .border_color(hsla(c.border))
            .rounded(px(8.))
            .shadow_lg()
            .child(div().text_size(px(15.)).child(title))
            .when(show_warning, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(hsla(c.muted))
                        .child(RECOVERY_WARNING),
                )
            })
            .children(field_rows)
            .when_some(self.error.clone(), |d, err| {
                d.child(
                    div()
                        .debug_selector(|| "password-error".into())
                        .text_size(px(12.))
                        .text_color(hsla(c.danger))
                        .child(err),
                )
            })
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("password-cancel")
                            .debug_selector(|| "password-cancel".into())
                            .px(px(14.))
                            .py(px(6.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(hsla(c.border))
                            .hover(|s| s.bg(hsla(c.tab_inactive_background)))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(PasswordPromptEvent::Cancelled)),
                            )
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("password-confirm")
                            .debug_selector(|| "password-confirm".into())
                            .px(px(14.))
                            .py(px(6.))
                            .rounded(px(4.))
                            .bg(hsla(c.accent))
                            .text_color(hsla(c.background))
                            .when(!can_submit, |d| d.opacity(0.5))
                            .when(can_submit, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.opacity(0.9))
                                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx)))
                            })
                            .child(confirm_label),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use crate::actions::{ChangePassword, LockNote, ProtectNote, UnprotectNote};
    use crate::document::Protection;
    use crate::persistence::{AUTOSAVE_DEBOUNCE, flush_all};
    use crate::test_support;
    use crate::views::sidebar;
    use crate::views::workspace::Workspace;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::time::Duration;
    use sweetpad_core::crypto::open;
    use sweetpad_core::store::Store;

    fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.executor().allow_parking();
        let (ws, cx) = cx.add_window_view(Workspace::new);
        cx.run_until_parked();
        (ws, cx)
    }

    fn protect_active(ws: &Entity<Workspace>, pw: &str, cx: &mut VisualTestContext) {
        ws.update_in(cx, |ws, window, cx| {
            ws.open_protect_prompt(window, cx);
        });
        cx.run_until_parked();
        cx.simulate_input(pw);
        cx.simulate_keystrokes("enter");
        cx.simulate_input(pw);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| test_support::flush_app(cx));
    }

    #[gpui::test]
    fn protect_writes_sealed_and_removes_plain(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Top secret diary\nentry 1");
        cx.update(|_, cx| assert!(flush_all(cx)));
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        assert!(store.plain_path(&id).exists());

        protect_active(&ws, "hunter2", cx);

        assert!(!store.plain_path(&id).exists(), "plain .txt is wiped");
        assert!(store.sealed_path(&id).exists(), "sealed .spad exists");
        let sealed = store.read_sealed(&id).unwrap();
        let (decrypted, _) = open("hunter2", &sealed).unwrap();
        assert_eq!(decrypted, "Top secret diary\nentry 1");

        let index = store.load_index();
        let meta = index.get(&id).unwrap();
        assert!(meta.protected);
        assert_eq!(
            meta.title, None,
            "index never stores a protected note's title"
        );
    }

    #[gpui::test]
    fn mismatched_passwords_show_error(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("hello");
        ws.update_in(cx, |ws, window, cx| ws.open_protect_prompt(window, cx));
        cx.run_until_parked();
        cx.simulate_input("first");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("second");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        let err = ws.read_with(cx, |ws, cx| {
            ws.password_prompt
                .as_ref()
                .and_then(|(p, _)| p.read(cx).error().map(String::from))
        });
        assert_eq!(err.as_deref(), Some("Passwords don't match."));
    }

    #[gpui::test]
    fn autosave_of_protected_note_stays_encrypted(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("initial secret");
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        protect_active(&ws, "pw123", cx);
        let before = store.read_sealed(&id).unwrap();

        cx.simulate_input(" more secret words");
        cx.executor()
            .advance_clock(AUTOSAVE_DEBOUNCE + Duration::from_millis(10));
        cx.run_until_parked();
        cx.update(|_, cx| test_support::flush_app(cx));

        assert!(!store.plain_path(&id).exists());
        let after = store.read_sealed(&id).unwrap();
        assert_ne!(before, after);
        assert!(
            !after
                .windows(b"more secret words".len())
                .any(|w| w == b"more secret words"),
            "no plaintext bytes on disk"
        );
        let (text, _) = open("pw123", &after).unwrap();
        assert_eq!(text, "initial secret more secret words");
    }

    #[gpui::test]
    fn protected_note_restores_locked(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let id = {
            let (ws, cx) = workspace(cx);
            cx.simulate_input("Classified title\nbody");
            let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
            protect_active(&ws, "open-sesame", cx);
            cx.update(|_, cx| assert!(flush_all(cx)));
            id
        };
        let (ws, cx) = workspace(cx);
        let (locked, editor_text, title) = ws.read_with(cx, |ws, cx| {
            let d = ws.tabs[0].read(cx);
            assert_eq!(d.note, id);
            (
                d.protection.is_locked(),
                d.editor.read(cx).text().to_string(),
                d.title(cx).to_string(),
            )
        });
        assert!(locked);
        assert!(editor_text.is_empty());
        assert_eq!(title, "Protected note");
    }

    #[gpui::test]
    fn unlock_with_right_password(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Vault title\ncontents");
        protect_active(&ws, "secret-key", cx);
        cx.dispatch_action(LockNote);
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).protection.is_locked()));

        // Focus is in the unlock input; type password and press Enter.
        cx.simulate_input("secret-key");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        let (locked, text, title) = ws.read_with(cx, |ws, cx| {
            let d = ws.tabs[0].read(cx);
            (
                d.protection.is_locked(),
                d.editor.read(cx).text().to_string(),
                d.title(cx).to_string(),
            )
        });
        assert!(!locked);
        assert_eq!(text, "Vault title\ncontents");
        assert_eq!(title, "Vault title");
    }

    #[gpui::test]
    fn unlock_with_wrong_password_shows_error(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Vault");
        protect_active(&ws, "right-pw", cx);
        cx.dispatch_action(LockNote);
        cx.run_until_parked();

        cx.simulate_input("wrong-pw");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        let (locked, err, field_text) = ws.read_with(cx, |ws, cx| {
            let d = ws.tabs[0].read(cx);
            (
                d.protection.is_locked(),
                d.unlock_error.as_ref().map(|s| s.to_string()),
                d.unlock_input.read(cx).text().to_string(),
            )
        });
        assert!(locked);
        assert_eq!(err.as_deref(), Some("Wrong password."));
        assert!(
            field_text.is_empty(),
            "password field cleared after wrong attempt"
        );
    }

    #[gpui::test]
    fn lock_clears_text_from_memory(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Sensitive data");
        protect_active(&ws, "pw", cx);

        cx.dispatch_action(LockNote);
        cx.run_until_parked();

        ws.read_with(cx, |ws, cx| {
            let d = ws.tabs[0].read(cx);
            assert!(matches!(d.protection, Protection::Locked));
            assert!(d.editor.read(cx).text().is_empty());
            assert_eq!(d.char_count(), 0);
        });
    }

    #[gpui::test]
    fn unprotect_restores_plain_file(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Restored title\nbody");
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        protect_active(&ws, "pw", cx);
        assert!(store.sealed_path(&id).exists());

        cx.dispatch_action(UnprotectNote);
        cx.run_until_parked();
        cx.simulate_input("pw");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| test_support::flush_app(cx));

        assert!(!store.sealed_path(&id).exists(), "sealed .spad wiped");
        assert_eq!(
            store.read_plain(&id).unwrap(),
            "Restored title\nbody",
            "plain .txt restored"
        );
        let meta = store.load_index().get(&id).unwrap().clone();
        assert!(!meta.protected);
        assert_eq!(meta.title.as_deref(), Some("Restored title"));
    }

    #[gpui::test]
    fn protect_keeps_the_plain_copy_when_the_sealed_write_fails(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Only copy of this");
        cx.update(|_, cx| assert!(flush_all(cx)));
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        // A folder where the .spad goes: the sealed write fails.
        std::fs::create_dir(store.sealed_path(&id)).unwrap();

        protect_active(&ws, "pw", cx);

        assert_eq!(
            store.read_plain(&id).unwrap(),
            "Only copy of this",
            "the plain copy survives a failed sealed write"
        );
    }

    #[gpui::test]
    fn unprotect_keeps_the_sealed_copy_when_the_plain_write_fails(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Sealed only");
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        protect_active(&ws, "pw", cx);
        assert!(store.sealed_path(&id).exists());
        std::fs::create_dir(store.plain_path(&id)).unwrap();

        cx.dispatch_action(UnprotectNote);
        cx.run_until_parked();
        cx.simulate_input("pw");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| test_support::flush_app(cx));

        let sealed = store.read_sealed(&id).expect("the .spad survives");
        assert_eq!(open("pw", &sealed).unwrap().0, "Sealed only");
    }

    #[gpui::test]
    fn change_password_old_fails_new_works(cx: &mut TestAppContext) {
        let dir = test_support::init(cx);
        let store = Store::new(dir.path().to_path_buf());
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Rekeyed text");
        let id = ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).note.clone());
        protect_active(&ws, "old-pw", cx);

        cx.dispatch_action(ChangePassword);
        cx.run_until_parked();
        cx.simulate_input("old-pw");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("new-pw");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("new-pw");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| test_support::flush_app(cx));

        let sealed = store.read_sealed(&id).unwrap();
        assert!(open("old-pw", &sealed).is_err());
        assert_eq!(open("new-pw", &sealed).unwrap().0, "Rekeyed text");
    }

    #[gpui::test]
    fn locked_title_is_generic_everywhere(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx);
        let (ws, cx) = workspace(cx);
        cx.simulate_input("Real secret title");
        protect_active(&ws, "pw", cx);

        // While unlocked, real title is shown in tab/recents/switcher from memory.
        assert_eq!(
            ws.read_with(cx, |ws, cx| ws.tabs[0].read(cx).title(cx).to_string()),
            "Real secret title"
        );
        assert_eq!(
            ws.read_with(cx, |ws, cx| ws.display_recents(cx)[0].title.clone()),
            Some("Real secret title".into())
        );

        // Once locked, everywhere shows "Protected note".
        cx.dispatch_action(LockNote);
        cx.run_until_parked();
        ws.read_with(cx, |ws, cx| {
            assert_eq!(ws.tabs[0].read(cx).title(cx), "Protected note");
            let recents = ws.display_recents(cx);
            assert!(recents[0].protected);
            assert_eq!(recents[0].title, None);
            assert_eq!(sidebar::row_title(&recents[0]), "Protected note");
        });
        let _ = ProtectNote;
    }
}
