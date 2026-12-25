/* Shade. GPL-3.0-or-later. See LICENSE. */
package app.shade.chat

import java.io.ByteArrayOutputStream

class Gif(val data: ByteArray, val width: Int, val height: Int)

/** Copies a moving GIF without anything that isn't part of the picture, such as comments. Null if it stands still or is broken. */
fun cleanGif(b: ByteArray): Gif? = try {
    val out = ByteArrayOutputStream(b.size)
    fun at(i: Int) = b[i].toInt() and 255
    fun table(flags: Int) = if (flags and 0x80 != 0) 3 * (2 shl (flags and 7)) else 0
    // The end of a run of small blocks, each with its length in front
    fun past(from: Int): Int { var i = from; while (at(i) != 0) i += at(i) + 1; return i + 1 }
    val (w, h) = (at(6) or (at(7) shl 8)) to (at(8) or (at(9) shl 8))
    check(String(b, 0, 3, Charsets.ISO_8859_1) == "GIF" && w in 1..4096 && h in 1..4096)
    var i = 13 + table(at(10))
    out.write(b, 0, i)
    var frames = 0
    while (i < b.size && at(i) != 0x3B) {
        val start = i
        if (at(i) == 0x2C) { i = past(i + 11 + table(at(i + 9))); frames++; out.write(b, start, i - start); continue }
        check(at(i) == 0x21)
        val kind = at(i + 1)
        i = past(i + 2)
        // How long a frame stays, and how often to play it again
        val loops = kind == 0xFF && at(start + 2) == 11 && String(b, start + 3, 11, Charsets.ISO_8859_1) in listOf("NETSCAPE2.0", "ANIMEXTS1.0")
        if (kind == 0xF9 || loops) out.write(b, start, i - start)
    }
    out.write(0x3B)
    if (frames > 1) Gif(out.toByteArray(), w, h) else null
} catch (_: RuntimeException) { null }
