//! The call screen. Somebody calling is their shade hanging halfway down; answering rolls it up.
use crate::{design::*, engine::calls::{Call, Stage}, model::{self, State_, chat_face}, shade::{dots, glide_here}, window::Hover};
use freya::{engine::prelude::{FilterMode, Paint, SkRect}, prelude::*};
use freya_core::style::render_callback::{RenderCallback, RenderTarget};
use std::time::Duration;

const CELL: f32 = 6.;
/// How deep the ragged edge of the shade is
const SOFT: f32 = 130.;
/// Dots along one side of the ring around the picture
const HALO: i32 = 65;

/// What a call is doing, in words.
pub fn words(c: &Call) -> String {
    match c.stage {
        Stage::Calling => "Calling".into(), Stage::Ringing => "Calling you".into(), Stage::Linking => "Connecting".into(), Stage::Lost => "Reconnecting".into(),
        Stage::On => { let s = c.since.map_or(0, |t| t.elapsed().as_secs()); if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) } }
        Stage::Over => c.why.into(),
    }
}

/// The words, kept up to date by themselves.
#[derive(PartialEq)]
pub struct Status { pub call: Call, pub size: f32, pub line: f32 }
impl Component for Status {
    fn render(&self) -> impl IntoElement {
        let mut beat = use_state(|| 0u32);
        use_hook(move || spawn(async move { loop { timer(Duration::from_millis(250)).await; *beat.write() += 1; } }));
        let _ = beat.read();
        line(words(&self.call), self.size, 400, self.line, 0.).color(QUIET)
    }
}

/// The shade over a whole call, dark at the top and light where it ends. `tall` is the height its colours are spread over.
fn drape(face: Face, line: f32, tall: f32) -> RenderCallback {
    RenderCallback::new(move |c| {
        let RenderTarget::Background { canvas, .. } = &c.target else { return };
        let (w, inks, seed) = (c.size.width, face.inks(), face.seed as f64);
        let (cols, rows) = ((w / CELL).ceil() as i32, (line.min(c.size.height) / CELL).ceil() as i32);
        if cols <= 0 || rows <= 0 { return; }
        let sway = 1.2 + rnd(seed + 5.) * 1.6;
        let image = dots(cols, rows, |i, j| {
            let (y, b) = (j as f32 * CELL, (BAYER[((j % 4) * 4 + i % 4) as usize] + 0.5) / 16.);
            if ((line - y) / SOFT) as f64 <= b * 0.55 + rnd(i as f64 * 13. + j as f64 * 57. + seed) * 0.45 { return None; }
            let v = (y / tall) as f64;
            let ink = ((v - 0.12) * 3.7 + 0.55 * ((i as f64 / cols as f64 - 0.5) * 4.4 + sway).sin() * (0.35 + v)).clamp(0., 3.4) + b - 0.25;
            Some(inks[ink.floor().clamp(0., 3.) as usize])
        });
        if let Some(image) = image { canvas.draw_image_rect_with_sampling_options(&image, None, SkRect::from_wh(cols as f32 * CELL, rows as f32 * CELL), FilterMode::Nearest, &Paint::default()); }
    })
}

/// Pixels around the picture, more of them the louder the voice.
#[derive(PartialEq)]
struct Halo { model: State_, face: Face, stage: Stage }
impl Component for Halo {
    fn render(&self) -> impl IntoElement {
        let (model, inks) = (self.model, self.face.inks());
        let mut level = use_state(|| 0f32);
        let mut stage = use_state(|| self.stage);
        stage.set_if_modified(self.stage);
        use_hook(move || spawn(async move {
            let mut now = 0f32;
            loop {
                let heard = model.peek().engine.as_ref().map_or(0.45, |e| e.loud());
                let to = match *stage.peek() { Stage::On => 0.12 + (heard.powf(0.6) * 1.6).min(1.) * 0.75, Stage::Over => 0., _ => 0.34 };
                now += (to - now) * if to > now { 0.5 } else { 0.18 };
                if (now - *level.peek()).abs() > 0.012 { level.set(now); }
                timer(Duration::from_millis(50)).await;
            }
        }));
        let v = level() as f64;
        rect().width(Size::px(HALO as f32 * CELL)).height(Size::px(HALO as f32 * CELL)).background(RenderCallback::new(move |c| {
            let RenderTarget::Background { canvas, .. } = &c.target else { return };
            let image = dots(HALO, HALO, |i, j| {
                let far = (((i - 32).abs() as f64).powf(3.2) + ((j - 32).abs() as f64).powf(3.2)).powf(1. / 3.2) - 12.6;
                let a = (v * 1.05 - far / (6. + v * 13.)).min(0.5);
                (far >= 0. && a > (BAYER[((j % 4) * 4 + i % 4) as usize] + 0.5) / 16.).then(|| inks[if a > 0.34 { 1 } else { 0 }])
            });
            if let Some(image) = image { canvas.draw_image_rect_with_sampling_options(&image, None, SkRect::from_wh(c.size.width, c.size.height), FilterMode::Nearest, &Paint::default()); }
        }))
    }
}

/// A round button of the call.
#[derive(PartialEq)]
struct Round { d: &'static str, icon: f32, look: (u32, u32, u32), act: EventHandler<Event<PressEventData>> }
impl Component for Round {
    fn render(&self) -> impl IntoElement {
        let mut over = use_state(|| false);
        rect().width(Size::px(68.)).height(Size::px(68.)).corner_radius(34.).center().background(if over() { self.look.1 } else { self.look.0 })
            .on_pointer_enter(move |_| over.set(true)).on_pointer_leave(move |_| over.set(false)).on_press(self.act.clone()).child(icon(self.d, self.icon, self.look.2))
    }
}

/// Covers the conversation while somebody is on the line.
#[derive(PartialEq)]
pub struct Calling { pub model: State_, pub call: Call }
impl Component for Calling {
    fn render(&self) -> impl IntoElement {
        let (model, call) = (self.model, self.call.clone());
        let me = use_a11y();
        let mut size = use_state(|| (0f32, 0f32));
        let mut run = use_state(|| 0u32);
        // How far the shade is pulled over the call, 0 to 1, and how far it hangs while it rings
        let mut edge = use_state(|| 0f32);
        let mut roll = use_state(|| 0f32);
        // Where a pull began, and whether it has really moved
        let mut drag = use_state(|| None::<(f64, f32, bool)>);
        // Whether they were muted already when the shade came down
        let mut before = use_state(|| None::<bool>);
        use_hook(move || spawn(async move { timer(Duration::from_millis(30)).await; me.request_focus(); }));
        let ringing = call.stage == Stage::Ringing;
        let missed = call.stage == Stage::Over && call.why == crate::engine::calls::MISSED;
        use_side_effect_with_deps(&(ringing || missed), move |hang: &bool| {
            let (from, to) = (*roll.peek(), if *hang { 1. } else { 0. });
            if from != to { glide_here(run, from, to, if *hang { 520. } else { 420. }, move |v| roll.set(v), || {}); }
        });
        let m = model.read();
        let chat = m.chat(&call.who);
        let face = chat.as_ref().map_or(Face { seed: 1, set: 0 }, |c| chat_face(c));
        let name = chat.map_or(String::new(), |c| c.title.clone());
        let (w, h) = size();
        let far = (h - 200.).max(1.);
        let (mid, top) = ((h * 0.385).round(), (h * 0.66).round());
        let (e, r) = (edge(), roll());
        let id = call.id.clone();
        let over = call.stage == Stage::Over;
        let live = !ringing && !over;
        let (muted, on_line) = (call.muted, call.stage);
        // Down hides who it is and mutes you. Up puts the microphone back the way it was
        let settle = move |down: bool| {
            let was = before.peek().is_some();
            glide_here(run, *edge.peek(), if down { 1. } else { 0. }, 320., move |v| edge.set(v), || {});
            if down == was { return; }
            if down { before.set(Some(muted)); if !muted { model::mute_call(model, true); } } else { if *before.peek() == Some(false) && muted { model::mute_call(model, false); } before.set(None); }
        };
        let (mut settle_up, mut settle_key) = (settle, settle);
        let abs = || rect().position(Position::new_absolute().top(0.).left(0.));
        let hush = |e: Event<PressEventData>| e.stop_propagation();
        let ask = |text: &'static str, art: Option<&'static str>, (idle, over, ink): (u32, u32, u32), act: EventHandler<Event<PressEventData>>| rect().width(Size::px(172.)).child(Hover { idle: idle.into(), over: over.into(), round: 28., margin: 0f32.into(), height: 56., act, inner:
            rect().expanded().horizontal().center().spacing(10.).maybe_child(art.map(|d| icon(d, 24., ink))).child(txt(text, 17., 500, 22., -0.01).color(ink)).into() });
        let mut page = rect().position(Position::new_absolute().top(0.).left(0.)).layer(100).width(Size::percent(100.)).height(Size::percent(100.)).background(NIGHT).corner_radius(28.).overflow(Overflow::Clip).a11y_id(me).a11y_focusable(true)
            .on_sized(move |e: Event<SizedEventData>| size.set_if_modified((e.area.width(), e.area.height()))).on_press(hush)
            .on_key_down(move |e: Event<KeyboardEventData>| if live && matches!(e.key, Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp)) { settle_key(e.key == Key::Named(NamedKey::ArrowDown)); })
            .on_pointer_down(move |e: Event<PointerEventData>| if live { let y = e.global_location().y; if y < (size.peek().1 - 130.) as f64 { *run.write() += 1; drag.set(Some((y, *edge.peek(), false))); } })
            .on_global_pointer_move(move |e: Event<PointerEventData>| {
                let Some((y0, base, on)) = *drag.peek() else { return };
                let dy = (e.global_location().y - y0) as f32;
                if !on && dy.abs() < 5. { return; }
                if !on { drag.set(Some((y0, base, true))); }
                edge.set((base + dy / far).clamp(0., 1.));
            })
            .on_global_pointer_up(move |_| {
                let Some((_, base, on)) = *drag.peek() else { return };
                drag.set(None);
                if !on { return; }
                let (gone, low) = ((*edge.peek() - base) * far, base > 0.5);
                settle_up(if gone.abs() > 70. { gone > 0. } else { low });
            });
        if h <= 0. { return page; }
        if !ringing {
            let half = HALO as f32 * CELL / 2.;
            page = page.child(abs().position(Position::new_absolute().top(mid - half).left(w / 2. - half)).layer(1).interactive(false).child(Halo { model, face, stage: on_line }))
                .child(abs().position(Position::new_absolute().top(mid - 64.).left(w / 2. - 64.)).layer(2).interactive(false).child(picture(face, 128., 42.)));
        }
        page = page.child(abs().position(Position::new_absolute().top(top).left(24.)).layer(3).interactive(false).width(Size::px(w - 48.)).cross_align(Alignment::Center).spacing(4.)
            .child(line(name, 32., 600, 40., -0.035)).child(Status { call: call.clone(), size: 17., line: 24. }));
        // While it rings the shade ends above the name; pulled down it ends above the buttons
        let (end, tall) = if r > 0. { (r * (top + 2.), top - 38.) } else { (e * (far + SOFT), far) };
        if end > 0. {
            page = page.child(abs().layer(20).interactive(false).width(Size::px(w)).height(Size::px(if r > 0. { top + 2. } else { far })).background(drape(face, end, tall)));
        }
        if e > 0.75 {
            page = page.child(abs().position(Position::new_absolute().top(h - 168.).left(0.)).layer(40).interactive(false).width(Size::px(w)).cross_align(Alignment::Center).opacity(e * 4. - 3.).child(Status { call: call.clone(), size: 17., line: 24. }));
        }
        if live {
            page = page.child(abs().position(Position::new_absolute().top(16. + e * (far - 16.)).left(w / 2. - 60.)).layer(60).width(Size::px(120.)).height(Size::px(28.)).center().child(rect().width(Size::px(36.)).height(Size::px(5.)).corner_radius(3.).background(FAINT)));
        }
        let end_id = id.clone();
        let hang = move |e: Event<PressEventData>| { e.stop_propagation(); model::end_call(model, &end_id) };
        if ringing {
            page.child(abs().position(Position::new_absolute().bottom(44.).left(w / 2. - 178.)).layer(60).width(Size::px(356.)).horizontal().spacing(12.)
                .child(ask("Decline", None, (RAISED, 0xFF333333, WHITE), hang.into()))
                .child(ask("Answer", Some(icons::CALL), (WHITE, 0xFFE8E8E8, INK), (move |e: Event<PressEventData>| { e.stop_propagation(); model::answer_call(model, &id) }).into())))
        } else {
            page.child(abs().position(Position::new_absolute().bottom(40.).left(w / 2. - 82.)).layer(60).width(Size::px(164.)).horizontal().spacing(28.).opacity(if over { 0.4 } else { 1. }).interactive(!over)
                .child(Round { d: if muted { icons::MIC_OFF } else { icons::MIC }, icon: 26., look: if muted { (WHITE, 0xFFE8E8E8, INK) } else { (0xFF1F1F1F, 0xFF2B2B2B, WHITE) }, act: (move |e: Event<PressEventData>| { e.stop_propagation(); before.with_mut(|mut b| if b.is_some() { *b = Some(!muted) }); model::mute_call(model, !muted) }).into() })
                .child(Round { d: icons::CALL_END, icon: 28., look: (0xFFFF6B61, 0xFFFF8279, NIGHT), act: hang.into() }))
        }
    }
}

/// In the chat list, when something else is open during a call. A click goes back to it.
#[derive(PartialEq)]
pub struct Card { pub model: State_, pub call: Call }
impl Component for Card {
    fn render(&self) -> impl IntoElement {
        let (mut model, id) = (self.model, self.call.id.clone());
        let m = model.read();
        let Some(chat) = m.chat(&self.call.who) else { return rect() };
        rect().width(Size::fill()).padding((12., 16., 0., 16.)).child(Hover { idle: FIELD.into(), over: 0xFF262626.into(), round: 32., margin: 0f32.into(), height: 64., act: (move |_| model.write().call_open = true).into(), inner:
            rect().expanded().padding((0., 12.)).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex).child(picture(chat_face(&chat), 40., 14.))
                .child(rect().width(Size::flex(1.)).spacing(1.).child(line(chat.title.clone(), 15., 500, 19., -0.01).width(Size::fill())).child(Status { call: self.call.clone(), size: 13., line: 17. }))
                .child(rect().width(Size::px(40.)).height(Size::px(40.)).corner_radius(20.).background(0xFFFF6B61).center().on_press(move |e: Event<PressEventData>| { e.stop_propagation(); model::end_call(model, &id) }).child(icon(icons::CALL_END, 20., NIGHT))).into() })
    }
}
