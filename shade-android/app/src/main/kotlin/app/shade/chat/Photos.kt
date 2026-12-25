/* Shade. GPL-3.0-or-later. See LICENSE. */
package app.shade.chat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.util.Base64
import org.json.JSONObject
import rust.nostr.sdk.EventBuilder
import rust.nostr.sdk.Keys
import rust.nostr.sdk.Kind
import rust.nostr.sdk.Tag
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import kotlin.math.max

/** Bigger ones take too long on a phone's connection */
private const val GIF_LIMIT = 10_000_000

fun ByteArray.hex() = joinToString("") { "%02x".format(it) }
fun String.unhex() = chunked(2).map { it.toInt(16).toByte() }.toByteArray()
fun sha256(data: ByteArray) = MessageDigest.getInstance("SHA-256").digest(data).hex()

/**
 * Photos and voice messages leave the phone encrypted, each with its own key. The key travels only inside the private
 * message (NIP-17, kind 15), so the file host stores scrambled bytes and never learns who sent them.
 */
class Photos(private val context: Context, private val vault: Vault) {
    private val folder = File(context.filesDir, "photos").apply { mkdirs() }
    private fun file(name: String) = File(folder, name.filter { it.isLetterOrDigit() || it == '-' })

    fun has(name: String) = file(name).exists()
    fun load(name: String): ByteArray? = file(name).takeIf { it.exists() }?.let { vault.open(it.readBytes()) }
    fun save(name: String, data: ByteArray) = file(name).writeBytes(vault.seal(data))
    fun remove(name: String) { file(name).delete() }
    fun wipe() { folder.listFiles()?.forEach { it.delete() } }

    /** The file itself if it is a moving GIF. */
    fun gif(uri: Uri): Gif? {
        val data = context.contentResolver.openInputStream(uri)!!.use { s ->
            val head = ByteArray(4)
            if (s.read(head) != 4 || String(head, Charsets.ISO_8859_1) != "GIF8") return null
            val out = ByteArrayOutputStream().apply { write(head) }
            val part = ByteArray(64 * 1024)
            while (true) { val n = s.read(part); if (n < 0) break; out.write(part, 0, n); if (out.size() > GIF_LIMIT) throw TooBig() }
            out.toByteArray()
        }
        return cleanGif(data)
    }
    class TooBig : Exception()

    /** Shrinks the photo and drops hidden details such as where it was taken. */
    fun prepare(uri: Uri): ByteArray = jpeg(open(uri, 1600), 85)

    /** Keeps a photo as a chat background. Its name ends in the bubbles that suit it. */
    fun addWall(uri: Uri): String {
        val (soft, set) = wallFrom(open(uri, 1080))
        val name = "wall-" + ByteArray(8).also { SecureRandom().nextBytes(it) }.hex() + "-" + set
        save(name, jpeg(soft, 92))
        return name
    }
    /** Chat backgrounds that no chat uses any more. */
    fun tidyWalls(settings: String) { folder.listFiles()?.forEach { if (it.name.startsWith("wall-") && it.name !in settings) it.delete() } }

    private fun jpeg(bitmap: Bitmap, quality: Int) = ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.JPEG, quality, it) }.toByteArray()
    private fun open(uri: Uri, limit: Int): Bitmap =
        if (Build.VERSION.SDK_INT >= 28) {
            ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val scale = max(info.size.width, info.size.height) / limit.toFloat()
                if (scale > 1) decoder.setTargetSize(max(1, (info.size.width / scale).toInt()), max(1, (info.size.height / scale).toInt()))
            }
        } else {
            val bytes = context.contentResolver.openInputStream(uri)!!.use { it.readBytes() }
            val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
            size.inJustDecodeBounds = false
            size.inSampleSize = generateSequence(1) { it * 2 }.first { max(size.outWidth, size.outHeight) / it <= limit }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        }

    /** Encrypts and uploads. Returns what the receiver needs to get it back. */
    fun upload(data: ByteArray, type: String, hosts: List<String>): JSONObject {
        val key = ByteArray(32).also { SecureRandom().nextBytes(it) }
        val nonce = ByteArray(12).also { SecureRandom().nextBytes(it) }
        val sealed = cipher(Cipher.ENCRYPT_MODE, key, nonce).doFinal(data)
        val hash = sha256(sealed)
        var problem: Exception? = null
        for (host in hosts) try {
            // Signed with a throwaway key, so the host cannot tie the file to an account
            val pass = EventBuilder(Kind(24242u), "Upload").tags(listOf(
                Tag.custom("t", listOf("upload")), Tag.custom("x", listOf(hash)),
                Tag.custom("expiration", listOf((System.currentTimeMillis() / 1000 + 600).toString()))
            )).finalize(Keys.generate())
            val c = URL("$host/upload").openConnection() as HttpURLConnection
            c.requestMethod = "PUT"
            c.doOutput = true
            c.connectTimeout = 8_000
            c.readTimeout = 30_000
            c.setFixedLengthStreamingMode(sealed.size)
            c.setRequestProperty("Content-Type", "application/octet-stream")
            c.setRequestProperty("X-SHA-256", hash)
            c.setRequestProperty("Authorization", "Nostr " + Base64.encodeToString(pass.asJson().toByteArray(), Base64.NO_WRAP))
            c.outputStream.use { it.write(sealed) }
            if (c.responseCode !in 200..299) error("$host said ${c.responseCode}")
            val url = JSONObject(c.inputStream.use { String(it.readBytes()) }).getString("url")
            return JSONObject().put("url", url).put("key", key.hex()).put("nonce", nonce.hex()).put("hash", hash).put("type", type)
        } catch (e: Exception) { problem = e }
        throw problem ?: IllegalStateException("No photo host")
    }

    fun download(info: JSONObject): ByteArray {
        val url = URL(info.getString("url"))
        require(url.protocol == "https" || BuildConfig.DEBUG) { "Not a safe address" }
        val c = url.openConnection() as HttpURLConnection
        c.connectTimeout = 15_000
        c.readTimeout = 30_000
        if (c.responseCode != 200) error("Photo host said ${c.responseCode}")
        val out = ByteArrayOutputStream()
        c.inputStream.use { stream ->
            val part = ByteArray(64 * 1024)
            while (true) {
                val n = stream.read(part)
                if (n < 0) break
                out.write(part, 0, n)
                check(out.size() <= 20_000_000) { "Photo is too big" }
            }
        }
        val sealed = out.toByteArray()
        val hash = info.optString("hash")
        check(hash.isEmpty() || hash.equals(sha256(sealed), true)) { "Photo was changed on the way" }
        return cipher(Cipher.DECRYPT_MODE, bytes(info.getString("key")), bytes(info.getString("nonce"))).doFinal(sealed)
    }

    private fun bytes(text: String) = if (text.length % 2 == 0 && text.all { it in "0123456789abcdefABCDEF" }) text.unhex() else Base64.decode(text, Base64.DEFAULT)
    private fun cipher(mode: Int, key: ByteArray, nonce: ByteArray) =
        Cipher.getInstance("AES/GCM/NoPadding").apply { init(mode, SecretKeySpec(key, "AES"), GCMParameterSpec(128, nonce)) }
}
