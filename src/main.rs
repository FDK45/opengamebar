#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    if !opengamebar::platform::first_instance() {
        return Ok(());
    }
    let result = opengamebar::ui::run();
    if let Err(error) = &result {
        // without a console the app would otherwise vanish without a word
        opengamebar::platform::fatal(&format!(
            "{}\n\n{error}",
            opengamebar::i18n::tr(
                "OpenGameBar could not open its window. Updating the graphics driver usually helps.",
                "OpenGameBar konnte sein Fenster nicht öffnen. Meist hilft ein aktueller Grafiktreiber."
            )
        ));
    }
    opengamebar::update::restart_if_wanted();
    result
}
