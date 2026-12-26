//! Uses the real window with the real engine, against the private relay on this computer only.
//! drive <empty folder> <folder for pictures> <a photo>
use freya_testing::prelude::*;
use shade::engine::{Body, Chat, Engine, Setup, vault::Vault};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, time::{Duration, Instant}};

/// Tests that run side by side each have a relay of their own.
fn port() -> u16 { std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(7777) }
fn setup(folder: PathBuf) -> Setup {
    let local = |s: &str| vec![s.to_string()];
    Setup { folder, vault: Vault::with_key([9; 32]), lookup: local(&format!("ws://127.0.0.1:{}", port())), inbox: local(&format!("ws://127.0.0.1:{}", port())), hosts: local(&format!("http://127.0.0.1:{}", port() + 1)), news: std::env::var("NEWS").unwrap_or_default(), calls: std::env::var("CALLS").unwrap_or_default(), test: true }
}
fn me_name(e: &Engine) -> String { e.mine().name }
struct Hands { t: TestingRunner, out: PathBuf, good: u32, bad: u32 }
impl Hands {
    fn wait(&mut self, ms: u64) { let end = Instant::now() + Duration::from_millis(ms); while Instant::now() < end { self.t.poll_n(Duration::from_millis(4), 2); self.t.sync_and_update(); } }
    fn click(&mut self, x: f64, y: f64) { self.t.move_cursor((x, y)); self.wait(30); self.t.click_cursor((x, y)); self.wait(350); }
    /// Clicks the words, wherever they are.
    fn tap(&mut self, text: &str) {
        let at = self.t.find(|n, e| Label::try_downcast(e).filter(|l| l.text == text).map(|_| n.layout().area.center()));
        match at { Some(p) => self.click(p.x as f64, p.y as f64), None => println!("     nothing says {text}") }
    }
    fn right(&mut self, text: &str) {
        let at = self.t.find(|n, e| Label::try_downcast(e).filter(|l| l.text == text).map(|_| n.layout().area.center()));
        let Some(p) = at else { return println!("     nothing says {text}") };
        self.t.send_event(PlatformEvent::Mouse { name: MouseEventName::MouseDown, cursor: (p.x as f64, p.y as f64).into(), button: Some(MouseButton::Right) });
        self.wait(350);
    }
    fn drag(&mut self, from: (f64, f64), to: (f64, f64)) {
        self.t.move_cursor(from); self.wait(30); self.t.press_cursor(from);
        for k in 1..=10 { let k = k as f64 / 10.; self.t.move_cursor((from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k)); self.wait(10); }
        self.t.release_cursor(to); self.wait(600);
    }
    fn write(&mut self, s: &str) { self.t.write_text(s); self.wait(60); }
    fn enter(&mut self) { self.t.press_key(Key::Named(NamedKey::Enter)); self.wait(60); }
    fn shot(&mut self, name: &str) { self.wait(250); let p = self.out.join(format!("{name}.png")); self.t.render_to_file(p); }
    fn says(&mut self, text: &str) -> bool { self.t.find(|_, e| Label::try_downcast(e).filter(|l| l.text.contains(text)).map(|_| ())).is_some() }
    /// Said, and inside the conversation or list that is visible.
    fn sees(&mut self, text: &str) -> bool { self.t.find_many(|n, e| Label::try_downcast(e).filter(|l| l.text.contains(text)).map(|_| n.layout().area)).iter().any(|a| a.min_x() > 344. && a.min_y() > 60. && a.max_y() < 880.) }
    fn check(&mut self, what: &str, mut ok: impl FnMut(&mut Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(6);
        let mut done = ok(self);
        while !done && Instant::now() < end { self.wait(60); done = ok(self); }
        if done { self.good += 1; println!("ok   {what}"); } else { self.bad += 1; println!("FAIL {what}"); self.shot(&format!("fail-{}", self.bad)); }
    }
}

fn main() {
    shade::thin_text();
    let a: Vec<PathBuf> = std::env::args().skip(1).map(Into::into).collect();
    let run = tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build().unwrap();
    let (me, updates) = Engine::open(setup(a[0].join("me")), run.handle().clone()).unwrap();
    let (saga, _keep) = Engine::open(setup(a[0].join("saga")), run.handle().clone()).unwrap();
    let (leo, _keep2) = Engine::open(setup(a[0].join("leo")), run.handle().clone()).unwrap();
    run.block_on(async { saga.create("Saga", 7).await.unwrap(); leo.create("Leo", 41).await.unwrap(); if std::env::var("CALLS").is_ok() { me.create("Mira", 3).await.unwrap(); me.befriend(&saga.me()).unwrap(); saga.befriend(&me.me()).unwrap(); } });
    let last = |e: &Engine| e.chats().first().and_then(|c: &Chat| c.thread.last().cloned());

    let (shown, updates) = (me.clone(), Rc::new(RefCell::new(Some(updates))));
    let (mut t, _) = TestingRunner::new(move || shade::window::live(shown.clone(), updates.clone()), (1440., 900.).into(), |_| {}, 1.);
    for font in shade::FONTS { t.set_fonts(HashMap::from([("Onest", font)])); }
    t.set_default_fonts(&["Onest".into()]);
    let mut h = Hands { t, out: a[1].clone(), good: 0, bad: 0 };
    if std::env::var("CALLS").is_ok() { return calls(h, &run, me, saga, leo); }
    h.wait(200);
    h.check("Opens on the welcome screen", |h| h.says("Talk in the shade"));
    h.tap("Create account");
    h.check("Create account opens", |h| h.says("What friends call you") || h.says("Continue"));
    h.write("Mira"); h.tap("Continue");
    h.check("Account is made and offers the key", |h| h.says("Save your login"));
    h.shot("save");
    let me_ = me.clone(); h.check("The engine has the name", move |_| me_.mine().name == "Mira");
    h.tap("Remind me later");
    h.check("New people land in the practice chat", |h| h.says("Pull the shade down") && h.says("Skip"));
    h.wait(400);
    h.drag((720., 94.), (720., 120.));
    h.check("A small tug is not enough", |h| h.says("Pull the shade down"));
    h.drag((720., 94.), (720., 420.));
    h.check("Pulling it moves on to holding", |h| h.says("Hold a message"));
    h.t.move_cursor((360., 640.)); h.wait(30); h.t.press_cursor((360., 640.)); h.wait(500); h.t.release_cursor((360., 640.));
    h.check("Holding a message moves on to lifting", |h| h.says("Lift the shade"));
    h.wait(400);
    h.drag((720., 678.), (720., 300.));
    h.check("Lifting it ends the practice", |h| h.says("You’ve got it") && !h.says("Skip"));
    let me_ = me.clone(); h.check("Nothing of it reaches the engine", move |_| me_.chats().is_empty());
    h.tap("Start chatting");
    h.check("A new account is asked to add a friend", |h| h.says("Add your first friend"));
    h.shot("lonely");

    h.click(301., 44.);
    h.check("New chat opens", |h| h.says("New chat"));
    h.write("hello there"); h.enter();
    h.check("Nonsense is refused", |h| h.says("doesn’t look like a link"));
    h.t.press_key(Key::Named(NamedKey::Escape)); h.wait(200);
    h.click(301., 44.);
    let npub = saga.mine().npub; h.write(&format!("Chat with me: nostr:{npub}")); h.enter();
    h.check("Saga is found by her code", |h| h.says("Found someone") && h.says("Saga"));
    h.shot("found");
    h.tap("Add friend");
    h.check("Her chat opens", |h| h.says("Say hello to Saga"));
    h.shot("hello");
    h.click(800., 846.); h.write("Hi from the computer"); h.enter();
    h.check("My message is on screen", |h| h.says("Hi from the computer"));
    let s = saga.clone(); h.check("Saga gets it", move |_| last(&s).is_some_and(|l| l.body == Body::Text("Hi from the computer".into()) && !l.mine));
    let room = me.me();
    saga.send(&room, "Got it. Nice window!", &last(&saga).map(|l| l.id).unwrap_or_default(), false);
    h.check("Her answer appears by itself", |h| h.says("Nice window!"));
    if let Some(mine) = saga.chats().first().and_then(|c| c.thread.first().map(|l| l.id.clone())) { saga.react(&room, &mine, "🔥"); }
    h.check("Her reaction appears", |h| h.says("🔥"));
    saga.send_photo(&room, &a[2], false);
    let e = me.clone(); h.check("Her photo arrives", move |_| last(&e).is_some_and(|l| l.body == Body::Photo));
    h.wait(700); h.shot("photo");
    if let Some(gif) = a.get(3) {
        saga.send_photo(&room, gif, false);
        let e = me.clone(); h.check("Her GIF arrives in its own shape", move |_| last(&e).is_some_and(|l| l.body == Body::Gif(123)));
        h.wait(900);
        let mut seen = std::collections::HashSet::new();
        for k in 0..6 { h.wait(180); h.shot("gif"); seen.insert(std::fs::read(h.out.join("gif.png")).unwrap()); if k == 2 { let _ = std::fs::copy(h.out.join("gif.png"), h.out.join("gif2.png")); } }
        h.check("and moves", move |_| seen.len() >= 3);
    }
    saga.send(&room, "Only once", "", true);
    let e = me.clone(); h.check("Her peek message arrives covered", move |h| last(&e).is_some_and(|l| l.flag == "peek") && h.says("Peek message"));
    h.shot("peek-covered");
    h.t.move_cursor((556., 778.)); h.wait(50); h.t.press_cursor((556., 778.)); h.wait(1000); h.shot("peek-held"); h.t.release_cursor((556., 778.));
    let e = me.clone(); h.check("Reading it uses it up here", move |_| last(&e).is_some_and(|l| l.flag != "peek"));
    let s = saga.clone(); h.check("and on her side", move |_| s.chats().first().is_some_and(|c| !c.thread.iter().any(|l| l.flag == "peek")));

    let mira = me.me(); leo.befriend(&mira).unwrap(); leo.send(&mira, "Hey, it’s Leo from the climbing wall", "", false);
    h.check("A stranger lands in requests", |h| h.says("Message requests"));
    h.shot("request"); h.tap("Message requests");
    h.check("Requests open", |h| h.says("Accept") && h.says("Leo"));
    h.shot("asks"); h.tap("Accept");
    h.check("Accepting opens the chat", |h| !h.says("Accept") && h.says("Hey, it’s Leo"));
    h.write("Hi Leo"); h.enter();
    let l = leo.clone(); h.check("Leo hears back", move |_| last(&l).is_some_and(|l| l.body == Body::Text("Hi Leo".into())));
    saga.send(&room, "Are you still there?", "", false);
    h.check("A message in another chat marks it unread", |h| h.says("Are you still there?"));
    let e = me.clone(); h.check("The engine agrees", move |_| e.chats()[0].unread);
    h.shot("unread"); h.tap("Saga");
    let e = me.clone(); h.check("Opening it marks it read", move |_| !e.chats()[0].unread);
    h.click(302., 44.); h.t.press_key(Key::Named(NamedKey::Escape)); h.wait(250);
    h.check("Escape closes a box", |h| !h.says("New chat"));
    let e = me.clone(); h.tap("Pull every shade");
    h.check("Pull every shade is remembered by the engine", move |_| e.settings()["shaded"].as_object().is_some_and(|s| s.len() == 2));
    h.wait(600); h.shot("shaded");
    h.tap("Lift every shade"); h.wait(600);

    // A long history opens at the end, and older messages come in while scrolling up
    for n in 0..90 { saga.send(&room, &format!("Number {n}"), "", false); }
    let e = me.clone(); h.check("Ninety messages arrive", move |_| last(&e).is_some_and(|l| l.body == Body::Text("Number 89".into())));
    h.check("The newest is on screen", |h| h.sees("Number 89"));
    h.check("Old ones are not drawn yet", |h| !h.says("Hi from the computer"));
    for _ in 0..40 { h.t.scroll((888., 400.), (0., 400.)); h.wait(20); }
    h.check("Scrolling up brings them in", |h| h.sees("Hi from the computer") || h.sees("Number 0"));
    h.shot("older");
    saga.send(&room, "While you were reading", "", false);
    let e = me.clone(); h.check("A new one arrives meanwhile", move |_| last(&e).is_some_and(|l| l.body == Body::Text("While you were reading".into())));
    h.wait(300); h.check("without pulling me away", |h| !h.sees("While you were reading"));

    // Finding, changing and taking back
    h.click(1354., 44.); h.write("number 7"); h.check("It finds the newest first", |h| h.says("Number 79") && h.says("Number 7"));
    h.wait(300); h.shot("search"); h.enter(); h.wait(1200);
    h.check("Enter goes to the message", |h| h.sees("Number 79") && h.sees("Number 80"));
    h.shot("jumped");
    h.click(1354., 44.); h.write("hi from"); h.wait(400); h.enter(); h.wait(1200);
    h.check("Far back works too", |h| h.sees("Hi from the computer") && h.sees("Nice window!"));
    h.t.press_key(Key::Named(NamedKey::Escape));
    h.click(800., 846.); h.write("Brekfast at nine?"); h.enter();
    let e = me.clone(); h.check("A message to change", move |h| h.sees("Brekfast at nine?") && last(&e).is_some_and(|l| l.mark.is_empty()));
    h.click(800., 846.); h.write("half a thought"); h.right("Brekfast at nine?"); h.tap("Edit");
    h.check("Editing opens with its words", |h| h.says("Edit message")); h.wait(200); h.check("The message stays in view", |h| h.sees("Brekfast at nine?")); h.shot("editing");
    h.write(" Or ten"); h.enter();
    let s = saga.clone(); h.check("Saga has the new words", move |_| last(&s).is_some_and(|l| l.body == Body::Text("Brekfast at nine? Or ten".into()) && l.flag == "edited"));
    h.check("Mine says it was changed", |h| h.sees("Brekfast at nine? Or ten") && h.sees("Edited"));
    h.enter(); let s = saga.clone(); h.check("The half-typed message came back", move |_| last(&s).is_some_and(|l| l.body == Body::Text("half a thought".into())));
    h.right("half a thought"); h.tap("Unsend"); h.check("Unsending asks once more", |h| h.says("Click again to unsend")); h.tap("Click again to unsend");
    let s = saga.clone(); h.check("It is gone on her side", move |_| !s.chats()[0].thread.iter().any(|l| l.body == Body::Text("half a thought".into())));
    h.check("and here", |h| !h.sees("half a thought"));
    h.wait(300);

    // Voice messages
    h.click(1242., 846.); h.wait(2300); h.check("Recording counts the time", |h| h.says("0:02")); h.shot("record");
    h.click(1242., 846.);
    let s = saga.clone(); h.check("Saga gets a voice message", move |_| matches!(last(&s).map(|l| l.body), Some(Body::Voice { secs: 2..=3, wave }) if wave.len() == 28 && wave.iter().any(|v| *v > 40)));
    h.wait(400); h.shot("voice");
    let n = saga.chats()[0].thread.len();
    h.click(1242., 846.); h.wait(1200); h.click(534., 846.);
    h.check("A recording can be thrown away", |h| !h.says("0:01"));
    h.click(1242., 846.); h.click(1242., 846.); h.check("One that is too short is not sent", |h| h.says("That was too short"));
    h.wait(500); let s = saga.clone(); h.check("and neither reached her", move |_| s.chats()[0].thread.len() == n);
    h.click(800., 846.); h.write("typed"); h.enter(); let s = saga.clone(); h.check("Typing works again after", move |_| last(&s).is_some_and(|l| l.body == Body::Text("typed".into())));

    h.click(1398., 44.);
    h.check("The panel opens", |h| h.says("Remove chat"));
    h.click(1250., 314.); h.write("Saga from climbing"); h.wait(700);
    h.check("A nickname shows in the list", |h| h.sees("Saga from climbing") || h.says("Saga from climbing"));
    h.tap("Pin to top"); let (e, r) = (me.clone(), saga.me()); h.check("Pinning is remembered", move |_| e.settings()["pinned"][&r] == true);
    h.shot("panel");
    let kept = |e: &Engine, key: &str, id: &str| e.settings()[key][id].clone();
    h.tap("1 week"); let s = saga.clone(); h.check("The timer is the same on her side", move |_| s.chats()[0].timer == 604_800);
    h.check("and the chat says so", |h| h.sees("You set new messages to disappear after"));
    h.shot("timer");
    h.tap("Background and shade"); h.check("The background page opens", |h| h.says("Use for all chats"));
    h.tap("Drift"); let (e, r) = (me.clone(), saga.me()); h.check("A background is remembered", move |_| kept(&e, "walls", &r)["kind"] == "Drift");
    h.shot("drift");
    h.tap("Frost"); let (e, r) = (me.clone(), saga.me()); h.check("and so is a shade", move |_| kept(&e, "styles", &r) == "Frost");
    h.tap("Use for all chats"); let e = me.clone(); h.check("Both can be for every chat", move |_| e.settings()["wall"]["kind"] == "Drift" && e.settings()["style"] == "Frost" && e.settings()["walls"] == serde_json::json!({}));
    h.tap("Undo"); let (e, r) = (me.clone(), saga.me()); h.check("and that can be undone", move |_| e.settings()["wall"].is_null() && kept(&e, "walls", &r)["kind"] == "Drift");
    let photo = me.photos.add_wall(&a[2].with_file_name("bright.png")).unwrap();
    println!("photo {photo}");
    let raw = std::fs::read(find(&a[0], &photo)).unwrap();
    h.check("The photo is locked on disk", move |_| !raw.starts_with(&[0xFF, 0xD8]));
    me.set_setting("walls", serde_json::json!({saga.me(): {"kind": "Photo", "set": null, "photo": photo}}));
    h.t.press_key(Key::Named(NamedKey::Escape)); h.wait(200); h.check("Escape goes back a page", |h| h.says("Remove chat"));
    h.click(1250., 314.); h.write("!"); h.wait(900); h.shot("photo-wall");
    h.tap("Block"); h.check("Blocking takes the chat away", |h| h.says("Pick a chat to open it") && h.says("Undo"));
    h.tap("Undo"); let (e, r) = (me.clone(), saga.me()); h.check("Undo brings it back", move |h| e.settings()["blocked"][&r] != true && h.says("Saga from clim"));

    h.click(42., 44.); h.check("Settings open", |h| h.says("Let friends scan this to add you"));
    h.click(800., 294.); h.write(" M"); h.wait(1300);
    let e = me.clone(); h.check("A new name is kept", move |_| me_name(&e) != "Mira" && me_name(&e).contains('M'));
    h.tap("Privacy"); h.tap("A day"); let e = me.clone(); h.check("Disappearing messages are set", move |_| e.settings()["fades"] == "A day");
    h.tap("Relays"); h.check("The relay is connected", |h| h.says("Connected"));
    h.write("nonsense"); h.enter(); h.check("A wrong address is refused", |h| h.says("doesn’t look right"));
    h.tap("Login key"); h.shot("key"); h.tap("Sign out"); h.check("Signing out warns first", |h| h.says("Sign out anyway"));
    h.tap("Sign out anyway"); h.check("Signing out leads back to the start", |h| h.says("Talk in the shade"));
    let e = me.clone(); h.check("and nothing is left", move |_| e.chats().is_empty() && e.secret().is_none());
    let secret = leo.secret().unwrap(); h.tap("Sign in"); h.write("npub1abc"); h.check("A public key is refused", |h| h.says("That one is public"));
    h.t.press_key(Key::Named(NamedKey::Escape)); h.click(886., 356.); h.tap("Sign in"); h.write(&secret); h.enter();
    h.check("Leo signs in on this computer", |h| h.says("Pull the shade down"));
    h.tap("Skip"); h.check("Skip leads to the chats", |h| h.says("Chats"));
    h.check("and the old conversation comes with", |h| h.says("Hi Leo") || h.says("Hey, it’s Leo"));
    h.shot("second");
    println!("{} ok, {} failed", h.good, h.bad);
    run.block_on(async { tokio::join!(me.stop(), saga.stop(), leo.stop()) });
    std::process::exit(i32::from(h.bad > 0));
}
/// Where a file ended up, somewhere under a folder.
fn find(folder: &std::path::Path, name: &str) -> std::path::PathBuf {
    let mut all = vec![std::path::PathBuf::from(folder)];
    while let Some(d) = all.pop() { for f in std::fs::read_dir(d).into_iter().flatten().flatten() { if f.file_name() == name { return f.path(); } else if f.path().is_dir() { all.push(f.path()); } } }
    panic!("no file {name}")
}

/// Real calls between two people on this computer, through the call relay. Nobody's microphone is used: each side sends a tone.
fn calls(mut h: Hands, run: &tokio::runtime::Runtime, me: Engine, saga: Engine, leo: Engine) {
    use shade::engine::calls::Stage;
    let (mira, her) = (me.me(), saga.me());
    let on = |e: &Engine| e.call_now().map(|c| c.stage);
    h.t.press_key(Key::Named(NamedKey::Escape)); h.wait(2500);
    saga.send(&mira, "Are you there?", "", false);
    h.check("Her message is in the list", |h| h.says("Saga"));
    h.tap("Saga"); h.wait(300);
    h.check("Her chat is open", |h| h.says("Message Saga") || h.says("Are you there?"));

    saga.call(&mira);
    h.check("A friend's call rings", |h| h.says("Calling you") && h.says("Answer"));
    h.wait(700); h.shot("call-ring");
    h.tap("Answer");
    let (a, b) = (me.clone(), saga.clone()); h.check("Both sides are connected", move |h| on(&a) == Some(Stage::On) && on(&b) == Some(Stage::On) && h.says("0:0"));
    let b = saga.clone(); h.check("She hears my side", move |_| b.loud() > 0.05);
    let a = me.clone(); h.check("I hear hers", move |_| a.loud() > 0.05);
    h.wait(500); h.shot("call-talk");
    let muted = |e: &Engine| e.call_now().is_some_and(|c| c.muted);
    h.click(850., 846.);
    let (a, b) = (me.clone(), saga.clone()); h.check("Mute stops my sound", move |_| muted(&a) && b.loud() < 0.01);
    h.click(850., 846.);
    let (a, b) = (me.clone(), saga.clone()); h.check("And lets it through again", move |_| !muted(&a) && b.loud() > 0.05);
    h.drag((892., 60.), (892., 560.));
    let a = me.clone(); h.check("Pulling the shade mutes", move |_| muted(&a));
    h.shot("call-down");
    h.drag((892., 700.), (892., 200.));
    let a = me.clone(); h.check("Lifting it unmutes", move |_| !muted(&a));
    h.t.press_key(Key::Named(NamedKey::Escape)); h.wait(400);
    h.check("Escape goes back to the chat", |h| h.says("Message Saga") || h.says("Are you there?"));
    let a = me.clone(); h.check("While the call goes on", move |_| on(&a) == Some(Stage::On));
    h.shot("call-card");
    h.click(120., 172.); h.wait(400);
    saga.end_call(&saga.call_now().unwrap().id);
    h.check("She hangs up", |h| h.says("Call ended"));
    h.check("It stays in the chat", |h| h.says("Voice call, "));
    let (a, b) = (me.clone(), saga.clone()); h.check("The line is closed on both sides", move |_| on(&a).is_none() && on(&b).is_none());
    h.shot("call-note");

    h.click(1307., 44.);
    h.check("The button calls", |h| h.says("Calling"));
    let b = saga.clone(); h.check("Her side rings", move |_| on(&b) == Some(Stage::Ringing));
    saga.answer_call(&saga.call_now().map(|c| c.id).unwrap_or_default());
    let a = me.clone(); h.check("She answers", move |_| on(&a) == Some(Stage::On));
    h.click(934., 846.);
    let b = saga.clone(); h.check("Hanging up reaches her", move |_| on(&b).is_none_or(|s| s == Stage::Over));
    h.wait(1900);

    h.click(1307., 44.);
    let b = saga.clone(); h.check("It rings again", move |_| on(&b) == Some(Stage::Ringing));
    saga.end_call(&saga.call_now().map(|c| c.id).unwrap_or_default());
    h.check("Declined", |h| h.says("Declined"));
    h.wait(1900);
    h.check("The chat says so", |h| h.says("Saga didn’t answer"));

    saga.call(&mira); let a = me.clone(); h.check("She calls once more", move |_| on(&a) == Some(Stage::Ringing));
    saga.end_call(&saga.call_now().unwrap().id);
    h.check("Giving up is a missed call", |h| h.says("Missed call"));
    h.wait(1900);

    leo.befriend(&mira).unwrap(); leo.call(&mira); h.wait(3500);
    let a = me.clone(); h.check("A stranger can't ring", move |_| on(&a).is_none());
    leo.end_call(&leo.call_now().map(|c| c.id).unwrap_or_default());

    // Both call at the same moment: one call is left, and it connects by itself
    me.call(&her); saga.call(&mira);
    let (a, b) = (me.clone(), saga.clone()); h.check("Calling each other at once connects", move |_| on(&a) == Some(Stage::On) && on(&b) == Some(Stage::On) && a.call_now().unwrap().id == b.call_now().unwrap().id);
    me.end_call(&me.call_now().map(|c| c.id).unwrap_or_default()); h.wait(2200);

    // Hanging up at awkward moments must never break anything
    for ms in [0, 30, 90, 180, 300, 500] { me.call(&her); h.wait(ms); if let Some(c) = me.call_now() { me.end_call(&c.id); } h.wait(1800); if let Some(c) = saga.call_now() { saga.end_call(&c.id); h.wait(1700); } }
    for ms in [0, 60, 200, 400] { saga.call(&mira); let a = me.clone(); let end = Instant::now() + Duration::from_secs(5); while on(&a) != Some(Stage::Ringing) && Instant::now() < end { h.wait(20); } me.answer_call(&me.call_now().map(|c| c.id).unwrap_or_default()); h.wait(ms); if let Some(c) = saga.call_now() { saga.end_call(&c.id); } h.wait(1800); }
    let (a, b) = (me.clone(), saga.clone()); h.check("Quick hang-ups leave nothing behind", move |_| on(&a).is_none() && on(&b).is_none());
    saga.call(&mira); let a = me.clone(); h.check("And it still rings after", move |_| on(&a) == Some(Stage::Ringing));
    me.answer_call(&me.call_now().map(|c| c.id).unwrap_or_default());
    let a = me.clone(); h.check("And connects", move |_| on(&a) == Some(Stage::On));
    run.block_on(me.stop());
    let b = saga.clone(); h.check("Closing Shade hangs up", move |_| on(&b).is_none_or(|s| s == Stage::Over));
    println!("{}/{}", h.good, h.good + h.bad);
    run.block_on(async { saga.stop().await; leo.stop().await; });
}
