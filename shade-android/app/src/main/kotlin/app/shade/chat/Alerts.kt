/*
 * Background connection and notifications.
 * Based in part on Coop, Copyright (C) 2026 Ren Amamiya & other Coop contributors. Changed for Shade in 2026.
 * GPL-3.0-or-later. See LICENSE.
 */
package app.shade.chat

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.RemoteInput
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.launch
import java.time.LocalTime

object Alerts {
    private const val LOUD = "messages"
    private const val QUIET = "messages_quiet"
    const val LINK = "connection"
    private const val NEWS = "updates"

    fun allowed(context: Context) = NotificationManagerCompat.from(context).areNotificationsEnabled() &&
        (Build.VERSION.SDK_INT < 33 || ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED)

    fun channels(context: Context) = context.getSystemService(NotificationManager::class.java).createNotificationChannels(listOf(
        NotificationChannel(LOUD, "Messages", NotificationManager.IMPORTANCE_HIGH),
        NotificationChannel(QUIET, "Messages without sound", NotificationManager.IMPORTANCE_LOW),
        NotificationChannel(NEWS, "Important updates", NotificationManager.IMPORTANCE_DEFAULT),
        NotificationChannel(LINK, "Connection", NotificationManager.IMPORTANCE_MIN).apply { setShowBadge(false) }
    ))

    /** Says who wrote. What they wrote only shows if you turned that on and the chat's shade is up. */
    fun message(context: Context, room: String, author: String, text: String, kind: Int) {
        if (!allowed(context)) return
        val s = Engine.settings()
        fun on(key: String, normal: Boolean) = s.optJSONObject("on")?.optBoolean(key, normal) ?: normal
        fun has(key: String) = s.optJSONObject(key)?.optBoolean(room) == true
        if (has("blocked") || has("muted") || has("tucked")) return // Hidden chats stay hidden here too
        val group = (Engine.store.room(room)?.members?.size ?: 1) > 1
        val request = Engine.isRequest(room)
        if (request) { if (has("no") || !on("Requests", true) || s.optString("reach") == "Friends only") return }
        else if (!on(if (group) "Groups" else "Messages", true)) return
        val night = on("Night", true) && LocalTime.now().hour.let { it >= 22 || it < 7 }
        val covered = has("shaded") || !on("Preview", false)
        val body = when {
            request -> "Wants to chat with you"
            covered -> "New message"
            else -> (if (group) Engine.name(author) + ": " else "") + if (kind == 15) Engine.fileName(text) else text.take(300)
        }
        val open = Intent(context, MainActivity::class.java).putExtra("room", room).setAction("open:$room").addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val note = NotificationCompat.Builder(context, if (on("Sound", true) && !night) LOUD else QUIET)
            .setSmallIcon(R.drawable.ic_note)
            .setContentTitle(Engine.name(room))
            .setContentText(body)
            .setAutoCancel(true)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setContentIntent(PendingIntent.getActivity(context, room.hashCode(), open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
            .apply { if (!request) addAction(reply(context, room)) } // A stranger is accepted first
            .build()
        try { NotificationManagerCompat.from(context).notify(room, 2, note) } catch (_: SecurityException) {}
    }

    /** Only for updates that people should not put off. */
    fun update(context: Context, text: String) {
        if (!allowed(context)) return
        val open = PendingIntent.getActivity(context, 3, Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE)
        val note = NotificationCompat.Builder(context, NEWS).setSmallIcon(R.drawable.ic_note).setContentTitle("Update Shade").setContentText(text).setAutoCancel(true).setContentIntent(open).build()
        try { NotificationManagerCompat.from(context).notify("update", 3, note) } catch (_: SecurityException) {}
    }

    // On a locked phone, the phone is unlocked first: nobody else writes in your name
    private fun reply(context: Context, room: String): NotificationCompat.Action {
        val to = Intent(context, Answer::class.java).setAction("answer:$room").putExtra("room", room)
        val send = PendingIntent.getBroadcast(context, room.hashCode(), to, PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        return NotificationCompat.Action.Builder(R.drawable.ic_note, "Reply", send).addRemoteInput(RemoteInput.Builder("text").setLabel("Message").build())
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY).setShowsUserInterface(false).setAllowGeneratedReplies(false).setAuthenticationRequired(true).build()
    }

    fun clear(context: Context, room: String) = NotificationManagerCompat.from(context).cancel(room, 2)
    fun clearAll(context: Context) = NotificationManagerCompat.from(context).cancelAll()
}

/** Something typed into a notification. */
class Answer : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val room = intent.getStringExtra("room") ?: return
        val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence("text")?.toString()?.trim().orEmpty()
        Engine.init(context)
        if (!Engine.signedIn) return
        val busy = goAsync()
        Engine.scope.launch { try { if (text.isNotEmpty()) Engine.answer(room, text); Alerts.clear(context, room) } finally { busy.finish() } }
    }
}

/** After the phone restarts, or Shade is updated, start listening again. */
class StartAgain : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        Engine.init(context)
        LinkService.start(context)
    }
}

/** Keeps the relays connected while Shade is closed, so messages arrive without a push server. */
class LinkService : Service() {
    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val note = NotificationCompat.Builder(this, Alerts.LINK)
            .setSmallIcon(R.drawable.ic_note)
            .setContentTitle("Ready for new messages")
            .setOngoing(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
            .build()
        try {
            ServiceCompat.startForeground(this, 1, note, if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING else 0)
        } catch (e: Exception) { Log.w("Shade", "Background connection not allowed", e); stopSelf(); return START_NOT_STICKY }
        Engine.init(this)
        if (!Engine.signedIn) { stopSelf(); return START_NOT_STICKY }
        Engine.scope.launch { Engine.start() }
        return START_STICKY
    }

    companion object {
        fun start(context: Context) {
            if (Engine.signedIn && Alerts.allowed(context)) runCatching { ContextCompat.startForegroundService(context, Intent(context, LinkService::class.java)) }
        }
        fun stop(context: Context) { context.stopService(Intent(context, LinkService::class.java)) }
    }
}
