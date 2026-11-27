//! The active theme as a GPUI global, and the registry of every theme the app knows.

use gpui::{App, Global, Hsla, WindowAppearance};
use sweetpad_core::theme::{Appearance, Rgba, Theme, builtin_for, builtin_themes};

/// Built-in themes followed by plugin themes, in that order.
pub struct ThemeRegistry {
    themes: Vec<Theme>,
}

impl Global for ThemeRegistry {}

impl ThemeRegistry {
    pub fn new(plugin_themes: Vec<Theme>) -> ThemeRegistry {
        let mut themes = builtin_themes();
        themes.extend(plugin_themes);
        ThemeRegistry { themes }
    }

    pub fn get(&self, id: &str) -> Option<&Theme> {
        self.themes.iter().find(|t| t.id == id)
    }

    pub fn all(&self) -> Vec<&Theme> {
        self.themes.iter().collect()
    }
}

/// The active theme (observe it to restyle).
pub struct CurrentTheme(Theme);

impl Global for CurrentTheme {}

pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        &self.global::<CurrentTheme>().0
    }
}

/// Installs the registry and the starting theme: `id` when known, else White or Dark
/// following the OS appearance.
pub fn init(plugin_themes: Vec<Theme>, id: Option<&str>, cx: &mut App) {
    let registry = ThemeRegistry::new(plugin_themes);
    let theme = id
        .and_then(|id| registry.get(id).cloned())
        .unwrap_or_else(|| builtin_for(os_appearance(cx)));
    cx.set_global(registry);
    cx.set_global(CurrentTheme(theme));
}

/// Switches theme. An unknown id falls back to the built-in theme with the same
/// appearance as the current one (a removed plugin theme degrades gracefully).
pub fn set_theme(id: &str, cx: &mut App) {
    let theme = cx
        .global::<ThemeRegistry>()
        .get(id)
        .cloned()
        .unwrap_or_else(|| builtin_for(cx.theme().appearance));
    cx.set_global(CurrentTheme(theme));
    cx.refresh_windows();
}

/// Replaces the plugin themes (after "Reload plugins"), keeping the current theme when it
/// still exists.
pub fn reload_plugin_themes(plugin_themes: Vec<Theme>, cx: &mut App) {
    let current = cx.theme().id.clone();
    cx.set_global(ThemeRegistry::new(plugin_themes));
    set_theme(&current, cx);
}

pub fn hsla(c: Rgba) -> Hsla {
    gpui::rgba(c.0).into()
}

fn os_appearance(cx: &App) -> Appearance {
    match cx.window_appearance() {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
        _ => Appearance::Light,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn init_uses_known_id_or_os_appearance(cx: &mut TestAppContext) {
        cx.update(|cx| {
            init(Vec::new(), Some("dracula"), cx);
            assert_eq!(cx.theme().id, "dracula");
            init(Vec::new(), None, cx);
            assert_eq!(cx.theme().id, "white", "test platform is light");
            init(Vec::new(), Some("gone"), cx);
            assert_eq!(cx.theme().id, "white");
        });
    }

    #[gpui::test]
    fn set_theme_unknown_id_falls_back(cx: &mut TestAppContext) {
        cx.update(|cx| {
            init(Vec::new(), None, cx);
            set_theme("dracula", cx);
            assert_eq!(cx.theme().id, "dracula");
            set_theme("nope", cx);
            assert_eq!(cx.theme().id, "dark", "same appearance as Dracula");
            set_theme("white", cx);
            set_theme("nope", cx);
            assert_eq!(cx.theme().id, "white");
        });
    }

    #[gpui::test]
    fn registry_lists_builtins_then_plugins(cx: &mut TestAppContext) {
        let mut mint = builtin_for(Appearance::Light);
        mint.id = "mint".into();
        cx.update(|cx| {
            init(vec![mint], None, cx);
            let ids: Vec<String> = cx
                .global::<ThemeRegistry>()
                .all()
                .iter()
                .map(|t| t.id.clone())
                .collect();
            assert_eq!(ids, ["white", "dark", "dracula", "mint"]);
            set_theme("mint", cx);
            reload_plugin_themes(Vec::new(), cx);
            assert_eq!(cx.theme().id, "white", "removed plugin theme falls back");
        });
    }

    #[test]
    fn hsla_converts_rgba() {
        let c = hsla(Rgba(0xff0000ff));
        assert_eq!(c, gpui::rgba(0xff0000ff).into());
        assert!((c.a - 1.0).abs() < f32::EPSILON);
    }
}
