//! What the window knows, and everything a click can do. The engine does the real work.
use crate::{settings::Tab, shade::Look, wall::Wall, design::Face, engine::{Body, Chat, Engine, calls::{Call, MISSED, Stage}, Hit, Line, Mine, Net, Person, Update, news::{self, News}, now}, people};
use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};
use freya::prelude::*;
use serde_json::{Value, json};
use std::{collections::HashSet, path::PathBuf, rc::Rc, time::Duration};
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Clone, PartialEq)]
pub enum Pop { None, Add, Code, Found(Person), Group }

/// The small menu for one message.
#[derive(Clone, PartialEq)]
pub struct Menu { pub line: Line, pub x: f32, pub y: f32 }

#[derive(Clone, PartialEq)]
pub struct Toast { pub text: String, pub undo: Option<(&'static str, Value)>, turn: u32 }

pub struct Model {
    pub engine: Option<Engine>, pub signed: bool, pub chats: Vec<Rc<Chat>>, pub me: Mine, pub net: Net, pub prefs: Value,
    pub open: Option<String>, pub pop: Pop, pub menu: Option<Menu>, pub asks: bool, pub reply: Option<Line>, /// The message being changed
    pub edit: Option<Line>, /// Looking for words in the open chat
    pub seek: bool, pub toast: Option<Toast>, pub trying: bool, pub about: bool, /// The page about its background, in the same panel
    pub dress: bool, pub settings: Option<Tab>, pub locked: bool,
    /// Offline for long enough to say so
    pub offline: bool,
    /// The practice chat: 0 pull the shade, 1 hold a message, 2 lift the shade, 3 all done, 4 over
    pub lesson: Option<u8>,
    /// A version to update to
    pub news: Option<News>,
    /// Somebody on the line, and whether the call covers the conversation
    pub call: Option<Call>, pub call_open: bool,
    /// The demo stands still at one moment, so its pictures can be compared
    clock: Option<i64>,
    turn: u32,
}

/// The picture somebody picked in Shade, or one worked out from their key, the same as on the phone.
pub fn face(id: &str, picked: u32) -> Face {
    if let Some(demo) = people::face(id) { return demo; }
    if picked > 0 { return Face { seed: picked, set: (picked as usize - 1) % 5 }; }
    let hex: String = id.chars().filter(|c| c.is_ascii_digit() || ('a'..='f').contains(c)).take(8).collect();
    let n = u32::from_str_radix(&hex, 16).unwrap_or(0);
    Face { seed: n % 997 + 1, set: (n % 8) as usize }
}
pub fn face_of(p: &Person) -> Face { face(&p.id, p.face) }
pub fn chat_face(c: &Chat) -> Face {
    match &c.members[..] { [one] => face_of(one), _ => face(c.id.strip_prefix('g').unwrap_or(&c.id), 0) }
}
pub fn says(l: &Line) -> String {
    if l.flag == "peek" && !l.mine { return "Peek message".into(); }
    match &l.body { Body::Text(t) => t.clone(), Body::Photo => "Photo".into(), Body::Gif(_) => "GIF".into(), Body::Voice { .. } => "Voice message".into(), Body::Note(t) => t.clone() }
}
impl Chat {
    pub fn crowd(&self) -> bool { self.members.len() > 1 }
    /// Who wrote a line, by name.
    pub fn author(&self, l: &Line) -> String { if l.mine { "You".into() } else { self.members.iter().find(|p| p.id == l.from).map_or(self.title.clone(), |p| p.name.clone()) } }
}

impl Model {
    pub fn demo() -> Self {
        let (chats, clock) = people::chats();
        Self { signed: true, me: Mine { name: "Mira".into(), npub: "npub1demo".into(), id: "demo:1:0:Mira".into(), face: 1, saved: false }, net: Net { online: true, relays: vec![] },
            open: Some(chats[5].id.clone()), chats: chats.into_iter().map(Rc::new).collect(), clock: Some(clock), prefs: json!({"pinned": people::pinned()}), ..Self::empty(None) }
    }
    fn empty(engine: Option<Engine>) -> Self {
        Self { engine, signed: false, chats: vec![], me: Mine::default(), net: Net { online: true, relays: vec![] }, prefs: json!({}), open: None, pop: Pop::None, menu: None, asks: false, reply: None, edit: None, seek: false, toast: None, trying: false, about: false, dress: false, settings: None, locked: false, lesson: None, news: None, call: None, call_open: false, offline: false, clock: None, turn: 0 }
    }
    /// A made-up chat to try the shade in. Nothing here is saved or sent.
    pub fn lesson(me: Mine) -> Self {
        let id = "demo:4:5:Practice".to_string();
        let said = [(false, "Surprise party for Noor on Saturday"), (true, "I’ll bring the cake"), (false, "Wait, isn’t Noor sitting next to you?"), (true, "Yes"), (false, "Quick, pull the shade!")];
        let thread = said.iter().enumerate().map(|(n, (mine, text))| Line { id: format!("practice-{n}"), mine: *mine, from: if *mine { String::new() } else { id.clone() }, at: now(), mark: String::new(), flag: String::new(), re: String::new(), body: Body::Text((*text).into()), mood: String::new(), my_mood: String::new() }).collect();
        let chat = Chat { id: id.clone(), title: "Practice".into(), asking: false, at: now(), unread: false, members: vec![Person { id: id.clone(), name: "Practice".into(), face: 0 }], thread, timer: 0 };
        Self { signed: true, me, chats: vec![Rc::new(chat)], open: Some(id), lesson: Some(0), ..Self::empty(None) }
    }
    pub fn live(engine: Engine) -> Self { let mut m = Self::empty(Some(engine)); m.load(); m.locked = m.signed && m.on("Lock"); m }
    fn load(&mut self) {
        let Some(e) = self.engine.clone() else { return };
        self.signed = e.signed_in();
        if !self.signed { return; }
        (self.me, self.prefs, self.news) = (e.mine(), e.settings(), e.news());
        self.chats = e.chats().into_iter().map(Rc::new).collect();
    }

    pub fn flag(&self, key: &str, id: &str) -> bool { match &self.prefs[key][id] { Value::Bool(b) => *b, Value::Null => false, _ => true } }
    pub fn my_face(&self) -> Face { face(&self.me.id, self.me.face) }
    pub fn chat(&self, id: &str) -> Option<Rc<Chat>> { self.chats.iter().find(|c| c.id == id).cloned() }
    pub fn current(&self) -> Option<Rc<Chat>> { self.chat(self.open.as_deref()?) }
    pub fn shaded(&self, id: &str) -> bool { self.flag("shaded", id) }
    /// The chats in the list: friends who are neither blocked nor removed.
    pub fn listed(&self) -> impl Iterator<Item = &Rc<Chat>> { self.chats.iter().filter(|c| !c.asking && !self.flag("blocked", &c.id) && !self.flag("gone", &c.id)) }
    pub fn asks(&self) -> Vec<Rc<Chat>> {
        if self.prefs["reach"] == "Friends only" { return vec![]; }
        self.chats.iter().filter(|c| c.asking && !c.thread.is_empty() && !self.flag("no", &c.id) && !self.flag("blocked", &c.id)).cloned().collect()
    }
    pub fn friends(&self) -> Vec<Person> {
        let mut all: Vec<Person> = self.listed().filter(|c| !c.crowd()).filter_map(|c| c.members.first().map(|p| Person { name: c.title.clone(), ..p.clone() })).collect();
        all.sort_by_key(|p| p.name.to_lowercase());
        all
    }
    pub fn all_shaded(&self) -> bool { let mut any = false; self.listed().all(|c| { any = true; self.shaded(&c.id) }) && any }

    fn now(&self) -> i64 { self.clock.unwrap_or_else(now) }
    pub fn time(&self, at: i64) -> String {
        let (now, then) = (self.now(), local(at));
        let days = days(now, at);
        if now - at < 60 { "now".into() } else if days < 1 { then.format("%H:%M").to_string() } else if days < 7 { then.format("%a").to_string() } else { then.format("%-d %b").to_string() }
    }
    pub fn day(&self, at: i64) -> String {
        match days(self.now(), at) { ..=0 => "Today".into(), 1 => "Yesterday".into(), 2..=6 => local(at).format("%A").to_string(), _ => local(at).format("%-d %B").to_string() }
    }

    /// The switches. Those not touched yet stand as in the design, except that nobody is locked out unasked.
    pub fn on(&self, key: &str) -> bool { self.prefs["on"][key].as_bool().unwrap_or(!matches!(key, "Preview" | "Lock" | "Away")) }
    pub fn zoom(&self) -> f32 { match self.prefs["size"].as_str() { Some("Large") => 1.15, Some("Largest") => 1.3, _ => 1. } }

    pub fn wall(&self, id: &str) -> Wall { Wall::read(if self.prefs["walls"][id].is_object() { &self.prefs["walls"][id] } else { &self.prefs["wall"] }) }
    pub fn look(&self, id: &str) -> Look { Look::named(self.prefs["styles"][id].as_str().or(self.prefs["style"].as_str()).unwrap_or("")) }
    pub fn set_one(&mut self, key: &'static str, id: &str, value: Value) {
        let mut all = self.prefs[key].clone();
        if !all.is_object() { all = json!({}); }
        all[id] = value;
        self.keep(key, all);
    }

    pub fn keep(&mut self, key: &'static str, value: Value) {
        if let Some(e) = &self.engine { e.set_setting(key, value.clone()); }
        self.prefs[key] = value;
    }
    pub fn set_flag(&mut self, key: &'static str, id: &str, on: bool) {
        if self.flag(key, id) == on { return; }
        let mut all = self.prefs[key].clone();
        if !all.is_object() { all = json!({}); }
        all[id] = json!(on);
        self.keep(key, all);
    }
    fn put(&mut self, c: Chat) {
        // A removed chat comes back when somebody writes in it
        let newer = self.chat(&c.id).is_some_and(|old| old.thread.last().map(|l| &l.id) != c.thread.last().map(|l| &l.id)) && c.thread.last().is_some_and(|l| !l.mine);
        if newer { self.set_flag("gone", &c.id, false); }
        self.chats.retain(|x| x.id != c.id);
        let at = self.chats.partition_point(|x| x.at > c.at);
        self.chats.insert(at, Rc::new(c));
    }
}
fn local(at: i64) -> DateTime<Local> { Local.timestamp_opt(at, 0).single().unwrap_or_default() }
fn days(now: i64, at: i64) -> i32 { local(now).num_days_from_ce() - local(at).num_days_from_ce() }

pub type State_ = State<Model>;

/// Keeps the window in step with the engine.
pub fn listen(mut model: State_, mut updates: UnboundedReceiver<Update>) {
    let front = Platform::get().current_window().is_app_focused;
    spawn_in_window(async move {
        while let Some(update) = updates.recv().await {
            // Several often come together. One redraw is enough for all of them
            let mut batch = vec![update];
            while let Ok(u) = updates.try_recv() { batch.push(u); }
            let (mut alerts, mut fell, mut call) = (vec![], false, None);
            {
                let mut m = model.write();
                for u in batch {
                    match u {
                        Update::Chat(c) if m.signed => m.put(*c),
                        Update::Me(me) => m.me = me,
                        Update::Net(n) => { if n.online { m.offline = false; } else if m.net.online { fell = true; } m.net = n; }
                        Update::News(n) => m.news = n,
                        Update::Call(c) => {
                            // A new call comes to the front. After that it stays where it was put
                            if c.as_ref().map(|c| &c.id) != m.call.as_ref().map(|c| &c.id) { m.call_open = c.is_some(); }
                            m.call = c.clone();
                            call = Some(c);
                        }
                        Update::Toast(t) => alerts.push((String::new(), String::new(), t)),
                        Update::Alert { room, title, text } => alerts.push((room, title, text)),
                        _ => {}
                    }
                }
            }
            if let Some(c) = call { sound(model, c.as_ref(), front()); }
            // A moment without a connection is normal while starting or waking up
            if fell { spawn_in_window(async move { timer(Duration::from_secs(4)).await; if !model.peek().net.online { model.write().offline = true; } }); }
            for (room, title, text) in alerts {
                if title.is_empty() { note(model, text, None); continue; }
                if room.is_empty() { crate::mac::notify("", &title, &text, false, false); continue; } // About Shade itself
                let (quiet, hide, loud, answer) = {
                    let m = model.peek();
                    let kind = if title == "Message request" { "Requests" } else if m.chat(&room).is_some_and(|c| c.crowd()) { "Groups" } else { "Messages" };
                    let night = m.on("Night") && !(7..22).contains(&Local::now().hour());
                    let hushed = ["muted", "blocked", "no"].iter().any(|k| m.flag(k, &room)) || (kind == "Requests" && m.prefs["reach"] == "Friends only");
                    // A shaded chat keeps its words to itself, also outside the window
                    (hushed || night || !m.on(kind), m.locked || m.shaded(&room) || !m.on("Preview"), m.on("Sound"),
                    // Nobody writes in your name while Shade is locked, and a stranger is accepted first
                    kind != "Requests" && !m.locked)
                };
                if !quiet { crate::mac::notify(&room, &title, if hide && text != MISSED { "New message" } else { &text }, loud, answer); }
            }
        }
    });
}

/// Rings, or plays the tone while the other side rings, and tells about a call when Shade isn't in front.
fn sound(model: State_, call: Option<&Call>, front: bool) {
    let stage = call.map(|c| c.stage);
    let m = model.peek();
    let hushed = call.is_some_and(|c| ["muted", "blocked", "no"].iter().any(|k| m.flag(k, &c.who)));
    let night = m.on("Night") && !(7..22).contains(&Local::now().hour());
    crate::mac::ring(match stage { Some(Stage::Ringing) if m.on("Sound") && !night && !hushed => Some(crate::mac::Ring::Bell), Some(Stage::Calling) => Some(crate::mac::Ring::Tone), _ => None });
    match call { Some(c) if c.stage == Stage::Ringing => if !front && !hushed && let Some(chat) = m.chat(&c.who) { crate::mac::ringing(&c.who, &chat.title, !m.locked); }, _ => crate::mac::rung() }
}
pub fn may_call(m: &Model, c: &Chat) -> bool { !c.crowd() && !c.asking && m.lesson.is_none() && m.engine.as_ref().is_none_or(|e| e.may_call(&c.id)) }
// The question about the microphone comes first, so nobody is on the line while it is asked
fn with_mic(model: State_, then: impl FnOnce(Engine) + 'static) {
    spawn_in_window(async move {
        if !crate::mac::may_record().await { return note(model, "Allow the microphone in System Settings", None); }
        if let Some(e) = model.peek().engine.clone() { then(e); }
    });
}
pub fn call(mut model: State_, who: &str) {
    if model.peek().call.is_some() { model.write().call_open = true; return; }
    let who = who.to_string();
    with_mic(model, move |e| e.call(&who));
}
pub fn answer_call(mut model: State_, id: &str) { let id = id.to_string(); model.write().call_open = true; with_mic(model, move |e| e.answer_call(&id)); }
pub fn end_call(model: State_, id: &str) { if let Some(e) = &model.peek().engine { e.end_call(id); } }
pub fn mute_call(model: State_, on: bool) { if let Some(e) = model.peek().engine.clone() { e.mute_call(on); } }

/// Opens the page with the newest version in the browser.
pub fn update() { let _ = std::process::Command::new("/usr/bin/open").arg(news::PAGE).spawn().map(|mut p| std::thread::spawn(move || p.wait())); }
pub fn hide_news(mut model: State_) {
    let mut m = model.write();
    if let Some(e) = &m.engine { e.hide_news(); }
    if let Some(n) = &mut m.news { n.hid = true; }
}

/// Clicks on notifications open their chat, and answers typed there are sent.
pub fn answer(mut model: State_) {
    crate::mac::tidy();
    let Some(mut answers) = crate::mac::answers() else { return };
    spawn_in_window(async move {
        while let Some(a) = answers.recv().await {
            let known = model.peek().chat(&a.room).is_some();
            let call = model.peek().call.clone().filter(|c| c.who == a.room && c.stage == Stage::Ringing);
            if let Some(c) = call && !model.peek().locked && a.text.is_none() {
                match a.act { crate::mac::Act::Take => answer_call(model, &c.id), crate::mac::Act::Drop => end_call(model, &c.id), crate::mac::Act::Open => model.write().call_open = true }
                continue;
            }
            if a.act == crate::mac::Act::Drop { continue; }
            match (a.text.as_deref().map(str::trim), model.peek().engine.clone()) {
                _ if !known => {}
                (Some(text), Some(e)) => if !text.is_empty() && !model.peek().locked { e.send(&a.room, text, "", false); e.seen(&a.room); },
                _ => open(model, &a.room),
            }
        }
    });
}

/// A short message at the bottom. With `undo`, what a setting was before.
pub fn note(mut model: State_, text: impl Into<String>, undo: Option<(&'static str, Value)>) {
    let ms = if undo.is_some() { 5000 } else { 1800 };
    let turn = { let mut m = model.write(); m.turn += 1; let turn = m.turn; m.toast = Some(Toast { text: text.into(), undo, turn }); turn };
    spawn_in_window(async move {
        timer(Duration::from_millis(ms)).await;
        if model.peek().toast.as_ref().is_some_and(|t| t.turn == turn) { model.write().toast = None; }
    });
}
const LOOKS: [&str; 4] = ["wall", "walls", "style", "styles"];
/// This chat's background and shade, for every chat.
pub fn look_everywhere(mut model: State_, id: &str) {
    let was = { let m = model.peek(); Value::Object(LOOKS.iter().map(|k| (k.to_string(), m.prefs[*k].clone())).collect()) };
    { let mut m = model.write(); let (wall, look) = (m.wall(id).save(), m.look(id).name()); m.keep("wall", wall); m.keep("style", json!(look)); m.keep("walls", json!({})); m.keep("styles", json!({})); }
    note(model, "Used for all chats", Some(("looks", was)));
}
/// Asks for a photo and puts it behind one chat.
pub fn pick_wall(model: State_, id: &str) {
    let id = id.to_string();
    spawn_in_window(async move {
        let Some(file) = rfd::AsyncFileDialog::new().add_filter("Photos", &["jpg", "jpeg", "png", "webp", "gif", "heic", "heif"]).pick_file().await else { return };
        photo_wall(model, &id, file.path().to_owned());
    });
}
pub fn photo_wall(mut model: State_, id: &str, file: PathBuf) {
    let id = id.to_string();
    ask(model, move |e| async move { tokio::task::spawn_blocking(move || e.photos.add_wall(&file).ok()).await.ok().flatten() }, move |got| match got {
        Some(photo) => model.write().set_one("walls", &id, Wall { kind: 5, set: None, photo }.save()),
        None => note(model, "Couldn’t open that photo", None),
    });
}
pub fn undo(mut model: State_) {
    let mut m = model.write();
    let Some(Toast { undo: Some((key, was)), .. }) = m.toast.take() else { return };
    if key == "looks" { for k in LOOKS { m.keep(k, was[k].clone()); } } else { m.keep(key, was); }
}

/// Runs something slow of the engine's on its own threads, then `then` back here.
pub fn ask<T: Send + 'static, F: Future<Output = T> + Send + 'static>(model: State_, work: impl FnOnce(Engine) -> F, then: impl FnOnce(T) + 'static) {
    let Some(e) = model.peek().engine.clone() else { return };
    let job = e.run.spawn(work(e.clone()));
    spawn_in_window(async move { if let Ok(v) = job.await { then(v); } });
}

pub fn open(mut model: State_, id: &str) {
    let mut m = model.write();
    m.call_open = false;
    (m.open, m.asks, m.reply, m.edit, m.seek, m.menu, m.pop, m.settings, m.dress) = (Some(id.into()), false, None, None, false, None, Pop::None, None, false);
    if m.engine.is_none() && let Some(c) = m.chats.iter_mut().find(|c| c.id == id) { Rc::make_mut(c).unread = false; }
}
/// Opens a chat the engine has just made.
pub fn arrive(mut model: State_, room: &str) {
    { let mut m = model.write(); m.load(); m.set_flag("gone", room, false); m.set_flag("no", room, false); m.toast = None; }
    open(model, room);
}
pub fn accept(mut model: State_, id: &str) {
    if let Some(e) = model.peek().engine.clone() { e.accept(id); }
    { let mut m = model.write(); if let Some(c) = m.chats.iter_mut().find(|c| c.id == id) { Rc::make_mut(c).asking = false; } }
    open(model, id);
}
pub fn decline(mut model: State_, ids: &[String], text: String) {
    let was = model.peek().prefs["no"].clone();
    { let mut m = model.write(); for id in ids { m.set_flag("no", id, true); } }
    note(model, text, Some(("no", was)));
}
pub fn befriend(model: State_, id: &str) {
    let made = model.peek().engine.as_ref().map(|e| e.befriend(id));
    match made { Some(Ok(room)) => arrive(model, &room), Some(Err(p)) => note(model, p.to_string(), None), None => {} }
}
pub fn group(model: State_, title: &str, people: &HashSet<String>) {
    let people: Vec<String> = people.iter().cloned().collect();
    let made = model.peek().engine.as_ref().map(|e| e.group(title, &people));
    match made { Some(Ok(room)) => arrive(model, &room), Some(Err(p)) => note(model, p.to_string(), None), None => {} }
}
pub fn send(mut model: State_, room: &str, text: &str) {
    let re = model.write().reply.take().map(|l| l.id).unwrap_or_default();
    if let Some(e) = model.peek().engine.clone() { return e.send(room, text, &re, false); }
    let mut m = model.write();
    let at = m.now();
    let Some(mut c) = m.chat(room).map(Rc::unwrap_or_clone) else { return };
    c.at = at;
    c.thread.push(Line { id: format!("demo-{}", c.thread.len()), mine: true, from: m.me.id.clone(), at, mark: String::new(), flag: String::new(), re, body: Body::Text(text.into()), mood: String::new(), my_mood: String::new() });
    m.put(c);
}
pub fn send_photos(model: State_, room: &str, files: &[PathBuf]) {
    if let Some(e) = &model.peek().engine { for f in files { e.send_photo(room, f, false); } }
}
pub fn send_voice(model: State_, room: &str, data: &[u8], secs: u32, wave: Vec<u8>) {
    if let Some(e) = model.peek().engine.clone() { return e.send_voice(room, data, secs, &wave); }
    change(model, |c| c.thread.push(Line { id: format!("demo-{}", c.thread.len()), mine: true, from: String::new(), at: c.at, mark: String::new(), flag: String::new(), re: String::new(), body: Body::Voice { secs, wave }, mood: String::new(), my_mood: String::new() }));
}
pub fn react(mut model: State_, line: &Line, emoji: &str) {
    let Some(room) = model.peek().open.clone() else { return };
    let to = if line.my_mood == emoji { "" } else { emoji };
    model.write().menu = None;
    if let Some(e) = model.peek().engine.clone() { return e.react(&room, &line.id, to); }
    let mut m = model.write();
    if let Some(l) = m.chats.iter_mut().find(|c| c.id == room).and_then(|c| Rc::make_mut(c).thread.iter_mut().find(|l| l.id == line.id)) { (l.mood, l.my_mood) = (to.into(), to.into()); }
}
/// Whether a message can still be changed: your own words, once they are on their way.
pub fn can_edit(l: &Line) -> bool { l.mine && l.flag != "peek" && matches!(l.body, Body::Text(_)) }
pub fn edit(mut model: State_, line: &Line, text: &str) {
    model.write().edit = None;
    if let Some(e) = model.peek().engine.clone() { return e.edit(&line.id, text); }
    change(model, |c| if let Some(l) = c.thread.iter_mut().find(|l| l.id == line.id && l.body != Body::Text(text.into())) { (l.body, l.flag) = (Body::Text(text.into()), "edited".into()); });
}
/// Takes a message back everywhere, as far as other people's apps go along with it.
pub fn unsend(mut model: State_, line: &Line) {
    model.write().menu = None;
    if let Some(e) = model.peek().engine.clone() { e.unsend(&line.id); } else { change(model, |c| c.thread.retain(|l| l.id != line.id)); }
    note(model, "Asked everyone’s app to delete it", None);
}
pub fn set_timer(model: State_, room: &str, secs: i64) {
    if let Some(e) = model.peek().engine.clone() { return e.set_timer(room, secs); }
    change(model, |c| c.timer = secs);
}
/// Changes the open chat of the demo.
fn change(mut model: State_, work: impl FnOnce(&mut Chat)) {
    let mut m = model.write();
    let room = m.open.clone();
    if let Some(c) = m.chats.iter_mut().find(|c| Some(&c.id) == room.as_ref()) { work(Rc::make_mut(c)); }
}
/// Opens the search in a chat. Behind the shade there is nothing to be found.
pub fn seek(mut model: State_) {
    let Some(id) = model.peek().open.clone() else { return };
    if model.peek().shaded(&id) { return note(model, "Lift the shade to search", None); }
    let mut m = model.write();
    m.seek = !m.seek;
}
/// Messages with these words, the newest first.
pub fn search(model: State_, chat: &Chat, words: &str, then: impl FnOnce(Vec<Hit>) + 'static) {
    let (room, words) = (chat.id.clone(), words.trim().to_lowercase());
    if words.is_empty() { return then(vec![]); }
    if model.peek().engine.is_some() { return ask(model, move |e| async move { tokio::task::spawn_blocking(move || e.search(&room, &words)).await.unwrap_or_default() }, then); }
    then(chat.thread.iter().rev().filter_map(|l| match &l.body { Body::Text(t) if t.to_lowercase().contains(&words) => Some(Hit { id: l.id.clone(), at: l.at, who: chat.author(l), text: t.clone() }), _ => None }).collect());
}
/// Hides one message on this computer.
pub fn hide(mut model: State_, line: &Line) {
    let Some(room) = model.peek().open.clone() else { return };
    let was = model.peek().prefs["cut"].clone();
    { let mut m = model.write(); let mut all = if was.is_object() { was.clone() } else { json!({}) }; if !all[&room].is_object() { all[&room] = json!({}); } all[&room][&line.id] = json!(true); m.keep("cut", all); m.menu = None; }
    note(model, "Message hidden", Some(("cut", was)));
}
pub fn copy(model: State_, text: String, done: &str) {
    let ok = Clipboard::set(text).is_ok();
    note(model, if ok { done } else { "Couldn’t copy" }, None);
}
/// A key does not stay on the clipboard for the next app to find.
pub fn copy_secret(model: State_, secret: String) {
    copy(model, secret.clone(), "Key copied for one minute");
    spawn_in_window(async move { timer(Duration::from_secs(60)).await; if Clipboard::get().is_ok_and(|now| now == secret) { let _ = Clipboard::set(String::new()); } });
}
pub fn reconnect(mut model: State_) {
    if model.peek().trying { return; }
    model.write().trying = true;
    if let Some(e) = &model.peek().engine { e.reconnect(); }
    spawn_in_window(async move { timer(Duration::from_millis(1300)).await; model.write().trying = false; });
}
pub fn nickname(mut model: State_, id: &str, nick: &str) {
    let mut m = model.write();
    let mut all = m.prefs["nicks"].clone();
    if !all.is_object() { all = json!({}); }
    all[id] = json!(nick.trim().chars().take(30).collect::<String>());
    m.keep("nicks", all);
    m.load();
}
/// Takes a chat out of the list, with a way back.
pub fn away(mut model: State_, id: &str, key: &'static str, text: String) {
    let was = model.peek().prefs[key].clone();
    { let mut m = model.write(); m.set_flag(key, id, true); (m.about, m.open, m.reply, m.edit, m.seek) = (false, None, None, None, false); }
    note(model, text, Some((key, was)));
}
pub fn flip(mut model: State_, key: &'static str) {
    let mut m = model.write();
    let mut on = m.prefs["on"].clone();
    if !on.is_object() { on = json!({}); }
    on[key] = json!(!m.on(key));
    m.keep("on", on);
}
/// Both ways only after the Mac has checked who is asking.
pub fn lock_on_open(model: State_) {
    spawn_in_window(async move { if crate::mac::prove("change this setting").await { flip(model, "Lock"); } });
}
pub fn unlock(mut model: State_) {
    if model.peek().trying { return; }
    model.write().trying = true;
    spawn_in_window(async move { let ok = crate::mac::prove("open your chats").await; let mut m = model.write(); m.trying = false; if ok { m.locked = false; } });
}
pub fn take_key(model: State_) {
    let engine = model.peek().engine.clone();
    if let Some(e) = engine && let Some(secret) = e.secret() { e.set_saved(); copy_secret(model, secret); }
}
pub fn set_me(mut model: State_, name: &str, face: u32) {
    if let Some(e) = model.peek().engine.clone() { e.set_me(name, face); }
    let mut m = model.write();
    (m.me.name, m.me.face) = (name.into(), face);
}
pub fn relays(model: State_, list: Vec<String>) { ask(model, move |e| async move { e.set_relays(&list).await }, |()| {}); }
pub fn sign_out(mut model: State_) {
    ask(model, |e| async move { e.sign_out().await }, move |()| { let mut m = model.write(); let engine = m.engine.take(); let turn = m.turn; *m = Model { turn, ..Model::empty(engine) }; });
}
/// After making an account or signing in.
pub fn enter(mut model: State_) { crate::mac::ask_to_notify(); let mut m = model.write(); m.load(); let first = m.listed().next().map(|c| c.id.clone()); m.open = first; m.lesson = Some(0); }
