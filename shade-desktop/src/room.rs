//! The open conversation.
use crate::{design::*, engine::{Body, Chat, Engine, Hit, Line as Said}, mac::{Recorder, Sound}, model::{self, Menu, State_, chat_face, face_of, says}, pop::{BRIGHT, wide}, shade::*, wall::paper, window::{Hover, bars, key, pen, settle, to_end}};
use freya::{engine::prelude::{AlphaType, SkRect, Paint, PaintCap, PaintStyle, Path}, prelude::*};
use freya_core::elements::image::ImageHandle;
use freya_core::style::render_callback::{RenderCallback, RenderTarget};
use std::{collections::HashMap, rc::Rc, time::Duration};

/// How many of the newest messages are drawn, and how many more each time the top is reached
const FIRST: usize = 60;

#[derive(PartialEq)]
pub struct Room { pub model: State_, pub shade: Shade, pub chat: Rc<Chat> }

impl Component for Room {
    fn render(&self) -> impl IntoElement {
        let (mut model, mut shade, chat) = (self.model, self.shade, self.chat.clone());
        let id = chat.id.clone();
        let mut draft = use_state(String::new);
        // What was typed but not sent, per chat
        let mut drafts = use_state(HashMap::<String, String>::new);
        let mut was = use_state(String::new);
        let mut shown = use_state(|| FIRST);
        let scroll = use_scroll_controller(|| ScrollConfig { default_vertical_position: ScrollPosition::End, ..Default::default() });
        // Whether older messages are waiting, the height last seen, whether the newest message is in view, whether older ones were just asked for, and the height there is to see them in
        let mut more = use_state(|| false);
        let mut place = use_state(|| (0f32, true, false, 0f32));
        use_side_effect(move || {
            let y = scroll.position().y;
            let Some((all, seen)) = *scroll.bounds.read() else { return };
            let (tall, low, older, view) = *place.peek();
            if all.height != tall || seen.height != view {
                place.set((all.height, low, older && all.height == tall, seen.height));
                // Stay with the newest message, or with whatever is being read when older ones come in above
                let mut scroll = scroll;
                if low { scroll.scroll_to(ScrollPosition::End, Direction::Vertical); } else if older { scroll.scroll_to_y((y - (all.height - tall)) as i32); }
                return;
            }
            let low = -y >= all.height - seen.height - 40.;
            let want = !low && !older && y > -300. && *more.peek();
            if want { *shown.write() += FIRST; }
            place.set((tall, low, older || want, view));
        });
        let mut hover = use_state(|| false);
        let mut tall = use_state(|| 0f32);
        // Where a drag on the handle began: mouse, shade, and whether it has really moved
        let mut drag = use_state(|| None::<(f64, f32, bool)>);
        let to_pen = use_a11y();
        // What was being typed before a message was opened for changing, and the message somebody searched for
        let mut kept = use_state(|| None::<String>);
        let mut goal = use_state(|| None::<String>);
        let mut tape = use_state(|| None::<Tape>);
        use_side_effect_with_deps(&id, move |id: &String| {
            let old = was.peek().clone();
            let typed = kept.write().take().unwrap_or_else(|| draft.peek().clone());
            if !old.is_empty() { drafts.write().insert(old, typed); }
            goal.set(None);
            tape.set(None);
            draft.set(drafts.peek().get(id).cloned().unwrap_or_default());
            was.set(id.clone());
            shown.set(FIRST);
            place.set((0., true, false, 0.));
            to_end(scroll);
            to_pen.request_focus();
        });
        let replying = model.read().reply.as_ref().map(|l| l.id.clone());
        use_side_effect_with_deps(&replying, move |r: &Option<String>| if r.is_some() { focus_soon(to_pen); });
        let editing = model.read().edit.as_ref().map(|l| (l.id.clone(), says(l)));
        use_side_effect_with_deps(&editing, move |e: &Option<(String, String)>| match e {
            Some((_, text)) => { if kept.peek().is_none() { let was = draft.peek().clone(); kept.set(Some(was)); } draft.set(text.clone()); focus_soon(to_pen); }
            None => { let was = kept.write().take(); if let Some(was) = was { draft.set(was); } }
        });

        let m = model.read();
        let lesson = m.lesson;
        let dark = m.shaded(&id);
        let crowd = chat.crowd();
        let (wall, look) = (m.wall(&id), m.look(&id));
        let (fill, base, bare) = (wall.bubble(chat_face(&chat)), wall.base(chat_face(&chat)), wall.kind == 0);
        let hush = if bare { QUIET } else { 0xFFD6D6D6 };
        let low_pad = if dark { 34. } else { 16. };
        let face = chat_face(&chat);
        let sub = format!("You, {}", chat.members.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "));
        let mine = m.my_face();
        let ready = !draft.read().trim().is_empty();
        let send = { let id = id.clone(); move || {
            let text = draft.peek().trim().to_string();
            if text.is_empty() { return; }
            let changing = model.peek().edit.clone();
            if let Some(l) = changing { return model::edit(model, &l, &text); }
            draft.set(String::new());
            place.write().1 = true;
            model::send(model, &id, &text);
            to_end(scroll);
        } };
        let cut = &m.prefs["cut"][&id];
        // The number of a message also decides how its dots fall, so it counts from the very first
        let seen: Vec<(usize, &Said)> = chat.thread.iter().enumerate().filter(|(_, l)| cut[&l.id].is_null()).collect();
        let skip = seen.len().saturating_sub(shown());
        // Somebody searched for a message: draw back to it first, then its own line scrolls there
        let far_back = goal.read().as_ref().and_then(|g| seen.iter().position(|(_, l)| l.id == *g)).map(|i| seen.len() - i + 20);
        use_side_effect_with_deps(&far_back, move |need: &Option<usize>| if let Some(need) = *need { place.write().1 = false; if *shown.peek() < need { shown.set(need); } });
        more.set_if_modified(skip > 0);
        let lines: Vec<Line> = seen.iter().enumerate().skip(skip).map(|(i, (n, l))| {
            let same = |other: Option<&(usize, &Said)>| other.is_some_and(|(_, o)| o.mine == l.mine && o.from == l.from && matches!(o.body, Body::Note(_)) == matches!(l.body, Body::Note(_)));
            let author = if l.mine { mine } else { chat.members.iter().find(|p| p.id == l.from).map_or(face, face_of) };
            let quote = chat.thread.iter().find(|o| !l.re.is_empty() && o.id == l.re).map(|o| (chat.author(o), says(o).replace('\n', " ")));
            Line { goal, scroll, fill, base, hush, look, z: m.zoom(), model, msg: (*l).clone(), n: *n, face: author, crowd, dark, shade, first: i == 0 || !same(seen.get(i - 1)), last: !same(seen.get(i + 1)), name: chat.author(l), quote }
        }).collect();
        let day = m.day(seen.get(skip).map_or(chat.at, |l| l.1.at));
        let blank = lines.is_empty();
        let strip = m.edit.as_ref().map(|l| ("Edit message".to_string(), says(l))).or_else(|| m.reply.as_ref().map(|l| (chat.author(l), says(l))));
        let (seek, changing) = (m.seek && !dark, m.edit.is_some());
        let found = chat.clone();
        let (drop_to, call_who) = (id.clone(), id.clone());
        let callable = model::may_call(&m, &chat);
        let pick = { let id = id.clone(); move |_| {
            let id = id.clone();
            spawn_in_window(async move {
                let Some(files) = rfd::AsyncFileDialog::new().add_filter("Photos", &["jpg", "jpeg", "png", "webp", "gif", "heic", "heif"]).pick_files().await else { return };
                model::send_photos(model, &id, &files.iter().map(|f| f.path().to_owned()).collect::<Vec<_>>());
            });
        } };
        let (mut send_key, mut send_tap) = (send.clone(), send);
        let speak = move |_: Event<PressEventData>| {
            spawn(async move {
                if !crate::mac::may_record().await { return model::note(model, "Allow the microphone in System Settings", None); }
                let Some(r) = Recorder::start() else { return model::note(model, "Couldn’t start recording", None) };
                tape.set(Some(Tape { recorder: r, wave: vec![] }));
                loop {
                    timer(Duration::from_millis(80)).await;
                    let long = { let mut t = tape.write(); let Some(t) = t.as_mut() else { return }; let v = t.recorder.level(); t.wave.push(v); t.recorder.secs() >= LONGEST };
                    if long { return model::note(model, "That’s as long as one can be", None); }
                }
            });
        };
        let talked = { let id = id.clone(); move |_: Event<PressEventData>| {
            let Some(t) = tape.write().take() else { return };
            let secs = t.recorder.secs();
            if secs < 0.5 { return model::note(model, "That was too short", None); }
            let wave = shrink(&t.wave);
            match t.recorder.finish() { Some(data) => { place.write().1 = true; model::send_voice(model, &id, &data, secs.round().max(1.) as u32, wave); to_end(scroll); } None => model::note(model, "Couldn’t keep that recording", None) }
        } };
        let talking = tape.read().as_ref().map(|t| (t.recorder.secs() as u32, t.wave.iter().rev().take(60).rev().copied().collect::<Vec<u8>>()));
        rect().expanded().content(Content::Flex)
            .on_global_file_hover(move |_| hover.set_if_modified(lesson.is_none())).on_global_file_hover_cancelled(move |_| hover.set_if_modified(false))
            .on_file_drop(move |e: Event<FileEventData>| { hover.set(false); model::send_photos(model, &drop_to, &e.file_paths); })
            .on_global_pointer_move(move |e: Event<PointerEventData>| {
                let Some((y0, base, on)) = *drag.peek() else { return };
                let dy = (e.global_location().y - y0) as f32;
                if !on && dy.abs() < 5. { return; }
                if !on { drag.set(Some((y0, base, true))); shade.moving.set(true); }
                let far = *shade.far.peek();
                shade.edge.set((base + dy).clamp(0., far));
            })
            .on_global_pointer_up(move |_| {
                if model.peek().lesson == Some(1) && shade.clear.peek().is_some_and(|c| c.1 > 0.9) { model.write().lesson = Some(2); }
                shade.release();
                let Some((_, base, on)) = *drag.peek() else { return };
                drag.set(None);
                let (gone, low) = (*shade.edge.peek() - base, base > *shade.far.peek() / 2.);
                settle(model, shade, if !on { !low } else if gone.abs() > 70. { gone > 0. } else { low });
            })
            .maybe_child((!bare).then(|| rect().position(Position::new_absolute().top(0.).left(0.)).expanded().layer(-1).interactive(false).child(paper(model, wall, face))))
            .maybe_child(seek.then(|| Seek { model, chat: found, goal, base }))
            .maybe_child((!seek).then(|| rect().width(Size::fill()).height(Size::px(72.)).padding((0., 16., 0., 20.)).horizontal().cross_align(Alignment::Center).content(Content::Flex)
                .child(rect().width(Size::flex(1.)).horizontal().cross_align(Alignment::Center).spacing(12.).child(picture(face, 44., 15.))
                    .child(rect().child(line(chat.title.clone(), 17., 600, 22., -0.02)).maybe_child(crowd.then(|| line(sub, 14., 400, 19., -0.01).color(hush)))))
                .maybe_child(callable.then(|| Tool { d: icons::CALL, size: 44., icon: 22., act: (move |_| model::call(model, &call_who)).into() }))
                .maybe_child(lesson.is_none().then(|| Tool { d: icons::SEARCH, size: 44., icon: 21., act: (move |_| model::seek(model)).into() }))
                .maybe_child(lesson.is_none().then(|| Tool { d: icons::DOTS, size: 44., icon: 22., act: (move |_| { let mut m = model.write(); m.about = !m.about; }).into() }))
                .maybe_child(lesson.is_some_and(|s| s < 3).then(|| rect().height(Size::px(44.)).padding((0., 12.)).center().on_press(move |_| model.write().lesson = Some(4)).child(txt("Skip", 16., 500, 20., -0.01).color(0xFFB3B3B3))))))
            .child(rect().width(Size::fill()).height(Size::flex(1.)).overflow(Overflow::Clip)
                .on_sized(move |e: Event<SizedEventData>| {
                    let far = (e.area.height() - 28.).max(0.);
                    shade.top.set_if_modified(e.area.min_y());
                    if *shade.far.peek() != far { shade.far.set(far); if !*shade.moving.peek() && model.peek().open.as_ref().is_some_and(|o| model.peek().shaded(o)) { shade.edge.set(far); } }
                })
                .child(bars(ScrollView::new_controlled(scroll)).child(
                    rect().width(Size::fill()).cross_align(Alignment::Center).padding((32., 6., low_pad, 0.))
                        // A short conversation sits at the bottom
                        .child(rect().height(Size::px((*shade.far.read() + 28. - 32. - low_pad - tall()).max(0.))))
                        .child(rect().width(Size::fill()).max_width(Size::px(800.)).padding((0., 20.)).on_sized(move |e: Event<SizedEventData>| tall.set_if_modified(e.area.height()))
                            .maybe_child((!blank).then(|| rect().width(Size::fill()).cross_align(Alignment::Center).child(txt(day, 13., 400, 18., 0.).color(hush)))).children(lines))))
                .maybe_child(blank.then(|| rect().position(Position::new_absolute().top(0.).left(0.)).width(Size::percent(100.)).height(Size::px((*shade.far.read() - 172.).max(120.))).main_align(Alignment::End).cross_align(Alignment::Center).spacing(16.)
                    .child(picture(face, 96., 32.)).child(txt(if crowd { format!("{} is ready", chat.title) } else { format!("Say hello to {}", chat.title) }, 17., 400, 24., 0.).color(hush))))
                .child(Cord { base, shade, hint: match lesson { Some(0) => 10., Some(2) => -10., _ => 0. }, act: (move |e: Event<PointerEventData>| { shade.stop(); drag.set(Some((e.global_location().y, *shade.edge.peek(), false))); }).into() }))
            .maybe_child(strip.map(|(who, what)| rect().width(Size::fill()).padding((4., 20.)).cross_align(Alignment::Center).child(
                rect().width(Size::fill()).max_width(Size::px(760.)).height(Size::px(52.)).padding((0., 4., 0., 18.)).corner_radius(20.).background(RAISED).horizontal().cross_align(Alignment::Center).spacing(8.).content(Content::Flex)
                    .child(rect().width(Size::flex(1.)).child(line(who, 14., 600, 19., 0.)).child(line(what.replace('\n', " "), 14., 400, 19., 0.).color(0xFFB3B3B3)))
                    .child(Tool { d: icons::CLOSE, size: 44., icon: 17., act: (move |_| { let mut m = model.write(); (m.reply, m.edit) = (None, None); }).into() }))))
            .maybe_child(talking.clone().map(|(secs, wave)| rect().width(Size::fill()).padding((4., 20., 20., 20.)).cross_align(Alignment::Center).child(
                rect().width(Size::fill()).max_width(Size::px(760.)).height(Size::px(52.)).padding(6.).corner_radius(26.).background(RAISED).horizontal().cross_align(Alignment::Center).spacing(10.).content(Content::Flex)
                    .child(Tool { d: icons::BIN, size: 40., icon: 20., act: (move |_| tape.set(None)).into() })
                    .child(rect().width(Size::px(9.)).height(Size::px(9.)).corner_radius(5.).background(0xFFFF6B5E))
                    .child(rect().width(Size::px(42.)).child(txt(format!("{}:{:02}", secs / 60, secs % 60), 16., 500, 20., 0.)))
                    .child(rect().width(Size::flex(1.)).height(Size::px(28.)).horizontal().main_align(Alignment::End).cross_align(Alignment::Center).spacing(3.).overflow(Overflow::Clip)
                        .children(wave.iter().map(|v| rect().width(Size::px(3.)).height(Size::px(3. + *v as f32 * 0.24)).corner_radius(1.5).background(0xFFC4C4C4).into_element())))
                    .child(rect().width(Size::px(40.)).height(Size::px(40.)).corner_radius(20.).center().background(WHITE).on_press(talked).child(icon(icons::UP, 22., INK).stroke(1.8))))))
            .maybe_child(lesson.map(coach_words).map(|(title, text)| rect().width(Size::fill()).height(Size::px(200.)).padding((20., 24., 28., 24.)).cross_align(Alignment::Center).content(Content::Flex)
                .child(txt(title, 24., 600, 30., -0.03)).child(rect().height(Size::px(8.))).child(txt(text, 16., 400, 22., -0.01).color(0xFFA3A3A3)).child(rect().height(Size::flex(1.)))
                .maybe_child((lesson == Some(3)).then(|| rect().width(Size::px(334.)).child(wide("Start chatting", BRIGHT, 52., 16., move |_| model.write().lesson = Some(4)))))))
            .maybe_child((talking.is_none() && lesson.is_none()).then(|| rect().width(Size::fill()).padding((4., 20., 20., 20.)).cross_align(Alignment::Center).child(
                rect().width(Size::fill()).max_width(Size::px(760.)).height(Size::px(52.)).padding(6.).corner_radius(26.).background(RAISED).horizontal().cross_align(Alignment::Center).spacing(6.).content(Content::Flex)
                    .font_size(16.).letter_spacing(-0.16)
                    .child(Tool { d: icons::PLUS, size: 40., icon: 24., act: pick.into() })
                    .child(pen(draft, format!("Message {}", chat.title)).a11y_id(to_pen).width(Size::flex(1.)).on_submit(move |_| send_key()))
                    .child(rect().width(Size::px(40.)).height(Size::px(40.)).corner_radius(20.).center().background(if ready { WHITE } else { 0xFF333333 }).on_press(move |e| if ready { send_tap() } else if !changing { speak(e) })
                        .child(if ready || changing { icon(if changing { icons::TICK } else { icons::UP }, 22., if ready { INK } else { FAINT }).stroke(1.8) } else { icon(icons::MIC, 21., WHITE) })))))
            .maybe_child(hover().then(|| rect().position(Position::new_absolute().top(0.).left(0.)).layer(60).expanded().padding(12.).interactive(false).child(
                rect().expanded().corner_radius(20.).background(Color::from_argb(240, 116, 48, 189)).center().child(txt(format!("Drop to send to {}", chat.title), 28., 600, 34., -0.035)))))
    }
}

/// What the practice chat asks for next.
fn coach_words(step: u8) -> (&'static str, &'static str) {
    match step {
        0 => ("Pull the shade down", "Drag the handle at the top of this chat"),
        1 => ("Hold a message", "Let go and it’s covered again"),
        2 => ("Lift the shade", "Drag the handle back up"),
        _ => ("You’ve got it", "Press ⌘. to pull the shade in every chat at once"),
    }
}

/// The click that asks for this takes the focus away from the box first, so wait until that is over.
fn focus_soon(to: AccessibilityId) { spawn(async move { timer(Duration::from_millis(40)).await; to.request_focus(); }); }

/// A recording under way, and how loud it was so far.
struct Tape { recorder: Recorder, wave: Vec<u8> }
/// In seconds, the same as on the phone.
const LONGEST: f64 = 300.;
/// As many bars as the phone makes, each the loudest moment it stands for.
fn shrink(wave: &[u8]) -> Vec<u8> {
    let n = wave.len();
    (0..28).map(|i| wave.iter().skip(i * n / 28).take(((i + 1) * n / 28 - i * n / 28).max(1)).copied().max().unwrap_or(0)).collect()
}

/// A round button with an icon.
#[derive(PartialEq)]
pub struct Tool { pub d: &'static str, pub size: f32, pub icon: f32, pub act: EventHandler<Event<PressEventData>> }
impl Component for Tool {
    fn render(&self) -> impl IntoElement {
        let mut over = use_state(|| false);
        rect().width(Size::px(self.size)).height(Size::px(self.size)).corner_radius(self.size / 2.).center().background(if over() { Color::from(0xFF333333) } else { Color::TRANSPARENT }).on_press(self.act.clone())
            .on_pointer_enter(move |_| over.set(true)).on_pointer_leave(move |_| over.set(false)).child(icon(self.d, self.icon, if over() { WHITE } else { 0xFFB3B3B3 }))
    }
}

/// The handle at the hem of the shade.
#[derive(PartialEq)]
struct Cord { base: u32, shade: Shade, /// Which way to go, in the practice chat
    hint: f32, act: EventHandler<Event<PointerEventData>> }
impl Component for Cord {
    fn render(&self) -> impl IntoElement {
        let mut over = use_state(|| false);
        let (sway, mut want, shade) = (use_state(|| 0f32), use_state(|| 0f32), self.shade);
        use_side_effect_with_deps(&self.hint, move |way: &f32| {
            let way = *way;
            want.set(way);
            if way != 0. { shade.nudge(sway, way, move || want.try_peek().as_deref() == Some(&way)); }
        });
        let moving = *self.shade.moving.read();
        let hot = over() || moving || self.hint != 0.;
        rect().position(Position::new_absolute().top(*self.shade.edge.read() + if moving { 0. } else { *sway.read() }).left(0.)).layer(40).width(Size::percent(100.)).height(Size::px(28.)).cross_align(Alignment::Center).interactive(true)
            .child(rect().width(Size::px(132.)).height(Size::px(28.)).center().cursor(CursorIcon::Grab).on_pointer_down(self.act.clone())
                .on_pointer_enter(move |_| over.set(true)).on_pointer_leave(move |_| over.set(false))
                .child(rect().width(Size::px(if hot { 52. } else { 36. })).height(Size::px(5.)).corner_radius(3.).background(if hot { WHITE } else { 0xFF6B6B6B }).shadow((0., 0., 0., 4., if self.base == ROOM { ROOM.into() } else { Color::TRANSPARENT }))))
    }
}

/// Looking for words in one conversation.
#[derive(PartialEq)]
struct Seek { model: State_, chat: Rc<Chat>, goal: State<Option<String>>, base: u32 }
impl Component for Seek {
    fn render(&self) -> impl IntoElement {
        let (mut model, mut goal, chat) = (self.model, self.goal, self.chat.clone());
        let (query, to_pen) = (use_state(String::new), use_a11y());
        // The words that were looked for, and what came back
        let mut hits = use_state(|| (String::new(), Vec::<Hit>::new()));
        let words = query.read().trim().to_string();
        let within = chat.clone();
        use_side_effect_with_deps(&words, move |w: &String| { let w = w.clone(); model::search(model, &within, &w.clone(), move |got| if query.peek().trim() == w { hits.set((w, got)); }); });
        let mut pick = move |id: &str| {
            if let Some(e) = &model.peek().engine { e.dig(id); }
            goal.set(Some(id.to_string()));
            model.write().seek = false;
        };
        let mut first = pick;
        let (m, got) = (model.read(), hits.read().clone());
        let around = Platform::get().current_window().root_size;
        let list = got.1.iter().map(|h| {
            let id = h.id.clone();
            Hover { idle: Color::TRANSPARENT, over: 0xFF282828.into(), round: 18., margin: 0f32.into(), height: 68., act: (move |_| pick(&id)).into(), inner:
                rect().expanded().padding((0., 16.)).main_align(Alignment::Center).spacing(2.)
                    .child(rect().width(Size::fill()).horizontal().spacing(12.).content(Content::Flex).child(line(h.who.clone(), 15., 600, 21., -0.01).width(Size::flex(1.))).child(txt(m.time(h.at), 13., 400, 18., 0.).color(QUIET)))
                    .child(line(near(&h.text, &got.0), 15., 400, 21., 0.).color(0xFFC4C4C4)).into() }.into_element()
        }).collect::<Vec<_>>();
        let none = list.is_empty() && !got.0.is_empty() && got.0 == words;
        rect().width(Size::fill()).height(Size::px(72.)).padding((0., 16., 0., 20.)).horizontal().cross_align(Alignment::Center).spacing(8.).content(Content::Flex)
            .child(rect().width(Size::flex(1.)).height(Size::px(44.)).corner_radius(22.).background(RAISED).padding((0., 14.)).horizontal().cross_align(Alignment::Center).spacing(10.).content(Content::Flex).font_size(16.).letter_spacing(-0.16)
                .child(icon(icons::SEARCH, 21., QUIET))
                .child(pen(query, format!("Search {}", chat.title)).a11y_id(to_pen).auto_focus(true).width(Size::flex(1.)).on_submit(move |_| { let id = hits.peek().1.first().map(|h| h.id.clone()); if let Some(id) = id { first(&id); } })))
            .child(Tool { d: icons::CLOSE, size: 44., icon: 18., act: (move |_| model.write().seek = false).into() })
            .maybe_child((none || !list.is_empty()).then(|| rect().position(Position::new_absolute().top(72.).left(0.)).layer(45).width(Size::percent(100.)).height(Size::px(around.read().height - 88.)).background(if self.base == ROOM { ROOM } else { NIGHT }).interactive(true)
                .child(if none { rect().expanded().padding((96., 24.)).cross_align(Alignment::Center).child(txt("Nothing with those words", 16., 400, 24., 0.).color(QUIET)).into_element() }
                    else { bars(ScrollView::new()).child(rect().width(Size::fill()).cross_align(Alignment::Center).padding((4., 12., 20., 12.)).child(rect().width(Size::fill()).max_width(Size::px(760.)).children(list))).into_element() })))
    }
}
/// The part of a long message that has the words in it.
fn near(text: &str, words: &str) -> String {
    let text = text.replace('\n', " ");
    let low = text.to_lowercase();
    let Some(at) = low.find(&words.to_lowercase()).map(|b| low[..b].chars().count()).filter(|at| *at > 40) else { return text };
    let rest: String = text.chars().skip(at - 20).collect();
    format!("…{}", rest.split_once(' ').map_or(rest.as_str(), |(_, r)| r))
}

#[derive(PartialEq)]
struct Line { goal: State<Option<String>>, scroll: ScrollController, fill: u32, base: u32, hush: u32, look: Look, z: f32, model: State_, msg: Said, n: usize, face: Face, crowd: bool, dark: bool, shade: Shade, first: bool, last: bool, name: String, quote: Option<(String, String)> }

impl Component for Line {
    fn render_key(&self) -> DiffKey { key(&self.msg.id) }
    fn render(&self) -> impl IntoElement {
        let mut over = use_state(|| false);
        let mut size = use_state(Size2D::default);
        let mut words = use_state(|| 0f32);
        // Where this line is in the window, for scrolling to it
        let mut spot = use_state(|| None::<f32>);
        let mut found = use_state(|| false);
        let (mut goal, mut scroll, id) = (self.goal, self.scroll, self.msg.id.clone());
        let wanted = goal.read().as_ref() == Some(&id);
        use_side_effect_with_deps(&wanted, move |wanted: &bool| if *wanted {
            spawn_in_window(async move {
                // Older messages may still be taking their places above this one
                for _ in 0..3 {
                    timer(Duration::from_millis(60)).await;
                    if !matches!(goal.try_peek().as_deref(), Some(Some(_))) { return; }
                    let y = spot.try_peek().as_deref().copied().flatten();
                    if let Some(y) = y { let to = scroll.position().y - (y - 320.); scroll.scroll_to_y(to.min(0.) as i32); }
                }
                goal.set(None);
                if found.try_peek().is_none() { return; }
                found.set(true);
                timer(Duration::from_millis(1600)).await;
                if found.try_peek().is_some() { found.set(false); }
            });
        });
        if let Body::Note(what) = &self.msg.body {
            return rect().width(Size::fill()).padding((16., 24., 4., 24.)).cross_align(Alignment::Center).child(txt(what.clone(), 13. * self.z, 400, 18. * self.z, 0.).color(self.hush)).into_element();
        }
        let (mut model, n, shade, dark, l) = (self.model, self.n, self.shade, self.dark, &self.msg);
        let (mine, z) = (l.mine, self.z);
        // Peek and scratch messages stay under their own dots until they are held
        let sealed = !mine && matches!(l.flag.as_str(), "peek" | "scratch");
        let covered = dark || sealed;
        // Words are only drawn when they are meant to be read
        let shut = covered && (sealed || !*shade.moving.read()) && shade.clear.read().is_none_or(|c| c.0 != n);
        let round: CornerRadius = if !self.last { (20. * z).into() } else if mine { (20. * z, 20. * z, 6. * z, 20. * z).into() } else { (20. * z, 20. * z, 20. * z, 6. * z).into() };
        let ink = if shut { Color::TRANSPARENT } else { Color::WHITE };
        let quote = self.quote.as_ref().map(|(who, what)| rect().min_width(Size::px(words() + 12. * z)).margin((0., -6. * z, 7. * z, -6. * z)).padding((7. * z, 10. * z)).corner_radius(13. * z).background(if shut { Color::TRANSPARENT } else { Color::from_argb(33, 255, 255, 255) })
            .child(line(who.clone(), 14. * z, 600, 19. * z, 0.).color(ink)).child(line(what.clone(), 14. * z, 400, 19. * z, 0.).color(ink)));
        let bubble = rect().corner_radius(round);
        let bubble = match &l.body {
            Body::Text(t) => bubble.background(if mine { self.fill } else { RAISED }).padding((9. * z, 14. * z, 10. * z, 14. * z)).maybe_child(quote)
                .child(rect().on_sized(move |e: Event<SizedEventData>| words.set_if_modified(e.area.width())).child(txt(t.clone(), 16. * z, 400, 22. * z, -0.01).color(ink))),
            Body::Note(_) => bubble,
            Body::Photo => bubble.child(rect().opacity(if shut { 0. } else { 1. }).child(match people_photo(&l.id) { Some(f) => Picture { face: f, size: 220. * z, round }.into_element(), None => Photo { size: 220. * z, model, id: l.id.clone(), round }.into_element() })),
            Body::Gif(tall) => bubble.child(rect().opacity(if shut { 0. } else { 1. }).child(Moving { size: (220. * z, *tall as f32 * z), model, id: l.id.clone(), round, still: shut })),
            Body::Voice { secs, wave } => bubble.background(if mine { self.fill } else { RAISED }).padding((8., 14., 8., 8.)).child(rect().opacity(if shut { 0. } else { 1. }).child(Voice { model, id: l.id.clone(), secs: *secs, wave: wave.clone(), fill: if mine { self.fill } else { RAISED } })),
        };
        let menu = { let l = l.clone(); move |x: f64, y: f64| if (!shut || !covered) && model.peek().lesson.is_none() { model.write().menu = Some(Menu { line: l.clone(), x: x as f32, y: y as f32 + 6. }); } };
        let press = { let l = l.clone(); move |_: Event<PointerEventData>| {
            if !covered { return; }
            shade.press(n);
            if sealed { hold(model, shade, n, l.clone()); }
        } };
        let (mut right, mut smile) = (menu.clone(), menu);
        let bubble = rect().corner_radius(round).maybe(found(), |b| b.shadow((0., 0., 0., 2., WHITE))).on_sized(move |e: Event<SizedEventData>| { size.set_if_modified(e.area.size); spot.set_if_modified(Some(e.area.min_y())); }).on_secondary_down(move |e: Event<PressEventData>| { let p = at_mouse(&e); right(p.0, p.1); }).child(bubble)
            .child(Veil { look: self.look, shade, n, inks: self.face.inks(), round, size: size(), sealed }).maybe(covered, |b| b.on_pointer_down(press))
            .maybe_child((!l.mood.is_empty()).then(|| rect().position(Position::new_absolute().left(size().width - 48.).top(size().height - 13.)).layer(8).width(Size::px(40.)).height(Size::px(30.)).padding(3.).corner_radius(15.).background(self.base)
                .child(rect().expanded().corner_radius(12.).background(0xFF2E2E2E).center().child(txt(l.mood.clone(), 14., 400, 24., 0.)))));
        let id = l.id.clone();
        let state = match l.mark.as_str() {
            "wait" => Some(rect().padding((0., 6., 0., 0.)).child(txt("Waiting to send", 13. * z, 400, 18. * z, 0.).color(self.hush))),
            "fail" => Some(rect().height(Size::px(28.)).padding((0., 6., 0., 0.)).main_align(Alignment::Center).on_press(move |_| if let Some(e) = &model.peek().engine { e.retry(&id); }).child(txt("Not sent. Click to try again", 13. * z, 500, 18. * z, 0.).color(0xFFFF9B93))),
            _ => (l.flag == "edited").then(|| rect().padding((0., 6.)).child(txt("Edited", 13. * z, 400, 18. * z, 0.).color(self.hush))),
        };
        let answer = l.clone();
        let handy = over() && !covered && model.peek().lesson.is_none();
        let tools = rect().horizontal().spacing(2.).opacity(if handy { 1. } else { 0. }).interactive(handy)
            .child(Tool { d: icons::SMILE, size: 36., icon: 19., act: (move |e: Event<PressEventData>| { let p = at_mouse(&e); smile(p.0, p.1); }).into() })
            .child(Tool { d: icons::REPLY, size: 36., icon: 19., act: (move |_| { let mut m = model.write(); m.edit = None; m.reply = Some(answer.clone()); }).into() });
        let said = rect().max_width(Size::percent(62.)).spacing(4.).cross_align(if mine { Alignment::End } else { Alignment::Start })
            .maybe_child((self.crowd && !mine && self.first).then(|| rect().padding((0., 0., 0., 14.)).child(txt(self.name.clone(), 13. * z, 400, 18. * z, 0.).color(self.hush))))
            .child(rect().margin((0., 0., if l.mood.is_empty() { 0. } else { 14. }, 0.)).child(bubble)).maybe_child(state);
        let row = rect().width(Size::fill()).margin((if self.first { 12. * z } else { 3. * z }, 0., 0., 0.)).horizontal().spacing(8.).cross_align(Alignment::End).main_align(if mine { Alignment::End } else { Alignment::Start })
            .on_pointer_enter(move |_| over.set(true)).on_pointer_leave(move |_| over.set(false));
        if mine { row.child(tools).child(said).into_element() }
        else { row.maybe_child(self.crowd.then(|| rect().opacity(if self.last { 1. } else { 0. }).child(picture(self.face, 28. * z, 10. * z)))).child(said).child(tools).into_element() }
    }
}

fn at_mouse(e: &Event<PressEventData>) -> (f64, f64) { match e.data() { PressEventData::Mouse(m) => (m.global_location.x, m.global_location.y), _ => (400., 300.) } }
fn people_photo(id: &str) -> Option<Face> { crate::people::face(id) }

/// Once a sealed message has been held long enough to read, letting go uses it up.
fn hold(model: State_, shade: Shade, n: usize, l: Said) {
    spawn_in_window(async move {
        timer(Duration::from_millis(600)).await;
        let held = || shade.clear.peek().is_some_and(|c| c.0 == n);
        if !held() { return; }
        while held() { timer(Duration::from_millis(60)).await; }
        if let Some(e) = &model.peek().engine { if l.flag == "peek" { e.peeked(&l.id); } else { e.scratched(&l.id); } }
    });
}

/// A photo is only unpacked while it is on screen or about to be.
#[derive(PartialEq)]
struct Photo { size: f32, model: State_, id: String, round: CornerRadius }
impl Component for Photo {
    fn render(&self) -> impl IntoElement {
        let (model, id) = (self.model, self.id.clone());
        let mut near = use_state(|| false);
        let mut ready = use_state(|| None::<ImageHandle>);
        use_side_effect(move || {
            if !near() { ready.set(None); return; }
            let id = id.clone();
            model::ask(model, move |e| async move { tokio::task::spawn_blocking(move || unpack(&e, &id)).await.ok().flatten() },
                move |got| if *near.peek() && let Some((side, dots)) = got { ready.set(ImageHandle::from_rgba(side, side, dots.into(), AlphaType::Opaque)); });
        });
        let tall = Platform::get().current_window().root_size;
        rect().width(Size::px(self.size)).height(Size::px(self.size)).corner_radius(self.round).overflow(Overflow::Clip).background(0xFF2E2E2E)
            .on_sized(move |e: Event<SizedEventData>| near.set_if_modified(e.area.max_y() > -600. && e.area.min_y() < tall.peek().height + 600.))
            .maybe_child(ready.read().clone().map(|i| image(i).width(Size::fill()).height(Size::fill())))
    }
}
/// A GIF. Only the frame that shows is in memory, and it stands still when nobody can see it.
#[derive(PartialEq)]
struct Moving { size: (f32, f32), model: State_, id: String, round: CornerRadius, still: bool }
impl Component for Moving {
    fn render(&self) -> impl IntoElement {
        let (model, id, (w, h)) = (self.model, self.id.clone(), self.size);
        let mut near = use_state(|| false);
        let mut frame = use_state(|| None::<ImageHandle>);
        let mut run = use_state(|| 0u32);
        let front = Platform::get().current_window().is_app_focused;
        let mut hold = use_state(|| self.still);
        hold.set_if_modified(self.still);
        let shape = (440, (440. * h / w) as u32);
        use_side_effect_with_deps(&near(), move |near: &bool| {
            let mine = *run.peek() + 1;
            run.set(mine);
            if !*near { return frame.set(None); }
            let Some(e) = model.peek().engine.clone() else { return };
            let (to, mut from) = tokio::sync::mpsc::channel(1);
            let id = id.clone();
            std::thread::spawn(move || play(&e, &id, shape, to));
            spawn(async move {
                while let Some((dots, ms)) = from.recv().await {
                    if *run.peek() != mine { return; }
                    if let Some(i) = ImageHandle::from_rgba(shape.0, shape.1, Vec::into(dots), AlphaType::Premul) { frame.set(Some(i)); }
                    timer(Duration::from_millis(ms)).await;
                    while *run.peek() == mine && (*hold.peek() || !*front.peek()) { timer(Duration::from_millis(200)).await; }
                }
            });
        });
        let tall = Platform::get().current_window().root_size;
        rect().width(Size::px(w)).height(Size::px(h)).corner_radius(self.round).overflow(Overflow::Clip).background(0xFF2E2E2E)
            .on_sized(move |e: Event<SizedEventData>| near.set_if_modified(e.area.max_y() > -200. && e.area.min_y() < tall.peek().height + 200.))
            .maybe_child(frame.read().clone().map(|i| image(i).width(Size::fill()).height(Size::fill())))
    }
}
/// Unpacks one frame after another for as long as somebody takes them, over and over.
fn play(e: &Engine, id: &str, (w, h): (u32, u32), to: tokio::sync::mpsc::Sender<(Vec<u8>, u64)>) {
    use image::{AnimationDecoder, codecs::gif::GifDecoder, imageops::FilterType};
    let Some(data) = e.photos.load(id) else { return };
    loop {
        let Ok(gif) = GifDecoder::new(std::io::Cursor::new(&data[..])) else { return };
        if image::ImageDecoder::dimensions(&gif).0.max(image::ImageDecoder::dimensions(&gif).1) > 4096 { return; }
        let mut any = false;
        for f in gif.into_frames() {
            let Ok(f) = f else { break };
            let (n, d) = f.delay().numer_denom_ms();
            // Browsers slow down frames that claim to take no time, and people make GIFs with that in mind
            let ms = match n / d.max(1) { 0..=10 => 100, ms => ms as u64 };
            let mut dots = image::DynamicImage::from(f.into_buffer()).resize_to_fill(w, h, FilterType::Triangle).into_rgba8().into_raw();
            for p in dots.chunks_exact_mut(4) { let a = p[3] as u16; if a < 255 { for c in &mut p[..3] { *c = (*c as u16 * a / 255) as u8; } } }
            any = true;
            if to.blocking_send((dots, ms)).is_err() { return; }
        }
        if !any { return; }
    }
}
/// The middle square, just large enough for a sharp picture on any screen.
fn unpack(e: &Engine, id: &str) -> Option<(u32, Vec<u8>)> {
    let photo = image::load_from_memory(&e.photos.load(id)?).ok()?;
    let photo = photo.resize_to_fill(440, 440, image::imageops::FilterType::Triangle);
    Some((440, photo.to_rgba8().into_raw()))
}

#[derive(PartialEq)]
struct Voice { model: State_, id: String, secs: u32, wave: Vec<u8>, fill: u32 }
impl Component for Voice {
    fn render(&self) -> impl IntoElement {
        let (model, id) = (self.model, self.id.clone());
        let mut sound = use_state(|| None::<Sound>);
        let mut heard = use_state(|| 0f32);
        let mut on = use_state(|| false);
        use_drop(move || if let Some(s) = &*sound.peek() { s.stop(); });
        let tap = move |_| {
            if *on.peek() { if let Some(s) = &*sound.peek() { s.stop(); } on.set(false); return; }
            if sound.peek().is_none() { let data = model.peek().engine.as_ref().and_then(|e| e.photos.load(&id)); sound.set(data.and_then(|d| Sound::new(&d))); }
            if !sound.peek().as_ref().is_some_and(Sound::play) { model::note(model, "Couldn’t play that", None); return; }
            on.set(true);
            spawn(async move {
                while *on.peek() {
                    timer(Duration::from_millis(50)).await;
                    match sound.peek().as_ref().and_then(Sound::heard) { Some(v) => heard.set(v), None => break }
                }
                if *on.peek() { on.set(false); heard.set(0.); sound.set(None); }
            });
        };
        let path = Path::from_svg(bars_of(&self.wave)).unwrap_or_default();
        let done = heard();
        let left = if done > 0. { (self.secs as f32 * (1. - done)).ceil() as u32 } else { self.secs };
        rect().horizontal().cross_align(Alignment::Center).spacing(10.)
            .child(rect().width(Size::px(36.)).height(Size::px(36.)).corner_radius(18.).background(WHITE).center().on_press(tap).child(Solid { d: if on() { "M7 5H10.5V19H7ZM13.500 5H17V19H13.500Z" } else { icons::PLAY }, color: self.fill }))
            .child(rect().width(Size::px(137.)).height(Size::px(28.)).background(RenderCallback::new(move |c| {
                let RenderTarget::Background { canvas, .. } = &c.target else { return };
                let mut paint = Paint::default();
                paint.set_anti_alias(true).set_style(PaintStyle::Stroke).set_stroke_width(3.).set_stroke_cap(PaintCap::Round).set_color(Color::from_argb(102, 255, 255, 255));
                canvas.draw_path(&path, &paint);
                if done > 0. { canvas.clip_rect(SkRect::from_wh(137. * done, 28.), None, None); paint.set_color(Color::WHITE); canvas.draw_path(&path, &paint); }
            })))
            .child(rect().min_width(Size::px(30.)).child(txt(format!("{}:{:02}", left / 60, left % 60), 14., 400, 20., 0.)))
    }
}

#[derive(PartialEq)]
struct Solid { d: &'static str, color: u32 }
impl Component for Solid {
    fn render(&self) -> impl IntoElement {
        let (path, color) = (Path::from_svg(self.d).expect("icon"), self.color);
        rect().width(Size::px(18.)).height(Size::px(18.)).background(RenderCallback::new(move |c| {
            let RenderTarget::Background { canvas, .. } = &c.target else { return };
            canvas.scale((0.75, 0.75));
            let mut paint = Paint::default();
            paint.set_anti_alias(true).set_color(Color::from(color)).set_style(PaintStyle::StrokeAndFill).set_stroke_width(1.6);
            canvas.draw_path(&path, &paint);
        }))
    }
}

fn bars_of(wave: &[u8]) -> String {
    (0..28).map(|i| {
        let a = i * wave.len() / 28;
        let v = if wave.is_empty() { 20 } else { let b = ((i + 1) * wave.len() / 28).max(a + 1).min(wave.len()); wave[a.min(b - 1)..b].iter().copied().max().unwrap_or(0) };
        let h = 0.1 + v.min(100) as f32 / 100. * 24.;
        format!("M{:.2} {:.1}v{h:.1}", 1.5 + i as f32 * 4.96, 14. - h / 2.)
    }).collect()
}
