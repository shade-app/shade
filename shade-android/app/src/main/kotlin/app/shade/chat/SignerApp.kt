/*
 * Signing with another app, such as Amber (NIP-55).
 * From Coop, Copyright (C) 2026 Ren Amamiya & other Coop contributors. Joined and shortened for Shade in 2026.
 * GPL-3.0-or-later. See LICENSE.
 */
package app.shade.chat

import android.app.Activity
import android.content.Context
import android.content.Intent
import androidx.activity.result.ActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.core.net.toUri
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import rust.nostr.sdk.AsyncNostrSigner
import rust.nostr.sdk.Event
import rust.nostr.sdk.PublicKey
import rust.nostr.sdk.UnsignedEvent

/** Opens the signer app and waits for its answer. Only possible while Shade is on screen. */
object SignerScreen {
    var launcher: ActivityResultLauncher<Intent>? = null
    private var pending: CompletableDeferred<ActivityResult>? = null
    private val one = Mutex()

    suspend fun ask(intent: Intent): Intent? = one.withLock {
        withContext(Dispatchers.Main) {
            val answer = CompletableDeferred<ActivityResult>().also { pending = it }
            (launcher ?: error("Open Shade to use your signer app")).launch(intent)
            val result = answer.await()
            result.data.takeIf { result.resultCode == Activity.RESULT_OK && it?.getBooleanExtra("rejected", false) == false }
        }
    }

    fun answer(result: ActivityResult) { pending?.complete(result); pending = null }
}

class SignerApp(private val context: Context, private val app: String, private val me: PublicKey) : AsyncNostrSigner {
    // The signer answers quietly once allowed. If not, its own screen opens.
    private suspend fun request(type: String, payload: String, other: PublicKey?, key: String, id: String? = null): String {
        val columns = arrayOf(payload, other?.toHex() ?: "", me.toHex())
        context.contentResolver.query("content://$app.${type.uppercase()}".toUri(), columns, null, null, null)?.use { row ->
            if (row.getColumnIndex("rejected") > -1) error("Your signer app said no")
            val at = row.getColumnIndex(key)
            if (at > -1 && row.moveToFirst()) row.getString(at)?.let { return it }
        }
        val intent = Intent(Intent.ACTION_VIEW, "nostrsigner:$payload".toUri()).setPackage(app)
            .putExtra("type", type).putExtra("current_user", me.toHex())
        if (other != null) intent.putExtra("pubkey", other.toHex())
        if (id != null) intent.putExtra("id", id)
        return SignerScreen.ask(intent)?.getStringExtra(key) ?: error("Your signer app said no")
    }

    override suspend fun getPublicKeyAsync() = me
    override suspend fun signEventAsync(unsignedEvent: UnsignedEvent) =
        Event.fromJson(request("sign_event", unsignedEvent.asJson(), null, "event", unsignedEvent.id()?.toHex()))
    override suspend fun nip04EncryptAsync(publicKey: PublicKey, content: String) = request("nip04_encrypt", content, publicKey, "result")
    override suspend fun nip04DecryptAsync(publicKey: PublicKey, encryptedContent: String) = request("nip04_decrypt", encryptedContent, publicKey, "result")
    override suspend fun nip44EncryptAsync(publicKey: PublicKey, content: String) = request("nip44_encrypt", content, publicKey, "result")
    override suspend fun nip44DecryptAsync(publicKey: PublicKey, payload: String) = request("nip44_decrypt", payload, publicKey, "result")

    companion object {
        private const val ALLOW = """[{"type":"sign_event","kind":0},{"type":"sign_event","kind":13},{"type":"sign_event","kind":10002},{"type":"sign_event","kind":10050},{"type":"sign_event","kind":22242},{"type":"sign_event","kind":25050},{"type":"sign_event","kind":25051},{"type":"sign_event","kind":25052},{"type":"sign_event","kind":25053},{"type":"sign_event","kind":25054},{"type":"sign_event","kind":25055},{"type":"nip44_encrypt"},{"type":"nip44_decrypt"}]"""
        private fun find() = Intent(Intent.ACTION_VIEW, "nostrsigner:".toUri())

        fun installed(context: Context) = context.packageManager.queryIntentActivities(find(), 0).isNotEmpty()

        /** Returns the signer app's package name and the account's public key. */
        suspend fun connect(): Pair<String, PublicKey>? {
            val answer = SignerScreen.ask(find().putExtra("type", "get_public_key").putExtra("permissions", ALLOW)) ?: return null
            return (answer.getStringExtra("package") ?: return null) to PublicKey.parse(answer.getStringExtra("result") ?: return null)
        }
    }
}
