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

## Add a game

Rules, overlay and window never mention a particular game. They only ask: is a game in front, and is the player active? Please keep it that way.

- Without code: `ogb game add <process>`, or report the state from a script with `ogb game report <process> playing`.
- With code: add an entry to `ALL` in `src/games.rs`. If the game reports its state itself, add a `parse` function and tests with real sample messages. `src/gsi.rs` shows it for CS2.

Only use interfaces the game offers officially. We do not accept anything that injects into a game, reads its memory or sends input to it.

## Commits and releases

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org): `feat: …`, `fix: …`, `docs: …`, `chore: …`. `feat!:` marks a breaking change.

From these, release-please keeps a pull request open with the next version and the changelog. To release, merge it. GitHub then runs all checks, builds for Windows and Linux, updates an old version with each finished package as a trial, and only then publishes.

The version lives in `Cargo.toml` and is changed by release-please only. Tag, package names and the updater (`src/update.rs`) follow from it, and `tests/update_package.rs` stops the release if they do not match. Never rename the packages: installed versions look for these names.
