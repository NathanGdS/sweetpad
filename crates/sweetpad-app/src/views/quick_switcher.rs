//! Ctrl+P: type to filter notes by title, Enter opens.

use gpui::{
    AppContext, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, UniformListScrollHandle, Window, actions, div, prelude::FluentBuilder, px,
    uniform_list,
};
use sweetpad_core::ids::NoteId;
use sweetpad_core::index::NoteMeta;

use super::{icons, sidebar, ui_input_style};
use crate::app_state::app_state;
use crate::editor::{Editor, EditorEvent, EditorMode};
use crate::theme::{ActiveTheme, hsla};

actions!(quick_switcher, [SelectNext, SelectPrev]);

pub const QUICK_SWITCHER_CONTEXT: &str = "QuickSwitcher";
const ROW_HEIGHT: f32 = 40.;
const VISIBLE_ROWS: usize = 8;
const WIDTH: f32 = 440.;

/// Notes whose shown title contains `query` (case-insensitive, trimmed), in the given order.
/// A protected note matches on "Protected note", never on its real title.
pub fn filter_notes(notes: &[NoteMeta], query: &str) -> Vec<NoteId> {
    let query = query.trim().to_lowercase();
    notes
        .iter()
        .filter(|meta| query.is_empty() || sidebar::row_title(meta).to_lowercase().contains(&query))
        .map(|meta| meta.id.clone())
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickSwitcherEvent {
    Open(NoteId),
    Dismissed,
}

pub struct QuickSwitcher {
    query: Entity<Editor>,
    notes: Vec<NoteMeta>,
    matches: Vec<NoteId>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<QuickSwitcherEvent> for QuickSwitcher {}

impl Focusable for QuickSwitcher {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl QuickSwitcher {
    /// `notes` in the order to show them (most recent first).
    pub fn new(notes: Vec<NoteMeta>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let style = ui_input_style(cx);
        let query = cx.new(|cx| {
            let mut editor = Editor::new(EditorMode::SingleLine, "", cx);
            editor.set_style(style, cx);
            editor.set_placeholder("Search notes", cx);
            editor
        });
        let subscription = cx.subscribe(&query, |this, _, event, cx| match event {
            EditorEvent::Edited => this.refilter(cx),
            EditorEvent::Confirm => this.confirm(cx),
            EditorEvent::Cancel => cx.emit(QuickSwitcherEvent::Dismissed),
            EditorEvent::SelectionChanged => {}
        });
        window.focus(&query.focus_handle(cx), cx);
        let matches = filter_notes(&notes, "");
        QuickSwitcher {
            query,
            notes,
            matches,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            _subscription: subscription,
        }
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).text().to_string();
        self.matches = filter_notes(&self.notes, &query);
        self.select(0, cx);
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix.min(self.matches.len().saturating_sub(1));
        self.scroll
            .scroll_to_item(self.selected, gpui::ScrollStrategy::Top);
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        match self.matches.get(self.selected) {
            Some(id) => cx.emit(QuickSwitcherEvent::Open(id.clone())),
            None => cx.emit(QuickSwitcherEvent::Dismissed),
        }
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.select(self.selected + 1, cx);
    }

    fn select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.select(self.selected.saturating_sub(1), cx);
    }
}

impl Render for QuickSwitcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.theme().colors.clone();
        let rows = self.matches.len();
        let list = uniform_list(
            "switcher-rows",
            rows,
            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                let c = cx.theme().colors.clone();
                let now = app_state(cx).now();
                range
                    .filter_map(|ix| {
                        let id = this.matches.get(ix)?;
                        let meta = this.notes.iter().find(|m| &m.id == id)?.clone();
                        Some((ix, meta))
                    })
                    .map(|(ix, meta)| {
                        let selected = ix == this.selected;
                        let id = meta.id.clone();
                        let title = sidebar::row_title(&meta);
                        let protected = meta.protected;
                        div()
                            .id(ElementId::NamedInteger("switcher-row".into(), ix as u64))
                            .debug_selector(move || format!("switcher-{ix}"))
                            .w_full()
                            .h(px(ROW_HEIGHT))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .cursor_pointer()
                            .when(selected, |d| d.bg(hsla(c.editor_selection)))
                            .hover(|s| s.bg(hsla(c.tab_active_background)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(QuickSwitcherEvent::Open(id.clone()))
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(title),
                                    )
                                    .when(protected, |d| {
                                        d.child(
                                            icons::icon(icons::LOCK, 11.).text_color(hsla(c.muted)),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .text_color(hsla(c.muted))
                                    .child(sidebar::relative_time(now, meta.updated)),
                            )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .h(px(ROW_HEIGHT * rows.min(VISIBLE_ROWS) as f32));

        div()
            .key_context(QUICK_SWITCHER_CONTEXT)
            .debug_selector(|| "switcher-panel".into())
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_prev))
            .occlude()
            .w(px(WIDTH))
            .flex()
            .flex_col()
            .bg(hsla(c.background))
            .text_color(hsla(c.foreground))
            .border_1()
            .border_color(hsla(c.border))
            .rounded(px(6.))
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(9.))
                    .border_b_1()
                    .border_color(hsla(c.border))
                    .child(icons::icon(icons::SEARCH, 12.).text_color(hsla(c.muted)))
                    .child(div().flex_1().min_w_0().child(self.query.clone())),
            )
            .child(list)
            .when(rows == 0, |d| {
                d.child(
                    div()
                        .debug_selector(|| "switcher-empty".into())
                        .px(px(12.))
                        .py(px(10.))
                        .text_color(hsla(c.muted))
                        .child("No matching notes"),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sweetpad_core::ids::NoteId;
    use sweetpad_core::index::NoteMeta;

    fn meta(title: Option<&str>, protected: bool) -> NoteMeta {
        let mut m = NoteMeta::new(NoteId::generate(), 0, title.map(String::from));
        m.protected = protected;
        m
    }

    #[test]
    fn filter_table() {
        let notes = vec![
            meta(Some("Groceries"), false),
            meta(Some("Meeting notes"), false),
            meta(Some("secret plans"), true),
            meta(None, false),
            meta(Some("ÉCOLE"), false),
        ];
        let ids =
            |ixs: &[usize]| -> Vec<NoteId> { ixs.iter().map(|&i| notes[i].id.clone()).collect() };
        let cases: &[(&str, &[usize])] = &[
            ("", &[0, 1, 2, 3, 4]),
            ("gro", &[0]),
            ("NOTES", &[1]),
            ("o", &[0, 1, 2, 4]), // "Protected note" matches, "Untitled" doesn't
            ("secret", &[]),      // a protected note's real title is never searched
            ("protected", &[2]),
            ("untitled", &[3]),
            ("école", &[4]),
            ("  gro  ", &[0]), // surrounding spaces are ignored
            ("zzz", &[]),
        ];
        for (query, want) in cases {
            assert_eq!(filter_notes(&notes, query), ids(want), "query {query:?}");
        }
    }
}
