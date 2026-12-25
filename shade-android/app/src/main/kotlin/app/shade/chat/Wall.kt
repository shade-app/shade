/* Shade. GPL-3.0-or-later. See LICENSE. */
package app.shade.chat

import android.graphics.Bitmap
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt

private val BUBBLES = intArrayOf(0x7430BD, 0xC4213F, 0x1746D1, 0x0B6B45, 0xA81C66, 0x0A5C6B, 0x5E5E5E, 0x8F3A12)
private val FLAT = DoubleArray(256) { val v = it / 255.0; if (v <= 0.04045) v / 12.92 else ((v + 0.055) / 1.055).pow(2.4) }
private fun back(v: Double): Int { val c = v.coerceIn(0.0, 1.0); return ((if (c <= 0.0031308) c * 12.92 else 1.055 * c.pow(1 / 2.4) - 0.055) * 255).roundToInt() }
private fun light(p: Int) = 0.2126 * FLAT[p shr 16 and 255] + 0.7152 * FLAT[p shr 8 and 255] + 0.0722 * FLAT[p and 255]

/**
 * Makes a photo into a chat background: small, soft, and dark enough to read on. Also says which bubbles suit it.
 * The Mac does the same (wall.rs).
 */
fun wallFrom(photo: Bitmap): Pair<Bitmap, Int> {
    val k = 540f / max(photo.width, photo.height)
    val w = max(1, (photo.width * k).roundToInt())
    val h = max(1, (photo.height * k).roundToInt())
    val small = Bitmap.createScaledBitmap(photo, w, h, true).let { if (it.config == Bitmap.Config.ARGB_8888) it else it.copy(Bitmap.Config.ARGB_8888, false) }
    var dots = IntArray(w * h).also { small.getPixels(it, 0, w, 0, 0, w, h) }
    // Three plain averages in a row look just like a real blur. Each pass also turns the picture on its side
    for (r in intArrayOf(5, 6, 6)) dots = smear(smear(dots, w, h, r), h, w, r)

    val lights = DoubleArray(dots.size) { light(dots[it]) }.apply { sort() }
    val bright = lights[(lights.size - 1) * 97 / 100]
    // Every dot votes for the bubbles closest to it, louder the stronger its colour, so grey walls do
    // not drown out a red coat
    val votes = DoubleArray(8)
    for (p in dots) {
        val r = p shr 16 and 255; val g = p shr 8 and 255; val b = p and 255
        votes[closest(r, g, b)] += (max(r, max(g, b)) - min(r, min(g, b))) / 255.0
    }
    val set = if (votes.sum() < 0.06 * dots.size) 6 else votes.indices.maxBy { votes[it] }
    val f = min(1.0, 0.035 / max(bright, 0.0001))
    for (i in dots.indices) {
        val p = dots[i]
        // Whatever still shines is held at the limit
        val m = f * min(1.0, 0.05 / max(light(p) * f, 0.0001))
        dots[i] = (255 shl 24) or (back(FLAT[p shr 16 and 255] * m) shl 16) or (back(FLAT[p shr 8 and 255] * m) shl 8) or back(FLAT[p and 255] * m)
    }
    return Bitmap.createBitmap(dots, w, h, Bitmap.Config.ARGB_8888) to set
}

/** Averages along each row, and gives the picture back on its side. */
private fun smear(from: IntArray, w: Int, h: Int, r: Int): IntArray {
    val to = IntArray(from.size)
    val n = 2 * r + 1
    for (y in 0 until h) {
        fun at(x: Int) = from[y * w + x.coerceIn(0, w - 1)]
        var a = 0; var b = 0; var c = 0
        for (x in -r..r) { val p = at(x); a += p shr 16 and 255; b += p shr 8 and 255; c += p and 255 }
        for (x in 0 until w) {
            to[x * h + y] = ((a + r) / n shl 16) or ((b + r) / n shl 8) or ((c + r) / n)
            val p = at(x - r); val q = at(x + r + 1)
            a += (q shr 16 and 255) - (p shr 16 and 255); b += (q shr 8 and 255) - (p shr 8 and 255); c += (q and 255) - (p and 255)
        }
    }
    return to
}

private val HUES = DoubleArray(8) { BUBBLES[it].let { b -> hue(b shr 16 and 255, b shr 8 and 255, b and 255) } }
private fun hue(r: Int, g: Int, b: Int): Double {
    val most = max(r, max(g, b)); val d = (most - min(r, min(g, b))).toDouble()
    if (d <= 0) return 0.0
    return 60 * when (most) { r -> ((g - b) / d + 6) % 6; g -> (b - r) / d + 2; else -> (r - g) / d + 4 }
}
private fun closest(r: Int, g: Int, b: Int): Int {
    val h = hue(r, g, b)
    var best = 0; var near = 999.0
    for (k in 0 until 8) if (k != 6) { val d = abs(HUES[k] - h).let { min(it, 360 - it) }; if (d < near) { near = d; best = k } }
    return best
}
