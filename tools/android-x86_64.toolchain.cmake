# Wraps the NDK's toolchain for x86_64 Android (the emulator, for tools/update-doc.sh). See the arm64 one.
set(ANDROID_ABI x86_64)
set(ANDROID_PLATFORM android-26)
include($ENV{ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake)
