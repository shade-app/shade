//! The main window: the chat list on the left, the open conversation on the right.
use crate::{call::{Calling, Card}, design::*, engine::calls::Stage, engine::{Chat, Engine, Update}, model::{self, Model, Pop, State_, chat_face, says}, panel::{About, Dress}, pop, room::Room, settings::{Locked, Settings, Tab}, shade::*, welcome::Welcome};
use freya::prelude::*;
use std::{cell::RefCell, rc::Rc};
use tokio::sync::mpsc::UnboundedReceiver;

/// The design's own people, without an account or a network.
pub fn demo() -> impl IntoElement { shell(Model::demo, None) }
/// The same people with something else going on, for drawing one screen at a time.
pub fn scene(set: fn(&mut Model)) -> impl IntoElement { shell(move || { let mut m = Model::demo(); set(&mut m); m }, None) }

/// The real app.
pub fn live(engine: Engine, updates: Rc<RefCell<Option<UnboundedReceiver<Update>>>>) -> impl IntoElement { shell(move || Model::live(engine), Some(updates)) }

fn shell(make: impl FnOnce() -> Model, updates: Option<Rc<RefCell<Option<UnboundedReceiver<Update>>>>>) -> Rect {
    let model = use_state(make);
    use_hook(|| {
        let Some(updates) = updates.and_then(|u| u.borrow_mut().take()) else { return };
        model::listen(model, updates);
        model::answer(model);
        // Only somebody with an account is asked whether Shade may notify them
        if model.peek().signed { crate::mac::ask_to_notify(); }
        model::ask(model, |e| async move { e.start().await }, |()| {});
    });
    let page = rect().expanded().background(NIGHT).color(WHITE).font_family("Onest").text_height(TextHeightBehavior::All);
    if model.read().locked { page.child(Locked { model }) } else if model.read().signed && model.read().lesson.is_some() { page.child(Lesson { model }) } else if model.read().signed { page.child(Main { model }) } else { page.child(Welcome { model }) }
}

/// Everybody new to this Mac first tries the shade in a made-up chat, in the same room as the real ones.
#[derive(PartialEq)]
struct Lesson { model: State_ }
impl Component for Lesson {
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        let mut practice = use_state(|| Model::lesson(model.peek().me.clone()));
        let shade = use_shade();
        let over = practice.read().lesson == Some(4);
        use_side_effect_with_deps(&over, move |over: &bool| if *over { model.write().lesson = None; });
        rect().expanded().padding(8.).on_global_key_down(move |e: Event<KeyboardEventData>| if e.key == Key::Named(NamedKey::Escape) { practice.write().lesson = Some(4); }).child(
            rect().expanded().background(ROOM).corner_radius(28.).overflow(Overflow::Clip).maybe_child(practice.read().current().map(|chat| Room { model: practice, shade, chat }))
                .maybe_child(model.read().toast.clone().map(|toast| pop::Note { model, toast, up: 220. })))
    }
}

#[derive(PartialEq)]
struct Main { model: State_ }
impl Component for Main {
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        let shade = use_shade();
        let find = use_a11y();
        // Only a chat that can be seen counts as read
        let front = Platform::get().current_window().is_app_focused;
        let looking = if front() { model.read().open.clone() } else { None };
        use_side_effect_with_deps(&looking, move |room: &Option<String>| if let Some(e) = &model.peek().engine { e.look(room.as_deref()); });
        let away = !front();
        use_side_effect_with_deps(&away, move |away: &bool| {
            if !away || !model.peek().on("Away") { return; }
            let Some(id) = model.peek().open.clone() else { return };
            model.write().set_flag("shaded", &id, true);
            shade.place(true);
        });
        let id = model.read().open.clone();
        use_side_effect_with_deps(&id, move |id: &Option<String>| shade.place(id.as_ref().is_some_and(|id| model.peek().shaded(id))));
        let m = model.read();
        rect().expanded().horizontal().content(Content::Flex)
            .on_global_key_down(move |e: Event<KeyboardEventData>| {
                if e.key == Key::Named(NamedKey::Escape) {
                    let busy = { let m = model.peek(); m.settings.is_some() || m.pop != Pop::None || m.menu.is_some() || m.asks || m.reply.is_some() || m.about || m.edit.is_some() || m.seek || m.call_open && m.call.as_ref().is_some_and(|c| c.stage != Stage::Ringing) };
                    if busy { let mut m = model.write(); if m.settings.is_some() { m.settings = None; } else if m.pop != Pop::None || m.menu.is_some() { m.pop = Pop::None; m.menu = None; } else if m.call_open { m.call_open = false; } else if m.seek { m.seek = false; } else if m.edit.is_some() { m.edit = None; } else if m.about && m.dress && m.reply.is_none() { m.dress = false; } else if m.asks { m.asks = false; } else if m.reply.is_some() { m.reply = None; } else { m.about = false; } }
                    return;
                }
                if !(e.modifiers.contains(Modifiers::META) || e.modifiers.contains(Modifiers::CONTROL)) { return; }
                match &e.key { Key::Character(k) if k == "k" => find.request_focus(), Key::Character(k) if k == "f" => model::seek(model), Key::Character(k) if k == "." => cover_all(model, shade), Key::Character(k) if k == "n" => model.write().pop = Pop::Add, Key::Character(k) if k == "," => model.write().settings = Some(Tab::Home), _ => {} }
            })
            .child(Sidebar { model, shade, find })
            .child(rect().width(Size::flex(1.)).height(Size::fill()).padding((8., 8., 8., 0.)).child(
                rect().expanded().background(ROOM).corner_radius(28.).overflow(Overflow::Clip).child(match m.current() {
                    Some(chat) => Room { model, shade, chat }.into_element(),
                    None => rect().expanded().center().spacing(28.).color(QUIET).child(Logo { size: 112., plain: true }).child(txt("Pick a chat to open it", 17., 400, 22., 0.)).into_element(),
                }).maybe_child(m.call.clone().filter(|_| m.call_open).map(|call| Calling { model, call })).maybe_child(m.toast.clone().map(|toast| pop::Note { model, toast, up: if m.open.is_some() { 112. } else { 28. } }))))
            .maybe_child(m.current().filter(|_| m.about && !m.dress).map(|chat| About { model, chat }))
            .maybe_child(m.current().filter(|_| m.about && m.dress).map(|chat| Dress { model, chat }))
            .maybe_child(m.settings.map(|tab| Settings { model, tab }))
            .maybe_child(m.menu.clone().map(|menu| pop::Small { model, menu }))
            .maybe_child((m.pop != Pop::None).then_some(pop::Pops { model }))
    }
}

/// Pulls or lifts the shade in every chat.
fn cover_all(mut model: State_, shade: Shade) {
    let (down, open, ids) = { let m = model.peek(); (!m.all_shaded(), m.open.clone(), m.listed().map(|c| c.id.clone()).collect::<Vec<_>>()) };
    let moves = open.as_ref().is_some_and(|o| ids.contains(o) && model.peek().shaded(o) != down);
    { let mut m = model.write(); for id in ids.iter().filter(|i| !moves || Some(*i) != open.as_ref()) { m.set_flag("shaded", id, down); } }
    if moves { settle(model, shade, down); }
}

/// Moves the open conversation's shade, then remembers where it ended up.
pub fn settle(mut model: State_, shade: Shade, down: bool) {
    let Some(id) = model.peek().open.clone() else { return };
    shade.settle(down, move || {
        let mut m = model.write();
        m.set_flag("shaded", &id, down);
        if let Some(step @ 0..=2) = m.lesson { m.lesson = Some(if down { step.max(1) } else if step > 0 { 3 } else { 0 }); }
    });
}

/* ---------- Left ---------- */

#[derive(PartialEq)]
struct Sidebar { model: State_, shade: Shade, find: AccessibilityId }

impl Component for Sidebar {
    fn render(&self) -> impl IntoElement {
        let (mut model, shade) = (self.model, self.shade);
        let query = use_state(String::new);
        let m = model.read();
        let q = query.read().trim().to_lowercase();
        let all: Vec<Rc<Chat>> = m.listed().cloned().collect();
        let (pins, rows): (Vec<_>, Vec<_>) = if q.is_empty() { all.iter().cloned().partition(|c| m.flag("pinned", &c.id)) } else { (vec![], all.iter().filter(|c| c.title.to_lowercase().contains(&q)).cloned().collect()) };
        let asks = m.asks();
        let lonely = q.is_empty() && all.is_empty() && asks.is_empty();
        let on = |c: &Chat| m.open.as_deref() == Some(&c.id);
        let act = |c: &Chat| { let id = c.id.clone(); EventHandler::new(move |_| model::open(model, &id)) };
        let nobody = rows.is_empty() && (!q.is_empty() || (!lonely && asks.is_empty() && pins.is_empty()));
        let list = bars(ScrollView::new()).child(rect().width(Size::fill()).padding((16., 6., 12., 0.))
            // Four to a line, as many lines as it takes
            .maybe_child((!pins.is_empty()).then(|| rect().width(Size::fill()).padding((2., 20., 16., 20.)).spacing(12.).children(pins.chunks(4).map(|four| {
                let gaps = (four.len()..4).map(|_| rect().width(Size::flex(1.)).into_element());
                rect().width(Size::fill()).horizontal().spacing(12.).content(Content::Flex).children(four.iter().map(|c| Pin { p: c.clone(), on: on(c), act: act(c) }.into_element()).chain(gaps)).into_element()
            }))))
            .child(rect().width(Size::fill()).padding((0., 8.))
                .maybe_child((q.is_empty() && !asks.is_empty()).then(|| Requests { model, count: asks.len(), a: chat_face(&asks[0]), b: chat_face(asks.get(1).unwrap_or(&asks[0])) }))
                .children(rows.iter().map(|c| Row { z: m.zoom(), time: m.time(c.at), p: c.clone(), on: on(c), shaded: m.shaded(&c.id), muted: m.flag("muted", &c.id), act: act(c) }))
                .maybe_child(nobody.then(|| rect().width(Size::fill()).padding((96., 24., 0., 24.)).cross_align(Alignment::Center).child(txt("Nobody by that name", 16., 400, 24., 0.).color(QUIET))))));
        rect().width(Size::px(344.)).height(Size::fill()).overflow(Overflow::Clip).content(Content::Flex)
            .child(rect().width(Size::fill()).height(Size::px(76.)).padding((12., 20., 0., 20.)).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex)
                .child(rect().width(Size::px(44.)).height(Size::px(44.)).on_press(move |_| model.write().settings = Some(Tab::Home)).child(picture(m.my_face(), 44., 15.)).maybe_child((!m.me.saved).then(|| badge(DOT, 16., 3., 8.))))
                .child(rect().width(Size::flex(1.)).child(txt("Chats", 30., 600, 36., -0.035)))
                .child(rect().width(Size::px(44.)).height(Size::px(44.)).corner_radius(22.).background(WHITE).center().on_press(move |_| model.write().pop = Pop::Add).child(icon(icons::PEN, 21., INK))))
            .child(rect().padding((8., 16., 0., 16.)).width(Size::fill()).child(Search { query, find: self.find }))
            .maybe_child(m.offline.then(|| rect().width(Size::fill()).height(Size::px(56.)).padding((12., 12., 0., 12.)).child(
                rect().expanded().padding((0., 4., 0., 16.)).corner_radius(22.).background(0xFF2A2110).color(0xFFFFD98A).horizontal().cross_align(Alignment::Center).spacing(10.).content(Content::Flex)
                    .child(icon(icons::OFF, 18., 0xFFFFD98A)).child(rect().width(Size::flex(1.)).child(txt(if m.trying { "Connecting" } else { "You’re offline" }, 14., 500, 18., 0.)))
                    .child(rect().height(Size::px(44.)).padding((0., 12.)).center().on_press(move |_| model::reconnect(model)).child(txt("Try again", 14., 600, 18., 0.))))))
            .maybe_child(m.call.clone().filter(|_| !m.call_open).map(|call| Card { model, call }))
            .maybe_child(m.news.clone().filter(|n| !n.hid && q.is_empty()).map(|n| rect().width(Size::fill()).height(Size::px(76.)).padding((12., 16., 0., 16.)).child(
                rect().expanded().padding((0., 12., 0., 20.)).corner_radius(32.).background(FIELD).horizontal().cross_align(Alignment::Center).spacing(if n.urgent { 12. } else { 4. }).content(Content::Flex)
                    .child(rect().width(Size::flex(1.)).spacing(1.).child(line(if n.urgent { "Update Shade now" } else { "New version" }, 15., 500, 19., -0.01).width(Size::fill()))
                        .child(line(if n.note.is_empty() { format!("Shade {}", n.version) } else { n.note.clone() }, 13., 400, 17., 0.).width(Size::fill()).color(QUIET)))
                    .maybe_child((!n.urgent).then(|| rect().width(Size::px(44.)).height(Size::px(44.)).center().on_press(move |_| model::hide_news(model)).child(icon(icons::CLOSE, 17., QUIET))))
                    .child(rect().height(Size::px(40.)).padding((0., 16.)).corner_radius(20.).background(WHITE).center().on_press(move |_| model::update()).child(txt("Update", 15., 500, 19., -0.01).color(INK))))))
            .child(rect().width(Size::fill()).height(Size::flex(1.)).overflow(Overflow::Clip).child(if lonely { pop::Lonely { model }.into_element() } else { list.into_element() }))
            .child(Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 18., act: (move |_| cover_all(model, shade)).into(), margin: (4., 12., 14., 12.).into(), height: 48., inner:
                rect().expanded().padding((0., 14.)).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex).color(0xFFD4D4D4)
                    .child(icon(icons::SHADE, 20., 0xFFD4D4D4))
                    .child(rect().width(Size::flex(1.)).child(txt(if m.all_shaded() { "Lift every shade" } else { "Pull every shade" }, 15., 500, 19., -0.01)))
                    .child(txt("⌘ .", 13., 400, 17., -0.01).color(FAINT)).into() })
            .maybe_child(m.asks.then_some(pop::Asks { model, asks }))
    }
}

/// To the newest message, also when it has not been laid out yet.
pub fn to_end(mut scroll: ScrollController) {
    scroll.bounds.set(None);
    scroll.scroll_to(ScrollPosition::End, Direction::Vertical);
}

/// Thin bars that only show while the mouse is moving over the list.
pub fn bars(view: ScrollView) -> ScrollView {
    view.drag_scrolling(false).scrollbar(|c: ScrollBarContext| ScrollBar::new(c).theme(ScrollBarThemePartial::new().background(Color::TRANSPARENT).thumb_background(Color::from(0xFF3F3F3F))
        .hover_thumb_background(Color::from(0xFF3F3F3F)).active_thumb_background(Color::from(0xFF6B6B6B)).thumb_cross_size(6.).expanded_thumb_cross_size(6.).cross_gap(0.).expanded_cross_gap(0.)).into_element())
}

fn badge(color: u32, size: f32, ring: f32, round: f32) -> Rect {
    rect().position(Position::new_absolute().top(-4.).right(-4.)).layer(1).width(Size::px(size)).height(Size::px(size)).corner_radius(round).background(NIGHT).padding(ring).child(rect().expanded().corner_radius(round).background(color))
}

/// A button that changes colour under the mouse.
#[derive(PartialEq)]
pub struct Hover { pub idle: Color, pub over: Color, pub round: f32, pub act: EventHandler<Event<PressEventData>>, pub margin: Gaps, pub height: f32, pub inner: Kept }
#[derive(Clone)]
pub struct Kept(pub Element);
impl PartialEq for Kept { fn eq(&self, _: &Self) -> bool { false } }
impl<T: IntoElement> From<T> for Kept { fn from(e: T) -> Self { Kept(e.into_element()) } }

impl Component for Hover {
    fn render(&self) -> impl IntoElement {
        let mut over = use_state(|| false);
        rect().width(Size::fill()).height(Size::px(self.height)).margin(self.margin).corner_radius(self.round).background(if over() { self.over } else { self.idle })
            .on_pointer_enter(move |_| over.set(true)).on_pointer_leave(move |_| over.set(false)).on_press(self.act.clone()).child(self.inner.0.clone())
    }
}

#[derive(PartialEq)]
struct Search { query: State<String>, find: AccessibilityId }
impl Component for Search {
    fn render(&self) -> impl IntoElement {
        let focus = use_focus(self.find);
        rect().width(Size::fill()).height(Size::px(44.)).corner_radius(22.).background(FIELD).padding((0., 14.)).horizontal().cross_align(Alignment::Center).spacing(10.).content(Content::Flex)
            .font_size(15.).letter_spacing(-0.15)
            .maybe(focus() != Focus::Not, |r| r.border(Border::new().fill(FOCUS).width(2.).alignment(BorderAlignment::Outer)))
            .child(icon(icons::SEARCH, 21., QUIET))
            .child(pen(self.query, "Search").a11y_id(self.find).width(Size::flex(1.)))
            .child(txt("⌘K", 13., 400, 17., 0.).color(FAINT))
    }
}

pub fn pen(text: State<String>, hint: impl Into<std::borrow::Cow<'static, str>>) -> Input {
    let clear = Color::TRANSPARENT;
    Input::new(text).placeholder(hint).background(clear).focus_background(clear).border_fill(clear).focus_border_fill(clear).color(Color::WHITE).placeholder_color(Color::from(QUIET)).padding(Gaps::new_all(0.))
}

#[derive(PartialEq)]
struct Pin { p: Rc<Chat>, on: bool, act: EventHandler<Event<PressEventData>> }
impl Component for Pin {
    fn render_key(&self) -> DiffKey { key(&self.p.id) }
    fn render(&self) -> impl IntoElement {
        let mut face = rect().width(Size::px(66.)).height(Size::px(66.)).corner_radius(23.).child(picture(chat_face(&self.p), 66., 23.));
        if self.on { face = face.shadow((0., 0., 0., 5., WHITE)).shadow((0., 0., 0., 3., NIGHT)); }
        if self.p.unread { face = face.child(badge(DOT, 20., 4., 10.)); }
        rect().width(Size::flex(1.)).cross_align(Alignment::Center).spacing(8.).on_press(self.act.clone()).child(face)
            .child(line(self.p.title.clone(), 14., if self.p.unread { 600 } else { 500 }, 18., -0.01))
    }
}

#[derive(PartialEq)]
struct Requests { model: State_, count: usize, a: Face, b: Face }
impl Component for Requests {
    fn render(&self) -> impl IntoElement {
        let mut model = self.model;
        Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 22., act: (move |_| { let mut m = model.write(); m.asks = true; m.toast = None; }).into(), margin: 0f32.into(), height: 64., inner:
            rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex)
                .child(rect().width(Size::px(52.)).height(Size::px(44.)).child(picture(self.a, 32., 11.))
                    .child(rect().position(Position::new_absolute().right(0.).bottom(0.)).layer(1).width(Size::px(36.)).height(Size::px(36.)).padding(3.).corner_radius(13.).background(NIGHT).child(picture(self.b, 30., 10.))))
                .child(rect().width(Size::flex(1.)).child(txt("Message requests", 16., 500, 20., -0.01)))
                .child(txt(self.count.to_string(), 15., 400, 19., 0.).color(QUIET)).child(icon(icons::NEXT, 20., FAINT)).into() }
    }
}

#[derive(PartialEq)]
struct Row { z: f32, p: Rc<Chat>, time: String, on: bool, shaded: bool, muted: bool, act: EventHandler<Event<PressEventData>> }
impl Component for Row {
    fn render_key(&self) -> DiffKey { key(&self.p.id) }
    fn render(&self) -> impl IntoElement {
        let mut over = use_state(|| false);
        let (p, z) = (&self.p, self.z);
        let last = p.thread.last().map_or("Say hello".into(), |l| {
            let words = says(l).replace('\n', " ");
            if matches!(l.body, crate::engine::Body::Note(_)) { words } else if l.mark == "fail" { format!("Not sent: {words}") } else if l.mine || p.crowd() { format!("{}: {words}", p.author(l)) } else { words }
        });
        let last = if self.shaded { "The shade is down".into() } else { last };
        rect().width(Size::fill()).height(Size::px(68. * z)).padding((0., 12. * z)).corner_radius(20. * z).horizontal().cross_align(Alignment::Center).spacing(12. * z).content(Content::Flex)
            .background(if self.on { Color::from(0xFF1F1F1F) } else if over() { Color::from(0xFF181818) } else { Color::TRANSPARENT })
            .on_pointer_enter(move |_| over.set(true)).on_pointer_leave(move |_| over.set(false)).on_press(self.act.clone())
            .child(picture(chat_face(p), 48. * z, 17. * z))
            .child(rect().width(Size::flex(1.)).spacing(2.)
                .child(rect().width(Size::fill()).horizontal().spacing(12. * z).cross_align(Alignment::Center).content(Content::Flex)
                    .child(line(p.title.clone(), 16. * z, if p.unread { 600 } else { 500 }, 22. * z, -0.01).width(Size::flex(1.)))
                    .maybe_child(self.muted.then(|| icon(icons::MUTED, 15., FAINT)))
                    .child(txt(self.time.clone(), 13. * z, 400, 18. * z, 0.).color(QUIET)))
                .child(rect().width(Size::fill()).horizontal().spacing(12. * z).cross_align(Alignment::Center).content(Content::Flex)
                    .child(line(last, 15. * z, 400, 20. * z, -0.01).width(Size::flex(1.)).color(if p.unread { WHITE } else { QUIET }))
                    .maybe_child(p.unread.then(|| rect().width(Size::px(10.)).height(Size::px(10.)).corner_radius(5.).background(DOT)))))
    }
}

/// Keeps a row's own state with the right chat or message when the order changes.
pub fn key(id: &str) -> DiffKey { use std::hash::{DefaultHasher, Hash, Hasher}; let mut h = DefaultHasher::new(); id.hash(&mut h); DiffKey::U64(h.finish()) }
