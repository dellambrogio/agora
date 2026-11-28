package dev.agora.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.agora_android.KeyVault

/**
 * Keeps the Anthropic API key encrypted (AES-GCM) with a key that never leaves the Android Keystore; only the
 * ciphertext is stored, in the app's private preferences.
 */
class KeystoreVault(context: Context) : KeyVault {
  private val prefs = context.getSharedPreferences("vault", Context.MODE_PRIVATE)

  private fun secretKey(): SecretKey {
    val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
    val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
    gen.init(
      KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .build()
    )
    return gen.generateKey()
  }

  override fun load(): String? {
    val data = prefs.getString(DATA, null) ?: return null
    val iv = prefs.getString(IV, null) ?: return null
    return runCatching {
      val c = Cipher.getInstance(TRANSFORM)
      c.init(Cipher.DECRYPT_MODE, secretKey(), GCMParameterSpec(128, Base64.decode(iv, Base64.NO_WRAP)))
      String(c.doFinal(Base64.decode(data, Base64.NO_WRAP)), Charsets.UTF_8)
    }.getOrNull()
  }

  override fun save(key: String): Boolean =
    runCatching {
        val c = Cipher.getInstance(TRANSFORM)
        c.init(Cipher.ENCRYPT_MODE, secretKey())
        val data = c.doFinal(key.toByteArray(Charsets.UTF_8))
        prefs
          .edit()
          .putString(DATA, Base64.encodeToString(data, Base64.NO_WRAP))
          .putString(IV, Base64.encodeToString(c.iv, Base64.NO_WRAP))
          .commit()
      }
      .getOrDefault(false)

  override fun clear() {
    prefs.edit().clear().commit()
  }

  private companion object {
    const val ALIAS = "agora-api-key"
    const val TRANSFORM = "AES/GCM/NoPadding"
    const val DATA = "key"
    const val IV = "iv"
  }
}
