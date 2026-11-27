//! Bottom bar: caret position and size on the left, linked path and theme on the right.

use gpui::{
    App, IntoElement, ParentElement, SharedString, Styled, div, prelude::FluentBuilder, px,
};

use crate::theme::{ActiveTheme, hsla};

pub struct StatusBar {
    pub position: SharedString,
    pub path: Option<SharedString>,
    pub notice: Option<SharedString>,
}

/// `Ln 2, Col 5 · 120 chars` (lines and columns count from 1, columns in chars).
pub fn position_text(line: usize, col: usize, chars: usize) -> String {
    let unit = if chars == 1 { "char" } else { "chars" };
    format!("Ln {}, Col {} · {} {}", line + 1, col + 1, chars, unit)
}

pub fn render(bar: StatusBar, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let c = &theme.colors;
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(26.))
        .px(px(12.))
        .gap(px(16.))
        .bg(hsla(c.status_bar_background))
        .border_t_1()
        .border_color(hsla(c.border))
        .text_color(hsla(c.muted))
        .text_size(px(12.))
        .child(div().flex_none().child(bar.position))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .min_w_0()
                .when_some(bar.notice, |d, notice| {
                    d.child(div().text_color(hsla(c.danger)).child(notice))
                })
                .when_some(bar.path, |d, path| {
                    d.child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(path),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .child(SharedString::from(theme.name.clone())),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_text_counts_from_one() {
        assert_eq!(position_text(0, 0, 0), "Ln 1, Col 1 · 0 chars");
        assert_eq!(position_text(1, 1, 1), "Ln 2, Col 2 · 1 char");
    }
}
