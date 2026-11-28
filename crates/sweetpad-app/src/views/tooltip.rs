//! Small hover hint for icon buttons.

use gpui::{
    AnyView, App, AppContext, Context, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, px,
};

use super::{UI_FONT, UI_TEXT_SIZE};
use crate::theme::{ActiveTheme, hsla};

pub struct Tooltip {
    text: SharedString,
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = &cx.theme().colors;
        div()
            .font_family(UI_FONT)
            .text_size(UI_TEXT_SIZE - px(1.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .border_1()
            .border_color(hsla(c.border))
            .bg(hsla(c.background))
            .text_color(hsla(c.foreground))
            .shadow_md()
            .child(self.text.clone())
    }
}

/// Builder for `.tooltip(...)` showing `text`.
pub fn text(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Tooltip { text: text.clone() }).into()
}
