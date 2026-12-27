<div align="center">

<img src="docs/logo.svg" alt="" width="80">

# OpenGameBar

Music, game and voice chat at the right volume, without touching anything.<br>
A small open-source game bar for Windows and Linux.

[![Check](https://github.com/FDK45/opengamebar/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/FDK45/opengamebar/actions/workflows/check.yml)
[![MIT licence](https://img.shields.io/badge/licence-MIT-f27a35)](LICENSE)

[**Download**](https://github.com/FDK45/opengamebar/releases)

</div>

![Music plays, a game starts and the music steps back, a friend talks and it gets quieter still, then everything returns to normal](docs/demo.gif)

*The real app over a drawn example scene. The curve is the measured volume of the music. [As a video](docs/demo.mp4)*

I like music while I play. That meant missing footsteps and friends, or alt-tabbing to Spotify all the time. So I made this. It turns the music down when I play, further down when someone talks, and back up when I am waiting for the next round. Afterwards everything is as loud as it was before.

## What people use it for

| | |
|---|---|
| **Music while gaming** | It steps back when a game is in front and returns when you leave. How far and how fast is up to you, for all games or just one. |
| **Hearing your friends** | Music drops while someone talks in Discord, TeamSpeak or another voice chat, and while you talk yourself. |
| **One key per app** | Turn Spotify or Discord up and down with any key, mouse button or volume wheel, without leaving the game. Works on the desktop too. |
| **Two voice chats at once** | Your mic in Discord is muted while you hold the voice key of the game, so nobody hears you twice. |
| **A clean microphone** | A filter removes fans, typing and whistling on your own computer. The mic can also stay closed until you talk. |
| **Thin walls** | The edge of the screen glows when you get too loud for the neighbours. |
| **An evening with music** | Party Mode puts the music first and still gets quiet when someone talks. |

Screenshots, recording, skip and pause are there as well. Everything can be switched on or off.

![The main window](docs/home.png)

**The mixer** shows how loud each program is, what a rule does to it right now and why. Move the slider and the rule remembers it. The level bars need Windows.

![The mixer: level of each program, and that the music is lower because the round is on](docs/mixer.png)

**The overlay** says what just got quieter and why, whether you are muted, and in TeamSpeak also who is talking. It only shows up when something happens. Each part can be a full entry, one line or just an icon, and every game can have its own corner and size. Bind a key to “Arrange the overlay” and you move it right over the game with the mouse.

It can also show who writes to you on WhatsApp, Signal, Telegram and others while you play. This is off until you pick the programs under Overlay. OpenGameBar then reads their notifications on your computer; it does not save or send them.

![The overlay at the edge of the screen: muted microphone, music volume and why it changed, the song, who is talking](docs/overlay.png)

*Usually you see only one of these at a time.*

**The too-loud warning** goes by how your voice sounds, not by the level. It is not perfect: loud laughter can set it off and it misses some shouts. [Here is how it was measured](training/README.md).

![The too-loud warning glows at the screen edge](docs/too-loud.png)

**The rules** are plain sentences you can change:

![Mix rules](docs/rules.png)

Save your own mix as a preset, or take one made for your kind of game. More are welcome in [`presets/rules.json`](presets/rules.json).

## Which music and voice chat

It controls the Spotify app until you pick another player under Mix rules. A browser works too, but then everything in that browser gets quieter.

Friends are noticed by the sound of the voice chat, so on Windows the Discord and TeamSpeak apps work without any setup. Discord in a browser tab does not. Names need a free TeamSpeak ClientQuery key.

## Which games

Any game, from any launcher. Most are recognised by themselves; if one is not, add it with two clicks. While the game is in front, the music is quieter.

Some games can say more. **Counter-Strike 2** reports whether you are alive, through Valve's own Game State Integration. The music is then quiet only during the round and plays at full volume while you wait. Click *Connect* once under Mix rules > Counter-Strike 2 and restart the game. It can also silence the CS2 music kits while your own music plays; the app shows the launch option for that. For other games, a small script can [report the same](AGENTS.md#other-games).

**Anti-cheat:** nothing is injected into the game, its memory is not read, and it gets no input. There are no macros and no snap tap. The overlay is an ordinary window, so run the game borderless. I still cannot promise how any anti-cheat will judge it.

## Install

This is an early version. Get it from [Releases](https://github.com/FDK45/opengamebar/releases).

**Windows:** run `…-windows-x64-setup.exe`. It needs no administrator rights. The files are not signed yet, so Windows will probably warn you. If you would rather not install anything, the `.zip` runs from any folder.

**Linux:** unpack `…-linux-x64.tar.gz` and run `./install.sh`. `./install.sh --remove` takes it off again. Global shortcuts need X11, and who is talking is only detected through TeamSpeak with its ClientQuery key. You also need `pactl`, `libxkbcommon-x11`, `ffmpeg` for recording and `dbus-monitor` for messages over the game.

**Noise filter on Windows:** the installer or a button in the app can set up [VB-CABLE](https://www.vb-cable.com). It is made by VB-Audio and is donationware, so please support them if you find it useful.

There is no account and there are no ads. Your voice and settings stay on your computer. The only thing it does online is look for a new version on GitHub every few hours and install it for the next start. You can turn that off.

## For tinkerers

Every setting is also available on the command line, with JSON output. [AGENTS.md](AGENTS.md) has the details.

```sh
ogb rule preset Focus
ogb bind add F13 VolumeDown --app music
```

It is written in Rust, with a lot of help from AI. The tests run on Windows and Linux for every change.

If a game is not recognised or something sounds wrong, please [open an issue](https://github.com/FDK45/opengamebar/issues). If you want to change something yourself, start with [CONTRIBUTING.md](CONTRIBUTING.md). What I have in mind next is in the [roadmap](ROADMAP.md).

[MIT licence](LICENSE)
