# OpenGameBar

**The open-source game bar that brings everything together in one tool.** App mixer, shortcuts for any key, voice chat, capture, performance and an overlay. For Windows and Linux, written in Rust.

![Home](docs/home.png)

## What it does

- **Mix rules.** Music gets quieter while you are alive in a round, or when someone talks, and comes back on its own. Pick a preset, change it per game, or write your own rule.
- **Balance.** Optional: while anyone talks, the game is raised just enough to stay as audible as before.
- **Mixer and shortcuts.** Volume per app, play, skip, mute, screenshot and recording on any key, combination, mouse button or the wheel. Made for keyboards from any brand.
- **No double talk.** Hold your in-game voice key and your microphone is muted in Discord, TeamSpeak or any other program you choose.
- **Noise filter.** Fans, typing, blowing and whistling disappear from your microphone, also in TeamSpeak. It runs on your computer, using the free RNNoise model. Only the microphone passes through it. Windows needs a virtual audio cable such as [VB-CABLE](https://vb-audio.com/Cable/) for this.
- **Too loud?** The screen edge glows, and the longer you shout, the more it takes over. The louder you are, the faster. It judges how strained your voice *sounds*, not the level, so moving closer to the microphone should not set it off. It makes mistakes: loud laughter counts as loud, and not every shout is caught ([measured results](training/README.md)). Everything stays on your computer.
- **Overlay.** Shows why your mic is muted, who is talking on TeamSpeak, what is playing and how your PC is doing. You choose what appears, when, and in which order.
- **Capture and performance.** Screenshots, screen recording with sound, CPU, GPU and memory.

![Mix rules](docs/rules.png)

## Works with your game

Any game works, with or without a launcher. OpenGameBar recognises most by itself, and you can add or exclude any program with one click. Rules apply while the game is in front. Counter-Strike 2 also reports by itself whether you are alive. Other games can do the same through a [small open interface](AGENTS.md#other-games).

OpenGameBar never injects into a game, reads its memory or sends input to it. Shortcuts only listen: there are no macros, no snap tap and no remapped game keys. The overlay is an ordinary window, so run the game borderless. No tool can promise how an anti-cheat will judge it.

## Install

Download the archive from Releases, unpack it and start `opengamebar`. This is an early version. The Windows program is not signed yet, so Windows may ask before the first start.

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

**Linux limits:** global shortcuts need X11. Who is talking is detected through TeamSpeak only. Screenshots and recording need `ffmpeg`, volume needs `pactl`.

## Control it from a script or an agent

Everything can be set from the command line, with JSON output:

```sh
ogb options
ogb rule preset Focus
ogb bind add F13 VolumeDown --app spotify
```

[AGENTS.md](AGENTS.md) explains it all. To help out, see [CONTRIBUTING.md](CONTRIBUTING.md). MIT licence.
