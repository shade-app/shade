//! Your profile and the settings, in a box over the window.
use crate::{design::*, model::{self, State_, chat_face}, panel::switch, pop::{BRIGHT, DULL, appear, asking, code, copy_link, wrong}, window::{Hover, bars, pen}};
use freya::prelude::*;
use serde_json::json;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
pub enum Tab { Home, Note, Priv, Size, Key, Relay, Leave }

/// A button only as wide as its words.
fn snug(text: impl Into<String>, look: (u32, u32), act: impl Into<EventHandler<Event<PressEventData>>>) -> Rect {
    rect().height(Size::px(52.)).padding((0., 28.)).corner_radius(26.).background(look.0).center().on_press(act).child(txt(text.into(), 16., 500, 20., -0.01).color(look.1))
}
fn plain(text: impl Into<String>) -> Rect { rect().width(Size::fill()).padding((0., 4.)).child(txt(text.into(), 16., 400, 24., 0.).color(0xFFB3B3B3)) }

#[derive(PartialEq)]
pub struct Settings { pub model: State_, pub tab: Tab }
impl Component for Settings {
    fn render(&self) -> impl IntoElement {
        let (mut model, tab) = (self.model, self.tab);
        let t = appear();
        let around = Platform::get().current_window().root_size;
        let around = *around.read();
        let (w, h) = ((around.width - 24.).min(840.), (around.height - 24.).min(600.));
        let m = model.read();
        let item = |to: Tab, d: &'static str, text: &'static str, more: Option<&'static str>| Hover { idle: if tab == to { 0xFF2E2E2E.into() } else { Color::TRANSPARENT }, over: if tab == to { 0xFF2E2E2E.into() } else { 0xFF282828.into() }, round: 16., margin: 0f32.into(), height: 48., act: (move |_| model.write().settings = Some(to)).into(), inner:
            rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(14.).content(Content::Flex).child(icon(d, 22., WHITE)).child(rect().width(Size::flex(1.)).child(txt(text, 16., 500, 20., -0.01))).maybe_child(more.map(|x| txt(x, 14., 400, 18., -0.01).color(0xFFC493F5))).into() };
        let title = match tab { Tab::Home => "Profile", Tab::Note => "Notifications", Tab::Priv => "Privacy", Tab::Size => "Text size", Tab::Key => if m.me.saved { "Login key" } else { "Save your login key" }, Tab::Relay => "Relays", Tab::Leave => if m.me.saved { "Sign out?" } else { "Save your key first" } };
        let on = |k: &str| m.on(k);
        let flip = move |k: &'static str| move |_: Event<PressEventData>| model::flip(model, k);
        let pick = |key: &'static str, list: &'static [&'static str]| {
            let now = m.prefs[key].as_str().unwrap_or(list[0]).to_string();
            rect().width(Size::fill()).horizontal().spacing(4.).padding(4.).corner_radius(24.).background(0xFF2A2A2A).content(Content::Flex).children(list.iter().map(|x| {
                let on = now == *x;
                rect().width(Size::flex(1.)).height(Size::px(44.)).corner_radius(20.).center().background(if on { WHITE } else { 0 }).on_press(move |_| model.write().keep(key, json!(x))).child(txt(*x, 15., 500, 19., -0.01).color(if on { INK } else { 0xFFD0D0D0 })).into_element()
            }))
        };
        let part = |text: &'static str, inner: Rect| rect().width(Size::fill()).spacing(10.).child(rect().padding((0., 0., 0., 4.)).child(txt(text, 16., 500, 20., -0.01))).child(inner);
        let wide = |r: Rect| r.margin((0., -8.));
        let page = match tab {
            Tab::Home => Profile { model }.into_element(),
            Tab::Note => wide(rect().width(Size::fill())).children([("Messages", "Messages"), ("Groups", "Groups"), ("Requests", "New people"), ("Calls", "Calls"), ("Preview", "Show message text"), ("Sound", "Sound"), ("Night", "Quiet from 22 to 7")].map(|(k, text)| switch(text, on(k), flip(k)).into_element())).into_element(),
            Tab::Priv => {
                let blocked: Vec<_> = m.chats.iter().filter(|c| m.flag("blocked", &c.id)).cloned().collect();
                rect().width(Size::fill()).spacing(24.).child(part("Who can message you", pick("reach", &["Everyone", "Friends only"]))).child(part("Delete new messages after", pick("fades", &["Never", "A day", "A week"])))
                    .child(wide(rect().width(Size::fill())).child(switch("Pull the shade when I switch apps", on("Away"), flip("Away"))).child(switch("Ask for my password when I open Shade", on("Lock"), move |_| model::lock_on_open(model))))
                    .maybe_child((!blocked.is_empty()).then(|| part("Blocked", rect().width(Size::fill()).children(blocked.iter().map(|c| {
                        let id = c.id.clone();
                        rect().width(Size::fill()).height(Size::px(56.)).padding((0., 0., 0., 4.)).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex).child(picture(chat_face(c), 40., 14.)).child(line(c.title.clone(), 16., 400, 20., 0.).width(Size::flex(1.)))
                            .child(rect().height(Size::px(44.)).padding((0., 18.)).corner_radius(22.).background(0xFF2E2E2E).center().on_press(move |_| model.write().set_flag("blocked", &id, false)).child(txt("Unblock", 15., 500, 19., 0.))).into_element()
                    }))))).into_element()
            }
            Tab::Size => {
                let size = 16. * m.zoom();
                rect().width(Size::fill()).spacing(24.).child(rect().width(Size::fill()).padding((14., 16.)).corner_radius(20.).background(0xFF2A2A2A).child(txt("Are we still doing breakfast at nine?", size, 400, size * 1.4, -0.01))).child(pick("size", &["Default", "Large", "Largest"])).into_element()
            }
            Tab::Key => rect().width(Size::fill()).spacing(24.)
                .child(plain(if m.me.saved { "You’ve saved it. Use it to sign in anywhere else." } else { "It’s the only way back into your account. We can’t reset it for you. Copy it and paste it into your password app." }))
                .child(snug("Copy my key", if m.me.saved { DULL } else { BRIGHT }, move |_| model::take_key(model))).into_element(),
            Tab::Relay => Relays { model }.into_element(),
            Tab::Leave => rect().width(Size::fill()).spacing(24.).child(plain(if m.me.saved { "You’ve saved your key, so you can sign back in any time. Your chats are removed from this computer." } else { "If you sign out without it, you’ll lose this account for good." }))
                .child(rect().spacing(8.).maybe_child((!m.me.saved).then(|| snug("Copy my key", BRIGHT, move |_| model::take_key(model))))
                    .child(snug(if m.me.saved { "Sign out" } else { "Sign out anyway" }, if m.me.saved { DULL } else { (0xFF2E2E2E, 0xFFFF9B93) }, move |_| model::sign_out(model)))).into_element(),
        };
        let mut shut = move |_: Event<PressEventData>| model.write().settings = None;
        rect().position(Position::new_global().top(0.).left(0.)).layer(Layer::Overlay).width(Size::px(around.width)).height(Size::px(around.height))
            .child(rect().position(Position::new_absolute().top(0.).left(0.)).expanded().background(Color::from_argb((153. * t) as u8, 0, 0, 0)).on_press(move |e: Event<PressEventData>| { e.stop_propagation(); shut(e); }))
            .child(rect().position(Position::new_absolute().left(((around.width - w) / 2.).round()).top(((around.height - h) / 2. + 10. * (1. - t)).round())).layer(2).width(Size::px(w)).height(Size::px(h)).corner_radius(32.).overflow(Overflow::Clip).background(FIELD).opacity(t).horizontal().content(Content::Flex)
                .on_press(|e: Event<PressEventData>| e.stop_propagation())
                .child(rect().width(Size::px(256.)).height(Size::fill()).padding((16., 12.)).background(0xFF161616)
                    .child(Hover { idle: if tab == Tab::Home { 0xFF2E2E2E.into() } else { Color::TRANSPARENT }, over: if tab == Tab::Home { 0xFF2E2E2E.into() } else { 0xFF282828.into() }, round: 20., margin: (0., 0., 8., 0.).into(), height: 60., act: (move |_| model.write().settings = Some(Tab::Home)).into(), inner:
                        rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex).child(picture(m.my_face(), 40., 14.)).child(line(m.me.name.clone(), 17., 600, 22., -0.02).width(Size::flex(1.))).into() })
                    .child(item(Tab::Note, icons::BELL, "Notifications", None)).child(item(Tab::Priv, icons::LOCK, "Privacy", None)).child(item(Tab::Size, icons::SIZE, "Text size", None))
                    .child(item(Tab::Key, icons::KEY, "Login key", (!m.me.saved).then_some("Not saved"))).child(item(Tab::Relay, icons::RELAY, "Relays", None)).child(item(Tab::Leave, icons::OUT, "Sign out", None))
                    .maybe_child(m.news.clone().map(|n| Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 16., margin: 0f32.into(), height: 48., act: (move |_| model::update()).into(), inner:
                        rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(14.).content(Content::Flex).child(icon(icons::GET, 22., WHITE)).child(rect().width(Size::flex(1.)).child(txt("New version", 16., 500, 20., -0.01))).child(txt(n.version, 14., 400, 18., -0.01).color(0xFFC493F5)).into() })))
                .child(rect().width(Size::flex(1.)).height(Size::fill()).child(bars(ScrollView::new()).child(rect().width(Size::fill()).padding((28., 32.)).spacing(24.)
                    .child(rect().width(Size::fill()).height(Size::px(44.)).horizontal().cross_align(Alignment::Center).content(Content::Flex).child(rect().width(Size::flex(1.)).child(txt(title, 26., 600, 32., -0.035)))
                        .child(rect().width(Size::px(44.)).height(Size::px(44.)).corner_radius(22.).background(0xFF2E2E2E).center().on_press(shut).child(icon(icons::CLOSE, 18., WHITE).stroke(2.))))
                    .child(page)))))
    }
}

#[derive(PartialEq)]
struct Profile { model: State_ }
impl Component for Profile {
    fn render(&self) -> impl IntoElement {
        let model = self.model;
        let name = use_state(|| model.peek().me.name.clone());
        let mut seed = use_state(|| model.peek().me.face);
        let now = (name.read().trim().chars().take(30).collect::<String>(), seed());
        // Published once you stop changing it
        use_side_effect_with_deps(&now, move |(n, f): &(String, u32)| {
            if n.is_empty() || (*n == model.peek().me.name && *f == model.peek().me.face) { return; }
            let (n, f) = (n.clone(), *f);
            spawn_in_window(async move { timer(Duration::from_millis(900)).await; if name.peek().trim().chars().take(30).collect::<String>() == n && *seed.peek() == f { model::set_me(model, &n, f); } });
        });
        rect().width(Size::fill()).spacing(24.)
            .child(rect().width(Size::fill()).horizontal().cross_align(Alignment::Center).spacing(16.).content(Content::Flex)
                .child(rect().width(Size::px(96.)).height(Size::px(96.)).on_press(move |_| *seed.write() += 1).child(picture(model::face(&model.read().me.id, seed()), 96., 32.))
                    .child(rect().position(Position::new_absolute().left(74.).top(74.)).layer(2).width(Size::px(28.)).height(Size::px(28.)).padding(3.).corner_radius(14.).background(FIELD).child(rect().expanded().corner_radius(11.).background(0xFF3A3A3A).center().child(icon(icons::AGAIN, 13., WHITE).stroke(2.2)))))
                .child(rect().width(Size::flex(1.)).height(Size::px(52.)).padding((0., 12.)).main_align(Alignment::Center).font_size(28.).font_weight(FontWeight::SEMI_BOLD).letter_spacing(-0.98).child(pen(name, "Your name").width(Size::fill()))))
            .child(rect().width(Size::fill()).padding(20.).corner_radius(28.).background(RAISED).horizontal().cross_align(Alignment::Center).spacing(28.).content(Content::Flex)
                .child(code(model, 196., 18., 22.))
                .child(rect().width(Size::flex(1.)).spacing(20.).child(txt("Let friends scan this to add you", 22., 600, 28., -0.03))
                    .child(rect().height(Size::px(48.)).padding((0., 28.)).corner_radius(24.).background(WHITE).center().on_press(move |_| copy_link(model)).child(txt("Copy link", 16., 500, 20., -0.01).color(INK)))))
    }
}

#[derive(PartialEq)]
struct Relays { model: State_ }
impl Component for Relays {
    fn render(&self) -> impl IntoElement {
        let model = self.model;
        let mut text = use_state(String::new);
        let mut bad = use_state(|| "");
        let typed = text.read().trim().to_string();
        use_side_effect_with_deps(&typed, move |t: &String| if !t.is_empty() { bad.set_if_modified(""); });
        let all = model.read().net.relays.clone();
        let only = all.len() < 2;
        let add = move || {
            let host = text.peek().trim().to_lowercase().trim_start_matches("wss://").trim_end_matches('/').to_string();
            let name = host.split(['/', ':']).next().unwrap_or("");
            if host.contains("://") || host.contains(char::is_whitespace) || !name.contains('.') || name.split('.').any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) { bad.set("That address doesn’t look right. Try wss://relay.example"); return; }
            let mut list: Vec<String> = model.peek().net.relays.iter().map(|r| r.0.clone()).collect();
            if list.iter().any(|r| short(r) == host) { bad.set("You already use this relay"); return; }
            list.push(format!("wss://{host}"));
            text.set(String::new());
            model::relays(model, list);
        };
        rect().width(Size::fill()).spacing(24.).child(plain("Relays carry your messages. Keep at least two, so you stay reachable if one goes down."))
            .child(rect().width(Size::fill()).children(all.iter().map(|(url, up)| {
                let (url, list) = (url.clone(), all.iter().map(|r| r.0.clone()).filter(|r| r != url).collect::<Vec<_>>());
                rect().width(Size::fill()).height(Size::px(60.)).padding((0., 0., 0., 4.)).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex)
                    .child(rect().width(Size::flex(1.)).spacing(2.).child(line(short(&url).to_string(), 16., 500, 22., -0.01))
                        .child(rect().horizontal().cross_align(Alignment::Center).spacing(7.).child(rect().width(Size::px(8.)).height(Size::px(8.)).corner_radius(4.).background(if *up { 0xFF4CC97A } else { 0xFFF2B33D })).child(txt(if *up { "Connected" } else { "Connecting" }, 14., 400, 18., 0.).color(0xFFB3B3B3))))
                    .child(rect().width(Size::px(44.)).height(Size::px(44.)).center().opacity(if only { 0.3 } else { 1. }).on_press(move |_| if !only { model::relays(model, list.clone()) }).child(icon(icons::CLOSE, 16., 0xFFB3B3B3))).into_element()
            })))
            .child(rect().width(Size::fill()).spacing(8.).child(asking(text, "Add a relay, wss://", "Add", !typed.is_empty(), move || { let mut add = add; add() })).maybe_child((!bad.read().is_empty()).then(|| wrong(&bad.read()))))
    }
}
fn short(url: &str) -> &str { url.trim_start_matches("wss://").trim_start_matches("ws://").trim_end_matches('/') }

/// Nothing of the chats is drawn until the Mac has checked who is there.
#[derive(PartialEq)]
pub struct Locked { pub model: State_ }
impl Component for Locked {
    fn render(&self) -> impl IntoElement {
        let model = self.model;
        use_hook(move || model::unlock(model));
        rect().expanded().center().spacing(28.).child(Logo { size: 112., plain: true }).child(snug("Unlock", BRIGHT, move |_| model::unlock(model)))
    }
}
