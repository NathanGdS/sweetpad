//! Thin notification bar above the status bar for available updates, downloads and manual
//! update check feedback.

use gpui::{
    App, Context, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, px,
};

use super::workspace::Workspace;
use crate::actions::{CheckForUpdates, DismissUpdate, InstallUpdate};
use crate::theme::{ActiveTheme, hsla};
use crate::updater::{GlobalUpdater, UpdateStatus};

pub fn is_visible(cx: &App) -> bool {
    let Some(GlobalUpdater(updater)) = cx.try_global::<GlobalUpdater>() else {
        return false;
    };
    let u = updater.read(cx);
    if u.dismissed {
        return false;
    }
    !matches!(u.status, UpdateStatus::Idle | UpdateStatus::Checking)
}

pub fn render(cx: &mut Context<Workspace>) -> Option<gpui::Div> {
    let GlobalUpdater(updater) = cx.try_global::<GlobalUpdater>()?.clone();
    let (status, dismissed, installed) = {
        let u = updater.read(cx);
        (u.status.clone(), u.dismissed, u.installed)
    };
    if dismissed {
        return None;
    }
    let c = cx.theme().colors.clone();
    let link = |id: &'static str, label: &'static str| {
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .text_color(hsla(c.accent))
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .child(label)
    };
    let bar = div()
        .debug_selector(|| "update-bar".into())
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(28.))
        .px(px(12.))
        .gap(px(12.))
        .bg(hsla(c.tab_inactive_background))
        .border_t_1()
        .border_color(hsla(c.border))
        .text_color(hsla(c.foreground))
        .text_size(px(12.));

    Some(match status {
        UpdateStatus::Idle | UpdateStatus::Checking => return None,
        UpdateStatus::Available { version, .. } => {
            let action_label = if installed {
                "Update now"
            } else {
                "Open release page"
            };
            bar.child(format!("SweetPad {version} is available")).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(link("update-now", action_label).on_click(cx.listener(
                        |ws, _, window, cx| ws.on_install_update(&InstallUpdate, window, cx),
                    )))
                    .child(link("update-later", "Later").on_click(cx.listener(
                        |ws, _, window, cx| ws.on_dismiss_update(&DismissUpdate, window, cx),
                    ))),
            )
        }
        UpdateStatus::Downloading | UpdateStatus::ReadyToInstall { .. } => {
            bar.child("Downloading update\u{2026}")
        }
        UpdateStatus::UpToDate => {
            bar.child("You're up to date.")
                .child(link("update-later", "Dismiss").on_click(cx.listener(
                    |ws, _, window, cx| ws.on_dismiss_update(&DismissUpdate, window, cx),
                )))
        }
        UpdateStatus::Failed(msg) => {
            bar.text_color(hsla(c.danger)).child(msg).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(link("update-retry", "Retry").on_click(cx.listener(
                        |ws, _, window, cx| ws.on_check_for_updates(&CheckForUpdates, window, cx),
                    )))
                    .child(link("update-later", "Later").on_click(cx.listener(
                        |ws, _, window, cx| ws.on_dismiss_update(&DismissUpdate, window, cx),
                    ))),
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use crate::updater::{InstallerSpawner, UP_TO_DATE_HIDE_DELAY, UpdateClient, Updater};
    use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use sweetpad_core::update::{DOWNLOAD_PREFIX, public_key_for, sha256_hex, sign_bytes};

    const SECRET: [u8; 32] = [19u8; 32];

    struct StubClient(Mutex<Result<String, String>>);

    impl UpdateClient for StubClient {
        fn fetch_manifest(&self) -> Result<String, String> {
            self.0.lock().unwrap().clone()
        }
        fn download(&self, _: &str) -> Result<Vec<u8>, String> {
            Ok(Vec::new())
        }
    }

    struct NoopSpawner;
    impl InstallerSpawner for NoopSpawner {
        fn spawn_installer(&self, _: &Path, _: &[String]) -> Result<(), String> {
            Ok(())
        }
    }

    fn manifest_for(version: &str) -> String {
        let bytes = b"x";
        let sha = sha256_hex(bytes);
        let sig = sign_bytes(bytes, &SECRET);
        let url = format!("{DOWNLOAD_PREFIX}v{version}/sweetpad-{version}-windows-amd64-setup.exe");
        format!(
            r#"{{"version":"{version}","notes":"https://github.com/NathanGdS/sweetpad/releases/tag/v{version}","pub_date":"2026-11-27T00:00:00Z","platforms":{{"windows-x86_64":{{"url":"{url}","sha256":"{sha}","signature":"{sig}"}}}}}}"#
        )
    }

    fn workspace_with_updater<'a>(
        cx: &'a mut TestAppContext,
        current_version: &'static str,
        manifest: Result<String, String>,
    ) -> (
        Entity<Workspace>,
        Entity<Updater>,
        &'a mut VisualTestContext,
    ) {
        let _dir = test_support::init(cx);
        let updater = cx.update(|cx| {
            cx.global_mut::<crate::app_state::AppState>().version = current_version;
            let client = Arc::new(StubClient(Mutex::new(manifest)));
            let spawner = Arc::new(NoopSpawner);
            let u = cx.new(|_| Updater::with_deps(client, spawner, public_key_for(&SECRET), true));
            cx.set_global(GlobalUpdater(u.clone()));
            u
        });
        let (ws, cx) = cx.add_window_view(Workspace::new);
        cx.run_until_parked();
        (ws, updater, cx)
    }

    #[gpui::test]
    fn bar_hidden_when_idle(cx: &mut TestAppContext) {
        let (_ws, _u, cx) = workspace_with_updater(cx, "0.1.0", Ok(manifest_for("0.1.0")));
        assert!(cx.debug_bounds("update-bar").is_none());
    }

    #[gpui::test]
    fn bar_shows_available_and_later_dismisses(cx: &mut TestAppContext) {
        let (_ws, u, cx) = workspace_with_updater(cx, "0.1.0", Ok(manifest_for("0.2.0")));
        u.update(cx, |u, cx| u.check(false, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("update-bar").is_some());
        let later = cx.debug_bounds("update-later").expect("Later button");
        cx.simulate_click(later.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("update-bar").is_none());
    }

    #[gpui::test]
    fn manual_check_shows_up_to_date_then_hides(cx: &mut TestAppContext) {
        let (_ws, u, cx) = workspace_with_updater(cx, "0.1.0", Ok(manifest_for("0.1.0")));
        u.update(cx, |u, cx| u.check(true, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("update-bar").is_some());
        cx.executor()
            .advance_clock(UP_TO_DATE_HIDE_DELAY + Duration::from_millis(50));
        cx.run_until_parked();
        assert!(cx.debug_bounds("update-bar").is_none());
    }
}
