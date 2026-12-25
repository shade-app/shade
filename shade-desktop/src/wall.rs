//! What lies behind a conversation: dots in somebody's inks, or one of your own photos.
//! The phone draws the same patterns from the same numbers (ChatList.dc.html, PAPERS).
use crate::{design::*, model::{self, State_}};
use freya::{engine::prelude::{AlphaType, Canvas, ColorType, FilterMode, ImageInfo, Paint, SamplingOptions, SkData, SkImage, SkRect, raster_from_data}, prelude::*};
use freya_core::style::render_callback::{RenderCallback, RenderTarget};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};

pub const KINDS: [&str; 6] = ["Plain", "Drift", "Horizon", "Stars", "Mosaic", "Photo"];
/// Your own bubbles in each set of inks. All dark enough for white words.
pub const BUBBLES: [u32; 8] = [MINE, 0xFFC4213F, 0xFF1746D1, 0xFF0B6B45, 0xFFA81C66, 0xFF0A5C6B, 0xFF5E5E5E, 0xFF8F3A12];
const CELL: f32 = 6.;

#[derive(Clone, PartialEq, Debug)]
pub struct Wall { pub kind: usize, /// Chosen inks. None follows the photo, or the picture of whoever the chat is with
    pub set: Option<usize>, pub photo: String }

impl Wall {
    pub fn read(v: &Value) -> Self {
        let photo = v["photo"].as_str().unwrap_or("").to_string();
        let kind = KINDS.iter().position(|k| v["kind"] == *k).filter(|k| *k != 5 || !photo.is_empty()).unwrap_or(0);
        Self { kind, set: v["set"].as_u64().map(|s| s as usize).filter(|s| *s < 8), photo }
    }
    pub fn save(&self) -> Value { json!({"kind": KINDS[self.kind], "set": self.set, "photo": self.photo}) }
    pub fn bubble(&self, face: Face) -> u32 {
        // The name of a photo ends in the inks that suit it
        let suits = || self.photo.rsplit('-').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(6);
        BUBBLES[self.set.unwrap_or_else(|| match self.kind { 0 => 0, 5 => suits(), _ => face.set }) % 8]
    }
    pub fn inks(&self, face: Face) -> Inks { dimmed(self.set.map_or(face.inks(), |s| SETS[s])) }
    /// What rings around badges and the handle are cut out with.
    pub fn base(&self, face: Face) -> u32 { match self.kind { 0 => ROOM, 5 => NIGHT, _ => self.inks(face)[0] } }
}

fn linear(v: f64) -> f64 { let v = v / 255.; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } }
fn gamma(v: f64) -> u32 { let v = v.clamp(0., 1.); ((if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 }) * 255.).round() as u32 }

/// The same hues, so dark that words stay easy to read on them.
pub fn dimmed(inks: Inks) -> Inks {
    let part = |ink: u32| [16, 8, 0].map(|s| linear((ink >> s & 255) as f64));
    // The palest ink has hardly any colour of its own, so it borrows from the one before
    let from = [part(inks[0]), part(inks[1]), part(inks[2]), { let (a, b) = (part(inks[2]), part(inks[3])); [0, 1, 2].map(|i| a[i] * 0.6 + b[i] * 0.4) }];
    let light = [0.0048, 0.0125, 0.026, 0.05];
    std::array::from_fn(|k| {
        let c = from[k];
        let f = light[k] / (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).max(0.001);
        0xFF000000 | gamma(c[0] * f) << 16 | gamma(c[1] * f) << 8 | gamma(c[2] * f)
    })
}

/// Which of the four inks one dot gets.
pub fn dot(kind: usize, i: i32, j: i32, w: i32, h: i32, face: Face) -> usize {
    let s = face.seed as f64;
    let (long, b) = (w.max(h) as f64, (BAYER[((j % 4) * 4 + i % 4) as usize] + 0.5) / 16.);
    let (ang, f, ph) = (rnd(s) * 6.283, 0.7 + rnd(s + 9.), rnd(s + 5.) * 6.283);
    let (u, v) = (i as f64 / long - w as f64 / long / 2., j as f64 / long - h as f64 / long / 2.);
    let g = match kind {
        // Slow waves across the whole wall
        1 => { let (x, y) = (u * ang.cos() + v * ang.sin(), v * ang.cos() - u * ang.sin()); 0.42 + x * 0.75 + 0.2 * (y * 6.283 * f * 1.5 + ph).sin() + 0.09 * ((x + y) * 11. + ph * 2.).sin() }
        // Night above, light along the ground
        2 => (j as f64 / h as f64 + 0.045 * (u * 6.283 * 1.6 + ph).sin() + 0.02 * (u * 6.283 * 4.3 + ph * 3.).sin() - 0.42) * 1.6,
        // Scattered, and closer together along one band
        3 => {
            let (across, r) = (v * ang.cos().abs().max(0.45) - u * ang.sin() * 0.9 + 0.05 * (u * 9. + ph).sin(), rnd(i as f64 * 12.9 + j as f64 * 78.2 + s));
            let near = (-(across * across) / 0.012).exp();
            return if r > 0.993 - 0.05 * near { 3 } else if r > 0.985 - 0.16 * near { 2 } else if r > 0.975 - 0.34 * near { 1 } else { 0 };
        }
        // Their own picture, so large that every dot is a tile
        _ => {
            let (i, j, long) = (i / 8, j / 8, long / 8.);
            let (u, v) = (i as f64 / long - w as f64 / 16. / long, j as f64 / long - h as f64 / 16. / long);
            let (x, y) = (u * ang.cos() + v * ang.sin(), v * ang.cos() - u * ang.sin());
            return ((0.5 + x * 1.1 + 0.16 * (y * 6.283 * f + ph).sin()) * 3. + (BAYER[((j % 4) * 4 + i % 4) as usize] + 0.5) / 16.).floor().clamp(0., 3.) as usize;
        }
    };
    (g * 3. + b).floor().clamp(0., 3.) as usize
}

/// Dots for a wall of this many cells.
fn paint(wall: &Wall, face: Face, w: i32, h: i32) -> Option<SkImage> {
    let (inks, mut dots) = (wall.inks(face), Vec::with_capacity((w * h * 4) as usize));
    for j in 0..h { for i in 0..w { let ink = inks[dot(wall.kind, i, j, w, h, face)]; dots.extend([(ink >> 16) as u8, (ink >> 8) as u8, ink as u8, 255]); } }
    picture_of(w, h, &dots)
}
fn picture_of(w: i32, h: i32, dots: &[u8]) -> Option<SkImage> {
    raster_from_data(&ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Opaque, None), SkData::new_copy(dots), w as usize * 4)
}
fn cover(canvas: &Canvas, image: &SkImage, w: f32, h: f32) {
    let (iw, ih) = (image.width() as f32, image.height() as f32);
    let k = (w / iw).max(h / ih);
    let mut paint = Paint::default();
    paint.set_dither(true);
    canvas.draw_image_rect_with_sampling_options(image, None, SkRect::from_xywh((w - iw * k) / 2., (h - ih * k) / 2., iw * k, ih * k), SamplingOptions::from(FilterMode::Linear), &paint);
}

/// The wall itself, or a small sample of it. Worked out once for each size, not for every frame.
#[derive(PartialEq)]
pub struct Paper { pub model: State_, pub wall: Wall, pub face: Face, pub round: f32, pub cell: f32 }
pub fn paper(model: State_, wall: Wall, face: Face) -> Paper { Paper { model, wall, face, round: 0., cell: CELL } }

type Kept = Rc<RefCell<Option<((i32, i32, Wall, Face), SkImage)>>>;
impl Component for Paper {
    fn render_key(&self) -> DiffKey { crate::window::key(&format!("wall {} {}", self.wall.kind, self.wall.photo)) }
    fn render(&self) -> impl IntoElement {
        let (wall, face, cell, model) = (self.wall.clone(), self.face, self.cell, self.model);
        let kept: Kept = use_hook(Kept::default);
        let mut photo = use_state(|| None::<(i32, i32, Rc<Vec<u8>>)>);
        let id = wall.photo.clone();
        use_hook(move || if wall.kind == 5 {
            model::ask(model, move |e| async move { tokio::task::spawn_blocking(move || {
                let i = image::load_from_memory(&e.photos.load(&id)?).ok()?.to_rgba8();
                Some((i.width() as i32, i.height() as i32, i.into_raw()))
            }).await.ok().flatten() }, move |got| photo.set(got.map(|(w, h, d)| (w, h, Rc::new(d)))));
        });
        let (wall, photo) = (self.wall.clone(), photo.read().clone());
        rect().expanded().corner_radius(self.round).overflow(Overflow::Clip).background(RenderCallback::new(move |c| {
            let RenderTarget::Background { canvas, .. } = &c.target else { return };
            let (w, h) = (c.size.width, c.size.height);
            canvas.clear(Color::from(NIGHT));
            let (cols, rows) = ((w / cell).ceil().max(1.) as i32, (h / cell).ceil().max(1.) as i32);
            let key = match &photo { Some((w, h, _)) => (*w, *h, wall.clone(), face), None => (cols, rows, wall.clone(), face) };
            let mut kept = kept.borrow_mut();
            if kept.as_ref().is_none_or(|k| k.0 != key) {
                let made = if wall.kind == 5 { photo.as_ref().and_then(|(w, h, d)| picture_of(*w, *h, d)) } else { paint(&wall, face, cols, rows) };
                *kept = made.map(|i| (key, i));
            }
            let Some((_, image)) = &*kept else { return };
            if wall.kind == 5 { return cover(canvas, image, w, h); }
            canvas.draw_image_rect_with_sampling_options(image, None, SkRect::from_wh(cols as f32 * cell, rows as f32 * cell), SamplingOptions::from(FilterMode::Nearest), &Paint::default());
        }))
    }
}

/// Makes a photo into a wall: small, soft, dark enough to read on, and without hidden details such as
/// where it was taken. Also says which bubbles suit it.
pub fn from_photo(photo: &image::DynamicImage) -> (image::RgbImage, usize) {
    let small = photo.resize(540, 540, image::imageops::FilterType::Triangle).to_rgb8();
    let mut soft = image::imageops::blur(&small, 6.);
    let light = |p: &image::Rgb<u8>| 0.2126 * linear(p[0] as f64) + 0.7152 * linear(p[1] as f64) + 0.0722 * linear(p[2] as f64);
    let mut all: Vec<f64> = soft.pixels().map(light).collect();
    all.sort_by(f64::total_cmp);
    let bright = all[(all.len() - 1) * 97 / 100];
    // Every dot votes for the bubbles closest to it, louder the stronger its colour, so grey walls do
    // not drown out a red coat
    let mut votes = [0f64; 8];
    for p in soft.pixels() { let c = p.0.map(f64::from); votes[closest(c)] += (c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])) / 255.; }
    let total: f64 = votes.iter().sum();
    let set = if total < 0.06 * soft.pixels().len() as f64 { 6 } else { (0..8).max_by(|a, b| votes[*a].total_cmp(&votes[*b])).unwrap_or(6) };
    let f = (0.035 / bright.max(0.0001)).min(1.);
    for p in soft.pixels_mut() {
        // Whatever still shines is held at the limit
        let hold = (0.05 / (light(p) * f).max(0.0001)).min(1.);
        p.0 = p.0.map(|v| gamma(linear(v as f64) * f * hold) as u8);
    }
    (soft, set)
}
fn hue(c: [f64; 3]) -> f64 {
    let (most, least) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = most - least;
    if most <= 0. || d <= 0. { return 0.; }
    let h = if most == c[0] { ((c[1] - c[2]) / d).rem_euclid(6.) } else if most == c[1] { (c[2] - c[0]) / d + 2. } else { (c[0] - c[1]) / d + 4. };
    h * 60.
}
fn closest(c: [f64; 3]) -> usize {
    let h = hue(c);
    let far = |k: usize| { let b = BUBBLES[k]; let d = (hue([16, 8, 0].map(|s| (b >> s & 255) as f64)) - h).abs(); d.min(360. - d) };
    [0, 1, 2, 3, 4, 5, 7].into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(6)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn light(c: u32) -> f64 { [16, 8, 0].iter().zip([0.2126, 0.7152, 0.0722]).map(|(s, k)| linear((c >> s & 255) as f64) * k).sum() }
    fn contrast(a: u32, b: u32) -> f64 { let (a, b) = (light(a) + 0.05, light(b) + 0.05); a.max(b) / a.min(b) }
    #[test]
    fn words_stay_readable() {
        for b in BUBBLES { assert!(contrast(b, WHITE) >= 4.5, "{b:x} {}", contrast(b, WHITE)); }
        for s in SETS { for ink in dimmed(s) { assert!(contrast(ink, 0xFFD6D6D6) >= 4.5, "{ink:x} {}", contrast(ink, 0xFFD6D6D6)); } }
        let white = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(80, 60, image::Rgb([255; 3])));
        for p in from_photo(&white).0.pixels() { assert!(contrast(0xFF000000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32, 0xFFD6D6D6) >= 4.5); }
    }
    #[test]
    fn bubbles_suit_the_photo() {
        let of = |c: [u8; 3]| from_photo(&image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(40, 40, image::Rgb(c)))).1;
        assert_eq!([of([40, 90, 220]), of([30, 140, 60]), of([128, 128, 128]), of([220, 120, 40])], [2, 3, 6, 7]);
    }
    /// The phone's drawing is checked against the same numbers.
    #[test]
    fn same_dots_as_the_phone() {
        let sums: Vec<usize> = (1..5).map(|k| (0..60).flat_map(|j| (0..40).map(move |i| (i, j))).map(|(i, j)| dot(k, i, j, 40, 60, Face { seed: 13, set: 7 }) * (1 + (i * 7 + j * 3) as usize % 11)).sum()).collect();
        assert_eq!(sums, [18625, 11386, 2318, 20738]);
        assert_eq!(dimmed(SETS[7]), [0xFF210701, 0xFF331502, 0xFF3D2907, 0xFF4C3D23]);
    }
}
