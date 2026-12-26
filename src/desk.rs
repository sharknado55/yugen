//! The desktop: one window behind all others that covers every screen and holds the widgets.

use crate::faces::{self, grips, radius, Fx};
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::motion::*;
use crate::panel::Page;
use crate::signs;
use crate::index::{self, Picture};
use crate::store::{Kind, State, Widget};
use crate::ui::{act, hit, Act, Ui, Zone};
use crate::{App, Mouse, Screen, RAISED, WALL};
use std::{collections::HashMap, sync::atomic::Ordering::Relaxed, time::Instant};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual2};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::UI::WindowsAndMessaging::*;

/// A cell of the grid and the space between two, in dp.
const CELL: f32 = 72.0;
const GAP: f32 = 24.0;
const PITCH: f32 = CELL + GAP;
/// How long a widget is held before editing starts, in milliseconds.
const HOLD: u64 = 440;
/// How far the pointer may move and still click.
const STILL: f32 = 6.0;

fn span(cells: i32) -> f32 { cells as f32 * PITCH - GAP }

/// Where the cells of a screen lie, in dp from the top left of its free area.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grid { cols: i32, rows: i32, left: f32, top: f32 }

impl Grid {
    fn of(s: &Screen) -> Grid {
        let (w, h) = ((s.work.right - s.work.left) as f32 / s.scale, (s.work.bottom - s.work.top) as f32 / s.scale);
        let (cols, rows) = ((((w - GAP) / PITCH) as i32).max(1), (((h - GAP) / PITCH) as i32).max(1));
        Grid { cols, rows, left: (w - span(cols)) / 2.0, top: (h - span(rows)) / 2.0 }
    }

    fn cell(&self, col: i32, row: i32, w: i32, h: i32) -> Rect { rect(self.left + col as f32 * PITCH, self.top + row as f32 * PITCH, span(w), span(h)) }

    /// Columns and rows that come nearest to a size.
    fn size(&self, w: f32, h: f32) -> (i32, i32) { ((((w + GAP) / PITCH).round() as i32).clamp(1, self.cols), (((h + GAP) / PITCH).round() as i32).clamp(1, self.rows)) }

    /// The free place nearest to [near], or the nearest of all when nothing is free. A widget can always lie in the exact
    /// middle, also where that is between two cells, and is drawn to it a little.
    fn free(&self, near: Rect, taken: &[Rect]) -> Rect {
        let (w, h) = self.size(near.w, near.h);
        let middle = self.cell(0, 0, self.cols, self.rows).middle();
        let near_to = |to: f32, now: f32, mid: bool| (to - now).powi(2) * if mid { 0.45 } else { 1.0 };
        let far = |r: &Rect| { let (x, y) = r.middle(); near_to(r.x, near.x, (x - middle.0).abs() < 0.5) + near_to(r.y, near.y, (y - middle.1).abs() < 0.5) };
        let places = |many: i32, size: i32| { let last = many - size; (0..=last).map(|n| n as f32).chain((last % 2 == 1).then_some(last as f32 / 2.0)) };
        let all: Vec<Rect> = places(self.rows, h).flat_map(|row| places(self.cols, w).map(move |col| (col, row))).map(|(col, row)| self.cell(0, 0, w, h).moved(col * PITCH, row * PITCH)).collect();
        let open = all.iter().filter(|r| !taken.iter().any(|t| t.meets(r))).min_by(|a, b| far(a).total_cmp(&far(b)));
        *open.or(all.iter().min_by(|a, b| far(a).total_cmp(&far(b)))).unwrap_or(&near)
    }
}

/// Columns or rows from the start, from the end, or from the middle.
#[derive(Clone, Copy)]
pub enum Spot { Start(i32), End(i32), Mid(i32) }

/// All screens together.
pub fn whole(screens: &[Screen]) -> RECT {
    screens.iter().fold(RECT { left: i32::MAX, top: i32::MAX, right: i32::MIN, bottom: i32::MIN }, |a, s| RECT {
        left: a.left.min(s.area.left), top: a.top.min(s.area.top), right: a.right.max(s.area.right), bottom: a.bottom.max(s.area.bottom),
    })
}

struct Slot {
    id: u32,
    layer: Layer,
    /// What is on the glass, while the glass alone is drawn again and again.
    words: Option<Layer>,
    /// The sound that is playing.
    wave: Option<Layer>,
    /// Only its glass has to be drawn.
    lit: bool,
    /// Left, top, width and height on the screen, in pixels.
    place: [Spring; 4],
    scale: f32,
    zones: Vec<Zone>,
    hover: Option<usize>,
    press: Option<usize>,
    pressed: Spring,
    /// Sinks while it is held.
    held: Spring,
    level: Spring,
    poured: Option<(Instant, u16)>,
    rise: Spring,
    now: String,
    shown: (bool, Option<usize>, i64),
    stale: bool,
}

impl Slot {
    fn area(&self) -> Rect { rect(self.place[0].at, self.place[1].at, self.place[2].at, self.place[3].at) }
    fn goal(&self) -> Rect { rect(self.place[0].goal, self.place[1].goal, self.place[2].goal, self.place[3].goal) }
}

/// A pill that lies over the widgets: the message with a way back, and the buttons while editing.
struct Bar {
    layer: Layer,
    up: Spring,
    area: Rect,
    zones: Vec<Zone>,
    hover: Option<usize>,
    press: Option<usize>,
    pressed: Spring,
    stale: bool,
}

impl Bar {
    fn new(gpu: &Gpu, parent: &IDCompositionVisual2) -> Result<Bar> {
        Ok(Bar { layer: Layer::new(gpu, parent)?, up: Spring::new(0.0, POP), area: Rect::default(), zones: Vec::new(), hover: None, press: None, pressed: Spring::new(1.0, POP), stale: true })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Drag { Move, Size }

/// What the pointer holds.
struct Held {
    id: u32,
    since: Instant,
    from: (f32, f32),
    start: Rect,
    drag: Option<Drag>,
}

pub struct Desk {
    pub window: HWND,
    target: Option<IDCompositionTarget>,
    root: Option<IDCompositionVisual2>,
    under: Option<IDCompositionVisual2>,
    middle: Option<IDCompositionVisual2>,
    veil: Option<Layer>,
    veiled: Spring,
    ghost: Option<Layer>,
    ghosted: Option<Rect>,
    slots: Vec<Slot>,
    bars: Vec<Bar>,
    message: Option<(String, Widget)>,
    turn: u32,
    pub editing: bool,
    held: Option<Held>,
    origin: (f32, f32),
    size: (i32, i32),
    region: Vec<[i32; 5]>,
    pub open: bool,
    pub rang: bool,
    second: i64,
    /// The glyphs of apps, and photos with the size they were read in. Nothing is one that could not be read.
    pub icons: HashMap<String, Option<ID2D1Bitmap1>>,
    photos: HashMap<String, (u32, Option<ID2D1Bitmap1>)>,
    pub cover: Option<ID2D1Bitmap1>,
    months: HashMap<u32, i32>,
}

impl Desk {
    pub fn new(gpu: &Gpu, window: HWND) -> Result<Desk> {
        let mut desk = Desk {
            window, target: None, root: None, under: None, middle: None, veil: None, veiled: Spring::new(0.0, CALM), ghost: None, ghosted: None,
            slots: Vec::new(), bars: Vec::new(), message: None, turn: 0, editing: false, held: None, origin: (0.0, 0.0), size: (1, 1),
            region: vec![[-1; 5]], open: false, rang: false, second: 0, icons: HashMap::new(), photos: HashMap::new(), cover: None, months: HashMap::new(),
        };
        desk.attach(gpu)?;
        Ok(desk)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.window)?;
        let part = || -> Result<IDCompositionVisual2> { unsafe { let v = gpu.desktop.CreateVisual()?; top.AddVisual(&v, false, None)?; Ok(v) } };
        let (under, middle, over) = (part()?, part()?, part()?);
        self.veil = Some(Layer::new(gpu, &under)?);
        self.ghost = Some(Layer::new(gpu, &under)?);
        self.bars = vec![Bar::new(gpu, &over)?, Bar::new(gpu, &over)?];
        (self.target, self.root, self.under, self.middle) = (Some(target), Some(top), Some(under), Some(middle));
        Ok(())
    }

    pub fn drop_layers(&mut self) {
        self.slots.clear();
        self.bars.clear();
        self.icons.clear();
        self.photos.clear();
        self.cover = None;
        (self.veil, self.ghost, self.under, self.middle, self.root, self.target) = (None, None, None, None, None, None);
    }

    /// Everything is drawn again with the next picture.
    pub fn stale(&mut self) {
        for s in &mut self.slots { s.stale = true }
        for b in &mut self.bars { b.stale = true }
    }

    pub fn photo_of(&self, file: &str) -> Option<&ID2D1Bitmap1> { self.photos.get(file).and_then(|p| p.1.as_ref()) }

    /// The widgets of one kind are drawn again.
    pub fn stale_ones(&mut self, st: &State, which: impl Fn(&Widget) -> bool) {
        for s in &mut self.slots { if st.widget(s.id).is_some_and(&which) { s.stale = true } }
    }

    /// Draws the sound on its widgets again.
    pub fn waves(&mut self, st: &State, gpu: &Gpu, scene: &crate::wall::Scene, draw: impl Fn(&mut Painter, Rect, &Widget)) {
        for s in &mut self.slots {
            let Some(w) = st.widget(s.id).filter(|w| w.kind == Kind::Waves) else { continue };
            if s.wave.is_none() { s.wave = Layer::new(gpu, &s.layer.visual).ok() }
            let Some(layer) = &mut s.wave else { continue };
            let r = s.place[2].at / s.scale;
            let h = s.place[3].at / s.scale;
            let pad = (h * 0.2).clamp(8.0, 22.0);
            let area = rect(pad, pad * 0.8, r - 2.0 * pad, h - 1.6 * pad);
            if area.w < 8.0 || area.h < 8.0 { continue }
            let _ = gpu.paint(layer, s.place[2].at.round() as u32, s.place[3].at.round() as u32, (0.0, 0.0), s.scale, scene, |p| draw(p, area, w));
            layer.fade(gpu, if self.editing { 0.35 } else { 1.0 });
        }
    }

    /// Another picture of a film lies behind the widgets.
    pub fn lights(&mut self) {
        for s in &mut self.slots { s.lit = true }
        for b in &mut self.bars { b.stale = true }
    }

    /// Where a widget is on the screen, in pixels.
    pub fn place_of(&self, id: u32) -> Option<Rect> { self.slots.iter().find(|s| s.id == id).map(Slot::goal) }

    /// The timer goes on by a second.
    pub fn count(&mut self, left: i64) {
        self.second = (left + 999) / 1000;
    }
}

/// The place of a widget on the screen, in pixels.
pub fn on_screen(w: &Widget, s: &Screen) -> Rect {
    let (sw, sh) = ((s.work.right - s.work.left) as f32 / s.scale, (s.work.bottom - s.work.top) as f32 / s.scale);
    // On a smaller screen than before it stays in sight, without forgetting its place.
    let (width, height) = (w.w.min(sw), w.h.min(sh));
    let (x, y) = (w.x.clamp(0.0, sw - width), w.y.clamp(0.0, sh - height));
    let r = rect(x, y, width, height).times(s.scale);
    rect((r.x + s.work.left as f32).round(), (r.y + s.work.top as f32).round(), r.w.round(), r.h.round())
}

fn taken(st: &State, screen: &str, but: u32) -> Vec<Rect> { st.widgets.iter().filter(|w| w.id != but && w.screen == screen).map(|w| rect(w.x, w.y, w.w, w.h)).collect() }

impl App {
    fn main_screen(&self) -> Screen { self.screen_named("").clone() }

    /// The widgets of somebody who is new: the task and clock on the left, the small things on the right.
    pub fn first(&mut self) {
        let screen = self.main_screen();
        let g = Grid::of(&screen);
        let right = (g.cols - 4).max(0);
        for (kind, col, row, w, h) in [(Kind::Focus, 0, 0, 6, 4), (Kind::Todo, right, 0, 4, 3), (Kind::Timer, right, 3, 4, 2), (Kind::Water, right, 5, 2, 2), (Kind::Weather, right + 2, 5, 2, 2)] {
            let r = g.free(g.cell(col, row, w, h), &taken(&self.st, "", 0));
            self.st.widgets.push(Widget { id: self.st.free_id(), kind, x: r.x, y: r.y, w: r.w, h: r.h, ..Default::default() });
        }
    }

    /// A widget as it is when it is new.
    fn fresh(&self, kind: Kind) -> Widget {
        let mut new = Widget { kind, ..Default::default() };
        match kind {
            // The next first of January is a day everyone has.
            Kind::Countdown => (new.text, new.day) = ("New year".into(), format!("{:04}-01-01", crate::day::local().wYear + 1)),
            Kind::Apps => new.apps = self.st.pins.iter().flatten().take(4).cloned().collect(),
            Kind::Weather => new.place = self.st.widgets.iter().find_map(|w| w.place.clone()).or(self.st.place.clone()),
            Kind::Clock => new.middle = true,
            _ => {}
        }
        new
    }

    /// New widgets in cells of the main screen, each where it was meant to be or as near to it as there is room.
    pub fn arrange(&self, places: &[(Kind, Spot, Spot, i32, i32)]) -> Vec<Widget> {
        let g = Grid::of(&self.main_screen());
        let mut all: Vec<Widget> = Vec::new();
        let at = |s: Spot, many: i32, size: i32| match s { Spot::Start(n) => n, Spot::End(n) => many - size - n, Spot::Mid(n) => (many - size) / 2 + n }.clamp(0, (many - size).max(0));
        for (kind, col, row, w, h) in places {
            let taken: Vec<Rect> = all.iter().map(|w| rect(w.x, w.y, w.w, w.h)).collect();
            let r = g.free(g.cell(at(*col, g.cols, *w), at(*row, g.rows, *h), *w, *h), &taken);
            all.push(Widget { id: all.len() as u32 + 1, x: r.x, y: r.y, w: r.w, h: r.h, ..self.fresh(*kind) });
        }
        all
    }

    pub fn add(&mut self, kind: Kind) {
        // On the screen with the pointer, as near to it as there is room.
        let mut at = Default::default();
        unsafe { let _ = GetCursorPos(&mut at); }
        let s = self.screen_at(at.x, at.y).clone();
        let screen = if s.main { String::new() } else { s.name.clone() };
        let ((w, h), _) = kind.size();
        let near = rect((at.x - s.work.left) as f32 / s.scale - span(w) / 2.0, (at.y - s.work.top) as f32 / s.scale - span(h) / 2.0, span(w), span(h));
        let r = Grid::of(&s).free(near, &taken(&self.st, &screen, 0));
        let new = Widget { id: self.st.free_id(), screen, x: r.x, y: r.y, w: r.w, h: r.h, ..self.fresh(kind) };
        self.st.widgets.push(new);
        self.edit(true);
    }

    pub fn remove(&mut self, id: u32) {
        let Some(at) = self.st.widgets.iter().position(|w| w.id == id) else { return };
        let gone = self.st.widgets.remove(at);
        self.desk.message = Some((format!("{} removed", gone.kind.name()), gone));
        self.desk.turn += 1;
        self.desk.bars[1].stale = true;
        let turn = self.desk.turn;
        self.after(6_000, act(move |a| if a.desk.turn == turn { a.desk.message = None }));
    }

    fn undo(&mut self) {
        if let Some((_, w)) = self.desk.message.take() { self.st.widgets.push(w) }
    }

    /// Editing makes widgets movable. They can be resized, changed and removed too.
    pub fn edit(&mut self, on: bool) {
        if self.desk.editing == on { return }
        self.desk.editing = on;
        self.desk.held = None;
        self.desk.ghosted = None;
        self.desk.stale();
        // So Escape is heard.
        if on { crate::come(self.desk.window) }
    }

    pub fn place_desk(&mut self) {
        let all = whole(&self.screens);
        self.desk.origin = (all.left as f32, all.top as f32);
        self.desk.size = (all.right - all.left, all.bottom - all.top);
        self.desk.region = vec![[-1; 5]];
        unsafe { let _ = SetWindowPos(self.desk.window, HWND_BOTTOM, all.left, all.top, all.right - all.left, all.bottom - all.top, SWP_NOACTIVATE | SWP_SHOWWINDOW); }
    }

    pub fn turn_month(&mut self, id: u32, by: i32) {
        let month = self.desk.months.entry(id).or_insert(0);
        *month = if by == 0 { 0 } else { (*month + by).clamp(-1200, 1200) };
        self.desk.stale_ones(&self.st, |w| w.id == id);
    }

    /// Asks for pictures that widgets need and that are not there yet, and forgets those that none needs.
    fn desk_pictures(&mut self) {
        let App { desk, st, .. } = self;
        let mut asks = Vec::new();
        for a in st.widgets.iter().filter(|w| w.kind == Kind::Apps).flat_map(|w| &w.apps) {
            if !desk.icons.contains_key(&a.path) { desk.icons.insert(a.path.clone(), None); asks.push(a.path.clone()) }
        }
        if !asks.is_empty() { index::icons(asks, 48) }
        desk.photos.retain(|p, _| st.widgets.iter().any(|w| w.kind == Kind::Photo && w.picture == *p));
        for w in st.widgets.iter().filter(|w| w.kind == Kind::Photo && !w.picture.is_empty()) {
            let scale = desk.slots.iter().find(|s| s.id == w.id).map_or(1.0, |s| s.scale);
            // A tall picture in a wide widget needs more pixels than the widget is long.
            let need = ((w.w.max(w.h) * scale * 1.5 / 256.0).ceil() as u32 * 256).min(2048);
            if desk.photos.get(&w.picture).is_some_and(|p| p.0 >= need) { continue }
            let old = desk.photos.remove(&w.picture).and_then(|p| p.1);
            desk.photos.insert(w.picture.clone(), (need, old));
            let file = w.picture.clone();
            crate::aside(move || { let p = crate::wall::load(crate::wall::From::File(&file), need).ok(); crate::send(crate::Mail::Photo(file, p)) });
        }
    }

    pub fn photo(&mut self, file: String, picture: Option<Picture>) {
        let Some(kept) = self.desk.photos.get_mut(&file) else { return };
        kept.1 = picture.and_then(|(w, h, pixels)| self.gpu.bitmap(w, h, &pixels).ok());
        self.desk.stale_ones(&self.st, |w| w.picture == file);
    }

    pub fn desk_icon(&mut self, path: &str, icon: &Option<Picture>) {
        if !self.desk.icons.contains_key(path) { return }
        let made = icon.as_ref().and_then(|(w, h, pixels)| self.gpu.bitmap(*w, *h, pixels).ok());
        self.desk.icons.insert(path.into(), made);
        self.desk.stale_ones(&self.st, |w| w.kind == Kind::Apps);
    }

    /// Sends every widget to its place. With [now] they are there at once.
    pub fn settle(&mut self, now: bool) {
        let Some(parent) = self.desk.middle.clone() else { return };
        let st = &self.st;
        self.desk.slots.retain(|s| {
            let stays = st.widgets.iter().any(|w| w.id == s.id);
            if !stays { s.layer.remove(&parent) }
            stays
        });
        for w in &self.st.widgets {
            let screen = self.screen_named(&w.screen);
            let (goal, scale) = (on_screen(w, screen), screen.scale);
            let at = match self.desk.slots.iter().position(|s| s.id == w.id) {
                Some(at) => at,
                None => {
                    let Ok(layer) = Layer::new(&self.gpu, &parent) else { continue };
                    let far = |v| Spring::far(v, FOLLOW);
                    let mut held = Spring::new(if now { 1.0 } else { 0.8 }, POP);
                    held.goal = 1.0;
                    self.desk.slots.push(Slot {
                        id: w.id, layer, words: None, wave: None, lit: false, place: [far(goal.x), far(goal.y), far(goal.w), far(goal.h)], scale, zones: Vec::new(), hover: None, press: None, pressed: Spring::new(1.0, POP), held,
                        level: Spring::new(0.0, CALM), poured: None, rise: Spring::new(1.0, POP), now: String::new(), shown: (false, None, 0), stale: true,
                    });
                    self.desk.slots.len() - 1
                }
            };
            let slot = &mut self.desk.slots[at];
            slot.stale = true;
            slot.scale = scale;
            if self.desk.held.as_ref().is_some_and(|h| h.id == w.id && h.drag.is_some()) { continue }
            for (spring, to) in slot.place.iter_mut().zip([goal.x, goal.y, goal.w, goal.h]) { if now { spring.jump(to) } else { spring.goal = to } }
        }
        self.desk_pictures();
    }

    /// Goes on by [seconds] and draws what changed. True while something still moves.
    pub fn desk_frame(&mut self, seconds: f32) -> bool {
        let mut moving = false;
        if let Some(h) = &self.desk.held { if h.drag.is_none() && !self.desk.editing { moving |= self.hold() } }
        let App { desk, st, scene, gpu, weather, ticked, screens, song, pulse, status, moving: film, wave, .. } = self;
        let origin = desk.origin;

        for slot in &mut desk.slots {
            let Some(w) = st.widget(slot.id) else { continue };
            let mut again = false;
            for i in 0..4 { again |= slot.place[i].step(seconds) }
            let pressed = slot.pressed.step(seconds);
            let rising = slot.rise.step(seconds);
            // The slice of time only shows whole seconds, so nothing is drawn in between.
            slot.level.goal = match w.kind {
                Kind::Water => (st.glasses() as f32 / w.goal.max(1) as f32).min(1.0),
                Kind::Timer => if st.time_left() > 0 { (desk.second as f32 * 1000.0 / st.timer_whole.max(1) as f32).clamp(0.0, 1.0) } else { 0.0 },
                _ => 0.0,
            };
            if w.kind == Kind::Timer && (slot.level.goal - slot.level.at).abs() < 0.02 { let to = slot.level.goal; slot.level.jump(to) }
            let level = slot.level.step(seconds);
            if w.kind == Kind::Water {
                let glasses = st.glasses();
                if slot.poured.map_or(true, |p| p.1 != glasses) { slot.poured = Some((if slot.poured.is_none() { Instant::now() - std::time::Duration::from_secs(9) } else { Instant::now() }, glasses)) }
            }
            let sway = MOVES.get() && w.kind == Kind::Water && slot.poured.is_some_and(|p| p.0.elapsed().as_secs_f32() < 2.8);
            if w.kind == Kind::Focus {
                let now = st.tasks.first().map_or("", |t| t.now());
                if slot.now != now {
                    if !slot.now.is_empty() { slot.rise = Spring::new(0.0, POP); slot.rise.goal = 1.0; }
                    slot.now = now.into();
                    again = true;
                }
            }
            let shown = (desk.editing, slot.hover, if w.kind == Kind::Timer { desk.second } else { 0 });
            again |= pressed | rising | level | sway | slot.stale | (shown != slot.shown);
            moving |= slot.place.iter().any(Spring::moving) | pressed | rising | level | sway;
            if film.film_plays() != slot.words.is_some() {
                again = true;
                if let Some(l) = slot.words.take() { l.remove(&slot.layer.visual) } else { slot.words = Layer::new(gpu, &slot.layer.visual).ok() }
            }
            if again || slot.lit {
                slot.lit = false;
                slot.shown = shown;
                if again { slot.stale = false }
                let r = slot.area();
                // It stays in line with the wallpaper to the pixel.
                let (x, y) = (r.x.round(), r.y.round());
                let (dw, dh) = (r.w / slot.scale, r.h / slot.scale);
                let shape = Widget { w: dw, h: dh, ..w.clone() };
                let round = radius(&shape, &scene.look);
                let fx = Fx {
                    round: 0.0, month: desk.months.get(&w.id).copied().unwrap_or(0), photo: desk.photos.get(&w.picture).and_then(|p| p.1.as_ref()),
                    song: song.as_ref(), cover: desk.cover.as_ref(), pulse: *pulse, battery: status.battery, icons: &desk.icons, bare: slot.words.is_some(),
                    level: slot.level.at, poured: slot.poured.map(|p| p.0.elapsed().as_secs_f32()), rise: slot.rise.at, ticked,
                    weather: w.place.as_ref().and_then(|p| weather.iter().find(|f| f.place == *p)),
                };
                let (editing, press, hover, accent, id) = (desk.editing, slot.press.map(|i| (i, slot.pressed.at)), slot.hover, scene.accent, slot.id);
                let mut zones = Vec::new();
                if slot.words.is_some() {
                    let photo = fx.photo.is_some();
                    if again || w.glass != 3 && !photo { let _ = gpu.paint(&mut slot.layer, r.w.round() as u32, r.h.round() as u32, (x, y), slot.scale, scene, |p| faces::back(p, &shape, photo)); }
                    if !again { continue }
                }
                let _ = gpu.paint(slot.words.as_mut().unwrap_or(&mut slot.layer), r.w.round() as u32, r.h.round() as u32, (x, y), slot.scale, scene, |p| {
                    let all = rect(0.0, 0.0, dw, dh);
                    let inner = faces::whole(p, &shape, st, fx, if editing { None } else { hover }, if editing { None } else { press });
                    if !editing { zones = inner; return }
                    let mut ui = Ui { p, zones: Vec::new(), hover, press, focus: None, accent };
                    // While editing, only the grips can be clicked.
                    ui.p.fill(all, round, rgb(SCRIM, 0.2));
                    let (change, bin, size) = grips(dw, dh);
                    ui.round(change, signs::SETTINGS, act(move |a| a.open(Page::Widget(id))));
                    ui.round(bin, signs::REMOVE, act(move |a| a.remove(id)));
                    let c = white(if hover == Some(2) { 1.0 } else { 0.7 });
                    ui.zones.push(Zone { area: size, act: act(|_| {}) });
                    // A thick arc along the corner, which is where it is pulled.
                    let (bx, by) = (dw - 9.0, dh - 9.0);
                    ui.p.shape(handle(bx, by, (round - 9.0).clamp(8.0, 30.0), 4.5), None, c);
                    zones = std::mem::take(&mut ui.zones);
                });
                slot.zones = zones;
                wave.stale |= w.kind == Kind::Waves;
                slot.layer.put(x - origin.0, y - origin.1);
            }
            if slot.held.step(seconds) || slot.held.speed != 0.0 || again {
                let (w, h) = (slot.place[2].at, slot.place[3].at);
                slot.layer.scale(slot.held.at, slot.held.at, w / 2.0, h / 2.0);
                slot.layer.fade(gpu, ((slot.held.at - 0.8) / 0.12).clamp(0.0, 1.0));
                moving |= slot.held.moving();
            }
        }

        // The wallpaper steps back a little while widgets are edited.
        desk.veiled.goal = if desk.editing { 1.0 } else { 0.0 };
        if let Some(veil) = &mut desk.veil {
            if desk.veiled.step(seconds) || desk.veiled.moving() || desk.editing {
                let _ = gpu.paint(veil, 8, 8, (0.0, 0.0), 1.0, scene, |p| p.fill(rect(0.0, 0.0, 8.0, 8.0), 0.0, rgb(SCRIM, 0.18)));
                veil.scale(desk.size.0 as f32 / 8.0, desk.size.1 as f32 / 8.0, 0.0, 0.0);
                veil.fade(gpu, desk.veiled.at);
                moving |= desk.veiled.moving();
            } else if desk.veiled.at == 0.0 { veil.clear() }
        }

        // Where the dragged widget will land.
        if let Some(ghost) = &mut desk.ghost {
            match desk.ghosted {
                Some(r) => {
                    let scale = desk.held.as_ref().and_then(|h| desk.slots.iter().find(|s| s.id == h.id)).map_or(1.0, |s| s.scale);
                    let round = desk.held.as_ref().and_then(|h| st.widget(h.id)).map_or(32.0, |w| radius(w, &scene.look));
                    let _ = gpu.paint(ghost, r.w as u32, r.h as u32, (r.x, r.y), scale, scene, |p| {
                        let all = rect(0.0, 0.0, r.w / scale, r.h / scale);
                        p.fill(all, round, white(0.07));
                        p.frame(all, round, white(0.5), 2.0);
                    });
                    ghost.put(r.x - origin.0, r.y - origin.1);
                }
                None => ghost.clear(),
            }
        }

        // The two pills at the bottom of the main screen.
        let screen = screens.iter().find(|s| s.main).unwrap_or(&screens[0]);
        let s = screen.scale;
        let shown = [desk.editing, desk.message.is_some()];
        for (i, bar) in desk.bars.iter_mut().enumerate() {
            bar.up.goal = if shown[i] { 1.0 } else { 0.0 };
            let step = bar.up.step(seconds);
            let pressed = bar.pressed.step(seconds);
            moving |= step | pressed;
            if !shown[i] && !step && bar.up.at <= 0.0 {
                if !bar.zones.is_empty() { bar.layer.clear(); bar.zones.clear(); bar.area = Rect::default() }
                continue;
            }
            // What it said stays there while it sinks.
            if shown[i] && (step || pressed || bar.stale || bar.zones.is_empty()) {
                bar.stale = false;
                let (w, h) = if i == 0 { (326.0, 60.0) } else { (gpu.measure(&desk.message.as_ref().unwrap().0, BODY, 400.0, 1).0 + 152.0, 60.0) };
                let x = ((screen.work.left + screen.work.right) as f32 - w * s) / 2.0;
                let y = screen.work.bottom as f32 - (h + 28.0 + if i == 1 && shown[0] { h + 14.0 } else { 0.0 }) * s;
                bar.area = rect(x.round(), y.round(), (w * s).round(), (h * s).round());
                let (hover, press, accent) = (bar.hover, bar.press.map(|i| (i, bar.pressed.at)), scene.accent);
                let mut zones = Vec::new();
                let message = desk.message.as_ref().map_or("", |m| m.0.as_str());
                let _ = gpu.paint(&mut bar.layer, bar.area.w as u32, bar.area.h as u32, (bar.area.x, bar.area.y), s, scene, |p| {
                    p.glass(rect(0.0, 0.0, w, h), h / 2.0, Behind::Frost, NONE);
                    let mut ui = Ui { p, zones: Vec::new(), hover, press, focus: None, accent };
                    if i == 0 {
                        ui.pill(rect(8.0, 8.0, 100.0, 44.0), "Add", false, act(|a| a.open(Page::Add)));
                        ui.pill(rect(113.0, 8.0, 100.0, 44.0), "Settings", false, act(|a| a.open(Page::Settings)));
                        ui.pill(rect(218.0, 8.0, 100.0, 44.0), "Done", true, act(|a| a.edit(false)));
                    } else {
                        ui.p.text(message, 26.0, 30.0 - BODY.high() / 2.0, w - 140.0, BODY, white(1.0), Side::Left, 1);
                        ui.pill(rect(w - 100.0, 8.0, 92.0, 44.0), "Undo", false, act(|a| a.undo()));
                    }
                    zones = ui.zones;
                });
                bar.zones = zones;
            }
            bar.layer.put(bar.area.x - origin.0, bar.area.y - origin.1 + (1.0 - bar.up.at) * 90.0 * s);
            bar.layer.fade(gpu, bar.up.at * 2.0);
        }
        self.cut(moving);
        moving
    }

    /// The window covers whole screens, so only the parts with something on them may take clicks.
    fn cut(&mut self, moving: bool) {
        let App { desk, st, scene, .. } = self;
        // While things move or are edited, nothing is cut off.
        let open = desk.editing || desk.held.is_some() || moving;
        if open {
            if !desk.open { unsafe { SetWindowRgn(desk.window, None, false); } }
            desk.open = true;
            desk.region.clear();
            return;
        }
        let mut now: Vec<[i32; 5]> = desk.slots.iter().map(|s| (s.goal(), (st.widget(s.id).map_or(0.0, |w| radius(w, &scene.look)) * s.scale) as i32)).chain(desk.bars.iter().filter(|b| !b.zones.is_empty()).map(|b| (b.area, (b.area.h / 2.0) as i32)))
            // A little more than the shape itself, or its smooth edge would be cut off.
            .map(|(r, round)| [(r.x - desk.origin.0) as i32 - 3, (r.y - desk.origin.1) as i32 - 3, r.w as i32 + 6, r.h as i32 + 6, round + 3]).collect();
        now.push([0; 5]);
        if !desk.open && now == desk.region { return }
        unsafe {
            let all = CreateRectRgn(0, 0, 0, 0);
            for [x, y, w, h, round] in &now {
                if *w == 0 { continue }
                let one = CreateRoundRectRgn(*x, *y, x + w + 1, y + h + 1, round * 2, round * 2);
                CombineRgn(all, all, one, RGN_OR);
                let _ = DeleteObject(one);
            }
            // The region belongs to Windows from here on.
            SetWindowRgn(desk.window, all, false);
        }
        desk.region = now;
        desk.open = false;
    }

    /// A held widget sinks, and then editing starts with it in the hand.
    fn hold(&mut self) -> bool {
        let Some(h) = &mut self.desk.held else { return false };
        let id = h.id;
        let passed = h.since.elapsed().as_millis() as u64;
        if passed < 130 { return true }
        if passed < HOLD {
            if let Some(s) = self.desk.slots.iter_mut().find(|s| s.id == id) { s.held.goal = 0.95 }
            return true;
        }
        let (from, start) = (h.from, h.start);
        self.release(id);
        self.edit(true);
        self.desk.held = Some(Held { id, since: Instant::now(), from, start, drag: Some(Drag::Move) });
        true
    }

    /// Lets go of what is pressed in a widget.
    fn release(&mut self, id: u32) {
        if let Some(s) = self.desk.slots.iter_mut().find(|s| s.id == id) {
            s.held.goal = 1.0;
            s.pressed.goal = 1.0;
            if s.press.is_some() { s.stale = true }
        }
    }

    pub fn desk_lost(&mut self) {
        // The button came up, or something took the mouse away in the middle of it.
        if let Some(h) = self.desk.held.take() {
            self.release(h.id);
            if h.drag.is_some() { self.drop_it(h.id) }
        }
    }

    pub fn desk_mouse(&mut self, kind: Mouse, x: f32, y: f32) {
        let (x, y) = (x + self.desk.origin.0, y + self.desk.origin.1);
        let bar = if kind == Mouse::Leave { None } else { self.desk.bars.iter().position(|b| b.up.goal > 0.0 && b.area.has(x, y)) };
        let slot = if kind == Mouse::Leave || bar.is_some() { None } else { self.desk.slots.iter().rposition(|s| s.area().has(x, y)) };
        let main = self.main_screen().scale;
        let inside = |s: &Slot| ((x - s.area().x) / s.scale, (y - s.area().y) / s.scale);
        match kind {
            Mouse::Move | Mouse::Leave => {
                if kind == Mouse::Move && self.desk.held.as_ref().is_some_and(|h| h.drag.is_some()) { return self.drag(x, y) }
                for (i, b) in self.desk.bars.iter_mut().enumerate() {
                    let over = if bar == Some(i) { hit(&b.zones, (x - b.area.x) / main, (y - b.area.y) / main) } else { None };
                    if b.hover != over { b.hover = over; b.stale = true }
                }
                for (i, s) in self.desk.slots.iter_mut().enumerate() {
                    let (lx, ly) = inside(s);
                    s.hover = if slot == Some(i) { hit(&s.zones, lx, ly) } else { None };
                }
                // Leaving comes without a place.
                if kind == Mouse::Leave { return }
                if let Some(h) = &self.desk.held {
                    if (h.from.0 - x).hypot(h.from.1 - y) > STILL {
                        let (id, from, start) = (h.id, h.from, h.start);
                        self.release(id);
                        // While editing, a widget comes along at once.
                        self.desk.held = if self.desk.editing { Some(Held { id, since: Instant::now(), from, start, drag: Some(Drag::Move) }) } else { None };
                    }
                }
            }
            Mouse::Down => {
                // The desktop never comes to the front, so an open panel would not notice the click.
                self.panel_away();
                if let Some(i) = bar {
                    let b = &mut self.desk.bars[i];
                    b.press = hit(&b.zones, (x - b.area.x) / main, (y - b.area.y) / main);
                    b.pressed.jump(0.93);
                    b.stale = true;
                } else if let Some(i) = slot {
                    let s = &mut self.desk.slots[i];
                    let (lx, ly) = inside(s);
                    s.press = hit(&s.zones, lx, ly);
                    if s.press.is_some() { s.pressed.jump(0.93); s.stale = true }
                    let size = self.desk.editing && s.press == Some(2);
                    let (id, start) = (s.id, s.area());
                    if self.desk.editing {
                        // What is picked up lies above the others.
                        if let (Some(m), s) = (&self.desk.middle, &self.desk.slots[i]) {
                            s.layer.remove(m);
                            unsafe { let _ = m.AddVisual(&s.layer.visual, false, None); }
                        }
                        let s = self.desk.slots.remove(i);
                        self.desk.slots.push(s);
                        if let Some(at) = self.st.widgets.iter().position(|w| w.id == id) { let w = self.st.widgets.remove(at); self.st.widgets.push(w) }
                    }
                    self.desk.held = Some(Held { id, since: Instant::now(), from: (x, y), start, drag: if size { Some(Drag::Size) } else { None } });
                }
            }
            Mouse::Up => {
                let mut go: Option<Act> = None;
                for (i, b) in self.desk.bars.iter_mut().enumerate() {
                    if let Some(p) = b.press.take() {
                        b.pressed.goal = 1.0;
                        b.stale = true;
                        if bar == Some(i) && hit(&b.zones, (x - b.area.x) / main, (y - b.area.y) / main) == Some(p) { go = Some(b.zones[p].act.clone()) }
                    }
                }
                if let Some(h) = self.desk.held.take() {
                    self.release(h.id);
                    if h.drag.is_some() { self.drop_it(h.id) }
                    else if let Some(s) = slot.map(|i| &self.desk.slots[i]).filter(|s| s.id == h.id) {
                        let (lx, ly) = inside(s);
                        if let Some(z) = hit(&s.zones, lx, ly).filter(|z| Some(*z) == s.press) { go = Some(s.zones[z].act.clone()) }
                    }
                }
                if let Some(go) = go { go(self) }
            }
            Mouse::Middle => {}
            Mouse::Right => {
                let id = slot.map(|i| self.desk.slots[i].id);
                self.open_at(Page::Menu(id), x as i32, y as i32);
            }
        }
    }

    fn drag(&mut self, x: f32, y: f32) {
        let Some(h) = &self.desk.held else { return };
        let (id, start, drag) = (h.id, h.start, h.drag);
        let (dx, dy) = (x - h.from.0, y - h.from.1);
        let Some(w) = self.st.widget(id) else { return };
        let min = w.kind.size().1;
        let Some(i) = self.desk.slots.iter().position(|s| s.id == id) else { return };
        let scale = self.desk.slots[i].scale;
        let goal = match drag {
            Some(Drag::Size) => rect(start.x, start.y, (start.w + dx).max(span(min.0) * scale), (start.h + dy).max(span(min.1) * scale)),
            _ => start.moved(dx, dy),
        };
        for (spring, to) in self.desk.slots[i].place.iter_mut().zip([goal.x, goal.y, goal.w, goal.h]) { spring.jump(to) }
        self.desk.slots[i].stale = true;
        self.desk.ghosted = if self.st.snap { let (s, r) = self.landing(id, goal); Some(on_screen(&Widget { x: r.x, y: r.y, w: r.w, h: r.h, ..Default::default() }, &s)) } else { None };
    }

    /// Where something that lies at [at] would come to rest: the screen, and the place on it in dp.
    fn landing(&self, id: u32, at: Rect) -> (Screen, Rect) {
        let (cx, cy) = at.middle();
        let s = self.screen_at(cx as i32, cy as i32).clone();
        // It keeps its size in dp on a screen with another scale.
        let was = self.desk.slots.iter().find(|s| s.id == id).map_or(s.scale, |s| s.scale);
        let r = rect((at.x - s.work.left as f32) / s.scale, (at.y - s.work.top as f32) / s.scale, at.w / was, at.h / was);
        if !self.st.snap {
            let (w, h) = ((s.work.right - s.work.left) as f32 / s.scale, (s.work.bottom - s.work.top) as f32 / s.scale);
            return (s, rect(r.x.clamp(0.0, (w - r.w).max(0.0)), r.y.clamp(0.0, (h - r.h).max(0.0)), r.w, r.h));
        }
        let name = if s.main { "" } else { &s.name };
        let r = Grid::of(&s).free(r, &taken(&self.st, name, id));
        (s, r)
    }

    fn drop_it(&mut self, id: u32) {
        self.desk.ghosted = None;
        let Some(at) = self.desk.slots.iter().find(|s| s.id == id).map(Slot::area) else { return };
        let (s, r) = self.landing(id, at);
        if let Some(w) = self.st.widget_mut(id) {
            w.screen = if s.main { String::new() } else { s.name };
            (w.x, w.y, w.w, w.h) = (r.x, r.y, r.w, r.h);
        }
        self.settle(false);
    }

    /// Puts every widget back into cells, one after the other.
    pub fn tidy(&mut self) {
        let mut done: Vec<(String, Rect)> = Vec::new();
        for i in 0..self.st.widgets.len() {
            let w = &self.st.widgets[i];
            let grid = Grid::of(self.screen_named(&w.screen));
            let taken: Vec<Rect> = done.iter().filter(|d| d.0 == w.screen).map(|d| d.1).collect();
            let r = grid.free(rect(w.x, w.y, w.w, w.h), &taken);
            done.push((w.screen.clone(), r));
            let w = &mut self.st.widgets[i];
            (w.x, w.y, w.w, w.h) = (r.x, r.y, r.w, r.h);
        }
    }

    /// Back behind all other windows.
    pub fn lower(&mut self) {
        RAISED.store(false, Relaxed);
        if let Some(film) = self.film_window() {
            unsafe { let _ = SetWindowPos(film, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
            unsafe { let _ = SetWindowPos(film, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
        }
        unsafe { let _ = SetWindowPos(self.desk.window, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
        unsafe { let _ = SetWindowPos(self.desk.window, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
    }

    /// Looks at the real order of the windows. "Show desktop" lifts the desktop of Windows above everything, also above windows
    /// that are always on top, and afterwards leaves other programs above them. So everything of Yugen is lifted again, and the
    /// widgets go back once programs lie above the desktop of Windows. [late] is when Windows had time to move everything.
    pub fn climb(&mut self, late: bool) {
        if !crate::pretended().is_empty() { return }
        let bars = self.bars().map(|b| (b.window, self.st.bar.on && b.ready && !b.ground.fullscreen));
        let (mine, there): (Vec<HWND>, Vec<bool>) = bars.chain([(self.isle.window, self.st.isle.on && !self.ground().fullscreen), (self.panel.window, self.panel.shown().is_some()), (self.start.window, self.start.open), (self.find.window, self.find.open)]).unzip();
        let order = crate::tasks::order(self.desk.window);
        let lift = buried(&order, &mine.iter().map(|w| w.0 as isize).collect::<Vec<_>>());
        let level = level(&order, self.desk.window.0 as isize, RAISED.load(Relaxed));
        // A program is in use, but the desktop is still above it: Windows is just putting the desktop back.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let wall = level == Level::Up && (late || !order.iter().any(|o| o.0 == front && o.1 == crate::tasks::Kin::Other));
        let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if wall { self.lift() }
        // The live wallpaper comes along: right above the desktop of Windows, so that it covers nothing else that lies on that.
        let film = self.film_window();
        if let Some(film) = film.filter(|_| RAISED.load(Relaxed) && !matches!(level, Level::Under(_))) { self.lift_film(film) }
        if let Level::Under(app) = level {
            crate::trace(|| "the widgets go back".into());
            self.lower();
            // At the very bottom they could still lie below the desktop of Windows. Without the mark they could only go there.
            RAISED.store(true, Relaxed);
            unsafe {
                let _ = SetWindowPos(self.desk.window, HWND(app as *mut _), 0, 0, 0, 0, still);
                if let Some(film) = film { let _ = SetWindowPos(film, self.desk.window, 0, 0, 0, 0, still); }
            }
            RAISED.store(false, Relaxed);
        }
        for (i, w) in mine.into_iter().enumerate().filter(|(i, _)| there[*i] && (wall || lift.contains(i))) {
            crate::trace(|| format!("window {i} was buried"));
            // Windows believes that it is on top already. Only taking that away and giving it back moves it.
            unsafe { let _ = SetWindowPos(w, HWND_NOTOPMOST, 0, 0, 0, 0, still); let _ = SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, still); }
        }
    }

    /// The window of the live wallpaper, while there is one.
    fn film_window(&self) -> Option<HWND> { (WALL.load(Relaxed) != 0).then_some(self.moving.window) }

    fn lift(&mut self) {
        RAISED.store(true, Relaxed);
        unsafe { let _ = SetWindowPos(self.desk.window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
    }

    /// Puts the live wallpaper between the desktop of Windows and whatever lies on that.
    fn lift_film(&self, film: HWND) {
        let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let above = || { let o = crate::tasks::order(self.desk.window); on_wall(&o, film.0 as isize) };
        let Some(over) = above() else { return };
        unsafe {
            let _ = SetWindowPos(film, HWND(over as *mut _), 0, 0, 0, 0, still);
            if above().is_none() { return }
            // Windows would not put it there. Then it lies above everything, as the desktop of Windows does now, with the widgets on it.
            let _ = SetWindowPos(film, HWND_TOPMOST, 0, 0, 0, 0, still);
            let _ = SetWindowPos(self.desk.window, HWND_NOTOPMOST, 0, 0, 0, 0, still);
            let _ = SetWindowPos(self.desk.window, HWND_TOPMOST, 0, 0, 0, 0, still);
        }
    }

    /// Looks a few times, because Windows moves things around for a while.
    pub fn climb_soon(&mut self) { for ms in [0, 60, 200, 500, 1000] { self.after(ms, crate::ui::act(move |a| a.climb(ms >= 500))) } }

    /// "Show desktop" lifts the desktop of Windows above everything, so the widgets have to come along.
    pub fn front(&mut self, window: HWND) {
        let mut name = [0u16; 32];
        let n = unsafe { GetClassNameW(window, &mut name) } as usize;
        let name = String::from_utf16_lossy(&name[..n]);
        let desktop = matches!(name.as_str(), "WorkerW" | "Progman");
        // Windows says this before everything lies where it belongs.
        if desktop || RAISED.load(Relaxed) { self.climb_soon() }
        let raised = desktop && {
            let (mut next, mut under) = (window, false);
            while let Ok(w) = unsafe { GetWindow(next, GW_HWNDNEXT) } {
                if w == self.desk.window { under = true; break }
                next = w;
            }
            under
        };
        if raised {
            self.lift();
        } else if RAISED.load(Relaxed) && window != self.desk.window && !desktop && window != self.panel.window { self.lower() }
        if self.desk.editing && window != self.desk.window && window != self.panel.window && !window.is_invalid() { self.edit(false) }
    }
}

/// Where the widgets have to go.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Level {
    Fine,
    /// The desktop of Windows covers them and everything else.
    Up,
    /// Below this program, because programs lie above the desktop of Windows.
    Under(isize),
}

/// [order] is every window that can be seen from the top, what it is, and whether it is always on top. [raised] is whether the
/// widgets were lifted before.
fn level(order: &[(isize, crate::tasks::Kin, bool)], desk: isize, raised: bool) -> Level {
    use crate::tasks::Kin;
    let (Some(wall), Some(at)) = (order.iter().position(|o| o.1 == Kin::Desktop), order.iter().position(|o| o.0 == desk)) else { return Level::Fine };
    match order[..wall].iter().rfind(|o| o.1 == Kin::Other && !o.2) {
        Some(app) if raised || at > wall => Level::Under(app.0),
        None if at > wall => Level::Up,
        _ => Level::Fine,
    }
}

/// The window that lies directly on the desktop of Windows, if the live wallpaper [film] is not above that yet.
fn on_wall(order: &[(isize, crate::tasks::Kin, bool)], film: isize) -> Option<isize> {
    let wall = order.iter().position(|o| o.1 == crate::tasks::Kin::Desktop)?;
    if order[..wall].iter().any(|o| o.0 == film) { return None }
    order[..wall].last().map(|o| o.0)
}

/// Which of [mine] have the desktop of Windows or an ordinary window above them. The [order] is the same as for [level].
fn buried(order: &[(isize, crate::tasks::Kin, bool)], mine: &[isize]) -> Vec<usize> {
    use crate::tasks::Kin;
    let at = |w: isize| order.iter().position(|o| o.0 == w);
    let low = order.iter().position(|o| o.1 == Kin::Desktop || o.1 == Kin::Other && !o.2);
    (0..mine.len()).filter(|i| at(mine[*i]).zip(low).is_some_and(|(m, l)| l < m)).collect()
}

/// A thick line around the lower right corner.
fn handle(x: f32, y: f32, r: f32, thick: f32) -> Vec<crate::geo::Step> {
    use crate::geo::Step::*;
    let (o, i) = (r + thick / 2.0, r - thick / 2.0);
    let (cx, cy) = (x - r, y - r);
    let half = thick / 2.0;
    vec![Move(cx + o, cy), Arc(o, false, true, cx, cy + o), Arc(half, false, true, cx, cy + i), Arc(i, false, false, cx + i, cy), Arc(half, false, true, cx + o, cy), Close]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(w: i32, h: i32, scale: f32) -> Screen { Screen { name: "a".into(), area: RECT { left: 0, top: 0, right: w, bottom: h }, work: RECT { left: 0, top: 0, right: w, bottom: h - (40.0 * scale) as i32 }, scale, main: true } }

    #[test]
    fn the_grid_lies_in_the_middle() {
        let g = Grid::of(&screen(1920, 1080, 1.0));
        assert_eq!((g.cols, g.rows, g.left, g.top), (19, 10, 60.0, 52.0));
        assert_eq!(Grid::of(&screen(3840, 2160, 2.0)), g);
    }

    #[test]
    fn what_lies_too_low_is_found() {
        use crate::tasks::Kin::*;
        // As it was found once: an ordinary window above the bar (1) and the island (2). The widgets (3) lie below all others.
        assert_eq!(buried(&[(7, Other, false), (2, Own, true), (1, Own, true), (3, Own, false), (9, Desktop, false)], &[1, 2]), [0, 1]);
        // Show desktop.
        assert_eq!(buried(&[(9, Desktop, false), (1, Own, true), (3, Own, false), (7, Other, false)], &[1]), [0]);
        // All is well, also with another window that is always on top.
        assert_eq!(buried(&[(5, Other, true), (1, Own, true), (7, Other, false), (3, Own, false), (9, Desktop, false)], &[1]), Vec::<usize>::new());
    }

    #[test]
    fn the_widgets_come_up_with_the_desktop_and_go_back() {
        use crate::tasks::Kin::*;
        let (desk, wall, app, top) = ((3, Own, false), (9, Desktop, false), (7, Other, false), (5, Other, true));
        // As always, and with Show desktop, before and after they are lifted.
        assert_eq!(level(&[top, app, desk, wall], 3, false), Level::Fine);
        assert_eq!(level(&[wall, top, app, desk], 3, false), Level::Up);
        assert_eq!(level(&[(3, Own, true), wall, top, app], 3, true), Level::Fine);
        // The programs came back while the widgets are still lifted, or while the desktop is not down yet.
        assert_eq!(level(&[(3, Own, true), top, app, (8, Other, false), wall], 3, true), Level::Under(8));
        assert_eq!(level(&[app, wall, desk], 3, false), Level::Under(7));
        // The live wallpaper goes below everything that lies on the desktop, but above that.
        let film = (4, Own, false);
        assert_eq!(on_wall(&[(3, Own, true), top, wall, film], 4), Some(5));
        assert_eq!((on_wall(&[(3, Own, true), film, wall], 4), on_wall(&[wall, film], 4)), (None, None));
        // Only windows that are always on top do not end it.
        assert_eq!(level(&[top, (3, Own, true), wall], 3, true), Level::Fine);
    }

    #[test]
    fn nothing_lands_on_something_else() {
        let g = Grid::of(&screen(1920, 1080, 1.0));
        let there = g.cell(3, 3, 4, 3);
        let r = g.free(there, &[there]);
        assert!(!r.meets(&there));
        assert!((r.x - there.x).hypot(r.y - there.y) <= 3.0 * PITCH + 1.0);
        assert_eq!(g.free(there.moved(20.0, -30.0), &[]), there);
    }

    #[test]
    fn widgets_stay_in_sight_on_a_smaller_screen() {
        let w = Widget { x: 1500.0, y: 900.0, w: 360.0, h: 264.0, ..Default::default() };
        let r = on_screen(&w, &screen(1366, 768, 1.0));
        assert!(r.right() <= 1366.0 && r.bottom() <= 728.0);
    }

    #[test]
    fn a_second_screen_to_the_left_counts() {
        let mut left = screen(1280, 1024, 1.0);
        (left.area.left, left.area.right) = (-1280, 0);
        let all = whole(&[screen(1920, 1080, 1.0), left]);
        assert_eq!((all.left, all.top, all.right, all.bottom), (-1280, 0, 1920, 1080));
    }

    #[test]
    fn every_size_fits_the_middle() {
        for s in [screen(1920, 1080, 1.0), screen(1366, 768, 1.0), screen(2560, 1440, 1.25)] {
            let g = Grid::of(&s);
            let (w, h) = ((s.work.right - s.work.left) as f32 / s.scale, (s.work.bottom - s.work.top) as f32 / s.scale);
            for cols in 1..=g.cols.min(6) { for rows in 1..=g.rows.min(4) {
                let there = rect((w - span(cols)) / 2.0 + 20.0, (h - span(rows)) / 2.0 - 20.0, span(cols), span(rows));
                let (x, y) = g.free(there, &[]).middle();
                assert!((x - w / 2.0).abs() < 0.1 && (y - h / 2.0).abs() < 0.1, "{cols} {rows} {x} {y}");
            } }
        }
    }
}
