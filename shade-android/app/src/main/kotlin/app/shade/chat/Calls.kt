/* Shade. GPL-3.0-or-later. See LICENSE. */
package app.shade.chat

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import android.media.MediaRecorder
import android.media.RingtoneManager
import android.media.ToneGenerator
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject
import org.webrtc.DataChannel
import org.webrtc.IceCandidate
import org.webrtc.MediaConstraints
import org.webrtc.MediaStream
import org.webrtc.PeerConnection
import org.webrtc.PeerConnectionFactory
import org.webrtc.SdpObserver
import org.webrtc.SessionDescription
import org.webrtc.audio.JavaAudioDeviceModule
import java.net.HttpURLConnection
import java.net.URL
import java.util.UUID

/**
 * Voice calls between two friends. The request travels like a message (proposed NIP-AC: a signed event in an envelope
 * relays don't keep). The sound is end-to-end encrypted and always goes through our own relay, so neither side learns
 * the other's internet address.
 */
@OptIn(ExperimentalCoroutinesApi::class)
object Calls {
    /** Where to get a login for the relay that carries calls. Calls stay hidden while this is empty. */
    private const val LOGIN = "https://joinshade.app/api/calls"

    const val OFFER = 25050
    const val ANSWER = 25051
    const val PATH = 25052
    const val HANGUP = 25053
    const val REJECT = 25054
    const val AGAIN = 25055

    private const val RING_FOR = 45_000L
    private const val FRESH = 60 // Seconds. An older request is about a call that is long over

    class Call(val id: String, val who: String, val mine: Boolean, val offer: String = "") {
        /** calling, ringing, linking, on, lost, over */
        @Volatile var state = if (mine) "calling" else "ringing"
        @Volatile var since = 0L // When the talking started
        @Volatile var muted = false
        @Volatile var speaker = false
        @Volatile var why = ""
        internal val born = SystemClock.elapsedRealtime()
        internal val paths = ArrayList<IceCandidate>() // Theirs, from before our side is ready for them
        internal var link: Link? = null
        internal var clock: Job? = null
    }

    @Volatile var now: Call? = null
        private set
    /** Tells the activity that a call began, changed or ended. */
    @Volatile var watcher: (() -> Unit)? = null

    private lateinit var app: Context
    // One thing at a time, or answering and hanging up could cross
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default.limitedParallelism(1) + CoroutineExceptionHandler { _, e -> log("Call: $e") })
    private fun log(text: String) { if (BuildConfig.DEBUG) Log.i("Shade", text) }

    fun init(context: Context) { app = context }
    fun ready() = LOGIN.isNotEmpty() || Engine.testTurn() != null

    /** What the screen shows, or null. */
    fun shown(): JSONObject? = now?.let { c ->
        JSONObject().put("id", c.id).put("who", c.who).put("state", c.state).put("muted", c.muted).put("speaker", c.speaker).put("why", c.why)
            .put("secs", if (c.since == 0L) 0 else (SystemClock.elapsedRealtime() - c.since) / 1000)
    }
    private fun show() {
        Engine.tell("call") { put("call", shown() ?: JSONObject.NULL) }
        watcher?.invoke()
    }
    private fun go(c: Call, state: String) { c.state = state; show(); CallService.refresh(app); Sound.update(app, c) }

    /* ---------- What people do ---------- */

    fun call(who: String) = scope.launch {
        if (now != null || !Engine.mayCall(who)) return@launch
        val c = Call(UUID.randomUUID().toString(), who, true)
        now = c
        CallService.start(app)
        go(c, "calling")
        try {
            val login = login()
            if (now !== c || c.state != "calling") return@launch // Hung up already
            val link = Link(app, c, login)
            c.link = link
            val offer = link.offer()
            if (now !== c || c.state != "calling") return@launch
            Engine.signal(who, OFFER, c.id, offer, "call-type" to "voice")
        } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Call: ${e.message}"); end(c, "Couldn’t connect"); return@launch }
        c.clock = scope.launch { delay(RING_FOR); if (c.state == "calling") { Engine.signal(who, HANGUP, c.id); end(c, "No answer") } }
    }

    fun accept(id: String) = scope.launch {
        val c = now?.takeIf { it.id == id && it.state == "ringing" } ?: return@launch
        Alerts.hushCall(app)
        CallService.start(app)
        go(c, "linking")
        patience(c)
        try {
            val login = login()
            if (now !== c || c.state != "linking") return@launch
            val link = Link(app, c, login)
            c.link = link
            val answer = link.answer(c.offer)
            if (now !== c || c.state != "linking") return@launch
            c.paths.forEach { link.add(it) }
            c.paths.clear()
            Engine.signal(c.who, ANSWER, c.id, answer)
            Engine.signal(Engine.me, ANSWER, c.id, answer) // My other devices stop ringing
        } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Answer: ${e.message}"); Engine.signal(c.who, HANGUP, c.id); end(c, "Couldn’t connect") }
    }

    /** Declines, cancels or hangs up, whichever fits. */
    fun stop(id: String) = scope.launch {
        val c = now?.takeIf { it.id == id && it.state != "over" } ?: return@launch
        if (c.state == "ringing") {
            Engine.signal(c.who, REJECT, c.id)
            Engine.signal(Engine.me, REJECT, c.id)
            end(c, "Declined", "declined")
        } else {
            Engine.signal(c.who, HANGUP, c.id)
            end(c, "Call ended")
        }
    }

    fun mute(on: Boolean) = scope.launch { val c = now ?: return@launch; c.muted = on; c.link?.mute(on); show() }
    fun speaker(on: Boolean) = scope.launch { val c = now ?: return@launch; c.speaker = on; Sound.update(app, c); show() }

    /** Signing out: nothing may be left behind. */
    fun drop() = scope.launch { now?.let { c -> close(c); now = null; show() } }

    /* ---------- What the other side does ---------- */

    fun heard(author: String, kind: Int, id: String, at: Long, content: String, voice: Boolean) = scope.launch {
        if (id.length !in 8..64 || content.length > 60_000) return@launch
        val age = System.currentTimeMillis() / 1000 - at
        if (age > FRESH || age < -FRESH) return@launch
        val c = now
        if (author == Engine.me) {
            // Answered or declined on another device of mine
            if (c != null && c.id == id && c.state == "ringing" && (kind == ANSWER || kind == REJECT)) end(c, if (kind == ANSWER) "Answered on another device" else "Declined", null)
            return@launch
        }
        if (kind == OFFER) { asked(author, id, content, voice, c); return@launch }
        if (c == null || c.id != id || c.who != author || c.state == "over") return@launch
        when (kind) {
            ANSWER -> {
                val link = c.link ?: return@launch
                if (!c.mine && c.state != "on" && c.state != "lost") return@launch
                if (c.state == "calling") { c.clock?.cancel(); go(c, "linking"); patience(c) }
                runCatching { link.settle(content) }.onFailure { log("Their answer: ${it.message}") }
                c.paths.forEach { link.add(it) }
                c.paths.clear()
            }
            PATH -> {
                val o = runCatching { JSONObject(content) }.getOrNull() ?: return@launch
                val path = IceCandidate(o.optString("sdpMid"), o.optInt("sdpMLineIndex"), o.optString("candidate"))
                if (c.link?.settled == true) c.link?.add(path) else if (c.paths.size < 50) c.paths.add(path)
            }
            HANGUP -> end(c, if (c.state == "ringing") "Missed call" else "Call ended")
            REJECT -> if (c.state == "calling") end(c, if (content == "busy") "Busy" else "Declined", if (content == "busy") "none" else "refused")
            AGAIN -> runCatching { c.link?.answer(content) }.getOrNull()?.let { Engine.signal(c.who, ANSWER, c.id, it) }
        }
    }

    private suspend fun asked(author: String, id: String, offer: String, voice: Boolean, was: Call?) {
        if (!ready() || !Engine.mayRing(author)) return // Strangers never find out whether anybody is there
        if (Engine.knowsCall(id)) return
        if (was != null && was.id == id) return
        val c = Call(id, author, false, offer)
        if (was != null && was.who == author && was.state == "calling") {
            // Both called at the same moment. Both phones pick the same one of the two calls.
            if (author > Engine.me) return
            close(was)
            now = c
            accept(id)
            return
        }
        if (was != null && was.state != "over" || Sound.busy(app) || !voice) { Engine.signal(author, REJECT, id, "busy"); if (voice) Engine.callNote(author, id, "missed", 0); return }
        now = c
        go(c, "ringing")
        Alerts.ring(app, c)
        c.clock = scope.launch { delay(RING_FOR + 5000); if (c.state == "ringing") end(c, "Missed call") }
    }

    /* ---------- Inside ---------- */

    // Gives up when the sound can't find its way
    private fun patience(c: Call) {
        c.clock?.cancel()
        c.clock = scope.launch { delay(25_000); if (c.state == "linking" || c.state == "lost") { Engine.signal(c.who, HANGUP, c.id); end(c, if (c.since > 0) "Connection lost" else "Couldn’t connect") } }
    }

    internal fun changed(c: Call, state: PeerConnection.PeerConnectionState) = scope.launch {
        if (now !== c) return@launch
        when (state) {
            PeerConnection.PeerConnectionState.CONNECTED -> if (c.state == "linking" || c.state == "lost") {
                c.clock?.cancel()
                if (c.since == 0L) c.since = SystemClock.elapsedRealtime()
                go(c, "on")
                c.link?.listen()
            }
            PeerConnection.PeerConnectionState.DISCONNECTED, PeerConnection.PeerConnectionState.FAILED -> if (c.state == "on") {
                go(c, "lost")
                patience(c)
                // A change of network. The one who called finds the new way
                if (c.mine) scope.launch { while (isActive && now === c && c.state == "lost") { runCatching { c.link?.offer(true) }.getOrNull()?.let { Engine.signal(c.who, AGAIN, c.id, it) }; delay(6000) } }
            }
            else -> {}
        }
    }
    internal fun found(c: Call, path: IceCandidate) = scope.launch {
        if (now === c) Engine.signal(c.who, PATH, c.id, JSONObject().put("candidate", path.sdp).put("sdpMid", path.sdpMid).put("sdpMLineIndex", path.sdpMLineIndex).toString())
    }

    private fun close(c: Call) {
        c.clock?.cancel()
        c.link?.close()
        c.link = null
        c.state = "over"
        Alerts.hushCall(app)
        Sound.stop(app)
        CallService.stop(app)
    }

    /** [note] is what stays in the chat: "" works it out, null leaves nothing. */
    private fun end(c: Call, why: String, note: String? = "") {
        if (now !== c || c.state == "over") return
        val was = c.state
        val secs = if (c.since == 0L) 0 else (SystemClock.elapsedRealtime() - c.since) / 1000
        close(c)
        c.why = why
        val kept = if (note == "") when { c.since > 0 -> "done"; was == "ringing" -> "missed"; c.mine -> "none"; else -> "failed" } else note
        if (kept != null) {
            Engine.callNote(c.who, c.id, kept, secs)
            // Their phone may have been off. This waits for them like any message
            if (c.mine && kept == "none" && (was == "calling") && SystemClock.elapsedRealtime() - c.born > 3000) Engine.leaveCall(c.who, c.id)
        }
        show()
        scope.launch { delay(1600); if (now === c) { now = null; show() } }
    }

    class Login(val urls: List<String>, val user: String, val pass: String)
    private suspend fun login(): Login = withContext(Dispatchers.IO) {
        Engine.testTurn()?.let { return@withContext Login(listOf(it[0]), it[1], it[2]) }
        val c = URL(Engine.testLogin() ?: LOGIN).openConnection() as HttpURLConnection
        c.connectTimeout = 8000
        c.readTimeout = 8000
        try {
            check(c.responseCode == 200) { "Relay login said ${c.responseCode}" }
            val o = JSONObject(c.inputStream.use { it.readNBytes(10_000) }.toString(Charsets.UTF_8))
            val urls = o.getJSONArray("urls")
            Login(List(urls.length()) { urls.getString(it) }, o.getString("username"), o.getString("credential"))
        } finally { c.disconnect() }
    }
    private fun java.io.InputStream.readNBytes(most: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        val part = ByteArray(2048)
        while (out.size() < most) { val n = read(part); if (n < 0) break; out.write(part, 0, n) }
        return out.toByteArray()
    }

    /** The line to the other side: one encrypted stream of sound each way. */
    class Link(context: Context, private val call: Call, login: Login) : PeerConnection.Observer {
        private val module = JavaAudioDeviceModule.builder(context)
            .setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .createAudioDeviceModule()
        private val factory: PeerConnectionFactory
        private val pc: PeerConnection
        private val source: org.webrtc.AudioSource
        private val voice: org.webrtc.AudioTrack
        private var way = CompletableDeferred<Unit>() // Done once the relay has given us a place
        @Volatile private var told = false
        @Volatile private var closed = false
        @Volatile var settled = false
            private set
        private var ear: Job? = null
        // Ends with the line. Whoever is still waiting for it must never touch it again: that would crash
        private val life = SupervisorJob()

        init {
            if (!started) { started = true; PeerConnectionFactory.initialize(PeerConnectionFactory.InitializationOptions.builder(context).createInitializationOptions()) }
            val options = PeerConnectionFactory.Options()
            if (Engine.testTurn() != null || Engine.testLogin() != null) { options.networkIgnoreMask = 0; options.disableNetworkMonitor = true } // The test relay is on this very device
            factory = PeerConnectionFactory.builder().setOptions(options).setAudioDeviceModule(module).createPeerConnectionFactory()
            val server = PeerConnection.IceServer.builder(login.urls).setUsername(login.user).setPassword(login.pass).createIceServer()
            pc = factory.createPeerConnection(PeerConnection.RTCConfiguration(listOf(server)).apply {
                iceTransportsType = PeerConnection.IceTransportsType.RELAY // Never directly: that would show our address
                sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
                bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
                continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_CONTINUALLY
            }, this) ?: error("No connection")
            source = factory.createAudioSource(MediaConstraints())
            voice = factory.createAudioTrack("voice", source)
            voice.setEnabled(!call.muted)
            pc.addTrack(voice, listOf("shade"))
        }

        suspend fun offer(again: Boolean = false): String = withContext(life) {
            if (again) { pc.restartIce(); way = CompletableDeferred(); told = false }
            local(describe { pc.createOffer(it, MediaConstraints()) })
            ready()
        }
        suspend fun answer(theirs: String): String = withContext(life) {
            remote(SessionDescription(SessionDescription.Type.OFFER, theirs))
            if (pc.signalingState() != PeerConnection.SignalingState.HAVE_REMOTE_OFFER) error("Not an offer")
            local(describe { pc.createAnswer(it, MediaConstraints()) })
            ready()
        }
        suspend fun settle(theirs: String) = withContext(life) { remote(SessionDescription(SessionDescription.Type.ANSWER, theirs)) }
        fun add(path: IceCandidate) { if (!closed) pc.addIceCandidate(path) }
        fun mute(on: Boolean) { if (!closed) voice.setEnabled(!on) }

        // Sending the way to reach us along with the description saves a few messages and a second of silence
        private suspend fun ready(): String {
            withTimeoutOrNull(5000) { way.await(); delay(120) }
            if (!way.isCompleted && !settled) error("The call relay doesn’t answer")
            told = true
            return pc.localDescription.description
        }

        /** How loud they are, ten times a second, for the ring around their picture. */
        fun listen() {
            ear?.cancel()
            ear = scope.launch {
                while (isActive && !closed) {
                    if (Engine.screen != null) pc.getStats { report ->
                        val level = report.statsMap.values.firstOrNull { it.type == "inbound-rtp" && it.members["kind"] == "audio" }?.members?.get("audioLevel") as? Double
                        if (level != null) Engine.tell("loud") { put("v", level) }
                    }
                    delay(100)
                }
            }
        }

        fun close() {
            if (closed) return
            closed = true
            life.cancel()
            ear?.cancel()
            pc.dispose() // Also lets go of the track's sender
            voice.dispose()
            source.dispose()
            factory.dispose()
            module.release()
        }

        private suspend fun describe(ask: (SdpObserver) -> Unit): SessionDescription { val d = CompletableDeferred<SessionDescription?>(); ask(Waiter(d)); return d.await()!! }
        private suspend fun local(s: SessionDescription) { val d = CompletableDeferred<SessionDescription?>(); pc.setLocalDescription(Waiter(d), s); d.await() }
        private suspend fun remote(s: SessionDescription) { val d = CompletableDeferred<SessionDescription?>(); pc.setRemoteDescription(Waiter(d), s); d.await(); settled = true }
        private class Waiter(private val d: CompletableDeferred<SessionDescription?>) : SdpObserver {
            override fun onCreateSuccess(s: SessionDescription) { d.complete(s) }
            override fun onSetSuccess() { d.complete(null) }
            override fun onCreateFailure(e: String?) { d.completeExceptionally(IllegalStateException(e)) }
            override fun onSetFailure(e: String?) { d.completeExceptionally(IllegalStateException(e)) }
        }

        override fun onIceCandidate(path: IceCandidate) {
            if (!path.sdp.contains(" typ relay")) return // Only ever our place at the relay
            if (told) found(call, path) else way.complete(Unit)
        }
        override fun onConnectionChange(state: PeerConnection.PeerConnectionState) { log("Line: $state"); if (!closed) changed(call, state) }
        override fun onSignalingChange(s: PeerConnection.SignalingState) = Unit
        override fun onIceConnectionChange(s: PeerConnection.IceConnectionState) = Unit
        override fun onIceConnectionReceivingChange(on: Boolean) = Unit
        override fun onIceGatheringChange(s: PeerConnection.IceGatheringState) = Unit
        override fun onIceCandidatesRemoved(gone: Array<IceCandidate>) = Unit
        override fun onAddStream(s: MediaStream) = Unit
        override fun onRemoveStream(s: MediaStream) = Unit
        override fun onDataChannel(c: DataChannel) = Unit
        override fun onRenegotiationNeeded() = Unit
    }
    private var started = false

    /** Everything about how a call sounds and where the sound comes out. */
    object Sound {
        private val main = Handler(Looper.getMainLooper())
        private var on = false
        private var bell: MediaPlayer? = null
        private var tone: ToneGenerator? = null
        private var dark: PowerManager.WakeLock? = null
        private var focus: AudioFocusRequest? = null
        private var current: Call? = null
        private var plugged: AudioDeviceCallback? = null

        /** Somebody is already on an ordinary phone call. */
        fun busy(app: Context) = app.getSystemService(AudioManager::class.java).mode.let { it == AudioManager.MODE_IN_CALL || it == AudioManager.MODE_IN_COMMUNICATION }

        @Synchronized
        fun update(app: Context, c: Call) {
            val audio = app.getSystemService(AudioManager::class.java)
            if (c.state == "ringing") { ring(app, audio); return }
            quiet(app)
            if (c.state == "over") return
            current = c
            if (!on) {
                on = true
                val f = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE)
                    .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()).build()
                focus = f
                audio.requestAudioFocus(f)
                audio.mode = AudioManager.MODE_IN_COMMUNICATION
                val back = object : AudioDeviceCallback() {
                    override fun onAudioDevicesAdded(d: Array<AudioDeviceInfo>) { current?.let { update(app, it) } }
                    override fun onAudioDevicesRemoved(d: Array<AudioDeviceInfo>) { current?.let { update(app, it) } }
                }
                plugged = back
                audio.registerAudioDeviceCallback(back, main)
            }
            val ear = route(audio, c.speaker)
            if (c.state == "calling") { if (tone == null) tone = runCatching { ToneGenerator(AudioManager.STREAM_VOICE_CALL, 50).apply { startTone(ToneGenerator.TONE_SUP_RINGTONE) } }.getOrNull() }
            else { tone?.release(); tone = null }
            // Held to the ear, the screen turns off
            val power = app.getSystemService(PowerManager::class.java)
            if (ear && dark == null && power.isWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK)) {
                dark = power.newWakeLock(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, "shade:call").apply { setReferenceCounted(false); @SuppressLint("WakelockTimeout") acquire() }
            } else if (!ear) { dark?.release(); dark = null }
        }

        /** Speaker if asked for, else a headset, else the earpiece. Says whether it is the earpiece. */
        private fun route(audio: AudioManager, speaker: Boolean): Boolean {
            if (Build.VERSION.SDK_INT >= 31) {
                val order = if (speaker) listOf(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER) else listOf(AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_HEARING_AID, AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_BUILTIN_EARPIECE)
                val to = audio.availableCommunicationDevices.filter { it.type in order }.minByOrNull { order.indexOf(it.type) }
                if (to != null && audio.communicationDevice?.id != to.id) runCatching { audio.setCommunicationDevice(to) }
                return to?.type == AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
            }
            @Suppress("DEPRECATION")
            run {
                val out = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).map { it.type }
                val blue = !speaker && AudioDeviceInfo.TYPE_BLUETOOTH_SCO in out && audio.isBluetoothScoAvailableOffCall
                if (blue && !audio.isBluetoothScoOn) { audio.startBluetoothSco(); audio.isBluetoothScoOn = true } else if (!blue && audio.isBluetoothScoOn) { audio.isBluetoothScoOn = false; audio.stopBluetoothSco() }
                audio.isSpeakerphoneOn = speaker
                return !speaker && !blue && out.none { it == AudioDeviceInfo.TYPE_WIRED_HEADSET || it == AudioDeviceInfo.TYPE_WIRED_HEADPHONES || it == AudioDeviceInfo.TYPE_USB_HEADSET }
            }
        }

        private fun ring(app: Context, audio: AudioManager) {
            if (bell != null || !Alerts.loud()) return
            val how = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build()
            if (audio.ringerMode == AudioManager.RINGER_MODE_NORMAL) bell = runCatching {
                MediaPlayer().apply { setAudioAttributes(how); setDataSource(app, RingtoneManager.getActualDefaultRingtoneUri(app, RingtoneManager.TYPE_RINGTONE) ?: RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE)); isLooping = true; prepare(); start() }
            }.onFailure { log("Ringtone: ${it.message}") }.getOrNull()
            if (audio.ringerMode != AudioManager.RINGER_MODE_SILENT) { @Suppress("DEPRECATION") app.getSystemService(Vibrator::class.java).vibrate(VibrationEffect.createWaveform(longArrayOf(0, 700, 900), 0), how) }
        }
        @Suppress("DEPRECATION")
        private fun quiet(app: Context) { bell?.release(); bell = null; app.getSystemService(Vibrator::class.java).cancel() }

        @Synchronized
        fun stop(app: Context) {
            quiet(app)
            tone?.release(); tone = null
            dark?.release(); dark = null
            current = null
            if (!on) return
            on = false
            val audio = app.getSystemService(AudioManager::class.java)
            plugged?.let { audio.unregisterAudioDeviceCallback(it) }
            plugged = null
            if (Build.VERSION.SDK_INT >= 31) audio.clearCommunicationDevice()
            else @Suppress("DEPRECATION") { if (audio.isBluetoothScoOn) { audio.isBluetoothScoOn = false; audio.stopBluetoothSco() }; audio.isSpeakerphoneOn = false }
            audio.mode = AudioManager.MODE_NORMAL
            focus?.let { audio.abandonAudioFocusRequest(it) }
            focus = null
        }
    }
}
