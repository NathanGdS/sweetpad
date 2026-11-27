//! Declarative plugins: folders under `plugins/` that contribute themes.
//!
//! ```toml
//! # plugins/solarized/plugin.toml
//! id = "solarized"
//! name = "Solarized"
//! version = "1.0.0"
//! description = "Solarized light and dark"
//!
//! [[contributes.themes]]
//! path = "themes/solarized-light.toml"
//! ```
//!
//! `contributes` is the extension point: today only `themes` is read; new kinds of
//! contributions add new arrays without breaking existing plugins. Plugins never run code.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use crate::theme::{BUILTIN_IDS, Theme, is_valid_id, parse_theme};

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub contributes: Contributes,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Contributes {
    #[serde(default)]
    pub themes: Vec<ThemeContribution>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ThemeContribution {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadedTheme {
    pub plugin_id: String,
    pub theme: Theme,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginError {
    pub plugin_dir: PathBuf,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginScan {
    pub plugins: Vec<PluginManifest>,
    pub themes: Vec<LoadedTheme>,
    pub errors: Vec<PluginError>,
}

/// Loads every plugin folder in `plugins_dir` (in name order). Problems never stop the
/// scan: each one becomes a [`PluginError`] and the rest keeps loading.
pub fn scan_plugins(plugins_dir: &Path) -> PluginScan {
    let mut scan = PluginScan::default();
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return scan;
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    let mut theme_ids: HashSet<String> = BUILTIN_IDS.iter().map(|s| s.to_string()).collect();
    for dir in dirs {
        let mut error = |message: String| {
            log::warn!("plugin {}: {message}", dir.display());
            scan.errors.push(PluginError {
                plugin_dir: dir.clone(),
                message,
            });
        };
        let manifest = match read_manifest(&dir) {
            Ok(m) => m,
            Err(message) => {
                error(message);
                continue;
            }
        };
        for contribution in &manifest.contributes.themes {
            match load_theme(&dir, &contribution.path) {
                Ok(theme) if !theme_ids.insert(theme.id.clone()) => error(format!(
                    "theme \"{}\" is skipped: another theme already uses that id",
                    theme.id
                )),
                Ok(theme) => scan.themes.push(LoadedTheme {
                    plugin_id: manifest.id.clone(),
                    theme,
                }),
                Err(message) => error(format!("{}: {message}", contribution.path)),
            }
        }
        scan.plugins.push(manifest);
    }
    scan
}

fn read_manifest(dir: &Path) -> Result<PluginManifest, String> {
    let src = fs::read_to_string(dir.join("plugin.toml"))
        .map_err(|e| format!("can't read plugin.toml: {e}"))?;
    let manifest: PluginManifest =
        toml::from_str(&src).map_err(|e| format!("plugin.toml is not valid: {}", e.message()))?;
    if !is_valid_id(&manifest.id) {
        return Err(format!(
            "id \"{}\" must use lowercase letters, digits and dashes",
            manifest.id
        ));
    }
    if semver::Version::parse(&manifest.version).is_err() {
        return Err(format!(
            "version \"{}\" must look like 1.0.0",
            manifest.version
        ));
    }
    Ok(manifest)
}

fn load_theme(dir: &Path, relative: &str) -> Result<Theme, String> {
    let rel = Path::new(relative);
    let inside = rel
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && !relative.starts_with(['/', '\\']);
    if !inside {
        return Err("theme path points outside the plugin folder".into());
    }
    let src = fs::read_to_string(dir.join(rel)).map_err(|e| format!("can't read it: {e}"))?;
    parse_theme(&src).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn theme_src(id: &str) -> String {
        format!(
            "id = \"{id}\"\nname = \"{id}\"\nappearance = \"dark\"\n[colors]\naccent = \"#123456\"\n"
        )
    }

    fn plugin(root: &Path, folder: &str, manifest: &str, themes: &[(&str, String)]) {
        let dir = root.join(folder);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("plugin.toml"), manifest).unwrap();
        for (path, src) in themes {
            let p = dir.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, src).unwrap();
        }
    }

    fn manifest(id: &str, paths: &[&str]) -> String {
        let mut m = format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n");
        for p in paths {
            m.push_str(&format!(
                "[[contributes.themes]]\npath = \"{}\"\n",
                p.replace('\\', "\\\\")
            ));
        }
        m
    }

    #[test]
    fn missing_dir_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let scan = scan_plugins(&dir.path().join("nope"));
        assert!(scan.plugins.is_empty() && scan.themes.is_empty() && scan.errors.is_empty());
    }

    #[test]
    fn loads_plugin_themes() {
        let dir = tempfile::tempdir().unwrap();
        plugin(
            dir.path(),
            "solarized",
            &manifest("solarized", &["themes/light.toml", "themes/dark.toml"]),
            &[
                ("themes/light.toml", theme_src("sol-light")),
                ("themes/dark.toml", theme_src("sol-dark")),
            ],
        );
        let scan = scan_plugins(dir.path());
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.plugins.len(), 1);
        assert_eq!(scan.plugins[0].description, None);
        let ids: Vec<_> = scan
            .themes
            .iter()
            .map(|t| (t.plugin_id.as_str(), t.theme.id.as_str()))
            .collect();
        assert_eq!(
            ids,
            vec![("solarized", "sol-light"), ("solarized", "sol-dark")]
        );
    }

    #[test]
    fn plugin_without_themes_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        plugin(dir.path(), "empty", &manifest("empty", &[]), &[]);
        let scan = scan_plugins(dir.path());
        assert_eq!(scan.plugins.len(), 1);
        assert!(scan.errors.is_empty());
    }

    #[test]
    fn missing_manifest_is_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("broken")).unwrap();
        let scan = scan_plugins(dir.path());
        assert_eq!(scan.errors.len(), 1);
        assert_eq!(scan.errors[0].plugin_dir, dir.path().join("broken"));
        assert!(scan.errors[0].message.contains("plugin.toml"));
    }

    #[test]
    fn loose_files_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("readme.txt"), "x").unwrap();
        assert!(scan_plugins(dir.path()).errors.is_empty());
    }

    #[test]
    fn invalid_version_is_error() {
        let dir = tempfile::tempdir().unwrap();
        plugin(
            dir.path(),
            "v",
            "id = \"v\"\nname = \"V\"\nversion = \"one\"\n",
            &[],
        );
        let scan = scan_plugins(dir.path());
        assert!(scan.plugins.is_empty());
        assert!(
            scan.errors[0].message.contains("version"),
            "{}",
            scan.errors[0].message
        );
    }

    #[test]
    fn invalid_plugin_id_is_error() {
        let dir = tempfile::tempdir().unwrap();
        plugin(dir.path(), "x", &manifest("Bad Id", &[]), &[]);
        let scan = scan_plugins(dir.path());
        assert!(scan.plugins.is_empty());
        assert_eq!(scan.errors.len(), 1);
    }

    #[test]
    fn rejects_theme_path_escaping_plugin_dir() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("evil.toml"), theme_src("evil")).unwrap();
        plugin(
            dir.path(),
            "p",
            &manifest("p", &["../evil.toml", r"C:\x.toml", "/etc/x.toml"]),
            &[],
        );
        let scan = scan_plugins(dir.path());
        assert!(scan.themes.is_empty());
        assert_eq!(scan.errors.len(), 3);
        assert!(
            scan.errors
                .iter()
                .all(|e| e.message.contains("outside the plugin folder"))
        );
    }

    #[test]
    fn bad_theme_keeps_good_siblings() {
        let dir = tempfile::tempdir().unwrap();
        plugin(
            dir.path(),
            "p",
            &manifest("p", &["good.toml", "bad.toml", "missing.toml"]),
            &[
                ("good.toml", theme_src("good")),
                ("bad.toml", "id = [".into()),
            ],
        );
        let scan = scan_plugins(dir.path());
        assert_eq!(scan.themes.len(), 1);
        assert_eq!(scan.errors.len(), 2);
    }

    #[test]
    fn theme_id_clash_with_builtin_skipped() {
        let dir = tempfile::tempdir().unwrap();
        plugin(
            dir.path(),
            "p",
            &manifest("p", &["d.toml"]),
            &[("d.toml", theme_src("dracula"))],
        );
        let scan = scan_plugins(dir.path());
        assert!(scan.themes.is_empty());
        assert!(scan.errors[0].message.contains("dracula"));
    }

    #[test]
    fn theme_id_clash_between_plugins_first_wins() {
        let dir = tempfile::tempdir().unwrap();
        plugin(
            dir.path(),
            "b",
            &manifest("b", &["t.toml"]),
            &[("t.toml", theme_src("same"))],
        );
        plugin(
            dir.path(),
            "a",
            &manifest("a", &["t.toml"]),
            &[("t.toml", theme_src("same"))],
        );
        let scan = scan_plugins(dir.path());
        assert_eq!(scan.themes.len(), 1);
        assert_eq!(scan.themes[0].plugin_id, "a");
        assert_eq!(scan.errors.len(), 1);
    }
}
