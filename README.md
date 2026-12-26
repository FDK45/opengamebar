<div align="center">

<img src="docs/logo.svg" alt="" width="80">

# OpenGameBar

Turns your music down when you are alive and back up when you are dead.<br>
Grew into a small open-source game bar for Windows and Linux.

[![Check](https://github.com/FDK45/opengamebar/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/FDK45/opengamebar/actions/workflows/check.yml)
[![MIT licence](https://img.shields.io/badge/licence-MIT-f27a35)](LICENSE)

[**Download**](https://github.com/FDK45/opengamebar/releases)

</div>

I play CS2 with music on. That meant missing footsteps, or alt-tabbing to Spotify every other round. So I made this.

Now the music goes quiet when the round starts, fades up to full volume when I am out, and drops when a friend starts talking. Afterwards everything is as loud as it was before. How loud and how fast is up to you.

![The main window](docs/home.png)

## What else it does

It kept growing with whatever annoyed me next. Everything here can be switched on or off.

**Volume keys for any app.** Turn Spotify or Discord up and down with any key, combination or volume wheel, without leaving the game. Screenshots, recording, skip and pause work the same way.

**Friends in voice chat.** TeamSpeak and Discord can go deaf while I hold the voice key in game. My microphone there can also stay closed and only open while I am actually talking.

**Being too loud.** The edge of the screen starts to glow when I shout, which my neighbours appreciate. It goes by how the voice sounds, not by the level. It is not perfect: loud laughter can set it off and it misses some shouts. [Here is how it was measured](training/README.md).

![The too-loud warning glows at the screen edge](docs/too-loud.png)

**Fan and keyboard noise.** A filter takes them out of your microphone, using the free RNNoise model on your own computer. On Windows it needs a virtual audio cable, more on that below.

**An overlay** that tells you what just got quieter and why, whether you are muted, and in TeamSpeak also who is talking. It only shows up when something happens. Fixed displays, such as system load, are there if you want them.

![The overlay at the edge of the screen: muted microphone, music volume and why it changed, the song, who is talking](docs/overlay.png)

*Over a drawn example scene. Usually you see only one of these at a time.*

**Drunk Mode**, for evenings when the music matters more than the game. It still gets quiet when someone talks or the bomb is down.

If you want it different, the rules are yours to change, for all games or just one:

![Mix rules](docs/rules.png)

## Which music and voice chat

It controls the Spotify app until you pick another player under Mix rules. A browser works too, but then everything in that browser gets quieter.

Friends are noticed by the sound of the voice chat, so on Windows the Discord and TeamSpeak apps work without any setup. Discord in a browser tab does not. Names need a free TeamSpeak ClientQuery key.

## Which games

It knows whether you are alive in CS2, because the game reports that itself through Valve's Game State Integration. Click *Connect* once under Mix rules > Counter-Strike 2, then restart CS2. Warmup and deathmatch do not count as a round, so the music does not jump every time you die there; you can change that. For other games the rules go by whether the game is in front, unless the game or a script [tells it more](AGENTS.md#other-games).

CS2 music kits can stay silent while your own music plays. For that, add `+exec opengamebar_music` to the launch options in Steam.

**Anti-cheat:** nothing is injected into the game, its memory is not read, and it gets no input. There are no macros and no snap tap. The overlay is an ordinary window, so run the game borderless. I still cannot promise how any anti-cheat will judge it.

## Install

This is an early version. Get it from [Releases](https://github.com/FDK45/opengamebar/releases).

**Windows:** run `…-windows-x64-setup.exe`. It needs no administrator rights. The files are not signed yet, so Windows will probably warn you. If you would rather not install anything, the `.zip` runs from any folder.

**Linux:** unpack `…-linux-x64.tar.gz` and run `./install.sh`. `./install.sh --remove` takes it off again. Global shortcuts need X11, and who is talking is only detected through TeamSpeak with its ClientQuery key. You also need `pactl`, `libxkbcommon-x11`, and `ffmpeg` for recording.

**Noise filter on Windows:** the installer can set up [VB-CABLE](https://www.vb-cable.com) if you tick it. It is made by VB-Audio and is donationware, so please support them if you find it useful.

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
