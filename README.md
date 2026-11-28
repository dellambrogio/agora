# Agora

Talk out loud with Claude personas: an ML expert, a software architect, a mobile developer… each with its own
system prompt and its own voice. You hold a key (or a button) to speak, the persona answers out loud, and you can
cut in at any time.

Speech recognition and voices run on your machine; only the conversation text goes to the Claude API, with your own
API key.

**Status:** Linux desktop, with one persona or a group of up to four per call. Android (same core) is next.

## Features

- Personas with a name, system prompt, voice (28 English Kokoro voices), Claude model (Sonnet 5.5 or Opus 5.5) and
  topic words that help speech recognition.
- A persona gallery with 12 ready-made personas (ML expert, mobile developer, software architect, therapist, product
  manager, security reviewer, language tutor, devil's advocate, interviewer, writing coach, startup advisor,
  science explainer): listen to each voice, add with one click, then edit as your own. Each is a
  `persona.md` in [`personas/`](personas/); what every persona is told about the app (a spoken conversation) is in
  [`personas/app.md`](personas/app.md).
- A call-style window: tiles for the persona and you (a ring shows who is talking), a call bar (hold to talk,
  mute, transcript, end call) and the transcript with a text field on the right.
- Group calls with up to four personas: name someone ("Architect, …", "both of you") and they answer; otherwise
  each persona with something useful to add takes the floor, in turn, hearing the ones before. A quick Claude Haiku
  call picks who; the next speaker's answer is prepared while the current one talks. Add people during a call.
- Push-to-talk: hold **Space** (or **Ctrl+Space** while typing, or the *Hold to talk* button), release to send. Or type.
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

```sh
cargo build --release
tools/set-key.sh            # saves your API key in the keyring (or paste it in Preferences)
./target/release/agora
```

`tools/set-key.sh` reads the key from `.secrets/anthropic_api_key` (git-ignored), from the clipboard
(`--clipboard`), or asks for it; it is passed to `agora --set-key` on stdin, never on the command line.

On first start Agora offers to download the speech models (~0.8 GB: Whisper small, Kokoro). They are stored in
`~/.local/share/agora/models/` with the database (`agora.db`) and a per-turn latency log.

The voice library (sherpa-onnx) is linked as a shared library: its `.so` files are placed next to the `agora`
binary by the build and must stay there.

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
tools/              set-key.sh, android-check.sh (checks the core builds for Android)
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
