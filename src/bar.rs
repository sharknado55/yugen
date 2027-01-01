//! The bar in place of the taskbar: a pill of glass that grows to the full width, like a drop, when a window is maximized.
//! Beside it is the peek: small live pictures of an app's windows.

use crate::day;
use crate::drop::{Drop, Stage};
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::index::{self, Picture};
use crate::motion::*;
use crate::panel::Page;
use crate::say::{Kind as Says, Spot as Spot_};
use crate::signs;
use crate::status::{self, Ask, Net};
use crate::behind::seen;
use crate::store::{whole_day, Edge, Glass, Kind, Part};
use crate::tasks::{self, Ground, See, Win};
use crate::ui::{act, hit, Ui, Zone};
use crate::{aside, hotkeys, pretended, send, App, Mail, Mouse, Screen, Who};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectComposition::IDCompositionTarget;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The window is taller than the bar, so there is room to swing.
const HIGH: f32 = 120.0;
/// At the sides there is also room for the words that appear beside it.
const ASIDE: f32 = 340.0;
const TIME: Style = Style(14.0, 600.0, 0.0, 1.2);
/// The two lines of the time at the sides.
const HOURS: Style = Style(18.0, 650.0, -0.01, 1.08);
const UNDER: Style = Style(12.0, 600.0, -0.01, 1.15);
const DATE: Style = Style(12.5, 450.0, 0.0, 1.2);
const WORDS: Style = Style(15.5, 600.0, -0.01, 1.25);
/// An app that wants something.
const CALLS: Color = rgb(0xFFB35C, 1.0);
const CHARGES: Color = rgb(0x34C759, 1.0);
const LOW: Color = rgb(0xFF6257, 1.0);
/// How long a part is held before the bar can be arranged, in milliseconds.
const HOLD: u64 = 440;
const GAP: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot { Of(Part), App(usize) }

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// A round button.
    Round,
    /// A pill of its own.
    Own,
    /// It shares a pill with those beside it.
    Shared,
    Apps,
}

fn shape(part: Part) -> Shape {
    match part {
        Part::Apps => Shape::Apps,
        Part::Task | Part::Music => Shape::Own,
        Part::Hidden | Part::Bell | Part::Net | Part::Sound | Part::Battery | Part::Clock | Part::Weather | Part::Chip | Part::Keys => Shape::Shared,
        _ => Shape::Round,
    }
}

/// How far the shared pill reaches beyond what is in it.
const SHARE: f32 = 10.0;
/// How long something has to be held over an app until that comes to the front, in milliseconds.
const HALT: u64 = 450;

/// Something from another program is dragged over the bar.
#[derive(Default)]
pub struct Haul {
    on: bool,
    /// The window in the previews it is held over.
    card: Option<isize>,
    turn: u32,
}

/// The space from one part to the next.
fn between(a: Part, b: Part) -> f32 { if shape(a) == Shape::Shared && shape(b) == Shape::Shared { 0.0 } else { GAP + if shape(a) == Shape::Shared { SHARE } else { 0.0 } + if shape(b) == Shape::Shared { SHARE } else { 0.0 } } }

type Side3 = [Vec<(Part, f32)>; 3];

fn long(side: &[(Part, f32)]) -> f32 {
    let ends = [side.first(), side.last()].iter().flatten().filter(|p| shape(p.0) == Shape::Shared).count() as f32 * SHARE;
    side.iter().map(|p| p.1).sum::<f32>() + side.windows(2).map(|w| between(w[0].0, w[1].0)).sum::<f32>() + ends
}

/// Where each part begins, between the two ends of the bar.
fn lay(sides: &Side3, left: f32, right: f32) -> Vec<(Part, f32, f32)> {
    let wide = [long(&sides[0]), long(&sides[1]), long(&sides[2])];
    let first = left + if wide[0] > 0.0 { wide[0] + 2.0 * GAP } else { 0.0 };
    let last = right - wide[1] - if wide[2] > 0.0 { wide[2] + 2.0 * GAP } else { 0.0 };
    // The middle stays there, unless a long side needs the room.
    let middle = ((left + right - wide[1]) / 2.0).min(last).max(first);
    let mut all = Vec::new();
    for (side, from) in sides.iter().zip([left, middle, right - wide[2]]) {
        let mut x = from + if side.first().is_some_and(|p| shape(p.0) == Shape::Shared) { SHARE } else { 0.0 };
        for (i, (part, w)) in side.iter().enumerate() {
            if i > 0 { x += between(side[i - 1].0, *part) }
            all.push((*part, x, *w));
            x += w;
        }
    }
    all
}

/// The side and the place in it that are nearest to a point.
fn aim(sides: &Side3, left: f32, right: f32, x: f32) -> (usize, usize) {
    let all = lay(sides, left, right);
    let mut marks = Vec::new();
    let mut from = 0;
    for (n, side) in sides.iter().enumerate() {
        let here = &all[from..from + side.len()];
        from += side.len();
        if here.is_empty() { marks.push((n, 0, [left, (left + right) / 2.0, right][n])) }
        for (i, p) in here.iter().enumerate() {
            marks.push((n, i, p.1));
            if i + 1 == here.len() { marks.push((n, i + 1, p.1 + p.2)) }
        }
    }
    marks.into_iter().min_by(|a, b| (a.2 - x).abs().total_cmp(&(b.2 - x).abs())).map_or((0, 0), |m| (m.0, m.1))
}

/// A part of the bar while it moves to its place.
struct Piece { off: Spring, grow: Spring, x: f32, w: f32 }

/// The part in the hand while the bar is arranged.
struct Hold { part: Part, from: (f32, f32), now: (f32, f32), grip: f32, moved: bool }

struct Item {
    app: index::App,
    wins: Vec<isize>,
    pinned: bool,
    /// Its place from the middle, in slots.
    at: Spring,
    grow: Spring,
}

struct Drag { path: String, from: f32, now: f32, moved: bool }

pub struct Bar {
    pub who: Who,
    pub window: HWND,
    target: Option<IDCompositionTarget>,
    layer: Option<Layer>,
    pub screen: Screen,
    items: Vec<Item>,
    pub wins: Vec<Win>,
    /// Whether it was told once which windows there are.
    pub told: bool,
    icons: HashMap<String, Option<ID2D1Bitmap1>>,
    /// The sound that is playing lies behind the cover and the title, so both have a layer of their own. And where it goes, in dp.
    pub wave: Option<Layer>,
    song: Option<Layer>,
    pub wave_at: Option<(Rect, f32)>,
    calls: HashSet<isize>,
    pub front: isize,
    pub ground: Ground,
    grown: Flow,
    tall: Spring,
    wide: Spring,
    pub gone: Spring,
    /// 0 is clear glass, 1 is frost.
    mist: Spring,
    glide: Flow,
    lit: Spring,
    spots: Vec<Spot>,
    zones: Vec<Zone>,
    pub hover: Option<usize>,
    press: Option<usize>,
    pressed: Spring,
    drag: Option<Drag>,
    pieces: HashMap<Part, Piece>,
    hold: Option<Hold>,
    /// Whether the pointer is on the cover of what is playing.
    cover: bool,
    /// Counts presses, so only the one that is still held counts as long.
    held: u32,
    /// Set when the order of the parts changed.
    pub moved: bool,
    /// The ends of the glass, for finding a place on it.
    ends: (f32, f32),
    high: f32,
    lift: f32,
    pub edge: Edge,
    /// What is said beside an upright bar about the part under the pointer: where that part is, the words, and how much of them is there.
    tip: (f32, String, Spring),
    /// The space the words take on the window, in pixels.
    tip_at: [i32; 4],
    /// Where the middle of the apps is, and how far they are apart.
    home: f32,
    slot: f32,
    /// The language of the keyboard, such as EN.
    pub keys: String,
    pub over: bool,
    /// When the pointer went away.
    pub left: Option<Instant>,
    /// The page that a press on the bar just closed.
    shut: Option<Page>,
    pub region: [i32; 5],
    /// While something moves its window takes more clicks than it should.
    wide_open: bool,
    pub stale: bool,
    /// Only what lies behind its glass changed.
    pub dull: bool,
    /// Its glass on the screen, in pixels.
    glass: Body,
    /// How many pixels Explorer keeps free for it, on which screen.
    pub room: (i32, RECT),
    pub second: i64,
    /// The app whose menu is open, or the part that was clicked with the right button.
    pub chosen: String,
    pub chosen_part: Option<Part>,
    /// True once the real taskbar may be hidden, because somebody watches over it.
    pub ready: bool,
    pub peek: Peek,
}

pub struct Peek {
    pub window: HWND,
    /// How round the corners of everything are.
    pub round: f32,
    /// Its glass is the clear one.
    pub clear: bool,
    glass: Option<Layer>,
    drop: Drop,
    /// The app it came out of.
    home: Rect,
    show: Spring,
    pub stage: Stage,
    shown: bool,
    /// Lies on top of the glass and holds nothing but the live pictures.
    shots: HWND,
    target: Option<IDCompositionTarget>,
    layer: Option<Layer>,
    path: String,
    wins: Vec<isize>,
    /// The live pictures and where each lies.
    thumbs: Vec<(isize, RECT)>,
    up: Spring,
    area: Rect,
    zones: Vec<Zone>,
    hover: Option<usize>,
    over: bool,
    turn: u32,
    stale: bool,
}

impl Bar {
    pub fn new(gpu: &Gpu, who: Who, window: HWND, peek: [HWND; 2], screen: Screen) -> Result<Bar> {
        let mut bar = Bar {
            who, window, target: None, layer: None, screen, items: Vec::new(), wins: Vec::new(), told: false, icons: HashMap::new(), wave: None, song: None, wave_at: None, calls: HashSet::new(), front: 0, ground: Ground::default(),
            grown: Flow::with(0.0, (0.92, 230.0), (0.92, 190.0)), tall: Spring::new(0.0, FOLLOW), wide: Spring::far(700.0, FOLLOW), gone: Spring::new(1.0, (0.86, 420.0)), mist: Spring::new(0.0, CALM), glide: Flow::new(0.0), lit: Spring::new(0.0, SWIFT), spots: Vec::new(), zones: Vec::new(),
            hover: None, press: None, pressed: Spring::new(1.0, POP), drag: None, pieces: HashMap::new(), hold: None, cover: false, held: 0, moved: false, ends: (0.0, 1.0), high: 56.0, lift: 8.0, edge: Edge::Bottom, tip: (0.0, String::new(), Spring::new(0.0, CALM)), tip_at: [0; 4], home: 0.0, slot: 50.0, keys: String::new(), over: false, left: None, shut: None, region: [-1; 5], wide_open: true, stale: true, dull: false, glass: Body::default(), room: (0, RECT::default()), second: 0, chosen: String::new(), chosen_part: None, ready: false,
            peek: Peek { window: peek[0], round: 0.5, glass: None, drop: Drop::new(), home: Rect::default(), show: Spring::new(0.0, CALM), stage: Stage::default(), clear: false, shown: false, shots: peek[1], target: None, layer: None, path: String::new(), wins: Vec::new(), thumbs: Vec::new(), up: Spring::new(0.0, SWIFT), area: Rect::default(), zones: Vec::new(), hover: None, over: false, turn: 0, stale: false },
        };
        bar.attach(gpu)?;
        Ok(bar)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.window)?;
        (self.layer, self.target) = (Some(Layer::new(gpu, &top)?), Some(target));
        // Only the bar in use has windows for the previews.
        if !self.peek.window.is_invalid() {
            let (target, top) = root(gpu, self.peek.window)?;
            (self.peek.glass, self.peek.layer, self.peek.target) = (Some(Layer::new(gpu, &top)?), Some(Layer::new(gpu, &top)?), Some(target));
        }
        let top = &self.layer.as_ref().unwrap().visual;
        (self.wave, self.song) = (Some(Layer::new(gpu, top)?), Some(Layer::new(gpu, top)?));
        (self.stale, self.peek.stale) = (true, true);
        Ok(())
    }

    pub fn drop_layers(&mut self) {
        self.icons.clear();
        (self.wave, self.song) = (None, None);
        (self.layer, self.target, self.peek.glass, self.peek.layer, self.peek.target) = (None, None, None, None, None);
    }

    pub fn body(&self) -> Body { self.glass }
    /// Whether it is on the screen now.
    pub fn seen(&self) -> bool { self.gone.goal < 0.5 }

    /// Where the start button is, in pixels, on which screen, and where things in front of the bar begin.
    pub fn start_button(&self) -> (Rect, &Screen, f32) {
        // Without the button it comes out of the left end.
        let zone = self.spots.iter().position(|x| *x == Spot::Of(Part::Start)).map(|i| self.zones[i].area).unwrap_or(self.out(rect(self.ends.0, self.deep() - self.lift - self.high + 5.0, self.high - 10.0, self.high - 10.0)));
        (self.on_screen(zone.inset(4.0)), &self.screen, self.front_line())
    }

    pub fn forget_icons(&mut self) { self.icons.clear() }
    /// All windows, the name of one, and the icon of its app.
    /// Whether an app has a window.
    pub fn runs(&self, path: &str) -> bool { self.items.iter().any(|i| i.app.path == path && !i.wins.is_empty()) }
    pub fn all(&self) -> Vec<isize> { self.wins.iter().map(|w| w.window).collect() }
    pub fn window_of(&self, window: isize) -> Option<&str> { self.wins.iter().find(|w| w.window == window).map(|w| w.title.as_str()) }
    pub fn icon_of(&self, window: isize) -> Option<&ID2D1Bitmap1> { self.icons.get(&self.items.iter().find(|i| i.wins.contains(&window))?.app.path)?.as_ref() }

    /// The first few icons, for the pictures of setups.
    pub fn glyphs(&self) -> Vec<&ID2D1Bitmap1> { self.items.iter().filter_map(|i| self.icons.get(&i.app.path)?.as_ref()).take(7).collect() }

    /// The parts stand somewhere else now, and flow there.
    pub fn arranged(&mut self) { (self.moved, self.stale) = (true, true) }

    /// Reads which language the keyboard writes in.
    pub fn hear_keys(&mut self) {
        let now = tasks::language(self.front);
        if now != self.keys { (self.keys, self.stale) = (now, true) }
    }

    /// Explorer started again and knows nothing of it.
    pub fn forget_room(&mut self) { self.room.0 = 0 }

    /// A part of it, in pixels of the screen.
    fn on_screen(&self, r: Rect) -> Rect { let ((x, y), s) = (self.origin(), self.screen.scale); rect(x + r.x * s, y + r.y * s, r.w * s, r.h * s) }

    pub fn peek_stale(&mut self) { self.peek.stale = true }

    /// How far its window reaches into the screen, in dp.
    fn deep(&self) -> f32 { if self.edge.side() { ASIDE } else { HIGH } }
    /// How long its edge of the screen is, in dp.
    fn whole(&self) -> f32 { let a = self.screen.area; (if self.edge.side() { a.bottom - a.top } else { a.right - a.left }) as f32 / self.screen.scale }
    /// From the measures of the bar to those of its window.
    fn out(&self, r: Rect) -> Rect { self.edge.out(r, self.deep()) }

    /// Where the small bar lies on the screen, in pixels.
    pub fn pill(&self) -> RECT {
        let w = self.wide.goal;
        let r = self.on_screen(self.out(rect((self.whole() - w) / 2.0, self.deep() - self.high - self.lift, w, self.high)));
        RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 }
    }

    /// The part of the screen it and what is close [around] it take while it is there, in pixels.
    pub fn stands(&self, on: bool, around: f32) -> Option<RECT> {
        if !on || !self.ready || self.gone.goal != 0.0 { return None }
        let (a, high) = (self.screen.area, ((self.high + self.lift + around) * self.screen.scale) as i32);
        Some(tasks::strip(a, self.edge, high))
    }

    /// How far it keeps other things away from the upper edge of the screen, in pixels.
    pub fn below(&self) -> i32 { if self.edge == Edge::Top && self.ready { ((self.high + if self.tall.goal > 0.5 { 0.0 } else { self.lift }) * self.screen.scale).round() as i32 } else { 0 } }

    /// Where menus in front of it begin, in pixels.
    fn front_line(&self) -> f32 {
        let (a, far) = (self.screen.area, ((self.high + if self.tall.goal > 0.5 { 0.0 } else { self.lift } + 8.0) * self.screen.scale).round());
        match self.edge { Edge::Bottom => a.bottom as f32 - far, Edge::Top => a.top as f32 + far, Edge::Left => a.left as f32 + far, Edge::Right => a.right as f32 - far }
    }

    fn origin(&self) -> (f32, f32) {
        let (a, deep) = (self.screen.area, (self.deep() * self.screen.scale).round());
        (if self.edge == Edge::Right { a.right as f32 - deep } else { a.left as f32 }, if self.edge == Edge::Bottom { a.bottom as f32 - deep } else { a.top as f32 })
    }

    pub fn count(&mut self, left: i64) {
        let second = if left > 0 { (left + 999) / 1000 } else { 0 };
        if second != self.second { self.second = second; self.stale = true }
    }
}

impl App {
    /// Puts the bar in place of the taskbar, or takes it away again.
    pub fn set_bar(&mut self, on: bool) {
        self.st.bar.on = on;
        if !on {
            self.end_bar();
            for b in self.bars_mut() { b.ready = false; b.gone.goal = 1.0 }
            self.close_peek();
            return;
        }
        // The taskbar only goes once somebody watches that it comes back.
        if pretended().is_empty() { let w = self.bar_windows(); aside(move || send(Mail::Guarded(tasks::start_guard(w)))) } else { self.guarded(true) }
        status::ask(Ask::Look);
        index::apps();
        if self.st.pins.is_none() { index::pinned() }
    }

    /// Everything of Windows as it was.
    pub fn end_bar(&mut self) {
        crate::hidden::show(None);
        for b in self.bars_mut() { tasks::release(b.window.0 as isize); (b.room.0, b.ready) = (0, false) }
        self.panel.leave_bar();
        self.hear_keys();
        self.close_start();
        tasks::show_tray(true);
    }

    /// Only while somebody wants them, keys are listened to.
    pub fn hear_keys(&self) { let o = &self.st.order; hotkeys::bind(std::array::from_fn(|i| o.bind(i))); hotkeys::hear(self.st.bar.on && self.bar.ready, o.keys, o.tiled(), o.tab) }

    pub fn guarded(&mut self, yes: bool) {
        if !self.st.bar.on { return }
        if !yes {
            self.st.bar.on = false;
            tasks::show_tray(true);
            return self.open(Page::Settings);
        }
        for b in self.bars_mut() { b.ready = true }
        self.hear_keys();
        hotkeys::switches(self.st.bar.switch);
        self.free_strip();
        self.place_bar();
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        for b in self.bars_mut() { b.front = front }
        tasks::see(See::Windows);
        self.look_around();
    }

    /// Now and then: is the watcher still there?
    pub fn check_guard(&mut self) {
        if !self.st.bar.on || !self.bar.ready || !pretended().is_empty() || tasks::guarded() { return }
        for b in self.bars_mut() { b.ready = false }
        tasks::show_tray(true);
        let w = self.bar_windows();
        aside(move || send(Mail::Guarded(tasks::start_guard(w))));
    }

    /// Explorer brought its taskbar back by itself.
    pub fn tray_came(&mut self) { if self.st.bar.on && self.bar.ready { tasks::show_tray(false) } }

    pub fn place_bar(&mut self) {
        self.fit_bars();
        if !self.st.bar.on { return }
        self.each_bar(|a| { a.lay_bar(); false });
    }

    fn lay_bar(&mut self) {
        self.bar.region = [-1; 5];
        self.bar.stale = true;
        self.bar.edge = self.st.bar.edge;
        let (x, y) = self.bar.origin();
        let (a, deep) = (self.bar.screen.area, (self.bar.deep() * self.bar.screen.scale).round() as i32);
        let (w, h) = if self.bar.edge.side() { (deep, a.bottom - a.top) } else { (a.right - a.left, deep) };
        unsafe { let _ = SetWindowPos(self.bar.window, HWND_TOPMOST, x as i32, y as i32, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW); }
    }

    /// Takes the bar to another edge of the screen. There it comes in from outside.
    pub fn move_bar(&mut self, edge: Edge) {
        if self.st.bar.edge == edge { return }
        self.st.bar.edge = edge;
        self.close_peek();
        self.close_start();
        self.panel.leave_bar();
        for b in self.bars_mut() {
            b.gone.jump(1.0);
            b.pieces.clear();
            b.tip.2.jump(0.0);
            (b.hover, b.over, b.room.0, b.wave_at) = (None, false, 0, None);
            if let Some(l) = &mut b.wave { l.clear() }
            if let Some(l) = &mut b.song { l.clear() }
        }
        self.free_strip();
        self.place_bar();
        self.place_isle();
        self.look_around();
    }

    /// The taskbar of Windows gives its place away while the bar is at another edge.
    fn free_strip(&mut self) {
        if !self.st.bar.on || !self.bar.ready || !tasks::free_strip(Some(self.st.bar.edge)) { return }
        // Explorer needs a moment for that, and everything it was asked for before counted from the old place.
        for ms in [500, 1_500] { self.after(ms, act(|a| for b in a.bars() { if b.ready && b.room.0 > 0 { tasks::reserve(b.window.0 as isize, b.room.1, b.edge, b.room.0) } })) }
    }

    pub fn pinned(&mut self, pins: Vec<index::App>) {
        if self.st.pins.is_none() { self.st.pins = Some(pins) }
        self.sort_windows();
    }

    /// Finds out which windows are open and which apps they belong to.
    pub fn windows_came(&mut self, list: Vec<Win>) {
        for b in self.bars_mut() { (b.wins, b.told) = (list.clone(), true) }
        self.sort_windows();
    }

    /// Puts the windows to their apps.
    pub fn sort_windows(&mut self) { self.each_bar(|a| { a.sort_bar(); false }); }

    fn sort_bar(&mut self) {
        if !self.st.bar.on || !self.bar.told || self.find.apps.is_empty() { return }
        let App { bar, st, find, screens, .. } = self;
        // What was pinned in Windows becomes the same app as in the Start menu.
        if let Some(pins) = &mut st.pins {
            for p in pins.iter_mut().filter(|p| p.path.to_lowercase().ends_with(".lnk")) {
                if let Some(a) = find.apps.iter().find(|a| a.name == p.name).or_else(|| find.apps.iter().find(|a| !p.exe.is_empty() && a.exe.eq_ignore_ascii_case(&p.exe))) { *p = a.clone() }
            }
        }
        let mut open: Vec<(index::App, Vec<isize>)> = Vec::new();
        for w in &bar.wins {
            let app = tasks::owner(&w.badge, &w.title, &find.apps);
            match open.iter_mut().find(|o| o.0.path == app.path) { Some(o) => o.1.push(w.window), None => open.push((app, vec![w.window])) }
        }
        let mut next: Vec<(index::App, Vec<isize>, bool)> = Vec::new();
        for p in st.pins.iter().flatten() {
            let wins = open.iter().position(|o| o.0.path == p.path).map(|i| open.remove(i).1).unwrap_or_default();
            next.push((p.clone(), wins, true));
        }
        // The rest keeps the order it had.
        open.sort_by_key(|o| bar.items.iter().position(|i| i.app.path == o.0.path).unwrap_or(usize::MAX));
        next.extend(open.into_iter().map(|(a, w)| (a, w, false)));
        let same = next.len() == bar.items.len() && next.iter().zip(&bar.items).all(|(n, i)| n.0.path == i.app.path && n.1 == i.wins && n.2 == i.pinned);
        let n = next.len() as f32;
        let first = bar.items.is_empty();
        bar.items = next.into_iter().enumerate().map(|(i, (app, wins, pinned))| {
            let to = i as f32 - (n - 1.0) / 2.0;
            let (mut at, mut grow) = match bar.items.iter().find(|o| o.app.path == app.path) {
                Some(o) => (o.at, o.grow),
                None => (Spring::new(to, FOLLOW), Spring::new(if first { 1.0 } else { 0.0 }, POP)),
            };
            (at.goal, grow.goal) = (to, 1.0);
            Item { app, wins, pinned, at, grow }
        }).collect();
        let asks: Vec<String> = bar.items.iter().map(|i| i.app.path.clone()).filter(|p| !bar.icons.contains_key(p)).collect();
        for p in &asks { bar.icons.insert(p.clone(), None); }
        if !asks.is_empty() { index::icons(asks, (32.0 * screens.iter().map(|s| s.scale).fold(1.0, f32::max)).round() as i32) }
        let there: HashSet<isize> = bar.wins.iter().map(|w| w.window).collect();
        bar.calls.retain(|w| there.contains(w));
        bar.stale |= !same;
        self.bar_front(self.bar.front);
        // An open peek follows.
        if self.bar.peek.up.goal > 0.0 {
            match self.bar.items.iter().find(|i| i.app.path == self.bar.peek.path && !i.wins.is_empty()) {
                Some(i) => if i.wins != self.bar.peek.wins { let path = i.app.path.clone(); self.open_peek(&path) },
                None => self.close_peek(),
            }
        }
    }

    pub fn bar_icon(&mut self, path: &str, icon: &Option<Picture>) {
        if !self.bars().any(|b| b.icons.contains_key(path)) { return }
        let made = icon.as_ref().and_then(|(w, h, pixels)| self.gpu.bitmap(*w, *h, pixels).ok());
        for b in self.bars_mut() { b.icons.insert(path.into(), made.clone()); b.stale = true }
    }

    /// The glass goes to the app in front.
    pub fn bar_front(&mut self, window: isize) { for b in self.bars_mut() { b.front(window) } }
}

impl Bar {
    fn front(&mut self, window: isize) {
        let b = self;
        if b.wins.iter().any(|w| w.window == window) { b.stale |= b.calls.remove(&window); }
        let before = (b.front, b.lit.goal, b.glide.goal());
        b.front = window;
        match b.items.iter().find(|i| i.wins.contains(&window)) {
            Some(i) => {
                if b.lit.goal == 0.0 && b.lit.at < 0.05 { b.glide.jump(i.at.goal) } else { b.glide.go(i.at.goal) }
                b.lit.goal = 1.0;
            }
            None => b.lit.goal = 0.0,
        }
        b.stale |= before != (b.front, b.lit.goal, b.glide.goal());
    }
}

impl App {
    pub fn bar_calls(&mut self, window: isize) {
        for b in self.bars_mut() { if window != b.front { b.calls.insert(window); b.stale = true } }
    }

    fn act_on(&mut self, spot: Spot, middle: bool) {
        let s = self.bar.screen.scale;
        if self.arranging() { return }
        self.bar.tip.2.goal = 0.0;
        let zone = self.bar.spots.iter().position(|x| *x == spot).map(|i| self.bar.zones[i].area).unwrap_or_default();
        let source = Some(self.bar.on_screen(zone.inset(4.0)));
        let part = match spot { Spot::Of(p) => p, Spot::App(_) => Part::Apps };
        match part {
            Part::Start => self.toggle_start(),
            Part::Search => { self.find.source = source; self.toggle_find() }
            Part::Task => { let one = if self.st.tasks.is_empty() { None } else { Some(0) }; self.panel.source = source; self.open(Page::Task(one)) }
            Part::Hidden => if self.bar.shut != Some(Page::Hidden) {
                let wide = crate::hidden::size().map_or(190.0 * s, |z| (z.0 as f32 + 20.0 * s).max(if crate::hidden::waits() { crate::panel::NAMES * s } else { 0.0 }));
                self.panel.source = source;
                self.open_beside(Page::Hidden, zone, wide / 2.0);
            },
            Part::Bell | Part::Clock => index::open("ms-actioncenter:"),
            Part::Net | Part::Sound | Part::Battery => if self.bar.shut != Some(Page::Quick) { status::ask(Ask::Look); self.panel.source = source; self.open_beside(Page::Quick, zone, 180.0 * s) }
            Part::Music if middle => crate::media::ask(crate::media::Ask::Next),
            // The cover stops and goes on, everything else opens the player.
            Part::Music if self.bar.cover => crate::media::ask(crate::media::Ask::Toggle),
            Part::Music => if self.bar.shut != Some(Page::Music) && self.song.is_some() { self.panel.source = source; self.open_beside(Page::Music, zone, crate::panel::PLAYER * s) },
            Part::Weather => { let id = self.st.widgets.iter().find(|w| w.kind == Kind::Weather).map_or(0, |w| w.id); self.panel.source = source; self.open(Page::City(if self.st.place.is_some() { 0 } else { id })) }
            Part::Chip => index::open("taskmgr.exe"),
            Part::Keys => { tasks::next_language(self.bar.front); self.after(120, act(|a| a.bar.hear_keys())) }
            Part::Views => self.toggle_over(),
            Part::Desktop => self.show_desktop(),
            Part::Snip => index::open("ms-screenclip:"),
            Part::Files => index::open("shell:Downloads"),
            Part::Trash => index::open("shell:RecycleBinFolder"),
            Part::Settings => { self.panel.source = source; self.open(Page::Settings) }
            Part::Power => if self.bar.shut != Some(Page::Power) { self.panel.source = source; self.open_beside(Page::Power, zone, 125.0 * s) },
            Part::Apps => {
                let Spot::App(i) = spot else { return };
                let Some(item) = self.bar.items.get(i) else { return };
                let (path, wins) = (item.app.path.clone(), item.wins.clone());
                match wins.as_slice() {
                    _ if middle => index::open(&path),
                    [] => { self.st.opened(&path); index::open(&path) }
                    [one] => {
                        if *one == tasks::in_front(self.bar.front) { tasks::minimize(*one) } else { tasks::bring(*one) }
                        self.close_peek();
                    }
                    _ => self.open_peek(&path),
                }
            }
        }
    }

    /// A page that comes out of a place on the bar. It begins so many pixels before the middle of that.
    fn open_beside(&mut self, page: Page, zone: Rect, before: f32) {
        let (home, front) = (self.bar.on_screen(zone), self.bar.front_line());
        let (x, y) = home.middle();
        if self.bar.edge.side() { self.panel.next = Some((self.bar.edge, front, home)); return self.open_at(page, x as i32, y as i32) }
        self.open_at(page, (x - before) as i32, front as i32)
    }

    pub fn bar_mouse(&mut self, kind: Mouse, x: f32, y: f32) {
        let s = self.bar.screen.scale;
        let (wx, wy) = (x / s, y / s);
        let over = if kind == Mouse::Leave { None } else { hit(&self.bar.zones, wx, wy) };
        let spot = over.and_then(|i| self.bar.spots.get(i).copied());
        // From here on in the measures of the bar.
        let (x, y) = self.bar.edge.back(wx, wy, self.bar.deep());
        // The cover lies at the beginning of its part, and is as long as that is wide.
        let cover = spot == Some(Spot::Of(Part::Music)) && over.is_some_and(|z| { let a = self.bar.zones[z].area; if self.bar.edge.side() { wy < a.y + a.w } else { wx < a.x + a.h } });
        if cover != self.bar.cover { (self.bar.cover, self.bar.stale) = (cover, true) }
        match kind {
            Mouse::Move => {
                self.bar.over = true;
                if let Some(h) = &mut self.bar.hold {
                    h.now = (x, y);
                    h.moved |= (x - h.from.0).hypot(y - h.from.1) > 6.0;
                    if h.moved { self.carry_part() }
                    self.bar.stale = true;
                    return;
                }
                if let Some(d) = &mut self.bar.drag {
                    d.now = x;
                    d.moved |= (x - d.from).abs() > 8.0;
                    if d.moved { self.bar.stale = true; self.bar.press = None; self.reorder() }
                    return;
                }
                if over != self.bar.hover {
                    self.bar.hover = over;
                    self.bar.stale = true;
                    self.hover_app(spot);
                }
            }
            Mouse::Leave => {
                self.bar.over = false;
                self.bar.left = Some(Instant::now());
                self.bar.hover = None;
                self.bar.stale = true;
                self.hover_app(None);
            }
            Mouse::Down => {
                self.bar.shut = self.panel.shown();
                if !self.arranging() { self.panel_away() }
                if spot != Some(Spot::Of(Part::Start)) { self.close_start() }
                self.bar.press = over;
                self.bar.pressed.jump(0.9);
                self.bar.stale = true;
                self.bar.held += 1;
                if let Some(z) = over.filter(|_| self.arranging()) { return self.take_part(z, x, y) }
                if let Some(Spot::Of(_)) = spot {
                    let turn = self.bar.held;
                    self.after(HOLD, act(move |a| if a.bar.held == turn && a.bar.press == over && a.panel.closed() { if let Some(z) = over { a.arrange_bar(); a.take_part(z, x, y) } }));
                }
                if let Some(Spot::App(i)) = spot { self.bar.drag = Some(Drag { path: self.bar.items[i].app.path.clone(), from: x, now: x, moved: false }) }
            }
            Mouse::Up => {
                self.bar.pressed.goal = 1.0;
                self.bar.stale = true;
                let was = self.bar.press.take();
                self.bar.held += 1;
                if self.bar.hold.is_some() { return self.lay_part() }
                if self.bar.drag.take().is_some_and(|d| d.moved) { return self.keep_order() }
                if let Some(spot) = spot.filter(|_| over == was) { self.act_on(spot, false) }
            }
            Mouse::Middle => match spot {
                Some(spot @ (Spot::App(_) | Spot::Of(Part::Music))) => self.act_on(spot, true),
                Some(Spot::Of(Part::Sound)) => { self.sound.1 = !self.sound.1; status::ask(Ask::Mute(self.sound.1)); self.bar.stale = true }
                _ => {}
            },
            Mouse::Right => {
                self.close_peek();
                self.close_start();
                let point = rect(wx, wy, 0.0, 0.0);
                match spot {
                    Some(Spot::App(i)) => { self.panel.source = over.map(|z| self.bar.on_screen(self.bar.zones[z].area.inset(4.0))); self.bar.chosen = self.bar.items[i].app.path.clone(); self.open_beside(Page::App, point, 60.0 * s) }
                    _ => { self.bar.chosen_part = match spot { Some(Spot::Of(p)) => Some(p), _ => None }; self.panel.source = Some(self.bar.on_screen(self.bar.out(rect(x - 14.0, self.bar.deep() - self.bar.high / 2.0 - 14.0 - if self.bar.tall.goal > 0.5 { 0.0 } else { self.bar.lift }, 28.0, 28.0)))); self.open_beside(Page::Menu(None), point, 0.0) }
                }
            }
        }
    }

    pub fn bar_wheel(&mut self, by: f32) {
        if !matches!(self.bar.hover.and_then(|i| self.bar.spots.get(i)), Some(Spot::Of(Part::Sound | Part::Net | Part::Battery | Part::Clock))) { return }
        self.sound.0 = (self.sound.0 + by * 0.04).clamp(0.0, 1.0);
        status::ask(Ask::Volume(self.sound.0));
        self.bar.stale = true;
        self.flash(crate::isle::Show::Sound, 1500);
    }

    pub fn arranging(&self) -> bool { self.panel.shown() == Some(Page::Parts) }

    /// The parts of the bar can be moved while a small page above it says how.
    pub fn arrange_bar(&mut self) {
        self.close_peek();
        self.close_start();
        self.bar.stale = true;
        let b = &self.bar;
        let zone = b.out(rect(b.whole() / 2.0 - 14.0, b.deep() - b.lift - b.high / 2.0 - 14.0, 28.0, 28.0));
        self.panel.source = Some(b.on_screen(zone));
        self.open_beside(Page::Parts, zone, 220.0 * self.bar.screen.scale);
    }

    fn take_part(&mut self, zone: usize, x: f32, y: f32) {
        let part = match self.bar.spots.get(zone) { Some(Spot::Of(p)) => *p, Some(Spot::App(_)) => Part::Apps, None => return };
        let grip = x - self.bar.pieces.get(&part).map_or(x, |p| p.x + p.off.at);
        self.bar.hold = Some(Hold { part, from: (x, y), now: (x, y), grip, moved: false });
        self.bar.press = None;
        self.bar.pressed.goal = 1.0;
        self.bar.stale = true;
    }

    /// A part that comes from somewhere else follows the pointer along the bar, in pixels of the screen.
    pub fn steer_part(&mut self, part: Part, x: f32, y: f32) {
        let (o, s) = (self.bar.on_screen(Rect::default()), self.bar.screen.scale);
        let now = self.bar.edge.back((x - o.x) / s, (y - o.y) / s, self.bar.deep());
        let grip = self.bar.pieces.get(&part).map_or(0.0, |p| p.w / 2.0);
        self.bar.hold = Some(Hold { part, from: now, now, grip, moved: true });
        self.bar.stale = true;
        self.carry_part();
    }

    /// It left the bar again.
    pub fn forget_part(&mut self) { self.bar.hold = None; self.bar.arranged() }

    /// The part in the hand goes where the pointer is, and the others make room.
    fn carry_part(&mut self) {
        let Some(h) = &self.bar.hold else { return };
        let (part, x) = (h.part, h.now.0);
        let width = |p: &Part| self.bar.pieces.get(p).map_or(0.0, |x| x.w);
        let rest = [0, 1, 2].map(|n: usize| self.st.bar.parts[n].iter().filter(|p| **p != part && width(p) > 0.0).map(|p| (*p, width(p))).collect::<Vec<_>>());
        let (side, at) = aim(&rest, self.bar.ends.0, self.bar.ends.1, x - h.grip + width(&part) / 2.0);
        // Parts that show nothing right now still have a place in the order.
        let before = at.checked_sub(1).map(|i| rest[side][i].0);
        let mut next = self.st.bar.parts.clone();
        for s in &mut next { s.retain(|p| *p != part) }
        let at = before.map_or(0, |b| next[side].iter().position(|p| *p == b).map_or(0, |i| i + 1));
        next[side].insert(at, part);
        if next != self.st.bar.parts { self.st.bar.parts = next; self.bar.arranged() }
    }

    pub fn lay_part(&mut self) {
        let Some(h) = self.bar.hold.take() else { return };
        if h.moved && h.now.1 < self.bar.deep() - self.bar.lift - self.bar.high - 34.0 { self.st.bar.take(h.part) }
        // From the hand it flows into its place.
        if let Some(p) = self.bar.pieces.get_mut(&h.part) { p.x = h.now.0 - h.grip; p.off.jump(0.0) }
        self.bar.arranged();
    }

    /// The mouse was taken away while an app was held.
    pub fn bar_lost(&mut self) {
        if self.bar.hold.is_some() { self.lay_part() }
        self.bar.held += 1;
        if self.bar.drag.take().is_some_and(|d| d.moved) { self.keep_order() }
        if self.bar.press.take().is_some() { self.bar.pressed.goal = 1.0; self.bar.stale = true }
    }

    /// While an app is dragged, the others make room.
    fn reorder(&mut self) {
        let b = &mut self.bar;
        let slot = b.slot;
        let Some(d) = &b.drag else { return };
        let Some(i) = b.items.iter().position(|i| i.app.path == d.path) else { return };
        let n = b.items.len();
        let middle = b.home;
        let to = (((d.now - middle) / slot + (n as f32 - 1.0) / 2.0).round().max(0.0) as usize).min(n - 1);
        if to == i { return }
        let item = b.items.remove(i);
        b.items.insert(to, item);
        for (k, item) in b.items.iter_mut().enumerate() { item.at.goal = k as f32 - (n as f32 - 1.0) / 2.0 }
        let front = b.front;
        self.bar_front(front);
    }

    /// What was dropped among the pinned apps is pinned too.
    fn keep_order(&mut self) {
        let last = self.bar.items.iter().rposition(|i| i.pinned).unwrap_or(0);
        for i in &mut self.bar.items[..last] { i.pinned = true }
        self.st.pins = Some(self.bar.items.iter().filter(|i| i.pinned).map(|i| i.app.clone()).collect());
        self.sort_windows();
    }

    pub fn chosen_app(&self) -> Option<(index::App, Vec<isize>, bool)> { self.bar.items.iter().find(|i| i.app.path == self.bar.chosen).map(|i| (i.app.clone(), i.wins.clone(), i.pinned)) }

    pub fn pin(&mut self, on: bool) {
        let Some((app, ..)) = self.chosen_app() else { return };
        self.pin_app(&app, on);
    }

    pub fn pin_app(&mut self, app: &index::App, on: bool) {
        let pins = self.st.pins.get_or_insert_with(Vec::new);
        if on { pins.push(app.clone()) } else { pins.retain(|p| p.path != app.path) }
        self.sort_windows();
    }
}

/// Not less than [least], and gently so: it slows down over the last 30 dp.
fn ease(v: f32, least: f32) -> f32 {
    let near = (30.0 - (v - least).abs()).max(0.0);
    v.max(least) + near * near / 120.0
}

/// The colour that was chosen for the battery, deep enough for white words on it.
pub fn shade(chosen: u8, accent: Color) -> Color {
    let mut c = match chosen { 0 => accent, 2 => CHARGES, _ => return white(1.0) };
    while luminance(c) > 0.42 { c = Color { r: c.r * 0.95, g: c.g * 0.95, b: c.b * 0.95, a: c.a } }
    // One that is nearly black would not look full.
    while luminance(c) < 0.12 { c = Color { r: c.r + (1.0 - c.r) * 0.06, g: c.g + (1.0 - c.g) * 0.06, b: c.b + (1.0 - c.b) * 0.06, a: c.a } }
    c
}

/// A battery that fills up, with its number on it. The bolt says that it is charging.
pub fn cell(p: &mut Painter, x: f32, y: f32, left: u8, plugged: bool, percent: bool, colour: Color) {
    let style = Style(15.5, 750.0, -0.03, 1.2);
    let text = left.to_string();
    let (bolt, wide) = (if plugged { 9.0 } else { 0.0 }, if percent { p.gpu.measure(&text, style, 50.0, 1).0 } else { 0.0 });
    let (w, h) = if percent { ((wide + bolt + 10.0).max(35.0), 20.0) } else { (31.0, 16.0) };
    let shell = rect(x - w / 2.0 - 2.0, y - h / 2.0, w, h);
    let round = h * 0.36;
    let full = if left <= 20 && !plugged { LOW } else { colour };
    // The tip is a round end of its own.
    let tip = rect(shell.right() + 1.5, y - h * 0.19, 2.6, h * 0.38);
    p.clipped(tip, |p| p.fill(rect(tip.x - 4.0, tip.y, tip.w + 4.0, tip.h), 2.6, white(0.4)));
    p.fill(shell, round, white(0.34));
    let to = shell.x + w * (left as f32 / 100.0).clamp(0.07, 1.0);
    p.clipped(rect(shell.x, shell.y, to - shell.x, h), |p| p.fill(shell, round, full));
    let from = shell.middle().0 - (wide + bolt) / 2.0;
    let write = |p: &mut Painter, c: Color| {
        if percent { p.text(&text, from, y - style.high() / 2.0, wide + 4.0, style, c, Side::Left, 1); }
        if plugged { let size = h * 0.92; p.icon(signs::BOLT, from + wide + bolt / 2.0 - size / 2.0 + 0.3, y - size / 2.0, size, c) }
    };
    // Dark on white, white on everything else.
    let ink = if luminance(full) > 0.6 { rgb(NIGHT, 1.0) } else { white(1.0) };
    p.clipped(rect(shell.x, shell.y - 2.0, to - shell.x, h + 4.0), |p| write(p, ink));
    p.clipped(rect(to, shell.y - 2.0, shell.right() - to + 1.0, h + 4.0), |p| write(p, white(1.0)));
}

fn mix(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }

impl App {
    pub fn bar_frame(&mut self, seconds: f32) -> bool {
        // It stays while something of it is in use.
        let used = self.bar.over || self.bar.left.is_some_and(|l| l.elapsed() < Duration::from_millis(400)) || self.bar.drag.is_some() || self.bar.peek.up.goal > 0.0 || self.panel.beside_bar() && self.panel.of == self.bar.who || self.start.open && self.start.of == self.bar.who;
        let shown = self.st.bar.on && self.bar.ready && !self.bar.ground.fullscreen && (!self.st.bar.hides || used || self.calm());
        // A height that is still being chosen would move every maximized window along with it.
        if !self.panel.sliding() || self.bar.region == [-1; 5] { (self.bar.high, self.bar.lift) = (self.st.bar.high, self.st.bar.lift) }
        // Over a maximized window it grows to the full width, unless it should stay as it is.
        let full = self.bar.ground.full() && self.st.bar.grows;
        if self.bar.tall.goal != full as i32 as f32 {
            self.bar.grown.go(full as i32 as f32);
            self.bar.tall.goal = full as i32 as f32;
        }
        // An island below it moves along, also when the bar has only just come or gets another height.
        if self.bar.who == Who::Bar && self.isle.under != self.bar.below() { self.place_isle() }
        // Maximized windows end above it, unless it hides itself.
        let deep = self.bar.high + if self.st.bar.grows || self.bar.lift == 0.0 { 0.0 } else { 2.0 * self.bar.lift };
        let room = if self.st.bar.on && self.bar.ready && !self.st.bar.hides { ((deep * self.bar.screen.scale).round() as i32, self.bar.screen.area) } else { (0, self.bar.room.1) };
        if room != self.bar.room {
            self.bar.room = room;
            if room.0 > 0 { tasks::reserve(self.bar.window.0 as isize, room.1, self.bar.edge, room.0) } else { tasks::release(self.bar.window.0 as isize) }
        }
        let arranging = self.arranging();
        let forecast = self.st.place.as_ref().or(self.st.widgets.iter().find_map(|w| w.place.as_ref())).and_then(|p| self.weather.iter().find(|f| f.place == *p));
        let who = self.bar.who;
        let other = self.panel.body().filter(|_| self.panel.of == who).or(self.start.body().filter(|_| self.start.of == who)).or(self.bar.peek.body(self.bar.screen.scale)).filter(|o| o.1 > 0.5);
        let App { bar: b, gpu, scene, behind, st, sound, status, song, pulse, desk, wave: news, .. } = self;
        let scene = seen(behind, scene, who);
        let bends = scene.look.glass == Glass::Liquid && scene.look.through && crate::eyes::SEES.load(std::sync::atomic::Ordering::Relaxed);
        b.gone.goal = if shown { 0.0 } else { 1.0 };
        if !st.bar.on && b.gone.at == 1.0 {
            if b.region != [0; 5] {
                b.region = [0; 5];
                if let Some(l) = &mut b.layer { l.clear() }
                unsafe { let _ = ShowWindow(b.window, SW_HIDE); }
            }
            return false;
        }
        b.mist.goal = if b.ground.covered && !b.ground.full() && !bends { 1.0 } else { 0.0 };
        let mut moving = b.grown.step(seconds) | b.tall.step(seconds) | b.wide.step(seconds) | b.gone.step(seconds) | b.mist.step(seconds) | b.glide.step(seconds) | b.lit.step(seconds) | b.pressed.step(seconds) | b.tip.2.step(seconds);
        for i in &mut b.items { moving |= i.at.step(seconds) | i.grow.step(seconds) }
        for p in b.pieces.values_mut() { moving |= p.off.step(seconds) | p.grow.step(seconds) }
        // While something moved the whole window took clicks. Once all is still, it has to give them back.
        let open = b.wide_open && other.is_none();
        let dull = std::mem::take(&mut b.dull);
        if !moving && !b.stale && !open && (!dull || b.layer.as_mut().is_none_or(|l| gpu.glaze(l, scene, None))) { return false }
        b.stale = false;

        let s = b.screen.scale;
        let origin = b.origin();
        // Everything is laid out in the measures of the bar, and [out] says where that is on its window.
        let (edge, deep, wide) = (b.edge, b.deep(), b.whole());
        let side = edge.side();
        let out = |r: Rect| edge.out(r, deep);
        let window = out(rect(0.0, 0.0, wide, deep));
        let (pw, ph) = ((window.w * s).round(), (window.h * s).round());
        let (f, t) = (b.grown.to(), b.tall.at.clamp(-0.1, 1.1));
        // Like a drop: the ends run ahead, and what grows wider gets thinner meanwhile.
        let squeeze = 1.0 - 0.2 * (f.clamp(0.0, 1.0) * std::f32::consts::PI).sin().powi(2);
        let (high, lift) = (b.high, b.lift);
        let h = high * squeeze;
        let w = mix(b.wide.at, wide + 60.0, f);
        let y = deep - mix(lift, 0.0, t) - h + b.gone.at * (high + lift + 6.0);
        let body = rect((wide - w) / 2.0, y, w, h);
        let pad = 5.0;
        let d = (h - 2.0 * pad).max(8.0);
        // The buttons at the ends slow down before the edge of the screen, while the glass goes on.
        let left = ease(body.x, 4.0) + pad;
        let right = wide - left;
        let accent = scene.accent;
        let light = bright(accent);

        // How wide each part is. Parts with nothing to show have no width.
        let time = day::local();
        let whole = st.widgets.iter().find_map(|w| w.whole).unwrap_or_else(whole_day);
        let clock = format!("{}:{:02}", day::hour(time.wHour, whole), time.wMinute) + &if st.bar.seconds { format!(":{:02}", time.wSecond) } else { String::new() } + if whole { "" } else if time.wHour < 12 { " am" } else { " pm" };
        let date = day::short(&time);
        let dated = st.bar.date && high >= 48.0 && !side;
        let clock_wide = gpu.measure(&clock, TIME, 200.0, 1).0.max(if dated { gpu.measure(&date, DATE, 200.0, 1).0 } else { 0.0 });
        let task = st.tasks.first().map_or(if arranging { "The one task" } else { "" }, |t| t.now());
        let rest = if b.second > 0 { day::left(b.second * 1000) } else { String::new() };
        let rest_wide = if rest.is_empty() { 0.0 } else { gpu.measure("00:00", WORDS, 99.0, 1).0.max(gpu.measure(&rest, WORDS, 99.0, 1).0) };
        let named = if task.is_empty() { 0.0 } else { gpu.measure(task, WORDS, 230.0, 1).0.min(230.0) };
        let title = song.as_ref().map_or(if arranging { "Music" } else { "" }, |s| s.title.as_str());
        let degrees = forecast.map(|f| format!("{}°", (if st.widgets.iter().any(|w| w.fahrenheit) { f.now.temp * 1.8 + 32.0 } else { f.now.temp }).round() as i32)).unwrap_or_default();
        let busy = format!("{}%", pulse.cpu);
        // At the sides the parts are as wide as the bar, and this is how tall they are.
        let hour = day::hour(time.wHour, whole).to_string();
        let wide_of = |p: Part| if side { match p {
            Part::Task => if named + rest_wide == 0.0 { 0.0 } else if rest.is_empty() { d } else { d + 12.0 },
            Part::Music => if title.is_empty() { 0.0 } else { d + 20.0 },
            Part::Battery => if status.battery.is_none() { 0.0 } else { 30.0 },
            Part::Clock => 2.0 * HOURS.high() + 6.0,
            Part::Weather => if degrees.is_empty() { 32.0 } else { 46.0 },
            Part::Chip => 46.0,
            Part::Keys => 28.0,
            Part::Apps => 0.0,
            p if shape(p) == Shape::Shared => 32.0,
            _ => d,
        } } else { match p {
            Part::Task => if named + rest_wide == 0.0 { 0.0 } else { named + rest_wide + if named * rest_wide > 0.0 { 14.0 } else { 0.0 } + 40.0 },
            Part::Music => if title.is_empty() { 0.0 } else { gpu.measure(title, WORDS, 170.0, 1).0.min(170.0) + d + 22.0 },
            Part::Battery => if status.battery.is_none() { 0.0 } else if st.bar.percent { 58.0 } else { 44.0 },
            Part::Clock => clock_wide + 16.0,
            Part::Weather => if degrees.is_empty() { 34.0 } else { gpu.measure(&degrees, WORDS, 90.0, 1).0 + 42.0 },
            Part::Chip => gpu.measure("88%", WORDS, 90.0, 1).0 + 40.0,
            Part::Keys => 38.0,
            Part::Apps => 0.0,
            p if shape(p) == Shape::Shared => 34.0,
            _ => d,
        } };
        let n = b.items.len() as f32;
        let mut sides: Side3 = [0, 1, 2].map(|k: usize| st.bar.parts[k].iter().map(|p| (*p, wide_of(*p))).filter(|p| p.1 > 0.0 || p.0 == Part::Apps && n > 0.0).collect());
        let others = [long(&sides[0]), long(&sides[1]), long(&sides[2])];
        // Many apps move closer together, so they never reach the parts beside them.
        let most = wide - 32.0 - 2.0 * pad;
        let slot = if n == 0.0 { st.bar.slot } else { st.bar.slot.min((most - others.iter().sum::<f32>() - 6.0 * GAP) / n).max(30.0) };
        for p in sides.iter_mut().flatten().filter(|p| p.0 == Part::Apps) { p.1 = n * slot }
        let all = [long(&sides[0]), long(&sides[1]), long(&sides[2])];
        let need = if all[1] > 0.0 { 2.0 * all[0].max(all[2]) + all[1] + 4.0 * GAP } else { all[0] + all[2] + 2.0 * GAP } + 2.0 * pad;
        let goal = need.max(wide * st.bar.long).min(if st.bar.long > 0.99 && lift < 1.0 { wide } else { wide - 32.0 });
        if b.wide.goal != goal {
            // The first time it is simply there.
            if b.region == [-1; 5] && b.gone.at > 0.99 { b.wide.jump(goal) } else { b.wide.goal = goal }
            b.stale = true;
            moving = true;
        }

        // Where each part stands. After a change it flows there from where it was.
        let places = lay(&sides, left, right);
        for (part, x, w) in &places {
            let new = !b.pieces.contains_key(part);
            let first = b.region == [-1; 5];
            let piece = b.pieces.entry(*part).or_insert_with(|| Piece { off: Spring::far(0.0, FOLLOW), grow: Spring::new(if first { 1.0 } else { 0.0 }, POP), x: *x, w: *w });
            if b.moved && !new { piece.off.at += piece.x - x }
            (piece.off.goal, piece.grow.goal, piece.x, piece.w) = (0.0, 1.0, *x, *w);
            if piece.off.moving() || piece.grow.moving() { moving = true; b.stale = true }
        }
        b.moved = false;
        b.pieces.retain(|p, _| places.iter().any(|x| x.0 == *p));
        b.ends = (left, right);
        (b.slot, b.home) = (slot, places.iter().find(|p| p.0 == Part::Apps).map_or(wide / 2.0, |p| p.1 + p.2 / 2.0 + b.pieces[&Part::Apps].off.at));

        let soft = b.mist.at.clamp(0.0, 1.0);
        let (hover, press) = (b.hover, b.press.map(|i| (i, b.pressed.at)));
        let mut wave = None;
        // At the sides there is no room for words, so they come out while the pointer is there.
        let about = b.hover.and_then(|z| Some((b.spots.get(z)?, b.zones.get(z)?.area.middle().1))).filter(|_| side && b.over && !arranging && b.press.is_none() && other.is_none());
        let words = match about {
            Some((Spot::Of(Part::Music), _)) => match song.as_ref() { Some(s) if s.artist.is_empty() => s.title.clone(), Some(s) => format!("{} - {}", s.title, s.artist), None => String::new() },
            Some((Spot::Of(Part::Task), _)) => task.into(),
            Some((Spot::Of(Part::Clock), _)) => date.clone(),
            Some((Spot::App(i), _)) => b.items.get(*i).filter(|i| i.wins.is_empty() || !st.bar.previews).map(|i| i.app.name.clone()).unwrap_or_default(),
            _ => String::new(),
        };
        let shows = if words.is_empty() { 0.0 } else { 1.0 };
        if b.tip.2.goal != shows { b.tip.2.goal = shows; moving = true; b.stale = true }
        if let (Some((_, at)), false) = (about, words.is_empty()) { (b.tip.0, b.tip.1) = (at, words) }
        let (spoken, said, tip) = (b.tip.0, b.tip.1.clone(), b.tip.2);
        let mut told = [0; 4];
        let (mut zones, mut spots) = (Vec::new(), Vec::new());
        let Some(layer) = &mut b.layer else { return false };
        let nothing: crate::ui::Act = act(|_| {});
        let cover = b.cover;
        let tune_on = |p: &mut Painter, area: Rect| {
            let (line, d) = (area.middle().1, area.w.min(area.h));
            let disc = rect(area.x + 4.0, area.y + 4.0, d - 8.0, d - 8.0);
            match &desk.cover { Some(c) => p.photo(c, disc, disc.w / 2.0), None => { p.fill(disc, disc.w / 2.0, white(0.12)); p.icon(signs::MUSIC, disc.x + disc.w * 0.25, disc.y + disc.w * 0.25, disc.w * 0.5, white(1.0)) } }
            let paused = song.as_ref().is_some_and(|s| !s.playing);
            if paused || cover { p.fill(disc, disc.w / 2.0, rgb(SCRIM, 0.5)); p.icon(if paused { signs::PLAY } else { signs::PAUSE }, disc.x + disc.w * 0.22, disc.y + disc.w * 0.22, disc.w * 0.56, white(1.0)) }
            if !side { p.text(title, disc.right() + 8.0, line - WORDS.high() / 2.0, area.right() - disc.right() - 20.0, WORDS, white(if paused { 0.7 } else { 1.0 }), Side::Left, 1); }
        };
        let _ = gpu.paint(layer, pw as u32, ph as u32, origin, s, scene, |p| {
            // Over a maximized window it has no line around it, only light that gathers at its edge.
            p.line = 1.0 - t.clamp(0.0, 1.0);
            // What stands out above it is drawn by the panel.
            p.upper = Some(edge.way());
            let glass = out(body);
            let mine = Body { r: glass, round: h / 2.0, soft, dark: 0.0 };
            let theirs = other.map(|(o, melt)| (Body { r: rect((o.r.x - origin.0) / s, (o.r.y - origin.1) / s, o.r.w / s, o.r.h / s), round: o.round / s, ..o }, melt));
            // Up to the same pixel where the glass of the other one ends.
            let all = rect(0.0, 0.0, pw / s, ph / s);
            let own = if theirs.is_none() { all } else { match edge {
                Edge::Bottom => { let y = (glass.y * s).floor() / s; rect(0.0, y, all.w, all.h - y) }
                Edge::Top => rect(0.0, 0.0, all.w, (glass.bottom() * s).ceil() / s),
                Edge::Left => rect(0.0, 0.0, (glass.right() * s).ceil() / s, all.h),
                Edge::Right => { let x = (glass.x * s).floor() / s; rect(x, 0.0, all.w - x, all.h) }
            } };
            p.clipped(own, |p| p.melted(mine, theirs, NONE));
            p.upper = None;
            p.line = 1.0 - 0.7 * t.clamp(0.0, 1.0);
            let mut ui = Ui { p, zones: Vec::new(), hover, press, focus: None, accent };
            let line = y + h / 2.0;
            let top = y + pad;

            let held = b.hold.as_ref().filter(|h| h.moved);
            // Where a part is right now: in the hand, or on its way.
            let at = |part: Part| { let p = &b.pieces[&part]; held.filter(|h| h.part == part).map_or(p.x + p.off.at, |h| h.now.0 - h.grip) };
            // The shared pills lie below what is in them.
            let mut run: Option<(f32, f32)> = None;
            let mut runs = Vec::new();
            for side in &sides {
                for (part, w) in side {
                    let mine = shape(*part) == Shape::Shared && !held.is_some_and(|h| h.part == *part);
                    if !mine { if shape(*part) != Shape::Shared { runs.extend(run.take()) } continue }
                    let (from, to) = (at(*part) - SHARE, at(*part) + w + SHARE);
                    run = Some(run.map_or((from, to), |r| (r.0.min(from), r.1.max(to))));
                }
                runs.extend(run.take());
            }
            for (from, to) in runs { ui.p.glass(out(rect(from, top, to - from, d)), d / 2.0, Behind::Frost, NONE) }

            // The part in the hand lies above the others.
            let mut order: Vec<Part> = places.iter().map(|p| p.0).collect();
            order.sort_by_key(|p| held.is_some_and(|h| h.part == *p));
            for part in order {
                let (x, w) = (at(part), b.pieces[&part].w);
                let mine = held.filter(|h| h.part == part);
                // Far enough above the bar it is let go of.
                let away = mine.is_some_and(|h| h.now.1 < deep - lift - high - 34.0);
                let up = mine.map_or(0.0, |h| (h.now.1 - h.from.1).clamp(-(HIGH - high - lift), 6.0) * 0.8);
                // Away from the edge, whichever that is.
                let (ux, uy) = (edge.way().0 * up, edge.way().1 * up);
                let grown = b.pieces[&part].grow.at.max(0.0) * if mine.is_some() { 1.06 } else { 1.0 };
                let area = out(rect(x, top, w, d));
                let round = d / 2.0;
                ui.p.fade = if away { 0.35 } else { grown.clamp(0.0, 1.0) };
                if mine.is_some() && shape(part) == Shape::Shared { ui.p.shifted(ux, uy, |p| p.glass(area, round, Behind::Frost, white(0.18))) }
                if part == Part::Apps {
                    // The one in front lies in a drop of glass that flows from app to app.
                    let home = x + w / 2.0;
                    ui.p.shifted(ux, uy, |p| {
                        let mut ui = Ui { p, zones: std::mem::take(&mut ui.zones), hover, press, focus: None, accent };
                        if b.lit.at > 0.01 {
                            let (from, to) = (home + b.glide.from() * slot - slot / 2.0 - 2.0, home + b.glide.to() * slot + slot / 2.0 + 2.0);
                            let tall = thin(d, to - from, slot + 4.0);
                            let fade = ui.p.fade;
                            ui.p.fade = fade * b.lit.at.clamp(0.0, 1.0);
                            ui.p.glass(out(rect(from, line - tall / 2.0, to - from, tall)), tall / 2.0, Behind::Frost, white(0.26));
                            ui.p.fade = fade;
                        }
                        let size = st.bar.icon.min(slot - 8.0).min(d - 12.0);
                        for (i, item) in b.items.iter().enumerate() {
                            let dragged = b.drag.as_ref().filter(|d| d.moved && d.path == item.app.path);
                            let x = dragged.map_or(home + item.at.at * slot, |d| d.now);
                            let area = out(rect(x - slot / 2.0 + 1.0, top, slot - 2.0, d));
                            let (cx, cy) = area.middle();
                            spots.push(Spot::App(i));
                            ui.button(area, area.w.min(area.h) / 2.0, nothing.clone(), |p| {
                                let big = size * item.grow.at.max(0.0) * if dragged.is_some() { 1.15 } else { 1.0 };
                                let at = rect(cx - big / 2.0, cy - big / 2.0, big, big);
                                match b.icons.get(&item.app.path) { Some(Some(icon)) => p.glyph(icon, at), _ => p.icon(signs::WIDGET, at.x, at.y, big, SOFT) }
                                let calls = item.wins.iter().any(|w| b.calls.contains(w));
                                if !item.wins.is_empty() && !item.wins.contains(&b.front) && (st.bar.dots || calls) {
                                    let long = if item.wins.len() > 1 || calls { 10.0 } else { 4.0 };
                                    p.fill(out(rect(x - long / 2.0, top + d - 4.0, long, 4.0)), 2.0, { let c = if calls { CALLS } else { light }; alpha(c, c.a * item.grow.at.clamp(0.0, 1.0)) });
                                }
                            });
                        }
                        if arranging { ui.p.frame(out(rect(x - 4.0, top, w + 8.0, d)), d / 2.0, white(0.4), 1.4) }
                        zones = std::mem::take(&mut ui.zones);
                    });
                    ui.zones = std::mem::take(&mut zones);
                    ui.p.fade = 1.0;
                    continue;
                }
                let (cx, line) = area.middle();
                let (x, w) = (area.x, area.w);
                let wavy = |p: &Painter, s: &'static str, c| p.icon(s, cx - 11.0, line - 11.0, 22.0, c);
                // At the sides a sign with its number below.
                let below = |p: &Painter, sign: &'static str, text: &str| { p.icon(sign, cx - 10.0, line - 19.0, 20.0, white(1.0)); p.text(text, x, line + 3.0, w, UNDER, white(1.0), Side::Middle, 1); };
                let words = |p: &Painter, sign: &'static str, text: &str| { if side { return below(p, sign, text) } p.icon(sign, x + 6.0, line - 10.5, 21.0, white(1.0)); p.text(text, x + 32.0, line - WORDS.high() / 2.0, w - 34.0, WORDS, white(1.0), Side::Left, 1); };
                spots.push(Spot::Of(part));
                // In the shared pill all are equally high and round. The narrowest are circles.
                let tall = (d - 6.0).min(34.0);
                let click = if shape(part) != Shape::Shared { area } else if side { rect(cx - (d - 6.0) / 2.0, area.y, d - 6.0, area.h) } else { rect(x, line - tall / 2.0, w, tall) };
                let by = grown;
                ui.button(click, click.w.min(click.h) / 2.0, nothing.clone(), |p| p.zoomed(area, if by < 1.0 { 0.6 + 0.4 * by } else { by }, |p| p.shifted(ux, uy, |p| {
                    match part {
                        Part::Task if side => {
                            p.glass(area, round, Behind::Frost, NONE);
                            if rest.is_empty() { wavy(p, part.sign(), white(1.0)) } else { below(p, part.sign(), &rest) }
                        }
                        Part::Task => {
                            p.glass(area, round, Behind::Frost, NONE);
                            p.text(task, area.x + 20.0, line - WORDS.high() / 2.0, named + 1.0, WORDS, white(1.0), Side::Left, 1);
                            p.text(&rest, area.right() - 20.0 - rest_wide, line - WORDS.high() / 2.0, rest_wide + 1.0, WORDS, light, Side::Right, 1);
                        }
                        Part::Music => {
                            p.glass(area, round, Behind::Frost, NONE);
                            // With the sound behind them the cover and the title are drawn on top of that, see below.
                            if !title.is_empty() { wave = Some((area.moved(ux, uy), p.fade)) }
                            if st.bar.wave == 0 || title.is_empty() { tune_on(p, area) }
                        }
                        Part::Net => match &status.net {
                            Net::Cable => wavy(p, signs::CABLE, white(1.0)),
                            Net::Wifi(_, bars) => for (i, wave) in signs::WAVES.iter().enumerate() { wavy(p, wave, white(if i < *bars as usize { 1.0 } else { 0.35 })) },
                            Net::None => for wave in signs::WAVES { wavy(p, wave, white(0.35)) },
                        },
                        Part::Sound => wavy(p, if sound.1 || sound.0 < 0.005 { signs::MUTE } else if sound.0 < 0.4 { signs::QUIET } else { signs::SOUND }, white(1.0)),
                        Part::Battery => { let (left, plugged) = status.battery.unwrap_or((0, false)); cell(p, cx, line, left, plugged, st.bar.percent, shade(st.bar.cell, accent)) }
                        Part::Weather => match forecast { Some(f) => words(p, crate::weather::sign(f.now.code, f.now.day), &degrees), None => wavy(p, signs::WEATHER, white(1.0)) },
                        Part::Chip => words(p, signs::CHIP, &busy),
                        Part::Keys => { p.text(&b.keys, x, line - WORDS.high() / 2.0, w, WORDS, white(1.0), Side::Middle, 1); }
                        Part::Clock if side => {
                            p.text(&hour, x, line - HOURS.high(), w, HOURS, white(1.0), Side::Middle, 1);
                            p.text(&format!("{:02}", time.wMinute), x, line, w, HOURS, white(0.82), Side::Middle, 1);
                        }
                        Part::Clock => {
                            let tall = TIME.high() + if dated { DATE.high() } else { 0.0 };
                            p.text(&clock, x, line - tall / 2.0, w - 8.0, TIME, white(1.0), Side::Right, 1);
                            if dated { p.text(&date, x, line - tall / 2.0 + TIME.high(), w - 8.0, DATE, SOFT, Side::Right, 1); }
                        }
                        part if shape(part) == Shape::Shared => wavy(p, part.sign(), white(1.0)),
                        part => {
                            p.glass(area, round, Behind::Frost, NONE);
                            let size = d * 0.5;
                            p.icon(part.sign(), x + (w - size) / 2.0, line - size / 2.0, size, white(1.0));
                        }
                    }
                    if arranging { p.frame(click, click.w.min(click.h) / 2.0, white(0.4), 1.4) }
                })));
                // They can be clicked in all of their height.
                if let Some(z) = ui.zones.last_mut() { z.area = area }
                ui.p.fade = 1.0;
            }
            zones = ui.zones;
            // What it is, said beside an upright bar.
            if tip.at > 0.01 {
                let long = p.gpu.measure(&said, WORDS, ASIDE - high - lift - 60.0, 1).0.min(ASIDE - high - lift - 60.0);
                let (high, w) = (36.0, long + 32.0);
                let far = 10.0 * tip.at.clamp(0.0, 1.0);
                let r = rect(if edge == Edge::Left { glass.right() + far } else { glass.x - far - w }, (spoken - high / 2.0).clamp(4.0, wide - high - 4.0), w, high);
                p.fade = tip.at.clamp(0.0, 1.0);
                p.glass(r, high / 2.0, Behind::Frost, NONE);
                p.text(&said, r.x + 16.0, r.y + (high - WORDS.high()) / 2.0, long + 1.0, WORDS, white(1.0), Side::Left, 1);
                p.fade = 1.0;
                told = [(r.x * s) as i32, (r.y * s) as i32, (r.right() * s) as i32 + 1, (r.bottom() * s) as i32 + 1];
            }
        });
        let wave = wave.filter(|_| st.bar.wave > 0);
        news.stale |= b.wave_at != wave;
        b.wave_at = wave;
        match (wave, &mut b.song) {
            (Some((area, fade)), Some(layer)) => {
                let _ = gpu.paint(layer, (area.w * s).ceil() as u32, (area.h * s).ceil() as u32, (0.0, 0.0), s, scene, |p| tune_on(p, rect(0.0, 0.0, area.w, area.h)));
                layer.put((area.x * s).round(), (area.y * s).round());
                layer.fade(gpu, fade);
            }
            (_, layer) => if let Some(layer) = layer { layer.clear() },
        }
        crate::say::tell(b.who, 0, origin, s, || zones.iter().zip(&spots).enumerate().map(|(i, (z, spot))| Spot_ { area: z.area, zone: Some(i), is: Some((Says::Button, match spot {
            Spot::App(n) => { let item = &b.items[*n]; format!("{}{}{}", item.app.name, match item.wins.len() { 0 => String::new(), 1 => ", open".into(), n => format!(", {n} windows") }, if item.wins.contains(&b.front) { ", in front" } else { "" }) }
            Spot::Of(part) => part.name().into(),
        }, false)) }).collect());
        // Without a song nobody draws the wave again, so its last picture would stay.
        if wave.is_none() { if let Some(layer) = &mut b.wave { layer.clear() } }
        (b.zones, b.spots) = (zones, spots);
        b.glass = Body { r: b.on_screen(out(body)), round: h / 2.0 * s, soft, dark: 0.0 };

        // Only the bar itself takes clicks. When it hid itself, a thin line at the edge calls it back.
        let hidden = b.gone.goal > 0.5;
        let line = if st.bar.hides && !b.ground.fullscreen && st.bar.on { 2 } else { 0 };
        let within = |r: Rect, more: i32| { let r = out(r).times(s); [(r.x as i32 - more).max(0), (r.y as i32 - more).max(0), (r.right().ceil() as i32 + more).min(pw as i32), (r.bottom().ceil() as i32 + more).min(ph as i32), 0] };
        let now = if hidden {
            let mut r = within(rect(0.0, deep - line as f32 / s, wide, line as f32 / s), 0);
            r[4] = line;
            r
        } else if moving || other.is_some() {
            // At the sides the window is much wider than what moves.
            if side { within(rect(0.0, deep - HIGH, wide, HIGH), 0) } else { [-1, 0, 0, 0, 0] }
        } else { within(rect(body.x, body.y, body.w, deep - body.y), 2) };
        b.wide_open = !hidden && (moving || other.is_some());
        if (now != b.region || told != b.tip_at) && !(moving && hidden) {
            (b.region, b.tip_at) = (now, told);
            unsafe {
                let part = if now[0] < 0 { Default::default() } else { CreateRectRgn(now[0], now[1], now[2], now[3]) };
                if told != [0; 4] && now[0] >= 0 {
                    let more = CreateRectRgn(told[0], told[1], told[2], told[3]);
                    CombineRgn(part, part, more, RGN_OR);
                    let _ = DeleteObject(more);
                }
                SetWindowRgn(b.window, part, false);
            }
        }
        moving
    }

    /// Something from another program is dragged over the bar or a preview. Its app, or its window, comes to the front when it
    /// is held there for a moment, so that it can be let go in there.
    pub fn haul(&mut self, who: Who, at: Option<(f32, f32)>) {
        let first = !std::mem::replace(&mut self.haul.on, at.is_some());
        let (x, y) = at.unwrap_or_default();
        let kind = if at.is_some() { Mouse::Move } else { Mouse::Leave };
        if who.bar() {
            if at.is_none() && self.left_bar(who) { return }
            self.use_bar(who);
            if first { self.bar.hover = None }
            return self.bar_mouse(kind, x, y);
        }
        self.peek_mouse(who, kind, x, y);
        // The cross that closes a window counts as the rest of its card here.
        let p = &self.bar.peek;
        let card = if p.up.goal > 0.0 && at.is_some() { p.hover.and_then(|z| p.wins.get(z / 2).copied()) } else { None };
        if card == self.haul.card { return }
        self.haul.card = card;
        self.haul.turn += 1;
        let (Some(window), turn) = (card, self.haul.turn) else { return };
        self.after(HALT, act(move |a| if a.haul.on && a.haul.turn == turn { a.close_peek(); tasks::bring(window) }));
    }

    fn hover_app(&mut self, spot: Option<Spot>) {
        self.bar.peek.turn += 1;
        let turn = self.bar.peek.turn;
        // Between the apps it goes on as without anything in hand, so that the way up to the previews stays open.
        if let Some(item) = spot.filter(|_| self.haul.on).and_then(|s| match s { Spot::App(i) => self.bar.items.get(i), _ => None }) {
            let (path, wins) = (item.app.path.clone(), item.wins.clone());
            return self.after(HALT, act(move |a| if a.haul.on && a.bar.peek.turn == turn {
                match wins.as_slice() {
                    [] => a.close_peek(),
                    [one] => { a.close_peek(); tasks::bring(*one) }
                    // Which of them, the previews ask.
                    _ => a.open_peek(&path),
                }
            }));
        }
        let app = match spot { Some(Spot::App(i)) => self.bar.items.get(i).filter(|i| !i.wins.is_empty()).map(|i| i.app.path.clone()), _ => None };
        let open = self.bar.peek.up.goal > 0.0;
        match app {
            // While a program works nothing opens under its pointer.
            Some(path) if self.st.bar.previews && !self.calm() => self.after(if open { 60 } else { 350 }, act(move |a| if a.bar.peek.turn == turn && a.bar.over && a.panel.closed() && !a.start.open { a.open_peek(&path) })),
            _ if open => self.after(260, act(move |a| if a.bar.peek.turn == turn && !a.bar.peek.over { a.close_peek() })),
            // For a bar that hides itself.
            _ => self.after(420, act(|a| if a.st.bar.hides { a.bar.stale = true })),
        }
    }
}

// The peek.

const CARD: (f32, f32) = (208.0, 117.0);
const HEAD: f32 = 34.0;
const EDGE: f32 = 12.0;

impl Peek {
    /// Its glass as it is now, in pixels of the screen, and how far it reaches for the bar.
    fn body(&self, scale: f32) -> Option<(Body, f32)> {
        if self.up.at == 0.0 && self.up.goal == 0.0 { return None }
        let (r, up) = (self.drop.rect(), self.up.at.clamp(0.0, 1.0));
        Some((Body { r, round: (self.round * 52.0 * scale).min(r.w.min(r.h) / 2.0), soft: if self.clear { 0.0 } else { up }, dark: 0.3 * up }, self.drop.melt.at))
    }

    pub fn place(&self) -> Option<Rect> { (self.up.at > 0.0 || self.up.goal > 0.0).then_some(self.area) }
    pub fn windows(&self) -> [HWND; 2] { [self.window, self.shots] }

    fn drop_thumbs(&mut self) {
        self.shown = false;
        unsafe { let _ = ShowWindow(self.shots, SW_HIDE); }
        for t in self.thumbs.drain(..) { unsafe { let _ = DwmUnregisterThumbnail(t.0); } }
    }

    fn clear(&mut self) {
        self.drop_thumbs();
        self.up.jump(0.0);
        self.zones.clear();
        self.over = false;
        for l in [&mut self.glass, &mut self.layer].into_iter().flatten() { l.clear() }
        unsafe { let _ = ShowWindow(self.window, SW_HIDE); }
    }
}

impl App {
    fn open_peek(&mut self, path: &str) {
        let Some(i) = self.bar.items.iter().position(|i| i.app.path == path) else { return };
        let (s, area) = (self.bar.screen.scale, self.bar.screen.area);
        let zone = self.bar.spots.iter().position(|x| *x == Spot::App(i)).map(|z| self.bar.zones[z].area).unwrap_or_default();
        let home = self.bar.on_screen(zone.inset(4.0));
        let most = (((area.right - area.left) as f32 / s - 40.0 - if self.bar.edge.side() { self.bar.high + self.bar.lift + 8.0 } else { 0.0 }) / (CARD.0 + EDGE)) as usize;
        let wins: Vec<isize> = self.bar.items[i].wins.iter().copied().take(most.max(1)).collect();
        if wins.is_empty() { return }
        let (front, edge) = (self.bar.front_line(), self.bar.edge);
        let p = &mut self.bar.peek;
        p.drop_thumbs();
        let there = p.up.at > 0.0;
        (p.path, p.hover, p.stale) = (path.into(), None, true);
        let (w, h) = (((CARD.0 + EDGE) * wins.len() as f32 + EDGE) * s, (EDGE * 2.0 + HEAD + CARD.1) * s);
        let all = rect(area.left as f32, area.top as f32, (area.right - area.left) as f32, (area.bottom - area.top) as f32);
        let at = edge.front(front, home, w, h, all, 8.0);
        p.area = rect(at.x.round(), at.y.round(), w.round(), h.round());
        p.home = home;
        // From one app to the next the same drop flows on.
        if !there {
            p.drop.jump(home);
            p.stage.set(rect(area.left as f32, area.top as f32 + 1.0, (area.right - area.left) as f32, (area.bottom - area.top) as f32 - 1.0));
            p.stage.cut(p.window, p.area);
        }
        p.drop.go(p.area);
        let whole = p.stage.screen;
        unsafe {
            let _ = SetWindowPos(p.window, HWND_TOPMOST, whole.x as i32, whole.y as i32, whole.w as i32, whole.h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let all = CreateRectRgn(0, 0, 0, 0);
            for (n, w) in wins.iter().enumerate() {
                let Ok(thumb) = DwmRegisterThumbnail(p.shots, HWND(*w as *mut _)) else { continue };
                let size = DwmQueryThumbnailSourceSize(thumb).unwrap_or_default();
                let by = (CARD.0 / size.cx.max(1) as f32).min(CARD.1 / size.cy.max(1) as f32);
                let (tw, th) = (size.cx as f32 * by, size.cy as f32 * by);
                let (x, y) = (EDGE + (CARD.0 + EDGE) * n as f32 + (CARD.0 - tw) / 2.0, EDGE + HEAD + (CARD.1 - th) / 2.0);
                let place = RECT { left: (x * s) as i32, top: (y * s) as i32, right: ((x + tw) * s) as i32, bottom: ((y + th) * s) as i32 };
                p.thumbs.push((thumb, place));
                let round = (20.0 * s) as i32;
                let one = CreateRoundRectRgn(place.left, place.top, place.right + 1, place.bottom + 1, round, round);
                CombineRgn(all, all, one, RGN_OR);
                let _ = DeleteObject(one);
            }
            SetWindowRgn(p.shots, all, false);
        }
        p.wins = wins;
        p.up.goal = 1.0;
        p.show.jump(0.0);
        p.show.goal = 1.0;
    }

    pub fn close_peek(&mut self) {
        let p = &mut self.bar.peek;
        p.over = false;
        p.turn += 1;
        if p.up.goal == 0.0 { return }
        p.up.shut();
        p.show.goal = 0.0;
        p.drop.go(p.home);
        // The live pictures go at once, the glass follows.
        p.drop_thumbs();
    }

    /// A panel takes over: where the glass of the peek is now, if there is any.
    pub fn take_peek(&mut self) -> Option<Rect> {
        let p = &mut self.bar.peek;
        p.turn += 1;
        let r = (p.up.at > 0.3).then(|| p.drop.rect());
        if p.up.at > 0.0 || p.up.goal > 0.0 { p.up.goal = 0.0; p.clear() }
        r
    }

    /// Win and a number: opens the app, brings it to the front, goes on to its next window, or puts it away.
    pub fn number(&mut self, at: usize, new: bool) {
        let Some(item) = self.bar.items.get(at).filter(|_| self.st.bar.on) else { return };
        let (path, wins) = (item.app.path.clone(), item.wins.clone());
        self.close_peek();
        if new || wins.is_empty() {
            self.st.opened(&path);
            return index::open(&path);
        }
        let front = tasks::in_front(self.bar.front);
        match wins.iter().position(|w| *w == front) {
            Some(_) if wins.len() == 1 => tasks::minimize(wins[0]),
            Some(i) => tasks::bring(wins[(i + 1) % wins.len()]),
            None => tasks::bring(wins[0]),
        }
    }

    pub fn peek_mouse(&mut self, who: Who, kind: Mouse, x: f32, y: f32) {
        let s = self.bar.screen.scale;
        let p = &mut self.bar.peek;
        if p.up.goal == 0.0 { return }
        // One window is as large as the screen, the one with the pictures as large as the glass.
        let (x, y) = if who == Who::Peek { (x + p.stage.screen.x - p.area.x, y + p.stage.screen.y - p.area.y) } else { (x, y) };
        let over = if kind == Mouse::Leave { None } else { hit(&p.zones, x / s, y / s) };
        match kind {
            Mouse::Move => {
                p.over = true;
                // Going from the glass to a picture is not going away.
                p.turn += 1;
                if p.hover != over { p.hover = over; p.stale = true }
            }
            Mouse::Leave => {
                (p.over, p.hover, p.stale) = (false, None, true);
                p.turn += 1;
                let turn = p.turn;
                self.after(260, act(move |a| if a.bar.peek.turn == turn { a.close_peek() }));
            }
            Mouse::Up => if let Some(z) = over { let go = p.zones[z].act.clone(); go(self) },
            _ => {}
        }
    }

    pub fn peek_frame(&mut self, seconds: f32) -> bool {
        let glass = (self.bar.glass, self.bar.edge);
        let App { bar: Bar { peek: p, wins, screen, front, stale, .. }, gpu, scene, behind, .. } = self;
        let scene = seen(behind, scene, Who::Peek);
        if p.up.at == 0.0 && p.up.goal == 0.0 { return false }
        let s = screen.scale;
        let running = p.drop.step(seconds);
        let moving = p.up.step(seconds) | p.show.step(seconds) | running;
        if running { *stale = true }
        if p.up.goal == 0.0 && p.up.at < 0.03 && p.drop.left() < 4.0 {
            p.clear();
            *stale = true;
            return false;
        }
        let body = p.body(s).unwrap().0;
        if moving || p.stale || p.stage.stale { if let Some(l) = &mut p.glass { p.stage.draw(gpu, scene, l, s, &p.drop, p.area, body, Some(glass), None) } }
        let part = if running { p.stage.span } else { p.area };
        p.stage.cut(p.window, part);
        let Some(layer) = &mut p.layer else { return false };
        if p.stale {
            p.stale = false;
            let (hover, accent) = (p.hover, scene.accent);
            let mut zones = Vec::new();
            let _ = gpu.paint(layer, p.area.w as u32, p.area.h as u32, (p.area.x, p.area.y), s, scene, |q| {
                let mut ui = Ui { p: q, zones: Vec::new(), hover, press: None, focus: None, accent };
                for (n, w) in p.wins.iter().enumerate() {
                    let w = *w;
                    let title = wins.iter().find(|x| x.window == w).map_or("", |x| x.title.as_str());
                    let card = rect(EDGE + (CARD.0 + EDGE) * n as f32 - 5.0, EDGE - 5.0, CARD.0 + 10.0, HEAD + CARD.1 + 10.0);
                    ui.button(card, 18.0, act(move |a| { a.close_peek(); tasks::bring(w) }), |p| {
                        if w == *front { p.fill(card, 18.0, white(0.1)) }
                        p.text(title, card.x + 10.0, card.y + 10.0, CARD.0 - 36.0, LABEL, white(1.0), Side::Left, 1);
                    });
                    ui.p.names(rect(card.right() - 34.0, card.y + 5.0, 28.0, 28.0), Says::Button, &format!("Close {title}"), None);
                    ui.bare(rect(card.right() - 34.0, card.y + 5.0, 28.0, 28.0), signs::CLOSE, act(move |_| tasks::close(w)));
                }
                zones = ui.zones;
            });
            crate::say::tell(Who::Peek, 0, (p.area.x, p.area.y), s, || Spot_::of(&zones));
            p.zones = zones;
        }
        let room = (1.0 - p.drop.left() / (70.0 * s)).clamp(0.0, 1.0);
        let seen = (if p.up.goal > 0.0 { p.show.at * 1.6 - 0.3 } else { p.show.at * 1.4 - 0.5 }).clamp(0.0, 1.0) * room;
        layer.fade(gpu, seen);
        p.drop.carry(layer, p.area, p.stage.screen, running);
        // The pictures appear once the glass has almost arrived.
        if p.up.goal > 0.0 && moving && p.drop.left() < 12.0 * s {
            for (thumb, place) in &p.thumbs {
                let look = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY, rcDestination: *place, opacity: (seen * 255.0) as u8, fVisible: true.into(), ..Default::default() };
                unsafe { let _ = DwmUpdateThumbnailProperties(*thumb, &look); }
            }
            if !p.shown {
                p.shown = true;
                unsafe { let _ = SetWindowPos(p.shots, HWND_TOPMOST, p.area.x as i32, p.area.y as i32, p.area.w as i32, p.area.h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW); }
            }
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usual() -> Side3 { [vec![(Part::Start, 46.0), (Part::Task, 200.0)], vec![(Part::Apps, 400.0)], vec![(Part::Net, 34.0), (Part::Clock, 80.0), (Part::Search, 46.0)]] }

    #[test]
    fn parts_never_lie_on_each_other() {
        for (left, right) in [(100.0, 1800.0), (4.0, 900.0)] {
            let all = lay(&usual(), left, right);
            for w in all.windows(2) { assert!(w[0].1 + w[0].2 <= w[1].1 + 0.01, "{w:?}") }
            assert_eq!((all[0].1, all.last().unwrap().1 + 46.0), (left, right));
        }
        let apps = lay(&usual(), 100.0, 1800.0)[2];
        assert_eq!(apps.1 + 200.0, 950.0);
    }

    #[test]
    fn a_part_lands_where_it_is_held() {
        let s = usual();
        assert_eq!((aim(&s, 100.0, 1800.0, 90.0), aim(&s, 100.0, 1800.0, 150.0), aim(&s, 100.0, 1800.0, 1799.0)), ((0, 0), (0, 1), (2, 3)));
        assert_eq!(aim(&s, 100.0, 1800.0, 1150.0), (1, 1));
        let empty: Side3 = Default::default();
        assert_eq!((aim(&empty, 0.0, 1000.0, 480.0), aim(&empty, 0.0, 1000.0, 900.0)), ((1, 0), (2, 0)));
    }
}
