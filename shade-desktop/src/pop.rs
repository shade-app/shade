//! What opens on top: boxes, the message menu, requests, and the short notes at the bottom.
use crate::{design::*, engine::{Body, Chat, Person}, model::{self, Menu, Pop, State_, Toast, chat_face, face_of, says}, window::{Hover, bars, pen}};
use freya::{engine::prelude::{Paint, PathBuilder, SkRect}, animation::*, prelude::*};
use freya_core::style::render_callback::{RenderCallback, RenderTarget};
use qrcode::{EcLevel, QrCode, types::Color as Dot};
use std::{collections::HashSet, rc::Rc};

pub type Press = EventHandler<Event<PressEventData>>;

/// A wide rounded button. `on` is false while there is nothing to do yet.
pub fn wide(text: impl Into<String>, look: (u32, u32), height: f32, size: f32, act: impl Into<Press>) -> Rect {
    rect().width(Size::fill()).height(Size::px(height)).corner_radius(height / 2.).background(look.0).center().on_press(act).child(txt(text.into(), size, 500, size * 1.25, -0.01).color(look.1))
}
pub const BRIGHT: (u32, u32) = (WHITE, INK);
pub const DULL: (u32, u32) = (0xFF2E2E2E, WHITE);
pub const PLAIN: (u32, u32) = (0x00000000, WHITE);
pub fn if_on(on: bool) -> (u32, u32) { if on { BRIGHT } else { (RAISED, FAINT) } }

/// Fades in and rises a little. `t` goes from 0 to 1.
pub fn appear() -> f32 {
    let animation = use_animation(|c: &mut AnimConfiguration| { c.on_creation(OnCreation::Run); AnimNum::new(0., 1.).time(200).ease(Ease::Out).function(Function::Expo) });
    animation.read().value()
}

/// The dark behind a box, and the box in the middle.
#[derive(PartialEq)]
pub struct Boxed { pub title: String, pub back: Option<Press>, pub shut: Press, pub inner: crate::window::Kept }
impl Component for Boxed {
    fn render(&self) -> impl IntoElement {
        let t = appear();
        let shut = self.shut.clone();
        let around = Platform::get().current_window().root_size;
        let around = *around.read();
        let mut size = use_state(|| Size2D::new(432., 300.));
        rect().position(Position::new_global().top(0.).left(0.)).layer(Layer::Overlay).width(Size::px(around.width)).height(Size::px(around.height))
            .child(rect().position(Position::new_absolute().top(0.).left(0.)).expanded().background(Color::from_argb((153. * t) as u8, 0, 0, 0)).on_press(move |e: Event<PressEventData>| { e.stop_propagation(); shut.call(e); }))
            .child(rect().position(Position::new_absolute().left(((around.width - size().width) / 2.).round()).top(((around.height - size().height) / 2. + 10. * (1. - t)).round())).layer(2).width(Size::px(432.)).opacity(t)
                .on_sized(move |e: Event<SizedEventData>| size.set_if_modified(e.area.size)).on_press(|e: Event<PressEventData>| e.stop_propagation())
                .padding(24.).corner_radius(32.).background(FIELD).spacing(20.)
                .child(rect().width(Size::fill()).horizontal().cross_align(Alignment::Center).spacing(4.).content(Content::Flex)
                    .maybe_child(self.back.clone().map(|b| rect().margin((0., 0., 0., -10.)).width(Size::px(44.)).height(Size::px(44.)).center().on_press(b).child(icon(icons::BACK, 24., WHITE))))
                    .child(rect().width(Size::flex(1.)).padding((0., 0., 0., 4.)).child(line(self.title.clone(), 22., 600, 28., -0.03)))
                    .child(rect().width(Size::px(44.)).height(Size::px(44.)).corner_radius(22.).background(0xFF2E2E2E).center().on_press(self.shut.clone()).child(icon(icons::CLOSE, 18., WHITE).stroke(2.))))
                .child(self.inner.0.clone()))
    }
}

#[derive(PartialEq)]
pub struct Pops { pub model: State_ }
impl Component for Pops {
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        let pop = model.read().pop.clone();
        let (title, back, inner) = match &pop {
            Pop::Add => ("New chat", false, Add { model }.into_element()),
            Pop::Code => ("My code", true, MyCode { model }.into_element()),
            Pop::Group => ("New group", true, Group { model }.into_element()),
            Pop::Found(p) => ("Found someone", true, found(model, p)),
            Pop::None => ("", false, rect().into_element()),
        };
        Boxed { title: title.into(), back: back.then(|| (move |_| model.write().pop = Pop::Add).into()), shut: (move |_| model.write().pop = Pop::None).into(), inner: inner.into() }
    }
}

fn found(model: State_, p: &Person) -> Element {
    let id = p.id.clone();
    rect().width(Size::fill()).spacing(20.)
        .child(rect().width(Size::fill()).padding((8., 0.)).cross_align(Alignment::Center).spacing(14.).child(picture(face_of(p), 96., 32.)).child(line(p.name.clone(), 22., 600, 28., -0.03)))
        .child(wide("Add friend", BRIGHT, 52., 16., move |_| model::befriend(model, &id))).into_element()
}

fn choice(d: &'static str, text: &'static str, act: impl Into<Press>) -> Hover {
    Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 16., act: act.into(), margin: 0f32.into(), height: 54., inner:
        rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(14.).content(Content::Flex)
            .child(icon(d, 22., WHITE)).child(rect().width(Size::flex(1.)).child(txt(text, 16., 500, 20., -0.01))).child(icon(icons::NEXT, 20., FAINT)).into() }
}

/// A field with its button inside.
pub fn asking(text: State<String>, hint: &'static str, button: &'static str, on: bool, go: impl Fn() + Clone + 'static) -> Rect {
    let tap = go.clone();
    rect().width(Size::fill()).height(Size::px(52.)).padding((4., 4., 4., 16.)).corner_radius(26.).background(0xFF2E2E2E).horizontal().cross_align(Alignment::Center).spacing(8.).content(Content::Flex).font_size(16.).letter_spacing(-0.16)
        .child(pen(text, hint).width(Size::flex(1.)).auto_focus(true).on_submit(move |_| go()))
        .child(rect().height(Size::px(44.)).padding((0., 20.)).corner_radius(22.).background(if on { WHITE } else { 0xFF3A3A3A }).center().on_press(move |_| if on { tap() }).child(txt(button, 16., 500, 20., -0.01).color(if on { INK } else { 0xFF9A9A9A })))
}
pub fn wrong(text: &str) -> Rect { rect().padding((0., 0., 0., 16.)).child(txt(text.to_string(), 14., 400, 20., 0.).color(0xFFFF9B93)) }

#[derive(PartialEq)]
struct Add { model: State_ }
impl Component for Add {
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        let mut link = use_state(String::new);
        let mut bad = use_state(|| "");
        let mut busy = use_state(|| false);
        let typed = link.read().trim().to_string();
        use_side_effect_with_deps(&typed, move |t: &String| if !t.is_empty() { bad.set_if_modified(""); });
        let find = move || {
            let text = link.peek().trim().to_string();
            if text.is_empty() || *busy.peek() { return; }
            if text.contains("nsec1") { link.set(String::new()); bad.set("That’s a private key. Never share it with anyone"); return; }
            busy.set(true);
            model::ask(model, move |e| async move { e.find(&text).await }, move |p: Option<Person>| {
                busy.set_if_modified(false);
                if model.peek().pop != Pop::Add { return; }
                match p { None => bad.set("That doesn’t look like a link or an npub"), Some(p) if p.id == model.peek().me.id => bad.set("That’s your own code"), Some(p) => model.write().pop = Pop::Found(p) }
            });
        };
        rect().width(Size::fill()).spacing(20.)
            .child(rect().width(Size::fill()).padding((0., 0.)).margin((-8., 0., 0., 0.))
                .child(choice(icons::CODE, "Show my code", move |_| model.write().pop = Pop::Code))
                .child(choice(icons::CREW, "New group", move |_| model.write().pop = Pop::Group)))
            .child(rect().width(Size::fill()).spacing(8.)
                .child(asking(link, "Paste a link or npub", if busy() { "Finding" } else { "Find" }, !typed.is_empty() && !busy(), move || { let mut find = find; find() }))
                .maybe_child((!bad.read().is_empty()).then(|| wrong(&bad.read()))))
    }
}

/// A code another phone can scan, with your picture in the middle.
#[derive(PartialEq)]
pub struct Code { text: String, face: Face, size: f32, pad: f32, round: f32 }
impl Component for Code {
    fn render(&self) -> impl IntoElement {
        // Enough spare information that the picture may cover the middle
        let made = QrCode::with_error_correction_level(&self.text, EcLevel::Q).ok();
        let (n, mut path) = (made.as_ref().map_or(1, |q| q.width()), PathBuilder::new());
        for (i, dot) in made.iter().flat_map(|q| q.to_colors()).enumerate() { if dot == Dot::Dark { path.add_rect(SkRect::from_xywh((i % n) as f32, (i / n) as f32, 1., 1.), None, None); } }
        let path = path.detach();
        let side = self.size - self.pad * 2.;
        rect().width(Size::px(self.size)).height(Size::px(self.size)).padding(self.pad).corner_radius(self.round).background(WHITE)
            .child(rect().width(Size::px(side)).height(Size::px(side)).background(RenderCallback::new(move |c| {
                let RenderTarget::Background { canvas, .. } = &c.target else { return };
                canvas.scale((side / n as f32, side / n as f32));
                let mut paint = Paint::default();
                paint.set_anti_alias(false).set_color(Color::from(NIGHT));
                canvas.draw_path(&path, &paint);
            })))
            .child(rect().position(Position::new_absolute().left(side / 2. - 24.).top(side / 2. - 24.)).layer(2).width(Size::px(48.)).height(Size::px(48.)).padding(4.).corner_radius(17.).background(WHITE).child(picture(self.face, 40., 13.)))
    }
}
pub fn code(model: State_, size: f32, pad: f32, round: f32) -> Code { let m = model.read(); Code { size, pad, round, text: format!("nostr:{}", m.me.npub), face: m.my_face() } }
pub fn copy_link(model: State_) {
    let npub = model.peek().me.npub.clone();
    model::copy(model, format!("Chat with me on Shade. Copy this message, then tap New chat and paste it:\nnostr:{npub}"), "Link copied");
}

#[derive(PartialEq)]
struct MyCode { model: State_ }
impl Component for MyCode {
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        rect().width(Size::fill()).spacing(20.).cross_align(Alignment::Center).child(code(model, 232., 22., 36.)).child(wide("Copy link", BRIGHT, 52., 16., move |_| { model.write().pop = Pop::None; copy_link(model); }))
    }
}

/// What a new account sees where the chats will be.
#[derive(PartialEq)]
pub struct Lonely { pub model: State_ }
impl Component for Lonely {
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        rect().expanded().padding((16., 24., 28., 24.)).content(Content::Flex)
            .child(rect().width(Size::fill()).height(Size::flex(1.)).center().spacing(32.).child(code(model, 232., 22., 36.))
                .child(rect().cross_align(Alignment::Center).spacing(8.).child(txt("Add your first friend", 28., 600, 34., -0.035)).child(txt("They can scan this or open your link", 16., 400, 24., -0.01).color(QUIET))))
            .child(rect().width(Size::fill()).spacing(8.).child(wide("Copy link", BRIGHT, 56., 17., move |_| copy_link(model))).child(wide("Paste their link", PLAIN, 48., 17., move |_| model.write().pop = Pop::Add)))
    }
}

#[derive(PartialEq)]
struct Group { model: State_ }
impl Component for Group {
    fn render(&self) -> impl IntoElement {
        let model = self.model;
        let name = use_state(String::new);
        let mut with = use_state(HashSet::<String>::new);
        let friends = model.read().friends();
        let ok = with.read().len() >= 2 && !name.read().trim().is_empty();
        let make = move |_| if ok { model::group(model, name.peek().trim(), &with.peek()) };
        rect().width(Size::fill()).spacing(20.)
            .child(rect().width(Size::fill()).spacing(8.).child(rect().padding((0., 0., 0., 4.)).child(txt("Group name", 15., 500, 20., 0.)))
                .child(field(name, "Sunday dinner", true)))
            .child(rect().width(Size::fill()).height(Size::px(280.)).overflow(Overflow::Clip).child(bars(ScrollView::new())
                .maybe_child(friends.is_empty().then(|| rect().width(Size::fill()).height(Size::px(280.)).center().child(txt("Add a friend first", 16., 400, 24., 0.).color(QUIET))))
                .children(friends.into_iter().map(|p| {
                    let (on, id) = (with.read().contains(&p.id), p.id.clone());
                    Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 18., margin: 0f32.into(), height: 56., act: (move |_| { let mut w = with.write(); if !w.remove(&id) { w.insert(id.clone()); } }).into(), inner:
                        rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex).child(picture(face_of(&p), 40., 14.)).child(line(p.name, 16., 500, 20., -0.01).width(Size::flex(1.)))
                            .child(rect().width(Size::px(26.)).height(Size::px(26.)).corner_radius(13.).background(if on { WHITE } else { 0xFF333333 }).center().maybe_child(on.then(|| icon(icons::TICK, 18., INK).stroke(2.2)))).into() }.into_element()
                }))))
            .child(wide(if with.read().len() < 2 { "Pick at least two friends" } else { "Create group" }, if ok { BRIGHT } else { (RAISED, QUIET) }, 52., 16., make))
    }
}

/// A plain text field.
pub fn field(text: State<String>, hint: &'static str, focus: bool) -> Rect {
    rect().width(Size::fill()).height(Size::px(52.)).padding((0., 16.)).corner_radius(16.).background(0xFF2E2E2E).main_align(Alignment::Center).font_size(16.).letter_spacing(-0.16).child(pen(text, hint).width(Size::fill()).auto_focus(focus))
}

/// The menu for one message, next to the mouse.
#[derive(PartialEq)]
pub struct Small { pub model: State_, pub menu: Menu }
impl Component for Small {
    fn render(&self) -> impl IntoElement {
        let (mut model, menu) = (self.model, &self.menu);
        let t = appear();
        let around = Platform::get().current_window().root_size;
        let around = *around.read();
        let line_ = &menu.line;
        // Taking something back cannot be undone, so it takes a second click
        let mut sure = use_state(|| false);
        let (edits, takes) = (model::can_edit(line_), line_.mine && matches!(line_.body, Body::Text(_) | Body::Photo | Body::Gif(_) | Body::Voice { .. }));
        let tall = 64. + 44. * (3 + edits as i32 + takes as i32) as f32;
        let (x, y) = (menu.x.min(around.width - 308.).max(12.), menu.y.min(around.height - tall - 12.).max(12.));
        let act = |d: &'static str, text: &'static str, color: u32, act: Press| Hover { idle: Color::TRANSPARENT, over: 0xFF333333.into(), round: 14., act, margin: 0f32.into(), height: 44., inner:
            rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(14.).child(icon(d, 22., color)).child(txt(text, 15., 500, 19., -0.01).color(color)).into() };
        let (a, b, c, d, f) = (line_.clone(), line_.clone(), line_.clone(), line_.clone(), line_.clone());
        rect().position(Position::new_global().top(0.).left(0.)).layer(Layer::Overlay).width(Size::px(around.width)).height(Size::px(around.height))
            .child(rect().position(Position::new_absolute().top(0.).left(0.)).expanded().background(Color::from_argb(1, 0, 0, 0)).on_press(move |e: Event<PressEventData>| { e.stop_propagation(); model.write().menu = None; }))
            .child(rect().position(Position::new_absolute().left(x).top(y)).layer(2).width(Size::px(296.)).padding(8.).corner_radius(24.).background(RAISED).spacing(6.).opacity(t).scale(0.94 + 0.06 * t)
                .shadow((0., 20., 50., 0., Color::from_argb(128, 0, 0, 0))).shadow((0., 0., 0., 1., Color::from_argb(20, 255, 255, 255)))
                .child(rect().width(Size::fill()).horizontal().spacing(5.6).children(["❤️", "😂", "👍", "🔥", "😮", "😢"].into_iter().map(|mood| {
                    let (l, on) = (line_.clone(), line_.my_mood == mood);
                    rect().width(Size::px(42.)).height(Size::px(42.)).corner_radius(21.).background(if on { MINE } else { 0xFF2E2E2E }).center().on_press(move |_| model::react(model, &l, mood)).child(txt(mood, 21., 400, 42., 0.)).into_element()
                })))
                .child(rect().width(Size::fill())
                    .child(act(icons::REPLY, "Reply", WHITE, (move |_| { let mut m = model.write(); m.menu = None; m.edit = None; m.reply = Some(a.clone()); }).into()))
                    .child(act(icons::COPY, "Copy", WHITE, (move |_| { model.write().menu = None; model::copy(model, says(&b), "Copied"); }).into()))
                    .maybe_child(edits.then(|| act(icons::PEN, "Edit", WHITE, (move |_| { let mut m = model.write(); m.menu = None; m.reply = None; m.edit = Some(d.clone()); }).into())))
                    .child(act(icons::UNSEEN, "Hide for me", WHITE, (move |_| model::hide(model, &c)).into()))
                    .maybe_child(takes.then(|| act(icons::BIN, if sure() { "Click again to unsend" } else { "Unsend" }, 0xFFFF9B93, (move |_| if *sure.peek() { model::unsend(model, &f) } else { sure.set(true) }).into())))))
    }
}

#[derive(PartialEq)]
pub struct Note { pub model: State_, pub toast: Toast, pub up: f32 }
impl Component for Note {
    fn render(&self) -> impl IntoElement {
        let model = self.model;
        let around = Platform::get().current_window().root_size;
        rect().position(Position::new_absolute().left(0.).top(around.read().height - 16. - self.up - 56.)).layer(70).width(Size::percent(100.)).cross_align(Alignment::Center)
                .child(rect().height(Size::px(56.)).min_width(Size::px(260.)).max_width(Size::px(460.)).padding((0., 6., 0., 20.)).corner_radius(28.).background(0xFF2E2E2E).horizontal().cross_align(Alignment::Center).spacing(12.)
                    .main_align(Alignment::SpaceBetween)
                    .child(line(self.toast.text.clone(), 16., 500, 20., -0.01).max_width(Size::px(if self.toast.undo.is_some() { 330. } else { 428. })))
                    .maybe_child(self.toast.undo.is_some().then(|| rect().height(Size::px(44.)).padding((0., 20.)).corner_radius(22.).background(WHITE).center().on_press(move |_| model::undo(model)).child(txt("Undo", 16., 500, 20., -0.01).color(INK)))))
    }
}

/// People who are not friends yet.
#[derive(PartialEq)]
pub struct Asks { pub model: State_, pub asks: Vec<Rc<Chat>> }
impl Component for Asks {
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        let t = appear();
        let ids: Vec<String> = self.asks.iter().map(|c| c.id.clone()).collect();
        rect().position(Position::new_absolute().top(0.).left(344. * (1. - t))).layer(50).width(Size::px(344.)).height(Size::percent(100.)).padding((16., 0., 0., 0.)).background(NIGHT).content(Content::Flex)
            .child(rect().width(Size::fill()).height(Size::px(52.)).padding((0., 20., 0., 8.)).horizontal().cross_align(Alignment::Center).spacing(4.).content(Content::Flex)
                .child(rect().width(Size::px(44.)).height(Size::px(44.)).center().on_press(move |_| model.write().asks = false).child(icon(icons::BACK, 26., WHITE)))
                .child(rect().width(Size::flex(1.)).child(txt("Message requests", 18., 600, 24., -0.02)))
                .maybe_child((!ids.is_empty()).then(|| rect().height(Size::px(44.)).center().on_press(move |_| model::decline(model, &ids, "Requests cleared".into())).child(txt("Clear all", 16., 500, 20., -0.01)))))
            .child(rect().width(Size::fill()).height(Size::flex(1.)).overflow(Overflow::Clip).child(bars(ScrollView::new()).child(rect().width(Size::fill()).padding((16., 12.)).spacing(12.)
                .maybe_child(self.asks.is_empty().then(|| rect().width(Size::fill()).padding((240., 24., 0., 24.)).cross_align(Alignment::Center).child(txt("No requests right now", 16., 400, 24., 0.).color(QUIET))))
                .children(self.asks.iter().map(|c| {
                    let (yes, no, name) = (c.id.clone(), c.id.clone(), c.title.clone());
                    // One long message must not push everybody else away
                    let words: String = c.thread.last().map(says).unwrap_or_default();
                    rect().width(Size::fill()).padding(16.).corner_radius(28.).background(INK).spacing(16.)
                        .child(rect().width(Size::fill()).horizontal().spacing(12.).content(Content::Flex).child(picture(chat_face(c), 52., 18.))
                            .child(rect().width(Size::flex(1.)).spacing(2.).child(line(c.title.clone(), 16., 600, 22., -0.01)).child(txt(words, 15., 400, 21., 0.).color(0xFFC4C4C4).max_lines(6).text_overflow(TextOverflow::Ellipsis))))
                        .child(rect().width(Size::fill()).horizontal().spacing(8.).content(Content::Flex)
                            .child(rect().width(Size::flex(1.)).child(wide("Decline", DULL, 44., 16., move |_| model::decline(model, std::slice::from_ref(&no), format!("Request from {name} declined")))))
                            .child(rect().width(Size::flex(1.)).child(wide("Accept", BRIGHT, 44., 16., move |_| model::accept(model, &yes))))).into_element()
                })))))
    }
}
