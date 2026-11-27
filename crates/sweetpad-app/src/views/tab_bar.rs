//! Top bar: sidebar toggle, one tab per open note, new-note and menu buttons.

use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};

use super::workspace::Workspace;
use crate::theme::{ActiveTheme, hsla};

pub struct TabInfo {
    pub title: SharedString,
    pub protected: bool,
    /// Edits not yet written to the linked file.
    pub dirty: bool,
}

pub const TAB_BAR_HEIGHT: f32 = 34.;

fn icon_button(
    id: &'static str,
    label: &'static str,
    cx: &Context<Workspace>,
) -> gpui::Stateful<gpui::Div> {
    let c = &cx.theme().colors;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(34.))
        .h_full()
        .text_color(hsla(c.muted))
        .hover(|s| s.text_color(hsla(c.foreground)))
        .cursor_pointer()
        .child(label)
}

pub fn render(tabs: Vec<TabInfo>, active: usize, cx: &mut Context<Workspace>) -> impl IntoElement {
    let c = cx.theme().colors.clone();
    let tab_elements = tabs.into_iter().enumerate().map(|(ix, tab)| {
        let is_active = ix == active;
        let mut label = tab.title.to_string();
        if tab.protected {
            label.push_str(" 🔒");
        }
        div()
            .id(ElementId::NamedInteger("tab".into(), ix as u64))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h_full()
            .max_w(px(200.))
            .px(px(12.))
            .border_r_1()
            .border_color(hsla(c.border))
            .bg(hsla(if is_active {
                c.tab_active_background
            } else {
                c.tab_inactive_background
            }))
            .text_color(hsla(if is_active { c.foreground } else { c.muted }))
            .when(is_active, |d| d.border_t_2().border_color(hsla(c.accent)))
            .cursor_pointer()
            .on_click(cx.listener(move |ws, _, window, cx| ws.activate_tab(ix, window, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |ws, _, window, cx| ws.close_tab(ix, window, cx)),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label),
            )
            .when(tab.dirty, |d| {
                d.child(div().flex_none().text_color(hsla(c.accent)).child("●"))
            })
            .child(
                div()
                    .id(ElementId::NamedInteger("close-tab".into(), ix as u64))
                    .flex_none()
                    .px(px(2.))
                    .text_color(hsla(c.muted))
                    .hover(|s| s.text_color(hsla(c.foreground)))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        cx.stop_propagation();
                        ws.close_tab(ix, window, cx)
                    }))
                    .child("×"),
            )
    });

    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(TAB_BAR_HEIGHT))
        .bg(hsla(c.tab_inactive_background))
        .border_b_1()
        .border_color(hsla(c.border))
        .child(
            icon_button("toggle-sidebar", "☰", cx)
                .on_click(cx.listener(|ws, _, _, cx| ws.toggle_sidebar(cx))),
        )
        .child(
            div()
                .id("tabs")
                .flex()
                .h_full()
                .min_w_0()
                .overflow_x_scroll()
                .children(tab_elements),
        )
        .child(
            icon_button("new-note", "+", cx)
                .on_click(cx.listener(|ws, _, window, cx| ws.new_note(window, cx))),
        )
        .child(div().flex_1())
        .child(
            icon_button("menu", "⋯", cx)
                .debug_selector(|| "menu-button".into())
                .on_click(cx.listener(|ws, _, window, cx| ws.toggle_menu(window, cx))),
        )
}
