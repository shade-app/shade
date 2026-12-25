/* Shade. GPL-3.0-or-later. See LICENSE. */
package app.shade.chat

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaDataSource
import android.media.MediaPlayer
import android.media.MediaRecorder
import android.os.Build
import android.os.SystemClock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File
import kotlin.math.roundToInt
import kotlin.math.sqrt

class Clip(val data: ByteArray, val secs: Int, val wave: List<Int>)

/** Records one voice message. Android can only record to a file, so it is deleted the moment it is read back. */
class Recorder(private val context: Context, private val scope: CoroutineScope, private val level: (Float) -> Unit, private val full: () -> Unit) {
    private val file = File(context.cacheDir, "voice.m4a")
    private var tape: MediaRecorder? = null
    private var meter: Job? = null
    private val levels = ArrayList<Float>()
    private var since = 0L

    init { file.delete() }

    @Synchronized
    fun start() {
        cancel()
        levels.clear()
        @Suppress("DEPRECATION")
        val t = if (Build.VERSION.SDK_INT >= 31) MediaRecorder(context) else MediaRecorder()
        tape = t
        try {
            t.setAudioSource(MediaRecorder.AudioSource.MIC)
            t.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
            t.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
            t.setAudioChannels(1)
            t.setAudioSamplingRate(44_100)
            t.setAudioEncodingBitRate(64_000)
            t.setOutputFile(file.path)
            t.prepare()
            t.start()
        } catch (e: Exception) { cancel(); throw e }
        since = SystemClock.elapsedRealtime()
        meter = scope.launch(Dispatchers.Default) {
            while (isActive) {
                delay(80)
                val v = synchronized(this@Recorder) { if (tape === t) runCatching { sqrt(t.maxAmplitude / 32767f) }.getOrDefault(0f).also { levels.add(it) } else return@launch }
                level(v)
                if (SystemClock.elapsedRealtime() - since > LONGEST) { full(); return@launch }
            }
        }
    }

    /** The finished recording, or null if it was too short to be meant. */
    @Synchronized
    fun stop(): Clip? {
        val t = tape ?: return null
        val took = SystemClock.elapsedRealtime() - since
        val good = runCatching { t.stop() }.isSuccess
        close()
        val data = if (good && took >= 500) file.readBytes() else null
        file.delete()
        if (data == null) return null
        val wave = List(BARS) { i -> // Each bar is the loudest moment it stands for
            val from = i * levels.size / BARS
            val to = maxOf(from + 1, (i + 1) * levels.size / BARS)
            ((levels.subList(minOf(from, levels.size), minOf(to, levels.size)).maxOrNull() ?: 0f) * 100).roundToInt().coerceIn(0, 100)
        }
        return Clip(data, maxOf(1, (took / 1000f).roundToInt()), wave)
    }

    @Synchronized
    fun cancel() {
        val was = tape
        if (was != null) runCatching { was.stop() }
        close()
        file.delete()
    }

    private fun close() { meter?.cancel(); meter = null; tape?.release(); tape = null }

    companion object { const val BARS = 28; const val LONGEST = 5 * 60_000L }
}

/** Plays a voice message straight from memory, so it is never on the phone unencrypted. Main thread only. */
class Player(context: Context, private val scope: CoroutineScope, private val tell: (id: String, on: Boolean, at: Float) -> Unit) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val sound = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setAudioAttributes(sound)
        .setOnAudioFocusChangeListener { if (it < 0) pause() }.build()
    private var deck: MediaPlayer? = null
    private var id = ""
    private var clock: Job? = null

    /** Starts, pauses or carries on. */
    fun toggle(message: String, data: () -> ByteArray?) {
        val d = deck
        if (d != null && id == message) { if (d.isPlaying) pause() else go(d); return }
        stop()
        val bytes = data() ?: return
        val fresh = MediaPlayer()
        deck = fresh
        id = message
        fresh.setAudioAttributes(sound)
        fresh.setDataSource(object : MediaDataSource() {
            override fun getSize() = bytes.size.toLong()
            override fun readAt(at: Long, into: ByteArray, offset: Int, size: Int): Int {
                if (at >= bytes.size) return -1
                val n = minOf(size.toLong(), bytes.size - at).toInt()
                bytes.copyInto(into, offset, at.toInt(), at.toInt() + n)
                return n
            }
            override fun close() = Unit
        })
        fresh.setOnPreparedListener { if (deck === it) go(it) }
        fresh.setOnCompletionListener { if (deck === it) stop() }
        fresh.setOnErrorListener { it, _, _ -> if (deck === it) stop(); true }
        fresh.prepareAsync()
    }

    private fun go(d: MediaPlayer) {
        if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return
        d.start()
        clock?.cancel()
        clock = scope.launch(Dispatchers.Main) {
            while (isActive && deck === d && d.isPlaying) { tell(id, true, d.currentPosition / d.duration.coerceAtLeast(1).toFloat()); delay(60) }
        }
    }

    private fun pause() {
        val d = deck ?: return
        clock?.cancel()
        if (d.isPlaying) d.pause()
        audio.abandonAudioFocusRequest(focus)
        tell(id, false, d.currentPosition / d.duration.coerceAtLeast(1).toFloat())
    }

    fun stop() {
        clock?.cancel()
        val d = deck ?: return
        deck = null
        d.release()
        audio.abandonAudioFocusRequest(focus)
        tell(id, false, 0f)
    }
}
