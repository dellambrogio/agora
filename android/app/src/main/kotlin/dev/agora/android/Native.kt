package dev.agora.android

import android.content.Context

/** JNI entry points that UniFFI doesn't cover (see `init` in crates/agora-android/src/lib.rs). */
object Native {
  init {
    System.loadLibrary("agora_android")
  }

  /** Lets the Rust HTTPS client check certificates with Android's verifier. Call once, before any network use. */
  @JvmStatic external fun init(context: Context)
}
