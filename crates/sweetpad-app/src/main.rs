// Release builds are a GUI app with no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    sweetpad_app::run(sweetpad_app::Options::parse(std::env::args()));
}
