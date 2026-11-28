//! Modal prompt for a note's name. Enter renames, Esc cancels; an empty name goes back
//! to the note's first line.

use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window,
    div, px,
};
use sweetpad_core::selection::Selection;

use super::ui_input_style;
use crate::editor::{Editor, EditorEvent, EditorMode};
use crate::theme::{ActiveTheme, hsla};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenamePromptEvent {
    Submitted(String),
    Cancelled,
}

pub struct RenamePrompt {
    field: Entity<Editor>,
    _subscription: Subscription,
}

impl EventEmitter<RenamePromptEvent> for RenamePrompt {}

impl Focusable for RenamePrompt {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl RenamePrompt {
    /// Starts with `current` selected, so typing replaces it.
    pub fn new(current: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let style = ui_input_style(cx);
        let field = cx.new(|cx| {
            let mut e = Editor::new(EditorMode::SingleLine, current, cx);
            e.set_style(style, cx);
            e.set_placeholder("First line of the note", cx);
            e.set_selection(
                Selection {
                    anchor: 0,
                    head: current.len(),
                },
                cx,
            );
            e
        });
        let sub = cx.subscribe_in(&field, window, |this, _, event, _, cx| match event {
            EditorEvent::Confirm => this.submit(cx),
            EditorEvent::Cancel => cx.emit(RenamePromptEvent::Cancelled),
            EditorEvent::Edited | EditorEvent::SelectionChanged => {}
        });
        window.focus(&field.focus_handle(cx), cx);
        RenamePrompt {
            field,
            _subscription: sub,
        }
    }

    pub fn text(&self, cx: &gpui::App) -> String {
        self.field.read(cx).text().to_string()
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let name = self.text(cx);
        cx.emit(RenamePromptEvent::Submitted(name));
    }
}

impl Render for RenamePrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.theme().colors.clone();
        let button = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .px(px(14.))
                .py(px(6.))
                .rounded(px(4.))
                .cursor_pointer()
        };
        div()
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
            .child(div().text_size(px(15.)).child("Rename note"))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(hsla(c.muted))
                    .child("Leave it empty to use the note's first line."),
            )
            .child(
                div()
                    .debug_selector(|| "rename-field".into())
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(hsla(c.accent))
                    .bg(hsla(c.background))
                    .child(self.field.clone()),
            )
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("rename-cancel")
                            .border_1()
                            .border_color(hsla(c.border))
                            .hover(|s| s.bg(hsla(c.tab_inactive_background)))
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(RenamePromptEvent::Cancelled)),
                            )
                            .child("Cancel"),
                    )
                    .child(
                        button("rename-confirm")
                            .bg(hsla(c.accent))
                            .text_color(hsla(c.background))
                            .hover(|s| s.opacity(0.9))
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)))
                            .child("Rename"),
                    ),
            )
    }
}
