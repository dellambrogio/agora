#!/bin/bash
# Checks that agora-core builds for Android (arm64), so nothing Linux-only creeps into the core.
# Needs the Android NDK, the aarch64-linux-android Rust target and cargo-ndk.
set -e
cd "$(dirname "$0")/.."
. tools/android-env.sh
cargo ndk -t arm64-v8a --platform 26 check -p agora-core "$@"
