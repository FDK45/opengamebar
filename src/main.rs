#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    if !opengamebar::platform::first_instance() {
        return Ok(());
    }
    let result = opengamebar::ui::run();
    opengamebar::update::restart_if_wanted();
    result
}
