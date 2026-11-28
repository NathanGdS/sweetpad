//! Monochrome icons from the Windows icon font. Plain Unicode arrows and symbols fall
//! back to color emoji fonts on Windows, so chrome icons use these glyphs instead.

use gpui::{Div, ParentElement, Styled, div, px};

/// Ships with Windows 10 and 11.
pub const ICON_FONT: &str = "Segoe MDL2 Assets";

pub const MENU: &str = "\u{E700}";
pub const ADD: &str = "\u{E710}";
pub const CLOSE: &str = "\u{E711}";
pub const MORE: &str = "\u{E712}";
pub const UP: &str = "\u{E70E}";
pub const DOWN: &str = "\u{E70D}";
pub const CHECK: &str = "\u{E73E}";
pub const LOCK: &str = "\u{E72E}";
pub const SEARCH: &str = "\u{E721}";
pub const TRASH: &str = "\u{E74D}";
pub const RESTORE: &str = "\u{E7A7}";
pub const BACK: &str = "\u{E72B}";

/// A centered icon glyph at `size` pixels; color comes from the parent.
pub fn icon(glyph: &'static str, size: f32) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .font_family(ICON_FONT)
        .text_size(px(size))
        .line_height(px(size))
        .child(glyph)
}
