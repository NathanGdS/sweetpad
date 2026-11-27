//! Theme files (TOML) and the built-in White, Dark and Dracula themes.
//!
//! ```toml
//! id = "mint"            # [a-z0-9][a-z0-9-]{0,63}
//! name = "Mint"
//! appearance = "light"   # or "dark"
//! [colors]               # any key left out comes from White (light) or Dark (dark)
//! accent = "#00aa88"
//! sidebar.background = "#eefff8"
//! ```

use std::collections::BTreeMap;

use serde::Deserialize;

pub const BUILTIN_IDS: [&str; 3] = ["white", "dark", "dracula"];

const WHITE: &str = include_str!("../themes/white.toml");
const DARK: &str = include_str!("../themes/dark.toml");
const DRACULA: &str = include_str!("../themes/dracula.toml");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
}

/// A color as `0xRRGGBBAA`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub u32);

impl Rgba {
    /// `#rrggbb` or `#rrggbbaa`.
    pub fn parse(s: &str) -> Option<Rgba> {
        let hex = s.strip_prefix('#')?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            6 => Some(Rgba((value << 8) | 0xff)),
            8 => Some(Rgba(value)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeColors {
    pub background: Rgba,
    pub foreground: Rgba,
    pub muted: Rgba,
    pub border: Rgba,
    pub accent: Rgba,
    pub danger: Rgba,
    pub sidebar_background: Rgba,
    pub tab_active_background: Rgba,
    pub tab_inactive_background: Rgba,
    pub editor_selection: Rgba,
    pub editor_cursor: Rgba,
    pub editor_find_match: Rgba,
    pub status_bar_background: Rgba,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub appearance: Appearance,
    pub colors: ThemeColors,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeError {
    Toml(String),
    MissingField(&'static str),
    InvalidColor { key: String, value: String },
    InvalidId(String),
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ThemeError::Toml(e) => write!(f, "not a valid theme file: {e}"),
            ThemeError::MissingField(field) => write!(f, "missing \"{field}\""),
            ThemeError::InvalidColor { key, value } => {
                write!(
                    f,
                    "color \"{key}\" must look like #rrggbb or #rrggbbaa, not \"{value}\""
                )
            }
            ThemeError::InvalidId(id) => write!(
                f,
                "id \"{id}\" must use lowercase letters, digits and dashes"
            ),
        }
    }
}

impl std::error::Error for ThemeError {}

/// Ids of themes and plugins: `^[a-z0-9][a-z0-9-]{0,63}$`.
pub fn is_valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// Parses a theme file; colors it leaves out come from the built-in theme of the same
/// appearance.
pub fn parse_theme(src: &str) -> Result<Theme, ThemeError> {
    parse_with_base(src, |appearance| Some(builtin_for(appearance).colors))
}

/// White, Dark and Dracula, in that order.
pub fn builtin_themes() -> Vec<Theme> {
    [WHITE, DARK, DRACULA]
        .into_iter()
        .map(|src| parse_with_base(src, |_| None).expect("built-in themes are valid"))
        .collect()
}

/// White for light, Dark for dark.
pub fn builtin_for(appearance: Appearance) -> Theme {
    let src = match appearance {
        Appearance::Light => WHITE,
        Appearance::Dark => DARK,
    };
    parse_with_base(src, |_| None).expect("built-in themes are valid")
}

#[derive(Deserialize)]
struct ThemeFile {
    id: Option<String>,
    name: Option<String>,
    appearance: Option<Appearance>,
    #[serde(default)]
    colors: toml::Table,
}

fn parse_with_base(
    src: &str,
    base: impl FnOnce(Appearance) -> Option<ThemeColors>,
) -> Result<Theme, ThemeError> {
    let file: ThemeFile =
        toml::from_str(src).map_err(|e| ThemeError::Toml(e.message().to_string()))?;
    let id = file.id.ok_or(ThemeError::MissingField("id"))?;
    if !is_valid_id(&id) {
        return Err(ThemeError::InvalidId(id));
    }
    let name = file.name.ok_or(ThemeError::MissingField("name"))?;
    let appearance = file
        .appearance
        .ok_or(ThemeError::MissingField("appearance"))?;

    let mut flat = BTreeMap::new();
    flatten("", &file.colors, &mut flat);
    let base = base(appearance);
    let color = |key: &'static str, fallback: Option<Rgba>| -> Result<Rgba, ThemeError> {
        match flat.get(key) {
            Some(value) => Rgba::parse(value).ok_or_else(|| ThemeError::InvalidColor {
                key: key.into(),
                value: value.clone(),
            }),
            None => fallback.ok_or(ThemeError::MissingField(key)),
        }
    };
    let b = base.as_ref();
    let colors = ThemeColors {
        background: color("background", b.map(|c| c.background))?,
        foreground: color("foreground", b.map(|c| c.foreground))?,
        muted: color("muted", b.map(|c| c.muted))?,
        border: color("border", b.map(|c| c.border))?,
        accent: color("accent", b.map(|c| c.accent))?,
        danger: color("danger", b.map(|c| c.danger))?,
        sidebar_background: color("sidebar.background", b.map(|c| c.sidebar_background))?,
        tab_active_background: color("tab.active_background", b.map(|c| c.tab_active_background))?,
        tab_inactive_background: color(
            "tab.inactive_background",
            b.map(|c| c.tab_inactive_background),
        )?,
        editor_selection: color("editor.selection", b.map(|c| c.editor_selection))?,
        editor_cursor: color("editor.cursor", b.map(|c| c.editor_cursor))?,
        editor_find_match: color("editor.find_match", b.map(|c| c.editor_find_match))?,
        status_bar_background: color("status_bar.background", b.map(|c| c.status_bar_background))?,
    };
    Ok(Theme {
        id,
        name,
        appearance,
        colors,
    })
}

/// `{sidebar = {background = "#x"}}` → `{"sidebar.background": "#x"}`. Non-string values
/// are kept as their TOML text so they fail as invalid colors, with their key.
fn flatten(prefix: &str, table: &toml::Table, out: &mut BTreeMap<String, String>) {
    for (key, value) in table {
        let full = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            toml::Value::Table(inner) => flatten(&full, inner, out),
            toml::Value::String(s) => {
                out.insert(full, s.clone());
            }
            other => {
                out.insert(full, other.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_parse_and_have_expected_ids() {
        let ids: Vec<String> = builtin_themes().into_iter().map(|t| t.id).collect();
        assert_eq!(ids, vec!["white", "dark", "dracula"]);
        assert_eq!(BUILTIN_IDS, ["white", "dark", "dracula"]);
    }

    #[test]
    fn builtin_appearances() {
        assert_eq!(builtin_for(Appearance::Light).id, "white");
        assert_eq!(builtin_for(Appearance::Dark).id, "dark");
    }

    #[test]
    fn dracula_uses_official_palette() {
        let dracula = builtin_themes()
            .into_iter()
            .find(|t| t.id == "dracula")
            .unwrap();
        assert_eq!(dracula.appearance, Appearance::Dark);
        assert_eq!(dracula.colors.background, Rgba(0x282a36ff));
        assert_eq!(dracula.colors.foreground, Rgba(0xf8f8f2ff));
        assert_eq!(dracula.colors.accent, Rgba(0xbd93f9ff));
        assert_eq!(dracula.colors.editor_selection, Rgba(0x44475aff));
        assert_eq!(dracula.colors.editor_find_match, Rgba(0xffb86c66));
    }

    #[test]
    fn missing_colors_fall_back_to_same_appearance() {
        let theme = parse_theme(
            r##"
            id = "mint"
            name = "Mint"
            appearance = "light"
            [colors]
            accent = "#00aa88"
            sidebar.background = "#eefff8"
            "##,
        )
        .unwrap();
        let white = builtin_for(Appearance::Light).colors;
        assert_eq!(theme.colors.accent, Rgba(0x00aa88ff));
        assert_eq!(theme.colors.sidebar_background, Rgba(0xeefff8ff));
        assert_eq!(theme.colors.background, white.background);
        assert_eq!(theme.colors.editor_cursor, white.editor_cursor);
    }

    #[test]
    fn invalid_color_names_key() {
        let err = parse_theme(
            r##"
            id = "x"
            name = "X"
            appearance = "dark"
            [colors]
            accent = "#12"
            "##,
        )
        .unwrap_err();
        assert_eq!(
            err,
            ThemeError::InvalidColor {
                key: "accent".into(),
                value: "#12".into()
            }
        );
    }

    #[test]
    fn invalid_id_rejected() {
        let err =
            parse_theme("id = \"My Theme\"\nname = \"x\"\nappearance = \"dark\"").unwrap_err();
        assert_eq!(err, ThemeError::InvalidId("My Theme".into()));
    }

    #[test]
    fn missing_required_fields() {
        assert_eq!(
            parse_theme("id = \"a\"\nappearance = \"dark\"").unwrap_err(),
            ThemeError::MissingField("name")
        );
        assert_eq!(
            parse_theme("id = \"a\"\nname = \"A\"").unwrap_err(),
            ThemeError::MissingField("appearance")
        );
        assert!(matches!(
            parse_theme("id = [").unwrap_err(),
            ThemeError::Toml(_)
        ));
        assert!(matches!(
            parse_theme("id = \"a\"\nname = \"A\"\nappearance = \"sepia\""),
            Err(ThemeError::Toml(_))
        ));
    }

    #[test]
    fn unknown_color_keys_are_ignored() {
        let theme = parse_theme(
            "id = \"a\"\nname = \"A\"\nappearance = \"dark\"\n[colors]\nsparkle = \"#ffffff\"",
        );
        assert!(theme.is_ok());
    }

    #[test]
    fn rgba_parse_table() {
        assert_eq!(Rgba::parse("#ffffff"), Some(Rgba(0xffffffff)));
        assert_eq!(Rgba::parse("#FFB86C66"), Some(Rgba(0xffb86c66)));
        assert_eq!(Rgba::parse("ffffff"), None);
        assert_eq!(Rgba::parse("#fff"), None);
        assert_eq!(Rgba::parse("#gggggg"), None);
        assert_eq!(Rgba::parse("#ffffff1"), None);
    }

    #[test]
    fn id_rule() {
        for ok in ["a", "dracula", "solarized-light", "0x"] {
            assert!(is_valid_id(ok), "{ok}");
        }
        for bad in ["", "-a", "A", "a_b", "a b", &"a".repeat(65)] {
            assert!(!is_valid_id(bad), "{bad}");
        }
    }
}
