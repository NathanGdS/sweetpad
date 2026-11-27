//! Left panel listing recent notes.

use gpui::{App, IntoElement, ParentElement, Styled, div, px};

use crate::theme::{ActiveTheme, hsla};

pub const SIDEBAR_WIDTH: f32 = 240.;

/// The panel frame with its heading; the list goes in `content`.
pub fn frame(content: impl IntoElement, cx: &App) -> gpui::Div {
    let c = &cx.theme().colors;
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .bg(hsla(c.sidebar_background))
        .border_r_1()
        .border_color(hsla(c.border))
        .child(
            div()
                .px(px(12.))
                .pt(px(10.))
                .pb(px(6.))
                .text_size(px(11.))
                .text_color(hsla(c.muted))
                .child("Recent"),
        )
        .child(div().flex_1().min_h_0().child(content))
}
