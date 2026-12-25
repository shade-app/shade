/*
 * New versions of Shade. The notice comes over Nostr, signed with a key that is only used for this.
 * GPL-3.0-or-later. See LICENSE.
 */
package app.shade.chat

import android.content.Context
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

object News {
    /** Whoever holds the secret half can tell everybody about a new version. Android still only installs what Shade's own certificate signed. */
    const val KEY = "3ce976279d1283d96833711416f9b25b7b23cb574ffb9ebd5a20e1c054beb357"
    const val KIND = 30078
    const val NAME = "shade/releases"
    private const val HOME = "https://github.com/shade-app/shade/releases/download/"
    private const val LIMIT = 200_000_000L

    /** Whether version a comes after version b. Anything that is not a version never does. */
    fun newer(a: String, b: String): Boolean {
        fun parts(v: String) = v.takeIf { Regex("\\d{1,5}(\\.\\d{1,5}){1,3}").matches(it) }?.split(".")?.map { it.toInt() }
        val (x, y) = (parts(a) ?: return false) to (parts(b) ?: return false)
        for (i in 0 until maxOf(x.size, y.size)) { val d = x.getOrElse(i) { 0 } - y.getOrElse(i) { 0 }; if (d != 0) return d > 0 }
        return false
    }

    private fun file(context: Context) = File(context.cacheDir, "update/Shade.apk")
    fun tidy(context: Context) { file(context).delete() }

    /** Brings the new version to this phone and makes sure it is the very file the notice speaks of. */
    fun download(context: Context, about: JSONObject, home: String?, progress: (Int) -> Unit): File {
        val from = about.getString("file")
        val hash = about.getString("sha256")
        require(from.startsWith(home ?: HOME) && ".." !in from && hash.length == 64) { "Not a place Shade comes from" }
        val to = file(context).apply { parentFile?.mkdirs() }
        val digest = MessageDigest.getInstance("SHA-256")
        val web = (URL(from).openConnection() as HttpURLConnection).apply { connectTimeout = 15_000; readTimeout = 30_000; setRequestProperty("User-Agent", "Shade") }
        try {
            check(web.responseCode == 200) { "Got ${web.responseCode}" }
            val size = web.contentLengthLong
            var done = 0L
            var said = -1
            web.inputStream.use { i -> to.outputStream().use { o ->
                val block = ByteArray(65_536)
                while (true) {
                    val n = i.read(block)
                    if (n < 0) break
                    done += n
                    check(done <= LIMIT) { "Too big" }
                    digest.update(block, 0, n)
                    o.write(block, 0, n)
                    val now = if (size > 0) (done * 100 / size).toInt().coerceAtMost(100) else 0
                    if (now != said) { said = now; progress(now) }
                }
            } }
            check(digest.digest().joinToString("") { "%02x".format(it) } == hash.lowercase()) { "Not the right file" }
            return to
        } catch (e: Exception) { to.delete(); throw e } finally { web.disconnect() }
    }
}
