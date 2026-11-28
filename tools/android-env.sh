# Environment for building agora-core for arm64 Android (sourced by the android-*.sh scripts).
export ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}
# whisper.cpp is built with CMake; whisper-rs-sys forwards CMAKE_* and GGML_* variables to it.
export CMAKE_TOOLCHAIN_FILE_aarch64_linux_android=$PWD/tools/android-arm64.toolchain.cmake
export CMAKE_TOOLCHAIN_FILE_x86_64_linux_android=$PWD/tools/android-x86_64.toolchain.cmake
# Use the phone CPU's vector instructions (dot product, int8 matrix, fp16): Whisper runs about 4x faster with them.
# Changing these needs `cargo clean -p whisper-rs-sys --target aarch64-linux-android` (CMake caches them).
export GGML_NATIVE=OFF
export GGML_CPU_ARM_ARCH=armv8.2-a+dotprod+i8mm+fp16
