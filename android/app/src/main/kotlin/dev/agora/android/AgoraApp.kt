package dev.agora.android

import android.app.Application
import android.content.pm.ApplicationInfo
import java.io.File
import uniffi.agora_android.Agora

/** Holds the Rust core for the whole process (one database, one set of loaded speech engines). */
class AgoraApp : Application() {
  lateinit var agora: Agora
    private set

  override fun onCreate() {
    super.onCreate()
    Native.init(this)
    agora = Agora(filesDir.absolutePath, KeystoreVault(this))
    importDevKey()
  }

  /**
   * Debug builds only: takes a key left by tools/set-key-android.sh in the app's private files, stores it encrypted
   * like a pasted one, and deletes the file.
   */
  private fun importDevKey() {
    if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) return
    val file = File(filesDir, "import-key.txt")
    if (!file.exists()) return
    runCatching { agora.setKey(file.readText()) }
    file.delete()
  }
}
