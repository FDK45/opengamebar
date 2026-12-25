//! Sprache: Englisch ist Standard, Deutsch bei deutschem System oder auf Wunsch.
use std::sync::atomic::{AtomicBool, Ordering};

static GERMAN: AtomicBool = AtomicBool::new(false);

/// `choice` ist "auto", "en" oder "de".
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
