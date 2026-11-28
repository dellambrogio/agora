#!/bin/bash
# Checks that agora-core builds for Android (arm64), so nothing Linux-only creeps into the core.
# Needs the Android NDK, the aarch64-linux-android Rust target and cargo-ndk.
set -e
cd "$(dirname "$0")/.."
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(ls -d "$HOME"/Android/Sdk/ndk/* | sort -V | tail -1)}
# whisper.cpp is built with CMake; whisper-rs-sys forwards CMAKE_* variables to it.
export CMAKE_TOOLCHAIN_FILE_aarch64_linux_android=$PWD/tools/android-arm64.toolchain.cmake
cargo ndk -t arm64-v8a --platform 26 check -p agora-core "$@"
