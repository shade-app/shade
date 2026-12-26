//! Draws the window to a file without opening it: look <scene> <out.png>
use freya_testing::prelude::*;
use shade::{engine::Body, model::{Model, Pop}, settings::Tab};
use std::{collections::HashMap, rc::Rc, time::Duration};

fn main() {
    shade::thin_text();
    let a: Vec<String> = std::env::args().collect();
    let (scene, out) = (a[1].as_str(), &a[2]);
    let scale = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.);
    let size = match scene { "small" | "smallring" => (900., 600.), _ => (1440., 900.) };
    let set: fn(&mut Model) = match scene {
        "welcome" | "make" | "key" => |m| m.signed = false,
        "lonely" => |m| { m.chats.clear(); m.open = None; },
        "empty" => |m| m.open = None,
        "lesson" | "lessondown" | "lessonhold" | "lessonend" => |m| m.lesson = Some(0),
        "ring" | "talkto" | "calldown" | "callcard" | "smallring" => |m| {
            use shade::engine::calls::{Call, Stage};
            let what = std::env::args().nth(1).unwrap();
            m.open = Some(m.chats[4].id.clone());
            let since = std::time::Instant::now().checked_sub(Duration::from_secs(252));
            m.call = Some(Call { id: "demo-call".into(), who: m.chats[4].id.clone(), stage: if what.ends_with("ring") { Stage::Ringing } else { Stage::On }, since, muted: what == "calldown", why: "" });
            m.call_open = what != "callcard";
            if what == "callcard" { m.open = Some(m.chats[1].id.clone()); }
        },
        "news" | "newsset" => |m| { m.news = Some(shade::engine::news::News { version: "0.5.0".into(), note: "Encrypted backups".into(), urgent: false, hid: false }); if std::env::args().nth(1).unwrap() == "newsset" { m.settings = Some(Tab::Home); } },
        "newsnow" => |m| m.news = Some(shade::engine::news::News { version: "0.5.0".into(), note: "Fixes a security problem with photos".into(), urgent: true, hid: false }),
        "offline" => |m| { m.offline = true; let c = Rc::make_mut(&mut m.chats[4]); let mut last = c.thread[4].clone(); (last.id, last.mark, last.mood) = ("a".into(), "fail".into(), String::new()); last.body = Body::Text("I’ll bring the coffee".into());
            let mut next = last.clone(); (next.id, next.mark) = ("b".into(), "wait".into()); next.body = Body::Text("Save me the one with almonds".into()); c.thread.extend([last, next]); m.open = Some(m.chats[4].id.clone()); },
        "quote" => |m| { let c = Rc::make_mut(&mut m.chats[4]); c.thread[2].re = c.thread[1].id.clone(); c.thread[5].re = c.thread[4].id.clone(); c.thread[3].flag = "peek".into(); c.thread[0].body = Body::Voice { secs: 14, wave: (0..60).map(|n| (n * 37 % 100) as u8).collect() }; m.open = Some(m.chats[4].id.clone()); m.reply = Some(m.chats[4].thread[3].clone()); },
        "edit" => |m| { let c = Rc::make_mut(&mut m.chats[4]); c.thread[2].flag = "edited".into(); let mut n = c.thread[3].clone(); (n.id, n.body, n.mood) = ("note".into(), Body::Note("Kasper set new messages to disappear after a week".into()), String::new()); c.thread.insert(4, n); c.timer = 604_800; m.open = Some(c.id.clone()); m.edit = Some(m.chats[4].thread[5].clone()); m.about = true; },
        "own" | "seek" | "seeknone" | "jump" => |m| { let c = Rc::make_mut(&mut m.chats[4]); let old: Vec<_> = (0..90).map(|n| { let mut l = c.thread[n % 2 * 2].clone(); l.id = format!("old-{n}"); l.body = Body::Text(if n == 7 { "The bakery by the harbour is closed on Sundays".into() } else { format!("Older message {n}") }); l }).collect(); c.thread.splice(0..0, old); m.open = Some(c.id.clone()); },
        "about" => |m| m.about = true, "aboutone" => |m| { m.open = Some(m.chats[4].id.clone()); m.about = true; },
        "drift" | "driftdown" => |m| { m.about = true; m.dress = true; m.prefs["wall"] = serde_json::json!({"kind": "Drift", "set": null}); m.prefs["style"] = "Blinds".into(); if std::env::args().nth(1).unwrap() == "driftdown" { let id = m.open.clone().unwrap(); m.prefs["shaded"] = serde_json::json!({id: true}); } },
        "horizon" => |m| { m.open = Some(m.chats[4].id.clone()); m.prefs["wall"] = serde_json::json!({"kind": "Horizon", "set": null}); },
        "stars" => |m| { m.open = Some(m.chats[1].id.clone()); m.prefs["wall"] = serde_json::json!({"kind": "Stars", "set": null}); },
        "mosaic" => |m| { m.open = Some(m.chats[6].id.clone()); m.about = true; m.dress = true; m.prefs["wall"] = serde_json::json!({"kind": "Mosaic", "set": null}); m.prefs["style"] = "Rain".into(); },
        "plain" => |m| { m.about = true; m.dress = true; },
        "home" => |m| m.settings = Some(Tab::Home), "note" => |m| m.settings = Some(Tab::Note), "priv" => |m| m.settings = Some(Tab::Priv), "size" => |m| { m.settings = Some(Tab::Size); m.prefs["size"] = "Largest".into(); }, "large" => |m| m.prefs["size"] = "Largest".into(),
        "keys" => |m| m.settings = Some(Tab::Key), "relay" => |m| { m.settings = Some(Tab::Relay); m.net.relays = vec![("wss://north.shade.example".into(), true), ("wss://tide.example".into(), false)]; }, "leave" => |m| m.settings = Some(Tab::Leave),
        "add" => |m| m.pop = Pop::Add, "code" => |m| m.pop = Pop::Code, "group" => |m| m.pop = Pop::Group, "asks" => |m| m.asks = true,
        "found" => |m| m.pop = Pop::Found(m.chats[0].members[0].clone()),
        _ => |_| {},
    };
    let (mut t, _) = TestingRunner::new(move || shade::window::scene(set), size.into(), |_| {}, scale);
    for font in shade::FONTS { t.set_fonts(HashMap::from([("Onest", font)])); }
    t.set_default_fonts(&["Onest".into()]);
    let wait = |t: &mut TestingRunner, ms: u32| t.poll_n(Duration::from_millis(8), ms / 8);
    wait(&mut t, 100);
    let drag = |t: &mut TestingRunner, from: (f64, f64), to: (f64, f64)| {
        t.move_cursor(from); t.press_cursor(from);
        for k in 1..=10 { let k = k as f64 / 10.; t.move_cursor((from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k)); }
    };
    match scene {
        s if s.starts_with("lesson") => {
            if s != "lesson" { drag(&mut t, (720., 94.), (720., 400.)); t.release_cursor((720., 400.)); wait(&mut t, 600); }
            if s == "lessonhold" || s == "lessonend" { t.move_cursor((360., 640.)); t.press_cursor((360., 640.)); wait(&mut t, 500); }
            if s == "lessonend" { t.release_cursor((360., 640.)); wait(&mut t, 400); drag(&mut t, (720., 678.), (720., 300.)); t.release_cursor((720., 300.)); wait(&mut t, 700); }
        }
        "calldown" => { drag(&mut t, (888., 60.), (888., 560.)); t.release_cursor((888., 560.)); wait(&mut t, 600); }
        "ring" | "smallring" => { for _ in 0..80 { std::thread::sleep(Duration::from_millis(10)); wait(&mut t, 8); } }
        "talkto" => { for _ in 0..80 { std::thread::sleep(Duration::from_millis(10)); wait(&mut t, 8); } }
        "half" => drag(&mut t, (888., 94.), (888., 491.)),
        "down" | "peek" => {
            drag(&mut t, (888., 94.), (888., 400.)); t.release_cursor((888., 400.)); wait(&mut t, 600);
            if scene == "peek" { t.move_cursor((700., 760.)); t.press_cursor((700., 760.)); wait(&mut t, 500); }
        }
        "all" => { t.click_cursor((170., 862.)); wait(&mut t, 700); }
        "kasper" => { t.click_cursor((170., 352.)); wait(&mut t, 100); }
        "send" => { t.click_cursor((800., 846.)); wait(&mut t, 50); for c in "Count me in".chars() { t.write_text(c); } t.press_key(Key::Named(NamedKey::Enter)); wait(&mut t, 150); }
        "find" => { t.move_cursor((170., 106.)); wait(&mut t, 30); t.press_cursor((170., 106.)); wait(&mut t, 60); t.release_cursor((170., 106.)); wait(&mut t, 60); t.write_text("sa"); wait(&mut t, 50); }
        "make" => { t.click_cursor((720., 780.)); wait(&mut t, 600); t.write_text("Mira"); wait(&mut t, 100); }
        "key" => { t.click_cursor((720., 840.)); wait(&mut t, 600); }
        "menu" => { t.move_cursor((620., 520.)); wait(&mut t, 50); t.send_event(freya_testing::prelude::PlatformEvent::Mouse { name: MouseEventName::MouseDown, cursor: (620., 560.).into(), button: Some(MouseButton::Right) }); wait(&mut t, 600); }
        "own" => { t.move_cursor((1290., 760.)); wait(&mut t, 60); t.send_event(freya_testing::prelude::PlatformEvent::Mouse { name: MouseEventName::MouseDown, cursor: (1240., 700.).into(), button: Some(MouseButton::Right) }); wait(&mut t, 600); }
        "seek" | "seeknone" | "jump" => {
            t.click_cursor((1350., 44.)); wait(&mut t, 200);
            t.write_text(if scene == "seeknone" { "giraffe" } else { "harbour" }); wait(&mut t, 200);
            if scene == "jump" { t.click_cursor((800., 180.)); for _ in 0..10 { std::thread::sleep(Duration::from_millis(40)); wait(&mut t, 40); } t.render_to_file(out); return; }
        }
        "hide" => { t.click_cursor((620., 560.)); wait(&mut t, 600); }
        _ => {}
    }
    wait(&mut t, 400);
    // Real time, so scroll bars have gone away again
    if matches!(scene, "rest" | "kasper") { std::thread::sleep(Duration::from_millis(1000)); }
    wait(&mut t, 60);
    t.render_to_file(out);
}
