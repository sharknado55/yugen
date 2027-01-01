//! Looks for a newer Yugen on GitHub and puts it on the PC when somebody clicks on it. Nothing about the PC is sent: it is one
//! question for a public page. What arrives is only used when it is exactly what GitHub says it should be.

use crate::pills::Told;
use crate::store::{State, Updates};
use crate::ui::act;
use crate::{aside, day, index, install, pretended, send, weather, App, Mail};
use serde_json::Value;
use std::path::PathBuf;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

const HOME: &str = "https://github.com/sharknado55/yugen/releases/";
const FILE: &str = "Yugen-Setup.exe";
const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;
/// After the start or the wake the network needs a moment.
const SETTLES: i64 = 20_000;
/// A program of this kind is never larger.
const MOST: u64 = 200 << 20;

type Version = [u32; 4];

/// Only numbers with dots. Anything else, such as 1.3.0-beta, is not for everybody.
fn version(text: &str) -> Option<Version> {
    let (mut all, mut n) = ([0; 4], 0);
    for part in text.trim().trim_start_matches(['v', 'V']).split('.') {
        if n == 4 || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) { return None }
        all[n] = part.parse().ok()?;
        n += 1;
    }
    (n > 1).then_some(all)
}

fn newer(text: &str) -> bool { version(text).is_some_and(|v| version(env!("CARGO_PKG_VERSION")).is_some_and(|mine| v > mine)) }

/// A version that is out.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub name: String,
    /// What is new in it.
    pub page: String,
    file: Option<Setup>,
}

#[derive(Clone, Debug, PartialEq)]
struct Setup { url: String, size: u64, sum: [u8; 32] }

fn hex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.is_ascii() { return None }
    let mut all = [0; 32];
    for (i, b) in all.iter_mut().enumerate() { *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()? }
    Some(all)
}

/// Reads what GitHub says about the latest version.
fn release(text: &str) -> Option<Release> {
    let all: Value = serde_json::from_str(text).ok()?;
    if all["draft"].as_bool() != Some(false) || all["prerelease"].as_bool() != Some(false) { return None }
    let tag = all["tag_name"].as_str()?;
    version(tag)?;
    let page = all["html_url"].as_str().filter(|p| p.starts_with(HOME) && !p.contains("..")).unwrap_or(HOME);
    let file = all["assets"].as_array().and_then(|a| a.iter().find(|f| f["name"].as_str() == Some(FILE))).and_then(|f| {
        let url = f["browser_download_url"].as_str().filter(|u| *u == format!("{HOME}download/{tag}/{FILE}"))?;
        // Without its fingerprint nobody can tell what it is, so it is not taken.
        let sum = hex(f["digest"].as_str()?.strip_prefix("sha256:")?)?;
        Some(Setup { url: url.into(), size: f["size"].as_u64().filter(|s| (1..=MOST).contains(s))?, sum })
    });
    Some(Release { name: tag.trim_start_matches(['v', 'V']).into(), page: page.into(), file })
}

fn sum(bytes: &[u8]) -> Option<[u8; 32]> {
    let mut found = [0; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut found) }.is_ok().then_some(found)
}

/// Whether what arrived is what was promised.
fn good(bytes: &[u8], f: &Setup) -> bool { bytes.len() as u64 == f.size && sum(bytes) == Some(f.sum) }

/// How far an update is.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Stage { #[default] Ready, Loading(f32), Installing, Failed(String) }

pub enum News { Found(Option<Release>), Stage(Stage) }

#[derive(Default)]
pub struct Fresh {
    /// The newer one, when there is one.
    pub found: Option<Release>,
    pub stage: Stage,
    busy: bool,
    /// How often nobody answered, and when that was last.
    tries: u32,
    tried: i64,
    /// Not before this, and when the clock was looked at last.
    rests: i64,
    seen: i64,
}

/// Whether it is time to ask. [forgot] is whether a newer one was found before this start, of which only the number was kept.
fn due(now: i64, set: &Updates, tries: u32, tried: i64, forgot: bool) -> bool {
    let gap = match set.every { 0 => DAY, 1 => HOUR, _ => return false };
    // A clock that was set back makes everything look like the future.
    let over = |since: i64, long: i64| now < since || now - since >= long;
    if tries > 0 && !over(tried, (60_000i64 << (tries - 1).min(8)).min(gap)) { return false }
    tries > 0 || forgot || over(set.checked, gap)
}

fn ask() -> Option<Release> {
    let text = if pretended().is_empty() { weather::ask("api.github.com", "/repos/sharknado55/yugen/releases/latest", "Yugen", 4 << 20, |_| {}).ok()? } else { std::fs::read(std::env::var_os("SERENITY_UPDATE")?).ok()? };
    release(&String::from_utf8_lossy(&text))
}

/// A file that stands for the download while trying things out.
fn instead() -> Option<PathBuf> { if pretended().is_empty() { None } else { std::env::var_os("SERENITY_SETUP").map(PathBuf::from) } }

/// Only a copy that the setup put there is replaced.
pub fn can() -> bool { if pretended().is_empty() { install::here() } else { instead().is_some() } }

fn place() -> PathBuf { State::folder().join("update") }

/// Fetches the new setup and starts it. It closes this one, takes its place and opens it again.
fn fetch(f: &Setup) -> Result<(), String> {
    let say = |s| send(Mail::Pill(Told::Fresh(News::Stage(s))));
    let mut shown = 0.0;
    let mut came = |n: usize| { let part = n as f32 / f.size as f32; if part - shown >= 0.02 { shown = part; say(Stage::Loading(part)) } };
    let bytes = if let Some(file) = instead() {
        let all = std::fs::read(file).map_err(|_| "The download did not arrive.")?;
        for i in 1..=20 { came(all.len() * i / 20); std::thread::sleep(std::time::Duration::from_millis(60)) }
        all
    } else {
        let path = f.url.strip_prefix("https://github.com").filter(|_| f.url.starts_with(HOME)).ok_or("The download was not found.")?;
        weather::ask("github.com", path, "Yugen", f.size as usize, came).map_err(|_| "The download stopped. Try again.")?
    };
    if !good(&bytes, f) { return Err("The download was damaged.".into()) }
    say(Stage::Installing);
    let to = place().join(FILE);
    std::fs::create_dir_all(place()).and_then(|_| std::fs::write(&to, &bytes)).map_err(|_| "The download could not be saved.")?;
    std::process::Command::new(&to).arg("--update").arg(std::process::id().to_string()).spawn().map_err(|_| "The new version could not be started.")?;
    Ok(())
}

impl App {
    /// Asks again when it is time. Called at least once a minute.
    pub fn fresh_clock(&mut self) {
        let now = day::now();
        let n = &mut self.news.fresh;
        // Right after the start, and after a gap in which the PC slept, it waits until the network is there.
        if n.seen == 0 || now < n.seen || now - n.seen > 90_000 {
            n.rests = now + SETTLES;
            if n.seen == 0 { let _ = (std::fs::remove_file(place().join(FILE)), std::fs::remove_dir(place())); }
            self.after(SETTLES as u64 + 50, act(|_| {}));
        }
        let n = &mut self.news.fresh;
        n.seen = now;
        if now >= n.rests && !n.busy && due(now, &self.st.updates, n.tries, n.tried, n.found.is_none() && newer(&self.st.updates.found)) { self.fresh_ask() }
    }

    pub fn fresh_ask(&mut self) {
        if std::mem::replace(&mut self.news.fresh.busy, true) { return }
        self.panel.stale = true;
        aside(|| send(Mail::Pill(Told::Fresh(News::Found(ask())))));
    }

    pub fn fresh_told(&mut self, news: News) {
        let n = &mut self.news.fresh;
        match news {
            News::Found(found) => {
                n.busy = false;
                match found {
                    None => (n.tries, n.tried) = (n.tries + 1, day::now()),
                    Some(r) => {
                        n.tries = 0;
                        self.st.updates.checked = day::now();
                        let r = Some(r).filter(|r| newer(&r.name));
                        self.st.updates.found = r.as_ref().map_or(String::new(), |r| r.name.clone());
                        // While it is fetched nothing is changed below it.
                        if !matches!(n.stage, Stage::Loading(_) | Stage::Installing) { if n.found != r { n.stage = Stage::Ready } n.found = r }
                    }
                }
            }
            News::Stage(s) => {
                // Should the setup never have begun, it can be tried again.
                if s == Stage::Installing { self.after(60_000, act(|a| if a.news.fresh.stage == Stage::Installing { a.news.fresh.stage = Stage::Ready; a.isle.stale = true })) }
                self.news.fresh.stage = s;
            }
        }
        self.panel.stale = true;
    }

    /// Updates, or shows the page where the new one can be had when this copy was not installed.
    pub fn fresh_go(&mut self) {
        let n = &mut self.news.fresh;
        let Some(r) = n.found.clone() else { return };
        if matches!(n.stage, Stage::Loading(_) | Stage::Installing) { return }
        let Some(f) = r.file.filter(|_| can()) else { return index::open(&r.page) };
        n.stage = Stage::Loading(0.0);
        (self.isle.stale, self.panel.stale) = (true, true);
        aside(move || if let Err(why) = fetch(&f) { send(Mail::Pill(Told::Fresh(News::Stage(Stage::Failed(why))))) });
    }

    /// Not now.
    pub fn fresh_later(&mut self) {
        let Some(r) = &self.news.fresh.found else { return };
        (self.st.updates.later, self.st.updates.until) = (r.name.clone(), day::now() + DAY);
        self.isle.stale = true;
    }

    /// The version that a pill is for.
    pub fn fresh_shown(&self) -> Option<&Release> {
        let (u, n) = (&self.st.updates, &self.news.fresh);
        // Where nobody wants to be told, only what was begun by hand is shown.
        let busy = n.stage != Stage::Ready;
        n.found.as_ref().filter(|r| busy || u.every != 2 && !(u.later == r.name && (day::now()..=day::now() + DAY).contains(&u.until)))
    }

    /// How it stands, for the settings.
    pub fn fresh_says(&self) -> String {
        let n = &self.news.fresh;
        if n.busy { "Looking".into() } else if n.tries > 0 { "GitHub can't be reached".into() } else if self.st.updates.checked == 0 { String::new() } else if n.found.is_some() { "There is a new one".into() } else { "You have the newest".into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_their_numbers() {
        assert!(version("v1.10.0") > version("1.9.9") && version("2.0") > version("1.99.99") && version("1.2.1") == version("v1.2.1.0"));
        for no in ["", "1", "1.3.0-beta", "1..2", "v", "1.2.3.4.5", "latest", "99999999999.1"] { assert_eq!(version(no), None, "{no}") }
        assert!(newer("999.0.0") && !newer("0.9.9") && !newer(env!("CARGO_PKG_VERSION")) && !newer(""));
    }

    fn answer(change: &[(&str, &str)]) -> String {
        let mut text = format!("{{\"tag_name\":\"v9.1.0\",\"draft\":false,\"prerelease\":false,\"html_url\":\"{HOME}tag/v9.1.0\",\"assets\":[{{\"name\":\"other.zip\"}},{{\"name\":\"{FILE}\",\"size\":5,\"digest\":\"sha256:{}\",\"browser_download_url\":\"{HOME}download/v9.1.0/{FILE}\"}}]}}", "ab".repeat(32));
        for (a, b) in change { assert!(text.contains(a), "{a}"); text = text.replace(a, b) }
        text
    }

    #[test]
    fn only_what_is_safe_is_taken() {
        let r = release(&answer(&[])).unwrap();
        assert_eq!((r.name.as_str(), r.file.as_ref().unwrap().size, r.file.unwrap().sum), ("9.1.0", 5, [0xAB; 32]));
        for no in [("\"prerelease\":false", "\"prerelease\":true"), ("\"draft\":false", "\"draft\":true"), ("v9.1.0", "v9.1.0-rc1"), ("\"prerelease\":false,", "")] { assert_eq!(release(&answer(&[no])), None, "{no:?}") }
        for no in [("sha256:", "md5:"), ("\"digest\"", "\"x\""), ("sha256:ab", "sha256:"), ("releases/download", "releases/../../evil/download"), ("https://github.com/sharknado55/yugen/releases/download", "https://evil.com"), ("\"size\":5", "\"size\":0")] { assert_eq!(release(&answer(&[no])).unwrap().file, None, "{no:?}") }
        assert!(release("").is_none() && release("[]").is_none() && release("{\"message\":\"Not Found\"}").is_none());
    }

    #[test]
    fn a_damaged_download_is_refused() {
        let f = Setup { url: String::new(), size: 3, sum: hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap() };
        assert!(good(b"abc", &f) && !good(b"abd", &f) && !good(b"abcd", &f) && !good(b"", &f));
    }

    #[test]
    #[ignore = "asks GitHub"]
    fn github_answers() {
        let text = weather::ask("api.github.com", "/repos/sharknado55/yugen/releases/latest", "Yugen", 4 << 20, |_| {}).unwrap();
        println!("{:?}", release(&String::from_utf8_lossy(&text)));
    }

    #[test]
    fn it_asks_when_it_is_time() {
        let set = |every, checked| Updates { every, checked, ..Default::default() };
        let now = 100 * DAY;
        assert!(due(now, &set(0, 0), 0, 0, false) && due(now, &set(0, now - DAY), 0, 0, false) && !due(now, &set(0, now - DAY + 1), 0, 0, false));
        assert!(due(now, &set(1, now - HOUR), 0, 0, false) && !due(now, &set(1, now - HOUR + 1), 0, 0, false) && !due(now, &set(2, 0), 0, 0, true));
        // The clock was set back.
        assert!(due(now, &set(0, now + 1), 0, 0, false));
        // The breaks grow, and are never longer than what was chosen.
        let waits = |every, tries| (0..).find(|m| due(now + m * 60_000, &set(every, 0), tries, now, false)).unwrap();
        assert_eq!((1..11).map(|t| waits(0, t)).collect::<Vec<_>>(), [1, 2, 4, 8, 16, 32, 64, 128, 256, 256]);
        assert_eq!(waits(1, 9), 60);
        assert!(due(now, &set(0, now - 1), 0, 0, true) && !due(now, &set(0, now - 1), 0, 0, false));
        // Also a start that finds no network takes its breaks.
        assert!(!due(now, &set(0, now - 1), 1, now - 1, true));
    }
}
