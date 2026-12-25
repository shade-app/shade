//! Chats on this computer. Message text, names and settings are encrypted by the vault.
use super::vault::{Res, Vault};
use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use std::{path::Path, sync::{Mutex, MutexGuard}};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Message {
    pub id: String,
    pub room: String,
    pub author: String,
    /// Seconds
    pub at: i64,
    /// 14 text, 15 photo or voice, 7 reaction. Only here: 16 an edit on its way, 17 a line about the chat itself
    pub kind: u16,
    /// The message replied or reacted to
    pub re: String,
    /// Text, reaction, or the photo's JSON
    pub text: String,
    /// "" sent, "send" on its way, "wait" no connection, "fail" needs a click
    pub mark: String,
    /// Seconds, or 0
    pub expires: i64,
    /// "peek" goes away once read, "scratch" has to be rubbed clear, "edited" was changed later
    pub flag: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Room { pub id: String, pub members: Vec<String>, pub title: String, pub created: i64, pub read_at: i64 }

pub struct Store { db: Mutex<Connection>, vault: Vault }

const COLUMNS: &str = "id,room,author,at,kind,ref,body,mark,expires,flag";

impl Store {
    pub fn open(file: &Path, vault: Vault) -> Res<Self> {
        let db = Connection::open(file)?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;
            CREATE TABLE IF NOT EXISTS msg(id TEXT PRIMARY KEY, room TEXT NOT NULL, author TEXT NOT NULL, at INTEGER NOT NULL, kind INTEGER NOT NULL, ref TEXT NOT NULL, body BLOB NOT NULL, raw BLOB, mark TEXT NOT NULL, expires INTEGER NOT NULL, flag TEXT NOT NULL DEFAULT '');
            CREATE INDEX IF NOT EXISTS msg_room ON msg(room, at);
            CREATE INDEX IF NOT EXISTS msg_ref ON msg(ref);
            CREATE TABLE IF NOT EXISTS room(id TEXT PRIMARY KEY, members TEXT NOT NULL, title BLOB NOT NULL, created INTEGER NOT NULL, readAt INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS seen(id TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS due(msg TEXT NOT NULL, person TEXT NOT NULL, PRIMARY KEY(msg, person));
            CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v BLOB NOT NULL);")?;
        Ok(Self { db: Mutex::new(db), vault })
    }

    fn db(&self) -> MutexGuard<'_, Connection> { self.db.lock().unwrap_or_else(|e| e.into_inner()) }
    // A full or broken disk is worth a line in the log, but must not take the whole app down
    fn run(&self, sql: &str, with: impl Params) -> usize {
        self.db().prepare_cached(sql).and_then(|mut s| s.execute(with)).unwrap_or_else(|e| { eprintln!("Shade could not save: {e}"); 0 })
    }
    fn rows<T>(&self, sql: &str, with: impl Params, mut row: impl FnMut(&Row) -> Res<T>) -> Vec<T> {
        let db = self.db();
        let found = db.prepare_cached(sql).and_then(|mut s| s.query_map(with, |r| Ok(row(r)))?.collect::<Result<Vec<_>, _>>());
        found.unwrap_or_else(|e| { eprintln!("Shade could not read: {e}"); vec![] }).into_iter().filter_map(Result::ok).collect()
    }
    fn tx(&self, work: impl FnOnce(&rusqlite::Transaction) -> rusqlite::Result<()>) {
        let mut db = self.db();
        let done = db.transaction().and_then(|t| { work(&t)?; t.commit() });
        if let Err(e) = done { eprintln!("Shade could not save: {e}") }
    }

    // Settings and other small things
    pub fn get(&self, key: &str) -> Option<String> { self.rows("SELECT v FROM kv WHERE k=?", [key], |r| self.vault.text(&r.get::<_, Vec<u8>>(0)?)).pop() }
    pub fn has(&self, key: &str) -> bool { !self.rows("SELECT 1 FROM kv WHERE k=?", [key], |_| Ok(())).is_empty() }
    pub fn set(&self, key: &str, value: &str) { self.run("INSERT OR REPLACE INTO kv VALUES(?,?)", params![key, self.vault.seal(value.as_bytes())]); }
    pub fn unset(&self, key: &str) { self.run("DELETE FROM kv WHERE k=?", [key]); }

    // Envelopes already opened
    pub fn seen(&self, id: &str) -> bool { !self.rows("SELECT 1 FROM seen WHERE id=?", [id], |_| Ok(())).is_empty() }
    pub fn see(&self, id: &str) { self.run("INSERT OR IGNORE INTO seen VALUES(?)", [id]); }

    // Rooms
    fn to_room(&self, r: &Row) -> Res<Room> {
        Ok(Room { id: r.get(0)?, members: serde_json::from_str(&r.get::<_, String>(1)?)?, title: self.vault.text(&r.get::<_, Vec<u8>>(2)?)?, created: r.get(3)?, read_at: r.get(4)? })
    }
    pub fn rooms(&self) -> Vec<Room> { self.rows("SELECT * FROM room", [], |r| self.to_room(r)) }
    pub fn room(&self, id: &str) -> Option<Room> { self.rows("SELECT * FROM room WHERE id=?", [id], |r| self.to_room(r)).pop() }
    pub fn add_room(&self, id: &str, members: &[String], title: &str, at: i64) {
        self.run("INSERT OR IGNORE INTO room VALUES(?,?,?,?,0)", params![id, serde_json::json!(members).to_string(), self.vault.seal(title.as_bytes()), at]);
    }
    pub fn rename(&self, id: &str, title: &str) { self.run("UPDATE room SET title=? WHERE id=?", params![self.vault.seal(title.as_bytes()), id]); }
    pub fn read(&self, id: &str, at: i64) { self.run("UPDATE room SET readAt=MAX(readAt,?) WHERE id=?", params![at, id]); }

    // Messages
    fn to_message(&self, r: &Row) -> Res<Message> {
        Ok(Message { id: r.get(0)?, room: r.get(1)?, author: r.get(2)?, at: r.get(3)?, kind: r.get(4)?, re: r.get(5)?, text: self.vault.text(&r.get::<_, Vec<u8>>(6)?)?, mark: r.get(7)?, expires: r.get(8)?, flag: r.get(9)? })
    }
    fn list(&self, rest: &str, with: impl Params) -> Vec<Message> { self.rows(&format!("SELECT {COLUMNS} FROM msg {rest}"), with, |r| self.to_message(r)) }
    /// The newest ones, oldest first.
    pub fn messages(&self, room: &str, limit: usize) -> Vec<Message> {
        let mut all = self.list("WHERE room=? AND kind IN (14,15,17) ORDER BY at DESC, rowid DESC LIMIT ?", params![room, limit as i64]);
        all.reverse();
        all
    }
    /// How many messages there are from this one to the newest.
    pub fn since(&self, m: &Message) -> usize { self.rows("SELECT COUNT(*) FROM msg WHERE room=? AND at>=? AND kind IN (14,15,17)", params![m.room, m.at], |r| Ok(r.get::<_, i64>(0)? as usize)).pop().unwrap_or(0) }
    pub fn rewrite(&self, id: &str, text: &str) { self.run("UPDATE msg SET body=?, flag='edited' WHERE id=?", params![self.vault.seal(text.as_bytes()), id]); }
    pub fn reactions(&self, room: &str) -> Vec<Message> { self.list("WHERE room=? AND kind=7 ORDER BY at, rowid", [room]) }
    pub fn message(&self, id: &str) -> Option<Message> { self.list("WHERE id=?", [id]).pop() }
    pub fn raw(&self, id: &str) -> Option<String> { self.rows("SELECT raw FROM msg WHERE id=? AND raw IS NOT NULL", [id], |r| self.vault.text(&r.get::<_, Vec<u8>>(0)?)).pop() }
    pub fn wrote(&self, room: &str, me: &str) -> bool { !self.rows("SELECT 1 FROM msg WHERE room=? AND author=? LIMIT 1", [room, me], |_| Ok(())).is_empty() }
    /// False if it was already here.
    pub fn add(&self, m: &Message, raw: Option<&str>) -> bool {
        self.run("INSERT OR IGNORE INTO msg(id,room,author,at,kind,ref,body,raw,mark,expires,flag) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            params![m.id, m.room, m.author, m.at, m.kind, m.re, self.vault.seal(m.text.as_bytes()), raw.map(|r| self.vault.seal(r.as_bytes())), m.mark, m.expires, m.flag]) > 0
    }
    pub fn mark(&self, id: &str, mark: &str) { self.run("UPDATE msg SET mark=? WHERE id=?", [mark, id]); }
    pub fn clear_flag(&self, id: &str) { self.run("UPDATE msg SET flag='' WHERE id=?", [id]); }
    /// A photo gets its real id once it is uploaded. Nobody else has seen the old one.
    pub fn settle(&self, old: &str, id: &str, text: &str, raw: &str) {
        self.tx(|t| {
            t.execute("UPDATE msg SET id=?, body=?, raw=? WHERE id=?", params![id, self.vault.seal(text.as_bytes()), self.vault.seal(raw.as_bytes()), old])?;
            t.execute("UPDATE due SET msg=? WHERE msg=?", [id, old])?;
            t.execute("UPDATE msg SET ref=? WHERE ref=?", [id, old])?;
            Ok(())
        });
    }
    pub fn remove(&self, id: &str) {
        self.tx(|t| { t.execute("DELETE FROM msg WHERE id=?1 OR (kind IN (7,16) AND ref=?1)", [id])?; t.execute("DELETE FROM due WHERE msg=?", [id])?; t.execute("DELETE FROM kv WHERE k LIKE ? || '%'", [format!("edit:{id}:")])?; Ok(()) });
    }
    pub fn expired(&self, now: i64) -> Vec<(String, String)> { self.rows("SELECT id, room FROM msg WHERE expires>0 AND expires<=?", [now], |r| Ok((r.get(0)?, r.get(1)?))) }

    // People who have not been sent a message yet
    pub fn owe(&self, msg: &str, people: &[String]) { self.tx(|t| { for p in people { t.execute("INSERT OR IGNORE INTO due VALUES(?,?)", [msg, p])?; } Ok(()) }); }
    pub fn due(&self, msg: &str) -> Vec<String> { self.rows("SELECT person FROM due WHERE msg=?", [msg], |r| Ok(r.get(0)?)) }
    pub fn paid(&self, msg: &str, person: &str) { self.run("DELETE FROM due WHERE msg=? AND person=?", [msg, person]); }
    pub fn waiting(&self) -> Vec<String> { self.rows("SELECT DISTINCT m.id FROM due d JOIN msg m ON m.id=d.msg WHERE m.mark<>'fail' ORDER BY m.at", [], |r| Ok(r.get(0)?)) }

    /// Signing out leaves nothing behind.
    pub fn wipe(&self) {
        let db = self.db();
        if let Err(e) = db.execute_batch("DELETE FROM msg; DELETE FROM room; DELETE FROM seen; DELETE FROM due; DELETE FROM kv; VACUUM;") { eprintln!("Shade could not clear its storage: {e}") }
        let _: Option<i64> = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0)).optional().unwrap_or(None);
    }
}
