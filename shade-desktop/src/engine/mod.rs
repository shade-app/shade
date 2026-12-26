//! Shade: private chat over Nostr. Accounts, friends and messages.
//!
//! Copyright (C) 2026 Shade contributors. A Rust version of the engine in Shade for Android, which is
//! based in part on Coop, Copyright (C) 2026 Ren Amamiya & other Coop contributors
//! (https://git.reya.info/reya/coop-mobile). GPL-3.0-or-later.
pub mod calls;
pub mod news;
pub mod photos;
pub mod store;
pub mod vault;

use nostr_sdk::prelude::{Client, ClientNotification, Event, EventBuilder, Filter, FinalizeEvent, FinalizeUnsignedEvent, Keys, Kind, Nip44, PublicKey, RelayMessage, RelayStatus, RelayUrl, ReqTarget, SignerAuthenticator, StreamExt, SubscriptionId, Tag, Timestamp, ToBech32, UnsignedEvent, FromBech32, Nip19Profile};
use nostr::nips::nip59::GiftWrapBuilder;
use photos::Photos;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeSet, HashMap, HashSet}, num::NonZeroUsize, path::{Path, PathBuf}, sync::{Arc, Mutex, MutexGuard, atomic::{AtomicBool, AtomicI64, Ordering::SeqCst}}, time::{Duration, SystemTime, UNIX_EPOCH}};
use store::{Message, Room, Store};
use tokio::{runtime::Handle, sync::mpsc, task::JoinHandle, time::sleep};
use vault::{Res, Vault, random};

// Where people publish their name and which relays they read
const LOOKUP: [&str; 5] = ["wss://relay.primal.net", "wss://relay.nostr.net", "wss://relay.ditto.pub", "wss://user.kindpag.es", "wss://indexer.coracle.social"];
const INBOX: [&str; 3] = ["wss://nos.lol", "wss://relay.primal.net", "wss://offchain.pub"];
/// Relays Shade used to pick that have closed or stopped answering. Accounts still on them are moved.
const CLOSED: [&str; 2] = ["wss://nip17.com", "wss://auth.nostr1.com"];
/// These take scrambled files. Many others only take what they recognise as a photo.
const PHOTO_HOSTS: [&str; 4] = ["https://blossom.ditto.pub", "https://blossom.data.haus", "https://nostr.download", "https://files.sovbit.host"];
/// Messages shown per chat
const KEEP: usize = 500;
const DAY: i64 = 86_400;

pub fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
pub fn sha256(data: &[u8]) -> String { hex::encode(Sha256::digest(data)) }
fn strings(list: &[&str]) -> Vec<String> { list.iter().map(|s| s.to_string()).collect() }
fn hold<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
fn trim(url: &RelayUrl) -> String { url.to_string().trim_end_matches('/').into() }

/// Where to keep things and whom to talk to.
pub struct Setup { pub folder: PathBuf, pub vault: Vault, pub lookup: Vec<String>, pub inbox: Vec<String>, pub hosts: Vec<String>, /// Who may tell about new versions
    pub news: String, /// Where calls get their login. Empty turns calls off
    pub calls: String, pub test: bool }

impl Setup {
    /// The real thing: this Mac's Application Support folder, its Keychain, and public relays.
    pub fn real() -> Res<Self> {
        let folder = PathBuf::from(std::env::var_os("HOME").ok_or("No home folder")?).join("Library/Application Support/Shade");
        let fresh = !folder.join("shade.db").exists();
        Ok(Self { folder, vault: Vault::from_keychain(fresh)?, lookup: strings(&LOOKUP), inbox: strings(&INBOX), hosts: strings(&PHOTO_HOSTS), news: news::KEY.into(), calls: calls::LOGIN.into(), test: false })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Person { pub id: String, pub name: String, pub face: u32 }
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mine { pub id: String, pub npub: String, pub name: String, pub face: u32, pub saved: bool }
#[derive(Clone, Debug, PartialEq)]
pub enum Body { Text(String), Photo, /// How high it stands when it is 220 wide
    Gif(u32), Voice { secs: u32, wave: Vec<u8> }, /// Something about the chat itself, in words
    Note(String) }
#[derive(Clone, Debug, PartialEq)]
pub struct Line { pub id: String, pub mine: bool, pub from: String, pub at: i64, pub mark: String, pub flag: String, pub re: String, pub body: Body, pub mood: String, pub my_mood: String }
#[derive(Clone, Debug, PartialEq)]
pub struct Chat { pub id: String, pub title: String, pub members: Vec<Person>, pub asking: bool, pub at: i64, pub unread: bool, pub thread: Vec<Line>, /// New messages go away after this many seconds. 0 is never
    pub timer: i64 }
/// One message that has the words somebody is looking for.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit { pub id: String, pub at: i64, pub who: String, pub text: String }
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Net { pub online: bool, pub relays: Vec<(String, bool)> }

/// What the screen hears about.
#[derive(Clone, Debug)]
pub enum Update { Chat(Box<Chat>), Me(Mine), Person(Person), Net(Net), News(Option<news::News>), Call(Option<calls::Call>), Toast(String), Alert { room: String, title: String, text: String } }

/// One account on this computer. Cheap to clone.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

pub struct Inner {
    pub store: Store,
    pub photos: Photos,
    setup: Setup,
    pub(crate) run: Handle,
    out: mpsc::UnboundedSender<Update>,
    changed: mpsc::UnboundedSender<String>,
    online: AtomicBool,
    live: Mutex<Live>,
    /// The chat being looked at right now
    looking: Mutex<Option<String>>,
    checking: tokio::sync::Mutex<()>,
    turn: tokio::sync::Mutex<()>,
    sending: tokio::sync::Mutex<()>,
    inboxes: Mutex<HashMap<String, (i64, Vec<String>)>>,
    asked: Mutex<HashMap<String, i64>>,
    fetching: Mutex<HashSet<String>>,
    /// Chats where more than the newest messages are shown, because an old one was looked up
    deep: Mutex<HashMap<String, usize>>,
    /// Per inbox relay: when to ask again, and how long to wait after that. 0 once it has answered
    heard: Mutex<HashMap<String, (i64, i64)>>,
    last_net: Mutex<Option<Net>>,
    /// Failed uploads in a row, for each message
    uploads: Mutex<HashMap<String, u32>>,
    /// When to look for a new version again
    news_due: AtomicI64,
    calls: calls::Calls,
}

#[derive(Default)]
struct Live { me: String, keys: Option<Keys>, client: Option<Client>, work: Vec<JoinHandle<()>> }

enum Mail { Envelope(Box<Event>), CaughtUp(String) }

impl std::ops::Deref for Engine { type Target = Inner; fn deref(&self) -> &Inner { &self.0 } }

impl Engine {
    /// Opens the storage. Nothing is sent or fetched before `start`.
    pub fn open(setup: Setup, run: Handle) -> Res<(Self, mpsc::UnboundedReceiver<Update>)> {
        std::fs::create_dir_all(&setup.folder)?;
        #[cfg(unix)]
        std::fs::set_permissions(&setup.folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        // Two encryption libraries are built in, and without a choice the first secure connection panics
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let store = Store::open(&setup.folder.join("shade.db"), setup.vault.clone())?;
        let photos = Photos::new(setup.folder.join("photos"), setup.vault.clone())?;
        // Only when the settings can be read, or every background would look unused
        if let Some(s) = store.get("settings") { photos.tidy_walls(&s); }
        let (out, updates) = mpsc::unbounded_channel();
        let (changed, changes) = mpsc::unbounded_channel();
        let live = Live { me: store.get("me").unwrap_or_default(), ..Default::default() };
        let engine = Self(Arc::new(Inner {
            store, photos, setup, run, out, changed, online: false.into(), live: live.into(), looking: None.into(), checking: Default::default(), turn: Default::default(), sending: Default::default(),
            inboxes: Default::default(), asked: Default::default(), fetching: Default::default(), deep: Default::default(), heard: Default::default(), last_net: Default::default(), uploads: Default::default(), news_due: Default::default(), calls: Default::default(),
        }));
        engine.go(|e| e.push_chats(changes));
        Ok((engine, updates))
    }

    fn go<F: Future<Output = ()> + Send + 'static>(&self, work: impl FnOnce(Engine) -> F) -> JoinHandle<()> { self.run.spawn(work(self.clone())) }
    fn tell(&self, update: Update) { let _ = self.out.send(update); }
    fn toast(&self, text: impl Into<String>) { self.tell(Update::Toast(text.into())) }
    fn touch(&self, room: &str) { let _ = self.changed.send(room.into()); }
    fn log(&self, text: impl std::fmt::Display) { if self.setup.test { eprintln!("engine: {text}") } }
    pub fn me(&self) -> String { hold(&self.live).me.clone() }
    pub fn signed_in(&self) -> bool { !hold(&self.live).me.is_empty() }
    pub fn online(&self) -> bool { self.online.load(SeqCst) }
    fn client(&self) -> Option<Client> { hold(&self.live).client.clone() }
    fn keys(&self) -> Option<Keys> { hold(&self.live).keys.clone() }
    fn lookup(&self) -> &[String] { &self.setup.lookup }
    pub fn inbox(&self) -> Vec<String> { self.store.get("inbox").and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_else(|| self.setup.inbox.clone()) }
    fn everywhere(&self) -> BTreeSet<String> { self.lookup().iter().cloned().chain(self.inbox()).collect() }

    /* ---------- Account ---------- */

    pub async fn create(&self, name: &str, face: u32) -> Res<()> {
        let keys = Keys::generate();
        self.store.set("mine", &json!({"name": clean(name), "face": face}).to_string());
        self.store.set("inbox", &json!(self.setup.inbox).to_string());
        self.enter(keys).await?;
        self.publish_soon(&["profile", "relays"]);
        Ok(())
    }
    pub async fn sign_in(&self, secret: &str) -> Res<()> {
        let keys = Keys::parse(secret.trim())?;
        self.store.set("arriving", "yes");
        self.store.set("saved", "yes"); // Whoever types a key in has it somewhere
        self.enter(keys).await
    }
    async fn enter(&self, keys: Keys) -> Res<()> {
        let me = keys.public_key().to_hex();
        self.store.set("secret", &keys.secret_key().to_bech32()?);
        self.store.set("me", &me);
        hold(&self.live).me = me;
        self.start().await;
        Ok(())
    }
    /// The private key, only for its owner to keep safe.
    pub fn secret(&self) -> Option<String> { self.store.get("secret") }
    pub fn set_saved(&self) { self.store.set("saved", "yes"); self.tell(Update::Me(self.mine())); }

    pub async fn sign_out(&self) {
        let _turn = self.turn.lock().await;
        self.stop_work().await;
        hold(&self.live).me.clear();
        self.store.wipe();
        self.photos.wipe();
        hold(&self.inboxes).clear();
        hold(&self.asked).clear();
        hold(&self.fetching).clear();
        hold(&self.deep).clear();
        *hold(&self.last_net) = None;
        self.news_due.store(0, SeqCst);
    }
    async fn stop_work(&self) {
        self.drop_call().await;
        let (work, client) = { let mut l = hold(&self.live); l.keys = None; (std::mem::take(&mut l.work), l.client.take()) };
        for w in &work { w.abort(); }
        for w in work { let _ = w.await; }
        let _busy = self.sending.lock().await; // A message on its way must not write into cleared storage
        if let Some(c) = client { c.shutdown().await; }
        self.online.store(false, SeqCst);
    }
    /// Lets go of the network, for when the app closes.
    pub async fn stop(&self) { let _turn = self.turn.lock().await; self.stop_work().await; }

    /// Safe to call again and again.
    pub async fn start(&self) {
        let _turn = self.turn.lock().await;
        if !self.signed_in() || self.client().is_some() { return; }
        let Some(keys) = self.store.get("secret").and_then(|s| Keys::parse(&s).ok()) else { return };
        let client = Client::builder().authenticator(SignerAuthenticator::new(keys.clone())).verify_subscriptions(false)
            .notification_channel_size(NonZeroUsize::new(16_384).expect("not zero")).build();
        { let mut l = hold(&self.live); l.keys = Some(keys); l.client = Some(client.clone()); }
        if let Some(better) = moved(&self.inbox(), &self.setup.inbox) {
            self.store.set("inbox", &json!(better).to_string());
            self.store.set("publish:relays", "yes"); // Goes out as soon as a relay is up
        }
        hold(&self.heard).clear();
        let notes = client.notifications(); // Before connecting: whatever arrives with nobody listening is lost
        let (mail, letters) = mpsc::unbounded_channel();
        let work = vec![
            self.go(|e| e.listen(notes, mail)),
            self.go(|e| e.unwrap_all(letters)),
            self.go(|e| async move {
                for url in e.everywhere() { e.attach(&url).await; }
                e.subscribe();
                for turn in 1u64.. {
                    e.check(false).await;
                    e.tidy();
                    e.seek_news();
                    // Edits and the like have no "try again" to click, so they try again by themselves
                    if turn % 40 == 0 && e.online() { for id in e.store.waiting() { e.push(id).await; } }
                    sleep(Duration::from_secs(3)).await;
                }
            }),
            self.go(|e| async move { if e.store.has("arriving") { e.arrive().await } }),
        ];
        hold(&self.live).work = work;
    }

    // Someone signing in may already have a name and relays. Look before publishing anything.
    async fn arrive(self) {
        while !self.any_up(self.lookup()).await { sleep(Duration::from_secs(1)).await; }
        let found = self.fetch(&[self.me()], &[0, 10050], self.lookup()).await;
        if let Some(event) = newest(&found, 0) {
            self.store.set("profile", &event.content);
            let (name, face) = profile(&event.content);
            self.store.set("mine", &json!({"name": name, "face": face}).to_string());
        }
        let mut relays = newest(&found, 10050).map(relays_in).unwrap_or_default();
        if let Some(better) = moved(&relays, &self.setup.inbox) { relays = better; self.store.set("publish:relays", "yes"); }
        self.store.set("inbox", &json!(if relays.is_empty() { self.inbox() } else { relays.clone() }).to_string());
        self.store.unset("arriving");
        if relays.is_empty() { self.publish_soon(&["relays"]) } else {
            for url in &relays { self.attach(url).await; }
            self.subscribe();
            if self.store.has("publish:relays") { self.publish_soon(&[]); }
        }
        self.tell(Update::Me(self.mine()));
    }

    pub fn set_me(&self, name: &str, face: u32) {
        self.store.set("mine", &json!({"name": clean(name), "face": face}).to_string());
        self.publish_soon(&["profile"]);
        self.tell(Update::Me(self.mine()));
    }

    pub async fn set_relays(&self, relays: &[String]) {
        let mut safe: Vec<String> = vec![];
        for r in relays.iter().filter_map(|r| RelayUrl::parse(r).ok()).map(|r| trim(&r)) { if !safe.contains(&r) { safe.push(r); } }
        if safe.is_empty() { return; }
        let gone: Vec<String> = self.inbox().into_iter().filter(|r| !safe.contains(r) && !self.lookup().contains(r)).collect();
        self.store.set("inbox", &json!(safe).to_string());
        if let Some(c) = self.client() { for url in &gone { let _ = c.remove_relay(url.as_str()).force().await; } }
        for url in &safe { self.attach(url).await; }
        self.subscribe();
        self.publish_soon(&["relays"]);
        self.check(true).await;
    }

    // What is public: name, picture number, and which relays to write to. Friends are never published.
    fn publish_soon(&self, what: &[&str]) {
        for w in what { self.store.set(&format!("publish:{w}"), "yes"); }
        self.go(|e| async move { if let Err(p) = e.publish().await { e.log(format!("Publish: {p}")) } });
    }
    async fn publish(&self) -> Res<()> {
        let Some(keys) = self.keys() else { return Ok(()) };
        if self.store.has("arriving") { return Ok(()); }
        if self.store.has("publish:relays") {
            let private = EventBuilder::new(Kind::from(10050), "").tags(self.inbox().iter().map(|r| Tag::custom("relay", [r]))).finalize(&keys)?;
            let open = EventBuilder::new(Kind::from(10002), "").tags(self.lookup().iter().take(3).map(|r| Tag::custom("r", [r]))).finalize(&keys)?;
            if !self.deliver(&private, self.lookup()).await.is_empty() && !self.deliver(&open, self.lookup()).await.is_empty() { self.store.unset("publish:relays"); }
        }
        if self.store.has("publish:profile") {
            let mine = self.mine();
            // Keep whatever other apps have put there
            let mut all: Map<String, Value> = self.store.get("profile").and_then(|p| serde_json::from_str(&p).ok()).unwrap_or_default();
            all.insert("name".into(), json!(mine.name));
            all.insert("display_name".into(), json!(mine.name));
            all.insert("shade".into(), json!(mine.face));
            let all = Value::Object(all).to_string();
            let event = EventBuilder::new(Kind::Metadata, &all).finalize(&keys)?;
            if !self.deliver(&event, self.lookup()).await.is_empty() { self.store.set("profile", &all); self.store.unset("publish:profile"); }
        }
        Ok(())
    }

    /* ---------- Relays ---------- */

    async fn attach(&self, url: &str) {
        let Some(c) = self.client() else { return };
        if let Err(p) = c.add_relay(url).and_connect().await { self.log(format!("Relay {url}: {p}")) }
    }
    async fn up(&self, url: &str) -> bool {
        let Some(c) = self.client() else { return false };
        matches!(c.relay(url).await, Ok(Some(r)) if r.status() == RelayStatus::Connected)
    }
    async fn any_up(&self, urls: &[String]) -> bool { for u in urls { if self.up(u).await { return true; } } false }

    async fn check(&self, force: bool) {
        let _one = self.checking.lock().await; // One at a time, or an older answer could replace a newer one
        if self.client().is_none() { return; }
        let mut relays = vec![];
        for url in self.inbox() { let up = self.up(&url).await; relays.push((url, up)); }
        let online = relays.iter().any(|r| r.1) || self.any_up(self.lookup()).await;
        let came = online && !self.online.swap(online, SeqCst);
        let net = Net { online, relays: relays.iter().map(|(u, up)| (u.trim_start_matches("wss://").into(), *up)).collect() };
        let new = { let mut last = hold(&self.last_net); let new = force || last.as_ref() != Some(&net); *last = Some(net.clone()); new };
        if new { self.tell(Update::Net(net)); }
        if came { self.go(|e| async move { let _ = e.publish().await; for id in e.store.waiting() { e.push(id).await; } for r in e.store.rooms() { e.touch(&r.id); } }); }
        // Connected is not enough. A relay that never answers our request is asked again, less and less often.
        let mut again = false;
        for (url, up) in relays {
            let mut heard = hold(&self.heard);
            if !up { heard.remove(&url); continue; }
            let (due, gap) = *heard.entry(url.clone()).or_insert((now() + 8, 8));
            if due == 0 || now() < due { continue; }
            heard.insert(url, (now() + gap * 2, (gap * 2).min(600)));
            again = true;
        }
        if again { self.log("a relay has not answered, asking again"); self.subscribe(); }
    }

    /// After the computer wakes up, or the network comes back.
    pub fn reconnect(&self) {
        self.go(|e| async move {
            e.start().await;
            for url in e.everywhere() { if !e.up(&url).await { e.attach(&url).await; } }
            e.check(true).await;
        });
    }

    // Never waits: one silent relay must not hold up the others, or keep Shade from noticing them
    fn subscribe(&self) {
        let (Some(c), Ok(me)) = (self.client(), PublicKey::parse(&self.me())) else { return };
        for url in self.inbox() { let c = c.clone(); self.go(move |e| async move {
            let mut filter = Filter::new().kind(Kind::GiftWrap).pubkey(me);
            // Envelope dates are blurred by up to two days, so look back a little further
            if let Some(last) = e.store.get(&format!("synced:{url}")).and_then(|s| s.parse::<i64>().ok()) { filter = filter.since(Timestamp::from_secs((last - 3 * DAY).max(0) as u64)); }
            let id = SubscriptionId::new(format!("inbox-{}", &sha256(url.as_bytes())[..8]));
            if let Err(p) = c.subscribe(ReqTarget::single(url.as_str(), [filter])).with_id(id).await { e.log(format!("Subscribe {url}: {p}")) }
            if e.setup.calls.is_empty() { return; }
            // Calls are only worth hearing about as they happen. On its own, so a relay that doesn't know them still sends messages
            let filter = Filter::new().kind(Kind::from(calls::ENVELOPE)).pubkey(me).since(Timestamp::from_secs((now() - 60).max(0) as u64));
            let id = SubscriptionId::new(format!("calls-{}", &sha256(url.as_bytes())[..8]));
            if let Err(p) = c.subscribe(ReqTarget::single(url.as_str(), [filter])).with_id(id).await { e.log(format!("Subscribe calls {url}: {p}")) }
        }); }
    }

    /// Sends to the given relays and returns the ones that said yes.
    async fn deliver(&self, event: &Event, relays: &[String]) -> Vec<String> {
        let Some(c) = self.client() else { return vec![] };
        let urls: Vec<RelayUrl> = relays.iter().filter_map(|r| RelayUrl::parse(r).ok()).collect();
        if urls.is_empty() { return vec![]; }
        match c.send_event(event).to(urls).ok_timeout(Duration::from_secs(8)).authentication_timeout(Duration::from_secs(5)).await {
            Ok(out) => { for (url, why) in &out.failed { self.log(format!("{url} refused: {why}")); } out.success.keys().map(trim).collect() }
            Err(p) => { self.log(format!("Send: {p}")); vec![] }
        }
    }

    async fn fetch(&self, people: &[String], kinds: &[u16], relays: &[String]) -> Vec<Event> {
        let Some(c) = self.client() else { return vec![] };
        let filter = Filter::new().kinds(kinds.iter().map(|k| Kind::from(*k))).authors(people.iter().filter_map(|p| PublicKey::parse(p).ok()));
        let mut targets = vec![];
        for r in relays { if self.up(r).await { targets.push((r.clone(), vec![filter.clone()])); } }
        if targets.is_empty() { return vec![]; }
        match c.fetch_events(ReqTarget::manual(targets)).timeout(Duration::from_secs(5)).await {
            // A relay may send anything. Only what was asked for counts.
            Ok(found) => found.into_iter().filter(|e| people.contains(&e.pubkey.to_hex()) && kinds.contains(&e.kind.as_u16())).collect(),
            Err(p) => { self.log(format!("Fetch: {p}")); vec![] }
        }
    }

    /// Where someone receives private messages. Empty if they have not said.
    async fn inbox_of(&self, person: &str) -> Vec<String> {
        if person == self.me() { return self.inbox(); }
        if let Some((at, relays)) = hold(&self.inboxes).get(person) && now() - at < DAY / 4 { return relays.clone(); }
        let found = newest(&self.fetch(&[person.into()], &[10050], self.lookup()).await, 10050).map(relays_in).unwrap_or_default();
        let key = format!("inbox:{person}");
        if found.is_empty() { return self.store.get(&key).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default(); }
        self.store.set(&key, &json!(found).to_string());
        hold(&self.inboxes).insert(person.into(), (now(), found.clone()));
        found
    }

    /* ---------- People ---------- */

    pub fn person(&self, id: &str) -> Person {
        let (name, face) = self.store.get(&format!("person:{id}")).map(|p| profile(&p)).unwrap_or_default();
        Person { id: id.into(), name: if name.is_empty() { short(id) } else { name }, face }
    }
    pub fn mine(&self) -> Mine {
        let me = self.me();
        let v: Value = self.store.get("mine").and_then(|m| serde_json::from_str(&m).ok()).unwrap_or_default();
        Mine { npub: npub(&me), id: me, name: v["name"].as_str().unwrap_or("").into(), face: (v["face"].as_u64().unwrap_or(0) as u32).max(1), saved: self.store.has("saved") }
    }
    /// Looks up names, at most once a day each.
    fn meet(&self, people: &[String]) {
        if !self.online() { return; }
        let me = self.me();
        let due: Vec<String> = { let mut asked = hold(&self.asked); people.iter().filter(|p| **p != me && now() - asked.get(*p).unwrap_or(&0) > DAY).cloned().collect::<Vec<_>>().into_iter().inspect(|p| { asked.insert(p.clone(), now()); }).collect() };
        if !due.is_empty() { self.go(|e| async move { e.learn(&due).await }); }
    }
    async fn learn(&self, people: &[String]) {
        let found = self.fetch(people, &[0], self.lookup()).await;
        for id in people {
            let Some(latest) = found.iter().filter(|e| e.pubkey.to_hex() == *id).max_by_key(|e| e.created_at) else { continue };
            let key = format!("person:{id}");
            if latest.content.len() < 50_000 && self.store.get(&key).as_ref() != Some(&latest.content) {
                self.store.set(&key, &latest.content);
                self.tell(Update::Person(self.person(id)));
                for r in self.store.rooms() { if r.members.contains(id) { self.touch(&r.id); } }
            }
        }
    }
    /// Finds a person from an npub, a nostr: link, or any text that contains one.
    pub async fn find(&self, text: &str) -> Option<Person> {
        let id = code_in(text)?.to_hex();
        hold(&self.asked).insert(id.clone(), now());
        self.learn(std::slice::from_ref(&id)).await;
        Some(self.person(&id))
    }
    pub fn befriend(&self, id: &str) -> Res<String> {
        let id = PublicKey::parse(id)?.to_hex();
        self.store.add_room(&id, std::slice::from_ref(&id), "", now());
        self.accept(&id);
        Ok(id)
    }
    pub fn group(&self, title: &str, people: &[String]) -> Res<String> {
        let me = self.me();
        let mut members: Vec<String> = vec![];
        for p in people { let p = PublicKey::parse(p)?.to_hex(); if p != me && !members.contains(&p) { members.push(p); } }
        if members.is_empty() { return Err("A group needs people".into()); }
        let id = self.room_id(&members);
        self.store.add_room(&id, &members, &clean(title), now());
        self.store.rename(&id, &clean(title));
        self.accept(&id);
        Ok(id)
    }
    pub fn accept(&self, room: &str) { self.store.set(&format!("friend:{room}"), "yes"); self.touch(room); }
    // One friend: their key. A group: a fingerprint of everyone in it, the same on every device.
    fn room_id(&self, others: &[String]) -> String {
        if let [one] = others { return one.clone(); }
        let all: BTreeSet<String> = others.iter().cloned().chain([self.me()]).collect();
        format!("g{}", &sha256(all.into_iter().collect::<String>().as_bytes())[..40])
    }

    /* ---------- Receiving ---------- */

    async fn listen(self, mut notes: std::pin::Pin<Box<dyn futures::Stream<Item = ClientNotification> + Send>>, mail: mpsc::UnboundedSender<Mail>) {
        // Calls don't wait behind a long list of old messages
        let (signals, mut calls) = mpsc::channel::<Event>(64);
        let e = self.clone();
        let hearing = async move {
            let mut opened = std::collections::VecDeque::new();
            while let Some(event) = calls.recv().await {
                if opened.contains(&event.id) { continue; }
                opened.push_back(event.id);
                if opened.len() > 500 { opened.pop_front(); }
                e.hear(event).await;
            }
        };
        let sorting = async move { while let Some(note) = notes.next().await {
            let ClientNotification::Message { relay_url, message } = note else { if matches!(note, ClientNotification::Shutdown) { break } else { continue } };
            match *message {
                RelayMessage::Event { event, .. } if event.kind == Kind::GiftWrap => { let _ = mail.send(Mail::Envelope(Box::new(event.into_owned()))); }
                RelayMessage::Event { event, .. } if event.kind == Kind::from(calls::ENVELOPE) => { let _ = signals.try_send(event.into_owned()); }
                RelayMessage::EndOfStoredEvents(id) if id.as_str().starts_with("inbox-") => {
                    let url = trim(&relay_url);
                    hold(&self.heard).insert(url.clone(), (0, 0));
                    let _ = mail.send(Mail::CaughtUp(url));
                }
                _ => {}
            }
        } };
        tokio::join!(sorting, hearing);
    }
    async fn unwrap_all(self, mut letters: mpsc::UnboundedReceiver<Mail>) {
        while let Some(mail) = letters.recv().await {
            match mail {
                // Only counts once all before it is opened and kept, or closing Shade halfway would skip messages
                Mail::CaughtUp(url) => self.store.set(&format!("synced:{url}"), &now().to_string()),
                Mail::Envelope(event) => {
                    let id = event.id.to_hex();
                    if self.store.seen(&id) { continue; }
                    let Some(keys) = self.keys() else { return };
                    match open_envelope(&keys, &event) { Ok(rumor) => self.keep(rumor), Err(p) => self.log(format!("Could not open an envelope: {p}")) }
                    self.store.see(&id);
                }
            }
        }
    }

    fn keep(&self, mut rumor: UnsignedEvent) {
        let (kind, id, author, me) = (rumor.kind.as_u16(), rumor.id().to_hex(), rumor.pubkey.to_hex(), self.me());
        let tags: Vec<&[String]> = rumor.tags.iter().map(|t| t.as_slice()).filter(|t| t.len() > 1).collect();
        let tag = |name: &str| tags.iter().find(|t| t[0] == name).map(|t| t[1].as_str());
        let mut others: Vec<String> = vec![];
        for p in tags.iter().filter(|t| t[0] == "p").filter_map(|t| PublicKey::parse(&t[1]).ok()).map(|p| p.to_hex()).chain([author.clone()]) { if p != me && !others.contains(&p) { others.push(p); } }
        let flag = match (kind, tag("shade")) { (14, Some("peek")) => "peek", (15, Some("scratch")) => "scratch", _ => "" };

        if kind == 5 && tag("shade") == Some("peeked") {
            // Someone in the chat has read a peek message. Only peek messages can go this way.
            let ([one], Some(target)) = (others.as_slice(), tag("e")) else { return };
            self.store.set(&format!("peeked:{target}:{one}"), "yes");
            if let Some(m) = self.store.message(target) && m.flag == "peek" && m.room == *one { self.store.remove(&m.id); self.touch(&m.room); }
            return;
        }
        if kind == 5 {
            for t in tags.iter().filter(|t| t[0] == "e") {
                match self.store.message(&t[1]) {
                    None => self.store.set(&format!("taken:{}:{author}", t[1]), "yes"), // Newer messages come first, so it may still be on its way
                    Some(m) if m.author == author => {
                        self.store.set(&format!("taken:{}:{author}", m.id), "yes"); self.store.remove(&m.id); if m.kind == 15 { self.photos.remove(&m.id); } self.touch(&m.room); }
                    _ => {}
                }
            }
            return;
        }
        if ![14, 15, 7].contains(&kind) || self.store.has(&format!("taken:{id}:{author}")) || others.is_empty() || others.len() > 50 { return; }
        let room = self.room_id(&others);
        let at = (rumor.created_at.as_secs() as i64).min(now());
        if kind == 14 && tag("shade") == Some("edit") {
            let Some(target) = tag("e") else { return };
            if self.store.has(&format!("taken:{target}:{author}")) || tag("expiration").and_then(|e| e.parse::<i64>().ok()).is_some_and(|e| e <= now()) { return; }
            self.changed(target, &author, at, &rumor.content.chars().take(20_000).collect::<String>());
            return;
        }
        if kind == 14 && tag("shade") == Some("call") {
            // Somebody called while this computer was off
            if let Some(call) = tag("call-id").filter(|c| (8..=64).contains(&c.len())) && author != me && others.len() == 1 && self.store.room(&room).is_some() && !self.is_request(&room) && self.settings()["blocked"][&room] != true { self.call_note(&author, call, "missed", 0); }
            return;
        }
        if kind == 14 && tag("shade") == Some("timer") {
            // Only from people you already talk to
            let Some(secs) = tag("timer").and_then(|t| t.parse::<i64>().ok()).filter(|_| self.store.room(&room).is_some() && (author == me || !self.is_request(&room))) else { return };
            if self.store.add(&Message { id, room: room.clone(), author, at, kind: 17, text: json!({"timer": secs.clamp(0, 366 * DAY)}).to_string(), ..Default::default() }, None) { self.wind(&room, at, secs); }
            return;
        }
        if flag == "peek" && self.store.has(&format!("peeked:{id}:{room}")) { return; }
        let expires = tag("expiration").and_then(|e| e.parse::<i64>().ok()).unwrap_or(0).max(0);
        if expires > 0 && expires <= now() { return; }
        let text = match kind {
            15 => {
                let (Some(key), Some(nonce)) = (tag("decryption-key"), tag("decryption-nonce")) else { return };
                json!({"url": rumor.content, "key": key, "nonce": nonce, "hash": tag("x").unwrap_or(""), "type": tag("file-type").unwrap_or(""), "dim": tag("dim").map(|d| d.chars().take(12).collect::<String>()).unwrap_or_default(),
                    "secs": tag("duration").and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.).clamp(0., 36_000.) as u32,
                    "wave": tag("waveform").map(|w| w.split(' ').filter_map(|n| n.parse::<i64>().ok()).map(|n| n.clamp(0, 100)).take(200).collect::<Vec<_>>()).unwrap_or_default()}).to_string()
            }
            7 => if rumor.content == "+" || rumor.content.is_empty() { "❤️".into() } else { rumor.content.chars().take(16).collect() },
            _ => rumor.content.chars().take(20_000).collect(),
        };
        let re = tags.iter().rev().find(|t| t[0] == "e").map(|t| t[1].as_str()).or(tag("q")).unwrap_or("").to_string();
        if kind != 7 { self.store.add_room(&room, &others, "", at); } // A lone reaction is not a chat
        // An edit can arrive before the message it changes
        let later = self.store.get(&format!("edit:{id}:{author}")).filter(|_| kind == 14 && flag.is_empty()).and_then(|e| serde_json::from_str::<Value>(&e).ok()).and_then(|e| e["text"].as_str().map(String::from));
        let (text, flag) = match later { Some(t) => (t, "edited"), None => (text, flag) };
        if !self.store.add(&Message { id, room: room.clone(), author: author.clone(), at, kind, re, text: text.clone(), mark: String::new(), expires, flag: flag.into() }, None) { return; }
        if others.len() > 1 && let Some(title) = tag("subject").map(clean).filter(|t| !t.is_empty()) && self.store.room(&room).is_some_and(|r| r.title != title) { self.store.rename(&room, &title); }
        self.meet(&others);
        let looking = hold(&self.looking).as_deref() == Some(&room);
        if looking { self.store.read(&room, at); }
        else if kind != 7 && author != me && at > now() - 2 * DAY {
            let words = if flag == "peek" { "Peek message".into() } else if kind == 15 { file_name(&text).into() } else { text };
            let title = if self.is_request(&room) { "Message request".into() } else { self.name(&room) };
            self.tell(Update::Alert { room: room.clone(), title, text: if others.len() > 1 { format!("{}: {words}", self.person(&author).name) } else { words } });
        }
        self.touch(&room);
    }

    /* ---------- Sending ---------- */

    pub fn send(&self, room: &str, text: &str, re: &str, peek: bool) {
        let (Some(r), text) = (self.store.room(room), text.trim().chars().take(20_000).collect::<String>()) else { return };
        if !text.is_empty() { self.queue(&r, 14, &text, re, if peek { "peek" } else { "" }); }
    }
    /// Changes the words of a message of mine, here and for everybody in the chat.
    pub fn edit(&self, id: &str, text: &str) {
        let text: String = text.trim().chars().take(20_000).collect();
        let Some(m) = self.store.message(id).filter(|m| m.author == self.me() && m.kind == 14 && m.flag != "peek" && m.text != text && !text.is_empty()) else { return };
        let Some(r) = self.store.room(&m.room) else { return };
        self.changed(id, &m.author, now(), &text);
        self.pass(&r, 14, 16, &text, id, vec![Tag::custom("shade", ["edit"])], m.expires);
    }
    fn changed(&self, id: &str, author: &str, at: i64, text: &str) {
        let key = format!("edit:{id}:{author}");
        let last = self.store.get(&key).and_then(|e| serde_json::from_str::<Value>(&e).ok()).and_then(|e| e["at"].as_i64()).unwrap_or(0);
        if at < last || text.trim().is_empty() { return; }
        match self.store.message(id) {
            Some(m) if m.author == author && m.kind == 14 && m.flag != "peek" => { self.store.rewrite(id, text); self.store.set(&key, &json!({"at": at}).to_string()); self.touch(&m.room); }
            Some(_) => {}
            None => self.store.set(&key, &json!({"at": at, "text": text}).to_string()),
        }
    }
    /// Takes a message of mine back. Whoever has it is asked to delete it.
    pub fn unsend(&self, id: &str) {
        let me = self.me();
        let Some(m) = self.store.message(id).filter(|m| m.author == me && matches!(m.kind, 14 | 15)) else { return };
        let Some(r) = self.store.room(&m.room) else { return };
        self.store.remove(id);
        self.store.set(&format!("taken:{id}:{me}"), "yes");
        if m.kind == 15 { self.photos.remove(id); }
        if !id.starts_with("new-") { self.queue(&r, 5, "", id, ""); }
        self.touch(&r.id);
    }
    /// From now on, new messages in this chat go away after so many seconds, for everybody in it.
    pub fn set_timer(&self, room: &str, secs: i64) {
        let Some(r) = self.store.room(room) else { return };
        if self.timer(room) == secs { return; }
        self.wind(room, now(), secs);
        self.pass(&r, 14, 17, &timer_words(secs), "", vec![Tag::custom("shade", ["timer"]), Tag::custom("timer", [secs.to_string()])], 0);
    }
    fn wind(&self, room: &str, at: i64, secs: i64) {
        let key = format!("timer:{room}");
        if self.store.get(&key).and_then(|t| t.split(':').next()?.parse::<i64>().ok()).is_some_and(|last| last > at) { return self.touch(room); }
        self.store.set(&key, &format!("{at}:{}", secs.clamp(0, 366 * DAY)));
        self.touch(room);
    }
    /// The chat's own timer, or else the one in the settings.
    pub fn timer(&self, room: &str) -> i64 {
        self.store.get(&format!("timer:{room}")).and_then(|t| t.split(':').nth(1)?.parse().ok()).unwrap_or_else(|| match self.settings()["fades"].as_str() { Some("A day") => DAY, Some("A week") => 7 * DAY, _ => 0 })
    }
    /// Messages with these words in them, the newest first. Peek messages stay unread.
    pub fn search(&self, room: &str, words: &str) -> Vec<Hit> {
        let (words, me) = (words.trim().to_lowercase(), self.me());
        if words.is_empty() { return vec![]; }
        let cut = self.settings()["cut"][room].clone();
        self.store.messages(room, 100_000).into_iter().rev().filter(|m| m.kind == 14 && m.flag != "peek" && cut[&m.id].is_null() && m.text.to_lowercase().contains(&words)).take(200)
            .map(|m| Hit { who: if m.author == me { "You".into() } else { self.person(&m.author).name }, id: m.id, at: m.at, text: m.text }).collect()
    }
    /// Shows as much of a chat as it takes to include this message.
    pub fn dig(&self, id: &str) {
        let Some(m) = self.store.message(id) else { return };
        let need = self.store.since(&m) + 60;
        if need > KEEP { hold(&self.deep).insert(m.room.clone(), need); self.touch(&m.room); }
    }
    /// A peek message has been read: it goes from here, and from the sender's device.
    pub fn peeked(&self, id: &str) {
        let Some(m) = self.store.message(id).filter(|m| m.flag == "peek" && m.author != self.me()) else { return };
        let Some(r) = self.store.room(&m.room) else { return };
        self.store.set(&format!("peeked:{id}:{}", r.id), "yes");
        self.store.remove(id);
        self.touch(&r.id);
        // In a group the others may not have read it yet
        if r.members.len() == 1 { self.queue(&r, 5, "", id, "peeked"); }
    }
    pub fn scratched(&self, id: &str) { self.store.clear_flag(id); if let Some(m) = self.store.message(id) { self.touch(&m.room); } }

    pub fn send_photo(&self, room: &str, file: &Path, scratch: bool) {
        let (Some(r), file) = (self.store.room(room), file.to_owned()) else { return };
        self.go(|e| async move {
            let id = format!("new-{}", hex::encode(random::<16>()));
            let ready = { let (e, id) = (e.clone(), id.clone()); tokio::task::spawn_blocking(move || { let (data, about) = photos::ready(&file)?; e.photos.save(&id, &data)?; vault::Res::Ok(about) }).await };
            let mut about = match ready { Ok(Ok(about)) => about, Ok(Err(p)) if p.to_string() == photos::TOO_BIG => return e.toast(photos::TOO_BIG), _ => return e.toast("Couldn’t open that photo") };
            let flag = if scratch { "scratch" } else { "" };
            if scratch { about["flag"] = flag.into(); }
            let text = about.to_string();
            e.owed(&r, &Message { id: id.clone(), room: r.id.clone(), author: e.me(), at: now(), kind: 15, text, mark: "send".into(), expires: e.fades(&r.id), flag: flag.into(), ..Default::default() }, None);
            e.push(id).await;
        });
    }
    /// `wave` is how loud it was, 0 to 100, from start to end.
    pub fn send_voice(&self, room: &str, data: &[u8], secs: u32, wave: &[u8]) {
        let Some(r) = self.store.room(room) else { return };
        let id = format!("new-{}", hex::encode(random::<16>()));
        if self.photos.save(&id, data).is_err() { return self.toast("Couldn’t keep that recording"); }
        let text = json!({"type": "audio/mp4", "secs": secs, "wave": wave}).to_string();
        self.owed(&r, &Message { id: id.clone(), room: r.id.clone(), author: self.me(), at: now(), kind: 15, text, mark: "send".into(), expires: self.fades(&r.id), ..Default::default() }, None);
        self.go(|e| async move { e.push(id).await });
    }
    pub fn react(&self, room: &str, message: &str, emoji: &str) {
        let Some(r) = self.store.room(room) else { return };
        let me = self.me();
        for old in self.store.reactions(room).into_iter().filter(|x| x.re == message && x.author == me) { self.store.remove(&old.id); self.queue(&r, 5, "", &old.id, ""); }
        if !emoji.is_empty() { self.queue(&r, 7, emoji, message, ""); }
        self.touch(room);
    }
    fn fades(&self, room: &str) -> i64 { match self.timer(room) { 0 => 0, secs => now() + secs } }

    // Unsigned on purpose: a leaked message cannot be proven to be yours
    fn rumor(&self, r: &Room, m: &Message, extra: Vec<Tag>) -> Res<UnsignedEvent> {
        let mut tags: Vec<Tag> = r.members.iter().map(|p| Tag::custom("p", [p])).chain(extra).collect();
        if !m.re.is_empty() { tags.push(Tag::custom("e", [&m.re])); }
        if !r.title.is_empty() && m.kind == 14 { tags.push(Tag::custom("subject", [&r.title])); }
        if m.expires > 0 { tags.push(Tag::custom("expiration", [m.expires.to_string()])); }
        let mut rumor = EventBuilder::new(Kind::from(m.kind), m.text.clone()).tags(tags).custom_created_at(Timestamp::from_secs(m.at as u64)).finalize_unsigned(PublicKey::parse(&self.me())?);
        rumor.ensure_id();
        Ok(rumor)
    }
    fn owed(&self, r: &Room, m: &Message, raw: Option<&str>) {
        self.store.add(m, raw);
        self.store.owe(&m.id, &r.members.iter().cloned().chain([self.me()]).collect::<Vec<_>>());
        self.store.set(&format!("friend:{}", r.id), "yes"); // Writing to someone accepts them
        self.touch(&r.id);
    }
    fn queue(&self, r: &Room, kind: u16, content: &str, re: &str, flag: &str) {
        // A peek message nobody reads is gone after a week, from the relays too
        let expires = if kind != 14 { 0 } else { match self.fades(&r.id) { 0 if flag == "peek" => now() + 7 * DAY, f => f } };
        let extra = if flag.is_empty() { vec![] } else { vec![Tag::custom("shade", [flag])] };
        self.out(r, Message { room: r.id.clone(), author: self.me(), at: now(), kind, re: re.into(), text: content.into(), mark: "send".into(), expires, flag: flag.into(), ..Default::default() }, extra, kind);
    }
    /// Something that is `kind` on its way and kept as `here` on this computer. Other apps show its words.
    fn pass(&self, r: &Room, kind: u16, here: u16, words: &str, re: &str, extra: Vec<Tag>, expires: i64) {
        self.out(r, Message { room: r.id.clone(), author: self.me(), at: now(), kind, re: re.into(), text: words.into(), mark: "send".into(), expires, ..Default::default() }, extra, here);
    }
    fn out(&self, r: &Room, mut m: Message, extra: Vec<Tag>, here: u16) {
        let secs = extra.iter().map(|t| t.as_slice()).find(|t| t[0] == "timer").and_then(|t| t[1].parse::<i64>().ok());
        let Ok(mut rumor) = self.rumor(r, &m, extra) else { return };
        m.id = rumor.id().to_hex();
        m.kind = here;
        if here == 17 { m.text = json!({"timer": secs}).to_string(); }
        self.owed(r, &m, Some(&rumor.as_json()));
        self.go(|e| async move { e.push(m.id).await });
    }
    pub fn retry(&self, id: &str) {
        self.store.mark(id, "send");
        if let Some(m) = self.store.message(id) { self.touch(&m.room); }
        let id = id.to_string();
        self.go(|e| async move { e.push(id).await });
    }

    /// The same as push, for tries that push itself plans.
    fn push_later(&self, id: String) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> { Box::pin(self.push(id)) }
    async fn push(&self, first: String) {
        // Taking a while: say so
        let slow = { let id = first.clone(); self.go(|e| async move { sleep(Duration::from_millis(2500)).await; if let Some(m) = e.store.message(&id) && m.mark == "send" { e.store.mark(&id, "wait"); e.touch(&m.room); } }) };
        let _one_at_a_time = self.sending.lock().await;
        let done = self.push_now(first).await;
        slow.abort();
        if let Err(p) = done { self.log(format!("Send: {p}")) }
    }
    async fn push_now(&self, mut id: String) -> Res<()> {
        let (Some(keys), Some(m)) = (self.keys(), self.store.message(&id)) else { return Ok(()) };
        let Some(r) = self.store.room(&m.room) else { return Ok(()) };
        let me = self.me();
        let shown = matches!(m.kind, 14 | 15);
        let end = |id: &str, mark: &str| { self.store.mark(id, if mark == "fail" && !shown && m.at > now() - 7 * DAY { "wait" } else { mark }); self.touch(&m.room); };
        if !self.online() { end(&id, "wait"); return Ok(()); }
        if self.store.raw(&id).is_none() {
            let about: Map<String, Value> = serde_json::from_str(&m.text)?;
            let data = self.photos.load(&id).ok_or("The photo is gone")?;
            let kind = about.get("type").and_then(Value::as_str).unwrap_or("image/jpeg").to_string();
            let sent = { let (e, data) = (self.clone(), data.clone()); tokio::task::spawn_blocking(move || e.photos.upload(&data, &kind, &e.setup.hosts)).await? };
            let mut info = match sent { Ok(i) => i, Err(p) => {
                // Often it works a moment later, so only the fourth try in a row asks for a click
                let tries = { let mut all = hold(&self.uploads); let n = all.entry(id.clone()).or_insert(0); *n += 1; *n };
                if tries > 3 { hold(&self.uploads).remove(&id); end(&id, "fail"); return Err(p); }
                end(&id, "wait");
                self.go(|e| async move { sleep(Duration::from_secs(tries as u64 * 4)).await; if e.store.message(&id).is_some_and(|m| m.mark == "wait") { e.push_later(id).await; } });
                return Err(p);
            } };
            hold(&self.uploads).remove(&id);
            let of = |k: &str| info[k].as_str().unwrap_or("").to_string();
            let mut extra = vec![Tag::custom("file-type", [of("type")]), Tag::custom("encryption-algorithm", ["aes-gcm"]), Tag::custom("decryption-key", [of("key")]), Tag::custom("decryption-nonce", [of("nonce")]), Tag::custom("x", [of("hash")])];
            if let Some(flag) = about.get("flag").and_then(Value::as_str) { extra.push(Tag::custom("shade", [flag])); }
            if let Some(dim) = about.get("dim").and_then(Value::as_str) { extra.push(Tag::custom("dim", [dim])); }
            if about.get("secs").is_some() {
                extra.push(Tag::custom("duration", [about["secs"].to_string()]));
                extra.push(Tag::custom("waveform", [about["wave"].as_array().map(|w| w.iter().map(Value::to_string).collect::<Vec<_>>().join(" ")).unwrap_or_default()]));
            }
            let mut rumor = self.rumor(&r, &Message { text: of("url"), ..m.clone() }, extra)?;
            for (k, v) in about { info[k] = v; }
            let real = rumor.id().to_hex();
            self.photos.save(&real, &data)?;
            self.store.settle(&id, &real, &info.to_string(), &rumor.as_json());
            self.photos.remove(&id);
            id = real;
        }
        let rumor = UnsignedEvent::from_json(self.store.raw(&id).ok_or("Nothing to send")?)?;
        let mut missing = None;
        for person in self.store.due(&id) {
            let relays = self.inbox_of(&person).await;
            if relays.is_empty() { if self.any_up(self.lookup()).await { missing = Some(person); } continue; }
            for url in &relays { if !self.up(url).await { self.attach(url).await; } }
            let mut wrap = GiftWrapBuilder::new(PublicKey::parse(&person)?, rumor.clone());
            if m.expires > 0 { wrap = wrap.extra_tags([Tag::custom("expiration", [m.expires.to_string()])]); }
            let envelope = wrap.finalize(&keys)?;
            if person == me { self.store.see(&envelope.id.to_hex()); }
            if !self.deliver(&envelope, &relays).await.is_empty() { self.store.paid(&id, &person); }
        }
        // Your own copy may arrive later. Friends matter for "sent".
        let left: Vec<String> = self.store.due(&id).into_iter().filter(|p| *p != me).collect();
        match (left.as_slice(), missing) {
            ([], _) => end(&id, ""),
            ([one], Some(who)) if *one == who => { end(&id, "fail"); if shown { self.toast(format!("{} can’t get private messages yet", self.person(&who).name)); } }
            _ => { let up = self.any_up(&self.everywhere().into_iter().collect::<Vec<_>>()).await; end(&id, if up { "fail" } else { "wait" }); }
        }
        Ok(())
    }

    fn tidy(&self) { for (id, room) in self.store.expired(now()) { self.store.remove(&id); self.photos.remove(&id); self.touch(&room); } }

    /* ---------- What the screen sees ---------- */

    pub fn settings(&self) -> Value { self.store.get("settings").and_then(|s| serde_json::from_str(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({})) }
    pub fn set_setting(&self, key: &str, value: Value) { let mut all = self.settings(); all[key] = value; self.store.set("settings", &all.to_string()); }
    pub fn name(&self, room: &str) -> String {
        if let Some(nick) = self.settings()["nicks"][room].as_str().map(str::trim).filter(|n| !n.is_empty()) { return nick.into(); }
        match self.store.room(room) {
            Some(r) if !r.title.is_empty() => r.title,
            Some(r) if r.members.len() > 1 => r.members.iter().map(|m| self.person(m).name).collect::<Vec<_>>().join(", "),
            Some(r) => self.person(r.members.first().map_or(room, |m| m)).name,
            None => self.person(room).name,
        }
    }
    pub fn is_request(&self, room: &str) -> bool { !self.store.has(&format!("friend:{room}")) && !self.store.wrote(room, &self.me()) }

    /// Which chat is on screen. None while the window is not in front.
    pub fn look(&self, room: Option<&str>) {
        *hold(&self.looking) = room.map(Into::into);
        if let Some(r) = room { self.store.read(r, now()); self.touch(r); }
    }
    /// Read without being opened, like when it was answered from a notification.
    pub fn seen(&self, room: &str) { self.store.read(room, now()); self.touch(room); }
    pub fn chats(&self) -> Vec<Chat> {
        let rooms = self.store.rooms();
        self.meet(&rooms.iter().flat_map(|r| r.members.clone()).collect::<Vec<_>>());
        let mut all: Vec<Chat> = rooms.iter().map(|r| self.chat(r)).collect();
        all.sort_by_key(|c| std::cmp::Reverse(c.at));
        all
    }
    fn chat(&self, r: &Room) -> Chat {
        let (me, asking) = (self.me(), self.is_request(&r.id));
        let thread = self.store.messages(&r.id, hold(&self.deep).get(&r.id).copied().unwrap_or(KEEP));
        let mut moods: HashMap<String, Vec<Message>> = HashMap::new();
        for x in self.store.reactions(&r.id) { moods.entry(x.re.clone()).or_default().push(x); }
        Chat {
            id: r.id.clone(), title: self.name(&r.id), members: r.members.iter().map(|m| self.person(m)).collect(), asking,
            at: thread.last().map_or(r.created, |m| m.at), unread: thread.iter().any(|m| (m.kind != 17 || m.text.contains("\"missed\"")) && m.author != me && m.at > r.read_at), timer: self.timer(&r.id),
            thread: thread.into_iter().map(|m| {
                let all = moods.get(&m.id).map_or(&[][..], |v| v);
                let my = all.iter().rev().find(|x| x.author == me).map(|x| x.text.clone()).unwrap_or_default();
                let mood = if my.is_empty() { all.last().map(|x| x.text.clone()).unwrap_or_default() } else { my.clone() };
                let body = if m.kind == 17 { Body::Note(self.words(&m)) } else if m.kind != 15 { Body::Text(m.text.clone()) } else if self.photos.has(&m.id) {
                    let v: Value = serde_json::from_str(&m.text).unwrap_or_default();
                    if v["type"].as_str().is_some_and(|t| t.starts_with("audio/")) { Body::Voice { secs: v["secs"].as_u64().unwrap_or(0) as u32, wave: v["wave"].as_array().map(|w| w.iter().map(|n| n.as_u64().unwrap_or(0) as u8).collect()).unwrap_or_default() } } else if v["type"] == "image/gif" && m.flag != "scratch" { Body::Gif(tall(v["dim"].as_str().unwrap_or(""))) } else { Body::Photo }
                } else { if !asking { self.get(&m); } Body::Text(file_name(&m.text).into()) };
                Line { mine: m.author == me, id: m.id, from: m.author, at: m.at, mark: m.mark, flag: m.flag, re: m.re, body, mood, my_mood: my }
            }).collect(),
        }
    }
    fn words(&self, m: &Message) -> String {
        let who = if m.author == self.me() { "You".into() } else { self.person(&m.author).name };
        let about: Value = serde_json::from_str(&m.text).unwrap_or_default();
        if let Some(words) = calls::call_words(&about, &self.name(&m.room)) { return words; }
        match about["timer"].as_i64() {
            Some(0) => format!("{who} turned off disappearing messages"),
            Some(s) => format!("{who} set new messages to disappear after {}", span(s)),
            None => String::new(),
        }
    }
    // Only friends' photos and voice messages are downloaded, because a download shows your address to the host
    fn get(&self, m: &Message) {
        if file_name(&m.text) == "File" || m.id.starts_with("new-") || !self.online() || !hold(&self.fetching).insert(m.id.clone()) { return; }
        let m = m.clone();
        self.go(|e| async move {
            let (x, y) = (e.clone(), m.clone());
            let got = tokio::task::spawn_blocking(move || x.photos.save(&y.id, &x.photos.download(&serde_json::from_str(&y.text)?, x.setup.test)?)).await;
            match got { Ok(Ok(())) => e.touch(&m.room), other => { e.log(format!("Photo: {other:?}")); sleep(Duration::from_secs(60)).await; hold(&e.fetching).remove(&m.id); } }
        });
    }
    async fn push_chats(self, mut changes: mpsc::UnboundedReceiver<String>) {
        while let Some(first) = changes.recv().await {
            sleep(Duration::from_millis(25)).await;
            let mut rooms = vec![first];
            while let Ok(r) = changes.try_recv() { if !rooms.contains(&r) { rooms.push(r); } }
            if !self.signed_in() { continue; }
            for r in rooms { if let Some(r) = self.store.room(&r) { self.tell(Update::Chat(Box::new(self.chat(&r)))); } }
        }
    }
}

/// Opens one envelope and makes sure of who wrote what is inside.
fn open_envelope(keys: &Keys, event: &Event) -> Res<UnsignedEvent> {
    event.verify()?;
    let seal = Event::from_json(keys.nip44_decrypt(&event.pubkey, &event.content)?)?;
    seal.verify()?;
    if seal.kind != Kind::Seal { return Err("Not a seal".into()); }
    let mut inside: Value = serde_json::from_str(&keys.nip44_decrypt(&seal.pubkey, &seal.content)?)?;
    inside.as_object_mut().ok_or("Not a message")?.remove("id"); // Work it out again, so nobody can claim another message's id
    let mut rumor = UnsignedEvent::from_json(inside.to_string())?;
    // The person who sealed it must be the person it says wrote it
    if rumor.pubkey != seal.pubkey { return Err("Sealed by someone else".into()); }
    rumor.ensure_id();
    Ok(rumor)
}

/// A length of time in words.
pub fn span(secs: i64) -> String {
    let of = |n: i64, one: &str, many: &str| if n == 1 { one.to_string() } else { format!("{n} {many}") };
    match secs { s if s >= 7 * DAY && s % (7 * DAY) == 0 => of(s / (7 * DAY), "a week", "weeks"), s if s >= DAY => of(s / DAY, "a day", "days"), s if s >= 3600 => of(s / 3600, "an hour", "hours"), s => of((s / 60).max(1), "a minute", "minutes") }
}
/// What apps other than Shade show.
fn timer_words(secs: i64) -> String { if secs == 0 { "Disappearing messages are off".into() } else { format!("New messages disappear after {}", span(secs)) } }

fn newest(events: &[Event], kind: u16) -> Option<&Event> { events.iter().filter(|e| e.kind.as_u16() == kind).max_by_key(|e| e.created_at) }
/// The list without closed relays, or nothing if it is fine as it is.
fn moved(relays: &[String], fallback: &[String]) -> Option<Vec<String>> {
    let left: Vec<String> = relays.iter().filter(|r| !CLOSED.contains(&r.as_str())).cloned().collect();
    if left.len() == relays.len() { None } else if left.is_empty() { Some(fallback.to_vec()) } else { Some(left) }
}

fn relays_in(event: &Event) -> Vec<String> {
    let mut out = vec![];
    for t in event.tags.iter().map(|t| t.as_slice()).filter(|t| t.len() > 1 && t[0] == "relay") { if let Ok(u) = RelayUrl::parse(&t[1]) { let u = trim(&u); if !out.contains(&u) && out.len() < 5 { out.push(u); } } }
    out
}
fn npub(id: &str) -> String { PublicKey::parse(id).ok().and_then(|p| p.to_bech32().ok()).unwrap_or_else(|| id.into()) }
fn short(id: &str) -> String { let n = npub(id); if n.len() > 16 && n.is_ascii() { format!("{}…{}", &n[..9], &n[n.len() - 4..]) } else { n } }
/// How high a GIF stands in a chat, where everything is 220 wide. Photos are always square.
fn tall(dim: &str) -> u32 {
    match dim.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))) { Some((w @ 1..=100_000, h @ 1..=100_000)) => (220 * h / w).clamp(110, 330), _ => 220 }
}
pub fn file_name(about: &str) -> &'static str {
    let v: Value = serde_json::from_str(about).unwrap_or_default();
    match v["type"].as_str().unwrap_or("image/") { "image/gif" => "GIF", t if t.starts_with("image/") => "Photo", t if t.starts_with("audio/") => "Voice message", _ => "File" }
}
/// Drops control and direction-flipping characters, so a name cannot disguise itself.
pub fn clean(name: &str) -> String {
    let ok: String = name.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')).collect();
    ok.trim().chars().take(40).collect()
}
fn profile(json: &str) -> (String, u32) {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let name = ["display_name", "name"].iter().filter_map(|k| v[*k].as_str()).map(clean).find(|n| !n.is_empty()).unwrap_or_default();
    (name, v["shade"].as_u64().filter(|f| (1..=100_000).contains(f)).unwrap_or(0) as u32)
}
/// An npub or nprofile anywhere in a text.
pub fn code_in(text: &str) -> Option<PublicKey> {
    ["npub1", "nprofile1"].iter().find_map(|start| {
        let code: String = text[text.find(start)?..].chars().take_while(char::is_ascii_alphanumeric).collect();
        if *start == "npub1" { PublicKey::from_bech32(code.get(..63)?).ok() } else { Nip19Profile::from_bech32(&code).ok().map(|p| p.public_key) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_relays_are_replaced() {
        let s = |r: &[&str]| r.iter().map(|r| r.to_string()).collect::<Vec<_>>();
        let new = s(&INBOX);
        assert_eq!(moved(&s(&CLOSED), &new), Some(new.clone()));
        assert_eq!(moved(&s(&["wss://mine.example", "wss://nip17.com"]), &new), Some(s(&["wss://mine.example"])));
        assert_eq!(moved(&s(&["wss://mine.example"]), &new), None);
        assert!(CLOSED.iter().all(|c| !INBOX.contains(c)));
    }
    #[test]
    fn names_cannot_disguise_themselves() {
        assert_eq!(clean("  No\u{202E}or\u{200B}\n "), "Noor");
        assert_eq!(profile(r#"{"name":"noor","display_name":" ","shade":7}"#), ("noor".into(), 7));
        assert_eq!(profile("nonsense"), (String::new(), 0));
    }
    #[test]
    fn finds_codes_in_text() {
        let k = Keys::generate().public_key();
        assert_eq!(code_in(&format!("hey, I’m nostr:{} ok?", k.to_bech32().unwrap())), Some(k));
        assert_eq!(code_in("npub1nope"), None);
    }
}
