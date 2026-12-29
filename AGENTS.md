# OpenGameBar for agents

This file is for AI agents: how to set OpenGameBar up for a user, and what to keep in mind when changing its code.

OpenGameBar is an open-source game bar for Windows and Linux: per-app volume, music control, shortcuts, screenshots, recording, performance values, an in-game overlay, and rules that react to the game: to any game while it is in front, and round by round to games that report it (Counter-Strike 2, or a script).

## Install it

- Windows: `OpenGameBar-v<version>-windows-x64-setup.exe` from the releases. For the current user, no administrator needed. Quiet: `/VERYSILENT /SUPPRESSMSGBOXES`, with `/TASKS=autostart` or `/TASKS=desktopicon` only if the user wants that. It takes over an unpacked version with its settings. The task `cable` sets up the virtual microphone for the noise filter (driver VB-CABLE by VB-Audio); use it only if the user wants the filter, because Windows asks them for permission.
- Linux: unpack `OpenGameBar-v<version>-linux-x64.tar.gz` and run `./install.sh`; `./install.sh --remove` uninstalls.

## Configure it with `ogb`

`ogb` (`ogb.exe` on Windows) sits next to the app. It prints JSON to stdout. Errors go to stderr as `{"error": "..."}` with exit code 1 and say what is allowed. A running app picks up changes within a second. Never edit `config.json` by hand.

| Command | Purpose |
|---|---|
| `ogb check` | What is ready, what is missing, and who has to do it (`agent` or `user`). Start and finish here. |
| `ogb options [key]` | Every setting with meaning, allowed values and default |
| `ogb get [key]` | Current values; secrets show only `(set)` |
| `ogb set <key> <value> [<key> <value>]` | Change settings, all or nothing |
| `ogb reset <key>` | Back to the default |
| `ogb apps` | Programs that have sound right now, for `--app` |
| `ogb bind list` | Shortcuts |
| `ogb bind add <keys> <action> [--app <name>] [--step <1-50>] [--only-in-game] [--replace]` | New shortcut |
| `ogb bind remove\|enable\|disable <keys>` | Change a shortcut |
| `ogb mute list`, `ogb mute add\|remove <app>` | Voice chats muted while the user talks in game |
| `ogb rule [--game <process>] list` | Mix rules for all games, or for one game |
| `ogb rule [--game <process>] preset <Standard\|Focus\|Relaxed\|Friends>` | Replace the rules with a ready-made set |
| `ogb rule save <name>`, `ogb rule forget <name>` | Keep the current mix as a preset of the user, or delete it. `preset <name>` applies it, for one game or all |
| `ogb rule --party preset <MusicFirst\|FiftyFifty>` | The same for the Party Mode; `list`, `add` and `remove` work too |
| `ogb rule [--game <process>] add <when> <app> <percent\|pause> [--only InGame\|WhilePlaying\|AtNight]` | New rule |
| `ogb rule [--game <process>] remove\|enable\|disable <number>` | Change a rule |
| `ogb rule --game <process> reset` | Use the general rules for this game again |
| `ogb game list`, `ogb game add\|remove <process>` | Programs that count as a game |
| `ogb connect-teamspeak` | Take over the ClientQuery key of TeamSpeak 3, to show who is talking. It is a secret: the command does not print it |
| `ogb gallery`, `ogb gallery list [--game <name>] [--kind <picture\|video>] [--limit <n>]` | Screenshots, recordings and clips on this computer, also those of Steam and other programs |
| `ogb gallery clip <file> <from> <to> [--size <MB>]` | Cut a part out of a video as a new file, small enough for a chat if wanted |
| `ogb gallery link <file>` | Uploads a video to litterbox.catbox.moe for 3 days and prints the link. Anyone with it can watch, and it cannot be deleted earlier, so do this only when the user asks for this very video |
| `ogb xbox-bar on\|off\|restore` | Windows: the Xbox Game Bar that comes with Windows. `off`: no recording, no controller button; Win+G still opens it. `restore` only acts if OpenGameBar has turned it off. Without a word it tells the state |
| `ogb cable install\|remove` | Windows: set up or remove the virtual microphone for the noise filter. Windows asks the user for permission |
| `ogb game report <process> <starting\|playing\|watching\|idle>` | Tell the running app what a game is doing; `starting` = alive, but the round has not begun; `watching` = out of the round, looking at the others |
| `ogb overlay list` | Overlay parts, top to bottom |
| `ogb overlay set <part> <off\|events\|always>` | When a part is shown |
| `ogb overlay move <part> <position>` | Order, starting at 1 |
| `ogb overlay detail <part> <icon\|short\|full>` | How much a part says: the symbol (volumes with their value), one line, or everything |
| `ogb overlay place <process> anchor <corner> margin <n> scale <n> detail <icon\|short\|full\|own>` | Own place over one game; `general` instead of the values removes it. CS2 has one by default: top right, one line, above the kill feed |
| `ogb messages list`, `ogb messages add\|remove <app>` | Messengers whose messages show over a game. They are private and others see them on a shared screen, so switch this on only when the user asks |
| `ogb connect-cs2` | Writes Valve's official Game State Integration file into the CS2 cfg folder |
| `ogb restore` | Puts volumes, muted microphones and CS2 music kits back after the app was killed. Only while it is not running; the next start and uninstalling do the same. It also turns the Xbox Game Bar on again if OpenGameBar turned it off, which the next start does not do |
| `ogb disconnect-cs2` | Removes that file again; uninstalling does this by itself |
| `ogb connect-rocket-league` | Switches on the official Stats API of Rocket League (setting `rocket_league`): sets `PacketSendRate` in the game's `DefaultStatsAPI.ini`. The user has to restart the game once |
| `ogb disconnect-rocket-league` | Sets it back to 0, but only if OpenGameBar had changed it; uninstalling does this by itself |

### Settings

| Key | Values | Meaning |
|---|---|---|
| `auto_mix` | on, off | Master switch for the mix rules |
| `chat_mix` | -100 to 100 | Game against voice chat. 0: both as the user set them; 40: game 40 % quieter; -40: voice chat 40 % quieter |
| `break_after` | 0 to 600 | Minutes of playing after which the overlay says how long it has been, 0 (default) = never |
| `battery_warning` | 0 to 50 | Percent from which on the overlay warns about a weak battery, 0 = never |
| `message_private` | on, off | While OpenGameBar records or OBS, Streamlabs, XSplit or a similar program is open, messages show only the program. Screen sharing in Discord cannot be noticed |
| `balance` | on, off | Keep the game as audible as before while anyone talks (at most 6 dB) |
| `music_watching` | on, off | Turn the music up while the user is out of the round and watches; fades evenly, drops when anyone talks |
| `restore_seconds` | 0.3 to 5 | Seconds from the last word until everything is back at its normal volume, default 1. Also the length of the fades between rounds. Short values can make the music rise between two sentences |
| `music_between_rounds` | on, off | Before a round the music gets quieter slowly (about 12 s), and it is back as soon as the round is decided |
| `music_watching_volume` | 0 to 1 | How loud the music gets then; volume shortcuts used while watching change this |
| `music_player` | text | Process name of the music player, e.g. `spotify` (default) or `vlc`; any player the system's media controls know |
| `rules` | `ogb rule` | Mix rules for all games |
| `game_rules` | `ogb rule --game` | Games with their own rules instead |
| `party` | on, off | Party Mode |
| `party_rules` | `ogb rule --party` | Its mix rules |
| `games` | `ogb game` | Programs that count as a game; found games are added by themselves |
| `detect_games` | on, off | Recognise games: the list Windows keeps, launcher folders, or full screen with a busy graphics card |
| `not_games` | `ogb game remove` | Never a game |
| `own_presets` | `ogb rule save` | Mixes the user saved under a name |
| `casual_rounds` | on, off | Round rules in warmup, deathmatch and arms race too. Off (default): dying there does not move the music, only talking lowers it |
| `cs2_kits_off` | on, off | Mute CS2 music kits if the music player is open when CS2 starts; adds one line to the game's `autoexec.cfg`. CS2 cannot switch it during the game. `ogb check` says under `cs2_music_kits_muted` whether it worked, once CS2 was quit |
| `voice` | a key | The key the user holds to talk in the game. Setting it turns `voice_from_game` off |
| `voice_from_game` | on, off | Read that key from the settings of the game if known (CS2); otherwise `voice` applies |
| `mute_all` | on, off | Mute every voice chat while that key is held, never the game or a recording program |
| `mute_apps` | `ogb mute` | Only these voice chats instead of all |
| `mute_except` | `ogb mute` | Voice chats that stay open while `mute_all` is on |
| `noise_filter` | on, off | Clean the microphone with RNNoise on this computer. Windows: run `ogb cable install` once. Then every voice chat and game must use the microphone `OpenGameBar Microphone`; `ogb check` tells the exact name |
| `noise_filter_strong` | on, off | Stronger level of the noise filter with DPDFNet: also removes key clicks, breathing and vacuum cleaners almost completely. Needs about a tenth of a processor core; on a computer too slow for it, the normal level runs |
| `microphone` | text | Real microphone for filter and loudness; empty is the system default (Windows only) |
| `dictation_apps` | `ogb dictation list`, `add`, `remove` | Programs the user dictates to. The chosen voice chats are muted while one of them listens, and it is never muted itself |
| `gallery_folders` | `ogb gallery folders list`, `add <path>`, `remove <path>` | More folders with screenshots and videos for the gallery; one folder per game inside is recognised |
| `clip_hevc` | on, off | New clips as H.265 instead of H.264 (default): better picture at the same size, but some browsers and older devices cannot play it. Ignored without an encoder for it |
| `clip_size` | 0 to 2000 | Largest size of a new clip in MB, 0 (default) = best quality. Picture size, frame rate and quality follow from it. Discord takes 20 MB per file without Nitro (December 2026) |
| `replay` | on, off | Keep the last seconds in memory while a game is in front; the action `SaveReplay` saves them as a video. Records screen and sound all the time, so ask first. Nothing reaches the disk before the user saves |
| `replay_seconds` | 10 to 300 | How many seconds that are, 30 by default. About 1.5 to 4 MB of memory each |
| `record_voice` | on, off | The user's microphone in recordings too, cleaned if the noise filter runs. Recorded even while voice chats are muted, so ask first |
| `share_with` | youtube, streamable, litterbox | Service offered first when the user shares a clip. The first two open their upload page in the browser, for the user's own account; Litterbox makes a link without one |
| `game_voice` | `ogb game voice <process> <key\|general>` | Games in which the user holds another key to talk |
| `music_player_auto` | `ogb set music_player auto` | Nobody chose the player, so it follows the one that runs |
| `voice_gate` | on, off | Microphone in voice chats open only while the user talks |
| `warn_loud` | on, off | Too-loud warning; needs a calibrated voice |
| `loud_limit` | 0.1 to 1.8 | 0 is a normal voice, 1 loud, 2 very loud. Lower warns earlier. The app shows half of it, as 0 to 1, in a live view under Voice where the user can drag it |
| `loud_night` | 0 to 1 | How much lower the limit is at night; 0 = the same all day |
| `loud_night_from`, `loud_night_to` | 0 to 23 | Hours between which the night lasts |
| `loud_only_at_night` | on, off | Warn only during these hours, never by day |
| `loud_walls` | on, off | For neighbours behind a wall: low voices, which go through walls more easily, count more, high ones less. An estimate |
| `loud_growth` | 2 to 30 | Seconds until the glow fills the screen |
| `flash` | on, off | The red glow |
| `flash_everywhere` | on, off | Glow on every screen instead of only the one with the game |
| `flash_strength` | 0.2 to 1 | How opaque the glow may get |
| `warn_beep` | on, off | Extra beep |
| `overlay` | on, off | The overlay as a whole |
| `overlay_items` | `ogb overlay` | Parts, when they show, and their order |
| `overlay_games` | `ogb overlay place` | Games over which the overlay has its own corner, distance, size and detail |
| `overlay_nudge` | read only | How far the user moved the overlay from its corner with the mouse; `ogb reset overlay_nudge` puts it back |
| `overlay_anchor` | top-left, top-center, top-right, bottom-left, bottom-center, bottom-right | Position |
| `overlay_only_in_game` | on, off | Song, voice chat and performance only over games, not on the desktop |
| `overlay_margin` | 0 to 300 | Distance from the edge |
| `overlay_scale` | 0.7 to 1.6 | Size |
| `overlay_opacity` | 0.3 to 1 | Background opacity |
| `message_apps` | `ogb messages` | Programs whose notifications the overlay shows over a game; empty (default) = none are read |
| `message_text` | on, off | Show the text too, or only who writes |
| `teamspeak_key` | text | TeamSpeak 3 ClientQuery API key |
| `discord` | on, off | Show who is talking in Discord. On makes Discord ask the user for permission, so tell them first, and set it while the app runs; off gives the permission back. Until Discord approves OpenGameBar it only works for invited testers |
| `language` | auto, en, de, es, pt, fr, ru, pl, tr, zh | `zh` needs a Chinese font on the system, otherwise the app stays English |
| `theme` | auto, light, dark | |
| `menu_entry` | on, off | Keep an entry in the start menu, or the application menu on Linux, that points to this folder. Applied when the app starts. |
| `auto_update` | on, off | Look for a new version on GitHub every six hours, never during a game |
| `close_to_tray` | on, off | Windows: keep running when the window closes |
| `bindings` | `ogb bind` | Shortcuts |
| `voice_profile`, `cs2_kits_saved`, `xbox_bar_saved`, `tray_explained`, `cable_by_us`, `gsi_token`, `version` | read only | `voice_profile` is made by the user in the app |

Actions for shortcuts: `VolumeUp`, `VolumeDown`, `Mute` (these three need `--app`; `--app ""` means the program in front), `MoreGame`, `MoreChat` (move `chat_mix` by the step), `PlayPause`, `Next`, `Previous`, `AutoMix`, `Party`, `LoudWarning`, `NoiseFilter`, `Overlay`, `Arrange` (move and resize the overlay over the game with the mouse), `Menu` (quick menu over the game: music, volumes, switches), `Panel` (open or hide the window), `Screenshot`, `Record`, `SaveReplay` (the last seconds of the game, with `replay` on).

Overlay parts: `Loud`, `MicMuted`, `Volume`, `Status` (one line while the rules turn the music down or Party Mode is on: what and why; only symbols with `detail icon`), `Music`, `VoiceChat` (whichever voice chat is in use; names only from a connected TeamSpeak 3 or Discord), `Recording`, `Clock` (time and how long the user has been playing), `Performance`, `Notices`, `Messages`. `Clock` and `Performance` know only off and always; `Loud`, `MicMuted`, `Recording`, `Notices` and `Messages` only off and events.

Rule triggers: `Playing` (the player is alive or otherwise active; in CS2 not during half-time and after the match, and not in warmup, deathmatch and arms race unless `casual_rounds` is on), `AnyoneTalks` (the user or others, the default), `SomeoneTalks` (only others: sound from any voice chat; on Linux only TeamSpeak with an API key), `ITalk` (only the user), `Tight` (alive with the bomb planted or at most 25 health; CS2 does not tell players how many are left alive, so do not promise clutch detection), `Out` (in the game but dead, in warmup or in the menu), `Watching` (out of the round and looking at the others or at a replay), `Desktop` (no game in front), `Video` (a browser or video player makes sound; not the music player and not a call in the browser), `Recording` (OpenGameBar records, or a streaming program such as OBS is open), `Always`. In Rocket League, once connected, `Playing` means the ball is in play, `Watching` a goal or its replay, and `Tight` overtime or the last 30 seconds with at most one goal between the teams. `--only AtNight` is the time between `loud_night_from` and `loud_night_to`. The app `game` means whatever game is running. Talking counts only when it is heard: the user's voice does not lower the music while they are muted in every voice chat or alone there (TeamSpeak with an API key says so at once; for others on Windows, after five minutes without any sound from the app), and others do not lower it while the user has the voice chat's sound off or muted that person in TeamSpeak. Mutes inside TeamSpeak are known with an API key; mutes inside Discord are not visible to other programs, only those in the volume mixer. If several rules apply, the quietest wins, and volumes return to normal on their own. If the user changes the volume while a rule applies, that becomes the new strength of the rule. The app `music` means the player set in `music_player`; only that can be paused.

Presets, from the player's view, with their name in the app: `Friends` (Only when talking) music at 20 % whenever anyone talks (default: a new installation changes nothing just because a game is open). `Standard` (Quieter while playing) music at 40 % while playing and 20 % when someone talks. `Focus` (Paused while playing) music pauses while playing; in games that do not report their rounds it goes to `pause_without_rounds` instead (100 %, so unchanged), or it would stay off for as long as the game is open. `Relaxed` (Only a bit quieter) music at 65 % while playing. None of them touches the game's own volume, because footsteps matter; add a rule for `game` only when the user asks. Presets made for certain games live in `presets/rules.json`; `ogb rule list` names them with their games.

Party Mode (`ogb set party on`) is a set of rules of its own for an evening with music. It applies only while music plays and replaces the others meanwhile. `MusicFirst` (Music over game, default) puts the music in front, `FiftyFifty` (Both equally loud) keeps both equally loud while playing; in both the music drops sharply when someone talks or it gets tight.

Key names: `V`, `F8`, `F13`, `Page Up`, `Num +`, `Mouse 4`, `Volume up key` (also sent by a volume wheel); combine as `Ctrl+Alt+F8`. Fn is handled inside the keyboard and never reaches the computer. If a user wants Fn combinations, they assign F13 to F24 in their keyboard software and you bind that key.

### Walk a user through it

1. Run `ogb check` and `ogb get`.
2. Ask only what you cannot find out, in one short message and in their words:
   - Should music pause while you play, or just get quieter? The same for every game?
   - Which key do you hold to talk in the game? Which voice chat should not hear you then?
   - Would you like a warning when you get too loud for your room?
   - What should the overlay show, and in which corner?
3. Say what you are about to change, then change it. Ask before `connect-cs2` and `connect-rocket-league` (they change a file in the game's folder), before replacing an existing shortcut, and before enabling a volume wheel shortcut (see below).
4. Run `ogb check` again and give the user the steps marked `user`.

Only the user can: calibrate their voice (app > Voice, a few seconds of talking), restart CS2, and turn on autostart (app > Settings). For TeamSpeak names, ask first and run `ogb connect-teamspeak`, or let them click "Connect" under Voice. Never ask for the key in the chat.

Example: "Quieter music while I play, and Discord should not hear my callouts":

```
ogb rule preset Standard
ogb set voice <the key they named>
ogb mute add discord
ogb check
```

Only if they play Counter-Strike 2: `ogb connect-cs2`. Only if they play Rocket League: `ogb connect-rocket-league`.

### Be honest about anti-cheat

OpenGameBar does not inject into games, read game memory or send input to a game. It uses the official interfaces of the games (Game State Integration of CS2, the Stats API of Rocket League, which it only listens to), ordinary windows and Windows' own audio and key-state functions. Shortcuts on the volume wheel additionally need a low-level keyboard hook, which is installed only while such a shortcut is enabled. Nobody but the anti-cheat vendors can promise how VAC, FACEIT or others judge a program, so do not promise it either.

Shortcuts only listen. They never press, change or combine a key for the game. Do not add macros, snap tap (SOCD), null binds, rapid fire or remapping of game keys: CS2 servers kick for such input. `tests/fair_play.rs` fails when code that creates input or opens another process appears. The hook swallows nothing but the volume keys.

## Other games

Rules never mention a particular game. They only know "a game is in front" and "the player is active". There are three ways to feed that, from easy to thorough:

1. Nothing: most games are recognised by themselves. If not, `ogb game add <process>`. While the game is in front, it counts as playing.
2. Report the state from a script, mod or companion app: `ogb game report dota2 playing`, or POST `{"token": "<gsi_token>", "game": "dota2", "playing": true}` to `http://127.0.0.1:3737`. A report is valid for 25 seconds, so repeat it. Add `"typing": true` while the player writes in a chat, so that the voice key counts as a letter, `"tight": true` when it gets tight, `"watching": true` while the player is out of the round and looks at the others, `"starting": true` before a round begins and `"over": true` once it is decided. `"playing": null` means "still here, no news". Prefer the command: it keeps the token out of your output.
3. Teach the app the game's own format: add an entry to `ALL` in `src/games.rs` with a `parse` function that turns the game's JSON into "active or not", plus tests. CS2 (`src/gsi.rs`) is the example. A game that does not send its reports over HTTP gets a module of its own that sends `Event::Game`, like `src/rocket_league.rs`.

## Change the code

- Keep this file current. Whoever changes a setting, command, action, overlay part or behaviour updates AGENTS.md in the same commit. A test fails if a name is missing here.
- Write the test first. Decisions live in plain functions without the operating system (`rules.rs`, `config.rs`, `overlay::place`, `voice.rs`) so that they can be tested.
- Never inject into a game, read its memory or send input to it.
- Mute and volume changes must be undoable after a crash: record them in `undo.json` before applying them, and never undo a mute the user made.
- Every visible text goes through `tr("English", "Deutsch")`.
- Look: neutral greys, one accent colour for active things, no gradients, small radii, text in plain words.

| Path | Content |
|---|---|
| `src/engine.rs` | Background loop: events, rules, muting, music, warning |
| `src/platform/` | Windows, Linux and a stub for everything else behind one interface |
| `src/ui.rs`, `src/menu.rs`, `src/overlay.rs`, `src/widgets.rs` | Window, quick menu, overlay and warning, look |
| `src/options.rs`, `src/cli.rs` | Descriptions of all settings and the `ogb` commands |
| `src/scene.rs` | Who talks, is the round on, is the game in front: the decision, with whole evenings as tests |
| `src/gallery.rs`, `src/gallery_ui.rs` | Screenshots, recordings and clips per game: finding, cutting, the page. Files of other programs are only read |
| `src/viewer.rs` | The window that shows, plays and cuts them. `platform::Player` plays: Media Foundation on Windows, ffmpeg on Linux |
| `src/share.rs` | How small a clip has to be written to fit a size; uploading for a link |
| `src/replay.rs` | The last seconds in memory: takes the MP4 pieces of a recorder, writes a clip without encoding again |
| `src/mp4.rs` | Reading MP4 pieces and writing one ordinary file, for `replay.rs` and `steam_clip.rs` |
| `src/steam.rs`, `src/steam_clip.rs` | Libraries and game names of Steam; a clip of Steam as one MP4 |
| `src/games.rs`, `src/gsi.rs`, `src/cs2_music.rs` | Game adapters, CS2 reporting, CS2 music kits |
| `src/xbox_bar.rs` | Turns the Xbox Game Bar off and on again |
| `src/filter.rs`, `src/cable.rs` | Noise filter; the driver for its virtual microphone on Windows |
| `src/voice.rs`, `src/effort.rs` | Hearing the voice; model that rates how loud it sounds |
| `packaging/` | Installers for Windows and Linux; every release must have both |
| `training/` | How that model was trained and tested |

**No release without an installer.** The release workflow builds and tries both installers and publishes nothing if one is missing or fails. A new file the app needs at runtime belongs into `packaging/`, into the packages in `release.yml` and `check.yml`, and into `FILES` in `src/update.rs`. Versions already installed update with their own older list, so the app must cope with the file missing. The updater keeps using the `.zip` and `.tar.gz`, so these stay too.

Check before committing: `cargo test`, `cargo clippy --all-targets -- -D warnings`. `cargo run --features shots` saves a picture of every page into the settings folder and quits; set `OPENGAMEBAR_DIR` to a scratch folder first.
