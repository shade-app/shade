/* Shade. GPL-3.0-or-later. See LICENSE. */
package app.shade.chat

import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import org.json.JSONArray

class Message(
    val id: String,
    val room: String,
    val author: String,
    val at: Long, // Seconds
    val kind: Int, // 14 text, 15 photo, 7 reaction. Only here: 16 a change to a message on its way, 17 a line about the chat itself
    val ref: String, // The message replied or reacted to
    val text: String, // Text, reaction, or the photo's JSON
    val mark: String, // "" sent, "send" on its way, "wait" no connection, "fail" needs a tap
    val expires: Long, // Seconds, or 0
    val flag: String = "", // "peek" goes away once read, "scratch" has to be rubbed clear, "edited"
)

class Room(val id: String, val members: List<String>, val title: String, val created: Long, val readAt: Long)

/** Chats on this phone. Message text, names and settings are encrypted by [Vault]. */
class Store(context: Context, private val vault: Vault) : SQLiteOpenHelper(context, "shade.db", null, 2) {
    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL("CREATE TABLE msg(id TEXT PRIMARY KEY, room TEXT NOT NULL, author TEXT NOT NULL, at INTEGER NOT NULL, kind INTEGER NOT NULL, ref TEXT NOT NULL, body BLOB NOT NULL, raw BLOB, mark TEXT NOT NULL, expires INTEGER NOT NULL, flag TEXT NOT NULL DEFAULT '')")
        db.execSQL("CREATE INDEX msg_room ON msg(room, at)")
        db.execSQL("CREATE INDEX msg_ref ON msg(ref)")
        db.execSQL("CREATE TABLE room(id TEXT PRIMARY KEY, members TEXT NOT NULL, title BLOB NOT NULL, created INTEGER NOT NULL, readAt INTEGER NOT NULL)")
        db.execSQL("CREATE TABLE seen(id TEXT PRIMARY KEY)")
        db.execSQL("CREATE TABLE due(msg TEXT NOT NULL, person TEXT NOT NULL, PRIMARY KEY(msg, person))")
        db.execSQL("CREATE TABLE kv(k TEXT PRIMARY KEY, v BLOB NOT NULL)")
    }

    override fun onUpgrade(db: SQLiteDatabase, from: Int, to: Int) {
        if (from < 2) db.execSQL("ALTER TABLE msg ADD COLUMN flag TEXT NOT NULL DEFAULT ''")
    }

    private fun <T> read(sql: String, vararg args: Any, row: (Cursor) -> T): List<T> =
        readableDatabase.rawQuery(sql, args.map { it.toString() }.toTypedArray()).use { c ->
            buildList { while (c.moveToNext()) add(row(c)) }
        }

    // Settings and other small things
    fun get(key: String): String? = read("SELECT v FROM kv WHERE k=?", key) { vault.openText(it.getBlob(0)) }.firstOrNull()
    fun set(key: String, value: String?) {
        if (value == null) writableDatabase.delete("kv", "k=?", arrayOf(key))
        else writableDatabase.insertWithOnConflict("kv", null, ContentValues().apply { put("k", key); put("v", vault.seal(value)) }, SQLiteDatabase.CONFLICT_REPLACE)
    }

    // Envelopes already opened
    fun seen(id: String) = read("SELECT 1 FROM seen WHERE id=?", id) { true }.isNotEmpty()
    fun see(id: String) = writableDatabase.execSQL("INSERT OR IGNORE INTO seen VALUES(?)", arrayOf(id))

    // Rooms
    private fun room(c: Cursor) = Room(c.getString(0), JSONArray(c.getString(1)).let { a -> List(a.length()) { a.getString(it) } }, vault.openText(c.getBlob(2)), c.getLong(3), c.getLong(4))
    fun rooms() = read("SELECT * FROM room") { room(it) }
    fun room(id: String) = read("SELECT * FROM room WHERE id=?", id) { room(it) }.firstOrNull()
    fun addRoom(id: String, members: List<String>, title: String, at: Long) {
        writableDatabase.insertWithOnConflict("room", null, ContentValues().apply {
            put("id", id); put("members", JSONArray(members).toString()); put("title", vault.seal(title)); put("created", at); put("readAt", 0)
        }, SQLiteDatabase.CONFLICT_IGNORE)
    }
    fun rename(id: String, title: String) = writableDatabase.execSQL("UPDATE room SET title=? WHERE id=?", arrayOf(vault.seal(title), id))
    fun read(id: String, at: Long) = writableDatabase.execSQL("UPDATE room SET readAt=MAX(readAt,?) WHERE id=?", arrayOf(at, id))

    // Messages
    private fun message(c: Cursor) = Message(c.getString(0), c.getString(1), c.getString(2), c.getLong(3), c.getInt(4), c.getString(5), vault.openText(c.getBlob(6)), c.getString(7), c.getLong(8), c.getString(9))
    private val columns = "id,room,author,at,kind,ref,body,mark,expires,flag"
    fun messages(room: String, limit: Int): List<Message> =
        read("SELECT $columns FROM msg WHERE room=? AND kind IN (14,15,17) ORDER BY at DESC, rowid DESC LIMIT $limit", room) { message(it) }.reversed()
    fun reactions(room: String) = read("SELECT $columns FROM msg WHERE room=? AND kind=7 ORDER BY at", room) { message(it) }
    fun count(room: String) = read("SELECT COUNT(*) FROM msg WHERE room=? AND kind IN (14,15,17)", room) { it.getInt(0) }.first()
    /** How many messages there are from this one to the newest. */
    fun since(m: Message) = read("SELECT COUNT(*) FROM msg WHERE room=? AND at>=? AND kind IN (14,15,17)", m.room, m.at) { it.getInt(0) }.first()
    fun rewrite(id: String, text: String) = writableDatabase.execSQL("UPDATE msg SET body=?, flag='edited' WHERE id=?", arrayOf(vault.seal(text), id))
    fun message(id: String) = read("SELECT $columns FROM msg WHERE id=?", id) { message(it) }.firstOrNull()
    fun raw(id: String) = read("SELECT raw FROM msg WHERE id=? AND raw IS NOT NULL", id) { vault.openText(it.getBlob(0)) }.firstOrNull()
    fun wrote(room: String, me: String) = read("SELECT 1 FROM msg WHERE room=? AND author=? LIMIT 1", room, me) { true }.isNotEmpty()

    /** False if it was already here. */
    fun add(m: Message, raw: String?): Boolean = writableDatabase.insertWithOnConflict("msg", null, ContentValues().apply {
        put("id", m.id); put("room", m.room); put("author", m.author); put("at", m.at); put("kind", m.kind); put("ref", m.ref)
        put("body", vault.seal(m.text)); put("raw", raw?.let { vault.seal(it) }); put("mark", m.mark); put("expires", m.expires); put("flag", m.flag)
    }, SQLiteDatabase.CONFLICT_IGNORE) != -1L
    fun mark(id: String, mark: String) = writableDatabase.execSQL("UPDATE msg SET mark=? WHERE id=?", arrayOf(mark, id))

    fun clearFlag(id: String) = writableDatabase.execSQL("UPDATE msg SET flag='' WHERE id=?", arrayOf(id))

    /** A photo gets its real id once it is uploaded. Nobody else has seen the old one. */
    fun settle(old: String, id: String, text: String, raw: String) = tx {
        execSQL("UPDATE msg SET id=?, body=?, raw=? WHERE id=?", arrayOf(id, vault.seal(text), vault.seal(raw), old))
        execSQL("UPDATE due SET msg=? WHERE msg=?", arrayOf(id, old))
        execSQL("UPDATE msg SET ref=? WHERE ref=?", arrayOf(id, old))
    }
    fun remove(id: String) = tx {
        delete("msg", "id=? OR (kind IN (7,16) AND ref=?)", arrayOf(id, id))
        delete("kv", "k LIKE ? || '%'", arrayOf("edit:$id:"))
        delete("due", "msg=?", arrayOf(id))
    }
    fun expired(now: Long) = read("SELECT id, room FROM msg WHERE expires>0 AND expires<=?", now) { it.getString(0) to it.getString(1) }

    // People who have not been sent a message yet
    fun owe(msg: String, people: Collection<String>) = tx { people.forEach { execSQL("INSERT OR IGNORE INTO due VALUES(?,?)", arrayOf(msg, it)) } }
    fun due(msg: String) = read("SELECT person FROM due WHERE msg=?", msg) { it.getString(0) }
    fun paid(msg: String, person: String) { writableDatabase.delete("due", "msg=? AND person=?", arrayOf(msg, person)) }
    fun waiting() = read("SELECT DISTINCT m.id FROM due d JOIN msg m ON m.id=d.msg WHERE m.mark<>'fail' ORDER BY m.at") { it.getString(0) }

    fun wipe() = tx { listOf("msg", "room", "seen", "due", "kv").forEach { delete(it, null, null) } }

    private fun tx(block: SQLiteDatabase.() -> Unit) = writableDatabase.run {
        beginTransaction()
        try { block(); setTransactionSuccessful() } finally { endTransaction() }
    }
}
