//! A modal yes/no question. Enter confirms, Esc cancels.

use gpui::{
    Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
    px,
};

use crate::actions::{Cancel, Confirm};
use crate::theme::{ActiveTheme, hsla};

pub const DIALOG_CONTEXT: &str = "Dialog";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogEvent {
    Confirmed,
    Cancelled,
}

pub struct ConfirmDialog {
    pub title: SharedString,
    pub message: SharedString,
    pub confirm_label: SharedString,
    /// The confirm button is red (destructive action).
    pub danger: bool,
    /// False for information-only dialogs: one button, Esc and Enter both close.
    pub show_cancel: bool,
    focus_handle: FocusHandle,
}

impl EventEmitter<DialogEvent> for ConfirmDialog {}

impl Focusable for ConfirmDialog {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ConfirmDialog {
    pub fn new(
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        confirm_label: impl Into<SharedString>,
        danger: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ConfirmDialog {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        ConfirmDialog {
            title: title.into(),
            message: message.into(),
            confirm_label: confirm_label.into(),
            danger,
            show_cancel: true,
            focus_handle,
        }
    }

    /// An information dialog with a single button.
    pub fn info(mut self) -> Self {
        self.show_cancel = false;
        self
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DialogEvent::Confirmed);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DialogEvent::Cancelled);
    }
}

impl Render for ConfirmDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.theme().colors.clone();
        let button = |id: &'static str, label: SharedString| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .px(px(14.))
                .py(px(6.))
                .rounded(px(4.))
                .cursor_pointer()
                .child(label)
        };
        let confirm_color = if self.danger { c.danger } else { c.accent };
        div()
            .key_context(DIALOG_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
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
            .child(div().text_size(px(15.)).child(self.title.clone()))
            .child(div().text_color(hsla(c.muted)).child(self.message.clone()))
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .when(self.show_cancel, |d| {
                        d.child(
                            button("dialog-cancel", "Cancel".into())
                                .border_1()
                                .border_color(hsla(c.border))
                                .hover(|s| s.bg(hsla(c.tab_inactive_background)))
                                .on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(DialogEvent::Cancelled)),
                                ),
                        )
                    })
                    .child(
                        button("dialog-confirm", self.confirm_label.clone())
                            .bg(hsla(confirm_color))
                            .text_color(hsla(c.background))
                            .hover(|s| s.opacity(0.9))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DialogEvent::Confirmed))),
                    ),
            )
    }
}
