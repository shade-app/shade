//! The panel about one person or group, on the right.
use crate::{shade::{Look, Swatch}, wall::{BUBBLES, KINDS, Paper, Wall}, design::*, engine::Chat, model::{self, State_, chat_face, face_of}, pop::field, room::Tool, window::{Hover, bars}};
use freya::prelude::*;
use serde_json::json;
use std::{rc::Rc, time::Duration};

/// A line with a switch at the end.
pub fn switch(text: impl Into<String>, on: bool, act: impl Into<EventHandler<Event<PressEventData>>>) -> Hover {
    Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 16., act: act.into(), margin: 0f32.into(), height: 54., inner:
        rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(14.).content(Content::Flex).child(rect().width(Size::flex(1.)).child(line(text.into(), 16., 500, 20., -0.01))).child(Toggle { on }).into() }
}
#[derive(PartialEq)]
struct Toggle { on: bool }
impl Component for Toggle {
    fn render(&self) -> impl IntoElement {
        rect().width(Size::px(50.)).height(Size::px(30.)).padding(3.).corner_radius(15.).background(if self.on { FOCUS } else { 0xFF444444 }).cross_align(if self.on { Alignment::End } else { Alignment::Start })
            .child(rect().width(Size::px(24.)).height(Size::px(24.)).corner_radius(12.).background(WHITE))
    }
}
fn red(d: &'static str, text: &'static str, act: impl Into<EventHandler<Event<PressEventData>>>) -> Hover {
    Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 16., act: act.into(), margin: 0f32.into(), height: 54., inner:
        rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(14.).child(icon(d, 22., 0xFFFF9B93)).child(txt(text, 16., 500, 20., -0.01).color(0xFFFF9B93)).into() }
}

#[derive(PartialEq)]
pub struct About { pub model: State_, pub chat: Rc<Chat> }
impl Component for About {
    fn render_key(&self) -> DiffKey { crate::window::key(&self.chat.id) }
    fn render(&self) -> impl IntoElement {
        let (mut model, chat) = (self.model, self.chat.clone());
        let id = chat.id.clone();
        let nick = use_state(|| model.peek().prefs["nicks"][&chat.id].as_str().unwrap_or("").to_string());
        let typed = nick.read().clone();
        let who = id.clone();
        use_side_effect_with_deps(&typed, move |t: &String| {
            if model.peek().prefs["nicks"][&who].as_str().unwrap_or("") == t { return; }
            let (t, who) = (t.clone(), who.clone());
            // Once the typing stops, not for every letter
            spawn_in_window(async move { timer(Duration::from_millis(400)).await; if *nick.peek() == t { model::nickname(model, &who, &t); } });
        });
        let m = model.read();
        let flip = |key: &'static str| { let id = id.clone(); move |_: Event<PressEventData>| { let mut m = model.write(); let on = !m.flag(key, &id); m.set_flag(key, &id, on); } };
        let (a, b, name) = (id.clone(), id.clone(), chat.title.clone());
        let name2 = name.clone();
        rect().width(Size::px(328.)).height(Size::fill()).padding((8., 8., 8., 0.)).child(rect().expanded().corner_radius(28.).background(ROOM).overflow(Overflow::Clip)
            .child(bars(ScrollView::new()).child(rect().width(Size::fill()).padding((72., 20., 16., 20.)).spacing(24.)
                .child(rect().width(Size::fill()).cross_align(Alignment::Center).spacing(14.).child(picture(chat_face(&chat), 112., 38.)).child(line(chat.title.clone(), 24., 600, 30., -0.035)))
                .child(rect().width(Size::fill()).spacing(8.).child(rect().padding((0., 0., 0., 4.)).child(txt("Nickname", 15., 500, 20., 0.))).child(field(nick, "Only you see this", false).background(RAISED)))
                .child(rect().width(Size::fill()).child(Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 16., act: (move |_| model.write().dress = true).into(), margin: 0f32.into(), height: 54., inner:
                        rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(14.).content(Content::Flex).child(rect().width(Size::flex(1.)).child(line("Background and shade", 16., 500, 20., -0.01))).child(icon(icons::NEXT, 18., FAINT)).into() })
                    .child(switch("Pin to top", m.flag("pinned", &id), flip("pinned"))).child(switch("Mute", m.flag("muted", &id), flip("muted"))))
                .child(part("Delete new messages after").child(rect().width(Size::fill()).height(Size::px(48.)).padding(4.).corner_radius(24.).background(RAISED).horizontal().content(Content::Flex)
                    .children([("Never", 0), ("1 hour", 3600), ("1 day", 86_400), ("1 week", 604_800)].map(|(name, secs)| {
                        let (id, on) = (id.clone(), chat.timer == secs);
                        rect().width(Size::flex(1.)).height(Size::fill()).corner_radius(20.).center().background(if on { WHITE.into() } else { Color::TRANSPARENT }).on_press(move |_| model::set_timer(model, &id, secs))
                            .child(txt(name, 14., 500, 18., -0.01).color(if on { INK } else { 0xFFD0D0D0 })).into_element()
                    }))))
                .maybe_child(chat.crowd().then(|| rect().width(Size::fill()).child(rect().padding((0., 12., 6., 12.)).child(txt("In this group", 15., 500, 20., 0.)))
                    .children(chat.members.iter().map(|p| {
                        let friend = m.chat(&p.id).is_some_and(|c| !c.asking);
                        let id = p.id.clone();
                        Hover { idle: Color::TRANSPARENT, over: if friend { 0xFF282828.into() } else { Color::TRANSPARENT }, round: 16., margin: 0f32.into(), height: 52., act: (move |_| if friend { model::open(model, &id); }).into(), inner:
                            rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(12.).child(picture(face_of(p), 36., 12.)).child(line(p.name.clone(), 16., 400, 20., -0.01)).into() }.into_element()
                    }))))
                .child(rect().width(Size::fill())
                    .child(red(icons::BIN, "Remove chat", move |_| model::away(model, &a, "gone", format!("Chat with {name} removed"))))
                    .maybe_child((!chat.crowd()).then(|| red(icons::BLOCK, "Block", move |_| model::away(model, &b, "blocked", format!("{name2} is blocked"))))))))
            .child(rect().position(Position::new_absolute().left(262.).top(14.)).layer(3).child(Tool { d: icons::CLOSE, size: 44., icon: 18., act: (move |_| { let mut m = model.write(); (m.about, m.dress) = (false, false); }).into() })))
    }
}

/// A choice shown as a picture, with a ring around the chosen one.
#[derive(PartialEq)]
struct Tile { on: bool, size: (f32, f32), round: f32, name: Option<&'static str>, inner: Element, act: EventHandler<Event<PressEventData>> }
impl Component for Tile {
    fn render(&self) -> impl IntoElement {
        let mut over = use_state(|| false);
        let (w, h) = self.size;
        rect().width(Size::px(w)).cross_align(Alignment::Center).spacing(5.).on_press(self.act.clone()).on_pointer_enter(move |_| over.set(true)).on_pointer_leave(move |_| over.set(false))
            .child(rect().width(Size::px(w)).height(Size::px(h)).padding(4.).corner_radius(self.round + 4.).background(if self.on { WHITE.into() } else if over() { Color::from(0xFF3A3A3A) } else { Color::TRANSPARENT })
                .child(rect().expanded().padding(if self.on { 2. } else { 0. }).corner_radius(self.round).background(ROOM).overflow(Overflow::Clip)
                    .child(rect().expanded().corner_radius(if self.on { self.round - 2. } else { self.round }).overflow(Overflow::Clip).center().child(self.inner.clone()))))
            .maybe_child(self.name.map(|n| txt(n, 14., if self.on { 600 } else { 400 }, 18., -0.01).color(if self.on { WHITE } else { 0xFFC4C4C4 })))
    }
}
fn part(title: &'static str) -> Rect { rect().width(Size::fill()).spacing(10.).child(rect().padding((0., 0., 0., 4.)).child(txt(title, 15., 500, 20., 0.))) }

/// The page about how one chat looks. The chat itself, right beside it, is the preview.
#[derive(PartialEq)]
pub struct Dress { pub model: State_, pub chat: Rc<Chat> }
impl Component for Dress {
    fn render_key(&self) -> DiffKey { crate::window::key(&format!("dress {}", self.chat.id)) }
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        let (id, face) = (self.chat.id.clone(), chat_face(&self.chat));
        // A photo stays at hand while trying out the others
        let mut last = use_state(|| model.peek().wall(&id).photo);
        let m = model.read();
        let (wall, look, mine) = (m.wall(&id), m.look(&id), m.my_face());
        if !wall.photo.is_empty() { last.set_if_modified(wall.photo.clone()); }
        let put = { let id = id.clone(); move |w: Wall| { let id = id.clone(); move |_: Event<PressEventData>| model.write().set_one("walls", &id, w.save()) } };
        let kinds = KINDS.iter().enumerate().map(|(k, name)| {
            let photo = last.read().clone();
            let empty = k == 5 && photo.is_empty();
            let w = Wall { kind: k, set: wall.set, photo: photo.clone() };
            // Two small bubbles, so the tile shows how the words will sit on it too
            let bead = |left: f32, top: f32, wide: f32, fill: u32| rect().position(Position::new_absolute().left(left).top(top)).layer(2).width(Size::px(wide)).height(Size::px(12.)).corner_radius(6.).background(fill);
            let inner = if empty { rect().expanded().background(RAISED).center().child(icon(icons::PLUS, 22., 0xFFC4C4C4)).into_element() } else {
                rect().expanded().background(NIGHT).maybe_child((k > 0).then(|| Paper { model, wall: w.clone(), face, round: 0., cell: 3. }))
                    .child(bead(8., 17., 36., 0xFF333333)).child(bead(40., 34., 32., w.bubble(face))).into_element()
            };
            let again = id.clone();
            // The photo again, once it is up, means another photo
            let act: EventHandler<Event<PressEventData>> = if empty || (k == 5 && wall.kind == 5) { (move |_| model::pick_wall(model, &again)).into() } else { put(w).into() };
            Tile { on: wall.kind == k, size: (90., 72.), round: 14., name: Some(name), inner, act }.into_element()
        }).collect::<Vec<_>>();
        // On plain black your bubbles are the usual purple, so there is nothing to follow
        let dots = std::iter::once(None).filter(|_| wall.kind > 0).chain((0..8).map(Some)).map(|set| {
            let inner = match set { None if wall.kind == 5 => Paper { model, wall: wall.clone(), face, round: 0., cell: 3. }.into_element(), None => picture(face, 24., 8.).into_element(), Some(s) => rect().expanded().background(BUBBLES[s]).into_element() };
            Tile { on: wall.set == set || (wall.kind == 0 && wall.set.is_none() && set == Some(0)), size: (32., 32.), round: 12., name: None, inner, act: put(Wall { set, ..wall.clone() }).into() }.into_element()
        }).collect::<Vec<_>>();
        let looks = Look::ALL.into_iter().map(|l| { let id = id.clone(); Tile { on: l == look, size: (68., 56.), round: 14., name: Some(l.name()), inner: Swatch { look: l, inks: mine.inks() }.into_element(), act: (move |_| model.write().set_one("styles", &id, json!(l.name()))).into() }.into_element() }).collect::<Vec<_>>();
        let mut kinds = kinds.into_iter();
        let (top, low): (Vec<_>, Vec<_>) = (kinds.by_ref().take(3).collect(), kinds.collect());
        let all = id.clone();
        rect().width(Size::px(328.)).height(Size::fill()).padding((8., 8., 8., 0.)).child(rect().expanded().corner_radius(28.).background(ROOM).overflow(Overflow::Clip)
            .child(bars(ScrollView::new()).child(rect().width(Size::fill()).padding((76., 20., 20., 20.)).spacing(28.)
                .child(part("Background").child(rect().width(Size::fill()).spacing(12.).child(rect().horizontal().spacing(5.).children(top)).child(rect().horizontal().spacing(5.).children(low))))
                .child(part("Colour").child(rect().horizontal().children(dots)))
                .child(part("Shade").child(rect().horizontal().spacing(2.).children(looks)))
                .child(crate::pop::wide("Use for all chats", crate::pop::DULL, 48., 16., move |_| model::look_everywhere(model, &all)))))
            .child(rect().position(Position::new_absolute().left(14.).top(14.)).layer(3).width(Size::px(292.)).height(Size::px(44.)).horizontal().cross_align(Alignment::Center).content(Content::Flex)
                .child(Tool { d: icons::BACK, size: 44., icon: 22., act: (move |_| model.write().dress = false).into() })
                .child(rect().width(Size::flex(1.)).padding((0., 0., 0., 4.)).child(txt("Background and shade", 17., 600, 22., -0.02)))
                .child(Tool { d: icons::CLOSE, size: 44., icon: 18., act: (move |_| { let mut m = model.write(); (m.about, m.dress) = (false, false); }).into() })))
    }
}
