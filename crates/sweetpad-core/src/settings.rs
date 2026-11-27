//! User settings, kept in `settings.json`.

use serde::{Deserialize, Serialize};

pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 48.0;
pub const DEFAULT_FONT_SIZE: f32 = 14.0;
pub const DEFAULT_FONT_FAMILY: &str = "Consolas";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Theme id. None until the first run picks White or Dark from the OS setting.
    pub theme: Option<String>,
    pub font_family: String,
    pub font_size: f32,
    pub word_wrap: bool,
    pub sidebar_open: bool,
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: None,
            font_family: DEFAULT_FONT_FAMILY.into(),
            font_size: DEFAULT_FONT_SIZE,
            word_wrap: true,
            sidebar_open: true,
            check_updates: true,
        }
    }
}

impl Settings {
    /// Fixes values a hand-edited file may have broken.
    pub fn clamped(mut self) -> Settings {
        self.font_size = if self.font_size.is_finite() {
            self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
        } else {
            DEFAULT_FONT_SIZE
        };
        if self.font_family.trim().is_empty() {
            self.font_family = DEFAULT_FONT_FAMILY.into();
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults() {
        let s = Settings::default();
        assert_eq!(s.theme, None);
        assert_eq!(s.font_family, "Consolas");
        assert_eq!(s.font_size, 14.0);
        assert!(s.word_wrap && s.sidebar_open && s.check_updates);
    }

    #[test]
    fn settings_partial_json_fills_defaults() {
        let s: Settings = serde_json::from_str(r#"{"font_size":20}"#).unwrap();
        assert_eq!(s.font_size, 20.0);
        assert_eq!(s.font_family, "Consolas");
        assert!(s.word_wrap);
    }

    #[test]
    fn settings_clamped() {
        let small = Settings {
            font_size: 2.0,
            ..Settings::default()
        }
        .clamped();
        assert_eq!(small.font_size, MIN_FONT_SIZE);
        let big = Settings {
            font_size: 99.0,
            ..Settings::default()
        }
        .clamped();
        assert_eq!(big.font_size, MAX_FONT_SIZE);
        let nan = Settings {
            font_size: f32::NAN,
            ..Settings::default()
        }
        .clamped();
        assert_eq!(nan.font_size, DEFAULT_FONT_SIZE);
        let blank = Settings {
            font_family: "  ".into(),
            ..Settings::default()
        }
        .clamped();
        assert_eq!(blank.font_family, "Consolas");
    }
}
