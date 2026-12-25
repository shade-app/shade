//! The people in the design, for drawing the window without an account.
use crate::{design::Face, engine};
use chrono::{Local, TimeZone};

#[derive(Clone, PartialEq)]
enum Body { Text(String), Picture(Face) }

#[derive(Clone, PartialEq)]
struct Message { from: Who, body: Body, mood: &'static str }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Who { Me, Them, Named(&'static str) }

#[derive(Clone, PartialEq)]
struct Person { name: &'static str, face: Face, pinned: bool, time: &'static str, unread: bool, crew: Vec<&'static str>, thread: Vec<Message> }

fn all() -> Vec<Person> {
    use Who::*;
    let t = |from: Who, s: &str| Message { from, body: Body::Text(s.into()), mood: "" };
    let p = |name, seed, set, pinned, time, unread, thread: Vec<Message>| {
        let mut crew = vec![];
        for m in &thread { if let Named(n) = m.from && !crew.contains(&n) { crew.push(n); } }
        Person { name, face: Face { seed, set }, pinned, time, unread, crew, thread }
    };
    let mut all = vec![
        p("Noor", 2, 4, true, "06:52", true, vec![t(Them, "did you survive the cold plunge"), t(Me, "Barely. I screamed the whole way in"), t(Them, "we heard"), t(Them, "ok that sauna was unreal")]),
        p("Elias", 11, 2, true, "Wed", false, vec![t(Me, "Boarding in ten"), t(Them, "Call me when you land")]),
        p("Juno", 5, 3, true, "Wed", false, vec![t(Me, "Running five minutes late, sorry"), t(Them, "saved you a seat")]),
        p("Tove", 8, 1, true, "Tue", false, vec![t(Me, "Karaoke again on Friday?"), t(Them, "haha never again")]),
        p("Kasper", 4, 5, false, "06:58", true, vec![t(Them, "Morning!"), t(Them, "I found a bakery that opens on the 24th"), t(Me, "No way. Which one?"), t(Them, "The tiny one by the harbour, with the green door"), t(Me, "I love that place"), t(Them, "Are we still doing breakfast at nine?")]),
        p("Climbing crew", 13, 7, false, "06:41", true, vec![t(Named("Saga"), "Anyone up for the gym on Sunday?"), t(Me, "Me, after eleven"), t(Named("Rafael"), "My fingers have almost healed"), t(Me, "You said that in October"), t(Named("Saga"), "He says it every month"),
            Message { from: Named("Ines"), body: Body::Picture(Face { seed: 95, set: 5 }), mood: "" }, t(Named("Ines"), "new routes are up on the north wall")]),
        p("Saga", 7, 0, false, "00:17", false, vec![t(Them, "Did you get any good ones?"), t(Me, "sent you the photos from Sunday")]),
        p("Otto", 21, 6, false, "Wed", false, vec![t(Me, "I’m outside, are you home?"), t(Them, "Back at six"), t(Them, "The key is under the blue pot")]),
        p("Ines", 17, 1, false, "Wed", false, vec![t(Them, "Half past seven at the usual place?"), t(Me, "perfect, see you there")]),
        p("Book club", 6, 2, false, "Tue", false, vec![t(Named("Wilma"), "How is everyone getting on?"), t(Me, "Two chapters left"), t(Named("Rafael"), "finished it in one night")]),
        p("Rafael", 26, 3, false, "Tue", false, vec![t(Me, "Playing it for the third time today"), t(Them, "That bass line though")]),
        p("Wilma", 31, 4, false, "Mon", false, vec![t(Me, "happy birthday!")]),
    ];
    all[5].thread[3].mood = "😂";
    all[4].thread[4].mood = "❤️";
    all[0].thread[1].mood = "😂";
    all
}

/// Demo ids carry their own picture: demo:<seed>:<set>:<name>
pub fn face(id: &str) -> Option<Face> {
    let mut v = id.strip_prefix("demo:")?.split(':');
    Some(Face { seed: v.next()?.parse().ok()?, set: v.next()?.parse().ok()? })
}
fn id(p: &Person) -> String { format!("demo:{}:{}:{}", p.face.seed, p.face.set, p.name) }

pub fn pinned() -> serde_json::Value { all().iter().filter(|p| p.pinned).map(|p| (id(p), true.into())).collect::<serde_json::Map<_, _>>().into() }

/// The design's chats in the shape the engine has them, and the moment they are seen: a Thursday just after seven.
pub fn chats() -> (Vec<engine::Chat>, i64) {
    let at = |day: u32, time: &str| { let (h, m) = time.split_once(':').unwrap(); Local.with_ymd_and_hms(2026, 10, day, h.parse().unwrap(), m.parse().unwrap(), 0).unwrap().timestamp() };
    let when = |time: &str| match time { "Mon" => at(12, "12:00"), "Tue" => at(13, "12:00"), "Wed" => at(14, "12:00"), t => at(15, t) };
    let everyone = all();
    let who = |name: &str| everyone.iter().find(|p| p.name == name).map(|p| engine::Person { id: id(p), name: name.into(), face: 0 }).unwrap();
    let mut out: Vec<engine::Chat> = everyone.iter().map(|p| engine::Chat {
        id: id(p), title: p.name.into(), asking: false, at: when(p.time), unread: p.unread && p.name != "Climbing crew",
        members: if p.crew.is_empty() { vec![who(p.name)] } else { p.crew.iter().map(|n| who(n)).collect() },
        thread: p.thread.iter().enumerate().map(|(n, m)| engine::Line {
            id: match m.body { Body::Picture(f) => format!("demo:{}:{}", f.seed, f.set), _ => format!("{}-{n}", p.name) }, mine: m.from == Who::Me, at: when(p.time), mark: String::new(), flag: String::new(), re: String::new(),
            from: match m.from { Who::Me => String::new(), Who::Them => id(p), Who::Named(n) => who(n).id },
            body: match &m.body { Body::Text(t) => engine::Body::Text(t.clone()), Body::Picture(_) => engine::Body::Photo }, mood: m.mood.into(), my_mood: m.mood.into(),
        }).collect(), timer: 0,
    }).collect();
    for (name, seed, set, time, text) in [("Leo", 41, 7, "07:02", "Hey, it’s Leo from the climbing wall. Ines gave me your code"), ("Vera", 53, 5, "06:20", "Hi! Is the blue bike still for sale?"), ("Prize Centre", 62, 6, "03:11", "Congratulations! You have been chosen. Tap to claim")] {
        let id = format!("demo:{seed}:{set}:{name}");
        out.push(engine::Chat { id: id.clone(), title: name.into(), asking: true, at: when(time), unread: true, members: vec![engine::Person { id: id.clone(), name: name.into(), face: 0 }],
            thread: vec![engine::Line { id: format!("{name}-0"), mine: false, from: id, at: when(time), mark: String::new(), flag: String::new(), re: String::new(), body: engine::Body::Text(text.into()), mood: String::new(), my_mood: String::new() }], timer: 0 });
    }
    (out, at(15, "07:03"))
}
