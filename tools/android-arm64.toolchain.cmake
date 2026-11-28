# Wraps the NDK's toolchain for arm64 Android. whisper-rs-sys only forwards CMAKE_* variables to CMake,
# so ANDROID_ABI/ANDROID_PLATFORM are set here instead of on the command line.
set(ANDROID_ABI arm64-v8a)
set(ANDROID_PLATFORM android-26)
include($ENV{ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake)
