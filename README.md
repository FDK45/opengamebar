<div align="center">

<img src="docs/logo.svg" alt="" width="80">

# OpenGameBar

An open-source game bar for Windows and Linux.<br>
Volume for each app, voice chat, an overlay and a clip editor, over your game.

[![Check](https://github.com/FDK45/opengamebar/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/FDK45/opengamebar/actions/workflows/check.yml)
[![MIT licence](https://img.shields.io/badge/licence-MIT-f27a35)](LICENSE)

[**Download**](https://github.com/FDK45/opengamebar/releases)

</div>

![The music gets quieter while a friend talks, keys change its volume, a message shows up, the quick menu opens, and a clip is cut and copied](docs/demo.gif)

*The real app over a drawn example scene. The curve is the measured volume of the music. [As a video](docs/demo.mp4)*

OpenGameBar is for people who play with music or voice chat running. It turns the music down while a friend talks and back up afterwards, and nobody has to leave the game for a volume slider. The same small app also has the rest of a game bar: a quick menu and an overlay on top of the game, screenshots, recording, and a noise filter for the microphone.

## What it does

### Volume

- Your music gets quieter while someone talks in your voice chat and goes back to where it was afterwards. If you like, it also gets quieter or pauses while you play.
- Any key, mouse button or volume wheel can control one app, so the wheel can turn the music down and leave the game alone. This works on the desktop too.
- You decide what lowers the music, how far and how fast, for all games or for a single one. There are presets to start from.
- One slider shifts the balance between the game and the voice chat, also with keys.
- Party Mode keeps the music in front of the game sound and still turns it down when someone talks.

The mixer shows how loud each program is and which rule is changing it. If you move a slider, the rule remembers it. The level bars need Windows.

![The mixer: level of each program, and that the music is lower because the round is on](docs/mixer.png)

### Quick menu

<kbd>Alt</kbd>+<kbd>G</kbd> opens it over the game: skip or pause the song, change volumes, switch features on and off, take a screenshot, start a recording or save the last seconds. You can put it on another key.

![The quick menu over a game](docs/menu.png)

### Screenshots, recordings and clips

Recordings contain everything you hear, and your own microphone if you want it there. On Windows OpenGameBar tells you early if a recording is silent. Before the disk is full, it ends the recording properly.

Did something great happen while nothing was recording? Switch on *Last seconds*, and <kbd>Ctrl</kbd>+<kbd>F8</kbd> saves it afterwards: the last 15 seconds to 5 minutes of the game, 30 seconds unless you choose otherwise. Until you press the key, they are only in memory, and on the desktop nothing is kept. This is off by default, because it records all the time while you play.

One page shows them all, sorted by game: those of OpenGameBar and those that Steam, the Xbox Game Bar and other programs saved on the same computer. A click opens a picture or video in its own window, which can fill the screen. There you can copy it for a chat or cut a part out of a video as a new clip: drag both ends on a strip of small pictures and see at once where the clip starts and ends. Clips from Steam's own recorder work too and can be saved as an ordinary MP4. The original files are never changed.

The mouse wheel moves along a long video, and <kbd>Ctrl</kbd> with the wheel zooms in.

![The clip editor: a strip of small pictures with a start and an end to drag, sizes for chats and buttons to save and share](docs/clips.png)

To send a clip to friends, choose how large it may be, for example 20 MB for Discord. OpenGameBar picks the resolution and quality that fit, and copies the file so that you can paste it into the chat. If your graphics card can write H.265, you can choose that for a better picture at the same size, but some browsers and older devices cannot play it. For a link there are three ways: OpenGameBar opens the upload page of YouTube or Streamable, where you use your own account, and shows you the file to drag in. Or it uploads the clip to [Litterbox](https://litterbox.catbox.moe), a free service without an account that deletes it after three days. It says so before it does that; nothing is uploaded otherwise.

### Overlay

A small entry appears when something changes: which app got quieter and why, the next song, your mic being muted, that someone is talking in your voice chat. It disappears again after a few seconds. While the music is turned down, one line stays in the corner: quieter or paused, the reason, and Party Mode if it is on. It can be symbols without words instead, or off. If you want the time and how long you have been playing, or CPU, memory and graphics load on screen all the time, you can switch that on.

It also tells you about things that are easy to miss in a game: the sound or the microphone has moved to another device, the battery of the laptop or an Xbox controller is low, or, if you like, that you have been playing for two hours.

You choose the entries, how detailed they are, and the corner and size for each game. With a key for "Arrange the overlay" you can drag it into place while the game is running.

It can also show messages from WhatsApp, Signal, Telegram and others. This is off until you pick the programs. OpenGameBar then reads their notifications on your computer and does not save or send them. While OpenGameBar records or a program like OBS is open, only the name of the messenger appears. It cannot tell when you share your screen in Discord.

![The overlay in the corner of the screen: Spotify went down to 16 % because someone is talking, and it is Alex](docs/overlay.png)

### Voice

- While you hold the voice key of your game, your mic in other voice chats is muted, so people there don't hear what you say to your team.
- The mic can stay closed until you start talking.
- A noise filter removes fans, typing and whistling. It runs on your own computer and uses [RNNoise](https://github.com/xiph/rnnoise). The *Strong* level uses [DPDFNet](https://github.com/ceva-ip/DPDFNet) and also takes out key clicks, breathing and vacuum cleaners, for about a tenth of a processor core.
- If you have to keep your voice down, the edge of the screen glows when you get too loud. It judges how your voice sounds and not only the level. It makes mistakes: loud laughter can set it off, and it misses some shouts. It can rest by day, or count low voices more because they go through walls more easily. [How it was measured](training/README.md).

![The too-loud warning glows at the screen edge](docs/too-loud.png)

### Rules

The volume follows rules you can read and change. They react to playing, watching, talking, videos in the browser, recording, and can be limited to the night. You can save your own set as a preset or add one for your game to [`presets/rules.json`](presets/rules.json).

![Mix rules](docs/rules.png)

## Which games

Any game, from any launcher. Most are recognised automatically, and you can add the others by hand.

**Counter-Strike 2** also reports whether you are alive, through Valve's Game State Integration. With music turned down while you play, it then fades during freeze time, stays low during the round, and returns when the round is decided or you are out. Click *Connect* once under Games > Counter-Strike 2 and restart the game. OpenGameBar can also silence the CS2 music kits while your own music plays.

**Rocket League** reports its matches through its official Stats API. With music turned down while you play, it is down while the ball is in play and comes back for goals, replays and the menu. Switch it on once under Games > Rocket League and restart the game.

For other games, a small script can [report the same](AGENTS.md#other-games).

**Anti-cheat:** OpenGameBar does not inject anything into the game, read its memory or send it input. It has no macros and no snap tap. The overlay is an ordinary window, so run the game borderless. How a particular anti-cheat judges it is up to its maker, so there is no guarantee.

## Which music and voice chat

It follows the music player that is running, such as Spotify, Apple Music, Tidal or foobar2000, or the one you pick under Mix rules. A browser works too, but then everything in that browser gets quieter.

On Windows, it notices friends by the sound of the voice chat, so Discord, TeamSpeak, Mumble, Teams and others need no setup. Discord in a browser tab does not work. The overlay then says that someone is talking there. With TeamSpeak 3 it can also show the names after one click on *Connect* under Voice. The same works with Discord, but for now only for invited testers, because Discord has not approved OpenGameBar yet. Other voice chats do not tell who is talking. On Linux, others are only noticed through one of these two connections.

## Install

This is an early version. Get it from [Releases](https://github.com/FDK45/opengamebar/releases).

**Windows:** run `…-windows-x64-setup.exe`. It needs no administrator rights. The files are not signed yet, so Windows will probably warn you. The `.zip` runs from any folder without installing.

**Linux:** unpack `…-linux-x64.tar.gz` and run `./install.sh`. `./install.sh --remove` takes it off again. Global shortcuts need X11, and who is talking is only detected through a connected TeamSpeak 3 or Discord. You also need `pactl`, `libxkbcommon-x11`, `ffmpeg` for recording and `dbus-monitor` for messages over the game.

**Noise filter on Windows:** it needs a virtual microphone, and Windows only allows that through a signed driver. OpenGameBar comes with [VB-CABLE](https://www.vb-cable.com) by VB-Audio and sets it up when you turn the filter on and click *Set up*. Windows asks for permission once. VB-CABLE is donationware, so please support them if you find it useful.

You don't need an account and there are no ads. Your voice and settings stay on your computer. OpenGameBar goes online to look for a new version on GitHub every few hours, which it installs for the next start. You can turn that off. The [privacy policy](PRIVACY.md) lists everything it reads, keeps and sends.

The app is available in English and German. Spanish, Portuguese, French, Russian, Polish, Turkish and Chinese were translated by an AI and nobody has checked them yet. If you speak one of them, corrections in [`lang/`](lang) are very welcome.

## Command line and contributing

Every setting is also available on the command line, with JSON output. [AGENTS.md](AGENTS.md) has the details.

```sh
ogb rule preset Focus
ogb bind add F13 VolumeDown --app music
```

It is written in Rust, with a lot of help from AI. The tests run on Windows and Linux for every change.

If a game is not recognised or something sounds wrong, please [open an issue](https://github.com/FDK45/opengamebar/issues). To change something yourself, start with [CONTRIBUTING.md](CONTRIBUTING.md). The [roadmap](ROADMAP.md) lists what is planned next.

[MIT licence](LICENSE). The model of the strong noise filter is by Ceva, under the [Apache License 2.0](assets/dpdfnet/LICENSE).
