<div align="center">

<img src="docs/logo.svg" alt="" width="88">

# OpenGameBar

**Everything around your game, in one open-source tool.**

[![Check](https://github.com/FDK45/opengamebar/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/FDK45/opengamebar/actions/workflows/check.yml)
![Windows and Linux](https://img.shields.io/badge/Windows%20%7C%20Linux-1f1f21)
[![MIT licence](https://img.shields.io/badge/licence-MIT-f27a35)](LICENSE)

[**Download**](https://github.com/FDK45/opengamebar/releases) · [What is inside](#what-is-inside) · [Roadmap](ROADMAP.md) · [Contribute](CONTRIBUTING.md)

</div>

You want to play, not manage windows. But the music is too loud, Discord hears what was meant for your team, the fan hums into your microphone, and each of these has its own program, its own settings and its own icon next to the clock.

OpenGameBar puts all of it in one place. Set it up once, then control it from any key on any keyboard, without leaving the game. It is free, runs on Windows and Linux, needs no account and shows no ads.

![The overlay at the edge of the screen: muted microphone, music volume, who is talking, system load](docs/overlay.png)

*The overlay, over an example scene.*

## Why you will want it

- **One tool instead of five.** Mixer, shortcuts, microphone, overlay, recording and performance share one window and one look.
- **Stay in the game.** Any key, mouse button or volume wheel can control any app. The overlay shows what is going on, and only what you choose.
- **It thinks along.** OpenGameBar knows when you are playing and when someone is talking, and adjusts the sound for you. Afterwards everything is back as it was.
- **Sound good, stay on good terms.** Your friends hear you instead of your keyboard. And you notice when you get too loud, before your neighbours do.
- **Yours.** Open source under the MIT licence. Your voice and your settings never leave your computer.

![The main window](docs/home.png)

## What is inside

| | |
|---|---|
| **Mixer** | Volume for every app, by mouse, key or wheel |
| **Mix rules** | Volumes that follow the game: pick a preset, change it per game, or write a rule like *when someone talks, music to 40 %* |
| **Music while you watch** | Out of the round? The music fades up until you are back, and drops as soon as someone talks. For CS2 and every game that reports it |
| **Drunk Mode** | For evenings with music: the music comes first and the game steps back, or both 50/50 while you are alive. When someone talks or the round gets tight, the music drops sharply |
| **Balance** | While someone talks, the game is raised just enough to stay as audible as before |
| **Shortcuts** | Volume, play, skip, mute, screenshot and recording on any key or combination, for keyboards from any brand |
| **Noise filter** | Removes fans, typing, blowing and whistling from your microphone, for TeamSpeak, Discord and everything else. Uses the free RNNoise model on your own computer. Windows needs a virtual audio cable for this; the installer offers [VB-CABLE](https://vb-audio.com/Cable/) |
| **No double talk** | Hold your in-game voice key, and Discord or TeamSpeak do not hear you |
| **Open by talking** | Your microphone in Discord, TeamSpeak and others stays closed until you talk, the same way in every voice chat |
| **Too-loud warning** | The screen edge glows and spreads the longer and louder you shout. It judges how your voice *sounds*, not the level, so moving closer to the microphone should not set it off. It is not perfect: loud laughter counts as loud, and some shouts slip through ([measured results](training/README.md)) |
| **Overlay** | Who is talking, whether you are muted and why, what is playing, how your PC is doing. You decide what appears, when and where |
| **Capture** | Screenshots and 60 fps recording with game sound |

![The too-loud warning glows at the screen edge](docs/too-loud.png)

*Too loud? The glow grows from the edge until you lower your voice.*

![Mix rules](docs/rules.png)

## Works with your game

Any game works, with or without a launcher. OpenGameBar recognises most by itself, and you can add or exclude any program with one click. Rules apply while the game is in front. Counter-Strike 2 also reports by itself whether you are alive. Other games can do the same through a [small open interface](AGENTS.md#other-games).

OpenGameBar never injects into a game, reads its memory or sends input to it. Shortcuts only listen: there are no macros, no snap tap and no remapped game keys. The overlay is an ordinary window, so run the game borderless. No tool can promise how an anti-cheat will judge it.

## Install

From [Releases](https://github.com/FDK45/opengamebar/releases):

- **Windows:** open `…-windows-x64-setup.exe`. No administrator needed. Uninstall it like any other app. It is not signed yet, so Windows may ask before the first start.
- **Linux:** unpack `…-linux-x64.tar.gz` and run `./install.sh`. `./install.sh --remove` uninstalls it.

Prefer no installation on Windows? The `.zip` runs from any folder. This is an early version.

The Windows installer can also set up [VB-CABLE](https://www.vb-cable.com) for the noise filter, if you tick it. VB-CABLE is made by VB-Audio and is donationware: if you find it useful, please support them.

OpenGameBar keeps itself up to date: it asks GitHub for a new version, checks it and uses it from the next start on. If anything goes wrong, the old version stays. You can turn this off under Settings.

English and German, light and dark, following your system.

## How it compares

| | OpenGameBar | Xbox Game Bar |
|---|---|---|
| Volume per app | yes | yes |
| Rules that change volume by themselves | yes | no |
| Shortcuts for any app's volume | yes | no |
| Mutes voice chats while you talk in game | yes | no |
| Too-loud warning | yes | no |
| Recording | yes | yes, also the last seconds |
| Friends, achievements, widget store | no | yes |
| Open source | yes | no |
| Linux | X11, some limits | no |

**Linux limits:** global shortcuts need X11. Who is talking is detected through TeamSpeak only. Screenshots and recording need `ffmpeg`, volume needs `pactl`, the window needs `libxkbcommon-x11`.

## Control it from a script or an agent

Everything can be set from the command line, with JSON output:

```sh
ogb options
ogb rule preset Focus
ogb bind add F13 VolumeDown --app music
```

[AGENTS.md](AGENTS.md) explains it all.

## Join in

Ideas, translations, game support and code are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) gets you started, the [roadmap](ROADMAP.md) shows what is next. Not a programmer? Reports about games that are not recognised, or a look at the texts in your language, help just as much.

[MIT licence](LICENSE)
