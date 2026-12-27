//! Messages from messengers for the overlay, taken from the notifications of the system.
//! Off until the user picks a program. Only its messages are kept, only in memory and only
//! for a few seconds; nothing is written to a file, printed or sent.
use crate::config::{Config, Part, Show, app_label};
use crate::engine::{State, lock};
use crate::platform::{self, Inbox};
use std::time::{Duration, Instant};

/// Long enough to glance at it after a fight
pub const STAYS: Duration = Duration::from_secs(7);
/// More at once would cover the game
const AT_ONCE: usize = 3;
const LONGEST: usize = 160;

/// Offered in the app; any other program works too, by its name
pub const KNOWN: [(&str, &str); 7] = [
    ("whatsapp", "WhatsApp"),
    ("signal", "Signal"),
    ("telegram", "Telegram"),
    ("discord", "Discord"),
    ("microsoft teams", "Microsoft Teams"),
    ("slack", "Slack"),
    ("messenger", "Messenger"),
];

/// A notification as the system delivers it
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Incoming {
    pub app: String,
    pub title: String,
    pub text: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Message {
    /// as in `Config::message_apps`
    pub app: String,
    pub from: String,
    /// Empty if the user only wants to see who writes
    pub text: String,
}

/// Lower case words without punctuation: "WhatsApp-Desktop" and "whatsapp desktop" are the same
pub fn plain_name(name: &str) -> String {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

pub fn label(app: &str) -> String {
    KNOWN.iter().find(|(key, _)| *key == app).map_or_else(|| app_label(app), |(_, name)| name.to_string())
}

/// The chosen program this sender belongs to. Whole words only: SignalRGB is not Signal.
pub fn chosen<'a>(apps: &'a [String], sender: &str) -> Option<&'a String> {
    let sender = format!(" {} ", plain_name(sender));
    apps.iter().find(|app| sender.contains(&format!(" {app} ")))
}

/// One line, without characters that could turn the text around or break the overlay
fn clean(text: &str) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let line = text.split_whitespace().map(|w| w.chars().filter(|c| !hidden(*c)).collect::<String>()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LONGEST { line } else { line.chars().take(LONGEST).chain(['…']).collect() }
}

/// What the overlay may show of it, if anything
fn accept(config: &Config, new: &Incoming) -> Option<Message> {
    let app = chosen(&config.message_apps, &new.app)?.clone();
    let from = clean(&new.title);
    let text = if config.message_text { clean(&new.text) } else { String::new() };
    (!from.is_empty() || !text.is_empty()).then_some(Message { app, from, text })
}

/// The newest at the bottom; a second message of the same person takes the place of the first
fn add(list: &mut Vec<(Message, Instant)>, new: Message, now: Instant) {
    list.retain(|(m, _)| (&m.app, &m.from) != (&new.app, &new.from));
    list.push((new, now));
    let extra = list.len().saturating_sub(AT_ONCE);
    list.drain(..extra);
}

/// Does the user want messages at all?
pub fn wanted(config: &Config) -> bool {
    config.overlay && !config.message_apps.is_empty() && config.overlay_items.iter().any(|i| i.part == Part::Messages && i.show != Show::Off)
}

/// Reads only while a message could be shown. What arrived before is never fetched later.
pub fn watch(state: State) {
    platform::init_thread();
    let mut inbox: Option<Inbox> = None;
    loop {
        let (config, playing) = {
            let mut s = lock(&state);
            s.live.messages.retain(|(_, at)| at.elapsed() < STAYS);
            let wanted = wanted(&s.config);
            let playing = wanted && s.live.over_game(&s.config);
            // the settings are only copied if they are needed
            (wanted.then(|| s.config.clone()), playing)
        };
        let Some(config) = config else {
            if inbox.take().is_some() {
                let mut s = lock(&state);
                s.live.messages.clear();
                s.live.messages_blocked = false;
            }
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        let inbox = inbox.get_or_insert_default();
        let allowed = inbox.allowed();
        let new = if allowed && playing {
            inbox.read(&|sender| chosen(&config.message_apps, sender).is_some())
        } else {
            inbox.pause();
            Vec::new()
        };
        {
            let mut s = lock(&state);
            s.live.messages_blocked = !allowed;
            for message in new.iter().filter_map(|n| accept(&config, n)) {
                add(&mut s.live.messages, message, Instant::now());
            }
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn incoming(app: &str, title: &str, text: &str) -> Incoming {
        Incoming { app: app.into(), title: title.into(), text: text.into() }
    }

    fn with(apps: &[&str]) -> Config {
        let mut config = Config::default();
        apps.iter().for_each(|a| config.set_messages(a, true));
        config
    }

    #[test]
    fn nothing_is_read_until_a_program_is_chosen() {
        let mut config = Config::default();
        assert!(!wanted(&config) && accept(&config, &incoming("WhatsApp", "Anna", "Hi")).is_none());
        config.set_messages("whatsapp", true);
        assert!(wanted(&config));
        config.overlay = false;
        assert!(!wanted(&config));
        config.overlay = true;
        config.set_messages("whatsapp", false);
        assert!(!wanted(&config));
    }

    #[test]
    fn only_the_chosen_programs() {
        let config = with(&["signal", "Microsoft Teams"]);
        for (sender, app) in [("Signal", Some("signal")), ("signal-desktop", Some("signal")), ("Signal Beta", Some("signal")), ("Microsoft Teams (work)", Some("microsoft teams"))]
        {
            assert_eq!(accept(&config, &incoming(sender, "Anna", "Hi")).map(|m| m.app).as_deref(), app, "{sender}");
        }
        for other in ["SignalRGB", "WhatsApp", "Teams", "Bank", ""] {
            assert_eq!(accept(&config, &incoming(other, "Anna", "Hi")), None, "{other}");
        }
    }

    #[test]
    fn the_text_can_stay_private() {
        let mut config = with(&["whatsapp"]);
        assert_eq!(accept(&config, &incoming("WhatsApp", "Anna", "Hi")).unwrap().text, "Hi");
        config.message_text = false;
        let message = accept(&config, &incoming("WhatsApp", "Anna", "Hi")).unwrap();
        assert_eq!((message.from.as_str(), message.text.as_str()), ("Anna", ""));
        assert_eq!(accept(&config, &incoming("WhatsApp", "", "Hi")), None, "nothing left to show");
    }

    #[test]
    fn one_harmless_line() {
        assert_eq!(clean("  a\n\nb\t\u{202e}c\u{0007} \u{200b} d "), "a b c d");
        assert_eq!(clean(&"ä".repeat(500)).chars().count(), LONGEST + 1);
    }

    #[test]
    fn at_most_three_and_one_per_person() {
        let (mut list, now) = (Vec::new(), Instant::now());
        let message = |from: &str, text: &str| Message { app: "signal".into(), from: from.into(), text: text.into() };
        for (from, text) in [("A", "1"), ("B", "1"), ("A", "2"), ("C", "1"), ("D", "1")] {
            add(&mut list, message(from, text), now);
        }
        assert_eq!(list.into_iter().map(|(m, _)| m).collect::<Vec<_>>(), [message("A", "2"), message("C", "1"), message("D", "1")]);
    }
}
