#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    if !opengamebar::platform::first_instance() {
        return Ok(());
    }
    opengamebar::ui::run()
}
