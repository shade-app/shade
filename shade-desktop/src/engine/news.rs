//! New versions of Shade. The notice comes over Nostr, signed with a key that is only used for this.
use super::{DAY, Engine, Update, now};
use nostr_sdk::prelude::Event;
use serde_json::Value;
use std::sync::atomic::Ordering::SeqCst;

/// Whoever holds the secret half can tell everybody about a new version. The app only ever opens Shade's own page.
pub const KEY: &str = "3ce976279d1283d96833711416f9b25b7b23cb574ffb9ebd5a20e1c054beb357";
pub const PAGE: &str = "https://github.com/shade-app/shade/releases/latest";
const KIND: u16 = 30078;
const NAME: &str = "shade/releases";

#[derive(Clone, Debug, PartialEq)]
pub struct News { pub version: String, pub note: String, pub urgent: bool, /// Put aside with "Not now"
    pub hid: bool }

/// Whether version a comes after version b. Anything that is not a version never does.
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Option<Vec<u32>> {
        let p: Vec<u32> = v.split('.').map(|n| if n.len() <= 5 && n.bytes().all(|c| c.is_ascii_digit()) { n.parse().ok() } else { None }).collect::<Option<_>>()?;
        (2..=4).contains(&p.len()).then_some(p)
    };
    let (Some(mut x), Some(mut y)) = (parts(a), parts(b)) else { return false };
    x.resize(4, 0); y.resize(4, 0);
    x > y
}

fn ours(e: &Event, key: &str) -> bool {
    e.pubkey.to_hex() == key && e.kind.as_u16() == KIND && e.content.len() < 10_000 && e.verify().is_ok()
        && e.tags.iter().any(|t| { let t = t.as_slice(); t.len() > 1 && t[0] == "d" && t[1] == NAME })
}

impl Engine {
    /// Asks every few hours, or sooner after a try that found nothing.
    pub(super) fn seek_news(&self) {
        if !self.online() || now() < self.news_due.load(SeqCst) { return; }
        self.news_due.store(now() + 1800, SeqCst);
        self.go(|e| async move {
            let key = e.setup.news.clone();
            let mut relays = e.setup.lookup.clone();
            for r in &e.setup.inbox { if !relays.contains(r) { relays.push(r.clone()); } }
            let found = e.fetch(std::slice::from_ref(&key), &[KIND], &relays).await;
            let Some(best) = found.iter().filter(|n| ours(n, &key)).max_by_key(|n| n.created_at) else { return };
            e.news_due.store(now() + DAY / 4, SeqCst);
            let at = best.created_at.as_secs() as i64;
            if at <= e.store.get("news:at").and_then(|a| a.parse().ok()).unwrap_or(0) { return; } // A relay may still have an older one
            e.store.set("news", &best.content);
            e.store.set("news:at", &at.to_string());
            let new = e.news();
            let tell = new.as_ref().filter(|n| n.urgent && e.store.get("news:told").as_ref() != Some(&n.version)).cloned();
            e.tell(Update::News(new));
            if let Some(n) = tell {
                e.store.set("news:told", &n.version);
                e.tell(Update::Alert { room: String::new(), title: "Update Shade".into(), text: n.note });
            }
        });
    }
    /// The version to update to, if there is one.
    pub fn news(&self) -> Option<News> {
        let all: Value = serde_json::from_str(&self.store.get("news")?).ok()?;
        let n = &all["mac"];
        let version = n["version"].as_str().filter(|v| newer(v, env!("CARGO_PKG_VERSION")))?.to_string();
        let urgent = n["urgent"] == true;
        Some(News { note: n["note"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(80).collect(), hid: !urgent && self.store.get("news:hid").as_ref() == Some(&version), urgent, version })
    }
    pub fn hide_news(&self) { if let Some(n) = self.news() { self.store.set("news:hid", &n.version); } }
}

#[cfg(test)]
mod tests {
    use super::newer;
    #[test]
    fn knows_newer_versions() {
        for (a, b) in [("0.4.0", "0.3.9"), ("1.0", "0.9.9"), ("2.10.0", "2.9.0"), ("2.4.0.1", "2.4.0")] { assert!(newer(a, b) && !newer(b, a), "{a} {b}"); }
        for (a, b) in [("2.4.0", "2.4.0"), ("2.4", "2.4.0"), ("", "1.0"), ("9", "1.0"), ("9.x", "1.0"), ("-9.0", "1.0"), ("9.0.0-beta", "1.0"), ("999999.0", "1.0"), ("+9.0", "1.0")] { assert!(!newer(a, b), "{a} {b}"); }
    }
}
