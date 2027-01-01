//! Small pills beside the island, one for each thing that goes on: the microphone, a download, the next appointment, a new
//! version. They drip out of its side and run back into it. Where they are and what is on them is here, the island draws their glass.

use crate::agenda::{self, Agenda};
use crate::day;
use crate::fresh::{self, Fresh, Stage};
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::ical::Dates;
use crate::loads::{self, Load};
use crate::motion::{Kind as Kind_, MOVES, Spring};
use crate::spy::{self, Spy};
use crate::ui::{act, Act};
use crate::{index, pretended, signs, App, Mouse};
use std::time::{Duration, Instant};

/// From the top of the list they come out first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Agent, Mic, Cam, Meet, Load, Fresh }

/// What a pill says: a sign and a few words, and under the pointer some more with buttons.
#[derive(Clone)]
pub struct Face {
    pub sign: &'static str,
    /// The sign in another colour than the words.
    pub tone: Option<Color>,
    pub words: String,
    pub more: String,
    /// How much of something is done, where that is known.
    pub part: Option<f32>,
    pub go: Act,
    pub buttons: Vec<(&'static str, Act)>,
    /// It can be dragged out of the pill.
    pub file: Option<String>,
}

pub struct Pill {
    pub kind: Kind,
    face: Face,
    /// -1 is left of the island, 1 is right of it.
    pub side: f32,
    /// How far it has come out.
    pub out: Spring,
    wide: Spring,
    /// How much of the rest it shows.
    open: Spring,
    there: bool,
    pub area: Rect,
    /// How strongly it holds on to the one it comes out of, and how far that is away, in dp.
    pub melt: f32,
    pub far: f32,
}

#[derive(Default)]
pub struct Pills {
    pub list: Vec<Pill>,
    /// The one below the pointer, and the one that is open.
    pub near: Option<Kind>,
    open: Option<Kind>,
    /// A button below the pointer. 0 is the pill itself.
    over: usize,
    press: Option<(Kind, usize, f32, f32)>,
    /// Only their signs are there until the pointer is on one.
    pub brief: bool,
    /// The island hides, so they do too.
    pub hid: bool,
    /// Where they take the pointer, in pixels of the window.
    pub spots: Vec<[i32; 4]>,
    /// While they move the window is not cut close to them, because that can be a frame earlier or later than the picture.
    pub loose: bool,
}

/// What the threads found out.
pub enum Told {
    Spies(Vec<Spy>),
    /// Whether the microphone is muted.
    Mute(bool),
    Loads(Vec<Load>),
    Loaded(String),
    /// What is in the calendar, for the question with this number.
    Dates(u32, Result<Dates, &'static str>),
    Fresh(fresh::News),
}

/// What goes on now.
#[derive(Default)]
pub struct News {
    pub spies: Vec<Spy>,
    pub mute: bool,
    pub loads: Vec<Load>,
    /// Files that just arrived, and until when they are shown.
    pub loaded: Vec<(String, Instant)>,
    pub agenda: Agenda,
    pub fresh: Fresh,
}

const SIGN: f32 = 18.0;
const PAD: f32 = 12.0;
const AFTER: f32 = 7.0;
/// The room around a sign that is alone, which makes its pill round.
const ALONE: f32 = 8.0;
/// How they come out.
const OUT: Kind_ = (0.74, 100.0);
/// The room of a button.
const BUTTON: f32 = 30.0;
const WORDS: Style = Style(14.5, 620.0, 0.0, 1.25);
const MORE: Style = Style(14.0, 480.0, 0.0, 1.25);
/// The longest words and the longest rest.
const LONG: (f32, f32) = (190.0, 230.0);
/// How long a file that arrived is shown.
const SHOWN: Duration = Duration::from_secs(9);

fn mix(a: f32, b: f32, by: f32) -> f32 { a + (b - a) * by }

/// How wide a pill is with the words [words] and [more], and how much of the second part is there.
fn broad(words: f32, more: f32, buttons: usize, open: f32) -> f32 {
    let small = PAD + SIGN + if words > 0.0 { AFTER + words } else { 0.0 } + PAD;
    let rest = if more > 0.0 { AFTER + more } else { 0.0 } + if buttons > 0 { BUTTON * buttons as f32 - 2.0 } else { 0.0 };
    small + rest * open
}

/// The side where there is more room, the right one first.
pub fn lighter(all: &[(f32, f32)]) -> f32 {
    let on = |side: f32| all.iter().filter(|p| p.0 == side).map(|p| p.1 + 8.0).sum::<f32>();
    if on(-1.0) < on(1.0) { -1.0 } else { 1.0 }
}

/// Where pills are, each given by its side, its width and how far it is out. [half] is half the width of the island, and
/// [there] how much of it there is: without it they hang in the middle and come straight out of the edge. Each also gets the room
/// between it and the one before, below 0 while they overlap.
pub fn lay(all: &[(f32, f32, f32)], middle: f32, half: f32, there: f32, gap: f32, top: f32, high: f32, drop: f32) -> Vec<(Rect, f32)> {
    let mut ends = [mix(-gap / 2.0, half, there); 2];
    let mut found: Vec<(Rect, f32)> = all.iter().map(|&(side, wide, out)| {
        let end = &mut ends[(side > 0.0) as usize];
        let from = *end;
        // Inside the one it comes out of it is a small round drop.
        let rest = from + gap + wide / 2.0;
        let at = mix(rest, mix(from - high * 0.55, rest, out), there);
        let w = mix(high * 0.72, wide, out.clamp(0.0, 1.0));
        let h = high * mix(0.72, 1.0, (out * 1.7).clamp(0.0, 1.0));
        *end = mix(from, from + gap + wide, out.clamp(0.0, 1.05));
        (rect(middle + side * at - w / 2.0, top + (high - h) / 2.0 * there - (1.0 - out) * (1.0 - there) * drop, w, h), at - w / 2.0 - from)
    }).collect();
    // Without the island between them the row as a whole is in the middle.
    let shift = (ends[0] - ends[1]) / 2.0 * (1.0 - there);
    for r in &mut found { r.0.x += shift }
    found
}

/// How strongly two pills [high] melt into each other with so much room between them, in dp. Only their round ends do, or both would
/// swell, and once they are [gap] apart the neck between them is gone. A little is always left before, so that no line is seen where
/// one lies in the other.
pub fn neck(far: f32, high: f32, gap: f32) -> f32 { if far >= gap - 0.05 { return 0.0 } 2.0 + 28.0 * ((far + high / 2.0) / (high / 2.0)).clamp(0.0, 1.0) * ((gap - far) / (gap * 0.7)).clamp(0.0, 1.0) }

/// How strongly a pill that is so far out still holds on to the edge of the screen it came from, in dp.
pub fn holds(out: f32) -> f32 { let left = (1.0 - out).max(0.0); if left < 0.02 { 0.0 } else { 46.0 * left.powf(0.8) } }

/// The name of a file without its middle when it is too long, so the kind of file can still be read.
pub fn short(name: &str, most: usize) -> String {
    let all: Vec<char> = name.chars().collect();
    if all.len() <= most { return name.into() }
    let end = most / 3;
    all[..most - end - 1].iter().chain(['\u{2026}'].iter()).chain(&all[all.len() - end..]).collect()
}

/// An amount in the words of the browsers.
pub fn amount(bytes: f64) -> String {
    let mb = bytes / 1e6;
    if mb >= 1000.0 { format!("{:.2} GB", mb / 1000.0) } else if mb >= 100.0 { format!("{mb:.0} MB") } else { format!("{mb:.1} MB") }
}

impl Pill {
    fn wants(&self, gpu: &Gpu, open: f32, brief: bool) -> f32 {
        if brief && open == 0.0 { return SIGN + 2.0 * ALONE }
        let long = |t: &str, s, most: f32| if t.is_empty() { 0.0 } else { gpu.measure(t, s, most, 1).0.min(most) };
        broad(long(&self.face.words, WORDS, LONG.0), long(&self.face.more, MORE, LONG.1), self.face.buttons.len(), open)
    }

    /// The places of its buttons, from the left.
    fn spots(&self) -> Vec<Rect> {
        let n = self.face.buttons.len();
        (0..n).map(|i| rect(self.area.right() - 5.0 - BUTTON * (n - i) as f32, self.area.y + (self.area.h - 26.0) / 2.0, 28.0, 26.0)).collect()
    }

    /// What is written on it.
    pub fn draw(&self, p: &mut Painter, over: Option<usize>, accent: Color, brief: bool) {
        let seen = ((self.out.at - 0.5) * 2.4).clamp(0.0, 1.0);
        if seen <= 0.0 { return }
        let (r, open, f) = (self.area, self.open.at.clamp(0.0, 1.0), &self.face);
        let line = r.middle().1;
        let before = std::mem::replace(&mut p.fade, seen);
        p.clipped(r, |p| {
            let x = r.x + if brief { mix(ALONE, PAD, open) } else { PAD };
            if let Some(part) = f.part {
                let (cx, cy) = (x + SIGN / 2.0, line);
                crate::more::arc(p, cx, cy, 7.5, 2.5, part.clamp(0.02, 1.0), if p.ink.is_some() { white(1.0) } else { bright(accent) });
            } else { p.icon(f.sign, x, line - SIGN / 2.0, SIGN, f.tone.filter(|_| p.ink.is_none()).unwrap_or(white(1.0))) }
            let mut x = x + SIGN + AFTER;
            let all = p.fade;
            if brief { p.fade = all * ((open - 0.12) * 1.8).clamp(0.0, 1.0) }
            if !f.words.is_empty() { x += p.text(&f.words, x, line - WORDS.high() / 2.0, LONG.0 + 2.0, WORDS, white(1.0), Side::Left, 1).0.min(LONG.0) + AFTER }
            p.fade = all;
            if open < 0.02 { return }
            p.fade = all * ((open - 0.25) * 1.5).clamp(0.0, 1.0);
            if !f.more.is_empty() { p.text(&f.more, x, line - MORE.high() / 2.0, LONG.1 + 2.0, MORE, white(0.8), Side::Left, 1); }
            for (i, (at, b)) in self.spots().into_iter().zip(&f.buttons).enumerate() {
                p.fill(at, 13.0, white(if over == Some(i + 1) { 0.3 } else { 0.15 }));
                p.icon(b.0, at.middle().0 - 8.0, line - 8.0, 16.0, white(1.0));
            }
            p.fade = all;
        });
        p.fade = before;
    }

    /// What is below a point of it: 0 for the pill itself, then its buttons.
    fn at(&self, x: f32, y: f32) -> usize { if self.open.at < 0.5 { 0 } else { self.spots().iter().position(|r| r.inset(-2.0).has(x, y)).map_or(0, |i| i + 1) } }
}

impl Pills {
    /// Where they are, for whoever reads along, and what they say, also while only their sign can be seen.
    pub fn named(&self) -> Vec<(Rect, Option<(crate::say::Kind, String, bool)>)> {
        self.list.iter().filter(|p| p.out.at > 0.3).flat_map(|p| {
            let buttons = if p.open.at < 0.5 { Vec::new() } else { p.spots() };
            std::iter::once((p.area, Some((crate::say::Kind::Button, [&*p.face.words, &*p.face.more].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "), true)))).chain(buttons.into_iter().map(|r| (r, None)))
        }).collect()
    }

    pub fn any(&self) -> bool { self.list.iter().any(|p| p.out.at > 0.001 || p.there) }

    /// The one that is there, in dp.
    fn hit(&self, x: f32, y: f32) -> Option<Kind> { self.list.iter().find(|p| p.out.at > 0.3 && p.area.inset(-2.0).has(x, y)).map(|p| p.kind) }

    fn of(&self, kind: Kind) -> Option<&Pill> { self.list.iter().find(|p| p.kind == kind) }

    /// Takes over what there is to say. What is over stays as it was until it has run back.
    pub fn take(&mut self, faces: Vec<(Kind, Face)>, gpu: &Gpu) {
        for p in &mut self.list { p.there = false }
        for (kind, face) in faces {
            if let Some(p) = self.list.iter_mut().find(|p| p.kind == kind) { (p.face, p.there) = (face, true); continue }
            let side = lighter(&self.list.iter().filter(|p| p.there || p.out.at > 0.5).map(|p| (p.side, p.wide.goal)).collect::<Vec<_>>());
            let mut p = Pill { kind, face, side, out: Spring::new(0.0, OUT), wide: Spring::far(0.0, (0.78, 300.0)), open: Spring::new(0.0, (0.9, 300.0)), there: true, area: Rect::default(), melt: 0.0, far: 0.0 };
            p.wide.jump(p.wants(gpu, 0.0, self.brief));
            self.list.push(p);
        }
        let list = &self.list;
        if self.open.is_some_and(|k| !list.iter().any(|p| p.kind == k && p.there)) { self.open = None }
        if self.near.is_some_and(|k| !list.iter().any(|p| p.kind == k)) { self.near = None }
    }

    /// Goes on for so long. [shows] is whether there is a place for them at all, and [room] how far they may reach from the middle.
    pub fn step(&mut self, gpu: &Gpu, seconds: f32, shows: bool, half: f32, room: f32, gap: f32) -> bool {
        let mut moving = false;
        let mut ends = [half; 2];
        for p in &mut self.list {
            let open = (self.open == Some(p.kind)) as i32 as f32;
            p.open.goal = open;
            p.wide.goal = p.wants(gpu, open, self.brief);
            // What would not fit beside a large page waits inside.
            let end = &mut ends[(p.side > 0.0) as usize];
            let fits = *end + gap + p.wide.goal <= room;
            if p.there && fits { *end += gap + p.wide.goal }
            p.out.goal = (p.there && shows && fits) as i32 as f32;
            // It lets go slowly and runs back faster.
            p.out.kind = if p.out.goal > 0.0 { OUT } else { (0.95, 190.0) };
            moving |= p.out.step(seconds) | p.wide.step(seconds) | p.open.step(seconds);
        }
        self.list.retain(|p| p.there || p.out.at > 0.001 || p.out.moving());
        moving
    }

    pub fn place(&mut self, middle: f32, half: f32, there: f32, gap: f32, top: f32, high: f32, drop: f32) {
        let all: Vec<_> = self.list.iter().map(|p| (p.side, p.wide.at, p.out.at)).collect();
        for (p, r) in self.list.iter_mut().zip(lay(&all, middle, half, there, gap, top, high, drop)) { (p.area, p.far, p.melt) = (r.0, r.1, if MOVES.get() { neck(r.1, r.0.h, gap) } else { 0.0 }) }
    }

    /// How far they reach from the middle once all of them are out.
    pub fn reach(&self, half: f32, gap: f32) -> f32 { [-1.0, 1.0].map(|s| self.list.iter().filter(|p| p.side == s).map(|p| gap + p.wide.goal.max(p.wide.at)).sum::<f32>()).into_iter().fold(0.0, f32::max) + half + 34.0 }

    /// Those of one side, from the island outwards.
    pub fn beside(&self, side: f32) -> impl Iterator<Item = &Pill> { self.list.iter().filter(move |p| p.side == side && p.out.at > 0.001) }

    pub fn write(&self, p: &mut Painter, accent: Color) { for one in &self.list { one.draw(p, self.near.filter(|k| *k == one.kind).map(|_| self.over), accent, self.brief) } }
}

impl App {
    pub fn pill_told(&mut self, told: Told) {
        self.isle.stale = true;
        match told {
            Told::Spies(now) => self.news.spies = now,
            Told::Mute(on) => self.news.mute = on,
            Told::Dates(turn, found) => self.agenda_told(turn, found),
            Told::Fresh(news) => self.fresh_told(news),
            Told::Loads(now) => self.news.loads = now,
            Told::Loaded(file) => {
                self.news.loaded.retain(|f| f.0 != file);
                self.news.loaded.push((file, Instant::now() + SHOWN));
                self.after(SHOWN.as_millis() as u64 + 20, act(|a| a.isle.stale = true));
            }
        }
    }

    /// Everything there is to say at the moment.
    pub fn faces(&mut self) -> Vec<(Kind, Face)> {
        let (i, mut all) = (&self.st.isle, Vec::new());
        if !i.on { return all }
        let held = self.isle.pills.open == Some(Kind::Load);
        // While somebody looks at it a file stays.
        self.news.loaded.retain(|f| f.1 > Instant::now() || held);
        let n = &self.news;
        if self.calm() {
            let end = || act(|a: &mut App| a.calm_hand(false));
            all.push((Kind::Agent, Face { sign: signs::CURSOR, tone: Some(bright(self.scene.accent)), words: if self.calm.hand { "Holding still" } else { "An app is clicking" }.into(), more: "Nothing moves by itself".into(), part: None, go: end(), buttons: vec![(signs::CLOSE, end())], file: None }));
        }
        if i.spy {
            for (kind, cam) in [(Kind::Mic, false), (Kind::Cam, true)] {
                let mine: Vec<&Spy> = n.spies.iter().filter(|s| s.cam == cam).collect();
                let Some(first) = mine.first() else { continue };
                let name = if mine.len() > 1 { format!("{} and {} more", first.name, mine.len() - 1) } else { first.name.clone() };
                let ids: Vec<u32> = mine.iter().flat_map(|s| s.ids.clone()).collect();
                let go = act(move |_| spy::bring(&ids));
                let mute = n.mute;
                let red = rgb(0xFF8A7A, 1.0);
                all.push((kind, if cam { Face { sign: signs::CAMERA, tone: Some(bright(self.scene.accent)), words: name, more: "uses the camera".into(), part: None, go, buttons: Vec::new(), file: None } } else {
                    Face {
                        sign: if mute { signs::MIC_OFF } else { signs::MIC }, tone: Some(if mute { red } else { bright(self.scene.accent) }), words: if mute { "Muted".into() } else { name.clone() },
                        more: if mute { format!("{name} can't hear you") } else { "uses the microphone".into() }, part: None, go,
                        buttons: vec![(if mute { signs::MIC } else { signs::MIC_OFF }, act(move |a| { spy::mute(!mute); a.isle.stale = true }))], file: None,
                    }
                }));
            }
        }
        if let Some(m) = self.soon().filter(|_| i.meets) {
            let (link, seen, seen2) = (m.link.clone(), (m.start, m.name.clone()), (m.start, m.name.clone()));
            let times = format!("{} to {}", self.clock_of(m.start), self.clock_of(m.end));
            let gone = move |a: &mut App| { a.news.agenda.gone = Some(seen.clone()); a.isle.stale = true };
            all.push((Kind::Meet, Face {
                sign: signs::CALENDAR, tone: Some(bright(self.scene.accent)), words: format!("{} {}", short(&m.name, 15), agenda::until(m.start - day::now())),
                more: if link.is_some() { format!("{times}, click to join") } else { times }, part: None,
                go: act(move |a| { a.news.agenda.gone = Some(seen2.clone()); a.isle.stale = true; if let Some(l) = &link { index::open(l) } }), buttons: vec![(signs::CLOSE, act(gone))], file: None,
            }));
        }
        if i.loads {
            if let Some((file, _)) = n.loaded.last() {
                let name = file.rsplit('\\').next().unwrap_or(file);
                let (open, show) = (file.clone(), file.clone());
                all.push((Kind::Load, Face {
                    sign: signs::CHECK, tone: Some(bright(self.scene.accent)), words: short(name, 24), more: if n.loads.is_empty() { "Open or drag it" } else { "More to come" }.into(), part: None,
                    go: act(move |a| { a.news.loaded.retain(|f| f.0 != open); a.isle.stale = true; index::open(&open) }), buttons: vec![(signs::FOLDER, act(move |_| loads::show(&show)))], file: Some(file.clone()),
                }));
            } else if let Some(first) = n.loads.first() {
                let (bytes, speed) = (n.loads.iter().map(|l| l.bytes as f64).sum::<f64>(), n.loads.iter().map(|l| l.speed).sum::<f64>());
                let words = if n.loads.len() > 1 { format!("{} files, {}", n.loads.len(), amount(bytes)) } else { amount(bytes) };
                let mut more = if speed > 1000.0 { format!("{}/s", amount(speed)) } else { "waiting".into() };
                if n.loads.len() == 1 && !first.name.is_empty() { more = format!("{more}  {}", short(&first.name, 20)) }
                all.push((Kind::Load, Face { sign: signs::LOWER, tone: Some(bright(self.scene.accent)), words, more, part: None, go: act(|_| index::open(&loads::folder().display().to_string())), buttons: Vec::new(), file: None }));
            }
        }
        if let Some(r) = self.fresh_shown().filter(|_| i.news || n.fresh.stage != Stage::Ready) {
            let page = r.page.clone();
            let notes = (signs::NOTE, act(move |_| index::open(&page)));
            let later = (signs::CLOSE, act(|a| { a.news.fresh.stage = Stage::Ready; a.fresh_later() }));
            let (words, more, part, buttons) = match &n.fresh.stage {
                Stage::Ready => (format!("Yugen {}", r.name), if fresh::can() { "Click to update" } else { "See what is new" }.into(), None, vec![notes, later]),
                Stage::Loading(part) => (format!("Yugen {}", r.name), format!("{:.0}% is here", part * 100.0), Some(*part), Vec::new()),
                Stage::Installing => (format!("Yugen {}", r.name), "Opens again in a moment".into(), Some(1.0), Vec::new()),
                Stage::Failed(why) => ("No update".into(), why.clone(), None, vec![(signs::AGAIN, act(|a| a.fresh_go())), later]),
            };
            all.push((Kind::Fresh, Face { sign: signs::STAR, tone: Some(bright(self.scene.accent)), words, more, part, go: act(|a| a.fresh_go()), buttons, file: None }));
        }
        all
    }

    /// The time of day a moment has here, as the other clocks show it.
    pub fn clock_of(&self, at: i64) -> String { clock(at, self.st.widgets.iter().find_map(|w| w.whole).unwrap_or_else(crate::store::whole_day)) }

    /// True when the pointer is on a pill, and the island has nothing to do with it.
    pub fn pill_mouse(&mut self, kind: Mouse, x: f32, y: f32) -> bool {
        let p = &mut self.isle.pills;
        let on = if kind == Mouse::Leave { None } else { p.hit(x, y) };
        if on != p.near {
            p.near = on;
            self.isle.stale = true;
            match on {
                // Only passing over it on the way to a window opens nothing.
                Some(k) => self.after(if self.isle.pills.open.is_some() { 0 } else { 110 }, act(move |a| if a.isle.pills.near == Some(k) { (a.isle.pills.open, a.isle.stale) = (Some(k), true) })),
                None => if self.isle.pills.press.is_none() { self.isle.pills.open = None },
            }
        }
        let p = &mut self.isle.pills;
        let over = on.and_then(|k| p.of(k)).map_or(0, |one| one.at(x, y));
        if over != p.over { (p.over, self.isle.stale) = (over, true) }
        match kind {
            Mouse::Down => p.press = on.map(|k| (k, over, x, y)),
            Mouse::Move => if let Some((k, _, a, b)) = p.press {
                let file = p.of(k).and_then(|one| one.face.file.clone());
                if let Some(file) = file.filter(|_| !self.by_finger && (x - a).hypot(y - b) > 5.0) {
                    self.isle.pills.press = None;
                    unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture(); }
                    if crate::shelf::carry(self.isle.window, &[crate::clips::What::File(file.clone())]) { self.news.loaded.retain(|f| f.0 != file) }
                    self.isle.stale = true;
                }
                return true;
            },
            Mouse::Up => if let Some((k, b, ..)) = p.press.take() {
                let go = p.of(k).filter(|_| on == Some(k) && b == over).map(|one| if b == 0 { one.face.go.clone() } else { one.face.buttons[b - 1].1.clone() });
                if let Some(go) = go { go(self) }
                return true;
            },
            _ => {}
        }
        on.is_some() && kind != Mouse::Right
    }

    /// The mouse was taken away.
    pub fn pill_lost(&mut self) { self.isle.pills.press = None }

    /// Starts and stops those who look, as the settings want it.
    pub fn pill_watch(&mut self) {
        let i = &self.st.isle;
        spy::want(i.on && i.spy);
        loads::want(i.on && i.loads);
        if !(i.on && i.spy) { self.news.spies.clear() }
        if !(i.on && i.loads) { self.news.loads.clear(); self.news.loaded.clear() }
    }
}

/// The text of a file that says what goes on, while trying things out. It is looked at again and again, which the real thing never does.
pub fn told_by(name: &'static str, mut news: impl FnMut(String) + Send + 'static) -> bool {
    if pretended().is_empty() { return false }
    let Some(file) = std::env::var_os(name) else { return true };
    crate::aside(move || {
        let mut before = None;
        loop {
            let now = std::fs::read_to_string(&file).unwrap_or_default();
            if before.as_ref() != Some(&now) { news(now.clone()); before = Some(now) }
            std::thread::sleep(Duration::from_millis(150));
        }
    });
    true
}

/// The time of day a moment has here, such as 9:05.
pub fn clock(at: i64, whole: bool) -> String { let t = crate::ical::local(at); format!("{}:{:02}", day::hour(t.3 as u16, whole), t.4) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pills_stay_balanced() {
        assert_eq!(lighter(&[]), 1.0);
        assert_eq!(lighter(&[(1.0, 90.0)]), -1.0);
        assert_eq!(lighter(&[(1.0, 90.0), (-1.0, 120.0)]), 1.0);
        assert_eq!(lighter(&[(1.0, 90.0), (-1.0, 40.0), (1.0, 20.0)]), -1.0);
    }

    #[test]
    fn pills_lie_beside_the_island_and_beside_each_other() {
        let all = lay(&[(1.0, 100.0, 1.0), (-1.0, 60.0, 1.0), (1.0, 50.0, 1.0)], 300.0, 80.0, 1.0, 8.0, 7.0, 34.0, 50.0);
        assert_eq!(all, [(rect(388.0, 7.0, 100.0, 34.0), 8.0), (rect(152.0, 7.0, 60.0, 34.0), 8.0), (rect(496.0, 7.0, 50.0, 34.0), 8.0)]);
        // One that has not come out yet is hidden in the island, and nothing makes room for it.
        let all = lay(&[(1.0, 100.0, 0.0), (1.0, 50.0, 1.0)], 300.0, 80.0, 1.0, 8.0, 7.0, 34.0, 50.0);
        assert!(all[0].0.x > 300.0 && all[0].0.right() < 380.0 && all[1].0.x == 388.0);
    }

    #[test]
    fn without_the_island_they_hang_in_the_middle() {
        let all = lay(&[(1.0, 100.0, 1.0)], 300.0, 80.0, 0.0, 8.0, 7.0, 34.0, 50.0);
        assert_eq!(all[0].0, rect(250.0, 7.0, 100.0, 34.0));
        let all = lay(&[(1.0, 100.0, 1.0), (-1.0, 60.0, 1.0)], 300.0, 80.0, 0.0, 8.0, 7.0, 34.0, 50.0);
        assert_eq!((all[1].0.x, all[0].0.right(), all[0].0.x - all[1].0.right()), (216.0, 384.0, 8.0));
        // Not out yet means behind the edge.
        assert!(lay(&[(1.0, 100.0, 0.0)], 300.0, 80.0, 0.0, 8.0, 7.0, 34.0, 50.0)[0].0.bottom() < 0.0);
    }

    #[test]
    fn a_pill_lets_go_once_it_is_out() {
        assert_eq!((holds(1.0), holds(1.1)), (0.0, 0.0));
        assert!(holds(0.0) > 40.0 && holds(0.5) > 20.0);
        // Deep inside nothing melts, where the ends touch everything does, and in its place nothing again.
        assert_eq!((neck(-30.0, 34.0, 8.0), neck(0.0, 34.0, 8.0), neck(8.0, 34.0, 8.0)), (2.0, 30.0, 0.0));
    }

    #[test]
    fn amounts_and_names_are_short() {
        assert_eq!((amount(12_400_000.0), amount(250e6), amount(2.5e9)), ("12.4 MB".into(), "250 MB".into(), "2.50 GB".into()));
        assert_eq!(short("holiday.zip", 24), "holiday.zip");
        let s = short("a-very-long-name-of-a-file-that-nobody-reads.zip", 24);
        assert!(s.chars().count() == 24 && s.ends_with("ads.zip") && s.contains('\u{2026}'), "{s}");
    }
}
