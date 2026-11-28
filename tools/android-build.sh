#!/bin/bash
# Builds the Android app: the Rust core for arm64, its native libraries into jniLibs, the Kotlin bindings
# (UniFFI), then the APK with Gradle.
#   tools/android-build.sh            debug APK
#   tools/android-build.sh --install  ... and install it on the connected phone
#   tools/android-build.sh --demo     the demo app (dev.agora.android.demo) for tools/update-doc.sh
set -e
cd "$(dirname "$0")/.."
. tools/android-env.sh

# The phone is arm64; the demo app for the screenshots runs on the x86_64 emulator.
if [ "$1" = "--demo" ]; then abi=x86_64 target=x86_64-linux-android; else abi=arm64-v8a target=aarch64-linux-android; fi
cargo ndk -t $abi --platform 29 build --release -p agora-android
out=target/$target/release
jni=android/app/src/main/jniLibs/$abi
mkdir -p "$jni"
cp "$out/libagora_android.so" "$out/libsherpa-onnx-c-api.so" "$out/libonnxruntime.so" "$jni/"
cp "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/$target/libc++_shared.so" "$jni/"

gen=android/app/src/main/kotlin/uniffi
rm -rf "$gen"
cargo run -q -p agora-android --bin uniffi-bindgen -- \
    generate --library "$out/libagora_android.so" --language kotlin --out-dir android/app/src/main/kotlin --no-format

cd android
if [ "$1" = "--demo" ]; then
    ./gradlew -q assembleDebug -Pdemo
else
    ./gradlew -q assembleDebug
fi
apk=app/build/outputs/apk/debug/app-debug.apk
echo "built android/$apk"
if [ "$1" = "--install" ]; then
    adb install -r "$apk"
fi
