//! The active theme as a GPUI global, and the registry of every theme the app knows.

use gpui::{App, Global, Hsla, WindowAppearance};
use sweetpad_core::plugins::{PluginError, PluginScan, scan_plugins};
use sweetpad_core::theme::{Appearance, Rgba, Theme, builtin_for, builtin_themes};

/// Built-in themes followed by plugin themes, in that order.
pub struct ThemeRegistry {
    themes: Vec<Theme>,
    errors: Vec<PluginError>,
}

impl Global for ThemeRegistry {}

impl ThemeRegistry {
    pub fn new(plugin_themes: Vec<Theme>) -> ThemeRegistry {
        ThemeRegistry::with_errors(plugin_themes, Vec::new())
    }

    pub fn with_errors(plugin_themes: Vec<Theme>, errors: Vec<PluginError>) -> ThemeRegistry {
        let mut themes = builtin_themes();
        themes.extend(plugin_themes);
        ThemeRegistry { themes, errors }
    }

    pub fn get(&self, id: &str) -> Option<&Theme> {
        self.themes.iter().find(|t| t.id == id)
    }

    pub fn all(&self) -> Vec<&Theme> {
        self.themes.iter().collect()
    }

    pub fn errors(&self) -> &[PluginError] {
        &self.errors
    }
}

/// Optional test override for the OS appearance.
pub struct OsAppearanceOverride(pub WindowAppearance);

impl Global for OsAppearanceOverride {}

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

/// Applies a completed background plugin scan: registers loaded themes and errors, and
/// switches to the user's saved theme (or falls back to the built-in of the same appearance
/// if the saved plugin theme was removed). On first run (`settings.theme == None`), persists
/// the OS default theme id.
pub fn apply_plugin_scan(scan: PluginScan, cx: &mut App) {
    let themes = scan.themes.into_iter().map(|t| t.theme).collect();
    cx.set_global(ThemeRegistry::with_errors(themes, scan.errors));
    let saved = crate::app_state::app_state(cx).settings.theme.clone();
    match saved {
        Some(id) => set_theme(&id, cx),
        None => {
            let default_id = builtin_for(os_appearance(cx)).id;
            set_theme(&default_id, cx);
            let state = cx.global_mut::<crate::app_state::AppState>();
            state.settings.theme = Some(default_id);
            state.save_settings();
        }
    }
}

/// Scans `plugins/` on a background thread and applies the themes and errors.
pub fn scan_plugins_async(cx: &mut App) {
    let dir = crate::app_state::app_state(cx).store.plugins_dir();
    let task = cx
        .background_executor()
        .spawn(async move { scan_plugins(&dir) });
    cx.spawn(async move |cx| {
        let scan = task.await;
        cx.update(|cx| apply_plugin_scan(scan, cx));
    })
    .detach();
}

/// Format a [`PluginError`] for the menu's disabled row: `"<folder>: <message>"`.
pub fn format_plugin_error(err: &PluginError) -> String {
    let name = err
        .plugin_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("plugin");
    format!("{name}: {}", err.message)
}

pub fn hsla(c: Rgba) -> Hsla {
    gpui::rgba(c.0).into()
}

pub fn os_appearance(cx: &App) -> Appearance {
    let raw = cx
        .try_global::<OsAppearanceOverride>()
        .map(|o| o.0)
        .unwrap_or_else(|| cx.window_appearance());
    match raw {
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

    fn write_plugin_theme(
        dir: &std::path::Path,
        plugin_id: &str,
        theme_id: &str,
        appearance: &str,
    ) {
        let p = dir.join(plugin_id);
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(
            p.join("plugin.toml"),
            format!(
                "id = \"{plugin_id}\"\nname = \"{plugin_id}\"\nversion = \"1.0.0\"\n[[contributes.themes]]\npath = \"theme.toml\"\n"
            ),
        )
        .unwrap();
        std::fs::write(
            p.join("theme.toml"),
            format!(
                "id = \"{theme_id}\"\nname = \"{theme_id}\"\nappearance = \"{appearance}\"\n[colors]\naccent = \"#123456\"\n"
            ),
        )
        .unwrap();
    }

    #[gpui::test]
    fn first_run_follows_os_appearance(cx: &mut TestAppContext) {
        let dir = crate::test_support::init(cx);
        cx.update(|cx| cx.set_global(OsAppearanceOverride(WindowAppearance::Dark)));
        let (_ws, cx) = cx.add_window_view(crate::views::workspace::Workspace::new);
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| cx.theme().id.clone()), "dark");
        cx.update(|_, cx| crate::test_support::flush_app(cx));
        let saved: sweetpad_core::settings::Settings = serde_json::from_slice(
            &std::fs::read(
                sweetpad_core::store::Store::new(dir.path().to_path_buf()).settings_path(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(saved.theme.as_deref(), Some("dark"));
    }

    #[gpui::test]
    fn select_theme_applies_and_persists(cx: &mut TestAppContext) {
        let dir = crate::test_support::init(cx);
        let (ws, cx) = cx.add_window_view(crate::views::workspace::Workspace::new);
        cx.run_until_parked();
        ws.update_in(cx, |ws, window, cx| ws.toggle_menu(window, cx));
        cx.run_until_parked();
        let item = cx
            .debug_bounds("menu-item-theme-dracula")
            .expect("dracula in menu");
        cx.simulate_click(item.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| cx.theme().id.clone()), "dracula");
        cx.update(|_, cx| crate::test_support::flush_app(cx));
        let saved: sweetpad_core::settings::Settings = serde_json::from_slice(
            &std::fs::read(
                sweetpad_core::store::Store::new(dir.path().to_path_buf()).settings_path(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(saved.theme.as_deref(), Some("dracula"));
    }

    #[gpui::test]
    fn plugin_theme_appears_after_scan(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = crate::test_support::init(cx);
        let plugins_dir = sweetpad_core::store::Store::new(dir.path().to_path_buf()).plugins_dir();
        write_plugin_theme(&plugins_dir, "solarized", "sol-dark", "dark");
        let (ws, cx) = cx.add_window_view(crate::views::workspace::Workspace::new);
        cx.update(|_, cx| crate::persistence::start_background_jobs(cx));
        cx.run_until_parked();
        ws.update_in(cx, |ws, window, cx| ws.toggle_menu(window, cx));
        cx.run_until_parked();
        let item = cx
            .debug_bounds("menu-item-theme-sol-dark")
            .expect("plugin theme in menu");
        cx.simulate_click(item.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| cx.theme().id.clone()), "sol-dark");
    }

    #[gpui::test]
    fn missing_saved_theme_falls_back(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let settings = sweetpad_core::settings::Settings {
            theme: Some("removed-plugin-theme".into()),
            ..Default::default()
        };
        crate::test_support::init_with(cx, dir.path().to_path_buf(), settings);
        cx.update(|cx| {
            // Current theme before scan is dark-appearance fallback when OS is dark.
            set_theme("dracula", cx);
            scan_plugins_async(cx);
        });
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| cx.theme().id.clone()),
            "dark",
            "falls back to built-in of same appearance"
        );
    }

    #[gpui::test]
    fn reload_picks_up_new_plugin(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = crate::test_support::init(cx);
        let plugins_dir = sweetpad_core::store::Store::new(dir.path().to_path_buf()).plugins_dir();
        let (ws, cx) = cx.add_window_view(crate::views::workspace::Workspace::new);
        cx.run_until_parked();
        write_plugin_theme(&plugins_dir, "nord", "nord-dark", "dark");
        // Also add a broken plugin to verify error row appears.
        let broken = plugins_dir.join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(
            broken.join("plugin.toml"),
            "id = \"broken\"\nname = \"Broken\"\nversion = \"1.0.0\"\n[[contributes.themes]]\npath = \"../escape.toml\"\n",
        )
        .unwrap();

        ws.update_in(cx, |ws, window, cx| ws.toggle_menu(window, cx));
        cx.run_until_parked();
        let reload = cx
            .debug_bounds("menu-item-reload-plugins")
            .expect("reload in menu");
        cx.simulate_click(reload.center(), gpui::Modifiers::none());
        cx.run_until_parked();

        ws.update_in(cx, |ws, window, cx| ws.toggle_menu(window, cx));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("menu-item-theme-nord-dark").is_some(),
            "new plugin theme appears after reload"
        );
        assert!(
            cx.debug_bounds("menu-item-plugin-error-0").is_some(),
            "broken plugin error listed in menu"
        );
    }
}
