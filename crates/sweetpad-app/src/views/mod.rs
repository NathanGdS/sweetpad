//! Views around the editor: the workspace window and its parts.

pub mod dialog;
pub mod find_bar;
pub mod icons;
pub mod menu;
pub mod password_prompt;
pub mod quick_switcher;
pub mod rename_prompt;
pub mod sidebar;
pub mod status_bar;
pub mod tab_bar;
pub mod tooltip;
pub mod update_bar;
pub mod workspace;

#[cfg(test)]
mod polish_tests;
#[cfg(test)]
mod trash_tests;

use gpui::{App, Pixels, px};

use crate::app_state::app_state;
use crate::editor::EditorStyle;
use crate::theme::{ActiveTheme, hsla};

/// UI text (not note text).
pub const UI_FONT: &str = "Segoe UI";
pub const UI_TEXT_SIZE: Pixels = px(13.);

/// Style for one-line inputs in UI chrome (switcher, password fields).
pub fn ui_input_style(cx: &App) -> EditorStyle {
    EditorStyle {
        font_family: UI_FONT.into(),
        font_size: UI_TEXT_SIZE,
        wrap: false,
        ..editor_style(cx)
    }
}

/// Editor style from the active theme and the settings (font, size, wrap).
pub fn editor_style(cx: &App) -> EditorStyle {
    let colors = &cx.theme().colors;
    let settings = &app_state(cx).settings;
    EditorStyle {
        font_family: settings.font_family.clone().into(),
        font_size: px(settings.font_size),
        wrap: settings.word_wrap,
        text: hsla(colors.foreground),
        selection: hsla(colors.editor_selection),
        cursor: hsla(colors.editor_cursor),
        find_match: hsla(colors.editor_find_match),
    }
}
