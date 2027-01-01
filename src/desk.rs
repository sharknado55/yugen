//! The desktop: one window behind all others that covers every screen and holds the widgets.

use crate::faces::{self, grips, radius, Fx};
use crate::geo::{rect, Rect};
use crate::lay::*;
use crate::gpu::*;
use crate::motion::*;
use crate::panel::Page;
use crate::signs;
use crate::index::{self, Picture};
use crate::store::{Kind, Part, State, Widget};
use crate::ui::{act, hit, Act, Ui, Zone};
use crate::{App, Mouse, Screen, Who, RAISED, WALL};

/// The pills at the bottom, among the parts of this window that have names. The widgets have smaller numbers.
const BARS: u32 = 100_000;
use std::{collections::HashMap, sync::atomic::Ordering::Relaxed, time::Instant};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual2};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How long a widget is held before editing starts, in milliseconds.
const HOLD: u64 = 440;
/// How far the pointer may move and still click.
const STILL: f32 = 6.0;

/// All screens together.
pub fn whole(screens: &[Screen]) -> RECT {
    screens.iter().fold(RECT { left: i32::MAX, top: i32::MAX, right: i32::MIN, bottom: i32::MIN }, |a, s| RECT {
        left: a.left.min(s.area.left), top: a.top.min(s.area.top), right: a.right.max(s.area.right), bottom: a.bottom.max(s.area.bottom),
    })
}

struct Slot {
    id: u32,
    layer: Layer,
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
    now: (f32, f32),
    start: Rect,
    drag: Option<Drag>,
    /// It was just taken out of the list of widgets.
    fresh: bool,
    /// Above the bar: the part it becomes there, and whether that is new in it.
    into: Option<(Part, bool)>,
}

/// What can be dragged out of a page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Load { Widget(Kind), Part(Part) }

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
    message: Option<(String, Widget, Option<Part>)>,
    /// Something is dragged and could be dropped to remove it, and whether it is right above that now.
    bin: (bool, bool),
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
    /// The words of the song on its widgets.
    stand: crate::lyrics::Stand,
    months: HashMap<u32, i32>,
}

impl Desk {
    pub fn new(gpu: &Gpu, window: HWND) -> Result<Desk> {
        let mut desk = Desk {
            window, target: None, root: None, under: None, middle: None, veil: None, veiled: Spring::new(0.0, CALM), ghost: None, ghosted: None,
            slots: Vec::new(), bars: Vec::new(), message: None, bin: (false, false), turn: 0, editing: false, held: None, origin: (0.0, 0.0), size: (1, 1),
            region: vec![[-1; 5]], open: false, rang: false, second: 0, icons: HashMap::new(), photos: HashMap::new(), cover: None, stand: crate::lyrics::Stand::new(), months: HashMap::new(),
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
    /// The middle of each widget on the screen, and the way to have one of them drawn anew.
    pub fn middles(&self) -> impl Iterator<Item = (f32, f32)> + '_ { self.slots.iter().map(|s| s.area().middle()) }
    pub fn stale_at(&mut self, i: usize) { if let Some(s) = self.slots.get_mut(i) { s.stale = true } }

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

/// A place on a screen in pixels, from one in dp that are [small] times as large as usual.
fn pixels(r: Rect, s: &Screen, small: f32) -> Rect {
    let r = r.times(s.scale * small);
    rect((r.x + s.work.left as f32).round(), (r.y + s.work.top as f32).round(), r.w.round(), r.h.round())
}

/// The widgets that a screen shows, among them those whose own screen is not there now: how much smaller they are drawn there,
/// and the place of each in dp of that size.
fn shown(all: &[Widget], s: &Screen, screens: &[Screen], snap: bool) -> (f32, Vec<(u32, Rect)>) {
    let kept: Vec<(u32, Kept)> = all.iter().filter_map(|w| {
        let own = if w.screen.is_empty() { s.main } else { w.screen == s.name };
        let guest = !own && s.main && !w.screen.is_empty() && !screens.iter().any(|o| o.name == w.screen);
        (own || guest).then(|| (w.id, Kept::of(w, guest)))
    }).collect();
    let (small, places) = lay(&kept.iter().map(|k| k.1).collect::<Vec<_>>(), room(s), snap);
    (small, kept.iter().map(|k| k.0).zip(places).collect())
}

/// Where the widgets of a setup lie on the main screen: how much smaller everything is, and the places in pixels.
pub fn on_screen(all: &[Widget], main: &Screen, screens: &[Screen], snap: bool) -> (f32, Vec<(u32, Rect)>) {
    let (small, places) = shown(all, main, screens, snap);
    (small, places.into_iter().map(|(id, r)| (id, pixels(r, main, small))).collect())
}

/// The widgets of somebody who is new: the task and clock on the left, the small things on the right.
pub const FIRST: &[Plan] = &[(Kind::Focus, Spot::Start(0), Spot::Start(0), 6, 4), (Kind::Todo, Spot::End(0), Spot::Start(0), 4, 3), (Kind::Timer, Spot::End(0), Spot::Start(3), 4, 2), (Kind::Water, Spot::End(2), Spot::Start(5), 2, 2), (Kind::Weather, Spot::End(0), Spot::Start(5), 2, 2)];

impl App {
    fn main_screen(&self) -> Screen { self.screen_named("").clone() }

    pub fn first(&mut self) { self.st.widgets = self.arrange(FIRST) }

    fn shown_on(&self, s: &Screen) -> (f32, Vec<(u32, Rect)>) { shown(&self.st.widgets, s, &self.screens, self.st.snap) }

    /// From now on the widgets of a screen belong where they lie on it now. What somebody moves there would not fit to their
    /// places on another screen.
    fn stay(&mut self, s: &Screen) {
        let (small, places) = self.shown_on(s);
        let (w, h) = room(s);
        for (id, r) in places {
            let Some(widget) = self.st.widget_mut(id).filter(|w| w.screen.is_empty() || w.screen == s.name) else { continue };
            (widget.x, widget.y, widget.w, widget.h, widget.room) = (r.x, r.y, r.w, r.h, [w, h, small]);
        }
    }

    /// Notes for which screen the widgets of an older version were laid out, as long as they fit.
    fn note_rooms(&mut self) {
        for s in self.screens.clone() {
            let (w, h) = room(&s);
            let own = |k: &Widget| if k.screen.is_empty() { s.main } else { k.screen == s.name };
            if !self.st.widgets.iter().filter(|k| own(k)).all(|k| k.room[2] == 0.0 && k.x + k.w <= w + 0.5 && k.y + k.h <= h + 0.5) || self.shown_on(&s).0 < 1.0 { continue }
            for k in self.st.widgets.iter_mut().filter(|k| own(k)) { k.room = [w, h, 1.0] }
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

    /// New widgets in cells of the main screen, as [plan] lays them out.
    pub fn arrange(&self, places: &[Plan]) -> Vec<Widget> {
        let s = self.main_screen();
        let (w, h) = room(&s);
        let (small, there) = plan(places, (w, h), s.scale);
        places.iter().zip(there).enumerate().map(|(i, (p, r))| Widget { id: i as u32 + 1, x: r.x, y: r.y, w: r.w, h: r.h, room: [w, h, small], ..self.fresh(p.0) }).collect()
    }

    pub fn add(&mut self, kind: Kind) {
        // On the screen with the pointer, as near to it as there is room.
        let mut at = Default::default();
        unsafe { let _ = GetCursorPos(&mut at); }
        self.add_at(kind, at);
    }

    fn add_at(&mut self, kind: Kind, at: POINT) -> u32 {
        let s = self.screen_at(at.x, at.y).clone();
        let screen = if s.main { String::new() } else { s.name.clone() };
        let ((w, h), _) = kind.size();
        self.stay(&s);
        // Where everything is taken, it all gets a little smaller. A guest is what looks for room.
        let small = self.shown_on(&s).0;
        let (all_w, all_h) = room(&s);
        let near = rect(((at.x - s.work.left) as f32 / s.scale / small - span(w) / 2.0).max(0.0), ((at.y - s.work.top) as f32 / s.scale / small - span(h) / 2.0).max(0.0), span(w), span(h));
        let id = self.st.free_id();
        let mut kept: Vec<(u32, Kept)> = self.st.widgets.iter().filter(|w| w.screen == screen).map(|w| (w.id, Kept::of(w, false))).collect();
        kept.push((id, Kept { at: near, room: [all_w, all_h, small], guest: true }));
        let (small, places) = lay(&kept.iter().map(|k| k.1).collect::<Vec<_>>(), (all_w, all_h), self.st.snap);
        self.st.widgets.push(Widget { id, screen, ..self.fresh(kind) });
        for ((id, _), r) in kept.iter().zip(places) { if let Some(w) = self.st.widget_mut(*id) { (w.x, w.y, w.w, w.h, w.room) = (r.x, r.y, r.w, r.h, [all_w, all_h, small]) } }
        self.edit(true);
        id
    }


    pub fn remove(&mut self, id: u32) {
        let Some(at) = self.st.widgets.iter().position(|w| w.id == id) else { return };
        let gone = self.st.widgets.remove(at);
        self.tell(format!("{} removed", gone.kind.name()), gone, None);
    }

    /// Says it for a while, with a way back. That also takes [part] out of the bar again.
    fn tell(&mut self, what: String, gone: Widget, part: Option<Part>) {
        self.desk.message = Some((what, gone, part));
        self.desk.turn += 1;
        self.desk.bars[1].stale = true;
        let turn = self.desk.turn;
        self.after(6_000, act(move |a| if a.desk.turn == turn { a.desk.message = None }));
    }

    fn undo(&mut self) {
        let Some((_, w, part)) = self.desk.message.take() else { return };
        self.st.widgets.push(w);
        if let Some(part) = part { self.st.bar.take(part); self.bar.arranged() }
    }

    /// Editing makes widgets movable. They can be resized, changed and removed too.
    pub fn edit(&mut self, on: bool) {
        if self.desk.editing == on { return }
        self.put_back();
        self.desk.editing = on;
        self.desk.held = None;
        self.desk.ghosted = None;
        self.desk.stale();
        // So Escape is heard. The widgets come in front of the open windows meanwhile, or nobody could see what is moved.
        if on { self.show_all(); crate::come(self.desk.window) } else { self.lower() }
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
        self.note_rooms();
        let places: HashMap<u32, (Rect, f32)> = self.screens.iter().flat_map(|s| { let (small, all) = self.shown_on(s); all.into_iter().map(move |(id, r)| (id, (pixels(r, s, small), s.scale * small))) }).collect();
        let st = &self.st;
        self.desk.slots.retain(|s| {
            let stays = st.widgets.iter().any(|w| w.id == s.id);
            if !stays { s.layer.remove(&parent) }
            stays
        });
        for w in &self.st.widgets {
            let Some(&(goal, scale)) = places.get(&w.id) else { continue };
            let at = match self.desk.slots.iter().position(|s| s.id == w.id) {
                Some(at) => at,
                None => {
                    let Ok(layer) = Layer::new(&self.gpu, &parent) else { continue };
                    let far = |v| Spring::far(v, FOLLOW);
                    let mut held = Spring::new(if now { 1.0 } else { 0.8 }, POP);
                    held.goal = 1.0;
                    self.desk.slots.push(Slot {
                        id: w.id, layer, wave: None, lit: false, place: [far(goal.x), far(goal.y), far(goal.w), far(goal.h)], scale, zones: Vec::new(), hover: None, press: None, pressed: Spring::new(1.0, POP), held,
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
        let hidden = self.covered() && !self.desk.editing && !RAISED.load(Relaxed);
        let App { desk, st, scene, gpu, weather, ticked, screens, song, eased, status, wave, lyrics, ink, .. } = self;
        let (origin, accent) = (desk.origin, scene.accent);
        if st.widgets.iter().any(crate::lyrics::fits) {
            let mut sings = desk.stand.step(seconds);
            desk.stand.follow(lyrics, song.as_ref().filter(|_| st.lyrics.on), true);
            sings |= desk.stand.line.moving() || desk.stand.how.moving();
            if sings { moving = true; desk.stale_ones(st, crate::lyrics::fits) }
        }

        let flows = |w: &Widget| w.kind == Kind::System && w.flows;
        if hidden || !st.widgets.iter().any(flows) { eased.hurry() }
        if std::mem::take(&mut eased.fresh) { desk.stale_ones(st, |w| w.kind == Kind::System && !w.flows) }
        if eased.on() {
            // Quick arcs keep time with the screen. For slow ones it is enough to wake up when they are seen to move.
            moving |= eased.next().is_some_and(|s| s < 0.02);
            // Only where one of its rings changed.
            let new = eased.news();
            desk.stale_ones(st, |w| flows(w) && [w.cpu, w.gpu, w.memory, w.disk, w.down, w.up].iter().zip(new).any(|(shown, new)| *shown && new));
        }

        for slot in &mut desk.slots {
            let Some(w) = st.widget(slot.id) else { continue };
            if let Some(c) = ink.tone(slot.area().middle()) { scene.accent = c }
            let mut again = false;
            let moved = slot.place[0].step(seconds) | slot.place[1].step(seconds);
            for i in 2..4 { again |= slot.place[i].step(seconds) }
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
            // Where only something else shines through the glass, the words stay as they are.
            if (std::mem::take(&mut slot.lit) | moved) && !again {
                let r = slot.area();
                again = !gpu.glaze(&mut slot.layer, scene, Some((r.x.round(), r.y.round())));
                slot.layer.put(r.x.round() - origin.0, r.y.round() - origin.1);
            }
            if again {
                slot.shown = shown;
                slot.stale = false;
                let r = slot.area();
                // It stays in line with the wallpaper to the pixel.
                let (x, y) = (r.x.round(), r.y.round());
                let (dw, dh) = (r.w / slot.scale, r.h / slot.scale);
                let shape = Widget { w: dw, h: dh, ..w.clone() };
                let round = radius(&shape, &scene.look);
                let fx = Fx {
                    round: 0.0, month: desk.months.get(&w.id).copied().unwrap_or(0), photo: desk.photos.get(&w.picture).and_then(|p| p.1.as_ref()),
                    song: song.as_ref(), cover: desk.cover.as_ref(), words: Some((&*lyrics, &desk.stand)), pulse: if w.flows { eased.now } else { eased.to }, battery: status.battery, icons: &desk.icons, bare: false,
                    level: slot.level.at, poured: slot.poured.map(|p| p.0.elapsed().as_secs_f32()), rise: slot.rise.at, ticked,
                    weather: w.place.as_ref().and_then(|p| weather.iter().find(|f| f.place == *p)),
                };
                let (editing, press, hover, accent, id) = (desk.editing, slot.press.map(|i| (i, slot.pressed.at)), slot.hover, scene.accent, slot.id);
                let mut zones = Vec::new();
                let _ = gpu.paint(&mut slot.layer, r.w.round() as u32, r.h.round() as u32, (x, y), slot.scale, scene, |p| {
                    let all = rect(0.0, 0.0, dw, dh);
                    // In its corner, so it also names a widget that is a single button.
                    p.says(rect(2.0, 2.0, 1.0, 1.0), || crate::say::What::Text(w.kind.name().into()));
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
                crate::say::tell(Who::Desk, slot.id, (x, y), slot.scale, || crate::say::Spot::of(&zones));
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
        scene.accent = accent;
        let shown = [desk.editing, desk.message.is_some()];
        let bin = desk.held.as_ref().filter(|h| h.drag == Some(Drag::Move) && h.into.is_none()).map(|h| (true, desk.bars[0].area.has(h.now.0, h.now.1))).unwrap_or((false, false));
        if bin != desk.bin { desk.bin = bin; desk.bars[0].stale = true }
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
                    let binned = i == 0 && bin.0;
                    p.glass(rect(0.0, 0.0, w, h), h / 2.0, Behind::Frost, if binned && bin.1 { alpha(accent, STAIN) } else { NONE });
                    let mut ui = Ui { p, zones: Vec::new(), hover, press, focus: None, accent };
                    if binned {
                        let c = if bin.1 { on(accent) } else { white(0.9) };
                        let long = ui.p.gpu.measure("Drop here to remove", BODY, w, 1).0;
                        ui.p.icon(signs::REMOVE, (w - long) / 2.0 - 18.0, h / 2.0 - 12.0, 24.0, c);
                        ui.p.text("Drop here to remove", (w - long) / 2.0 + 14.0, h / 2.0 - BODY.high() / 2.0, long + 4.0, BODY, c, Side::Left, 1);
                    } else if i == 0 {
                        ui.pill(rect(8.0, 8.0, 100.0, 44.0), "Add", false, act(|a| a.open(Page::Add)));
                        ui.pill(rect(113.0, 8.0, 100.0, 44.0), "Settings", false, act(|a| a.open(Page::Settings)));
                        ui.pill(rect(218.0, 8.0, 100.0, 44.0), "Done", true, act(|a| a.edit(false)));
                    } else {
                        ui.p.text(message, 26.0, 30.0 - BODY.high() / 2.0, w - 140.0, BODY, white(1.0), Side::Left, 1);
                        ui.pill(rect(w - 100.0, 8.0, 92.0, 44.0), "Undo", false, act(|a| a.undo()));
                    }
                    zones = ui.zones;
                });
                crate::say::tell(Who::Desk, BARS + i as u32, (bar.area.x, bar.area.y), s, || crate::say::Spot::of(&zones));
                bar.zones = zones;
            }
            bar.layer.put(bar.area.x - origin.0, bar.area.y - origin.1 + (1.0 - bar.up.at) * 90.0 * s);
            bar.layer.fade(gpu, bar.up.at * 2.0);
        }
        crate::say::keep(Who::Desk, |part| if part >= BARS { shown.get((part - BARS) as usize) == Some(&true) } else { desk.slots.iter().any(|s| s.id == part) });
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
        self.desk.held = Some(Held { id, since: Instant::now(), from, now: from, start, drag: Some(Drag::Move), fresh: false, into: None });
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
            if h.drag.is_some() { self.let_go(h) }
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
                        self.desk.held = if self.desk.editing { Some(Held { id, since: Instant::now(), from, now: from, start, drag: Some(Drag::Move), fresh: false, into: None }) } else { None };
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
                    self.desk.held = Some(Held { id, since: Instant::now(), from: (x, y), now: (x, y), start, fresh: false, into: None, drag: if size { Some(Drag::Size) } else { None } });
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
                    if h.drag.is_some() { self.let_go(h) }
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
                self.open_at(if id.is_some() || !self.st.right { Page::Menu(id) } else { Page::Land }, x as i32, y as i32);
            }
        }
    }

    fn drag(&mut self, x: f32, y: f32) {
        if let Some(h) = &mut self.desk.held { h.now = (x, y) }
        if self.over_bar(x, y) { return }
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
        // Only what shines through its glass is another part of the wallpaper then.
        if matches!(drag, Some(Drag::Size)) { self.desk.slots[i].stale = true } else { self.desk.slots[i].lit = true }
        // Above the place that removes it, it gets small and lands nowhere.
        let bin = drag == Some(Drag::Move) && self.desk.bars[0].area.has(x, y);
        self.desk.slots[i].held.goal = if bin { 0.86 } else { 1.0 };
        self.desk.ghosted = if self.st.snap && !bin { let (s, r, small) = self.landing(id, goal); Some(pixels(r, &s, small)) } else { None };
    }

    /// Where something that lies at [at] would come to rest: the screen, the place on it in dp, and how much smaller those are there.
    fn landing(&self, id: u32, at: Rect) -> (Screen, Rect, f32) {
        let (cx, cy) = at.middle();
        let s = self.screen_at(cx as i32, cy as i32).clone();
        // It keeps its size in dp on a screen with another scale.
        let was = self.desk.slots.iter().find(|s| s.id == id).map_or(s.scale, |s| s.scale);
        let (small, there) = self.shown_on(&s);
        let (w, h) = { let (w, h) = room(&s); (w / small, h / small) };
        let r = rect((at.x - s.work.left as f32) / s.scale / small, (at.y - s.work.top as f32) / s.scale / small, (at.w / was).min(w), (at.h / was).min(h));
        if !self.st.snap {
            return (s, rect(r.x.clamp(0.0, (w - r.w).max(0.0)), r.y.clamp(0.0, (h - r.h).max(0.0)), r.w, r.h), small);
        }
        let taken: Vec<Rect> = there.iter().filter(|t| t.0 != id).map(|t| t.1).collect();
        let least = self.st.widget(id).map_or((1, 1), |w| w.kind.size().1);
        let r = Grid::of((w, h)).free(r, &taken, least);
        (s, r, small)
    }

    /// Above the bar a widget becomes what shows the same there, and the bar makes room for it. Tells whether it is there now.
    fn over_bar(&mut self, x: f32, y: f32) -> bool {
        let Some(h) = self.desk.held.as_ref().filter(|h| h.drag == Some(Drag::Move)) else { return false };
        let (id, into) = (h.id, h.into);
        let Some(part) = self.st.widget(id).and_then(|w| w.kind.part()) else { return false };
        let on = |r: RECT| x >= r.left as f32 && x < r.right as f32 && y >= r.top as f32 && y < r.bottom as f32;
        let who = self.bars().find(|b| self.st.bar.on && b.seen() && on(b.pill())).map(|b| b.who);
        let into = match (who, into) {
            (Some(who), into) => {
                self.use_bar(who);
                let mine = into.unwrap_or((part, !self.st.bar.has(part)));
                if mine.1 { if !self.st.bar.has(part) { self.st.bar.put(part); self.bar.arranged() } self.steer_part(part, x, y) }
                self.desk.ghosted = None;
                Some(mine)
            }
            (None, Some((part, new))) => {
                if new { self.st.bar.take(part) }
                self.forget_part();
                None
            }
            _ => return false,
        };
        if let Some(h) = &mut self.desk.held { h.into = into }
        // The widget itself steps back meanwhile.
        if let Some(s) = self.desk.slots.iter_mut().find(|s| s.id == id) { s.held.goal = if into.is_some() { 0.7 } else { 1.0 } }
        into.is_some()
    }

    /// The button came up at the end of a drag.
    fn let_go(&mut self, h: Held) {
        let gone = if let Some((part, new)) = h.into {
            if new { self.lay_part() }
            self.desk.ghosted = None;
            let Some(at) = self.st.widgets.iter().position(|w| w.id == h.id) else { return };
            let w = self.st.widgets.remove(at);
            if !h.fresh { self.tell(format!("{} is in the bar now", w.kind.name()), w, new.then_some(part)) }
            true
        } else if h.drag == Some(Drag::Move) && self.desk.bars[0].area.has(h.now.0, h.now.1) && self.desk.editing {
            self.desk.ghosted = None;
            if h.fresh { self.st.widgets.retain(|w| w.id != h.id) } else { self.remove(h.id) }
            true
        } else { false };
        if gone { self.settle(false) } else { self.drop_it(h.id) }
    }

    /// Whatever is dragged goes back to where it came from.
    fn put_back(&mut self) {
        let Some(h) = self.desk.held.take().filter(|h| h.drag.is_some()) else { return };
        self.desk.ghosted = None;
        if let Some((part, new)) = h.into { if new { self.st.bar.take(part) } self.forget_part() }
        self.release(h.id);
        if h.fresh { self.st.widgets.retain(|w| w.id != h.id) }
        self.settle(false);
    }

    /// A tile was dragged out of its page and is now what it stands for.
    pub fn carry(&mut self, load: Load, x: f32, y: f32) {
        self.panel_let_go();
        match load {
            Load::Part(part) => { self.st.bar.put(part); self.bar.arranged(); self.steer_part(part, x, y) }
            Load::Widget(kind) => {
                self.close_panel();
                self.edit(true);
                let id = self.add_at(kind, POINT { x: x as i32, y: y as i32 });
                self.settle(false);
                let Some(s) = self.desk.slots.iter_mut().find(|s| s.id == id) else { return };
                let (w, h) = (s.place[2].goal, s.place[3].goal);
                let start = rect(x - w / 2.0, y - h / 2.0, w, h);
                for (spring, to) in s.place.iter_mut().zip([start.x, start.y, w, h]) { spring.jump(to) }
                self.desk.held = Some(Held { id, since: Instant::now(), from: (x, y), now: (x, y), start, drag: Some(Drag::Move), fresh: true, into: None });
            }
        }
        self.carries = Some(load);
    }

    pub fn carry_on(&mut self, kind: Mouse, x: f32, y: f32) {
        let Some(load) = self.carries else { return };
        if !matches!(kind, Mouse::Move | Mouse::Up) { return }
        match load {
            Load::Part(part) => if kind == Mouse::Move { self.steer_part(part, x, y) } else { self.lay_part() },
            Load::Widget(_) => { let o = self.desk.origin; self.desk_mouse(kind, x - o.0, y - o.1) }
        }
        if kind == Mouse::Up { self.carries = None; self.panel.stale = true }
    }

    /// Escape while something is carried.
    pub fn carry_back(&mut self) {
        match self.carries.take() { Some(Load::Part(part)) => { self.st.bar.take(part); self.forget_part() } Some(Load::Widget(_)) => self.put_back(), None => {} }
        self.panel.stale = true;
    }

    /// The mouse was taken away in the middle of it.
    pub fn carry_lost(&mut self) { if let Some(Load::Part(_)) = self.carries { self.lay_part() } if self.carries.take().is_some() { self.panel.stale = true } }

    fn drop_it(&mut self, id: u32) {
        self.desk.ghosted = None;
        let Some(at) = self.desk.slots.iter().find(|s| s.id == id).map(Slot::area) else { return };
        let (s, r, small) = self.landing(id, at);
        self.stay(&s);
        let all = room(&s);
        if let Some(w) = self.st.widget_mut(id) {
            w.screen = if s.main { String::new() } else { s.name };
            (w.x, w.y, w.w, w.h, w.room) = (r.x, r.y, r.w, r.h, [all.0, all.1, small]);
        }
        self.settle(false);
    }

    /// Puts every widget back into cells, one after the other. Where there are too few of them, everything gets a little smaller.
    pub fn tidy(&mut self) {
        for s in self.screens.clone() {
            self.stay(&s);
            let (small, places) = self.shown_on(&s);
            let (w, h) = room(&s);
            let cells = |small: f32| {
                let grid = Grid::of((w / small, h / small));
                places.iter().try_fold(Vec::new(), |mut done: Vec<Rect>, (_, r)| { done.push(grid.open(*r, &done)?); Some(done) })
            };
            let Some((small, all)) = (0..12).map(|n| small * 0.94f32.powi(n)).find_map(|s| Some((s, cells(s)?))) else { continue };
            for ((id, _), r) in places.iter().zip(all) {
                if let Some(k) = self.st.widget_mut(*id).filter(|k| k.screen.is_empty() || k.screen == s.name) { (k.x, k.y, k.w, k.h, k.room) = (r.x, r.y, r.w, r.h, [w, h, small]) }
            }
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
        // While they are arranged, the widgets lie above the programs on purpose.
        if self.desk.editing && level != Level::Up { return }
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

    /// The widgets in front of all programs, and the rest of Yugen in front of the widgets.
    fn show_all(&mut self) {
        self.lift();
        let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        for w in self.bars().map(|b| b.window).chain([self.isle.window, self.panel.window, self.start.window, self.find.window]).collect::<Vec<_>>() { unsafe { let _ = SetWindowPos(w, HWND_NOTOPMOST, 0, 0, 0, 0, still); let _ = SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, still); } }
    }

    fn lift(&mut self) {
        RAISED.store(true, Relaxed);
        unsafe { let _ = SetWindowPos(self.desk.window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
    }

    /// Puts the live wallpaper between the desktop of Windows and whatever lies on that.
    pub fn lift_film(&self, film: HWND) {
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

    /// Puts all windows away, or brings back those that were. Windows forgets them as soon as another one was opened meanwhile, and
    /// some of its ways to show the desktop never bring them back.
    pub fn show_desktop(&mut self) {
        if !crate::pretended().is_empty() { return }
        let there = crate::tasks::standing(self.desk.window);
        // Those that are always on top may stay where they are.
        if there.iter().all(|w| w.1) {
            let away = std::mem::take(&mut self.put_away.0);
            crate::trace(|| format!("{} windows come back", away.len()));
            index::desktop(false);
            // Windows is asked first, because it knows best how they were.
            self.after(350, crate::ui::act(move |a| { crate::tasks::give_back(away.clone()); a.climb_soon() }));
        } else {
            self.put_away = (there.into_iter().map(|w| w.0).collect(), Some(Instant::now()));
            index::desktop(true);
        }
        self.climb_soon();
    }

    /// A window that was opened by hand since then is not brought back again. While they are put away one after the other, each
    /// one is in front for a moment.
    pub fn took_out(&mut self, window: isize) {
        if self.put_away.1.is_some_and(|t| t.elapsed().as_millis() > 1000) && !unsafe { IsIconic(HWND(window as *mut _)) }.as_bool() { self.put_away.0.retain(|w| *w != window) }
    }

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
    fn widgets_stay_in_sight_on_a_smaller_screen() {
        let w = Widget { id: 1, x: 1500.0, y: 900.0, w: 360.0, h: 264.0, ..Default::default() };
        let (small, screen) = (screen(1366, 768, 1.0), screen(1920, 1080, 1.0));
        let other = Widget { id: 2, screen: "gone".into(), ..w.clone() };
        let (_, all) = on_screen(&[w.clone(), other], &small, &[small.clone()], true);
        assert!(all.len() == 2 && all.iter().all(|a| a.1.right() <= 1366.0 && a.1.bottom() <= 728.0) && !all[0].1.meets(&all[1].1));
        // One that has a screen of its own is not shown on this one.
        let second = Screen { name: "b".into(), main: false, ..screen.clone() };
        assert_eq!(on_screen(&[Widget { screen: "b".into(), ..w }], &screen, &[screen.clone(), second], true).1, []);
    }

    #[test]
    fn a_second_screen_to_the_left_counts() {
        let mut left = screen(1280, 1024, 1.0);
        (left.area.left, left.area.right) = (-1280, 0);
        let all = whole(&[screen(1920, 1080, 1.0), left]);
        assert_eq!((all.left, all.top, all.right, all.bottom), (-1280, 0, 1920, 1080));
    }
}
