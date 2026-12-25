/*
 * Shade: private chat over Nostr.
 * Copyright (C) 2026 Shade contributors. Based in part on Coop, Copyright (C) 2026 Ren Amamiya
 * & other Coop contributors (https://git.reya.info/reya/coop-mobile). Changed for Shade in 2026.
 * GPL-3.0-or-later. See LICENSE.
 */
package app.shade.chat

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Encrypts everything Shade saves. One random key does the work, and that key is itself locked
 * with a key that never leaves the phone's secure hardware.
 */
class Vault(context: Context) {
    private val prefs = context.getSharedPreferences("vault", Context.MODE_PRIVATE)
    private val key: SecretKey by lazy { load() ?: create() }

    fun seal(data: ByteArray): ByteArray = seal(key, data)
    fun open(data: ByteArray): ByteArray = open(key, data)
    fun seal(text: String): ByteArray = seal(text.toByteArray())
    fun openText(data: ByteArray): String = String(open(data))

    private fun load(): SecretKey? {
        val saved = prefs.getString("key", null) ?: return null
        return SecretKeySpec(open(hardwareKey(), Base64.decode(saved, Base64.NO_WRAP)), "AES")
    }

    private fun create(): SecretKey {
        val raw = ByteArray(32).also { SecureRandom().nextBytes(it) }
        prefs.edit().putString("key", Base64.encodeToString(seal(hardwareKey(), raw), Base64.NO_WRAP)).commit()
        return SecretKeySpec(raw, "AES")
    }

    private fun hardwareKey(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build()
            )
        }.generateKey()
    }

    companion object {
        private const val ALIAS = "shade"

        fun seal(key: SecretKey, data: ByteArray): ByteArray {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key) }
            return cipher.iv + cipher.doFinal(data)
        }

        fun open(key: SecretKey, data: ByteArray): ByteArray {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, data, 0, 12))
            return cipher.doFinal(data, 12, data.size - 12)
        }
    }
}
