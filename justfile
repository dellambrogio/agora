# Agora: voice chats with Claude personas (Linux desktop and Android).

# list recipes
default:
    @just --list

# --- desktop ---

# build the Linux app (release)
build:
    cargo build --release -p agora-gtk

# build and run the Linux app
run: build
    ./target/release/agora

# save the API key in the keyring (from .secrets/anthropic_api_key, or asks; --clipboard to paste it)
key *args:
    tools/set-key.sh {{args}}

# add Agora to the app launcher, with its icon
install: build
    tools/install-desktop.sh

# --- checks ---

# tests (offline: fake engines, no microphone, speakers or network)
test:
    cargo test --workspace

# clippy on everything, warnings as errors
lint:
    cargo clippy --workspace --all-targets -- -D warnings

# tests, lint, and the core building for Android
check: test lint android-check

# check that the core builds for Android (arm64)
android-check:
    tools/android-check.sh

# --- android ---

# build the Android debug APK (Rust core, Kotlin bindings, Gradle)
android:
    tools/android-build.sh

# build the APK and install it on the phone connected over USB
android-install:
    tools/android-build.sh --install

# build, install and open the app on the phone
android-run: android-install
    adb shell am start -n dev.agora.android/.MainActivity

# put the API key from .secrets/ into the debug app on the phone (over USB)
android-key:
    tools/set-key-android.sh

# the app's log on the phone (errors from the core are tagged "agora")
android-log:
    adb logcat -s agora AndroidRuntime

# --- docs ---

# README screenshots of both apps from made-up demo data
update-doc: update-doc-desktop update-doc-android

# README screenshots of the Linux app (needs sway and grim)
update-doc-desktop:
    tools/update-doc.sh desktop

# README screenshots of the Android app, in the Android emulator (a real phone is not touched)
update-doc-android:
    tools/update-doc.sh android

# --- diagnostics ---

# echo test on the real devices: plays a voice and prints what always-on listening hears (--quiet: talk yourself)
echo-test *args:
    cargo run --release -p agora-core --example listen -- ~/.local/share/agora/models/kokoro-multi-lang-v1_0 ~/.local/share/agora/models/silero_vad.onnx {{args}}

# turn latencies (transcription, first text, first audio) of the last desktop chats
latency:
    tail -n 20 ~/.local/share/agora/latency.log
