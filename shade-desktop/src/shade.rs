//! The shade: a curtain of dots that comes down over a conversation.
use crate::design::{BAYER, Inks, rnd};
use freya::{engine::prelude::{AlphaType, Canvas, ColorType, FilterMode, ImageInfo, Paint, SamplingOptions, SkData, SkRect, raster_from_data}, prelude::*};
use freya_core::style::render_callback::{RenderCallback, RenderTarget};
use std::time::{Duration, Instant};

/// What the shade is made of. The same four as on the phone (ChatList.dc.html, LOOKS).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look { Dither, Blinds, Frost, Rain }
impl Look {
    pub const ALL: [Look; 4] = [Look::Dither, Look::Blinds, Look::Frost, Look::Rain];
    pub fn name(self) -> &'static str { match self { Look::Dither => "Dither", Look::Blinds => "Blinds", Look::Frost => "Frost", Look::Rain => "Rain" } }
    pub fn named(name: &str) -> Self { Self::ALL.into_iter().find(|l| l.name() == name).unwrap_or(Look::Dither) }
    fn cell(self) -> f32 { match self { Look::Dither => 6., Look::Blinds => 3., Look::Frost => 11., Look::Rain => 4. } }
    /// Whether one dot is covered at this thickness: its ink, and how solid it is.
    fn dot(self, (i, j): (i32, i32), n: f64, a: f64, b: f64, swirl: impl Fn(i32, i32) -> f64) -> Option<(f64, f64)> {
        let (x, y) = (i as f64, j as f64);
        match self {
            Look::Dither => (a > b * 0.55 + rnd(x * 13. + y * 57. + n) * 0.45).then(|| (swirl(i, j) + b, 1.)),
            // Slats that turn shut one by one
            Look::Blinds => { let q = j % 5; (a > q as f64 * 0.18 + 0.05).then(|| (if q == 4 { 0. } else { swirl(i, j - q) + b * 0.8 + if q == 0 { 0.9 } else { 0. } }, 1.)) }
            // Clouds up like breath on glass
            Look::Frost => { let k = (a * 1.5 - rnd(x * 5. + y * 31. + n) * 0.5).clamp(0., 1.); (k > 0.).then(|| (swirl(i, j) + 0.5 + rnd(x * 3. + y * 17. + n) * 0.6, k)) }
            // Streaks that fall at their own pace
            Look::Rain => { let r = rnd(x * 7.3 + n); (a > r * 0.8 + 0.02).then(|| (((y / (9. + r * 12.) + r * 7.) % 1.) * 3.2 + b * 0.8, 1.)) }
        }
    }
}

/// How deep the ragged edge of the shade is.
const BAND: f32 = 130.;

#[derive(Clone, Copy, PartialEq)]
pub struct Shade {
    /// How far down the handle hangs, and how far it can go
    pub edge: State<f32>,
    pub far: State<f32>,
    /// Where the conversation starts in the window
    pub top: State<f32>,
    pub moving: State<bool>,
    /// The message being read under the shade, and how clear it is
    pub clear: State<Option<(usize, f32)>>,
    slide: State<u32>,
    look: State<u32>,
}

pub fn use_shade() -> Shade {
    Shade { edge: use_state(|| 0.), far: use_state(|| 0.), top: use_state(|| 0.), moving: use_state(|| false), clear: use_state(|| None), slide: use_state(|| 0), look: use_state(|| 0) }
}

/// Moves a number over time, easing out. A newer run on the same counter stops this one.
fn glide(run: State<u32>, from: f32, to: f32, ms: f32, each: impl FnMut(f32) + 'static, done: impl FnOnce() + 'static) { spawn_in_window(slide(run, from, to, ms, each, done)); }
/// The same, but it ends with the part of the window that started it.
pub(crate) fn glide_here(run: State<u32>, from: f32, to: f32, ms: f32, each: impl FnMut(f32) + 'static, done: impl FnOnce() + 'static) { spawn(slide(run, from, to, ms, each, done)); }
fn slide(mut run: State<u32>, from: f32, to: f32, ms: f32, mut each: impl FnMut(f32) + 'static, done: impl FnOnce() + 'static) -> impl Future<Output = ()> + 'static {
    let mine = *run.peek() + 1;
    run.set(mine);
    let (ticker, platform) = (RenderingTicker::get(), Platform::get().current_window());
    async move {
        platform.request_redraw();
        let mut start = None;
        loop {
            ticker.tick().await;
            if *run.peek() != mine { return; }
            let k = (start.get_or_insert_with(Instant::now).elapsed().as_secs_f32() * 1000. / ms).min(1.);
            each(from + (to - from) * (1. - (1. - k).powi(3)));
            if k >= 1. { break; }
            platform.request_redraw();
        }
        done();
    }
}

impl Shade {
    /// Lets the shade fall or rise the rest of the way.
    pub fn settle(mut self, down: bool, done: impl FnOnce() + 'static) {
        self.moving.set(true);
        let (from, to) = (*self.edge.peek(), if down { *self.far.peek() } else { 0. });
        glide(self.slide, from, to, 420., move |v| self.edge.set(v), move || { self.moving.set(false); done(); });
    }
    /// Rocks the handle to show which way it goes, until it is taken or `on` says no.
    pub fn nudge(self, mut by: State<f32>, way: f32, on: impl Fn() -> bool + 'static) {
        let (ticker, platform) = (RenderingTicker::get(), Platform::get().current_window());
        spawn_in_window(async move {
            platform.request_redraw();
            let start = Instant::now();
            while on() {
                ticker.tick().await;
                if by.try_peek().is_none() { return; }
                by.set(way * (0.5 - 0.5 * (start.elapsed().as_secs_f32() / 1.5 * std::f32::consts::TAU).cos()));
                platform.request_redraw();
            }
            if by.try_peek().is_some() { by.set(0.); }
        });
    }
    pub fn stop(mut self) { let n = *self.slide.peek() + 1; self.slide.set(n); }
    /// Straight to where it belongs, when another conversation opens.
    pub fn place(mut self, down: bool) {
        self.stop();
        self.moving.set(false);
        self.clear.set(None);
        let to = if down { *self.far.peek() } else { 0. };
        self.edge.set(to);
    }
    /// A short wait first, so a click or a scroll does not flash the message.
    pub fn press(mut self, n: usize) {
        let mine = *self.look.peek() + 1;
        self.look.set(mine);
        spawn_in_window(async move {
            timer(Duration::from_millis(80)).await;
            if *self.look.peek() != mine { return; }
            let from = self.clear.peek().filter(|c| c.0 == n).map_or(0., |c| c.1);
            glide(self.look, from, 1., 200., move |v| self.clear.set(Some((n, v))), || {});
        });
    }
    pub fn release(mut self) {
        let now = *self.clear.peek();
        match now {
            Some((n, v)) => glide(self.look, v, 0., 200., move |v| self.clear.set(Some((n, v))), move || self.clear.set(None)),
            None => { let n = *self.look.peek() + 1; self.look.set(n); }
        }
    }
}

/// The dots over one message, in the inks of whoever wrote it.
#[derive(PartialEq)]
pub struct Veil { pub look: Look, pub shade: Shade, pub n: usize, pub inks: Inks, pub round: CornerRadius, pub size: Size2D,
    /// Covered whatever the shade is doing, until it is held
    pub sealed: bool }

impl Component for Veil {
    fn render(&self) -> impl IntoElement {
        let (n, inks, look) = (self.n, self.inks, self.look);
        let (edge, far, room) = if self.sealed { (1., 1., 0.) } else { (*self.shade.edge.read(), *self.shade.far.read(), *self.shade.top.read()) };
        let clear = self.shade.clear.read().filter(|c| c.0 == n).map_or(0., |c| c.1);
        let base = rect().position(Position::new_absolute().top(0.).left(0.)).width(Size::px(self.size.width)).height(Size::px(self.size.height)).corner_radius(self.round).layer(4).interactive(false);
        if edge <= 0. || far <= 0. { return base; }
        base.background(RenderCallback::new(move |c| {
            let (size, top) = (c.size, c.origin.y - room);
            let RenderTarget::Background { canvas, .. } = &c.target else { return };
            weave(canvas, look, size.width, size.height, top, n, inks, edge, far, clear);
        }))
    }
}

#[allow(clippy::too_many_arguments)]
fn weave(canvas: &Canvas, look: Look, width: f32, height: f32, top: f32, n: usize, inks: Inks, edge: f32, far: f32, clear: f32) {
    let (cols, rows) = ((width / look.cell()).round().max(1.) as i32, (height / look.cell()).round().max(1.) as i32);
    let (down, front) = (edge >= far - 0.5, edge / far * (far + 28. + BAND));
    if !down && front <= top { return; }
    let s = n as f64;
    let (ang, f, ph, big) = (rnd(s + 3.) * 6.283, 0.7 + rnd(s + 9.), rnd(s + 5.) * 6.283, cols.max(rows) as f64);
    let (sin, cos) = ang.sin_cos();
    let mut dots = vec![0u8; (cols * rows * 4) as usize];
    for j in 0..rows {
        let cover = if down { 1. } else { (front - top - j as f32 * height / rows as f32) / BAND }.min(1. - clear);
        if cover <= 0. { continue; }
        for i in 0..cols {
            let dot = (BAYER[((j % 4) * 4 + i % 4) as usize] + 0.5) / 16.;
            // The same slow swirl of the sender's colours runs under every look
            let swirl = |i: i32, j: i32| {
                let (u, w) = (i as f64 / big - cols as f64 / big / 2., (j as f64 / big - rows as f64 / big / 2.) * 2.);
                let (a, b) = (u * cos + w * sin, w * cos - u * sin);
                (0.5 + a * 1.1 + 0.16 * (b * 6.283 * f + ph).sin()) * 3.
            };
            let Some((ink, solid)) = look.dot((i, j), s, cover as f64, dot, swirl) else { continue };
            let ink = inks[ink.floor().clamp(0., 3.) as usize];
            let at = ((j * cols + i) * 4) as usize;
            dots[at..at + 4].copy_from_slice(&[(ink >> 16) as u8, (ink >> 8) as u8, ink as u8, 255].map(|v| (v as f64 * solid) as u8));
        }
    }
    let info = ImageInfo::new((cols, rows), ColorType::RGBA8888, AlphaType::Premul, None);
    if let Some(image) = raster_from_data(&info, SkData::new_copy(&dots), cols as usize * 4) {
        canvas.draw_image_rect_with_sampling_options(&image, None, SkRect::from_wh(width, height), SamplingOptions::from(if look == Look::Frost { FilterMode::Linear } else { FilterMode::Nearest }), &Paint::default());
    }
}

/// A picture of one pixel for each dot. None leaves a dot see-through.
pub(crate) fn dots(cols: i32, rows: i32, ink: impl Fn(i32, i32) -> Option<u32>) -> Option<freya::engine::prelude::SkImage> {
    let mut dots = vec![0u8; (cols * rows * 4) as usize];
    for j in 0..rows { for i in 0..cols { if let Some(c) = ink(i, j) { let at = ((j * cols + i) * 4) as usize; dots[at..at + 4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]); } } }
    raster_from_data(&ImageInfo::new((cols, rows), ColorType::RGBA8888, AlphaType::Premul, None), SkData::new_copy(&dots), cols as usize * 4)
}

/// A small sample of one look.
#[derive(PartialEq)]
pub struct Swatch { pub look: Look, pub inks: Inks }
impl Component for Swatch {
    fn render(&self) -> impl IntoElement {
        let (look, inks) = (self.look, self.inks);
        rect().expanded().background(RenderCallback::new(move |c| {
            let size = c.size;
            let RenderTarget::Background { canvas, .. } = &c.target else { return };
            weave(canvas, look, size.width, size.height, 0., 8, inks, 1., 1., 0.);
        }))
    }
}
