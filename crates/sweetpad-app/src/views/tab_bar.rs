//! Top bar: sidebar toggle, one tab per open note, new-note and menu buttons.

use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};

use super::workspace::Workspace;
use super::{icons, tooltip};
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
    glyph: &'static str,
    hint: &'static str,
    cx: &Context<Workspace>,
) -> gpui::Stateful<gpui::Div> {
    let c = &cx.theme().colors;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(36.))
        .h_full()
        .text_color(hsla(c.muted))
        .hover(|s| {
            s.text_color(hsla(c.foreground))
                .bg(hsla(c.tab_active_background))
        })
        .cursor_pointer()
        .tooltip(tooltip::text(hint))
        .child(icons::icon(glyph, 12.))
}

pub fn render(tabs: Vec<TabInfo>, active: usize, cx: &mut Context<Workspace>) -> impl IntoElement {
    let c = cx.theme().colors.clone();
    let tab_elements = tabs.into_iter().enumerate().map(|(ix, tab)| {
        let is_active = ix == active;
        let group: SharedString = format!("tab-{ix}").into();
        // The close button shows on the active tab and on hover; a dirty tab shows its dot
        // in the same place until hovered.
        let close = div()
            .id(ElementId::NamedInteger("close-tab".into(), ix as u64))
            .debug_selector(move || format!("close-tab-{ix}"))
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .text_color(hsla(c.muted))
            .hover(|s| {
                s.text_color(hsla(c.foreground))
                    .bg(hsla(c.tab_inactive_background))
            })
            .when(!is_active || tab.dirty, |d| {
                d.invisible().group_hover(group.clone(), |s| s.visible())
            })
            .on_click(cx.listener(move |ws, _, window, cx| {
                cx.stop_propagation();
                ws.close_tab(ix, window, cx)
            }))
            .child(icons::icon(icons::CLOSE, 9.));
        let dot = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(10.))
            .text_color(hsla(if is_active { c.accent } else { c.muted }))
            .group_hover(group.clone(), |s| s.invisible())
            .child("\u{25CF}");
        div()
            .id(ElementId::NamedInteger("tab".into(), ix as u64))
            .debug_selector(move || format!("tab-{ix}"))
            .group(group.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h_full()
            .max_w(px(220.))
            .pl(px(12.))
            .pr(px(6.))
            .border_r_1()
            .border_color(hsla(c.border))
            .bg(hsla(if is_active {
                c.tab_active_background
            } else {
                c.tab_inactive_background
            }))
            .text_color(hsla(if is_active { c.foreground } else { c.muted }))
            .when(!is_active, |d| {
                d.hover(|s| s.text_color(hsla(c.foreground)))
            })
            .cursor_pointer()
            .on_click(cx.listener(move |ws, _, window, cx| ws.activate_tab(ix, window, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |ws, _, window, cx| ws.close_tab(ix, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |ws, event: &gpui::MouseDownEvent, window, cx| {
                    ws.open_tab_menu(ix, event.position, window, cx)
                }),
            )
            .when(tab.protected, |d| {
                d.child(icons::icon(icons::LOCK, 11.).text_color(hsla(c.muted)))
            })
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(tab.title),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(18.))
                    .when(tab.dirty, |d| d.child(dot))
                    .child(close),
            )
            // Accent line drawn over the tab so titles don't shift.
            .when(is_active, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(hsla(c.accent)),
                )
            })
            .relative()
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
            icon_button("toggle-sidebar", icons::MENU, "Toggle sidebar (Ctrl+B)", cx)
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
            icon_button("new-note", icons::ADD, "New note (Ctrl+N)", cx)
                .on_click(cx.listener(|ws, _, window, cx| ws.new_note(window, cx))),
        )
        .child(
            div()
                .id("tab-strip-empty")
                .debug_selector(|| "tab-strip-empty".into())
                .flex_1()
                .h_full()
                .on_click(cx.listener(|ws, event: &gpui::ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        ws.new_note(window, cx);
                    }
                })),
        )
        .child(
            icon_button("menu", icons::MORE, "Menu", cx)
                .debug_selector(|| "menu-button".into())
                .on_click(cx.listener(|ws, _, window, cx| ws.toggle_menu(window, cx))),
        )
}
