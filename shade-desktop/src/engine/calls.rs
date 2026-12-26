//! Voice calls between two friends. The request travels like a message (proposed NIP-AC: a signed event in an envelope
//! relays don't keep). The sound is end-to-end encrypted and always goes through our own relay, so neither side learns
//! the other's internet address. The same steps as Calls.kt on Android.
use super::*;
use libwebrtc::{audio_source::{AudioSourceOptions, native::NativeAudioSource}, audio_track::RtcAudioTrack, ice_candidate::IceCandidate, media_stream_track::MediaStreamTrack,
    peer_connection::{AnswerOptions, OfferOptions, PeerConnection, PeerConnectionState as Link, SignalingState}, peer_connection_factory::{ContinualGatheringPolicy, IceServer, IceTransportsType, PeerConnectionFactory, RtcConfiguration, native::PeerConnectionFactoryExt},
    session_description::{SdpType, SessionDescription}, stats::RtcStats};
use std::{sync::atomic::AtomicU32, time::Instant};
use tokio::sync::watch;

/// Where to get a login for the relay that carries calls.
pub const LOGIN: &str = "https://joinshade.app/api/calls";
const OFFER: u16 = 25050;
const ANSWER: u16 = 25051;
const PATH: u16 = 25052;
const HANGUP: u16 = 25053;
const REJECT: u16 = 25054;
const AGAIN: u16 = 25055;
/// Relays don't keep these
pub(super) const ENVELOPE: u16 = 21059;
const RING_FOR: Duration = Duration::from_secs(45);
/// Seconds. An older request is about a call that is long over
const FRESH: i64 = 60;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stage { Calling, Ringing, Linking, On, Lost, Over }
/// What the screen shows of a call.
#[derive(Clone, PartialEq, Debug)]
pub struct Call { pub id: String, pub who: String, pub stage: Stage, /// When the talking started
    pub since: Option<Instant>, pub muted: bool, pub why: &'static str }

struct Live { call: Call, mine: bool, offer: String, born: Instant, /// Theirs, from before our side is ready for them
    paths: Vec<Value>, line: Option<Arc<Line>>, clock: Option<JoinHandle<()>> }
#[derive(Default)]
pub(super) struct Calls { now: Mutex<Option<Live>>, loud: AtomicU32 }

impl Engine {
    pub fn call_now(&self) -> Option<Call> { hold(&self.calls.now).as_ref().map(|l| l.call.clone()) }
    /// How loud the other side is now, 0 to 1.
    pub fn loud(&self) -> f32 { f32::from_bits(self.calls.loud.load(SeqCst)) }
    fn listed(&self, what: &str, room: &str) -> bool { self.settings()[what][room].as_bool().unwrap_or(false) }
    pub fn may_call(&self, who: &str) -> bool { self.signed_in() && !self.setup.calls.is_empty() && who != self.me() && self.store.room(who).is_some_and(|r| r.members.len() == 1) && !self.is_request(who) && !self.listed("blocked", who) }
    /// Only friends can make this computer ring.
    fn may_ring(&self, who: &str) -> bool { self.may_call(who) && self.settings()["on"]["Calls"].as_bool().unwrap_or(true) }

    fn show_call(&self) { self.tell(Update::Call(self.call_now())); }
    /// Changes the call if it is still this one and still going.
    fn with_call<T>(&self, id: &str, work: impl FnOnce(&mut Live) -> T) -> Option<T> { hold(&self.calls.now).as_mut().filter(|l| l.call.id == id && l.call.stage != Stage::Over).map(work) }
    fn stage(&self, id: &str) -> Option<Stage> { self.with_call(id, |l| l.call.stage) }
    fn line(&self, id: &str) -> Option<Arc<Line>> { self.with_call(id, |l| l.line.clone()).flatten() }
    fn to_stage(&self, id: &str, stage: Stage) { self.with_call(id, |l| l.call.stage = stage); self.show_call(); }

    /* ---------- What people do ---------- */

    pub fn call(&self, who: &str) {
        if !self.may_call(who) { return; }
        let id = call_id();
        {
            let mut now = hold(&self.calls.now);
            if now.is_some() { return; }
            *now = Some(Live::new(&id, who, true, ""));
        }
        self.show_call();
        let who = who.to_string();
        self.go(|e| async move {
            let sent = async {
                let line = e.draw(&id, Stage::Calling).await?;
                let offer = line.offer(false).await?;
                Res::Ok((e.stage(&id) == Some(Stage::Calling)).then_some(offer))
            }.await;
            match sent {
                Ok(Some(offer)) => { e.signal(&who, OFFER, &id, &offer, &[("call-type", "voice")]); }
                Ok(None) => return,
                Err(p) => { e.log(format!("Call: {p}")); return e.end(&id, "Couldn’t connect", Some("")); }
            }
            let (e2, id2) = (e.clone(), id.clone());
            let clock = e.go(|_| async move { sleep(RING_FOR).await; if e2.stage(&id2) == Some(Stage::Calling) { e2.signal(&who, HANGUP, &id2, "", &[]); e2.end(&id2, "No answer", Some("")); } });
            e.set_clock(&id, clock);
        });
    }

    pub fn answer_call(&self, id: &str) {
        let Some((who, offer)) = self.with_call(id, |l| (l.call.stage == Stage::Ringing).then(|| { l.call.stage = Stage::Linking; (l.call.who.clone(), l.offer.clone()) })).flatten() else { return };
        self.show_call();
        self.patience(id);
        let id = id.to_string();
        self.go(|e| async move {
            let done = async {
                let line = e.draw(&id, Stage::Linking).await?;
                let answer = line.answer(&offer).await?;
                let Some(paths) = e.with_call(&id, |l| std::mem::take(&mut l.paths)) else { return Res::Ok(()) };
                for p in paths { line.add(&p).await; }
                e.signal(&who, ANSWER, &id, &answer, &[]);
                e.signal(&e.me(), ANSWER, &id, &answer, &[]); // My other devices stop ringing
                Ok(())
            }.await;
            if let Err(p) = done { e.log(format!("Answer: {p}")); if e.stage(&id).is_some() { e.signal(&who, HANGUP, &id, "", &[]); e.end(&id, "Couldn’t connect", Some("")); } }
        });
    }

    /// Declines, cancels or hangs up, whichever fits.
    pub fn end_call(&self, id: &str) {
        let Some((who, stage)) = self.with_call(id, |l| (l.call.who.clone(), l.call.stage)) else { return };
        if stage == Stage::Ringing {
            self.signal(&who, REJECT, id, "", &[]);
            self.signal(&self.me(), REJECT, id, "", &[]);
            self.end(id, "Declined", Some("declined"));
        } else {
            self.signal(&who, HANGUP, id, "", &[]);
            self.end(id, "Call ended", Some(""));
        }
    }
    pub fn mute_call(&self, on: bool) {
        if let Some(l) = hold(&self.calls.now).as_mut() { l.call.muted = on; if let Some(line) = &l.line { line.mute(on); } }
        self.show_call();
    }
    /// Shade is closing or somebody signs out: the other side hears that at once.
    pub(super) async fn drop_call(&self) {
        let Some(l) = hold(&self.calls.now).take() else { return };
        if l.call.stage != Stage::Over { let _ = tokio::time::timeout(Duration::from_secs(2), self.signal(&l.call.who, if l.call.stage == Stage::Ringing { REJECT } else { HANGUP }, &l.call.id, "", &[])).await; }
        self.close(l);
        self.show_call();
    }

    /* ---------- What the other side does ---------- */

    /// Something about a call, signed by whoever sent it, in an envelope relays don't keep.
    pub(super) async fn hear(&self, event: Event) {
        let Some(keys) = self.keys() else { return };
        let inside = || -> Res<Event> {
            event.verify()?;
            let e = Event::from_json(keys.nip44_decrypt(&event.pubkey, &event.content)?)?;
            e.verify()?;
            Ok(e)
        };
        let e = match inside() { Ok(e) => e, Err(p) => return self.log(format!("Could not open a call: {p}")) };
        let (kind, me, author) = (e.kind.as_u16(), self.me(), e.pubkey.to_hex());
        let tags: Vec<&[String]> = e.tags.iter().map(|t| t.as_slice()).filter(|t| t.len() > 1).collect();
        let to: Vec<&String> = tags.iter().filter(|t| t[0] == "p").map(|t| &t[1]).collect();
        // Group calls come later
        if !(OFFER..=AGAIN).contains(&kind) || (author != me && to != [&me]) { return; }
        let Some(id) = tags.iter().find(|t| t[0] == "call-id").map(|t| t[1].as_str()).filter(|i| (8..=64).contains(&i.len())) else { return };
        if (now() - e.created_at.as_secs() as i64).abs() > FRESH || e.content.len() > 60_000 { return; }
        let voice = !tags.iter().any(|t| t[0] == "call-type" && t[1] != "voice");
        self.heard(&author, kind, id, &e.content, voice).await;
    }
    async fn heard(&self, author: &str, kind: u16, id: &str, content: &str, voice: bool) {
        let stage = self.stage(id);
        if author == self.me() {
            // Answered or declined on another device of mine
            if stage == Some(Stage::Ringing) && matches!(kind, ANSWER | REJECT) { self.end(id, if kind == ANSWER { "Answered on another device" } else { "Declined" }, None); }
            return;
        }
        if kind == OFFER { return self.asked(author, id, content, voice); }
        let (Some(stage), Some(true)) = (stage, self.with_call(id, |l| l.call.who == author)) else { return };
        match kind {
            ANSWER => {
                let Some(line) = self.line(id) else { return };
                if stage == Stage::Calling { self.to_stage(id, Stage::Linking); self.patience(id); }
                if let Err(p) = line.settle(content).await { return self.log(format!("Their answer: {p}")); }
                for p in self.with_call(id, |l| std::mem::take(&mut l.paths)).unwrap_or_default() { line.add(&p).await; }
            }
            PATH => {
                let Ok(path) = serde_json::from_str::<Value>(content) else { return };
                match self.line(id).filter(|l| l.settled.load(SeqCst)) { Some(line) => line.add(&path).await, None => { self.with_call(id, |l| if l.paths.len() < 50 { l.paths.push(path) }); } }
            }
            HANGUP => self.end(id, if stage == Stage::Ringing { "Missed call" } else { "Call ended" }, Some("")),
            REJECT if stage == Stage::Calling => if content == "busy" { self.end(id, "Busy", Some("none")) } else { self.end(id, "Declined", Some("refused")) },
            AGAIN => if let Some(line) = self.line(id) && let Ok(answer) = line.answer(content).await { self.signal(author, ANSWER, id, &answer, &[]); },
            _ => {}
        }
    }
    fn asked(&self, author: &str, id: &str, offer: &str, voice: bool) {
        // Strangers never find out whether anybody is there
        if !self.may_ring(author) || self.store.message(&format!("call-{id}")).is_some() { return; }
        let was = self.call_now().filter(|c| c.stage != Stage::Over);
        if was.as_ref().is_some_and(|c| c.id == id) { return; }
        // Both called at the same moment. Both sides pick the same one of the two calls.
        let both = was.as_ref().is_some_and(|c| c.who == author && c.stage == Stage::Calling);
        if both && author > self.me().as_str() { return; }
        if !voice || (was.is_some() && !both) {
            self.signal(author, REJECT, id, "busy", &[]);
            if voice { self.call_note(author, id, "missed", 0); }
            return;
        }
        let old = hold(&self.calls.now).replace(Live::new(id, author, false, offer));
        if let Some(l) = old { self.close(l); }
        self.show_call();
        if both { return self.answer_call(id); }
        let (e, i) = (self.clone(), id.to_string());
        let clock = self.go(|_| async move { sleep(RING_FOR + Duration::from_secs(5)).await; if e.stage(&i) == Some(Stage::Ringing) { e.end(&i, "Missed call", Some("")); } });
        self.set_clock(id, clock);
    }

    /* ---------- Inside ---------- */

    fn set_clock(&self, id: &str, clock: JoinHandle<()>) {
        let mut new = Some(clock);
        let old = self.with_call(id, |l| std::mem::replace(&mut l.clock, new.take())).flatten();
        for c in old.into_iter().chain(new) { c.abort(); }
    }
    // Gives up when the sound can't find its way
    fn patience(&self, id: &str) {
        let (e, i) = (self.clone(), id.to_string());
        let clock = self.go(|_| async move {
            sleep(Duration::from_secs(25)).await;
            let Some((who, talked)) = e.with_call(&i, |l| matches!(l.call.stage, Stage::Linking | Stage::Lost).then(|| (l.call.who.clone(), l.call.since.is_some()))).flatten() else { return };
            e.signal(&who, HANGUP, &i, "", &[]);
            e.end(&i, if talked { "Connection lost" } else { "Couldn’t connect" }, Some(""));
        });
        self.set_clock(id, clock);
    }
    /// The line to the other side, unless the call has moved on in the meantime.
    async fn draw(&self, id: &str, stage: Stage) -> Res<Arc<Line>> {
        let (e, i) = (self.clone(), id.to_string());
        let line = tokio::task::spawn_blocking(move || Line::new(e.clone(), i, e.login()?)).await??;
        let kept = self.with_call(id, |l| if l.call.stage == stage { line.mute(l.call.muted); l.line = Some(line.clone()); true } else { false });
        if kept == Some(true) { return Ok(line); }
        hang(line);
        Err("Over already".into())
    }
    fn login(&self) -> Res<IceServer> {
        let ask = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).build());
        let v: Value = serde_json::from_str(&ask.get(&self.setup.calls).call()?.body_mut().read_to_string()?)?;
        let of = |k: &str| v[k].as_str().map(String::from).ok_or("No login for calls");
        Ok(IceServer { urls: v["urls"].as_array().ok_or("No call relay")?.iter().filter_map(|u| u.as_str().map(String::from)).collect(), username: of("username")?, password: of("credential")? })
    }
    fn linked(&self, id: &str, link: Link) {
        self.log(format!("Line: {link:?}"));
        match link {
            Link::Connected => {
                let Some((first, clock)) = self.with_call(id, |l| matches!(l.call.stage, Stage::Linking | Stage::Lost).then(|| { l.call.stage = Stage::On; let first = l.call.since.is_none(); l.call.since.get_or_insert_with(Instant::now); (first, l.clock.take()) })).flatten() else { return };
                if let Some(c) = clock { c.abort(); }
                self.show_call();
                if first { let id = id.to_string(); self.go(|e| async move { while let Some(line) = e.line(&id) { e.calls.loud.store(line.level().await.unwrap_or(0.).to_bits(), SeqCst); sleep(Duration::from_millis(100)).await; } e.calls.loud.store(0, SeqCst); }); }
            }
            Link::Disconnected | Link::Failed => {
                let Some((mine, who)) = self.with_call(id, |l| (l.call.stage == Stage::On).then(|| { l.call.stage = Stage::Lost; (l.mine, l.call.who.clone()) })).flatten() else { return };
                self.show_call();
                self.patience(id);
                // A change of network. The one who called finds the new way
                if mine { let id = id.to_string(); self.go(|e| async move { while e.stage(&id) == Some(Stage::Lost) { if let Some(line) = e.line(&id) && let Ok(offer) = line.offer(true).await { e.signal(&who, AGAIN, &id, &offer, &[]); } sleep(Duration::from_secs(6)).await; } }); }
            }
            _ => {}
        }
    }
    fn close(&self, l: Live) {
        if let Some(c) = l.clock { c.abort(); }
        if let Some(line) = l.line { hang(line); }
    }
    /// `note` is what stays in the chat: "" works it out, None leaves nothing.
    fn end(&self, id: &str, why: &'static str, note: Option<&str>) {
        let Some((call, mine, born, line, clock)) = self.with_call(id, |l| { let was = l.call.clone(); (l.call.stage, l.call.why) = (Stage::Over, why); (was, l.mine, l.born, l.line.take(), l.clock.take()) }) else { return };
        if let Some(line) = line { hang(line); }
        let kept = match note { Some("") => Some(if call.since.is_some() { "done" } else if call.stage == Stage::Ringing { "missed" } else if mine { "none" } else { "failed" }), n => n };
        if let Some(kept) = kept {
            self.call_note(&call.who, id, kept, call.since.map_or(0, |s| s.elapsed().as_secs()));
            // Their phone may have been off. This waits for them like any message
            if mine && kept == "none" && call.stage == Stage::Calling && born.elapsed() > Duration::from_secs(3) { self.leave_call(&call.who, id); }
        }
        self.show_call();
        let id = id.to_string();
        self.go(|e| async move {
            sleep(Duration::from_millis(1600)).await;
            { let mut now = hold(&e.calls.now); if now.as_ref().is_some_and(|l| l.call.id == id) { *now = None; } else { return; } }
            e.show_call();
        });
        // Last, because this may be running on that very clock
        if let Some(c) = clock { c.abort(); }
    }

    /// Sends something about a call. Nobody has to wait for it: the call notices by itself when nothing comes back.
    fn signal(&self, who: &str, kind: u16, call: &str, content: &str, more: &[(&str, &str)]) -> JoinHandle<()> {
        let tags: Vec<Tag> = [("p", who), ("call-id", call), ("alt", "WebRTC call")].iter().chain(more).map(|(k, v)| Tag::custom(*k, [*v])).collect();
        let (who, content) = (who.to_string(), content.to_string());
        self.go(|e| async move {
            let Some(keys) = e.keys() else { return };
            let wrapped = || -> Res<Event> {
                let inside = EventBuilder::new(Kind::from(kind), content).tags(tags).finalize(&keys)?;
                let once = Keys::generate();
                Ok(EventBuilder::new(Kind::from(ENVELOPE), once.nip44_encrypt(&PublicKey::parse(&who)?, &inside.as_json())?).tags([Tag::custom("p", [&who])]).finalize(&once)?)
            };
            let event = match wrapped() { Ok(v) => v, Err(p) => return e.log(format!("Signal: {p}")) };
            let relays = e.inbox_of(&who).await;
            for url in &relays { if !e.up(url).await { e.attach(url).await; } }
            if e.deliver(&event, &relays).await.is_empty() { e.log(format!("Nobody took call message {kind}")); }
        })
    }

    /// What stays in the chat after a call.
    pub(super) fn call_note(&self, who: &str, id: &str, how: &str, secs: u64) {
        let theirs = matches!(how, "missed" | "declined");
        let note = Message { id: format!("call-{id}"), room: who.into(), author: if theirs { who.into() } else { self.me() }, at: now(), kind: 17, text: json!({"call": how, "secs": secs}).to_string(), expires: self.fades(who), ..Default::default() };
        if !self.store.add(&note, None) { return; }
        if hold(&self.looking).as_deref() == Some(who) { self.store.read(who, now()); }
        else if how == "missed" { self.tell(Update::Alert { room: who.into(), title: self.name(who), text: MISSED.into() }); }
        self.touch(who);
    }
    /// Tells somebody whose phone was off that I called. Apps that don't know about this show the words.
    fn leave_call(&self, who: &str, id: &str) {
        let Some(r) = self.store.room(who) else { return };
        self.pass(&r, 14, 18, "I tried to call you", "", vec![Tag::custom("shade", ["call"]), Tag::custom("call-id", [id])], self.fades(who));
    }
}
pub const MISSED: &str = "Missed call";

/// The words for a call that is over, from what `call_note` kept.
pub(super) fn call_words(about: &Value, name: &str) -> Option<String> {
    let secs = about["secs"].as_u64().unwrap_or(0);
    Some(match about["call"].as_str()? {
        "done" => format!("Voice call, {}", match secs { 1 => "1 second".into(), 0..60 => format!("{secs} seconds"), 60..120 => "1 minute".into(), _ => format!("{} minutes", secs / 60) }),
        "missed" => MISSED.into(),
        "declined" => "You declined a call".into(),
        "none" | "refused" => format!("{name} didn’t answer"),
        _ => "The call didn’t connect".into(),
    })
}

impl Live {
    fn new(id: &str, who: &str, mine: bool, offer: &str) -> Self {
        Self { call: Call { id: id.into(), who: who.into(), stage: if mine { Stage::Calling } else { Stage::Ringing }, since: None, muted: false, why: "" }, mine, offer: offer.into(), born: Instant::now(), paths: vec![], line: None, clock: None }
    }
}
fn call_id() -> String {
    let mut b = random::<16>();
    (b[6], b[8]) = (b[6] & 0x0F | 0x40, b[8] & 0x3F | 0x80);
    let h = hex::encode(b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}
// Letting go of the microphone can take a moment, and nobody should wait for it
fn hang(line: Arc<Line>) { std::thread::spawn(move || line.close()); }

/// The line to the other side: one encrypted stream of sound each way.
struct Line { factory: PeerConnectionFactory, pc: PeerConnection, voice: RtcAudioTrack, /// Our places at the relay, until the other side has been told
    early: Arc<Mutex<Option<Vec<String>>>>, found: watch::Sender<usize>, settled: AtomicBool, gone: Arc<AtomicBool>, real: bool }

impl Line {
    fn new(engine: Engine, id: String, login: IceServer) -> Res<Arc<Self>> {
        let factory = PeerConnectionFactory::default();
        // Tests never touch the microphone or make a sound: they send a tone
        let real = !cfg!(feature = "look") && !engine.setup.test;
        let voice = if real {
            if !factory.acquire_platform_adm() { return Err("No microphone or speakers".into()); }
            factory.set_adm_recording_enabled(true);
            factory.set_adm_playout_enabled(true);
            factory.create_device_audio_track("voice") // Takes echo and noise out by itself
        } else {
            let source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 100);
            factory.create_audio_track("voice", source.clone()).also(|_| tone(&engine, source))
        };
        let mut how = RtcConfiguration::default();
        how.ice_servers = vec![login];
        how.ice_transport_type = IceTransportsType::Relay; // Never directly: that would show our address
        how.continual_gathering_policy = ContinualGatheringPolicy::GatherContinually;
        let pc = factory.create_peer_connection(how)?;
        pc.add_track(MediaStreamTrack::Audio(voice.clone()), &["shade"])?;
        let (found, _) = watch::channel(0);
        let line = Arc::new(Self { early: Arc::new(Mutex::new(Some(vec![]))), gone: Default::default(), settled: false.into(), factory, pc, voice, found, real });
        let (early, tell, e, i) = (line.early.clone(), line.found.clone(), engine.clone(), id.clone());
        line.pc.on_ice_candidate(Some(Box::new(move |c: IceCandidate| {
            let path = c.candidate();
            if !path.contains(" typ relay") { return; } // Only ever our place at the relay
            if let Some(list) = hold(&early).as_mut() { list.push(path); tell.send_modify(|n| *n += 1); return; }
            let Some(who) = e.with_call(&i, |l| l.call.who.clone()) else { return };
            e.signal(&who, PATH, &i, &json!({"candidate": path, "sdpMid": c.sdp_mid(), "sdpMLineIndex": c.sdp_mline_index()}).to_string(), &[]);
        })));
        // The library calls this on a thread of its own, which must not be kept waiting
        let gone = line.gone.clone();
        line.pc.on_connection_state_change(Some(Box::new(move |link| if !gone.load(SeqCst) { let id = id.clone(); engine.go(|e| async move { e.linked(&id, link) }); })));
        Ok(line)
    }

    async fn offer(&self, again: bool) -> Res<String> {
        if again { *hold(&self.early) = Some(vec![]); self.found.send_replace(0); }
        let offer = self.pc.create_offer(OfferOptions { ice_restart: again, offer_to_receive_audio: Some(true), offer_to_receive_video: Some(false) }).await?;
        self.pc.set_local_description(offer.clone()).await?;
        self.ready(offer).await
    }
    async fn answer(&self, theirs: &str) -> Res<String> {
        self.pc.set_remote_description(SessionDescription::parse(theirs, SdpType::Offer).map_err(|p| p.description)?).await?;
        if self.pc.signaling_state() != SignalingState::HaveRemoteOffer { return Err("Not an offer".into()); }
        let answer = self.pc.create_answer(AnswerOptions::default()).await?;
        self.pc.set_local_description(answer.clone()).await?;
        self.settled.store(true, SeqCst);
        self.ready(answer).await
    }
    async fn settle(&self, theirs: &str) -> Res<()> {
        self.pc.set_remote_description(SessionDescription::parse(theirs, SdpType::Answer).map_err(|p| p.description)?).await?;
        self.settled.store(true, SeqCst);
        Ok(())
    }
    // Sending the way to reach us along with the description saves a few messages and a second of silence
    async fn ready(&self, about: SessionDescription) -> Res<String> {
        let mut found = self.found.subscribe();
        let any = tokio::time::timeout(Duration::from_secs(5), found.wait_for(|n| *n > 0)).await.is_ok();
        if any { sleep(Duration::from_millis(120)).await; } else if !self.settled.load(SeqCst) { return Err("The call relay doesn’t answer".into()); }
        let mut text = about.to_string();
        if !text.ends_with("\r\n") { text.push_str("\r\n"); }
        // There is only the one stream, so its part of the description goes on to the end
        for path in hold(&self.early).take().unwrap_or_default() { text.push_str(&format!("a={path}\r\n")); }
        Ok(text)
    }
    async fn add(&self, path: &Value) {
        let of = |k: &str| path[k].as_str().unwrap_or("");
        if let Ok(c) = IceCandidate::parse(of("sdpMid"), path["sdpMLineIndex"].as_i64().unwrap_or(0) as i32, of("candidate")) { let _ = self.pc.add_ice_candidate(c).await; }
    }
    fn mute(&self, on: bool) { MediaStreamTrack::Audio(self.voice.clone()).set_enabled(!on); }
    async fn level(&self) -> Option<f32> {
        self.pc.get_stats().await.ok()?.iter().find_map(|s| match s { RtcStats::InboundRtp(r) if r.stream.kind == "audio" => Some(r.inbound.audio_level as f32), _ => None })
    }
    fn close(&self) {
        if self.gone.swap(true, SeqCst) { return; }
        self.pc.close();
        if self.real { self.factory.release_platform_adm(); }
    }
}
impl Drop for Line { fn drop(&mut self) { self.close(); } }

trait Also: Sized { fn also(self, f: impl FnOnce(&Self)) -> Self { f(&self); self } }
impl Also for RtcAudioTrack {}
fn tone(engine: &Engine, source: NativeAudioSource) {
    use libwebrtc::audio_frame::AudioFrame;
    engine.go(|e| async move {
        let mut t = 0f32;
        while e.call_now().is_some_and(|c| c.stage != Stage::Over) {
            let data: Vec<i16> = (0..480).map(|_| { t += 1.; ((t * 440. * std::f32::consts::TAU / 48_000.).sin() * 14_000.) as i16 }).collect();
            if source.capture_frame(&AudioFrame { data: data.into(), sample_rate: 48_000, num_channels: 1, samples_per_channel: 480 }).await.is_err() { return; }
        }
    });
}
