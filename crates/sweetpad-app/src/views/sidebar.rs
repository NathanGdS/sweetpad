//! Left panel: recent notes (newest first), or the trash.

use chrono::{DateTime, Datelike, FixedOffset, Local, Offset, TimeZone, Utc};
use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
    px, uniform_list,
};
use sweetpad_core::index::NoteMeta;

use super::workspace::Workspace;
use super::{icons, tooltip};
use crate::app_state::app_state;
use crate::theme::{ActiveTheme, hsla};

pub const SIDEBAR_WIDTH: f32 = 240.;
const ROW_HEIGHT: f32 = 44.;

/// Which list the sidebar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarView {
    #[default]
    Recent,
    Trash,
}

/// What a row shows as the title. A protected note's title is never stored.
pub fn row_title(meta: &NoteMeta) -> SharedString {
    if meta.protected {
        "Protected note".into()
    } else {
        meta.label()
            .filter(|t| !t.is_empty())
            .unwrap_or("Untitled")
            .to_string()
            .into()
    }
}

/// "Deleted just now", "Deleted 5 min ago", "Deleted 3 h ago", "Deleted yesterday",
/// "Deleted 12 Nov" in local time.
pub fn deleted_label(now_ms: i64, then_ms: i64) -> String {
    let offset = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .map_or(0, |t| t.offset().fix().local_minus_utc());
    deleted_label_in(now_ms, then_ms, offset)
}

/// [`deleted_label`] at a fixed UTC offset (seconds east of UTC).
pub fn deleted_label_in(now_ms: i64, then_ms: i64, offset_secs: i32) -> String {
    let when = relative_time_in(now_ms, then_ms, offset_secs);
    if when.ends_with(" min") || when.ends_with(" h") {
        format!("Deleted {when} ago")
    } else {
        format!("Deleted {when}")
    }
}

/// "just now", "5 min", "3 h", "yesterday", "12 Nov", or "12 Nov 2025" in local time.
pub fn relative_time(now_ms: i64, then_ms: i64) -> String {
    let offset = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .map_or(0, |t| t.offset().fix().local_minus_utc());
    relative_time_in(now_ms, then_ms, offset)
}

/// [`relative_time`] at a fixed UTC offset (seconds east of UTC).
pub fn relative_time_in(now_ms: i64, then_ms: i64, offset_secs: i32) -> String {
    let ago = now_ms - then_ms;
    if ago < 60_000 {
        return "just now".into();
    }
    if ago < 3_600_000 {
        return format!("{} min", ago / 60_000);
    }
    let tz = FixedOffset::east_opt(offset_secs).unwrap_or(FixedOffset::east_opt(0).unwrap());
    let local = |ms: i64| -> Option<DateTime<FixedOffset>> {
        Utc.timestamp_millis_opt(ms)
            .single()
            .map(|t| t.with_timezone(&tz))
    };
    let (Some(now), Some(then)) = (local(now_ms), local(then_ms)) else {
        return String::new();
    };
    let (today, day) = (now.date_naive(), then.date_naive());
    if day == today {
        format!("{} h", ago / 3_600_000)
    } else if today.pred_opt() == Some(day) {
        "yesterday".into()
    } else if day.year() == today.year() {
        then.format("%-d %b").to_string()
    } else {
        then.format("%-d %b %Y").to_string()
    }
}

/// The panel: `recents` recent notes with the trash entry (`trashed` notes) at the
/// bottom, or the trash view.
pub fn render(
    view: SidebarView,
    recents: usize,
    trashed: usize,
    cx: &mut Context<Workspace>,
) -> gpui::Div {
    match view {
        SidebarView::Recent => render_recent(recents, trashed, cx),
        SidebarView::Trash => render_trash(trashed, cx),
    }
}

fn render_recent(recents: usize, trashed: usize, cx: &mut Context<Workspace>) -> gpui::Div {
    let c = cx.theme().colors.clone();
    let list = uniform_list(
        "recents",
        recents,
        cx.processor(|ws, range: std::ops::Range<usize>, _window, cx| {
            let c = cx.theme().colors.clone();
            let now = app_state(cx).now();
            let active = ws.active_document().map(|d| d.read(cx).note.clone());
            range
                .filter_map(|ix| ws.recents.get(ix).map(|meta| (ix, meta.clone())))
                .map(|(ix, meta)| {
                    let is_active = active.as_ref() == Some(&meta.id);
                    let id = meta.id.clone();
                    let menu_id = meta.id.clone();
                    let title = ws
                        .unlocked_title(&meta.id, cx)
                        .unwrap_or_else(|| row_title(&meta));
                    let protected = meta.protected;
                    div()
                        .id(ElementId::NamedInteger("recent".into(), ix as u64))
                        .debug_selector(move || format!("recent-{ix}"))
                        .w_full()
                        .h(px(ROW_HEIGHT))
                        .relative()
                        .px(px(12.))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(px(1.))
                        .cursor_pointer()
                        .when(is_active, |d| {
                            // Indicator drawn over the row so the text stays aligned.
                            d.bg(hsla(c.tab_active_background)).child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px(8.))
                                    .bottom(px(8.))
                                    .w(px(3.))
                                    .rounded_r(px(2.))
                                    .bg(hsla(c.accent)),
                            )
                        })
                        .hover(|s| s.bg(hsla(c.tab_active_background)))
                        .on_click(
                            cx.listener(move |ws, _, window, cx| ws.open_note(&id, window, cx)),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |ws, event: &MouseDownEvent, window, cx| {
                                ws.open_note_menu(menu_id.clone(), event.position, window, cx)
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w_0()
                                .text_color(hsla(c.foreground))
                                .when(protected, |d| {
                                    d.child(icons::icon(icons::LOCK, 11.).text_color(hsla(c.muted)))
                                })
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(title),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(hsla(c.muted))
                                .child(relative_time(now, meta.updated)),
                        )
                })
                .collect::<Vec<_>>()
        }),
    )
    .size_full();
    let content = if recents == 0 {
        empty_state(
            "sidebar-empty",
            "No notes yet",
            "Press Ctrl+N to start one.",
            &c,
        )
    } else {
        list.into_any_element()
    };
    let heading = div()
        .px(px(12.))
        .pt(px(12.))
        .pb(px(6.))
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(hsla(c.muted))
        .child("Recent notes");
    frame(heading.into_any_element(), content, &c).child(trash_entry(trashed, cx))
}

/// The bottom row that opens the trash.
fn trash_entry(count: usize, cx: &mut Context<Workspace>) -> impl IntoElement {
    let c = cx.theme().colors.clone();
    div()
        .id("sidebar-trash")
        .debug_selector(|| "sidebar-trash".into())
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(34.))
        .px(px(12.))
        .border_t_1()
        .border_color(hsla(c.border))
        .text_color(hsla(c.muted))
        .cursor_pointer()
        .hover(|s| {
            s.text_color(hsla(c.foreground))
                .bg(hsla(c.tab_active_background))
        })
        .on_click(cx.listener(|ws, _, _, cx| ws.show_trash(cx)))
        .child(icons::icon(icons::TRASH, 12.))
        .child(div().flex_1().child("Trash"))
        .when(count > 0, |d| {
            d.child(
                div()
                    .debug_selector(move || format!("sidebar-trash-count-{count}"))
                    .text_size(px(11.))
                    .child(count.to_string()),
            )
        })
}

fn render_trash(count: usize, cx: &mut Context<Workspace>) -> gpui::Div {
    let c = cx.theme().colors.clone();
    let list = uniform_list(
        "trash",
        count,
        cx.processor(|ws, range: std::ops::Range<usize>, _window, cx| {
            let c = cx.theme().colors.clone();
            let now = app_state(cx).now();
            range
                .filter_map(|ix| ws.trash.get(ix).map(|t| (ix, t.clone())))
                .map(|(ix, entry)| {
                    let title = row_title(&entry.meta);
                    let title_selector = format!("trash-title-{ix}-{title}");
                    let (menu_id, restore_id, delete_id) = (
                        entry.meta.id.clone(),
                        entry.meta.id.clone(),
                        entry.meta.id.clone(),
                    );
                    div()
                        .id(ElementId::NamedInteger("trash-row".into(), ix as u64))
                        .debug_selector(move || format!("trash-row-{ix}"))
                        .w_full()
                        .h(px(ROW_HEIGHT))
                        .pl(px(12.))
                        .pr(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .hover(|s| s.bg(hsla(c.tab_active_background)))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |ws, event: &MouseDownEvent, window, cx| {
                                ws.open_trash_menu(menu_id.clone(), event.position, window, cx)
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .debug_selector(move || title_selector.clone())
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .min_w_0()
                                        .text_color(hsla(c.foreground))
                                        .when(entry.meta.protected, |d| {
                                            d.child(
                                                icons::icon(icons::LOCK, 11.)
                                                    .text_color(hsla(c.muted)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .whitespace_nowrap()
                                                .child(title),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(hsla(c.muted))
                                        .child(deleted_label(now, entry.deleted_at)),
                                ),
                        )
                        .child(
                            row_button(
                                format!("trash-restore-{ix}"),
                                icons::RESTORE,
                                "Restore",
                                false,
                                &c,
                            )
                            .on_click(cx.listener(
                                move |ws, _, _, cx| {
                                    ws.notes.update(cx, |n, cx| n.restore(&restore_id, cx));
                                },
                            )),
                        )
                        .child(
                            row_button(
                                format!("trash-delete-{ix}"),
                                icons::CLOSE,
                                "Delete forever",
                                true,
                                &c,
                            )
                            .on_click(cx.listener(
                                move |ws, _, window, cx| {
                                    ws.confirm_delete_forever(delete_id.clone(), window, cx)
                                },
                            )),
                        )
                })
                .collect::<Vec<_>>()
        }),
    )
    .size_full();
    let content = if count == 0 {
        empty_state(
            "trash-empty-state",
            "Trash is empty",
            "Notes you move to the trash stay here for 30 days.",
            &c,
        )
    } else {
        list.into_any_element()
    };
    let heading = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .px(px(6.))
        .pt(px(6.))
        .pb(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    row_button(
                        "trash-back".into(),
                        icons::BACK,
                        "Back to recent notes",
                        false,
                        &c,
                    )
                    .on_click(cx.listener(|ws, _, _, cx| ws.show_recent(cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(hsla(c.muted))
                        .child("Trash"),
                )
                .when(count > 0, |d| {
                    d.child(
                        div()
                            .id("trash-empty")
                            .debug_selector(|| "trash-empty".into())
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(4.))
                            .text_size(px(11.))
                            .text_color(hsla(c.muted))
                            .cursor_pointer()
                            .hover(|s| {
                                s.text_color(hsla(c.danger))
                                    .bg(hsla(c.tab_active_background))
                            })
                            .on_click(
                                cx.listener(|ws, _, window, cx| ws.confirm_empty_trash(window, cx)),
                            )
                            .child("Empty trash"),
                    )
                }),
        )
        .when(count > 0, |d| {
            d.child(
                div()
                    .px(px(6.))
                    .text_size(px(11.))
                    .text_color(hsla(c.muted))
                    .child("Deleted for good after 30 days."),
            )
        });
    frame(heading.into_any_element(), content, &c)
}

/// A small square icon button inside a sidebar row.
fn row_button(
    id: String,
    glyph: &'static str,
    hint: &'static str,
    danger: bool,
    c: &sweetpad_core::theme::ThemeColors,
) -> gpui::Stateful<gpui::Div> {
    let hover_color = if danger { c.danger } else { c.foreground };
    let selector = id.clone();
    div()
        .id(ElementId::Name(id.into()))
        .debug_selector(move || selector.clone())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(26.))
        .rounded(px(4.))
        .text_color(hsla(c.muted))
        .cursor_pointer()
        .hover(|s| {
            s.text_color(hsla(hover_color))
                .bg(hsla(c.sidebar_background))
        })
        .tooltip(tooltip::text(hint))
        .child(icons::icon(glyph, 11.))
}

fn empty_state(
    selector: &'static str,
    title: &'static str,
    hint: &'static str,
    c: &sweetpad_core::theme::ThemeColors,
) -> gpui::AnyElement {
    div()
        .debug_selector(move || selector.into())
        .px(px(12.))
        .pt(px(8.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(12.))
        .text_color(hsla(c.muted))
        .child(title)
        .child(hint)
        .into_any_element()
}

fn frame(
    heading: gpui::AnyElement,
    content: gpui::AnyElement,
    c: &sweetpad_core::theme::ThemeColors,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .bg(hsla(c.sidebar_background))
        .border_r_1()
        .border_color(hsla(c.border))
        .child(heading)
        .child(div().flex_1().min_h_0().child(content))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;
    const HOUR: i64 = 60 * MIN;
    // 2026-11-27 15:00:00 UTC
    const NOW: i64 = 1_795_791_600_000;

    #[test]
    fn relative_time_table() {
        let utc = 0;
        let cases = [
            (NOW, "just now"),
            (NOW + 5_000, "just now"), // clock skew: a note "from the future"
            (NOW - 59_000, "just now"),
            (NOW - MIN, "1 min"),
            (NOW - 59 * MIN, "59 min"),
            (NOW - HOUR, "1 h"),
            (NOW - 15 * HOUR, "15 h"), // 00:00 today
            (NOW - 15 * HOUR - MIN, "yesterday"),
            (NOW - 39 * HOUR, "yesterday"), // 00:00 yesterday
            (NOW - 39 * HOUR - MIN, "25 Nov"),
            (NOW - 400 * 24 * HOUR, "23 Oct 2025"),
        ];
        for (then, want) in cases {
            assert_eq!(relative_time_in(NOW, then, utc), want, "then = {then}");
        }
    }

    #[test]
    fn row_title_shows_the_name_first() {
        let mut m = NoteMeta::new(
            sweetpad_core::ids::NoteId::generate(),
            0,
            Some("line".into()),
        );
        assert_eq!(row_title(&m), "line");
        m.name = Some("Named".into());
        assert_eq!(row_title(&m), "Named");
        m.title = Some(String::new());
        m.name = None;
        assert_eq!(row_title(&m), "Untitled");
    }

    #[test]
    fn deleted_label_table() {
        let utc = 0;
        let cases = [
            (NOW - 5_000, "Deleted just now"),
            (NOW - 5 * MIN, "Deleted 5 min ago"),
            (NOW - 3 * HOUR, "Deleted 3 h ago"),
            (NOW - 15 * HOUR - MIN, "Deleted yesterday"),
            (NOW - 39 * HOUR - MIN, "Deleted 25 Nov"),
        ];
        for (then, want) in cases {
            assert_eq!(deleted_label_in(NOW, then, utc), want, "then = {then}");
        }
    }

    #[test]
    fn relative_time_uses_local_day() {
        // At UTC-3 it is 12:00 on Nov 27; 13 h ago is 23:00 on Nov 26 there.
        let brt = -3 * 3600;
        assert_eq!(relative_time_in(NOW, NOW - 12 * HOUR, brt), "12 h");
        assert_eq!(relative_time_in(NOW, NOW - 13 * HOUR, brt), "yesterday");
        assert_eq!(relative_time_in(NOW, NOW - 13 * HOUR, 0), "13 h");
    }
}
