//! Description of all settings: the basis for ogb and AGENTS.md.
use crate::config::Config;
use crate::keys::{key_name, parse_key};
use serde_json::{Value, json};

pub enum Kind {
    Switch,
    Number(f64, f64),
    Whole(i64, i64),
    Choice(&'static [&'static str]),
    /// Choice that is stored in the file as a number starting at 0
    Index(&'static [&'static str]),
    Key,
    Secret,
    Text,
    /// Has its own way; the text says which
    Special(&'static str),
}

pub struct Opt {
    pub key: &'static str,
    pub kind: Kind,
    pub about: &'static str,
}

const fn opt(key: &'static str, kind: Kind, about: &'static str) -> Opt {
    Opt { key, kind, about }
}

pub const OPTIONS: &[Opt] = &[
    opt("auto_mix", Kind::Switch, "Master switch for all mix rules."),
    opt(
        "balance",
        Kind::Switch,
        "Keep the game as audible as before while the user or someone in voice chat talks: raises the game by up to 6 dB, or lowers voice chat and music if the game is already at 100 %.",
    ),
    opt("chat_mix", Kind::Whole(-100, 100), "Game against voice chat. 0: both as loud as the user set them. 40: the game 40 % quieter. -40: the voice chat 40 % quieter."),
    opt(
        "music_watching",
        Kind::Switch,
        "Turn the music up while the user is out of the round and watches the others. It fades in and out evenly and drops when anyone talks. Needs a game that reports this: Counter-Strike 2, Rocket League, or any game through `game report`.",
    ),
    opt(
        "music_between_rounds",
        Kind::Switch,
        "Before a round begins, if the game reports it, the music keeps playing and gets quieter slowly, over about 12 seconds; once the round is decided it is back up, even if the user is still alive. Off: the round rules count as long as the user is alive.",
    ),
    opt(
        "pause_without_rounds",
        Kind::Whole(0, 100),
        "Music volume in percent where a general rule pauses the music while playing, but the game does not report its rounds. Such a game counts as playing for as long as it is in front, so the music would never come back. 0 = pause anyway. Rules made for a single game are not changed.",
    ),
    opt(
        "rocket_league",
        Kind::Switch,
        "Rocket League reports its matches through its official Stats API: playing, goal, replay, overtime, menu. Changes `PacketSendRate` in the game's `DefaultStatsAPI.ini`; the game must be restarted once. Off takes that back. OpenGameBar only listens, on this computer.",
    ),
    opt("restore_seconds", Kind::Number(0.3, 5.0), "Seconds from the last word until everything is back at its normal volume. Also how long the fades between rounds take."),
    opt("music_watching_volume", Kind::Number(0.0, 1.0), "Volume of the music then, 1 = full. Volume shortcuts used while watching change this."),
    opt(
        "music_player",
        Kind::Text,
        "Process name of the music player, e.g. `spotify` or `vlc`, or `auto`: whichever known player runs. The app name `music` in rules and shortcuts means this player; it can be paused if the system's media controls know it.",
    ),
    opt("music_player_auto", Kind::Special("Use `set music_player auto`, or name a player."), "The player was not chosen by the user and follows the one that runs."),
    opt(
        "rules",
        Kind::Special("Use `rule list`, `rule preset`, `rule add`, `rule remove`, `rule enable` and `rule disable`."),
        "Mix rules: when something happens, make a program quieter or pause the music.",
    ),
    opt(
        "game_rules",
        Kind::Special("Use the `rule` commands with `--game <process>` in front, e.g. `rule --game cs2 preset Focus`; `rule --game cs2 reset` goes back to the general rules."),
        "Games that have their own rules instead of the general ones.",
    ),
    opt(
        "party",
        Kind::Switch,
        "Party Mode: while music plays, `party_rules` replace all other mix rules. The music comes first, the game steps back, and the music drops sharply when someone talks or it gets tight. Also mutes the music kits in Counter-Strike 2.",
    ),
    opt("party_rules", Kind::Special("Use the `rule` commands with `--party` in front, e.g. `rule --party preset FiftyFifty`."), "Mix rules of the Party Mode."),
    opt("own_presets", Kind::Special("Use `rule save <name>`, `rule preset <name>` and `rule forget <name>`."), "Mixes the user saved under a name."),
    opt(
        "casual_rounds",
        Kind::Switch,
        "Use the round rules also where nothing is at stake, for example warmup and deathmatch. Off: the music stays even there and only talking lowers it.",
    ),
    opt(
        "cs2_kits_off",
        Kind::Switch,
        "Mute the CS2 music kits while the music player is running (bomb and 10-second music stay). Works through a config file that the game's autoexec.cfg loads on start; OpenGameBar adds that line itself. If the kits still play after a restart of CS2, the user adds the launch option `+exec opengamebar_music` in Steam.",
    ),
    opt("tray_explained", Kind::Special("Managed by OpenGameBar."), "The hint about the icon next to the clock was shown."),
    opt(
        "cable_by_us",
        Kind::Special("Managed by OpenGameBar, see `cable`."),
        "OpenGameBar set up the driver for the virtual microphone and removes it again when it is uninstalled.",
    ),
    opt("xbox_bar_saved", Kind::Special("Managed by OpenGameBar."), "How the Xbox Game Bar was set before `ogb xbox-bar off`."),
    opt("cs2_kits_saved", Kind::Special("Managed by OpenGameBar."), "The music kit volumes the user had before."),
    opt(
        "games",
        Kind::Special("Use `game list`, `game add <process>` and `game remove <process>`."),
        "Programs that count as a game. Being in front counts as playing, unless the game (Counter-Strike 2 and Rocket League, once connected) or a script (`game report`) reports its state.",
    ),
    opt("voice", Kind::Key, "The key the player holds to talk in games. It counts as talking for the mix rules and mutes the chosen voice chats. Not set until the user names it."),
    opt(
        "mute_apps",
        Kind::Special("Use `mute list`, `mute add <app>` and `mute remove <app>`."),
        "Voice chats whose microphone is muted while the in-game voice key is held. Works with any program that uses the microphone.",
    ),
    opt(
        "noise_filter",
        Kind::Switch,
        "Remove fans, typing, blowing and whistling from the microphone. Windows needs a virtual microphone first: `cable install`. Every voice chat and game then has to use the microphone OpenGameBar Microphone; `check` tells its exact name.",
    ),
    opt(
        "noise_filter_strong",
        Kind::Switch,
        "Stronger level of `noise_filter`: also removes key clicks, breathing and vacuum cleaners almost completely. Needs about a tenth of a processor core. On a computer too slow for it, the normal level runs.",
    ),
    opt("voice_from_game", Kind::Switch, "Read the in-game voice key from the settings of the game, if OpenGameBar knows how (CS2). Otherwise `voice` applies."),
    opt("microphone", Kind::Text, "Name of the real microphone, used by the noise filter and the loudness warning. Empty: the system default. Windows only."),
    opt(
        "mute_all",
        Kind::Switch,
        "Mute every voice chat while the in-game voice key is held, also ones installed later. Never the game itself, never recording programs. `mute_apps` is ignored then.",
    ),
    opt("mute_except", Kind::Special("Use `mute add <app>` and `mute remove <app>` while mute_all is on."), "Voice chats that stay open although mute_all is on."),
    opt(
        "voice_gate",
        Kind::Switch,
        "Keep the microphone closed in voice chats and open it only while the user talks. Applies to the chosen voice chats, or to all if none is chosen. The very first sound of a sentence can get lost.",
    ),
    opt(
        "dictation_apps",
        Kind::Special("Use `dictation list`, `dictation add <app>` and `dictation remove <app>`."),
        "Programs the user dictates to. The same voice chats are muted while one of them uses the microphone.",
    ),
    opt(
        "gallery_folders",
        Kind::Special("Use `gallery folders add <path>` and `gallery folders remove <path>`."),
        "More folders with screenshots and videos for the gallery. One folder per game inside is recognised.",
    ),
    opt(
        "break_after",
        Kind::Whole(0, 600),
        "Minutes of playing after which the overlay says how long it has been, again after each further such time. 0 = never. Waits for the end of the round where the game reports it.",
    ),
    opt(
        "battery_warning",
        Kind::Whole(0, 50),
        "Percent from which on the overlay warns once about a weak battery. 0 = never. Windows: laptop and Xbox controllers. Linux: every battery the system knows.",
    ),
    opt(
        "message_private",
        Kind::Switch,
        "While OpenGameBar records or a streaming program such as OBS is open, the overlay shows only which program has a message, not who writes or what. Screen sharing in Discord cannot be noticed.",
    ),
    opt(
        "clip_hevc",
        Kind::Switch,
        "Write new clips as H.265 instead of H.264: a better picture at the same size, but some browsers and older devices cannot play it. Ignored if the computer has no encoder for it.",
    ),
    opt("clip_size", Kind::Whole(0, 2000), "Largest size of a new clip in MB, so that it fits into a chat; picture size and quality follow from it. 0 = best quality."),
    opt(
        "replay",
        Kind::Switch,
        "Keep the last seconds in memory while a game is in front, so that the action `SaveReplay` can save them as a video afterwards. Records the screen and all sound the whole time, but writes nothing to the disk until the user saves. Off by default; ask before switching it on.",
    ),
    opt("replay_seconds", Kind::Whole(10, 300), "How many seconds are kept for `replay`. Needs about 1.5 to 4 MB of memory per second, depending on the resolution."),
    opt(
        "record_voice",
        Kind::Switch,
        "Put the user's microphone into recordings too, cleaned if the noise filter runs. It is recorded even while voice chats are muted, so ask before switching it on.",
    ),
    opt(
        "share_with",
        Kind::Choice(&["youtube", "streamable", "litterbox"]),
        "Service offered first when the user shares a clip. YouTube and Streamable: their upload page opens in the browser. Litterbox: the app uploads the clip and copies the link.",
    ),
    opt("game_voice", Kind::Special("Use `game voice <process> <key|general>`."), "Games in which the user holds another key to talk."),
    opt("warn_loud", Kind::Switch, "Warn when the player talks too loudly for the room. Only possible after the user calibrated their voice in the app."),
    opt("loud_limit", Kind::Number(0.1, 1.8), "When to warn: 0 = normal voice, 1 = loud, 2 = very loud. Lower warns earlier."),
    opt("loud_night", Kind::Number(0.0, 1.0), "How much lower the limit is at night. 0 = the same all day."),
    opt("loud_night_from", Kind::Whole(0, 23), "Hour at which the night begins for `loud_night`."),
    opt("loud_night_to", Kind::Whole(0, 23), "Hour at which it ends."),
    opt("loud_only_at_night", Kind::Switch, "Warn only between `loud_night_from` and `loud_night_to`, never by day."),
    opt(
        "loud_walls",
        Kind::Switch,
        "For neighbours behind a wall: low voices, which go through walls more easily, count more in the loudness verdict, high ones less. An estimate; the app does not know the walls.",
    ),
    opt(
        "loud_growth",
        Kind::Number(2.0, 30.0),
        "Seconds of being too loud until the glow has grown from the screen edge to the whole screen. Much faster for someone who is much too loud.",
    ),
    opt("flash", Kind::Switch, "Show the growing red glow for the loudness warning."),
    opt("flash_everywhere", Kind::Switch, "Show the glow on every screen, not only on the one with the game."),
    opt("flash_strength", Kind::Number(0.2, 1.0), "How opaque the glow may get."),
    opt("warn_beep", Kind::Switch, "Also play a short beep for the loudness warning."),
    opt("overlay", Kind::Switch, "Show the in-game overlay at all."),
    opt("overlay_only_in_game", Kind::Switch, "Show song, voice chat and performance only over games, not on the desktop. Warnings, muting and volume always show."),
    opt(
        "overlay_items",
        Kind::Special("Use `overlay list`, `overlay set <part> <off|events|always>` and `overlay move <part> <position>`."),
        "Which parts the overlay shows, when, and in which order.",
    ),
    opt("overlay_anchor", Kind::Index(&["top-left", "top-center", "top-right", "bottom-left", "bottom-center", "bottom-right"]), "Where the overlay sits on the screen."),
    opt("overlay_margin", Kind::Number(0.0, 300.0), "Distance of the overlay from the screen edge."),
    opt("overlay_scale", Kind::Number(0.7, 1.6), "Overlay size, 1 = normal."),
    opt("overlay_games", Kind::Special("Use `overlay place`."), "Games over which the overlay has its own corner, distance, size and detail."),
    opt(
        "overlay_nudge",
        Kind::Special("Set by moving the overlay with the mouse (action `Arrange`)."),
        "Distance of the overlay from its corner. `reset overlay_nudge` puts it back.",
    ),
    opt("overlay_opacity", Kind::Number(0.3, 1.0), "Opacity of the overlay background."),
    opt(
        "message_apps",
        Kind::Special("Use `messages list`, `messages add <app>` and `messages remove <app>`."),
        "Programs whose notifications the overlay shows over a game, for example whatsapp. Empty: no notification is read. Private; ask the user first.",
    ),
    opt("message_text", Kind::Switch, "Show the text of a message too. Off: only who writes."),
    opt(
        "teamspeak_key",
        Kind::Secret,
        "API key for TeamSpeak 3, found in TeamSpeak under Tools > Options > Addons > ClientQuery > Settings. Lets the overlay show mute state and who is talking.",
    ),
    opt(
        "discord",
        Kind::Switch,
        "Show who is talking in Discord. Discord then asks the user for permission, so tell them first. Until Discord approves OpenGameBar it refuses everyone who is not an invited tester. Off gives the permission back.",
    ),
    opt("language", Kind::Choice(&["auto", "en", "de", "es", "pt", "fr", "ru", "pl", "tr", "zh"]), "Language of the app; auto follows the system."),
    opt("theme", Kind::Choice(&["auto", "light", "dark"]), "Appearance; auto follows the system."),
    opt("menu_entry", Kind::Switch, "Keep an entry in the start menu, or the application menu on Linux, that points to this folder. Applied when the app starts."),
    opt("auto_update", Kind::Switch, "Look for a new version on GitHub every six hours, never during a game, and install it for the next start."),
    opt("close_to_tray", Kind::Switch, "Keep running next to the clock when the window is closed (Windows only)."),
    opt("bindings", Kind::Special("Use `bind list`, `bind add`, `bind remove`, `bind enable` and `bind disable`."), "Keyboard, mouse and volume wheel shortcuts."),
    opt("voice_profile", Kind::Special("Only the user can create it: app > Voice > Calibrate."), "The learned voice profile for the loudness warning."),
    opt(
        "detect_games",
        Kind::Switch,
        "Recognise games by themselves: from the list Windows keeps, from the folders of launchers, or when a program fills the screen and keeps the graphics card busy.",
    ),
    opt("not_games", Kind::Special("Use `game remove <process>`."), "Programs that must never count as a game."),
    opt("gsi_token", Kind::Special("Managed by OpenGameBar; `connect-cs2` uses it."), "Secret shared with CS2 so that only the game can report its state."),
    opt("version", Kind::Special("Managed by OpenGameBar."), "Layout of the settings file."),
];

pub fn find(key: &str) -> Result<&'static Opt, String> {
    // names until 0.6.0
    let key = match key {
        "drunk" => "party",
        "drunk_rules" => "party_rules",
        key => key,
    };
    OPTIONS.iter().find(|o| o.key == key).ok_or_else(|| {
        let near = OPTIONS.iter().filter(|o| o.key.contains(key) || key.contains(o.key)).map(|o| o.key).collect::<Vec<_>>();
        let tip = if near.is_empty() { "run `ogb options` for the full list".into() } else { format!("did you mean {}?", near.join(", ")) };
        format!("unknown option \"{key}\"; {tip}")
    })
}

/// Readable value; secrets are never printed.
pub fn read(config: &Config, option: &Opt) -> Value {
    let raw = serde_json::to_value(config).unwrap_or_default()[option.key].clone();
    match (&option.kind, option.key) {
        (Kind::Secret, _) | (_, "gsi_token") => json!(if raw.as_str().is_some_and(|s| !s.is_empty()) { "(set)" } else { "(not set)" }),
        (_, "voice_profile") => json!(if raw.is_null() { "(not calibrated)" } else { "(calibrated)" }),
        (Kind::Key, _) => json!(key_name(raw.as_u64().unwrap_or(0) as u32)),
        (Kind::Index(names), _) => json!(names.get(raw.as_u64().unwrap_or(0) as usize)),
        // do not print f32 as 0.6000000238
        (Kind::Number(..), _) => json!((raw.as_f64().unwrap_or(0.0) * 1000.0).round() / 1000.0),
        _ => raw,
    }
}

pub fn write(config: &mut Config, option: &Opt, text: &str) -> Result<(), String> {
    let text = text.trim();
    let bad = |allowed: String| Err(format!("{}: \"{text}\" is not allowed; use {allowed}", option.key));
    let value = match &option.kind {
        Kind::Switch => match text.to_lowercase().as_str() {
            "on" | "true" | "yes" | "1" => json!(true),
            "off" | "false" | "no" | "0" => json!(false),
            _ => return bad("on or off".into()),
        },
        Kind::Number(low, high) => match text.parse::<f64>() {
            Ok(v) if (*low..=*high).contains(&v) => json!(v as f32),
            _ => return bad(format!("a number from {low} to {high}")),
        },
        Kind::Whole(low, high) => match text.parse::<i64>() {
            Ok(v) if (*low..=*high).contains(&v) => json!(v),
            _ => return bad(format!("a whole number from {low} to {high}")),
        },
        Kind::Choice(names) if names.contains(&text) => json!(text),
        Kind::Index(names) if names.contains(&text) => json!(names.iter().position(|n| *n == text)),
        Kind::Choice(names) | Kind::Index(names) => return bad(names.join(", ")),
        Kind::Key => json!(parse_key(text)?),
        Kind::Secret | Kind::Text => json!(text),
        Kind::Special(how) => return Err(format!("{} cannot be set directly. {how}", option.key)),
    };
    if option.key == "warn_loud" && value == json!(true) && config.voice_profile.is_none() {
        return Err("warn_loud needs a calibrated voice first. Ask the user to open OpenGameBar > Voice > Calibrate (a few seconds of normal talking).".into());
    }
    let mut all = serde_json::to_value(&*config).map_err(|e| e.to_string())?;
    if option.key == "music_player" {
        let auto = text.eq_ignore_ascii_case("auto");
        all["music_player_auto"] = json!(auto);
        if auto {
            *config = serde_json::from_value(all).map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    all[option.key] = value;
    *config = serde_json::from_value(all).map_err(|e| e.to_string())?;
    Ok(())
}

/// Machine-readable description
pub fn describe(option: &Opt) -> Value {
    let default = read(&Config::default(), option);
    let (kind, allowed) = match &option.kind {
        Kind::Switch => ("switch", json!(["on", "off"])),
        Kind::Number(low, high) => ("number", json!({ "min": low, "max": high })),
        Kind::Whole(low, high) => ("whole number", json!({ "min": low, "max": high })),
        Kind::Choice(names) | Kind::Index(names) => ("choice", json!(names)),
        Kind::Key => ("key", json!("a key name such as V, F8, Mouse 4, Page Up")),
        Kind::Text => ("text", json!("any text, or \"\" for the default")),
        Kind::Secret => ("secret", json!("text; never printed back")),
        Kind::Special(how) => ("special", json!(how)),
    };
    json!({ "key": option.key, "about": option.about, "type": kind, "allowed": allowed, "default": default })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_is_described() {
        let config = serde_json::to_value(Config::default()).unwrap();
        for key in config.as_object().unwrap().keys() {
            assert!(OPTIONS.iter().any(|o| o.key == key), "{key} is missing in OPTIONS");
        }
        for o in OPTIONS {
            assert!(config.get(o.key).is_some(), "{} no longer exists", o.key);
        }
    }

    #[test]
    fn agents_md_names_every_option_action_and_part() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/AGENTS.md")).unwrap();
        let names = OPTIONS.iter().map(|o| o.key.to_string());
        let actions = crate::config::Action::ALL.iter().map(|a| format!("{a:?}"));
        let parts = crate::config::Part::ALL.iter().map(|p| format!("{p:?}"));
        for name in names.chain(actions).chain(parts) {
            assert!(text.contains(&format!("`{name}`")), "AGENTS.md: `{name}` is missing");
        }
    }

    #[test]
    fn allowed_limits_stay_the_same_after_loading() {
        for o in OPTIONS {
            let edges = match &o.kind {
                Kind::Number(a, b) => vec![a.to_string(), b.to_string()],
                Kind::Whole(a, b) => vec![a.to_string(), b.to_string()],
                Kind::Choice(n) | Kind::Index(n) => n.iter().map(|s| s.to_string()).collect(),
                _ => continue,
            };
            for edge in edges {
                let mut config = Config::default();
                write(&mut config, o, &edge).unwrap();
                let before = read(&config, o);
                config.clamp();
                assert_eq!(read(&config, o), before, "{} = {edge}", o.key);
            }
        }
    }

    #[test]
    fn understandable_errors() {
        let mut c = Config::default();
        let mut set = |key: &str, value: &str| find(key).and_then(|o| write(&mut c, o, value));
        assert!(set("overlay_margin", "900").unwrap_err().contains("from 0 to 300"));
        assert!(set("loud_limit", "NaN").is_err());
        assert!(set("overlay_anchor", "middle").unwrap_err().contains("top-left"));
        assert!(set("warn_loud", "on").unwrap_err().contains("Calibrate"));
        assert!(set("bindings", "x").unwrap_err().contains("bind add"));
        assert!(set("margin", "x").unwrap_err().contains("overlay_margin"));
    }

    #[test]
    fn secrets_stay_secret() {
        let mut c = Config { gsi_token: "secret1".into(), ..Config::default() };
        write(&mut c, find("teamspeak_key").unwrap(), "secret2").unwrap();
        for o in OPTIONS {
            assert!(!read(&c, o).to_string().contains("secret"));
        }
    }
}
