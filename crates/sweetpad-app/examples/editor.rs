//! Manual check of the editor: `cargo run -p sweetpad-app --example editor`.
//! Sample text has CRLF line endings, emoji, a 20k-char line and 2k lines.

use gpui::{
    App, Bounds, Context, Entity, Focusable, Window, WindowBounds, WindowOptions, div, prelude::*,
    px, rgb, size,
};
use sweetpad_app::editor::{Editor, EditorMode};

struct Root {
    editor: Entity<Editor>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xffffff))
            .p(px(12.))
            .child(self.editor.clone())
    }
}

fn sample_text() -> String {
    let mut text = String::from(
        "SweetPad editor check\r\nCRLF line endings, emoji 👍🏽 🙂 漢字, ZWJ 👨‍👩‍👧\r\n\r\n",
    );
    text.push_str(&"long ".repeat(4_000));
    text.push_str("\r\n");
    for i in 0..2_000 {
        text.push_str(&format!(
            "line {i}: the quick brown fox jumps over the lazy dog\r\n"
        ));
    }
    text
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.bind_keys(sweetpad_app::keymap::bindings());
        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| {
                    let text = sample_text();
                    let editor = cx.new(|cx| Editor::new(EditorMode::MultiLine, &text, cx));
                    cx.new(|_| Root { editor })
                },
            )
            .expect("failed to open window");
        window
            .update(cx, |root, window, cx| {
                window.focus(&root.editor.focus_handle(cx), cx);
            })
            .ok();
        cx.activate(true);
    });
}
