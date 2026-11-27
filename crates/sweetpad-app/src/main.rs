// Release builds are a GUI app with no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    sweetpad_app::startup::mark_process_start();
    sweetpad_app::run(sweetpad_app::Options::parse(std::env::args()));
}
