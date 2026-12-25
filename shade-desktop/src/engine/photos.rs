//! Photos and voice messages leave the computer encrypted, each with its own key. The key travels only
//! inside the private message (NIP-17, kind 15), so the file host stores scrambled bytes and never
//! learns who sent them.
use super::{now, sha256, vault::{Res, Vault, lock, random, unlock}};
use image::{DynamicImage, ImageDecoder, ImageReader, codecs::jpeg::JpegEncoder, imageops::FilterType};
use nostr_sdk::prelude::*;
use serde_json::{Value, json};
use std::{fs, io::Cursor, path::{Path, PathBuf}, time::Duration};

const LIMIT: u64 = 20_000_000;

pub struct Photos { folder: PathBuf, vault: Vault, web: ureq::Agent }

impl Photos {
    pub fn new(folder: PathBuf, vault: Vault) -> Res<Self> {
        fs::create_dir_all(&folder)?;
        let web = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(8))).timeout_global(Some(Duration::from_secs(90))).user_agent("Shade").build().into();
        Ok(Self { folder, vault, web })
    }
    fn file(&self, name: &str) -> PathBuf { self.folder.join(name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>()) }

    pub fn has(&self, name: &str) -> bool { self.file(name).exists() }
    pub fn load(&self, name: &str) -> Option<Vec<u8>> { self.vault.open(&fs::read(self.file(name)).ok()?).ok() }
    pub fn save(&self, name: &str, data: &[u8]) -> Res<()> { Ok(fs::write(self.file(name), self.vault.seal(data))?) }
    pub fn remove(&self, name: &str) { let _ = fs::remove_file(self.file(name)); }
    pub fn wipe(&self) { for f in fs::read_dir(&self.folder).into_iter().flatten().flatten() { let _ = fs::remove_file(f.path()); } }

    /// Chat backgrounds that no chat uses any more.
    pub fn tidy_walls(&self, settings: &str) {
        for f in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            if f.file_name().to_str().is_some_and(|n| n.starts_with("wall-") && !settings.contains(n)) { let _ = fs::remove_file(f.path()); }
        }
    }
    /// Keeps a photo as a chat background. Returns its name, which ends in the bubbles that suit it.
    pub fn add_wall(&self, file: &Path) -> Res<String> {
        let (soft, set) = crate::wall::from_photo(&open(file)?);
        let mut out = vec![];
        JpegEncoder::new_with_quality(&mut out, 92).encode_image(&soft)?;
        let name = format!("wall-{}-{set}", hex::encode(random::<8>()));
        self.save(&name, &out)?;
        Ok(name)
    }

    /// Encrypts and uploads. Returns what the receiver needs to get it back.
    pub fn upload(&self, data: &[u8], kind: &str, hosts: &[String]) -> Res<Value> {
        let (key, nonce) = (random::<32>(), random::<12>());
        let sealed = lock(&key, &nonce, data);
        let hash = sha256(&sealed);
        let mut problem: Box<dyn std::error::Error + Send + Sync> = "No photo host".into();
        for host in hosts {
            match self.upload_to(host, &sealed, &hash) {
                Ok(url) => return Ok(json!({"url": url, "key": hex::encode(key), "nonce": hex::encode(nonce), "hash": hash, "type": kind})),
                Err(e) => problem = e,
            }
        }
        Err(problem)
    }
    fn upload_to(&self, host: &str, sealed: &[u8], hash: &str) -> Res<String> {
        // Signed with a throwaway key, so the host cannot tie the file to an account
        let pass = EventBuilder::new(Kind::from(24242), "Upload")
            .tags([Tag::custom("t", ["upload"]), Tag::custom("x", [hash]), Tag::custom("expiration", [(now() + 600).to_string()])]).finalize(&Keys::generate())?;
        let mut answer = self.web.put(format!("{host}/upload")).header("Content-Type", "application/octet-stream").header("X-SHA-256", hash)
            .header("Authorization", format!("Nostr {}", base64(pass.as_json().as_bytes()))).send(sealed)?;
        let body: Value = serde_json::from_str(&answer.body_mut().read_to_string()?)?;
        Ok(body["url"].as_str().ok_or("The photo host gave no address")?.into())
    }

    /// `loose` also allows plain http, for the private test host.
    pub fn download(&self, info: &Value, loose: bool) -> Res<Vec<u8>> {
        let url = info["url"].as_str().unwrap_or("");
        if !url.starts_with("https://") && !loose { return Err("Not a safe address".into()); }
        let sealed = self.web.get(url).call()?.body_mut().with_config().limit(LIMIT).read_to_vec()?;
        let hash = info["hash"].as_str().unwrap_or("");
        if !hash.is_empty() && !hash.eq_ignore_ascii_case(&sha256(&sealed)) { return Err("Photo was changed on the way".into()); }
        let part = |k: &str| bytes(info[k].as_str().unwrap_or(""));
        unlock(&part("key")?.try_into().map_err(|_| "Bad key")?, &part("nonce")?.try_into().map_err(|_| "Bad nonce")?, &sealed)
    }
}

/// Bigger ones take too long on a phone's connection.
const GIF_LIMIT: usize = 10_000_000;

/// A file made ready to send: what is in it, and what to say about it. Moving GIFs go as they are, the rest becomes a JPEG.
pub fn ready(file: &Path) -> Res<(Vec<u8>, Value)> {
    let mut head = [0; 4];
    if std::io::Read::read_exact(&mut fs::File::open(file)?, &mut head).is_ok() && head == *b"GIF8" {
        let small = fs::metadata(file)?.len() <= GIF_LIMIT as u64;
        if !small { return Err(TOO_BIG.into()); }
        if let Some((data, w, h)) = clean_gif(&fs::read(file)?) { return Ok((data, json!({"type": "image/gif", "dim": format!("{w}x{h}")}))); }
    }
    Ok((prepare(file)?, json!({})))
}
pub const TOO_BIG: &str = "That GIF is too big to send";

/// Copies a moving GIF without anything that isn't part of the picture, such as comments. None if it stands still or is broken.
pub fn clean_gif(b: &[u8]) -> Option<(Vec<u8>, u16, u16)> {
    let at = |i: usize| b.get(i).map(|v| *v as usize);
    let table = |flags: usize| if flags & 0x80 != 0 { 3 * (2 << (flags & 7)) } else { 0 };
    // The end of a run of small blocks, each with its length in front
    let past = |mut i: usize| -> Option<usize> { while at(i)? != 0 { i += at(i)? + 1; } Some(i + 1) };
    let (w, h) = (at(6)? | at(7)? << 8, at(8)? | at(9)? << 8);
    if !b.starts_with(b"GIF") || !(1..=4096).contains(&w) || !(1..=4096).contains(&h) { return None; }
    let mut i = 13 + table(at(10)?);
    let mut out = b.get(..i)?.to_vec();
    let mut frames = 0;
    while let Some(block) = at(i) && block != 0x3B {
        let start = i;
        if block == 0x2C { i = past(i + 11 + table(at(i + 9)?))?; frames += 1; out.extend(b.get(start..i)?); continue; }
        if block != 0x21 { return None; }
        let kind = at(i + 1)?;
        i = past(i + 2)?;
        // How long a frame stays, and how often to play it again
        let loops = kind == 0xFF && matches!(b.get(start + 2..start + 14)?, b"\x0bNETSCAPE2.0" | b"\x0bANIMEXTS1.0");
        if kind == 0xF9 || loops { out.extend(b.get(start..i)?); }
    }
    out.push(0x3B);
    (frames > 1).then_some((out, w as u16, h as u16))
}

/// Shrinks the photo and drops hidden details such as where it was taken.
pub fn prepare(file: &Path) -> Res<Vec<u8>> {
    let image = open(file)?;
    let image = if image.width().max(image.height()) > 1600 { image.resize(1600, 1600, FilterType::Lanczos3) } else { image };
    let mut out = vec![];
    JpegEncoder::new_with_quality(&mut out, 85).encode_image(&image.to_rgb8())?;
    Ok(out)
}
fn open(file: &Path) -> Res<DynamicImage> {
    // Photos from an iPhone are often HEIC, which macOS itself can read
    decode(&fs::read(file)?).or_else(|e| heic(file).map_err(|_| e))
}
fn decode(data: &[u8]) -> Res<DynamicImage> {
    let mut decoder = ImageReader::new(Cursor::new(data)).with_guessed_format()?.into_decoder()?;
    let turn = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(turn);
    Ok(image)
}
fn heic(file: &Path) -> Res<DynamicImage> {
    let out = std::env::temp_dir().join(format!("shade-{}.jpg", hex::encode(random::<8>())));
    let ok = std::process::Command::new("/usr/bin/sips").args(["-s", "format", "jpeg"]).arg(file).arg("--out").arg(&out).output();
    let data = fs::read(&out);
    let _ = fs::remove_file(&out);
    ok?;
    decode(&data?)
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn base64(data: &[u8]) -> String {
    data.chunks(3).flat_map(|c| {
        let n = c.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - c.len()));
        (0..4).map(move |i| if i <= c.len() { LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' })
    }).collect()
}
/// Keys come as hex from most apps, and as base64 from some.
fn bytes(text: &str) -> Res<Vec<u8>> {
    if let Ok(b) = hex::decode(text) { return Ok(b); }
    let (mut out, mut hold, mut bits) = (vec![], 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let c = match c { b'-' => b'+', b'_' => b'/', c => c };
        hold = hold << 6 | LETTERS.iter().position(|l| *l == c).ok_or("Not base64")? as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; out.push((hold >> bits) as u8); }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gifs_lose_only_what_is_hidden() {
        use image::{AnimationDecoder, Delay, Frame, Rgba, RgbaImage, codecs::gif::{GifDecoder, GifEncoder, Repeat}};
        let make = |n: u8| { let mut out = vec![]; { let mut e = GifEncoder::new(&mut out); e.set_repeat(Repeat::Infinite).unwrap();
            for k in 0..n { e.encode_frame(Frame::from_parts(RgbaImage::from_pixel(12, 7, Rgba([k * 60, 90, 200, 255])), 0, 0, Delay::from_numer_denom_ms(70, 1))).unwrap(); } } out };
        let plain = make(3);
        let end = plain.len() - 1;
        let note = [&[0x21, 0xFE, 6][..], b"secret", &[0]].concat();
        let (got, w, h) = clean_gif(&[&plain[..end], &note, &[0x3B], b"trailing"].concat()).unwrap();
        assert_eq!((w, h, got.windows(6).any(|x| x == b"secret")), (12, 7, false));
        assert_eq!(got, plain);
        assert_eq!(GifDecoder::new(Cursor::new(&got)).unwrap().into_frames().count(), 3);
        assert!(clean_gif(&make(1)).is_none());
        for cut in 0..plain.len() { let _ = clean_gif(&plain[..cut]); }
        assert!(clean_gif(b"GIF89a").is_none() && clean_gif(b"").is_none());
    }
    #[test]
    fn base64_goes_both_ways() {
        for n in 0..40 { let d: Vec<u8> = (0..n).map(|i| (i * 37 + 251) as u8).collect(); if n > 0 { assert_eq!(bytes(&base64(&d)).unwrap(), d); } }
        assert_eq!(base64(b"Shade"), "U2hhZGU=");
    }
}
