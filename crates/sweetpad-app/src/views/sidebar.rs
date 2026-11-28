//! Left panel listing recent notes, newest first.

use chrono::{DateTime, Datelike, FixedOffset, Local, Offset, TimeZone, Utc};
use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, uniform_list,
};
use sweetpad_core::index::NoteMeta;

use super::icons;
use super::workspace::Workspace;
use crate::app_state::app_state;
use crate::theme::{ActiveTheme, hsla};

pub const SIDEBAR_WIDTH: f32 = 240.;
const ROW_HEIGHT: f32 = 44.;

/// What a row shows as the title. A protected note's title is never stored.
pub fn row_title(meta: &NoteMeta) -> SharedString {
    if meta.protected {
        "Protected note".into()
    } else {
        meta.title
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Untitled".to_string())
            .into()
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

/// The panel: heading plus a lazily rendered list of `recents`.
pub fn render(recents: usize, cx: &mut Context<Workspace>) -> impl IntoElement {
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
    if recents == 0 {
        return frame(
            div()
                .debug_selector(|| "sidebar-empty".into())
                .px(px(12.))
                .pt(px(8.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(px(12.))
                .text_color(hsla(c.muted))
                .child("No notes yet")
                .child("Press Ctrl+N to start one.")
                .into_any_element(),
            &c,
        );
    }
    frame(list.into_any_element(), &c)
}

fn frame(content: gpui::AnyElement, c: &sweetpad_core::theme::ThemeColors) -> gpui::Div {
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
                .pt(px(12.))
                .pb(px(6.))
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(hsla(c.muted))
                .child("Recent notes"),
        )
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
    fn relative_time_uses_local_day() {
        // At UTC-3 it is 12:00 on Nov 27; 13 h ago is 23:00 on Nov 26 there.
        let brt = -3 * 3600;
        assert_eq!(relative_time_in(NOW, NOW - 12 * HOUR, brt), "12 h");
        assert_eq!(relative_time_in(NOW, NOW - 13 * HOUR, brt), "yesterday");
        assert_eq!(relative_time_in(NOW, NOW - 13 * HOUR, 0), "13 h");
    }
}
