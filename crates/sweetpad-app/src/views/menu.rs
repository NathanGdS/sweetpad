//! The `⋯` popover menu. Rows dispatch actions; disabled rows show why.

use gpui::{
    Action, Context, ElementId, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    actions, div, prelude::FluentBuilder, px,
};

use crate::actions::{Cancel, Confirm};
use crate::theme::{ActiveTheme, hsla};

actions!(menu, [SelectNext, SelectPrev]);

pub const MENU_CONTEXT: &str = "Menu";
const WIDTH: f32 = 240.;

pub struct MenuItem {
    /// Stable id, used for the row's element id.
    pub id: SharedString,
    pub label: SharedString,
    pub shortcut: Option<&'static str>,
    pub action: Box<dyn Action>,
    /// `Some(why)` greys the row out and shows `why`.
    pub disabled: Option<SharedString>,
}

pub enum MenuEvent {
    Picked(Box<dyn Action>),
    Dismissed,
}

pub struct Menu {
    focus_handle: FocusHandle,
    items: Vec<MenuItem>,
    selected: Option<usize>,
}

impl EventEmitter<MenuEvent> for Menu {}

impl Focusable for Menu {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Menu {
    pub fn new(items: Vec<MenuItem>, window: &mut Window, cx: &mut Context<Self>) -> Menu {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let selected = items.iter().position(|i| i.disabled.is_none());
        Menu {
            focus_handle,
            items,
            selected,
        }
    }

    fn pick(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get(ix)
            && item.disabled.is_none()
        {
            cx.emit(MenuEvent::Picked(item.action.boxed_clone()));
        }
    }

    /// Moves the highlight to the next enabled row in `step` direction, stopping at the ends.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let enabled: Vec<usize> = (0..self.items.len())
            .filter(|&i| self.items[i].disabled.is_none())
            .collect();
        let pos = self
            .selected
            .and_then(|s| enabled.iter().position(|&i| i == s));
        let next = match (pos, forward) {
            (None, _) => enabled.first(),
            (Some(p), true) => enabled.get(p + 1).or(enabled.last()),
            (Some(p), false) => enabled.get(p.saturating_sub(1)),
        };
        self.selected = next.copied();
        cx.notify();
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.step(true, cx);
    }

    fn select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.step(false, cx);
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            self.pick(ix, cx);
        }
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(MenuEvent::Dismissed);
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.theme().colors.clone();
        let rows = self.items.iter().enumerate().map(|(ix, item)| {
            let enabled = item.disabled.is_none();
            let selected = self.selected == Some(ix);
            let id = item.id.clone();
            let selector_id = id.clone();
            div()
                .id(ElementId::Name(format!("menu-item-{id}").into()))
                .debug_selector(move || format!("menu-item-{selector_id}"))
                .px(px(12.))
                .py(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .text_color(hsla(if enabled { c.foreground } else { c.muted }))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(hsla(c.tab_inactive_background)))
                })
                .when(selected, |d| d.bg(hsla(c.tab_inactive_background)))
                .on_click(cx.listener(move |menu, _, _, cx| menu.pick(ix, cx)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(item.label.clone())
                        .when_some(item.disabled.clone(), |d, why| {
                            d.child(div().text_size(px(11.)).child(why))
                        }),
                )
                .when_some(item.shortcut, |d, keys| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(hsla(c.muted))
                            .child(keys),
                    )
                })
        });
        div()
            .key_context(MENU_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_prev))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .occlude()
            .w(px(WIDTH))
            .py(px(4.))
            .flex()
            .flex_col()
            .bg(hsla(c.background))
            .text_color(hsla(c.foreground))
            .border_1()
            .border_color(hsla(c.border))
            .rounded(px(6.))
            .shadow_lg()
            .children(rows)
    }
}
