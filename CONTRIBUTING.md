# Contributing

Read [AGENTS.md](AGENTS.md) first. It describes every setting, command and rule of the project, for people and for coding agents alike. **If your change adds or alters a setting, command, action, overlay part or behaviour, update AGENTS.md in the same pull request.** A test fails when a name is missing there.

## Build and test

You need Rust 1.92 or newer. On Linux also `libasound2-dev`.

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

Write the test first. `tests/linux-e2e.sh target/debug` runs the whole app on virtual screens with a stand-in for Spotify, Discord and a game. Its parts run at the same time. `tests/linux-shots.sh` takes pictures of every page, so a change to the look can be reviewed without opening the app.

### Real recordings

The tests in `cargo test` use generated sounds. To check the noise filter and the loudness warning with real ones, set `OPENGAMEBAR_SOUNDS` to a folder and run `cargo test --test real_sounds -- --nocapture`. [training/README.md](training/README.md) describes the folder and how the loudness model is trained. We used [CREMA-D](https://github.com/CheyneyComputerScience/CREMA-D), [ESC-50](https://github.com/karolpiczak/ESC-50) and whistles from Wikimedia Commons. Do not commit recordings, their licences differ.

`tests/linux-shots.sh <app built with --features shots> <ogb> <folder>` writes the pictures into the folder.

## Code guide

The linter decides, not taste: `cargo fmt` for layout, `cargo clippy` for everything else. Both run on every push, and a single warning fails the check. Run them before you open a pull request.

- **Test first.** A bug fix starts with a test that fails without it. Decisions live in plain functions that need no window, sound card or game, such as `mix` in `src/rules.rs`, so they can be tested.
- **One place per thing.** Rules in `rules.rs`, settings in `config.rs`, system calls only in `src/platform/`. Every function there exists for Windows, Linux and `other.rs`.
- **Nothing about one game outside its adapter.** See below.
- **Leave everything as you found it.** Whoever changes a volume or mutes a microphone stores the old state first, so that a crash can be undone at the next start.
- **Few dependencies.** Say in the pull request why a new one is worth it. Its licence must fit MIT.
- **Code is in English:** names, comments, test names and messages. Keep comments short and say why.
- **Every text in English and German**, with `tr("…", "…")`.

## Design guide

The app should look calm and be understood at a glance.

- **Use the building blocks** in `src/widgets.rs`: `group`, `row`, `switch`, `choice`, `tile`, `hint`. Colours come from `colors(ui)`, never as numbers in a page. If a building block is missing, add it there.
- **One accent colour**, orange, for what is active. Red is for danger and too loud, yellow for muted and warnings, everything else is grey.
- **Flat surfaces.** No glass look, no gradients, no shadows for decoration, no emoji.
- **One row, one decision.** Title on the left, control on the right, at most one short sentence below. Say what the user gets, not how it works.
- **Good defaults first.** Someone who changes nothing should be happy. Rare settings go to the end of a page.
- **The overlay must not be in the way.** It shows something only when it matters, is read in a glance, never takes the focus or a click, and stays readable on bright and dark scenes. Prefer an icon to a word.
- **Check your change** in light and dark, English and German, and from 800×600 to 4K. `tests/linux-shots.sh` takes all these pictures. Attach before and after to the pull request.

## Add a game

Rules, overlay and window never mention a particular game. They only ask: is a game in front, and is the player active? Please keep it that way.

- Without code: `ogb game add <process>`, or report the state from a script with `ogb game report <process> playing`.
- With code: add an entry to `ALL` in `src/games.rs`. If the game reports its state itself, add a `parse` function and tests with real sample messages. `src/gsi.rs` shows it for CS2, `src/rocket_league.rs` for a game with a socket of its own.

Only use interfaces the game offers officially. We do not accept anything that injects into a game, reads its memory or sends input to it.

## Commits and releases

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org): `feat: …`, `fix: …`, `docs: …`, `chore: …`. `feat!:` marks a breaking change.

From these, release-please keeps a pull request open with the next version and the changelog. To release, merge it. GitHub then runs all checks, builds for Windows and Linux, updates an old version with each finished package as a trial, installs and removes the app with each installer, and only then publishes.

**Every release has an installer.** `packaging/windows.iss` makes the one for Windows, `packaging/install.sh` is the one for Linux. Every pull request builds and tries them, and the release stops if one is missing. The `.zip` and `.tar.gz` stay as well, because installed versions update from them.

The version lives in `Cargo.toml` and is changed by release-please only. Tag, package names and the updater (`src/update.rs`) follow from it, and `tests/update_package.rs` stops the release if they do not match. Never rename the packages: installed versions look for these names.

## Add a preset for a game

Add an entry to `presets/rules.json`: a name and one sentence in English and German, the process names of the games in lower case without `.exe`, and the rules as `ogb rule list` prints them. `cargo test shipped` checks it. Say in the pull request in which game you tried it.

## Improve a translation

Texts are in the code as `tr("English", "German")`. All other languages are in `lang/<code>.json`, from the English text to its translation. They were written by an AI, so corrections by native speakers are very welcome. A test names every missing or outdated text.

## Record the demo again

`tests/demo/record.sh` films the real app on a virtual Linux screen, `tests/demo/compose.py` turns that into `docs/demo.gif` and `docs/demo.mp4`.
