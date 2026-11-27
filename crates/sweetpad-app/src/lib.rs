//! SweetPad desktop app.

pub mod actions;
pub mod editor;
pub mod keymap;

use std::path::PathBuf;

use gpui::{App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, size};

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

/// Placeholder root view until the workspace exists.
pub struct HelloView;

impl Render for HelloView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child("SweetPad")
    }
}

/// Starts the app and blocks until it quits.
pub fn run(_options: Options) {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("SweetPad".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| cx.new(|_| HelloView),
        )
        .expect("failed to open the main window");
        cx.activate(true);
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
        let window = cx.add_window(|_, _| HelloView);
        window.update(cx, |_, _, _| {}).unwrap();
    }
}
