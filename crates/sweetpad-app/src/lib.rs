//! SweetPad desktop app.

pub mod actions;
pub mod app_state;
pub mod document;
pub mod editor;
pub mod files;
pub mod keymap;
pub mod logging;
pub mod notes;
pub mod persistence;
#[cfg(windows)]
pub mod single_instance;
pub mod startup;
#[cfg(test)]
pub mod test_support;
pub mod theme;
pub mod update_key;
pub mod updater;
pub mod views;

use std::path::PathBuf;

use gpui::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};

use crate::app_state::AppState;
use crate::views::workspace::Workspace;

/// App version, stamped from the release tag by `build.rs` ("0.0.0" for local builds).
pub const VERSION: &str = env!("SWEETPAD_VERSION");

/// Command line options.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Options {
    /// Overrides `%APPDATA%\SweetPad` (tests, dev runs, startup measurement).
    pub data_dir: Option<PathBuf>,
    /// Log the time from process start to the first painted frame.
    pub measure_startup: bool,
    /// Quit right after the first frame (used by the startup measurement script).
    pub exit_after_first_frame: bool,
}

impl Options {
    /// Parses `std::env::args()`-style arguments; the first item is the program name.
    /// Unknown flags are ignored so a newer installer can pass flags an older app lacks.
    pub fn parse(args: impl Iterator<Item = String>) -> Options {
        let mut options = Options::default();
        let mut args = args.skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--data-dir" => options.data_dir = args.next().map(PathBuf::from),
                "--measure-startup" => options.measure_startup = true,
                "--exit-after-first-frame" => options.exit_after_first_frame = true,
                _ => {}
            }
        }
        options
    }
}

/// Starts the app and blocks until it quits.
pub fn run(options: Options) {
    let root = options
        .data_dir
        .clone()
        .unwrap_or_else(sweetpad_core::store::Store::default_root);
    #[cfg(windows)]
    let instance = match single_instance::SingleInstance::acquire(&root) {
        single_instance::Acquired::First(instance) => instance,
        single_instance::Acquired::Second => {
            // Never run two writers on one data folder: hand over and leave, even if the
            // first instance did not answer (it may be closing).
            if let Err(e) = single_instance::signal_first(&root) {
                eprintln!("SweetPad is already running but did not respond: {e}");
            }
            return;
        }
    };
    gpui_platform::application().run(move |cx: &mut App| {
        let state = AppState::new(root);
        logging::init(&state.store.logs_dir());
        log::info!("SweetPad {VERSION} starting");
        theme::init(Vec::new(), state.settings.theme.as_deref(), cx);
        cx.set_global(state);
        cx.bind_keys(keymap::bindings());

        let window_bounds = persistence::saved_window(cx)
            .map(persistence::window_bounds)
            .unwrap_or_else(|| {
                WindowBounds::Windowed(Bounds::centered(None, size(px(900.), px(600.)), cx))
            });
        let measure = options.measure_startup;
        let exit_after_first_frame = options.exit_after_first_frame;
        let main_window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(window_bounds),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("SweetPad".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    if measure || exit_after_first_frame {
                        window.on_next_frame(move |_, cx| {
                            let ms = startup::StartupTimer::from_process_start().elapsed_ms();
                            if measure {
                                use std::io::Write;
                                let line = startup::StartupTimer::report_line(ms);
                                let _ = writeln!(std::io::stdout(), "{line}");
                                log::info!("{line}");
                            }
                            if exit_after_first_frame {
                                cx.quit();
                            }
                        });
                    }
                    cx.new(|cx| Workspace::new(window, cx))
                },
            )
            .expect("failed to open the main window");
        #[cfg(windows)]
        {
            // A second launch asks this one to come to the front.
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
            instance.listen(move || {
                let _ = tx.unbounded_send(());
            });
            cx.spawn(async move |cx| {
                use futures::StreamExt;
                while rx.next().await.is_some() {
                    main_window
                        .update(cx, |_, window, _| window.activate_window())
                        .ok();
                }
            })
            .detach();
        }
        persistence::start_background_jobs(cx);
        updater::Updater::init(cx);
        cx.activate(true);
        // Last chance to get every note on disk.
        cx.on_app_quit(|cx| {
            persistence::flush_all(cx);
            async {}
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn version_defaults_to_dev() {
        assert_eq!(VERSION, "0.0.0");
    }

    #[test]
    fn parses_flags() {
        let o = Options::parse(
            [
                "sweetpad",
                "--data-dir",
                r"C:\x",
                "--measure-startup",
                "--exit-after-first-frame",
            ]
            .map(String::from)
            .into_iter(),
        );
        assert_eq!(o.data_dir, Some(PathBuf::from(r"C:\x")));
        assert!(o.measure_startup && o.exit_after_first_frame);
    }

    #[test]
    fn unknown_flags_are_ignored() {
        assert_eq!(
            Options::parse(["sweetpad", "--nope"].map(String::from).into_iter()),
            Options::default()
        );
    }

    #[gpui::test]
    fn opens_root_window(cx: &mut gpui::TestAppContext) {
        let _dir = test_support::init(cx);
        let window = cx.add_window(Workspace::new);
        window.update(cx, |_, _, _| {}).unwrap();
    }
}
