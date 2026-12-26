package app.shade.chat

import android.Manifest
import android.annotation.SuppressLint
import android.app.KeyguardManager
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PersistableBundle
import android.os.SystemClock
import android.provider.Settings
import android.util.Base64
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.ViewTreeObserver
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.webkit.JavascriptInterface
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.core.view.inputmethod.InputConnectionCompat
import androidx.credentials.CreatePasswordRequest
import androidx.credentials.CredentialManager
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.lifecycle.lifecycleScope
import androidx.webkit.WebViewAssetLoader
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.EncodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import com.google.zxing.qrcode.QRCodeWriter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayInputStream
import kotlin.math.abs
import kotlin.math.sqrt

/** Hosts the Shade design full screen. The interface is in assets/www, the messaging in [Engine]. */
class MainActivity : ComponentActivity() {
    private lateinit var web: WebView
    private var ready = false
    private var keyboardShare = 0f
    private var fileCallback: ValueCallback<Array<Uri>>? = null

    private val pickPhoto = registerForActivityResult(PickVisualMedia()) { uri ->
        fileCallback?.onReceiveValue(if (uri == null) null else arrayOf(uri))
        fileCallback = null
    }

    private var photoRoom = ""
    private var photoFlag = ""
    private val pickPhotos = registerForActivityResult(PickMultipleVisualMedia(10)) { uris ->
        if (photoRoom.isNotEmpty()) uris.forEach { Engine.sendPhoto(photoRoom, it, photoFlag) }
    }
    private val pickWall = registerForActivityResult(PickVisualMedia()) { uri ->
        val room = photoRoom
        if (uri != null && room.isNotEmpty()) kotlin.concurrent.thread {
            val name = runCatching { Engine.photos.addWall(uri) }.getOrNull()
            val answer = if (name == null) JSONObject().put("t", "toast").put("text", "Couldn’t open that photo") else JSONObject().put("t", "wall").put("room", room).put("photo", name)
            runOnUiThread { push(answer) }
        }
    }
    // A new version waiting for the person to allow installs, and then for Android's own installer
    private var fresh: java.io.File? = null
    private val askInstall = registerForActivityResult(StartActivityForResult()) { if (packageManager.canRequestPackageInstalls()) install() }
    private fun install() {
        val uri = FileProvider.getUriForFile(this, "$packageName.files", fresh ?: return)
        val open = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        errand = true
        runCatching { startActivity(open) }.onFailure { errand = false }
    }
    private val askMic = registerForActivityResult(RequestPermission()) { ok -> val next = afterMic; afterMic = null; if (ok) next?.invoke() else if (next != null) push(JSONObject().put("t", "toast").put("text", "Shade needs the microphone for calls")) }
    private var afterMic: (() -> Unit)? = null
    private fun withMic(next: () -> Unit) = runOnUiThread {
        recorder.cancel()
        player.stop()
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) next()
        else { afterMic = next; errand = true; askMic.launch(Manifest.permission.RECORD_AUDIO) }
    }

    // A call shows over the lock screen, and only the call: never a chat behind it
    private var owes = false // The app's own lock, put off until the call is over
    private var talking = false
    private fun callChanged() = runOnUiThread {
        val live = Calls.now != null
        if (live == talking) return@runOnUiThread
        talking = live
        volumeControlStream = if (live) AudioManager.STREAM_VOICE_CALL else AudioManager.USE_DEFAULT_STREAM_TYPE
        awake(live)
        val shut = getSystemService(KeyguardManager::class.java).isKeyguardLocked
        if (live) { overLock(true); if (shut) onlyCall(); return@runOnUiThread }
        // Straight back to the lock screen. Leaving comes first: doing both at once makes Android wait five seconds
        if (shut && Engine.screen != null) { web.visibility = View.INVISIBLE; moveTaskToBack(true) } else overLock(false)
        if (owes) { owes = false; leftAt = 0L; if (!shut && Engine.screen != null) lockUp() }
    }
    private fun overLock(on: Boolean) {
        if (Build.VERSION.SDK_INT >= 27) { setShowWhenLocked(on); setTurnScreenOn(on) }
        else @Suppress("DEPRECATION") { val f = WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON; if (on) window.addFlags(f) else window.clearFlags(f) }
    }
    private fun onlyCall() {
        web.visibility = View.INVISIBLE
        if (!page) { web.visibility = View.VISIBLE; return } // A page that is still loading starts with the call
        push(JSONObject().put("t", "call").put("call", Calls.shown() ?: JSONObject.NULL))
        web.postVisualStateCallback(1, object : WebView.VisualStateCallback() { override fun onComplete(id: Long) { if (Calls.now != null) web.visibility = View.VISIBLE } })
    }
    private lateinit var recorder: Recorder
    private lateinit var player: Player

    // Away on an errand, such as picking a photo, is not the same as leaving
    private var errand = false
    private val signer = registerForActivityResult(StartActivityForResult()) { SignerScreen.answer(it) }
    private val askAlerts = registerForActivityResult(RequestPermission()) { LinkService.start(this) }
    private var camera: PermissionRequest? = null
    private val askCamera = registerForActivityResult(RequestPermission()) { ok ->
        camera?.let { if (ok) it.grant(arrayOf(PermissionRequest.RESOURCE_VIDEO_CAPTURE)) else it.deny() }
        camera = null
    }

    // The lock: after half a minute away, the phone's own fingerprint, face or PIN screen comes first
    private var leftAt = 0L
    private var locked = false
    private val unlock = registerForActivityResult(StartActivityForResult()) { result ->
        if (result.resultCode == RESULT_OK) { locked = false; web.visibility = View.VISIBLE } else moveTaskToBack(true)
    }

    // Hidden chats: the phone's own fingerprint, face or PIN screen decides
    private var proof: CompletableDeferred<Boolean>? = null
    private val askProof = registerForActivityResult(StartActivityForResult()) { proof?.complete(it.resultCode == RESULT_OK); proof = null }
    private suspend fun prove(): Boolean {
        val ask = @Suppress("DEPRECATION") getSystemService(KeyguardManager::class.java).createConfirmDeviceCredentialIntent("Hidden chats", null) ?: return false
        val answer = CompletableDeferred<Boolean>()
        runOnUiThread { proof?.complete(false); proof = answer; errand = true; askProof.launch(ask) }
        return answer.await()
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        super.onCreate(savedInstanceState)
        Engine.init(this)
        Alerts.channels(this)
        SignerScreen.launcher = signer
        recorder = Recorder(this, lifecycleScope, { v -> runOnUiThread { push(JSONObject().put("t", "level").put("v", v.toDouble())) } }, { runOnUiThread { push(JSONObject().put("t", "full")) } })
        player = Player(this, lifecycleScope) { id, on, at -> push(JSONObject().put("t", "voice").put("id", id).put("on", on).put("at", at.toDouble())) }

        web = Page().apply {
            setBackgroundColor(Color.BLACK)
            overScrollMode = View.OVER_SCROLL_NEVER
            isVerticalScrollBarEnabled = false
            isHorizontalScrollBarEnabled = false
            settings.javaScriptEnabled = true
            settings.setSupportZoom(false)
            settings.textZoom = 100 // The app has its own text size setting
            settings.allowFileAccess = false
            addJavascriptInterface(Bridge(), "ShadeNative")
            webViewClient = Client()
            webChromeClient = Chrome()
        }
        val root = FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
            addView(web)
        }
        setContentView(root)

        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.navigationBars())
            val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
            // The design leaves room for a gesture bar. Three-button bars are taller, so make space.
            val gestureMax = (32 * resources.displayMetrics.density).toInt()
            val bottom = if (bars.bottom > gestureMax) bars.bottom else 0
            view.setPadding(bars.left, 0, bars.right, bottom)
            val height = view.height - bottom
            keyboardShare = if (height > 0) (keyboard - bottom).coerceAtLeast(0) / height.toFloat() else 0f
            sendKeyboard()
            WindowInsetsCompat.CONSUMED
        }

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                web.evaluateJavascript("!!(window.shadeBack && shadeBack())") { handled ->
                    if (handled != "true") moveTaskToBack(true)
                }
            }
        })

        // Keep the launch screen until the page has drawn, or give up after three seconds
        root.viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                if (ready) root.viewTreeObserver.removeOnPreDrawListener(this)
                return ready
            }
        })
        root.postDelayed({ show() }, 3000)

        Calls.watcher = watch
        callChanged()
        if (savedInstanceState == null) follow(intent)
        web.loadUrl("https://${WebViewAssetLoader.DEFAULT_DOMAIN}/assets/www/index.html" + if (demo()) "?demo" else "")
    }

    private val watch: () -> Unit = { callChanged() }

    // Test builds can show the design's demo people, to compare with the original
    private fun demo(): Boolean {
        val kept = getSharedPreferences("test", MODE_PRIVATE)
        if (BuildConfig.DEBUG && intent.hasExtra("testDemo")) kept.edit().putBoolean("demo", intent.getStringExtra("testDemo") == "1").commit()
        return BuildConfig.DEBUG && kept.getBoolean("demo", false)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        follow(intent)
    }

    // Opened from a notification, or from a friend's link
    private var link: JSONObject? = null
    private fun follow(intent: Intent) {
        intent.action?.takeIf { it.startsWith("answer:") }?.let { a -> withMic { Calls.accept(a.removePrefix("answer:")) }; intent.action = null }
        link = intent.getStringExtra("room")?.takeIf { intent.action?.startsWith("open:") == true }?.let { JSONObject().put("t", "open").put("room", it) }
            ?: intent.data?.takeIf { it.scheme == "nostr" }?.let { JSONObject().put("t", "link").put("text", it.toString().take(500)) }
        if (BuildConfig.DEBUG) intent.getStringExtra("testRelays")?.let {
            getSharedPreferences("test", MODE_PRIVATE).edit().putString("relays", it).putString("photos", intent.getStringExtra("testPhotos")).putString("news", intent.getStringExtra("testNews")).putString("turn", intent.getStringExtra("testTurn")).commit()
        }
        if (Engine.screen != null) sendLink()
    }
    private fun sendLink() { link?.let { push(it) }; link = null }

    override fun onStart() {
        super.onStart()
        Engine.screen = { runOnUiThread { push(it) } }
        Engine.scope.launch { Engine.reconnect() }
        LinkService.start(this)
        cover()
        val away = SystemClock.elapsedRealtime() - leftAt
        if (errand && away > 30_000) push(JSONObject().put("t", "away"))
        errand = false
        watchTilt()
        val shut = getSystemService(KeyguardManager::class.java).isKeyguardLocked
        if (Calls.now != null) { if (shut) onlyCall(); if (locked || leftAt == 0L || away > 30_000) owes = true }
        else if (shut && talking) web.visibility = View.INVISIBLE
        else { if (!locked) web.visibility = View.VISIBLE; if (locked || leftAt == 0L || away > 30_000) lockUp() }
        if (page) sendLink()
    }
    private fun lockUp() {
        if (Engine.signedIn && option("Lock", false)) {
            val ask = @Suppress("DEPRECATION") getSystemService(KeyguardManager::class.java).createConfirmDeviceCredentialIntent("Shade", null)
            if (ask != null) {
                web.visibility = View.INVISIBLE
                if (!locked) { locked = true; unlock.launch(ask) }
            }
        }
    }

    // Android can take a second to say the app has stopped. This comes the moment you go home or switch app.
    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (!errand) leave()
    }

    private fun leave() {
        push(JSONObject().put("t", "away"))
        Engine.screen = null
        Engine.looking = null
    }

    override fun onStop() {
        super.onStop()
        if (Calls.now == null) overLock(false)
        getSystemService(SensorManager::class.java).unregisterListener(tilt)
        if (!errand) leave()
        recorder.cancel()
        player.stop()
        if (!locked) leftAt = SystemClock.elapsedRealtime()
        Engine.screen = null
        Engine.looking = null
    }

    override fun onResume() {
        super.onResume()
        if (Engine.screen == null) {
            Engine.screen = { runOnUiThread { push(it) } }
            Engine.scope.launch { Engine.reconnect() } // Whatever was said behind the dialog, such as "online", was missed
        }
        errand = false // Small dialogs come and go without ever stopping the app
        if (page) web.evaluateJavascript("window.shade && shade.back()", null)
    }

    // Putting the phone face down drops the shade. Shaking it drops them all.
    private val tilt = object : SensorEventListener {
        private var since = 0L
        private var told = false
        private val jolts = ArrayDeque<Pair<Long, Int>>()

        // Three hard jolts, each the other way from the last, within a second
        private fun shake(force: Float, x: Float, y: Float, z: Float) {
            if (force < 22f || !wantShake) return
            val now = SystemClock.elapsedRealtime()
            val main = listOf(x, y, z).maxBy { abs(it) }
            val way = if (main > 0) 1 else -1
            while (jolts.isNotEmpty() && now - jolts.first().first > 1000) jolts.removeFirst()
            if (jolts.lastOrNull()?.second == way) return
            jolts.addLast(now to way)
            if (jolts.size >= 3) { jolts.clear(); push(JSONObject().put("t", "shake")) }
        }
        override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit
        override fun onSensorChanged(event: SensorEvent) {
            val (x, y, z) = event.values
            shake(sqrt(x * x + y * y + z * z), x, y, z)
            if (!wantAuto) return
            if (z > -8.5f) { since = 0L; if (z > -4) told = false; return }
            val now = SystemClock.elapsedRealtime()
            if (since == 0L) since = now
            if (!told && now - since > 300) { told = true; push(JSONObject().put("t", "down")) }
        }
    }
    private var wantAuto = false
    private var wantShake = false
    private fun watchTilt() {
        wantAuto = option("Auto", true)
        wantShake = option("Shake", true)
        val sensors = getSystemService(SensorManager::class.java)
        sensors.unregisterListener(tilt)
        if (Engine.signedIn && (wantAuto || wantShake)) sensors.getDefaultSensor(Sensor.TYPE_ACCELEROMETER)?.let { sensors.registerListener(tilt, it, SensorManager.SENSOR_DELAY_UI) }
    }

    private fun option(name: String, normal: Boolean) = Engine.settings().optJSONObject("on")?.optBoolean(name, normal) ?: normal

    // Keeps chats out of screenshots, and out of the app switcher
    private fun cover() {
        val hide = Engine.signedIn && option("Cover", true)
        if (Build.VERSION.SDK_INT >= 33) setRecentsScreenshotEnabled(!hide)
        val block = Engine.signedIn && option("Shots", true) || hide && Build.VERSION.SDK_INT < 33
        window.setFlags(if (block) WindowManager.LayoutParams.FLAG_SECURE else 0, WindowManager.LayoutParams.FLAG_SECURE)
    }

    @Volatile private var page = false
    private fun push(o: JSONObject) { if (page) web.evaluateJavascript("window.shade && shade.push($o)", null) }

    override fun onDestroy() {
        if (Calls.watcher === watch) Calls.watcher = null
        if (SignerScreen.launcher === signer) SignerScreen.launcher = null
        fileCallback?.onReceiveValue(null)
        fileCallback = null
        recorder.cancel()
        player.stop()
        (web.parent as? FrameLayout)?.removeView(web)
        web.destroy()
        super.onDestroy()
    }

    private fun show() {
        if (ready) return
        ready = true
        sendKeyboard()
        web.invalidate()
    }

    private fun sendKeyboard() =
        web.evaluateJavascript("window.shadeKeyboard && shadeKeyboard($keyboardShare)", null)

    private inner class Bridge {
        @JavascriptInterface
        fun ready() = runOnUiThread { show() }

        /** A light tap under the finger. Follows the phone's own vibration setting. */
        @JavascriptInterface
        fun tick() = runOnUiThread { web.performHapticFeedback(if (Build.VERSION.SDK_INT >= 34) HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE else HapticFeedbackConstants.VIRTUAL_KEY) }

        /** Everything the page needs for its first frame. */
        @JavascriptInterface
        fun boot(): String {
            page = true // Before looking: updates from here on wait until the page is done with this call
            val o = Engine.boot()
            if (Engine.signedIn) o.put("code", code(o.getJSONObject("me").getString("npub")))
            runOnUiThread { sendLink() }
            return o.toString()
        }

        @JavascriptInterface
        fun call(id: Int, name: String, args: String) {
            lifecycleScope.launch(Dispatchers.Default) {
                val answer = try { act(name, JSONObject(args)) ?: JSONObject() }
                catch (e: CancellationException) { throw e }
                catch (e: Exception) { JSONObject().put("error", e.message ?: "Something went wrong") }
                runOnUiThread { push(JSONObject().put("t", "answer").put("id", id).put("answer", answer)) }
            }
        }
    }

    private suspend fun act(name: String, a: JSONObject): JSONObject? {
        val room = a.optString("room")
        when (name) {
            "create" -> {
                Engine.create(a.getString("name").trim().take(30), a.getInt("face"))
                val saved = a.optBoolean("save") && savePassword()
                entered()
                return JSONObject().put("saved", saved)
            }
            "signin" -> { Engine.signIn(a.getString("secret")); entered() }
            "signer" -> {
                if (!SignerApp.installed(this)) return JSONObject().put("error", "No signer app on this phone. Try one like Amber")
                if (!Engine.signInWithApp()) return JSONObject().put("error", "Your signer app said no")
                entered()
            }
            "savekey" -> return JSONObject().put("saved", savePassword())
            "signout" -> { LinkService.stop(this); Engine.signOut(); Alerts.clearAll(this); runOnUiThread { player.stop(); cover(); watchTilt() } }
            "me" -> Engine.setMe(a.getString("name").take(30), a.getInt("face"))
            "settings" -> { Engine.store.set("settings", a.toString()); runOnUiThread { cover(); watchTilt() } }
            "record" -> {
                if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                    runOnUiThread { errand = true; askMic.launch(Manifest.permission.RECORD_AUDIO) }
                    return JSONObject().put("error", "")
                }
                runOnUiThread { player.stop() }
                awake(true)
                try { recorder.start() } catch (_: Exception) { awake(false); return JSONObject().put("error", "Couldn’t use the microphone") }
            }
            "recorded" -> {
                awake(false)
                if (a.optBoolean("drop")) recorder.cancel()
                else recorder.stop()?.let { Engine.sendVoice(room, it) } ?: return JSONObject().put("error", "Hold a little longer")
            }
            "play" -> { val id = a.getString("id"); runOnUiThread { player.toggle(id) { Engine.photos.load(id) } } }
            "hush" -> runOnUiThread { player.stop() }
            "find" -> return Engine.find(a.getString("text")) ?: JSONObject().put("error", "nobody")
            "befriend" -> return JSONObject().put("room", Engine.befriend(a.getString("id")))
            "group" -> return JSONObject().put("room", Engine.group(a.getString("title"), a.getJSONArray("people").let { p -> List(p.length()) { p.getString(it) } }))
            "accept" -> Engine.accept(room)
            "open" -> Engine.open(room)
            "close" -> Engine.looking = null
            "send" -> Engine.send(room, a.getString("text"), a.optString("re"), if (a.optBoolean("peek")) "peek" else "")
            "edit" -> Engine.edit(a.getString("id"), a.getString("text"))
            "unsend" -> Engine.unsend(a.getString("id"))
            "timer" -> Engine.setTimer(room, a.getLong("secs"))
            "search" -> return Engine.search(room, a.getString("text"))
            "dig" -> Engine.dig(a.getString("id"))
            "peeked" -> Engine.peeked(a.getString("id"))
            "scratched" -> Engine.scratched(a.getString("id"))
            "haslock" -> return JSONObject().put("ok", getSystemService(KeyguardManager::class.java).isDeviceSecure)
            "prove" -> return JSONObject().put("ok", prove())
            "retry" -> Engine.retry(a.getString("id"))
            "react" -> Engine.react(room, a.getString("id"), a.getString("emoji"))
            "photo" -> runOnUiThread { photoRoom = room; photoFlag = if (a.optBoolean("scratch")) "scratch" else ""; errand = true; pickPhotos.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) }
            "wall" -> runOnUiThread { photoRoom = room; errand = true; pickWall.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) }
            "call" -> withMic { Calls.call(room) }
            "answercall" -> { val id = a.getString("id"); withMic { Calls.accept(id) } }
            "endcall" -> Calls.stop(a.getString("id"))
            "mutecall" -> Calls.mute(a.getBoolean("on"))
            "speakercall" -> Calls.speaker(a.getBoolean("on"))
            "relays" -> Engine.setRelays(a.getJSONArray("relays").let { r -> List(r.length()) { "wss://" + r.getString(it).removePrefix("wss://") } })
            "reconnect" -> Engine.reconnect()
            "hidenews" -> Engine.hideNews()
            "update" -> {
                val file = try { withContext(Dispatchers.IO) { Engine.fetchNew() } } catch (e: CancellationException) { throw e } catch (_: Exception) { return JSONObject().put("error", "Couldn’t get the new version. Try again") }
                fresh = file ?: return null
                runOnUiThread {
                    if (packageManager.canRequestPackageInstalls()) install()
                    else { errand = true; runCatching { askInstall.launch(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName"))) }.onFailure { errand = false } }
                }
            }
            "share" -> Engine.store.get("me")?.let { me ->
                val npub = rust.nostr.sdk.PublicKey.parse(me).toBech32()
                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "Chat with me on Shade. Copy this message, then tap New chat and paste it:\nnostr:$npub")
                runOnUiThread { errand = true; startActivity(Intent.createChooser(send, null)) }
            }
            "look" -> return JSONObject().put("text", read(Base64.decode(a.getString("pixels"), Base64.DEFAULT), a.getInt("w"), a.getInt("h")) ?: "")
        }
        return null
    }

    private fun awake(on: Boolean) = runOnUiThread {
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    private fun entered() = runOnUiThread {
        cover()
        watchTilt()
        if (Build.VERSION.SDK_INT >= 33 && !Alerts.allowed(this)) askAlerts.launch(Manifest.permission.POST_NOTIFICATIONS) else LinkService.start(this)
    }

    /** The key goes straight to the phone's password manager. The page never sees it. */
    private suspend fun savePassword(): Boolean {
        val secret = Engine.secretForSaving() ?: return false
        val name = JSONObject(Engine.store.get("mine") ?: "{}").optString("name").ifEmpty { "Shade" }
        return try {
            CredentialManager.create(this).createCredential(this, CreatePasswordRequest(id = name, password = secret))
            Engine.store.set("saved", "yes")
            true
        } catch (_: CreateCredentialCancellationException) { false } catch (e: CancellationException) { throw e } catch (_: Exception) {
            runOnUiThread {
                val clip = ClipData.newPlainText("Shade login key", secret)
                clip.description.extras = PersistableBundle().apply { putBoolean(if (Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE", true) }
                getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
                push(JSONObject().put("t", "toast").put("text", "Key copied. Paste it somewhere safe"))
            }
            false
        }
    }

    // A QR code as one path, in the design's square style
    private fun code(npub: String): JSONObject {
        val grid = QRCodeWriter().encode("nostr:$npub", BarcodeFormat.QR_CODE, 0, 0, mapOf(EncodeHintType.MARGIN to 0, EncodeHintType.ERROR_CORRECTION to com.google.zxing.qrcode.decoder.ErrorCorrectionLevel.Q))
        val path = StringBuilder()
        for (y in 0 until grid.height) for (x in 0 until grid.width) if (grid[x, y]) path.append("M$x ${y}h1v1h-1z")
        return JSONObject().put("size", grid.width).put("path", path.toString())
    }

    private fun read(pixels: ByteArray, w: Int, h: Int): String? = try {
        QRCodeReader().decode(BinaryBitmap(HybridBinarizer(PlanarYUVLuminanceSource(pixels, w, h, 0, 0, w, h, false))), mapOf(DecodeHintType.TRY_HARDER to true)).text
    } catch (_: Exception) { null }

    /** The page, which also takes GIFs and pictures straight from the keyboard. */
    private inner class Page : WebView(this) {
        override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
            val plain = super.onCreateInputConnection(info) ?: return null
            EditorInfoCompat.setContentMimeTypes(info, arrayOf("image/gif", "image/png", "image/jpeg", "image/webp"))
            return InputConnectionCompat.createWrapper(plain, info) { content, flags, _ ->
                val room = Engine.looking
                val asks = flags and InputConnectionCompat.INPUT_CONTENT_GRANT_READ_URI_PERMISSION != 0
                if (room == null || asks && runCatching { content.requestPermission() }.isFailure) return@createWrapper false
                // Only the box for messages takes pictures, not a search or a name. Keyboards call from a thread of their own
                runOnUiThread { evaluateJavascript("document.activeElement?.dataset.takes === 'pictures'") { yes ->
                    if (yes == "true") Engine.sendPhoto(room, content.contentUri) { content.releasePermission() } else content.releasePermission()
                } }
                true
            }
        }
    }

    private inner class Client : WebViewClient() {
        private val assets = WebViewAssetLoader.Builder()
            .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(this@MainActivity))
            .build()

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
            if (request.url.host == WebViewAssetLoader.DEFAULT_DOMAIN && request.url.path?.startsWith("/photo/") == true)
                WebResourceResponse("image/jpeg", null, Engine.photos.load(request.url.lastPathSegment ?: "")?.let { ByteArrayInputStream(it) })
            // The page itself never reaches the internet. Only the engine does.
            else assets.shouldInterceptRequest(request.url) ?: WebResourceResponse("text/plain", null, 403, "Blocked", null, ByteArrayInputStream(ByteArray(0)))

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) =
            request.url.host != WebViewAssetLoader.DEFAULT_DOMAIN

        // Android may kill the page's process when memory is short. Start again instead of crashing.
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            recreate()
            return true
        }
    }

    private inner class Chrome : WebChromeClient() {
        override fun onPermissionRequest(request: PermissionRequest) {
            if (PermissionRequest.RESOURCE_VIDEO_CAPTURE !in request.resources) return request.deny()
            if (ContextCompat.checkSelfPermission(this@MainActivity, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED)
                return request.grant(arrayOf(PermissionRequest.RESOURCE_VIDEO_CAPTURE))
            camera = request
            askCamera.launch(Manifest.permission.CAMERA)
        }

        override fun onShowFileChooser(
            view: WebView,
            callback: ValueCallback<Array<Uri>>,
            params: FileChooserParams,
        ): Boolean {
            fileCallback?.onReceiveValue(null)
            fileCallback = callback
            pickPhoto.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
            return true
        }
    }
}
