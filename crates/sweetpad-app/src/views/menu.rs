//! The `⋯` popover menu. Rows dispatch actions; disabled rows show why.

use gpui::{
    Action, Context, ElementId, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Window, actions, div, prelude::FluentBuilder, px,
};

use super::icons;
use crate::actions::{Cancel, Confirm};
use crate::theme::{ActiveTheme, hsla};

actions!(menu, [SelectNext, SelectPrev]);

pub const MENU_CONTEXT: &str = "Menu";
pub const WIDTH: f32 = 260.;
/// Where the workspace places the menu: just under the tab bar.
pub const TOP_OFFSET: f32 = super::tab_bar::TAB_BAR_HEIGHT;

pub struct MenuItem {
    /// Stable id, used for the row's element id.
    pub id: SharedString,
    pub label: SharedString,
    pub shortcut: Option<&'static str>,
    pub action: Box<dyn Action>,
    /// `Some(why)` greys the row out and shows `why`.
    pub disabled: Option<SharedString>,
    /// Drawn in the danger color (destructive action).
    pub danger: bool,
    /// Shows a check mark (the active choice of a group).
    pub checked: bool,
    /// Starts a new section: a separator line is drawn above it.
    pub section_start: bool,
}

impl MenuItem {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: impl Action,
    ) -> MenuItem {
        MenuItem {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            action: Box::new(action),
            disabled: None,
            danger: false,
            checked: false,
            section_start: false,
        }
    }

    pub fn shortcut(mut self, keys: &'static str) -> Self {
        self.shortcut = Some(keys);
        self
    }

    pub fn disabled(mut self, why: Option<SharedString>) -> Self {
        self.disabled = why;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn section(mut self) -> Self {
        self.section_start = true;
        self
    }
}

pub enum MenuEvent {
    Picked(Box<dyn Action>),
    Dismissed,
}

pub struct Menu {
    focus_handle: FocusHandle,
    items: Vec<MenuItem>,
    selected: Option<usize>,
    scroll: ScrollHandle,
    /// Distance from the window top to the menu, to fit its height in the window.
    top: f32,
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
            scroll: ScrollHandle::new(),
            top: TOP_OFFSET,
        }
    }

    /// For a menu drawn `top` pixels below the window top (a context menu).
    pub fn with_top(mut self, top: f32) -> Self {
        self.top = top;
        self
    }

    /// Child index of row `ix` in the panel (separators are children too).
    fn child_index(&self, ix: usize) -> usize {
        let separators = self.items[1..=ix.min(self.items.len().saturating_sub(1))]
            .iter()
            .filter(|i| i.section_start)
            .count();
        ix + separators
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
        if let Some(ix) = self.selected {
            self.scroll.scroll_to_item(self.child_index(ix));
        }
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Room below the menu's top, keeping a small gap above the window edge.
        let max_height = (window.viewport_size().height - px(self.top + 8.)).max(px(72.));
        let c = cx.theme().colors.clone();
        let mut separators = 0;
        let mut rows = Vec::with_capacity(self.items.len() * 2);
        for (ix, item) in self.items.iter().enumerate() {
            if item.section_start && ix > 0 {
                separators += 1;
                let n = separators;
                rows.push(
                    div()
                        .debug_selector(move || format!("menu-separator-{n}"))
                        .my(px(4.))
                        .h(px(1.))
                        .bg(hsla(c.border))
                        .into_any_element(),
                );
            }
            let enabled = item.disabled.is_none();
            let selected = self.selected == Some(ix);
            let id = item.id.clone();
            let selector_id = id.clone();
            let label_color = if !enabled {
                c.muted
            } else if item.danger {
                c.danger
            } else {
                c.foreground
            };
            let label_id = id.clone();
            let check_id = id.clone();
            rows.push(
                div()
                    .id(ElementId::Name(format!("menu-item-{id}").into()))
                    .debug_selector(move || format!("menu-item-{selector_id}"))
                    .mx(px(4.))
                    .pl(px(6.))
                    .pr(px(10.))
                    .py(px(5.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(hsla(label_color))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(hsla(c.tab_inactive_background)))
                    })
                    .when(selected, |d| d.bg(hsla(c.tab_inactive_background)))
                    .on_click(cx.listener(move |menu, _, _, cx| menu.pick(ix, cx)))
                    .child(
                        div()
                            .w(px(14.))
                            .flex_none()
                            .text_color(hsla(c.accent))
                            .when(item.checked, |d| {
                                d.child(
                                    icons::icon(icons::CHECK, 11.)
                                        .debug_selector(move || format!("menu-checked-{check_id}")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .when(item.danger, |d| {
                                d.debug_selector(move || format!("menu-danger-{label_id}"))
                            })
                            .child(item.label.clone())
                            .when_some(item.disabled.clone(), |d, why| {
                                d.child(div().text_size(px(11.)).child(why))
                            }),
                    )
                    .when_some(item.shortcut, |d, keys| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(hsla(c.muted))
                                .child(keys),
                        )
                    })
                    .into_any_element(),
            );
        }
        div()
            .id("menu-panel")
            .debug_selector(|| "menu-panel".into())
            .key_context(MENU_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_prev))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .occlude()
            .w(px(WIDTH))
            .max_h(max_height)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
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
