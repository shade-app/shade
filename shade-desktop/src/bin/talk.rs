//! The engine without a window, for tests. Reads one JSON command per line and answers the same way.
//! talk <folder>, against the private relay on this computer only.
use serde_json::{Value, json};
use shade::engine::{Body, Chat, Engine, Setup, Update, vault::Vault};
use std::{io::BufRead, path::Path};

/// Tests that run side by side each have a relay of their own.
fn port() -> u16 { std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(7777) }
fn chat(c: &Chat) -> Value {
    json!({"id": c.id, "title": c.title, "ask": c.asking, "unread": c.unread, "timer": c.timer, "people": c.members.iter().map(|p| json!([p.id, p.name, p.face])).collect::<Vec<_>>(),
        "thread": c.thread.iter().map(|l| json!({"id": l.id, "mine": l.mine, "from": l.from, "at": l.at, "mark": l.mark, "flag": l.flag, "re": l.re, "mood": l.mood,
            "text": match &l.body { Body::Text(t) => t.clone(), Body::Photo => "<photo>".into(), Body::Gif(tall) => format!("<gif {tall}>"), Body::Voice { secs, .. } => format!("<voice {secs}>"), Body::Note(t) => format!("<note {t}>") }})).collect::<Vec<_>>()})
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let local = |s: &str| vec![s.to_string()];
    let setup = Setup { folder: folder.into(), vault: Vault::with_key([7; 32]), lookup: local(&format!("ws://127.0.0.1:{}", port())), inbox: local(&format!("ws://127.0.0.1:{}", port())), hosts: std::env::var("HOSTS").map(|h| h.split(',').map(String::from).collect()).unwrap_or_else(|_| local(&format!("http://127.0.0.1:{}", port() + 1))), news: std::env::var("NEWS").unwrap_or_default(), calls: std::env::var("CALLS").unwrap_or_default(), test: true };
    let run = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (e, mut updates) = Engine::open(setup, run.handle().clone()).unwrap();
    run.spawn(async move { while let Some(u) = updates.recv().await { println!("{}", match u {
        Update::Chat(c) => json!({"t": "chat", "chat": chat(&c)}), Update::Toast(t) => json!({"t": "toast", "text": t}), Update::Net(n) => json!({"t": "net", "online": n.online}),
        Update::Call(c) => json!({"call": c.map(|c| json!({"id": c.id, "who": c.who, "stage": format!("{:?}", c.stage), "why": c.why, "muted": c.muted}))}),
        Update::News(n) => json!({"t": "news", "news": n.map(|n| json!([n.version, n.note, n.urgent, n.hid]))}),
        Update::Me(m) => json!({"t": "me", "name": m.name, "face": m.face}), Update::Person(p) => json!({"t": "person", "name": p.name}), Update::Alert { title, text, .. } => json!({"t": "alert", "title": title, "text": text}),
    }) } });
    for line in std::io::stdin().lock().lines() {
        let c: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let s = |k: &str| c[k].as_str().unwrap_or("");
        let ok = |r: Result<(), _>| match r { Ok(()) => json!(true), Err::<_, Box<dyn std::error::Error + Send + Sync>>(p) => json!({"error": p.to_string()}) };
        let answer = match s("do") {
            "create" => ok(run.block_on(e.create(s("name"), 7))),
            "signin" => ok(run.block_on(e.sign_in(s("secret")))),
            "signout" => { run.block_on(e.sign_out()); json!(e.signed_in()) }
            "start" => { run.block_on(e.start()); json!(e.signed_in()) }
            "news" => json!(e.news().map(|n| json!([n.version, n.note, n.urgent, n.hid]))),
            "hidenews" => { e.hide_news(); json!(true) }
            "me" => { let m = e.mine(); json!({"id": m.id, "npub": m.npub, "name": m.name, "face": m.face, "secret": e.secret()}) }
            "find" => run.block_on(e.find(s("text"))).map_or(Value::Null, |p| json!([p.id, p.name])),
            "befriend" => e.befriend(s("id")).map_or(Value::Null, |i| json!(i)),
            "group" => e.group(s("title"), &c["people"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect::<Vec<_>>()).map_or(Value::Null, |i| json!(i)),
            "accept" => { e.accept(s("room")); json!(true) }
            "send" => { e.send(s("room"), s("text"), s("re"), c["peek"] == true); json!(true) }
            "react" => { e.react(s("room"), s("id"), s("emoji")); json!(true) }
            "photo" => { e.send_photo(s("room"), Path::new(s("file")), c["scratch"] == true); json!(true) }
            "edit" => { e.edit(s("id"), s("text")); json!(true) }
            "unsend" => { e.unsend(s("id")); json!(true) }
            "timer" => { e.set_timer(s("room"), c["secs"].as_i64().unwrap_or(0)); json!(true) }
            "search" => json!(e.search(s("room"), s("text")).iter().map(|h| json!([h.id, h.who, h.text])).collect::<Vec<_>>()),
            "voice" => { e.send_voice(s("room"), &std::fs::read(s("file")).unwrap(), 3, &[5, 60, 20]); json!(true) }
            "peeked" => { e.peeked(s("id")); json!(true) }
            "retry" => { e.retry(s("id")); json!(true) }
            "set" => { e.set_setting(s("key"), c["value"].clone()); json!(true) }
            "look" => { e.look(c["room"].as_str()); json!(true) }
            "size" => json!(e.photos.load(s("id")).map(|d| (d.len(), hex::encode(&d[..3])))),
            "call" => { e.call(s("who")); json!("ok") }
            "answer" => { e.answer_call(s("id")); json!("ok") }
            "hangup" => { e.end_call(s("id")); json!("ok") }
            "loud" => json!(e.loud()),
            "chats" => json!(e.chats().iter().map(chat).collect::<Vec<_>>()),
            other => json!({"error": other}),
        };
        println!("{}", json!({"n": c["n"], "a": answer}));
    }
    run.block_on(e.stop());
}
