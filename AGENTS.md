# Talkmeter

A dictation app for macOS, in Rust with GPUI.
Hold the shortcut or tap it twice, speak, and the text is pasted in the active field, with the cost of the phrase in sight.
Version 1 runs on macOS only, with ElevenLabs as the only provider and the user's own API key.

## Rules of the product

- The API key lives only in the system keychain. It never goes to a file, a log, an error message, a test or the repository.
- Audio stays in memory. It is dropped after a success, a cancel or when the app closes.
- No telemetry, no accounts and no server of our own.
- A failed transcription is never sent again without the user asking, because it could be charged twice.
- Only an exact cost is shown bare. Approximate and estimated ones carry `~`, and an unknown cost says "Cost unavailable", never zero.
- Looking up the cost never delays the paste.
- The app never pastes into a password field, and its floating window never takes the focus.
- `Command + Option` with another key still reaches the other apps. The app drops the audio and lets the key through.
- The interface is in English, and its text lives in a single module.

## Architecture

- `core` knows neither GPUI nor ElevenLabs. The state machine is tested with no window, microphone or network.
- Modules: `core`, `audio`, `hotkey`, `focus`, `paste`, `providers`, `storage` and `app`.
- Code for macOS stays in `hotkey`, `focus`, `paste` and `app`, so that Windows and Linux can come later without touching the core.
- Audio, network and database work run off the UI thread.
- Every provider implements the same `Transcriber` contract.
- The GPUI version is pinned in `Cargo.toml`.
- Code taken from Handy keeps its MIT notice. Its name and logo are not used.

## How to work

- Write the test before the rule. Start a bug fix by reproducing what the user would do.
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass before a commit.
- Read the current documentation of a crate or an API before relying on it, and keep the link next to the decision.
- Say a check passed only after running it, with the command and its result.
- Fix warnings and flaky tests when they show up.
- Prefer what is simple, robust and easy to maintain.

## Text

- Code, commits, issues and public documents are in English.
- Never use the em dash; use "-".
- One sentence per line in long Markdown files.
- Commits, pull requests and documents carry no credit to an agent or an AI.
- Never edit `CHANGELOG.md` or generated files by hand.
