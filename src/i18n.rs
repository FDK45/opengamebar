//! Language: English is the default, German on a German system or on request.
use std::sync::atomic::{AtomicBool, Ordering};

static GERMAN: AtomicBool = AtomicBool::new(false);

/// `choice` is "auto", "en" or "de".
pub fn set(choice: &str) {
    let german = match choice {
        "de" => true,
        "en" => false,
        _ => crate::platform::system_is_german(),
    };
    GERMAN.store(german, Ordering::Relaxed);
}

pub fn tr(en: &'static str, de: &'static str) -> &'static str {
    if GERMAN.load(Ordering::Relaxed) { de } else { en }
}
