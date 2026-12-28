//! The words of a song, line by line in time with it. They come from a service on the internet that is told the name of the song,
//! so nothing is asked until the user wants it.

use crate::weather::{encode, get};
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::media::{self, Ask, Song};
use crate::motion::Spring;
use crate::panel::Page;
use crate::store::{Kind, Part, Widget};
use crate::ui::{act, Ui};
use crate::{aside, send, signs, App, Mail};
use serde::Deserialize;

/// Who is asked. The first stands for all of them, one after the other.
pub const NAMES: [&str; 3] = ["Any", "LRCLIB", "NetEase"];

/// When each line begins, in milliseconds, and what it says. An empty one is a pause.
pub type Lines = Vec<(i64, String)>;

#[derive(Default)]
pub struct Lyrics {
    /// The song and the service that was asked last.
    key: (String, String, u8),
    pub lines: Lines,
    /// The line that was shown last.
    now: Option<usize>,
    /// Nobody answered yet.
    pub asks: bool,
    kept: Vec<((String, String, u8), Lines)>,
}

impl Lyrics {
    /// The line that is sung now, unless it has not begun.
    pub fn line(&self, at: i64) -> Option<usize> { self.lines.partition_point(|l| l.0 <= at).checked_sub(1) }
}

/// Where the words stand in one place that shows them, and how far they have come into it.
pub struct Stand { pub line: Spring, pub how: Spring }

impl Stand {
    pub fn new() -> Stand { Stand { line: Spring::new(0.0, (0.9, 120.0)), how: Spring::new(0.0, (0.88, 190.0)) } }

    /// Sends them to the line that is sung now. Without anything to see they go there at once. Gives back whether there are words.
    pub fn follow(&mut self, lyrics: &Lyrics, song: Option<&Song>, seen: bool) -> bool {
        let there = song.is_some() && !lyrics.lines.is_empty();
        let row = song.and_then(|s| lyrics.line(s.at() + EARLY)).map_or(-0.6, |n| n as f32);
        if there && self.line.goal != row { if !seen || self.how.goal == 0.0 || (self.line.goal - row).abs() > 4.0 { self.line.jump(row) } else { self.line.goal = row } }
        self.how.goal = there as i32 as f32;
        if !seen { self.how.jump(self.how.goal) }
        there
    }

    pub fn step(&mut self, seconds: f32) -> bool { self.line.step(seconds) | self.how.step(seconds) }
}

/// The words of the song in a place. The line of the moment stands in the middle, the others get fainter away from it.
pub fn sheet(ui: &mut Ui, area: Rect, lyrics: &Lyrics, at: f32, size: f32, side: Side, seeks: bool) {
    let mid = area.middle().1;
    let style = Style(size, 700.0, -0.012, 1.24);
    let (x, w, rest) = (area.x, area.w, size * 1.24);
    let gap = size * 0.62;
    let last = lyrics.lines.len() as i32 - 1;
    let tall = |n: i32| gap + if n < 0 || n > last { rest } else { let t = &lyrics.lines[n as usize].1; if t.is_empty() { rest } else { ui.p.gpu.measure(t, style, w, 3).1 } };
    // Lines differ in height, so the way from one middle to the next does too.
    let near = at.floor() as i32;
    let part = at - near as f32;
    let step = |n: i32| (tall(n) + tall(n + 1)) / 2.0;
    let reach = (area.h / 2.0 / (rest + gap)).ceil() as i32 + 1;
    let mut spots = vec![(near, mid - part * step(near))];
    for n in near + 1..=near + reach { let y = spots.last().unwrap().1 + step(n - 1); spots.push((n, y)) }
    let mut y = spots[0].1;
    for n in (near - reach + 1..near).rev() { y -= step(n); spots.push((n, y)) }
    let highs: Vec<f32> = spots.iter().map(|s| tall(s.0) - gap).collect();
    for ((n, y), high) in spots.into_iter().zip(highs) {
        let much = (1.0 - (n as f32 - at).abs()).clamp(0.0, 1.0);
        // It is gone before its farther edge comes to that of the place, so no line is ever cut off.
        let off = (y - mid).abs();
        let left = ((area.h / 2.0 + 2.0 - off - high / 2.0) / (rest * 0.9)).clamp(0.0, 1.0);
        let light = ((1.0 - off / (area.h / 2.0)).clamp(0.0, 1.0) * left).max(much);
        if n < 0 || n > last || light < 0.02 { continue }
        let (time, text) = &lyrics.lines[n as usize];
        let place = rect(x, y - high / 2.0, w, high);
        let c = white(light * (0.5 + 0.5 * much));
        let time = *time;
        // It grows from where its words begin.
        let from = if side == Side::Middle { place } else { rect(x, place.y, 0.0, high) };
        let note = size * 1.05;
        let draw = |p: &mut Painter| p.zoomed(from, 0.9 + 0.1 * much, |p| if text.is_empty() { p.icon(signs::MUSIC, if side == Side::Middle { area.middle().0 - note / 2.0 } else { x }, y - note / 2.0, note, c) } else { p.text(text, x, place.y, w, style, c, side, 3); });
        if seeks { ui.button(place.inset(-3.0), 12.0, act(move |_| media::ask(Ask::Seek(time.max(0)))), draw) } else { draw(ui.p) }
    }
}

/// Whether a widget has room for the words: from two by two on.
pub fn fits(w: &Widget) -> bool { w.kind == Kind::Music && w.lyrics && w.w >= 140.0 && w.h >= 140.0 }

/// A line is shown a little early, so it can be read when it is sung.
pub const EARLY: i64 = 220;

impl App {
    /// Asks for the words of another song, and says how long the line that is shown now stays.
    pub fn sing(&mut self) -> Option<std::time::Duration> {
        let desk = self.st.widgets.iter().any(fits);
        let song = self.song.as_ref().filter(|_| self.st.lyrics.on && (desk || self.st.isle.on || self.st.bar.on && self.st.bar.has(Part::Music)))?;
        let key = (song.title.clone(), song.artist.clone(), self.st.lyrics.from);
        if self.lyrics.key != key {
            self.lyrics.key = key.clone();
            let l = &mut self.lyrics;
            l.lines = l.kept.iter().find(|k| k.0 == key).map(|k| k.1.clone()).unwrap_or_default();
            l.asks = !l.kept.iter().any(|k| k.0 == key);
            self.sheets_stale();
            // Players say how long a song is a little after its name.
            if self.lyrics.asks { self.after(700, act(move |a| if a.lyrics.key == key {
                let (key, long) = (key.clone(), a.song.as_ref().map_or(0, |s| s.time.long));
                aside(move || { let lines = find(&key.0, &key.1, long, key.2); send(Mail::Lyrics(key.0, key.1, key.2, lines)) })
            })) }
        }
        let at = self.song.as_ref().filter(|s| s.playing && s.time.long > 0)?.at() + EARLY;
        let now = self.lyrics.line(at);
        if self.lyrics.now != now { self.lyrics.now = now; self.sheets_stale() }
        let next = self.lyrics.lines.get(now.map_or(0, |l| l + 1))?.0;
        Some(std::time::Duration::from_millis((next - at).max(1) as u64 + 1))
    }

    pub fn sung(&mut self, title: String, artist: String, from: u8, lines: Lines) {
        let l = &mut self.lyrics;
        let key = (title, artist, from);
        if l.key == key { (l.lines, l.asks) = (lines.clone(), false) }
        l.kept.push((key, lines));
        if l.kept.len() > 30 { l.kept.remove(0); }
        self.sheets_stale();
    }

    /// Everything that shows the words is drawn again.
    pub fn sheets_stale(&mut self) {
        self.isle.stale |= self.isle.open || self.st.lyrics.small;
        self.panel.stale |= self.panel.shown() == Some(Page::Music);
        self.desk.stale_ones(&self.st, fits);
    }

    /// The words are switched on or off.
    pub fn lyrics_turn(&mut self) {
        self.st.lyrics.on = !self.st.lyrics.on;
        self.lyrics.now = None;
        self.sheets_stale();
        (self.isle.stale, self.panel.stale) = (true, true);
    }
}

/// Names of videos say more than the song is called.
fn clean(title: &str, artist: &str) -> (String, String) {
    let mut artist = artist.trim_end_matches(" - Topic").trim_end_matches("VEVO").trim().to_string();
    let mut name = String::new();
    let mut rest = title;
    // Takes out what is in brackets when it is not a part of the name.
    while let Some(i) = rest.find(['(', '[']) {
        let Some(j) = rest[i..].find([')', ']']) else { break };
        let inside = rest[i + 1..i + j].to_lowercase();
        name.push_str(&rest[..i]);
        if !["official", "video", "lyric", "audio", "remaster", "feat", "ft.", "visuali", "hd", "4k", "mv"].iter().any(|w| inside.contains(w)) { name.push_str(&rest[i..i + j + 1]) }
        rest = &rest[i + j + 1..];
    }
    name.push_str(rest);
    for cut in [" feat. ", " ft. ", " - Remaster", " | "] { if let Some(i) = name.find(cut) { name.truncate(i) } }
    if let Some((a, b)) = name.clone().split_once(" - ") {
        // "Artist - Song", as videos are called.
        if !b.trim().is_empty() && !b.to_lowercase().contains("remaster") { (artist, name) = (a.trim().into(), b.into()) } else { name = a.into() }
    }
    (name.split_whitespace().collect::<Vec<_>>().join(" "), artist)
}

fn find(title: &str, artist: &str, long: i64, from: u8) -> Lines {
    let (title, artist) = clean(title, artist);
    if title.is_empty() { return Lines::new() }
    // For trying it out without asking anybody.
    if let Some(file) = std::env::var_os("SERENITY_LYRICS").filter(|_| !crate::pretended().is_empty()) { return parse(&std::fs::read_to_string(file).unwrap_or_default()) }
    let ways: &[fn(&str, &str, i64) -> Option<Lines>] = match from { 1 => &[lrclib], 2 => &[netease], _ => &[lrclib, netease] };
    ways.iter().find_map(|w| w(&title, &artist, long).filter(|l| l.len() > 2)).unwrap_or_default()
}

/// How far two lengths are from each other, in seconds. Another recording has its lines elsewhere.
fn apart(long: i64, seconds: f64) -> f64 { if long == 0 { 0.0 } else { (long as f64 / 1000.0 - seconds).abs() } }
const APART: f64 = 6.0;

fn lrclib(title: &str, artist: &str, long: i64) -> Option<Lines> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Found { duration: Option<f64>, synced_lyrics: Option<String> }
    let ask = |path: String| -> Option<Lines> {
        let all: Vec<Found> = serde_json::from_str(&get("lrclib.net", &path).ok()?).ok()?;
        all.into_iter().filter_map(|f| Some((apart(long, f.duration?), f.synced_lyrics?))).filter(|f| f.0 < APART).min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| parse(&f.1))
    };
    ask(format!("/api/search?track_name={}&artist_name={}", encode(title), encode(artist))).or_else(|| ask(format!("/api/search?q={}", encode(&format!("{title} {artist}")))))
}

fn netease(title: &str, artist: &str, long: i64) -> Option<Lines> {
    #[derive(Deserialize)]
    struct Answer { result: Songs }
    #[derive(Deserialize)]
    struct Songs { songs: Vec<Found> }
    #[derive(Deserialize)]
    struct Found { id: u64, name: String, duration: f64 }
    #[derive(Deserialize)]
    struct Words { lrc: Line }
    #[derive(Deserialize)]
    struct Line { lyric: String }
    let host = "music.163.com";
    let all: Answer = serde_json::from_str(&get(host, &format!("/api/search/get?type=1&limit=10&s={}", encode(&format!("{title} {artist}")))).ok()?).ok()?;
    let first = title.to_lowercase();
    let best = all.result.songs.into_iter().filter(|s| { let n = s.name.to_lowercase(); n.contains(&first) || first.contains(&n) })
        .map(|s| (apart(long, s.duration / 1000.0), s.id)).filter(|s| s.0 < APART).min_by(|a, b| a.0.total_cmp(&b.0))?.1;
    let words: Words = serde_json::from_str(&get(host, &format!("/api/song/lyric?lv=1&kv=1&tv=-1&id={best}")).ok()?).ok()?;
    Some(parse(&words.lrc.lyric))
}

/// Reads lines such as `[01:23.45]Words`. One line can have several times.
fn parse(text: &str) -> Lines {
    let mut all = Lines::new();
    let mut shift = 0;
    for line in text.lines() {
        let (mut rest, mut times) = (line.trim(), Vec::new());
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(ms) = tag.strip_prefix("offset:") { shift = ms.trim().parse().unwrap_or(0) }
            let time = || -> Option<i64> { let (m, s) = tag.split_once(':')?; Some(m.parse::<i64>().ok()? * 60_000 + (s.replace(':', ".").parse::<f64>().ok()? * 1000.0) as i64) };
            times.extend(time());
            rest = after.trim();
        }
        // Who wrote it stands at the beginning, in the manner of "作词 : Name".
        if ["作词", "作曲", "编曲", "制作"].iter().any(|w| rest.starts_with(w)) { continue }
        for t in times { all.push(((t - shift).max(0), rest.to_string())) }
    }
    all.sort_by_key(|l| l.0);
    // One pause is enough.
    all.dedup_by(|b, a| a.1.is_empty() && b.1.is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_read_and_found_in_time() {
        let l = Lyrics { lines: parse("[ar:Somebody]\n[00:10.50]One\n[00:05.00][01:02.250]Two\n[00:20.00]\n[00:21.00]\n作词 : X\nnothing\n"), ..Default::default() };
        assert_eq!(l.lines, vec![(5000, "Two".into()), (10_500, "One".into()), (20_000, String::new()), (62_250, "Two".into())]);
        assert_eq!((l.line(4999), l.line(5000), l.line(11_000), l.line(99_000)), (None, Some(0), Some(1), Some(3)));
        assert_eq!(parse("[offset:500]\n[00:01.00]A"), vec![(500, "A".into())]);
    }

    #[test]
    fn names_of_videos_become_names_of_songs() {
        let c = |t: &str, a: &str| clean(t, a);
        assert_eq!(c("Marconi Union - Weightless (Official Video)", "Just Music TV"), ("Weightless".into(), "Marconi Union".into()));
        assert_eq!(c("Heroes - 2017 Remaster", "David Bowie"), ("Heroes".into(), "David Bowie".into()));
        assert_eq!(c("Song (Part 2) [HD]", "Band - Topic"), ("Song (Part 2)".into(), "Band".into()));
        assert_eq!(c("Broken (bracket", "B"), ("Broken (bracket".into(), "B".into()));
    }

    /// Needs the internet.
    #[test]
    #[ignore]
    fn both_services_answer() {
        for (name, way) in [("LRCLIB", lrclib as fn(&str, &str, i64) -> Option<Lines>), ("NetEase", netease)] {
            let l = way("Yellow", "Coldplay", 266_000).unwrap_or_default();
            println!("{name}: {} lines, first at {:?}", l.len(), l.first().map(|l| l.0));
        }
    }
}
