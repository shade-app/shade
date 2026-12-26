/*
 * Shade: private chat over Nostr.
 * Copyright (C) 2026 Shade contributors. Based in part on Coop, Copyright (C) 2026 Ren Amamiya
 * & other Coop contributors (https://git.reya.info/reya/coop-mobile). Changed for Shade in 2026:
 * encrypted storage, delivery tracking and retries, encrypted photos, no public friend list.
 * GPL-3.0-or-later. See LICENSE.
 */
package app.shade.chat

import android.annotation.SuppressLint
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import rust.nostr.sdk.AckPolicy
import rust.nostr.sdk.AsyncNostrSigner
import rust.nostr.sdk.Client
import rust.nostr.sdk.ClientBuilder
import rust.nostr.sdk.ClientNotification
import rust.nostr.sdk.ClientNotificationStream
import rust.nostr.sdk.Event
import rust.nostr.sdk.EventBuilder
import rust.nostr.sdk.Filter
import rust.nostr.sdk.Keys
import rust.nostr.sdk.Kind
import rust.nostr.sdk.PublicKey
import rust.nostr.sdk.RelayMessageEnum
import rust.nostr.sdk.RelayStatus
import rust.nostr.sdk.RelayUrl
import rust.nostr.sdk.ReqTarget
import rust.nostr.sdk.SendEventTarget
import rust.nostr.sdk.SignerAuthenticator
import rust.nostr.sdk.Tag
import rust.nostr.sdk.Timestamp
import rust.nostr.sdk.UnsignedEvent
import rust.nostr.sdk.nip59MakeGiftWrapAsync
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlin.time.Duration.Companion.seconds

/** Accounts, friends and messages. Lives as long as the process, with or without the screen. */
@SuppressLint("StaticFieldLeak") // Holds the application context only
object Engine {
    // Where people publish their name and which relays they read
    private val LOOKUP = listOf("wss://relay.primal.net", "wss://relay.nostr.net", "wss://relay.ditto.pub", "wss://user.kindpag.es", "wss://indexer.coracle.social")
    private val INBOX = listOf("wss://nos.lol", "wss://relay.primal.net", "wss://offchain.pub")
    // Relays Shade used to pick that have closed or stopped answering. Accounts still on them are moved.
    private val CLOSED = setOf("wss://nip17.com", "wss://auth.nostr1.com")
    private fun moved(relays: List<String>) = relays.filter { it !in CLOSED }.ifEmpty { INBOX }
    // These take scrambled files. Many others only take what they recognise as a photo
    private val PHOTO_HOSTS = listOf("https://blossom.ditto.pub", "https://blossom.data.haus", "https://nostr.download", "https://files.sovbit.host")
    private val uploads = ConcurrentHashMap<String, Int>()
    private const val KEEP = 500 // Messages shown per chat
    private const val DAY = 86_400L

    private lateinit var app: Context
    private lateinit var vault: Vault
    lateinit var store: Store
        private set
    lateinit var photos: Photos
        private set
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    /** Sends an update to the screen, if there is one. */
    @Volatile var screen: ((JSONObject) -> Unit)? = null

    /** The chat being looked at right now. */
    @Volatile var looking: String? = null

    @Volatile var me: String = ""
        private set
    @Volatile private var signer: AsyncNostrSigner? = null
    @Volatile private var client: Client? = null
    @Volatile private var online = false
    private var work: Job? = null
    private val turn = Mutex()
    private val sending = Mutex()
    private val changed = Channel<String>(Channel.UNLIMITED)
    private val inboxes = ConcurrentHashMap<String, Pair<Long, List<String>>>()
    private val asked = ConcurrentHashMap<String, Long>()
    private val fetching = ConcurrentHashMap.newKeySet<String>()
    private val deep = ConcurrentHashMap<String, Int>() // Chats that show more than usual, because someone went back to an old message

    // Per inbox relay: when to ask again, and how long to wait after that. 0 once it has answered.
    private val heard = ConcurrentHashMap<String, Pair<Long, Long>>()

    // Envelopes a signer app could not open while Shade was closed
    private val stuck = ConcurrentHashMap<String, Event>()
    @Volatile private var arriving: Channel<Any>? = null

    val signedIn get() = me.isNotEmpty()
    private fun now() = System.currentTimeMillis() / 1000
    private fun log(text: String) { if (BuildConfig.DEBUG) Log.i("Shade", text) }

    @Synchronized
    fun init(context: Context) {
        if (::app.isInitialized) return
        app = context.applicationContext
        vault = Vault(app)
        store = Store(app, vault)
        photos = Photos(app, vault)
        // Only when the settings can be read, or every background would look unused
        store.get("settings")?.let { photos.tidyWalls(it) }
        store.get("me")?.let { me = it }
        if (newest() == null) News.tidy(app) // Allowing installs can restart Shade while the installer still needs the file
        Calls.init(app)
        scope.launch { pushRooms() }
        app.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) { scope.launch { reconnect() } }
            override fun onLost(network: Network) { scope.launch { check() } }
        })
    }

    // Test builds can be pointed at a private relay
    private fun test(key: String) = if (BuildConfig.DEBUG) app.getSharedPreferences("test", Context.MODE_PRIVATE).getString(key, null)?.split(",") else null
    private fun lookup() = test("relays") ?: LOOKUP
    private fun hosts() = test("photos") ?: PHOTO_HOSTS
    fun testLogin() = test("turn")?.singleOrNull()
    fun testTurn() = test("turn")?.takeIf { it.size == 3 }
    fun inbox(): List<String> = store.get("inbox")?.let { list(it) } ?: test("relays") ?: INBOX
    private fun list(json: String) = JSONArray(json).let { a -> List(a.length()) { a.getString(it) } }

    /* ---------- Account ---------- */

    suspend fun create(name: String, face: Int) {
        val keys = Keys.generate()
        store.set("mine", JSONObject().put("name", name).put("face", face).toString())
        store.set("inbox", JSONArray(test("relays") ?: INBOX).toString())
        enter(keys.secretKey().toBech32(), keys.publicKey().toHex())
        publishSoon("profile", "relays")
    }

    suspend fun signIn(secret: String) {
        val keys = Keys.parse(secret)
        store.set("arriving", "yes")
        enter(secret, keys.publicKey().toHex())
    }

    suspend fun signInWithApp(): Boolean {
        val (pack, person) = SignerApp.connect() ?: return false
        store.set("saved", "yes")
        store.set("arriving", "yes")
        enter("nip55://$pack/${person.toHex()}", person.toHex())
        return true
    }

    private suspend fun enter(secret: String, person: String) {
        store.set("secret", secret)
        store.set("me", person)
        me = person
        start()
    }

    /** The private key, only for saving it to the phone's passwords. */
    fun secretForSaving(): String? = store.get("secret")?.takeIf { it.startsWith("nsec1") }
    val signerApp get() = store.get("secret")?.startsWith("nip55://") == true

    suspend fun signOut() = turn.withLock {
        me = ""
        work?.cancelAndJoin()
        work = null
        Calls.drop()
        client?.let { runCatching { it.shutdown() } }
        client = null
        signer = null
        online = false
        store.wipe()
        photos.wipe()
        newsDue = 0
        listOf(inboxes, asked).forEach { it.clear() }
        fetching.clear()
        stuck.clear()
    }

    /** Safe to call again and again. */
    suspend fun start() = turn.withLock {
        if (!signedIn || work?.isActive == true) return@withLock
        val secret = store.get("secret") ?: return@withLock
        val sign: AsyncNostrSigner = if (secret.startsWith("nip55://")) {
            val (pack, person) = secret.removePrefix("nip55://").split("/", limit = 2)
            SignerApp(app, pack, PublicKey.parse(person))
        } else Keys.parse(secret)
        signer = sign
        if (inbox().any { it in CLOSED }) {
            store.set("inbox", JSONArray(moved(inbox())).toString())
            store.set("publish:relays", "yes") // Goes out as soon as a relay is up
        }
        val c = ClientBuilder().authenticator(SignerAuthenticator(sign)).verifySubscriptions(false).build()
        client = c
        heard.clear()
        val stream = c.notifications() // Before connecting: whatever arrives with nobody listening is lost
        work = scope.launch {
            launch { listen(stream) }
            (lookup() + inbox()).distinct().forEach { attach(it) }
            subscribe()
            launch { while (isActive) { check(); tidy(); if (online && now() >= newsDue) { newsDue = now() + 1800; launch { seekNews() } }; withTimeoutOrNull(if (screen != null) 3.seconds else 30.seconds) { nudge.receive() } } }
            launch { if (store.get("arriving") != null) arrive() }
        }
    }

    // Someone signing in may already have a name and relays. Look before publishing anything.
    private suspend fun arrive() {
        while (true) {
            if (lookup().any { up(it) }) {
                val found = fetch(listOf(me), listOf(0, 10050))
                found.filter { it.kind() == Kind(0u) }.maxByOrNull { it.createdAt().asSecs() }?.let { event ->
                    store.set("profile", event.content())
                    val (name, face) = profile(event.content())
                    store.set("mine", JSONObject().put("name", name).put("face", face ?: 0).toString())
                }
                val relays = found.filter { it.kind() == Kind(10050u) }.maxByOrNull { it.createdAt().asSecs() }?.let { relaysIn(it) }.orEmpty()
                if (relays.isEmpty()) {
                    store.set("inbox", JSONArray(inbox()).toString())
                    publishSoon("relays")
                } else {
                    val better = moved(relays)
                    store.set("inbox", JSONArray(better).toString())
                    better.forEach { attach(it) }
                    subscribe()
                    if (better != relays) store.set("publish:relays", "yes")
                }
                store.set("arriving", null)
                publishSoon()
                tell("me") { put("me", mine()) }
                return
            }
            delay(2.seconds)
        }
    }

    fun setMe(name: String, face: Int) {
        store.set("mine", JSONObject().put("name", clean(name)).put("face", face).toString())
        publishSoon("profile")
    }

    fun setRelays(relays: List<String>) = scope.launch {
        val safe = relays.mapNotNull { runCatching { RelayUrl.parse(it).toString().trimEnd('/') }.getOrNull() }.distinct()
        if (safe.isEmpty()) return@launch
        val gone = inbox() - safe.toSet() - lookup().toSet()
        store.set("inbox", JSONArray(safe).toString())
        gone.forEach { runCatching { client?.removeRelay(RelayUrl.parse(it), true) } }
        safe.forEach { attach(it) }
        subscribe()
        publishSoon("relays")
        check(true)
    }

    // What is public: name, picture number, and which relays to write to. Friends are never published.
    private fun publishSoon(vararg what: String) {
        what.forEach { store.set("publish:$it", "yes") }
        scope.launch { publish() }
    }

    private suspend fun publish() {
        val sign = signer ?: return
        if (store.get("arriving") != null) return
        suspend fun send(kind: Int, content: String, tags: List<Tag>) =
            deliver(EventBuilder(Kind(kind.toUShort()), content).tags(tags).finalizeAsync(sign), lookup()).isNotEmpty()
        try {
            if (store.get("publish:relays") != null) {
                val ok = send(10050, "", inbox().map { Tag.custom("relay", listOf(it)) }) and
                    send(10002, "", lookup().take(3).map { Tag.custom("r", listOf(it)) })
                if (ok) store.set("publish:relays", null)
            }
            if (store.get("publish:profile") != null) {
                val mine = JSONObject(store.get("mine") ?: return)
                // Keep whatever other apps have put there
                val all = runCatching { JSONObject(store.get("profile") ?: "{}") }.getOrDefault(JSONObject())
                    .put("name", mine.getString("name")).put("display_name", mine.getString("name")).put("shade", mine.getInt("face"))
                if (send(0, all.toString(), emptyList())) { store.set("profile", all.toString()); store.set("publish:profile", null) }
            }
        } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Publish: ${e.message}") }
    }

    /* ---------- New versions ---------- */

    @Volatile private var newsDue = 0L
    private val fetchingNew = Mutex()

    // Asks every few hours, or sooner after a try that found nothing
    private suspend fun seekNews() {
        val key = test("news")?.first() ?: News.KEY
        val best = fetch(listOf(key), listOf(News.KIND), (lookup() + (test("relays") ?: INBOX)).distinct()).filter { e ->
            e.author().toHex() == key && e.kind() == Kind(News.KIND.toUShort()) && e.content().length < 10_000 && e.tags().toVec().any { it.asVec().take(2) == listOf("d", News.NAME) } && e.verify()
        }.maxByOrNull { it.createdAt().asSecs() } ?: return
        newsDue = now() + DAY / 4
        val at = best.createdAt().asSecs().toLong()
        if (at <= (store.get("news:at")?.toLongOrNull() ?: 0)) return // A relay may still have an older one
        store.set("news", best.content())
        store.set("news:at", at.toString())
        val new = news()
        tell("news") { put("news", new ?: JSONObject.NULL) }
        if (new != null && new.getBoolean("urgent") && store.get("news:told") != new.getString("version")) {
            store.set("news:told", new.getString("version"))
            Alerts.update(app, new.getString("note"))
        }
    }

    private fun newest(): JSONObject? = runCatching { JSONObject(store.get("news") ?: return null).getJSONObject("android") }.getOrNull()?.takeIf { News.newer(it.optString("version"), BuildConfig.VERSION_NAME) }

    /** The version to update to, if there is one. */
    fun news(): JSONObject? = newest()?.let { n ->
        val version = n.getString("version")
        val urgent = n.optBoolean("urgent")
        JSONObject().put("version", version).put("note", n.optString("note").filter { !it.isISOControl() }.take(80)).put("urgent", urgent).put("hid", !urgent && store.get("news:hid") == version)
    }
    fun hideNews() { newest()?.let { store.set("news:hid", it.getString("version")) } }

    /** Null while another download is still going. */
    fun fetchNew(): java.io.File? {
        val about = newest() ?: error("Nothing new")
        if (!fetchingNew.tryLock()) return null
        try { return News.download(app, about, test("photos")?.first()) { n -> tell("newsload") { put("at", n) } } } finally { fetchingNew.unlock() }
    }

    /* ---------- Relays ---------- */

    private suspend fun attach(url: String) {
        val c = client ?: return
        try {
            val relay = RelayUrl.parse(url)
            c.addRelay(relay)
            c.connectRelay(relay)
        } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Relay $url: ${e.message}") }
    }

    private suspend fun status(url: String) = runCatching { client?.relay(RelayUrl.parse(url))?.status() }.getOrNull()
    private suspend fun up(url: String) = status(url) == RelayStatus.CONNECTED

    private var lastNet = ""
    private val checking = Mutex() // One at a time, or an older answer could replace a newer one
    private suspend fun check(force: Boolean = false) = checking.withLock {
        if (!signedIn || client == null) return@withLock
        val relays = inbox().map { it to up(it) }
        val is_ = relays.any { it.second } || lookup().any { up(it) }
        val came = is_ && !online
        online = is_
        val net = JSONObject().put("online", is_).put("relays", JSONArray(relays.map { JSONArray(listOf(it.first.removePrefix("wss://"), if (it.second) 1 else 0)) }))
        if (force || net.toString() != lastNet) { lastNet = net.toString(); tell("net") { put("net", net) } }
        if (came) scope.launch { publish(); flush() } // Slow relays must not hold up the next check
        // Connected is not enough. A relay that never answers our request is asked again, less and less often.
        var again = false
        for ((url, up) in relays) {
            if (!up) { heard.remove(url); continue }
            val (due, gap) = heard[url] ?: (now() + 8 to 8L).also { heard[url] = it }
            if (due == 0L || now() < due) continue
            heard[url] = now() + gap * 2 to (gap * 2).coerceAtMost(600)
            again = true
            log("$url has not answered, asking again")
        }
        if (again) subscribe()
    }

    private val nudge = Channel<Unit>(Channel.CONFLATED) // Ends the long wait between checks when Shade is looked at again
    suspend fun reconnect() {
        if (!signedIn) return
        nudge.trySend(Unit)
        start()
        if (screen != null) stuck.keys.toList().forEach { id -> stuck.remove(id)?.let { arriving?.trySend(it) } }
        (lookup() + inbox()).distinct().forEach { if (!up(it)) attach(it) }
        for (i in 1..10) { delay(400); check(); if (online) break }
        check(true)
    }

    // Never waits: one silent relay must not hold up the others, or keep Shade from noticing them
    private fun subscribe() {
        val c = client ?: return
        val mine = Filter().kind(Kind(1059u)).pubkey(PublicKey.parse(me))
        for (url in inbox()) scope.launch { try {
            // Envelope dates are blurred by up to two days, so look back a little further
            val last = store.get("synced:$url")?.toLongOrNull()
            val filter = if (last == null) mine else mine.since(Timestamp.fromSecs((last - 3 * DAY).coerceAtLeast(0).toULong()))
            c.subscribe(target = ReqTarget.manual(mapOf(RelayUrl.parse(url) to listOf(filter))), id = "inbox-" + sha256(url.toByteArray()).take(8))
            // Calls are only worth hearing about as they happen. On its own, so a relay that doesn’t know them still sends messages
            if (Calls.ready()) c.subscribe(target = ReqTarget.manual(mapOf(RelayUrl.parse(url) to listOf(Filter().kind(Kind(21059u)).pubkey(PublicKey.parse(me)).since(Timestamp.fromSecs((now() - 60).toULong()))))), id = "calls-" + sha256(url.toByteArray()).take(8))
        } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Subscribe $url: ${e.message}") } }
    }

    /** Sends to the given relays and returns the ones that said yes. */
    private suspend fun deliver(event: Event, relays: List<String>): List<String> {
        val c = client ?: return emptyList()
        val urls = relays.mapNotNull { runCatching { RelayUrl.parse(it) }.getOrNull() }
        if (urls.isEmpty()) return emptyList()
        val out = c.sendEvent(event = event, target = SendEventTarget.to(urls), ackPolicy = AckPolicy.all(), okTimeout = 8.seconds, authenticationTimeout = 5.seconds)
        out.failed.forEach { (url, why) -> log("$url refused: $why") }
        return out.success.map { it.toString() }
    }

    private suspend fun fetch(people: List<String>, kinds: List<Int>, relays: List<String> = lookup()): List<Event> {
        val c = client ?: return emptyList()
        val filter = Filter().kinds(kinds.map { Kind(it.toUShort()) }).authors(people.map { PublicKey.parse(it) })
        return try {
            c.fetchEvents(target = ReqTarget.manual(relays.filter { up(it) }.associate { RelayUrl.parse(it) to listOf(filter) }), timeout = 5.seconds).toVec()
        } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Fetch: ${e.message}"); emptyList() }
    }

    private fun relaysIn(event: Event) = event.tags().toVec().map { it.asVec() }.filter { it.size > 1 && it[0] == "relay" }
        .mapNotNull { runCatching { RelayUrl.parse(it[1]).toString().trimEnd('/') }.getOrNull() }.distinct().take(5)

    /** Where someone receives private messages. Empty if they have not said. */
    private suspend fun inboxOf(person: String): List<String> {
        if (person == me) return inbox()
        inboxes[person]?.let { (at, relays) -> if (now() - at < DAY / 4) return relays }
        val found = fetch(listOf(person), listOf(10050)).maxByOrNull { it.createdAt().asSecs() }?.let { relaysIn(it) }.orEmpty()
        if (found.isNotEmpty()) {
            store.set("inbox:$person", JSONArray(found).toString())
            inboxes[person] = now() to found
            return found
        }
        return store.get("inbox:$person")?.let { list(it) }.orEmpty()
    }

    /* ---------- People ---------- */

    /** Drops control and direction-flipping characters, so a name cannot disguise itself. */
    private fun clean(name: String) = name.filter { !it.isISOControl() && it !in '\u200B'..'\u200F' && it !in '\u202A'..'\u202E' && it !in '\u2060'..'\u2069' && it != '\uFEFF' }.trim().take(40)
    private fun short(person: String) = runCatching { PublicKey.parse(person).toBech32() }.getOrDefault(person).let { it.take(9) + "…" + it.takeLast(4) }

    private fun profile(json: String): Pair<String, Int?> {
        val o = runCatching { JSONObject(json) }.getOrNull() ?: return "" to null
        val name = listOf("display_name", "name").map { clean(o.optString(it)) }.firstOrNull { it.isNotEmpty() && it != "null" } ?: ""
        return name to o.optInt("shade", 0).takeIf { it in 1..100_000 }
    }

    private fun person(id: String): JSONObject {
        val (name, face) = store.get("person:$id")?.let { profile(it) } ?: ("" to null)
        return JSONObject().put("id", id).put("name", name.ifEmpty { short(id) }).put("face", face ?: 0)
    }

    private fun mine(): JSONObject {
        val mine = JSONObject(store.get("mine") ?: "{}")
        return JSONObject().put("id", me).put("npub", if (signedIn) PublicKey.parse(me).toBech32() else "")
            .put("name", mine.optString("name")).put("face", mine.optInt("face").takeIf { it > 0 } ?: 1)
            .put("saved", store.get("saved") != null).put("signerApp", signerApp)
    }

    /** Looks up names, at most once a day each. */
    private fun meet(people: Collection<String>) {
        val due = people.filter { it != me && now() - (asked[it] ?: 0) > DAY }
        if (due.isEmpty() || !online) return
        due.forEach { asked[it] = now() }
        scope.launch { learn(due) }
    }

    private suspend fun learn(people: List<String>) {
        fetch(people, listOf(0)).groupBy { it.author().toHex() }.forEach { (id, events) ->
            val latest = events.maxBy { it.createdAt().asSecs() }.content()
            if (latest.length < 50_000 && latest != store.get("person:$id")) {
                store.set("person:$id", latest)
                tell("person") { put("person", person(id)) }
            }
        }
    }

    /** Finds a person from an npub, a nostr: link, or any text that contains one. */
    suspend fun find(text: String): JSONObject? {
        val code = Regex("(npub1[02-9ac-hj-np-z]{58}|nprofile1[02-9ac-hj-np-z]+)").find(text)?.value ?: return null
        val id = runCatching {
            if (code.startsWith("npub1")) PublicKey.parse(code) else PublicKey.parse("nostr:$code")
        }.getOrNull()?.toHex() ?: return null
        asked[id] = now()
        learn(listOf(id))
        return person(id).put("me", id == me)
    }

    fun befriend(id: String): String {
        val person = PublicKey.parse(id).toHex()
        store.addRoom(person, listOf(person), "", now())
        store.set("friend:$person", "yes")
        touch(person)
        return person
    }

    fun group(title: String, people: List<String>): String {
        val members = people.map { PublicKey.parse(it).toHex() }.distinct() - me
        val id = roomId(members)
        store.addRoom(id, members, clean(title), now())
        store.rename(id, clean(title))
        store.set("friend:$id", "yes")
        touch(id)
        return id
    }

    fun accept(room: String) { store.set("friend:$room", "yes"); touch(room) }

    // One friend: their key. A group: a fingerprint of everyone in it, the same on every phone.
    private fun roomId(others: List<String>) = others.singleOrNull() ?: ("g" + sha256((others + me).distinct().sorted().joinToString("").toByteArray()).take(40))

    /* ---------- Receiving ---------- */

    private suspend fun listen(stream: ClientNotificationStream) = coroutineScope {
        // Envelopes, and the names of relays that have handed over everything they had
        val envelopes = Channel<Any>(Channel.UNLIMITED).also { arriving = it }
        launch {
            val opened = HashSet<String>()
            for (event in envelopes) {
                // Only counts once all before it is opened and kept, or closing Shade halfway would skip messages
                if (event is String) { store.set("synced:$event", now().toString()); continue }
                event as Event
                val id = event.id().toHex()
                if (!opened.add(id) || store.seen(id)) continue
                if (unwrap(event)) store.see(id) else { opened.remove(id); if (stuck.size < 5000) stuck[id] = event }
            }
        }
        // Calls don't wait behind a long list of old messages
        val signals = Channel<Event>(64)
        launch {
            val opened = LinkedHashSet<String>()
            for (event in signals) if (opened.add(event.id().toHex())) { hear(event); if (opened.size > 500) opened.remove(opened.first()) }
        }
        while (true) {
            val note = stream.next() ?: break
            if (note is ClientNotification.Shutdown) break
            if (note !is ClientNotification.Message) continue
            when (val message = note.message.asEnum()) {
                is RelayMessageEnum.EventMsg -> if (message.event.kind() == Kind(1059u)) envelopes.send(message.event) else if (message.event.kind() == Kind(21059u)) signals.trySend(message.event)
                is RelayMessageEnum.EndOfStoredEvents -> if (message.subscriptionId.startsWith("inbox-")) {
                    val url = note.relayUrl.toString().trimEnd('/')
                    heard[url] = 0L to 0L
                    if (!signerApp) envelopes.send(url)
                }
                else -> {}
            }
        }
    }

    /* ---------- Calls ---------- */

    // Something about a call, signed by whoever sent it, in an envelope relays don't keep
    private suspend fun hear(event: Event) {
        val sign = signer ?: return
        try {
            if (!event.verify()) return
            val inside = Event.fromJson(sign.nip44DecryptAsync(event.author(), event.content()))
            val kind = inside.kind().asU16().toInt()
            if (kind !in Calls.OFFER..Calls.AGAIN || !inside.verify()) return
            val tags = inside.tags().toVec().map { it.asVec() }.filter { it.size > 1 }
            if (tags.count { it[0] == "p" } != 1 || tags.none { it[0] == "p" && it[1] == me }) { if (inside.author().toHex() != me) return } // Group calls come later
            val id = tags.firstOrNull { it[0] == "call-id" }?.get(1) ?: return
            Calls.heard(inside.author().toHex(), kind, id, inside.createdAt().asSecs().toLong(), inside.content(), tags.none { it[0] == "call-type" && it[1] != "voice" })
        } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Could not open a call: ${e.message}") }
    }

    /** Sends something about a call. Nobody waits for it: the call notices by itself when nothing comes back. */
    fun signal(who: String, kind: Int, call: String, content: String = "", vararg more: Pair<String, String>) = scope.launch {
        val sign = signer ?: return@launch
        try {
            val to = PublicKey.parse(who)
            val tags = listOf("p" to who, "call-id" to call, "alt" to "WebRTC call") + more
            val inside = EventBuilder(Kind(kind.toUShort()), content).tags(tags.map { (k, v) -> Tag.custom(k, listOf(v)) }).finalizeAsync(sign)
            val once = Keys.generate()
            val event = EventBuilder(Kind(21059u), once.nip44Encrypt(to, inside.asJson())).tags(listOf(Tag.custom("p", listOf(who)))).finalize(once)
            val relays = inboxOf(who)
            relays.forEach { if (!up(it)) attach(it) }
            if (deliver(event, relays).isEmpty()) log("Nobody took call message $kind")
        } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Signal: ${e.message}") }
    }

    private fun listed(what: String, room: String) = settings().optJSONObject(what)?.optBoolean(room) == true
    fun mayCall(who: String) = signedIn && Calls.ready() && who != me && store.room(who)?.members?.size == 1 && !isRequest(who) && !listed("blocked", who)
    /** Only friends can make this phone ring. */
    fun mayRing(who: String) = mayCall(who) && settings().optJSONObject("on")?.optBoolean("Calls", true) != false
    fun knowsCall(id: String) = store.message("call-$id") != null

    /** What stays in the chat after a call. */
    fun callNote(who: String, id: String, how: String, secs: Long) {
        val missed = how == "missed"
        val body = JSONObject().put("call", how).put("secs", secs).toString()
        if (!store.add(Message("call-$id", who, if (missed || how == "declined") who else me, now(), 17, "", body, "", fades(who)), null)) return
        if (missed && screen == null) Alerts.message(app, who, who, "Missed call", 17)
        if (looking == who && screen != null) store.read(who, now())
        touch(who)
    }
    /** Tells somebody whose phone was off that I called. Apps that don't know about this show the words. */
    fun leaveCall(who: String, id: String) = scope.launch {
        val r = store.room(who) ?: return@launch
        out(r, 14, 18, "I tried to call you", "", fades(who), listOf(Tag.custom("shade", listOf("call")), Tag.custom("call-id", listOf(id))))
    }

    /** Opens one envelope. False means try again later, for example when a signer app is not around. */
    private suspend fun unwrap(event: Event): Boolean {
        val sign = signer ?: return false
        if (!event.verify()) return true
        try {
            val seal = Event.fromJson(sign.nip44DecryptAsync(event.author(), event.content()))
            if (!seal.verify() || seal.kind() != Kind(13u)) return true
            val inside = JSONObject(sign.nip44DecryptAsync(seal.author(), seal.content()))
            inside.remove("id") // Work it out again, so nobody can claim another message's id
            val rumor = UnsignedEvent.fromJson(inside.toString()).ensureId()
            // The person who sealed it must be the person it says wrote it
            if (rumor.author() != seal.author()) return true
            keep(rumor)
            return true
        } catch (e: CancellationException) { throw e } catch (e: Exception) {
            log("Could not open an envelope: ${e.message}")
            return !signerApp
        }
    }

    private fun keep(rumor: UnsignedEvent) {
        val kind = rumor.kind().asU16().toInt()
        val id = rumor.id()!!.toHex()
        val author = rumor.author().toHex()
        val tags = rumor.tags().toVec().map { it.asVec() }.filter { it.size > 1 }
        fun tag(name: String) = tags.firstOrNull { it[0] == name }?.get(1)

        val flag = tag("shade")?.takeIf { it == "peek" && kind == 14 || it == "scratch" && kind == 15 } ?: ""
        if (kind == 5 && tag("shade") == "peeked") {
            // Someone in the chat has read a peek message. Only peek messages can go this way.
            val people = (tags.filter { it[0] == "p" }.mapNotNull { runCatching { PublicKey.parse(it[1]).toHex() }.getOrNull() } + author).distinct() - me
            if (people.size != 1) return
            val target = tag("e") ?: return
            store.set("peeked:$target:${people[0]}", "yes")
            store.message(target)?.takeIf { it.flag == "peek" && it.room == people[0] }?.let { store.remove(it.id); touch(it.room) }
            return
        }
        if (kind == 5) {
            tags.filter { it[0] == "e" }.forEach { t ->
                val m = store.message(t[1])
                if (m == null) store.set("taken:${t[1]}:$author", "yes") // Newer messages come first, so it may still be on its way
                if (m != null && m.author == author) { store.set("taken:${m.id}:$author", "yes"); store.remove(m.id); if (m.kind == 15) photos.remove(m.id); touch(m.room) }
            }
            return
        }
        if (kind != 14 && kind != 15 && kind != 7) return
        if (store.get("taken:$id:$author") != null) return
        val others = (tags.filter { it[0] == "p" }.mapNotNull { runCatching { PublicKey.parse(it[1]).toHex() }.getOrNull() } + author).distinct() - me
        if (others.isEmpty() || others.size > 50) return
        val room = roomId(others)
        val at = rumor.createdAt().asSecs().toLong().coerceAtMost(now())
        if (kind == 14 && tag("shade") == "edit") {
            val target = tag("e") ?: return
            if (store.get("taken:$target:$author") != null || (tag("expiration")?.toLongOrNull() ?: Long.MAX_VALUE) <= now()) return
            changed(target, author, at, rumor.content().take(20_000))
            return
        }
        if (kind == 14 && tag("shade") == "call") {
            val call = tag("call-id")?.takeIf { it.length in 8..64 } ?: return
            if (author != me && others.size == 1 && store.room(room) != null && !isRequest(room) && !listed("blocked", room)) callNote(author, call, "missed", 0)
            return
        }
        if (kind == 14 && tag("shade") == "timer") {
            // Only from people you already talk to
            val secs = tag("timer")?.toLongOrNull()?.coerceIn(0, 366 * DAY) ?: return
            if (store.room(room) == null || author != me && isRequest(room)) return
            if (store.add(Message(id, room, author, at, 17, "", JSONObject().put("timer", secs).toString(), "", 0), null)) wind(room, at, secs)
            return
        }
        if (flag == "peek" && store.get("peeked:$id:$room") != null) return
        val expires = tag("expiration")?.toLongOrNull() ?: 0
        if (expires in 1..now()) return
        val text = when (kind) {
            15 -> JSONObject().put("url", rumor.content()).put("key", tag("decryption-key") ?: return).put("nonce", tag("decryption-nonce") ?: return)
                .put("hash", tag("x") ?: "").put("type", tag("file-type") ?: "").put("dim", tag("dim")?.take(12) ?: "")
                .put("secs", tag("duration")?.toDoubleOrNull()?.toInt()?.coerceIn(0, 36_000) ?: 0)
                .put("wave", JSONArray(tag("waveform")?.split(" ")?.mapNotNull { it.toIntOrNull()?.coerceIn(0, 100) }?.take(200).orEmpty())).toString()
            7 -> rumor.content().let { if (it == "+" || it.isEmpty()) "❤️" else it }.take(16)
            else -> rumor.content().take(20_000)
        }
        val ref = tags.lastOrNull { it[0] == "e" }?.get(1) ?: tag("q") ?: ""
        if (kind != 7) store.addRoom(room, others, "", at) // A lone reaction is not a chat
        // An edit can arrive before the message it changes
        val later = if (kind == 14 && flag.isEmpty()) store.get("edit:$id:$author")?.let { JSONObject(it).optString("text") }?.takeIf { it.isNotEmpty() } else null
        if (!store.add(Message(id, room, author, at, kind, ref, later ?: text, "", expires, if (later != null) "edited" else flag), null)) return
        tag("subject")?.let { clean(it) }?.takeIf { it.isNotEmpty() && others.size > 1 }?.let { if (store.room(room)?.title != it) store.rename(room, it) }
        meet(others)
        if (kind != 7 && author != me && at > now() - 2 * DAY && screen == null) Alerts.message(app, room, author, if (flag == "peek") "Peek message" else later ?: text, kind)
        if (looking == room && screen != null) store.read(room, at)
        touch(room)
    }

    /* ---------- Sending ---------- */

    fun send(room: String, text: String, ref: String, flag: String = "") = scope.launch {
        val r = store.room(room) ?: return@launch
        queue(r, 14, text.trim().take(20_000), ref, flag)
    }

    /** Something typed into a notification: sent, and the chat counts as read. */
    suspend fun answer(room: String, text: String) {
        send(room, text, "").join()
        store.read(room, now())
        touch(room)
    }

    /** Changes the words of a message of mine, for everybody. Apps that don't know about this show the new words as a message. */
    fun edit(id: String, words: String) = scope.launch {
        val text = words.trim().take(20_000)
        val m = store.message(id)?.takeIf { it.author == me && it.kind == 14 && it.flag != "peek" && it.text != text && text.isNotEmpty() } ?: return@launch
        val r = store.room(m.room) ?: return@launch
        changed(id, me, now(), text)
        out(r, 14, 16, text, id, m.expires, listOf(Tag.custom("shade", listOf("edit"))))
    }
    private fun changed(id: String, author: String, at: Long, text: String) {
        val key = "edit:$id:$author"
        if (at < (store.get(key)?.let { JSONObject(it).optLong("at") } ?: 0) || text.isBlank()) return
        val m = store.message(id)
        if (m == null) store.set(key, JSONObject().put("at", at).put("text", text).toString())
        else if (m.author == author && m.kind == 14 && m.flag != "peek") { store.rewrite(id, text); store.set(key, JSONObject().put("at", at).toString()); touch(m.room) }
    }

    /** Takes a message of mine back. Whoever has it is asked to delete it. */
    fun unsend(id: String) = scope.launch {
        val m = store.message(id)?.takeIf { it.author == me && (it.kind == 14 || it.kind == 15) } ?: return@launch
        val r = store.room(m.room) ?: return@launch
        store.remove(id)
        store.set("taken:$id:$me", "yes")
        if (m.kind == 15) photos.remove(id)
        touch(r.id)
        if (!id.startsWith("new-")) queue(r, 5, "", id)
    }

    /** From now on, new messages in this chat go away after so many seconds, for everybody in it. */
    fun setTimer(room: String, secs: Long) = scope.launch {
        val r = store.room(room) ?: return@launch
        if (timer(room) == secs) return@launch
        wind(room, now(), secs)
        out(r, 14, 17, if (secs == 0L) "Disappearing messages are off" else "New messages disappear after ${span(secs)}", "", 0,
            listOf(Tag.custom("shade", listOf("timer")), Tag.custom("timer", listOf(secs.toString()))), JSONObject().put("timer", secs).toString())
    }
    private fun wind(room: String, at: Long, secs: Long) {
        val last = store.get("timer:$room")?.substringBefore(':')?.toLongOrNull() ?: 0
        if (last <= at) store.set("timer:$room", "$at:${secs.coerceIn(0, 366 * DAY)}")
        touch(room)
    }
    /** The chat's own timer, or else the one in the settings. */
    fun timer(room: String): Long = store.get("timer:$room")?.substringAfter(':')?.toLongOrNull()
        ?: when (settings().optString("fades")) { "A day" -> DAY; "A week" -> 7 * DAY; else -> 0 }
    private fun span(secs: Long): String {
        fun of(n: Long, one: String, many: String) = if (n == 1L) one else "$n $many"
        return if (secs >= 7 * DAY && secs % (7 * DAY) == 0L) of(secs / (7 * DAY), "a week", "weeks") else if (secs >= DAY) of(secs / DAY, "a day", "days")
        else if (secs >= 3600) of(secs / 3600, "an hour", "hours") else of((secs / 60).coerceAtLeast(1), "a minute", "minutes")
    }

    /** Messages with these words in them, the newest first. Peek messages stay unread. */
    fun search(room: String, words: String): JSONObject {
        val find = words.trim().lowercase()
        val cut = settings().optJSONObject("cut")?.optJSONObject(room)
        val hits = if (find.isEmpty()) emptyList() else store.messages(room, 100_000).asReversed().asSequence()
            .filter { it.kind == 14 && it.flag != "peek" && cut?.optBoolean(it.id) != true && it.text.lowercase().contains(find) }.take(200).toList()
        return JSONObject().put("hits", JSONArray(hits.map { JSONObject().put("id", it.id).put("at", it.at).put("from", if (it.author == me) "" else it.author).put("text", it.text) }))
    }
    /** Shows as much of a chat as it takes to include this message. */
    fun dig(id: String) {
        val m = store.message(id) ?: return
        val need = store.since(m) + 60
        if (need > KEEP) { deep[m.room] = need; touch(m.room) }
    }

    /** A peek message has been read: it goes from here, and from the sender's phone. */
    fun peeked(id: String) = scope.launch {
        val m = store.message(id)?.takeIf { it.flag == "peek" && it.author != me } ?: return@launch
        val r = store.room(m.room) ?: return@launch
        store.set("peeked:$id:${r.id}", "yes")
        store.remove(id)
        touch(r.id)
        // In a group the others may not have read it yet
        if (r.members.size == 1) queue(r, 5, "", id, "peeked")
    }

    fun scratched(id: String) = scope.launch { store.clearFlag(id); store.message(id)?.let { touch(it.room) } }

    fun sendPhoto(room: String, uri: Uri, flag: String = "", opened: () -> Unit = {}) = scope.launch(Dispatchers.IO) {
        val r = store.room(room) ?: return@launch
        val id = "new-" + UUID.randomUUID()
        val about = JSONObject()
        try {
            val gif = photos.gif(uri)
            if (gif != null) about.put("type", "image/gif").put("dim", "${gif.width}x${gif.height}")
            photos.save(id, gif?.data ?: photos.prepare(uri))
        } catch (_: Photos.TooBig) { tell("toast") { put("text", "That GIF is too big to send") }; return@launch }
        catch (e: Exception) { tell("toast") { put("text", "Couldn’t open that photo") }; return@launch }
        finally { opened() }
        if (flag.isNotEmpty()) about.put("flag", flag)
        store.add(Message(id, room, me, now(), 15, "", about.toString(), "send", fades(room), flag), null)
        store.owe(id, r.members + me)
        store.set("friend:$room", "yes")
        touch(room)
        push(id)
    }

    fun sendVoice(room: String, clip: Clip) = scope.launch(Dispatchers.IO) {
        val r = store.room(room) ?: return@launch
        val id = "new-" + UUID.randomUUID()
        photos.save(id, clip.data)
        val about = JSONObject().put("type", "audio/mp4").put("secs", clip.secs).put("wave", JSONArray(clip.wave))
        store.add(Message(id, room, me, now(), 15, "", about.toString(), "send", fades(room)), null)
        store.owe(id, r.members + me)
        store.set("friend:$room", "yes")
        touch(room)
        push(id)
    }

    fun react(room: String, message: String, emoji: String) = scope.launch {
        val r = store.room(room) ?: return@launch
        val old = store.reactions(room).filter { it.ref == message && it.author == me }
        old.forEach { store.remove(it.id); queue(r, 5, "", it.id) }
        if (emoji.isNotEmpty()) queue(r, 7, emoji, message)
        touch(room)
    }

    private fun fades(room: String) = timer(room).let { if (it == 0L) 0 else now() + it }

    // Unsigned on purpose: a leaked message cannot be proven to be yours
    private fun rumor(r: Room, kind: Int, content: String, ref: String, at: Long, expires: Long, extra: List<Tag> = emptyList()): UnsignedEvent {
        val tags = r.members.map { Tag.custom("p", listOf(it)) } + extra +
            (if (ref.isNotEmpty()) listOf(Tag.custom("e", listOf(ref))) else emptyList()) +
            (if (r.title.isNotEmpty() && kind == 14) listOf(Tag.custom("subject", listOf(r.title))) else emptyList()) +
            (if (expires > 0) listOf(Tag.custom("expiration", listOf(expires.toString()))) else emptyList())
        return EventBuilder(Kind(kind.toUShort()), content).tags(tags).customCreatedAt(Timestamp.fromSecs(at.toULong()))
            .finalizeUnsigned(PublicKey.parse(me)).ensureId()
    }

    private suspend fun queue(r: Room, kind: Int, content: String, ref: String, flag: String = "") {
        // A peek message nobody reads is gone after a week, from the relays too
        val expires = if (kind != 14) 0 else fades(r.id).let { if (it == 0L && flag == "peek") now() + 7 * DAY else it }
        out(r, kind, kind, content, ref, expires, if (flag.isEmpty()) emptyList() else listOf(Tag.custom("shade", listOf(flag))), flag = flag)
    }
    /** Something that is [kind] on its way and kept as [here] on this phone. Other apps show its [content]. */
    private suspend fun out(r: Room, kind: Int, here: Int, content: String, ref: String, expires: Long, extra: List<Tag>, body: String = content, flag: String = "") {
        val at = now()
        val rumor = rumor(r, kind, content, ref, at, expires, extra)
        val id = rumor.id()!!.toHex()
        store.add(Message(id, r.id, me, at, here, ref, body, "send", expires, flag), rumor.asJson())
        store.owe(id, r.members + me)
        store.set("friend:${r.id}", "yes") // Writing to someone accepts them
        touch(r.id)
        push(id)
    }

    fun retry(id: String) = scope.launch { store.mark(id, "send"); store.message(id)?.let { touch(it.room) }; push(id) }
    private suspend fun flush() = store.waiting().forEach { push(it) }

    private suspend fun push(first: String) {
        var id = first
        val slow = scope.launch { delay(2500); store.message(id)?.let { if (it.mark == "send") { store.mark(it.id, "wait"); touch(it.room) } } }
        try { sending.withLock {
            val m = store.message(id) ?: return
            val r = store.room(m.room) ?: return
            // Changes and the like have no "tap to try again", so they keep trying by themselves for a week
            val shown = m.kind == 14 || m.kind == 15
            fun end(mark: String, why: String? = null) { store.mark(id, if (mark == "fail" && !shown && m.at > now() - 7 * DAY) "wait" else mark); touch(m.room); if (why != null) tell("toast") { put("text", why) } }
            if (!online) return end("wait")
            if (store.raw(id) == null) {
                val about = JSONObject(m.text)
                val info = try { photos.upload(photos.load(id) ?: return, about.optString("type", "image/jpeg"), hosts()) } catch (e: CancellationException) { throw e } catch (e: Exception) {
                    log("Upload: ${e.message}")
                    // Often it works a moment later, so only the fourth try in a row asks for a tap
                    val tries = uploads.merge(id, 1, Int::plus)!!
                    if (tries > 3) { uploads.remove(id); return end("fail") }
                    val again = id
                    scope.launch { delay(tries * 4000L); if (store.message(again)?.mark == "wait") push(again) }
                    return end("wait")
                }
                uploads.remove(id)
                val rumor = rumor(r, 15, info.getString("url"), "", m.at, m.expires, listOf(
                    Tag.custom("file-type", listOf(info.getString("type"))), Tag.custom("encryption-algorithm", listOf("aes-gcm")),
                    Tag.custom("decryption-key", listOf(info.getString("key"))), Tag.custom("decryption-nonce", listOf(info.getString("nonce"))),
                    Tag.custom("x", listOf(info.getString("hash")))
                ) + (if (about.has("dim")) listOf(Tag.custom("dim", listOf(about.getString("dim")))) else emptyList()) + (if (about.has("flag")) listOf(Tag.custom("shade", listOf(about.getString("flag")))) else emptyList()) + if (!about.has("secs")) emptyList() else listOf(
                    Tag.custom("duration", listOf(about.getInt("secs").toString())),
                    Tag.custom("waveform", listOf(about.getJSONArray("wave").join(" ")))
                ))
                about.keys().forEach { info.put(it, about.get(it)) }
                val real = rumor.id()!!.toHex()
                photos.save(real, photos.load(id) ?: return)
                store.settle(id, real, info.toString(), rumor.asJson())
                photos.remove(id)
                id = real
            }
            val rumor = UnsignedEvent.fromJson(store.raw(id) ?: return).ensureId()
            val sign = signer ?: return
            var missing: String? = null
            for (person in store.due(id)) try {
                val relays = inboxOf(person)
                if (relays.isEmpty()) { if (lookup().any { up(it) }) missing = person; continue }
                relays.forEach { if (!up(it)) attach(it) }
                val extra = if (m.expires > 0) listOf(Tag.custom("expiration", listOf(m.expires.toString()))) else emptyList()
                val envelope = nip59MakeGiftWrapAsync(signer = sign, receiverPubkey = PublicKey.parse(person), rumor = rumor, extraTags = extra)
                if (person == me) store.see(envelope.id().toHex())
                if (deliver(envelope, relays).isNotEmpty()) store.paid(id, person)
            } catch (e: CancellationException) { throw e } catch (e: Exception) { log("Send: ${e.message}") }
            // Your own copy may arrive later. Friends matter for "sent".
            val left = store.due(id) - me
            when {
                left.isEmpty() -> end("")
                left.size == 1 && missing == left[0] -> end("fail", "${person(missing).getString("name")} can’t get private messages yet")
                else -> { check(); end(if (online) "fail" else "wait") }
            }
        } } finally { slow.cancel() }
    }

    private fun tidy() = store.expired(now()).forEach { (id, room) -> store.remove(id); photos.remove(id); touch(room) }

    /* ---------- What the screen sees ---------- */

    fun settings(): JSONObject = runCatching { JSONObject(store.get("settings") ?: "{}") }.getOrDefault(JSONObject())
    fun name(room: String): String = settings().optJSONObject("nicks")?.optString(room)?.trim()?.takeIf { it.isNotEmpty() }
        ?: store.room(room)?.title?.takeIf { it.isNotEmpty() } ?: person(store.room(room)?.members?.firstOrNull() ?: room).getString("name")
    fun isRequest(room: String) = store.get("friend:$room") == null && !store.wrote(room, me)

    fun open(room: String) {
        looking = room
        store.read(room, now())
        Alerts.clear(app, room)
        touch(room)
    }

    fun boot(): JSONObject = JSONObject().put("signedIn", signedIn).apply {
        if (!signedIn) return@apply
        val rooms = store.rooms()
        put("news", news() ?: JSONObject.NULL)
        put("calls", Calls.ready()).put("call", Calls.shown() ?: JSONObject.NULL)
        put("me", mine()).put("settings", settings()).put("rooms", JSONArray(rooms.map { room(it) }))
        put("people", JSONArray(rooms.flatMap { it.members }.distinct().map { person(it) }))
        put("net", JSONObject().put("online", online || work == null).put("relays", JSONArray(inbox().map { JSONArray(listOf(it.removePrefix("wss://"), 0)) })))
        lastNet = ""
        meet(rooms.flatMap { it.members })
    }

    private fun room(r: Room): JSONObject {
        val total = store.count(r.id)
        // Trim in blocks, so messages keep their place as new ones come in
        val thread = store.messages(r.id, maxOf(KEEP + total % 100, deep[r.id] ?: 0))
        val moods = store.reactions(r.id).groupBy { it.ref }
        val asking = isRequest(r.id)
        return JSONObject().put("id", r.id).put("title", r.title).put("members", JSONArray(r.members)).put("ask", asking)
            .put("at", thread.lastOrNull()?.at ?: r.created).put("timer", timer(r.id)).put("unread", thread.any { (it.kind != 17 || it.text.startsWith("{\"call\":\"missed\"")) && it.author != me && it.at > r.readAt })
            .put("thread", JSONArray(thread.map { m ->
                val o = JSONObject().put("id", m.id).put("from", if (m.author == me) "" else m.author).put("at", m.at)
                if (m.mark.isNotEmpty()) o.put("mark", m.mark)
                if (m.flag.isNotEmpty()) o.put("flag", m.flag)
                if (m.ref.isNotEmpty()) o.put("re", m.ref)
                moods[m.id]?.let { all -> o.put("mood", (all.lastOrNull { it.author == me } ?: all.last()).text).put("mine", all.lastOrNull { it.author == me }?.text ?: "") }
                if (m.kind == 17) o.put("text", words(m)).put("note", true)
                else if (m.kind != 15) o.put("text", m.text)
                else if (photos.has(m.id)) {
                    val about = JSONObject(m.text)
                    if (about.optString("type").startsWith("audio/")) o.put("voice", JSONObject().put("secs", about.optInt("secs")).put("wave", about.optJSONArray("wave") ?: JSONArray()))
                    else {
                        o.put("photo", true)
                        if (about.optString("type") == "image/gif") o.put("gif", tall(about.optString("dim")))
                    }
                }
                else o.put("text", fileName(m.text)).also { if (!asking) get(m) }
                o
            }))
    }

    /** How high a GIF stands in a chat, where everything is 220 wide. Photos are always square. */
    private fun tall(dim: String): Int {
        val (w, h) = dim.split("x").mapNotNull { it.toIntOrNull()?.takeIf { n -> n in 1..100_000 } }.takeIf { it.size == 2 } ?: return 220
        return (220f * h / w).toInt().coerceIn(110, 330)
    }

    private fun words(m: Message): String {
        val who = if (m.author == me) "You" else name(m.author)
        val about = JSONObject(m.text)
        if (about.has("call")) return when (about.optString("call")) {
            "done" -> "Voice call, " + about.optLong("secs").let { if (it == 1L) "1 second" else if (it < 60) "$it seconds" else if (it < 120) "1 minute" else "${it / 60} minutes" }
            "missed" -> "Missed call"
            "declined" -> "You declined a call"
            "none", "refused" -> "${name(m.room)} didn’t answer"
            else -> "The call didn’t connect"
        }
        return if (!about.has("timer")) "" else if (about.optLong("timer") == 0L) "$who turned off disappearing messages" else "$who set new messages to disappear after ${span(about.optLong("timer"))}"
    }

    fun fileName(about: String) = JSONObject(about).optString("type").let { if (it == "image/gif") "GIF" else if (it.startsWith("image/")) "Photo" else if (it.startsWith("audio/")) "Voice message" else "File" }

    // Only friends' photos and voice messages are downloaded, because a download shows your address to the host
    private fun get(m: Message) {
        if (fileName(m.text) == "File" || !online || !fetching.add(m.id)) return
        scope.launch(Dispatchers.IO) {
            try { photos.save(m.id, photos.download(JSONObject(m.text))); touch(m.room) } catch (e: Exception) { log("Photo: ${e.message}"); delay(60_000); fetching.remove(m.id) }
        }
    }

    private fun touch(room: String) { changed.trySend(room) }
    private suspend fun pushRooms() {
        for (first in changed) {
            delay(25)
            val rooms = linkedSetOf(first)
            while (true) rooms += changed.tryReceive().getOrNull() ?: break
            if (screen == null || !signedIn) continue
            rooms.forEach { id -> store.room(id)?.let { r ->
                runCatching { tell("room") { put("room", room(r)).put("people", JSONArray(r.members.map { person(it) })) } }.onFailure { log("Room: ${it.message}") }
            } }
        }
    }

    fun tell(type: String, fill: JSONObject.() -> Unit) { screen?.invoke(JSONObject().put("t", type).apply(fill)) }
}
