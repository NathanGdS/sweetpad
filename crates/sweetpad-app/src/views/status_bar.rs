//! Bottom bar: caret position and size on the left, linked path and theme on the right.

use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};
use sweetpad_core::settings::DEFAULT_FONT_SIZE;

use super::tooltip;
use super::workspace::Workspace;
use crate::actions::ZoomReset;
use crate::app_state::app_state;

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

/// Zoom as a percent of the default font size; None at 100%.
pub fn zoom_label(font_size: f32) -> Option<String> {
    let percent = (font_size / DEFAULT_FONT_SIZE * 100.).round() as i32;
    (percent != 100).then(|| format!("{percent}%"))
}

pub fn render(bar: StatusBar, cx: &mut Context<Workspace>) -> impl IntoElement {
    let theme = cx.theme();
    let c = theme.colors.clone();
    let theme_name = SharedString::from(theme.name.clone());
    let zoom = zoom_label(app_state(cx).settings.font_size);
    let link = |id: &'static str| {
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex_none()
            .px(px(6.))
            .py(px(1.))
            .rounded(px(3.))
            .cursor_pointer()
            .hover(|s| {
                s.text_color(hsla(c.foreground))
                    .bg(hsla(c.tab_active_background))
            })
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(26.))
        .pl(px(12.))
        .pr(px(6.))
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
                .gap(px(10.))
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
                            .whitespace_nowrap()
                            .child(path),
                    )
                })
                .when_some(zoom, |d, zoom| {
                    d.child(
                        link("status-zoom")
                            .tooltip(tooltip::text("Reset zoom (Ctrl+0)"))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ZoomReset), cx)
                            })
                            .child(zoom),
                    )
                })
                .child(
                    link("status-theme")
                        .tooltip(tooltip::text("Switch theme"))
                        .on_click(cx.listener(|ws, _, _, cx| ws.cycle_theme(cx)))
                        .child(theme_name),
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
