# Agora

Talk out loud with Claude personas: an ML expert, a software architect, a mobile developer… each with its own
system prompt and its own voice. You just talk (or hold a key), the persona answers out loud, and you can cut in at
any time.

Speech recognition and voices run on your machine; only the conversation text goes to the Claude API, with your own
API key.

**Status:** Linux desktop and Android (Pixel 10 tested), on the same Rust core; one persona or a group of up to four
per chat.

## Screenshots

### Desktop (Linux)

| A group chat | The persona gallery |
|---|---|
| ![A group chat on the desktop](docs/screenshots/desktop-chat.png) | ![The persona gallery on the desktop](docs/screenshots/desktop-gallery.png) |

### Mobile (Android)

| Chats | A group chat | The persona gallery |
|---|---|---|
| <img src="docs/screenshots/phone-home.png" alt="Chats on Android" width="260"> | <img src="docs/screenshots/phone-chat.png" alt="A group chat on Android" width="260"> | <img src="docs/screenshots/phone-gallery.png" alt="The persona gallery on Android" width="260"> |

Screenshots from made-up demo data; `just update-doc` takes them again.

## Features

- Personas with a name, system prompt, voice (28 English Kokoro voices), Claude model (Sonnet 5.5 or Opus 5.5) and
  topic words that help speech recognition.
- Pictures: each gallery persona has a drawn face, and any persona can have your own picture (PNG, JPEG or WebP).
- A persona gallery with 14 ready-made personas (ML expert, mobile developer, software architect, therapist, product
  manager, security reviewer, language tutor, devil's advocate, interviewer, writing coach, startup advisor, science
  explainer, and a progressive and a conservative voice for political debates): listen to each voice, add with one
  click, then edit as your own. Each is a `persona.md` in [`personas/`](personas/); what every persona is told about
  the app (a spoken conversation) is in [`personas/app.md`](personas/app.md).
- A video-meeting-style window: tiles for the personas and you (a ring shows who is talking), a bar with the mic,
  mute, transcript and end chat, and the transcript with a text field on the right.
- Group chats with up to four personas: name someone ("Architect, …", "both of you") and they answer; otherwise
  each persona with something useful to add takes the floor, in turn, hearing the ones before. A quick Claude Haiku
  request picks who; the next speaker's answer is prepared while the current one talks. Add people during a chat.
- Always listening (the default): just talk. A pause ends what you say; talking over a persona interrupts it, as in
  a real conversation. The personas' own voices are cancelled out of the microphone (WebRTC's echo canceller, in pure Rust
  via [sonora](https://github.com/dignifiedquire/sonora)), so speakers work, not only headphones; a Silero voice
  detector hears when you talk. The mic button turns the microphone off.
- Or push-to-talk (mic mode menu next to the talk button): hold **Space** (or **Ctrl+Space** while typing, or the
  *Hold to talk* button), release to send. Space works in both modes. Or type.
- Replies stream in and are spoken sentence by sentence while they are still being written.
- Interrupt by talking or typing: the voice stops at once and the persona remembers only what you actually heard.
- Technical words, numbers and acronyms are made sayable ("PyTorch", "2e-4", "GPUs"); add your own pronunciations
  in Preferences.
- Conversations are saved locally and can be continued later. Mute for text only.

## Requirements

- Linux with GTK 4.18+ and libadwaita 1.7+ (tested on Ubuntu 26.04, sway, PipeWire).
- A Secret Service keyring (gnome-keyring or KWallet) for the API key.
- Rust (stable), CMake and Clang (whisper.cpp is built from source).
- An [Anthropic API key](https://console.anthropic.com/).

```sh
sudo apt install build-essential cmake libclang-dev libgtk-4-dev libadwaita-1-dev libasound2-dev
```

## Build and run

Common tasks are in the `justfile` (`just` lists them: `just run`, `just test`, `just android-install`, …).

```sh
cargo build --release
tools/set-key.sh            # saves your API key in the keyring (or paste it in Preferences)
./target/release/agora
tools/install-desktop.sh    # optional: Agora in the app launcher, with its icon
```

`tools/set-key.sh` reads the key from `.secrets/anthropic_api_key` (git-ignored), from the clipboard
(`--clipboard`), or asks for it; it is passed to `agora --set-key` on stdin, never on the command line.

On first start Agora offers to download the speech models (~0.8 GB: Whisper small, Kokoro). They are stored in
`~/.local/share/agora/models/` with the database (`agora.db`) and a per-turn latency log.

The voice library (sherpa-onnx) is linked as a shared library: its `.so` files are placed next to the `agora`
binary by the build and must stay there.

## Android

The same app on the phone (Kotlin + Jetpack Compose over the shared core through [UniFFI](https://mozilla.github.io/uniffi-rs/)):
chats with one or more personas, always listening or push-to-talk, the transcript, the gallery, the persona editor
and settings. Speech runs on the phone (Whisper base by default: about 0.7 s to transcribe 4 s of speech on a
Pixel 10). The API key is pasted in Settings and kept encrypted with the Android Keystore; a chat keeps going with
the screen off (a foreground service).

```sh
tools/android-build.sh --install   # Rust core for arm64, Kotlin bindings, debug APK, install over USB
tools/set-key-android.sh           # development: the key from .secrets/ into the debug app, over USB
```

Needs the Android SDK and NDK, `cargo-ndk` and the `aarch64-linux-android` Rust target. On first start the app asks
for the microphone and downloads the speech models (about 500 MB).

## What it costs

Speech recognition and the voices run on your device, so they cost nothing. The only cost is the Claude API, billed to
your own key. Rough estimates at list prices (November 2026), for short spoken replies with prompt caching on:

| | One persona (Sonnet 5.5) | Group of two (Sonnet 5.5) |
|---|---|---|
| A short chat (10 exchanges) | about $0.03 | about $0.07 |
| An hour of talking (about 100 exchanges) | about $0.20–0.30 | about $0.50–0.70 |

- Opus 5.5 costs about twice as much as Sonnet 5.5 ($4 / $20 per million input / output tokens, against $2 / $10).
- In a group chat each persona that answers is one request, and when you name nobody a small Claude Haiku 5.5
  request picks who answers (well under $0.001 each).
- Each request carries the persona's instructions (about 500 tokens) and the chat so far. Long chats cost more per
  exchange, but the repeated part is cached and billed at a twentieth of the input price while you keep talking (the
  cache lasts 5 minutes between messages).
- Your API usage page in the Claude Console shows the real numbers.

## What leaves your machine

- Conversation text and persona prompts, to `api.anthropic.com` (Claude Messages API).
- Model downloads from Hugging Face (Whisper) and GitHub (Kokoro, sherpa-onnx), each checked against a SHA-256.

Nothing else: no accounts, no telemetry. Your audio never leaves the machine.

## Project layout

```
crates/agora-core   all logic, no UI: personas and storage (SQLite), Claude client (streaming), speech
                    recognition (whisper.cpp), voices (Kokoro via sherpa-onnx), pronunciation, audio,
                    turn logic. Engines sit behind traits, so they can be swapped.
crates/agora-gtk    the Linux app (GTK 4 + libadwaita), binary `agora`
crates/agora-android the core for the Android app, exposed to Kotlin with UniFFI
android/            the Android app (Kotlin, Jetpack Compose)
personas/           the gallery's personas and the instructions every persona gets (app.md)
data/               the app icon and the desktop entry
tools/              set-key.sh, install-desktop.sh (adds Agora to the app launcher), android-build.sh,
                    android-check.sh, set-key-android.sh
```

## Development

```sh
cargo test --workspace          # offline: fake engines, no microphone, speakers or network needed
tools/android-check.sh          # needs the Android NDK, cargo-ndk and the aarch64-linux-android target
cargo run --release -p agora-core --example mic_loop   # microphone → Whisper → Kokoro, by ear
```

## License

GPL-3.0-or-later, see [LICENSE](LICENSE).

The speech models are downloaded at run time and have their own licences: Whisper (MIT), Kokoro-82M (Apache-2.0).
sherpa-onnx is Apache-2.0, whisper.cpp is MIT.
