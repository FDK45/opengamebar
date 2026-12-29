//! ogb: change everything the app can change. Output is always JSON.
use crate::config::{Action, Binding, Config, Detail, Item, MUSIC, Only, PARTY, Part, Preset, Rule, Shipped, Show, When, app_label, conflict, file, voice_app};
use crate::keys::{chord_name, parse_chord};
use crate::options::{self, OPTIONS};
use crate::{gsi, i18n, platform};
use serde_json::{Value, json};

const HELP: &str = "ogb <command>. Output is JSON; errors go to stderr with exit code 1.
  options [key]                     every setting with meaning, allowed values and default
  get [key]                         current values
  update [check]                    install the newest version for the next start, or only look
  version                           version of this program
  licenses                          licences of OpenGameBar and of the model it brings along
  set <key> <value> [<key> <value>] change settings; all or nothing
  reset <key>                       back to the default
  bind list
  bind add <keys> <action> [--app <name>] [--step <1-50>] [--only-in-game] [--replace]
  bind remove|enable|disable <keys>
  rule [--game <process>] list      general rules, or those of one game
  rule preset <Standard|Focus|Relaxed|Friends>
  rule --party preset <MusicFirst|FiftyFifty>  rules of the Party Mode; list, add, remove work too
  rule add <Playing|Tight|Out|Watching|Desktop|AnyoneTalks|SomeoneTalks|ITalk|Video|Recording|Always> <app> <percent|pause> [--only InGame|WhilePlaying|AtNight]
  rule remove|enable|disable <number from rule list>
  rule save <name>                  keep the current mix as a preset; rule forget <name> deletes it
  rule --game <process> reset       use the general rules for this game again
  game list
  game add|remove <process>         programs that count as a game (found automatically; remove = never)
  game report <process> <starting|playing|watching|idle>  tell the running app what a game is doing (repeat every 20 s)
  game voice <process> <key|general>  the key held to talk in this game, if it is not the one for all games
  dictation list|add <app>|remove <app>  programs the user dictates to; voice chats are muted meanwhile
  gallery                           games with screenshots, recordings and clips, also those of Steam and other programs
  gallery list [--game <name>] [--kind <picture|video>] [--limit <n>]  the files, newest first
  gallery clip <file> <from> <to> [--size <MB>]  cut a part out of a video from the list as a new file; seconds or mm:ss
  gallery link <file>               upload a video from the list to litterbox.catbox.moe for 3 days; anyone with the link can see it
  gallery folders list|add <path>|remove <path>  more folders to look in
  mute list                         voice chats muted while talking in game
  mute add|remove <app>             any program that uses the microphone
  overlay list
  overlay set <part> <off|events|always>
  overlay move <part> <position from 1>
  overlay detail <part> <icon|short|full>
  overlay place                     games with their own place for the overlay
  overlay place <process> anchor <corner> margin <0-300> scale <0.7-1.6> detail <icon|short|full|own>
  overlay place <process> general   the same place as everywhere
  messages list                     messengers whose messages show over a game (none by default)
  messages add|remove <app>         whatsapp, signal, telegram or any name as its notifications show it
  apps                              programs that have sound right now, for --app
  xbox-bar [on|off|restore]         Windows: the Xbox Game Bar that comes with Windows; restore = as before OpenGameBar
  cable install|remove              Windows: the virtual microphone for the noise filter (driver VB-CABLE); Windows asks the user
  connect-cs2                       write the official Game State Integration file for CS2
  connect-teamspeak                 take over the ClientQuery key of TeamSpeak 3, to show who is talking; never prints it
  disconnect-cs2                    remove that file again
  connect-rocket-league             switch on the official Stats API of Rocket League, so that it reports its matches
  disconnect-rocket-league          switch it off again, if OpenGameBar switched it on
  restore                           put volumes and microphones back if the app was killed
  check                             what is ready, what is missing and what to do next
A running OpenGameBar picks up changes within a second. See AGENTS.md.";

/// Reads an enum value, ignoring upper and lower case.
fn pick<T: std::fmt::Debug + Copy>(text: &str, all: &[T]) -> Result<T, String> {
    let names: Vec<String> = all.iter().map(|v| format!("{v:?}")).collect();
    let plain = text.replace(['-', '_', ' '], "");
    let plain = if plain.eq_ignore_ascii_case("drunk") { "Party".into() } else { plain }; // its name until 0.6.0
    // two parts of the overlay until 0.7.0
    let plain = if ["teamspeak", "discord"].iter().any(|old| plain.eq_ignore_ascii_case(old)) { "VoiceChat".into() } else { plain };
    names.iter().position(|n| n.eq_ignore_ascii_case(&plain)).map(|i| all[i]).ok_or_else(|| format!("unknown value \"{text}\"; use {}", names.join(", ")))
}

fn binding(b: &Binding) -> Value {
    let mut value = json!({ "keys": chord_name(b.mods, b.key), "action": b.action, "enabled": b.enabled, "only_in_game": b.only_in_game });
    if b.action.has_app() {
        value["app"] = json!(if b.app.is_empty() { "(app in front)" } else { &b.app });
    }
    if b.action.has_step() {
        value["step"] = json!(b.step);
    }
    value
}

fn bind(config: &mut Config, arguments: &[&str]) -> Result<Value, String> {
    match arguments {
        ["list"] => return Ok(json!(config.bindings.iter().map(binding).collect::<Vec<_>>())),
        ["add", keys, action, rest @ ..] => {
            let (mods, key) = parse_chord(keys)?;
            let mut new = Binding::new(mods, key, pick(action, &Action::ALL)?, "", 5, false);
            let mut replace = false;
            let mut rest = rest.iter();
            while let Some(flag) = rest.next() {
                let mut next = || rest.next().ok_or(format!("{flag} needs a value"));
                match *flag {
                    "--app" => new.app = next()?.to_string(),
                    "--step" => new.step = next()?.parse().ok().filter(|s| (1..=50).contains(s)).ok_or("--step: use 1 to 50")?,
                    "--only-in-game" => new.only_in_game = true,
                    "--replace" => replace = true,
                    other => return Err(format!("unknown flag {other}; use --app, --step, --only-in-game, --replace")),
                }
            }
            if new.action.has_app() && !rest_has_app(arguments) {
                return Err("this action needs --app, for example --app music (or --app \"\" for the app in front)".into());
            }
            if let Some(i) = conflict(&config.bindings, &new, None) {
                if !replace {
                    return Err(format!("{} is already used for {:?}; add --replace to overwrite it", chord_name(mods, key), config.bindings[i].action));
                }
                config.bindings.remove(i);
            }
            config.bindings.push(new);
        }
        [verb @ ("remove" | "enable" | "disable"), keys] => {
            let (mods, key) = parse_chord(keys)?;
            let i = config.bindings.iter().position(|b| (b.mods, b.key) == (mods, key)).ok_or_else(|| format!("no shortcut uses {}; see `bind list`", chord_name(mods, key)))?;
            if *verb == "remove" {
                config.bindings.remove(i);
            } else {
                config.bindings[i].enabled = *verb == "enable";
            }
        }
        _ => return Err("use bind list, add, remove, enable or disable; see `help`".into()),
    }
    config.clamp();
    Ok(json!(config.bindings.iter().map(binding).collect::<Vec<_>>()))
}

fn gallery(config: &mut Config, arguments: &[&str]) -> Result<Value, String> {
    use crate::gallery::{self, Kind};
    let when = |t| {
        let [y, m, d, h, min, s] = platform::local_time(t);
        format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}")
    };
    let picture = |i: &gallery::Item| i.kind == Kind::Picture;
    let video = |config: &Config, file: &str| {
        let mut all = gallery::all(&config.gallery_folders, None).into_iter();
        all.find(|i| i.path == std::path::Path::new(file) && !picture(i)).ok_or("this is no video of the gallery; see `gallery list --kind video`")
    };
    match arguments {
        [] => {
            let all = gallery::all(&config.gallery_folders, None);
            let games = gallery::games(&all).into_iter().map(|(key, name)| {
                let of: Vec<_> = all.iter().filter(|i| gallery::game_key(&i.game) == key).collect();
                let pictures = of.iter().filter(|i| picture(i)).count();
                json!({ "game": name, "pictures": pictures, "videos": of.len() - pictures, "newest": when(of[0].time) })
            });
            Ok(json!(games.collect::<Vec<_>>()))
        }
        ["list", rest @ ..] => {
            let (mut game, mut kind, mut limit) = (None, None, 50);
            for pair in rest.chunks(2) {
                match pair {
                    ["--game", name] => game = Some(gallery::game_key(name)),
                    ["--kind", "picture"] => kind = Some(true),
                    ["--kind", "video"] => kind = Some(false),
                    ["--limit", n] => limit = n.parse().map_err(|_| "--limit needs a number")?,
                    _ => return Err("use gallery list [--game <name>] [--kind <picture|video>] [--limit <n>]".into()),
                }
            }
            let mut all = gallery::all(&config.gallery_folders, None);
            all.retain(|i| game.as_ref().is_none_or(|g| gallery::game_key(&i.game) == *g) && kind.is_none_or(|k| picture(i) == k));
            let files = all.iter().take(limit).map(|i| {
                let source = if i.source.is_empty() { "own folder" } else { i.source };
                json!({ "file": i.path, "game": i.game, "kind": if picture(i) { "picture" } else { "video" }, "from": source, "time": when(i.time), "bytes": i.size })
            });
            Ok(json!({ "total": all.len(), "files": files.collect::<Vec<_>>() }))
        }
        ["clip", file, from, to, rest @ ..] => {
            let size = match rest {
                [] => config.clip_size,
                ["--size", n] => n.parse().ok().filter(|n| *n == 0 || (2..=2000).contains(n)).ok_or("--size: use 2 to 2000 MB, or 0 for the best quality")?,
                _ => return Err("use gallery clip <file> <from> <to> [--size <MB>]".into()),
            };
            let (from, to) = (gallery::parse_time(from).ok_or("from: use seconds or mm:ss")?, gallery::parse_time(to).ok_or("to: use seconds or mm:ss")?);
            gallery::cut(&video(config, file)?, from, to, size, config.clip_hevc && platform::can_hevc()).map(|new| json!({ "written": new }))
        }
        ["link", file] => {
            let file = gallery::playable(&video(config, file)?)?;
            crate::share::upload(&file).map(|link| json!({ "link": link, "days": crate::share::DAYS }))
        }
        ["folders", rest @ ..] => {
            match rest {
                ["list"] => {}
                ["add", path] => {
                    let before = config.gallery_folders.len();
                    config.gallery_folders.push(path.to_string());
                    config.clamp();
                    if config.gallery_folders.len() == before && !config.gallery_folders.iter().any(|f| f == path) {
                        return Err("use the whole path of a folder, not of a drive".into());
                    }
                }
                ["remove", path] => config.gallery_folders.retain(|f| f != path),
                _ => return Err("use gallery folders list, add <path> or remove <path>".into()),
            }
            Ok(json!({ "gallery_folders": config.gallery_folders }))
        }
        _ => Err("use gallery, gallery list, gallery clip, gallery link or gallery folders; see `help`".into()),
    }
}

fn rest_has_app(arguments: &[&str]) -> bool {
    arguments.contains(&"--app")
}

/// The selected voice chats, or all of them with their exceptions
fn mutes(config: &Config) -> Value {
    if config.mute_all { json!({ "all_except": config.mute_except }) } else { json!(config.mute_apps) }
}

fn rules(config: &mut Config, arguments: &[&str]) -> Result<Value, String> {
    let (game, arguments) = match arguments {
        // drunk: the name until 0.6.0
        ["--party" | "--drunk", rest @ ..] | ["--game", "drunk-mode", rest @ ..] => (Some(PARTY.to_string()), rest),
        ["--game", game, rest @ ..] => (Some(voice_app(game)), rest),
        all => (None, all),
    };
    match (&game, arguments) {
        (Some(game), ["reset"]) if game == PARTY => config.party_rules = Preset::MusicFirst.rules(),
        (Some(game), ["preset", name]) if game == PARTY => config.party_rules = pick(name, &Preset::PARTY).map(Preset::rules).or_else(|e| config.named_preset(name).ok_or(e))?,
        // the presets themselves
        (_, ["save", name]) => {
            let mix = config.rules_for(game.as_deref()).to_vec();
            if !crate::config::save_preset(&mut config.own_presets, name, &mix) {
                return Err(format!("\"{name}\" is empty or comes with the app; choose another name"));
            }
        }
        (None, ["forget", name]) => {
            if !crate::config::forget_preset(&mut config.own_presets, name) {
                return Err(format!("no preset of your own is called \"{name}\""));
            }
        }
        (None, ["preset", name]) if config.named_preset(name).is_some() => config.rules = config.named_preset(name).unwrap_or_default(),
        (Some(game), ["preset", name]) if config.named_preset(name).is_some() => {
            let rules = config.named_preset(name).unwrap_or_default();
            config.game_rules.insert(game.clone(), rules);
            if !config.games.contains(game) {
                config.games.push(game.clone());
            }
        }
        (Some(game), _) if game == PARTY => change_rules(&mut config.party_rules, &config.music_player, arguments)?,
        (Some(game), ["reset"]) => {
            config.game_rules.remove(game);
        }
        (None, ["reset"]) => config.rules = Preset::Friends.rules(),
        // an exception starts as a copy of the general rules
        (Some(game), [verb, ..]) if *verb != "list" => {
            let mut own = config.rules_for(Some(game)).to_vec();
            change_rules(&mut own, &config.music_player, arguments)?;
            config.game_rules.insert(game.clone(), own);
            if !config.games.contains(game) {
                config.games.push(game.clone());
            }
        }
        (Some(_), _) => {}
        (None, _) => change_rules(&mut config.rules, &config.music_player, arguments)?,
    }
    config.clamp();
    let show = |(i, r): (usize, &Rule)| json!({ "number": i + 1, "enabled": r.enabled, "when": r.when, "app": r.app, "volume": if r.percent == 0 { json!("pause") } else { json!(r.percent) }, "only": r.only });
    let own = game.as_ref().is_some_and(|g| g == PARTY || config.game_rules.contains_key(g));
    Ok(json!({
        "auto_mix": config.auto_mix,
        "party": config.party,
        "applies_to": if own { json!(game) } else { json!("all games without their own rules") },
        "rules": config.rules_for(game.as_deref()).iter().enumerate().map(show).collect::<Vec<_>>(),
        "games_with_own_rules": config.game_rules.keys().collect::<Vec<_>>(),
        "own_presets": config.own_presets.keys().collect::<Vec<_>>(),
        "presets_for_games": Shipped::all().iter().map(|p| json!({ "name": p.name, "games": p.games })).collect::<Vec<_>>(),
    }))
}

fn change_rules(rules: &mut Vec<Rule>, player: &str, arguments: &[&str]) -> Result<(), String> {
    match arguments {
        ["list"] => {}
        ["preset", name] => *rules = pick(name, &Preset::ALL)?.rules(),
        ["add", when, app, percent, rest @ ..] => {
            let only = match rest {
                [] => Only::Anytime,
                ["--only", only] => pick(only, &Only::ALL)?,
                _ => return Err("use --only InGame, --only WhilePlaying or --only AtNight".into()),
            };
            let app = if voice_app(app) == player { MUSIC.into() } else { voice_app(app) };
            let percent = match percent.trim_end_matches('%') {
                "pause" if app == MUSIC => 0,
                "pause" => return Err("only music can be paused; give a percentage from 5 to 100".into()),
                text => text.parse().ok().filter(|p| (5..=100).contains(p)).ok_or("percent: use 5 to 100, or pause for music")?,
            };
            if app.is_empty() {
                return Err("name a program, for example music, discord or game (the game that is running)".into());
            }
            let when = pick(when, &When::ALL)?;
            if !when.restrictions().contains(&only) {
                return Err(format!("{when:?} already says whether a game is on; it can only be combined with --only AtNight"));
            }
            rules.push(Rule { enabled: true, ..Rule::new(when, &app, percent, only) });
        }
        [verb @ ("remove" | "enable" | "disable"), number] => {
            let count = rules.len();
            let i = number.parse::<usize>().ok().filter(|n| (1..=count).contains(n)).ok_or("give a number from `rule list`")? - 1;
            if *verb == "remove" {
                rules.remove(i);
            } else {
                rules[i].enabled = *verb == "enable";
            }
        }
        _ => return Err("use rule list, preset, add, remove, enable, disable or reset; see `help`".into()),
    }
    Ok(())
}

fn game(config: &mut Config, arguments: &[&str]) -> Result<Value, String> {
    match arguments {
        ["list"] => {}
        [verb @ ("add" | "remove"), name] => config.set_game(name, *verb == "add"),
        ["voice", name, "general"] => {
            config.game_voice.remove(&voice_app(name));
        }
        ["voice", name, key] => {
            let (mods, key) = parse_chord(key)?;
            if mods != 0 {
                return Err("name one key without Ctrl, Alt or Shift".into());
            }
            config.game_voice.insert(voice_app(name), key);
        }
        ["report", name, state @ ("starting" | "playing" | "watching" | "idle")] => {
            gsi::send(&config.gsi_token, name, state).map_err(|e| format!("the app did not accept the report; is it running? ({e})"))?;
            return Ok(json!({ "reported": state, "valid_seconds": 25 }));
        }
        _ => return Err("use game list, add, remove, voice <process> <key|general> or report <process> <starting|playing|watching|idle>".into()),
    }
    config.clamp();
    let keys: serde_json::Map<String, Value> = config.game_voice.iter().map(|(game, key)| (game.clone(), crate::keys::key_name(*key).into())).collect();
    Ok(json!({ "games": config.games, "never": config.not_games, "own_voice_key": keys }))
}

fn overlay(config: &mut Config, arguments: &[&str]) -> Result<Value, String> {
    match arguments {
        ["list"] => {}
        ["set", part, show] => {
            let part = pick(part, &Part::ALL)?;
            let show = pick(show, &[Show::Off, Show::Events, Show::Always])?;
            if show == Show::Always && !part.has_always() || show == Show::Events && !part.has_events() {
                return Err(format!("{part:?} supports only off and {}", if part.has_events() { "events" } else { "always" }));
            }
            config.overlay_items.iter_mut().filter(|i| i.part == part).for_each(|i| i.show = show);
        }
        ["detail", part, detail] => {
            let (part, detail) = (pick(part, &Part::ALL)?, pick(detail, &Detail::ALL)?);
            config.overlay_items.iter_mut().filter(|i| i.part == part).for_each(|i| i.detail = detail);
        }
        ["place", game, "general"] => {
            config.overlay_games.remove(&voice_app(game));
            return Ok(json!(config.overlay_games));
        }
        ["place", game, pairs @ ..] if !pairs.is_empty() && pairs.len() % 2 == 0 => {
            let mut look = config.overlay_games.get(&voice_app(game)).copied().unwrap_or(config.look());
            for pair in pairs.chunks(2) {
                let number = |low: f32, high: f32| pair[1].parse::<f32>().ok().filter(|v| (low..=high).contains(v)).ok_or(format!("{}: use {low} to {high}", pair[0]));
                match pair[0] {
                    "anchor" => {
                        let corners = ["top-left", "top-center", "top-right", "bottom-left", "bottom-center", "bottom-right"];
                        look.anchor = corners.iter().position(|c| *c == pair[1]).ok_or(format!("anchor: use {}", corners.join(", ")))? as u8;
                        look.nudge = [0.0; 2];
                    }
                    "margin" => look.margin = number(0.0, 300.0)?,
                    "scale" => look.scale = number(0.7, 1.6)?,
                    "detail" if pair[1] == "own" => look.detail = None,
                    "detail" => look.detail = Some(pick(pair[1], &Detail::ALL).map_err(|e| format!("{e}, or own"))?),
                    other => return Err(format!("unknown \"{other}\"; use anchor, margin, scale or detail")),
                }
            }
            config.overlay_games.insert(voice_app(game), look);
            return Ok(json!(config.overlay_games));
        }
        ["place"] => return Ok(json!(config.overlay_games)),
        ["move", part, position] => {
            let part = pick(part, &Part::ALL)?;
            let count = config.overlay_items.len();
            let to = position.parse::<usize>().ok().filter(|p| (1..=count).contains(p)).ok_or(format!("position: use 1 to {count}"))?;
            let from = config.overlay_items.iter().position(|i| i.part == part).ok_or("part is missing")?;
            let item: Item = config.overlay_items.remove(from);
            config.overlay_items.insert(to - 1, item);
        }
        _ => return Err("use overlay list, set, detail, move or place; see `help`".into()),
    }
    Ok(json!(config.overlay_items))
}

/// `has_teamspeak`: TeamSpeak 3 is set up on this computer
fn check(config: &Config, has_teamspeak: bool) -> Value {
    let mut todo = Vec::new();
    let mut need = |who: &str, what: String| todo.push(json!({ "who": who, "what": what }));
    let cs2 = gsi::installed(&config.gsi_token);
    let playing = |r: &Rule| r.enabled && (r.when == When::Playing || r.only == Only::WhilePlaying);
    let round = |r: &Rule| playing(r) || r.enabled && matches!(r.when, When::Tight | When::Out);
    let depends = config.auto_mix && config.rules_for(Some("cs2")).iter().any(round) || config.party && config.party_rules.iter().any(round);
    if depends && config.games.iter().any(|g| g == "cs2") && !cs2 {
        need("agent", "a rule depends on the round but CS2 is not connected: run `connect-cs2`, then ask the user to restart CS2".into());
    }
    if (config.cs2_kits_off || config.party) && crate::cs2_music::loaded_at_start() == Some(false) {
        need("user", format!("to mute the CS2 music kits, add the launch option `{}` to CS2 in Steam and restart the game", crate::cs2_music::LAUNCH_OPTION));
    }
    if config.noise_filter {
        need(
            "user",
            match crate::filter::virtual_microphone() {
                Some(name) => format!("choose \"{name}\" as the microphone in every voice chat and game"),
                None => "set up the virtual microphone: OpenGameBar > Voice > Set up, or run `cable install`; Windows asks for permission".into(),
            },
        );
    }
    if config.mutes_any() && crate::games::voice_keys(config, None).0.is_empty() && config.game_voice.is_empty() {
        need(
            "user",
            "voice chats are to be muted while the user talks in a game, but the key for that is unknown: `set voice <key>`, or `game voice <process> <key>` for one game".into(),
        );
    }
    let teamspeak = config.overlay_items.iter().any(|i| i.part == Part::VoiceChat && i.show != Show::Off);
    if config.overlay && teamspeak && config.teamspeak_key.is_empty() && has_teamspeak {
        need(
            "user",
            "optional: to see in the overlay who is talking in TeamSpeak, click \"Connect\" under OpenGameBar > Voice > Names of who is talking, or run `connect-teamspeak`".into(),
        );
    }
    let hook = config.bindings.iter().any(|b| b.enabled && matches!(b.key, crate::config::VOLUME_DOWN | crate::config::VOLUME_UP));
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "settings_file": file("config.json"),
        "app_running": platform::is_running(),
        "cs2_music_kits_file_loaded": crate::cs2_music::loaded_at_start(),
        "cs2_music_kits_muted": crate::cs2_music::Watch::default().check(false, &config.cs2_kits_saved) == crate::cs2_music::Proof::Muted,
        "platform_supported": platform::SUPPORTED,
        "cs2_connected": cs2,
        "rocket_league_connected": config.rocket_league,
        "voice_calibrated": config.voice_profile.is_some(),
        "volume_wheel_hook": hook,
        "todo": todo,
    })
}

pub fn run(arguments: &[String]) -> Result<Value, String> {
    i18n::set("en");
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    // the updater asks the new version this way; it must not touch any settings here
    if arguments == ["version"] {
        return Ok(json!({ "version": crate::update::CURRENT }));
    }
    let base = Config::load();
    let mut config = base.clone();
    let result = execute(&mut config, &arguments)?;
    if config != base {
        // what the app has saved in the meantime is kept
        config.save_changes(&crate::config::folder(), &base).map_err(|e| format!("could not save settings: {e}"))?;
    }
    Ok(result)
}

fn execute(config: &mut Config, arguments: &[&str]) -> Result<Value, String> {
    match arguments {
        ["licenses"] => Ok(
            json!({ "OpenGameBar": include_str!("../LICENSE").lines().collect::<Vec<_>>(), "DPDFNet-2, strong noise filter, by Ceva": crate::strong::LICENSE.lines().collect::<Vec<_>>() }),
        ),
        [] | ["help" | "--help" | "-h"] => Ok(json!({ "help": HELP.lines().collect::<Vec<_>>() })),
        ["options"] => Ok(json!(OPTIONS.iter().map(options::describe).collect::<Vec<_>>())),
        ["options", key] => options::find(key).map(options::describe),
        ["get"] => {
            let mut all: serde_json::Map<String, Value> = OPTIONS.iter().map(|o| (o.key.to_string(), options::read(config, o))).collect();
            all.insert("bindings".into(), json!(config.bindings.iter().map(binding).collect::<Vec<_>>()));
            Ok(Value::Object(all))
        }
        ["get", key] => options::find(key).map(|o| json!({ *key: options::read(config, o) })),
        ["set", pairs @ ..] if !pairs.is_empty() && pairs.len() % 2 == 0 => {
            let mut done = serde_json::Map::new();
            for pair in pairs.chunks(2) {
                let option = options::find(pair[0])?;
                options::write(config, option, pair[1])?;
                if option.key == "voice" {
                    config.voice_from_game = false; // otherwise the given key would have no effect
                }
                if option.key == "overlay_anchor" {
                    config.overlay_nudge = [0.0; 2];
                }
                done.insert(pair[0].into(), options::read(config, option));
            }
            Ok(Value::Object(done))
        }
        ["set", ..] => Err("use set <key> <value>".into()),
        ["reset", key @ ("gsi_token" | "version")] => Err(format!("{key} is managed by OpenGameBar")),
        ["reset", key] => {
            let option = options::find(key)?;
            let mut all = serde_json::to_value(&*config).map_err(|e| e.to_string())?;
            all[option.key] = serde_json::to_value(Config::default()).map_err(|e| e.to_string())?[option.key].clone();
            *config = serde_json::from_value(all).map_err(|e| e.to_string())?;
            config.clamp();
            Ok(json!({ *key: options::read(config, option) }))
        }
        ["update"] => crate::update::install().map(|new| json!({ "version": crate::update::CURRENT, "installed_for_next_start": new })),
        ["update", "check"] => crate::update::check().map(|new| json!({ "version": crate::update::CURRENT, "newer": new })),
        ["bind", rest @ ..] => bind(config, rest),
        ["rule", rest @ ..] => rules(config, rest),
        ["game", rest @ ..] => game(config, rest),
        ["gallery", rest @ ..] => gallery(config, rest),
        ["mute", "list"] => Ok(mutes(config)),
        ["mute", verb @ ("add" | "remove"), app] => {
            let app = voice_app(app);
            if !config.mutable(&app) {
                return Err(format!("\"{app}\" is never muted; name the program of a voice chat, see `apps`"));
            }
            config.set_mute(&app, *verb == "add");
            config.clamp();
            Ok(mutes(config))
        }
        ["dictation", rest @ ..] => {
            match rest {
                ["list"] => {}
                ["add", app] => config.dictation_apps.push(voice_app(app)),
                ["remove", app] => config.dictation_apps.retain(|a| *a != voice_app(app)),
                _ => return Err("use dictation list, dictation add <app> or dictation remove <app>".into()),
            }
            config.clamp();
            Ok(json!({ "dictation_apps": config.dictation_apps }))
        }
        ["mute", ..] => Err("use mute list, mute add <app> or mute remove <app>".into()),
        ["overlay", rest @ ..] => overlay(config, rest),
        ["messages", "list"] => Ok(json!(config.message_apps)),
        ["messages", verb @ ("add" | "remove"), app] => {
            if crate::messages::plain_name(app).is_empty() {
                return Err("name a program, for example whatsapp".into());
            }
            config.set_messages(app, *verb == "add");
            Ok(json!(config.message_apps))
        }
        ["messages", ..] => Err("use messages list, messages add <app> or messages remove <app>".into()),
        ["cable", verb @ ("install" | "remove")] => {
            platform::init_thread();
            let restart;
            if *verb == "install" {
                let done = crate::cable::install()?;
                // whoever had it before keeps it when OpenGameBar is removed
                config.cable_by_us |= done != crate::cable::Installed::Before;
                restart = done == crate::cable::Installed::AfterRestart;
            } else {
                // Windows only lets go of a device that nobody uses, so the app has to stop first
                let filtered = std::mem::replace(&mut config.noise_filter, false);
                let save = |config: &Config| config.save().map_err(|e| e.to_string());
                if filtered && platform::is_running() {
                    save(config)?;
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
                let gone = crate::cable::remove();
                if gone.is_err() && filtered {
                    config.noise_filter = true;
                    save(config)?;
                }
                restart = !gone?;
                config.cable_by_us &= restart;
            }
            Ok(json!({ "microphone": crate::filter::virtual_microphone(), "restart_needed": restart }))
        }
        ["xbox-bar", rest @ ..] => {
            let saved = &mut config.xbox_bar_saved;
            match rest {
                [] => {}
                ["on"] => crate::xbox_bar::set(true, saved)?,
                ["off"] => crate::xbox_bar::set(false, saved)?,
                ["restore"] => crate::xbox_bar::give_back(saved)?,
                _ => return Err("use xbox-bar alone or with on, off or restore".into()),
            }
            Ok(json!({ "xbox_game_bar": crate::xbox_bar::is_on() }))
        }
        ["cable", ..] => Err("use cable install or cable remove".into()),
        ["connect-teamspeak"] => {
            config.teamspeak_key = crate::teamspeak::find_key().ok_or("no key found; TeamSpeak 3 must have been started once with the ClientQuery addon")?;
            Ok(json!({ "connected": true }))
        }
        ["connect-cs2"] => gsi::install(&config.gsi_token).map(|path| json!({ "written": path, "next": "ask the user to restart CS2 once" })),
        ["connect-rocket-league"] => {
            let changed = crate::rocket_league::connect()?;
            config.rocket_league = true;
            Ok(json!({ "connected": true, "next": if changed { "ask the user to restart Rocket League once" } else { "nothing, it was switched on already" } }))
        }
        ["disconnect-rocket-league"] => {
            config.rocket_league = false;
            crate::rocket_league::disconnect().map(|removed| json!({ "removed": removed }))
        }
        ["disconnect-cs2"] => gsi::uninstall(&config.gsi_token).map(|removed| json!({ "removed": removed })),
        ["restore"] => {
            if platform::is_running() {
                return Err("OpenGameBar is running and restores everything when it quits".into());
            }
            platform::init_thread();
            let kits = crate::cs2_music::give_back(&mut config.cs2_kits_saved).and(crate::cs2_music::hook(false));
            // also here, because the uninstaller of older versions knows nothing else
            let xbox = crate::xbox_bar::give_back(&mut config.xbox_bar_saved);
            let told = |result: Result<(), String>| result.err().unwrap_or("ok".into());
            Ok(json!({ "volumes_restored": crate::engine::repair(), "cs2_music_kits": told(kits), "xbox_game_bar": told(xbox) }))
        }
        ["check"] => Ok(check(config, crate::teamspeak::find_key().is_some())),
        ["apps"] => {
            platform::init_thread();
            let mut names: Vec<String> = platform::sessions(false).into_iter().map(|s| s.app).filter(|a| !a.is_empty()).collect();
            names.sort();
            names.dedup();
            Ok(json!(names.iter().map(|n| json!({ "app": n, "name": app_label(n) })).collect::<Vec<_>>()))
        }
        [other, ..] => Err(format!("unknown command \"{other}\"; run `ogb help`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(config: &mut Config, line: &[&str]) -> Result<Value, String> {
        i18n::set("en");
        execute(config, line)
    }

    /// On Windows it would change the computer it runs on; there tests/windows-installer.ps1 does it
    #[cfg(not(windows))]
    #[test]
    fn knows_the_words_for_the_xbox_game_bar() {
        let mut c = Config::default();
        for word in ["on", "off"] {
            assert_eq!(go(&mut c, &["xbox-bar", word]).unwrap_err(), "only on Windows");
        }
        assert!(go(&mut c, &["xbox-bar", "restore"]).is_ok(), "nothing to restore");
        assert!(go(&mut c, &["xbox-bar", "remove"]).unwrap_err().starts_with("use xbox-bar"));
    }

    #[test]
    fn add_replace_remove_shortcuts() {
        let mut c = Config::default();
        assert!(go(&mut c, &["bind", "add", "F8", "VolumeUp"]).unwrap_err().contains("--app"));
        go(&mut c, &["bind", "add", "Ctrl+F6", "volume-up", "--app", "Discord.exe", "--step", "3"]).unwrap();
        let b = c.bindings.last().unwrap().clone();
        assert_eq!((b.app.as_str(), b.step, b.action), ("discord", 3, Action::VolumeUp));
        assert!(go(&mut c, &["bind", "add", "Ctrl+F6", "Mute", "--app", ""]).unwrap_err().contains("--replace"));
        go(&mut c, &["bind", "add", "Ctrl+F6", "PlayPause", "--replace"]).unwrap();
        go(&mut c, &["bind", "disable", "Ctrl+F6"]).unwrap();
        assert!(!c.bindings.last().unwrap().enabled);
        go(&mut c, &["bind", "remove", "ctrl+f6"]).unwrap();
        assert_eq!(c, Config::default());
    }

    #[test]
    fn overlay_parts() {
        let mut c = Config::default();
        go(&mut c, &["overlay", "set", "teamspeak", "always"]).unwrap();
        go(&mut c, &["overlay", "move", "TeamSpeak", "1"]).unwrap();
        assert_eq!(c.overlay_items[0], Item { part: Part::VoiceChat, show: Show::Always, detail: Detail::Full });
        assert!(go(&mut c, &["overlay", "move", "Music", "99"]).is_err());
        assert!(go(&mut c, &["overlay", "set", "Loud", "always"]).is_err());
    }

    #[test]
    fn messages_of_chosen_programs() {
        let mut c = Config::default();
        assert_eq!(go(&mut c, &["messages", "add", "WhatsApp"]).unwrap(), json!(["whatsapp"]));
        assert!(crate::messages::wanted(&c) && go(&mut c, &["messages", "add", "?"]).is_err());
        assert_eq!(go(&mut c, &["messages", "remove", "whatsapp"]).unwrap(), json!([]));
        assert!(!crate::messages::wanted(&c));
    }

    #[test]
    fn own_and_shipped_presets() {
        let mut c = Config::default();
        go(&mut c, &["rule", "add", "Tight", "music", "10"]).unwrap();
        let mine = c.rules.clone();
        assert_eq!(go(&mut c, &["rule", "save", "Evening"]).unwrap()["own_presets"][0], "Evening");
        go(&mut c, &["rule", "preset", "Standard"]).unwrap();
        go(&mut c, &["rule", "--game", "dota2", "preset", "evening"]).unwrap();
        assert!(c.games.contains(&"dota2".to_string()), "otherwise the rules never apply");
        assert_eq!((c.game_rules["dota2"].clone(), c.rules.clone()), (mine, Preset::Standard.rules()));
        go(&mut c, &["rule", "--party", "preset", "Hear footsteps"]).unwrap();
        assert_eq!(c.party_rules, Shipped::all()[0].rules);
        go(&mut c, &["rule", "forget", "evening"]).unwrap();
        assert!(c.own_presets.is_empty());
        assert!(go(&mut c, &["rule", "forget", "Evening"]).is_err() && go(&mut c, &["rule", "preset", "Evening"]).is_err());
        assert!(go(&mut c, &["rule", "save", "standard"]).is_err(), "would hide the built-in one");
    }

    #[test]
    fn a_place_for_each_game() {
        let mut c = Config::default();
        go(&mut c, &["overlay", "place", "Dota2.exe", "anchor", "bottom-left", "detail", "icon"]).unwrap();
        let look = c.overlay_games["dota2"];
        assert_eq!((look.anchor, look.margin, look.detail), (3, c.overlay_margin, Some(Detail::Icon)));
        assert!(go(&mut c, &["overlay", "place", "dota2", "scale", "9"]).is_err());
        go(&mut c, &["overlay", "place", "dota2", "general"]).unwrap();
        assert!(!c.overlay_games.contains_key("dota2"));
        go(&mut c, &["overlay", "detail", "Music", "short"]).unwrap();
        assert!(c.overlay_items.iter().all(|i| (i.detail == Detail::Short) == matches!(i.part, Part::Music | Part::Status)));
    }

    #[test]
    fn set_get_reset() {
        let mut c = Config::default();
        assert_eq!(go(&mut c, &["set", "voice", "Mouse 4", "overlay_scale", "1.5"]).unwrap()["voice"], "Mouse 4");
        assert!(!c.voice_from_game, "a key that was set must count");
        assert_eq!((c.voice, c.overlay_scale), (5, 1.5));
        go(&mut c, &["reset", "voice"]).unwrap();
        assert_eq!(c.voice, 0);
        assert!(go(&mut c, &["set", "voice"]).is_err());
        assert!(go(&mut c, &["nonsense"]).is_err());
        assert_eq!(go(&mut c, &["get"]).unwrap().as_object().unwrap().len(), OPTIONS.len());
    }

    #[test]
    fn mix_rules_and_games() {
        let mut c = Config { rules: Preset::Standard.rules(), ..Config::default() };
        go(&mut c, &["rule", "add", "someone-talks", "game", "60%", "--only", "WhilePlaying"]).unwrap();
        let r = c.rules.last().unwrap().clone();
        assert_eq!((r.enabled, r.when, r.app.as_str(), r.percent, r.only), (true, When::SomeoneTalks, "game", 60, Only::WhilePlaying));
        go(&mut c, &["rule", "add", "Playing", "spotify", "pause"]).unwrap();
        assert!(go(&mut c, &["rule", "add", "Playing", "discord", "pause"]).is_err());
        assert!(go(&mut c, &["rule", "add", "Playing", "discord", "0"]).is_err());
        go(&mut c, &["rule", "disable", "4"]).unwrap();
        go(&mut c, &["rule", "remove", "3"]).unwrap();
        assert!(!c.rules[2].enabled && c.rules.len() == 3);
        // own rules for one game leave the general ones alone
        go(&mut c, &["rule", "--game", "cs2", "preset", "focus"]).unwrap();
        assert_eq!((c.rules_for(Some("cs2"))[0].percent, c.rules.len()), (0, 3));
        assert_eq!(go(&mut c, &["rule", "--game", "cs2", "list"]).unwrap()["applies_to"], "cs2");
        go(&mut c, &["rule", "--game", "cs2", "reset"]).unwrap();
        assert!(c.game_rules.is_empty());
        go(&mut c, &["set", "drunk", "on"]).unwrap(); // the old name
        go(&mut c, &["bind", "add", "F9", "Drunk"]).unwrap();
        assert_eq!(c.bindings.last().unwrap().action, Action::Party);
        go(&mut c, &["rule", "--game", "drunk-mode", "preset", "FiftyFifty"]).unwrap();
        assert!(!c.games.contains(&"drunk-mode".to_string()) && c.party_rules == Preset::FiftyFifty.rules());
        go(&mut c, &["rule", "--party", "preset", "fifty-fifty"]).unwrap();
        assert!(c.party && c.party_rules == Preset::FiftyFifty.rules() && c.rules.len() == 3 && c.game_rules.is_empty());
        assert!(go(&mut c, &["rule", "--party", "preset", "focus"]).is_err());
        assert_eq!(go(&mut c, &["rule", "--party", "add", "Tight", "discord", "50"]).unwrap()["applies_to"], "party-mode");
        assert!(go(&mut c, &["rule", "remove", "0"]).is_err());
        go(&mut c, &["game", "add", "Dota2.exe"]).unwrap();
        assert_eq!(c.games, ["cs2", "dota2"]);
        go(&mut c, &["game", "voice", "dota2", "X"]).unwrap();
        assert_eq!(c.game_voice["dota2"], 0x58);
        assert!(go(&mut c, &["game", "voice", "dota2", "Ctrl+X"]).is_err());
        go(&mut c, &["game", "voice", "dota2", "general"]).unwrap();
        assert!(c.game_voice.is_empty());
        go(&mut c, &["dictation", "add", "Dragon.exe"]).unwrap();
        assert_eq!(c.dictation_apps, ["dragon"]);
        go(&mut c, &["dictation", "remove", "dragon"]).unwrap();
        assert!(c.dictation_apps.is_empty());
        go(&mut c, &["game", "remove", "dota2"]).unwrap();
        assert_eq!((c.games.len(), c.not_games.join("")), (1, "dota2".into()));
    }

    #[test]
    fn muting_with_any_program() {
        let mut c = Config::default();
        go(&mut c, &["mute", "add", "Mumble.exe"]).unwrap();
        go(&mut c, &["mute", "add", "ts3client_win64"]).unwrap();
        assert_eq!(c.mute_apps, ["mumble", "teamspeak"]);
        go(&mut c, &["mute", "remove", "mumble"]).unwrap();
        assert!(go(&mut c, &["mute", "add", "cs2"]).is_err());
        assert_eq!(c.mute_apps, ["teamspeak"]);
    }

    #[test]
    fn check_names_next_steps() {
        // a rule that depends on the round
        let mut c = Config { gsi_token: "does-not-exist".into(), rules: Preset::Standard.rules(), ..Config::default() };
        let text = check(&c, true).to_string();
        assert!(text.contains("connect-cs2") && text.contains("connect-teamspeak") && !text.contains("set voice"));
        c.mute_all = true;
        c.voice_from_game = false;
        let text = check(&c, false).to_string();
        assert!(text.contains("set voice") && !text.contains("connect-teamspeak"));
    }
}
