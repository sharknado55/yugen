//! The Start menu: a drop of glass out of the start button with a search, pinned apps and folders, the apps used most, and
//! all apps from A to Z.

use crate::drop::{Drop, Stage};
use crate::field::Field;
use crate::find::{gather, Hit, Seen};
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::index::{self, File, Picture};
use crate::motion::*;
use crate::panel::{place_in, words_in, Page};
use crate::say::Spot;
use crate::signs;
use crate::behind::seen;
use crate::store::{Edge, Menu, Tile};
use crate::tasks;
use crate::ui::{act, Act};
use crate::{App, Mouse, Who};
use std::{cell::Cell, collections::HashMap, time::{Duration, Instant}};
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectComposition::IDCompositionTarget;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PAD: f32 = 20.0;
const FIELD: f32 = 54.0;
const FOOT: f32 = 72.0;
/// The width of one pinned app.
const CELL: f32 = 102.0;
const TILE: f32 = 58.0;
const ROW: f32 = 50.0;
const HEAD: f32 = 40.0;
const LETTER: f32 = 34.0;
/// How far from the middle of an app another one has to be to form a folder with it.
const NEAR: f32 = 24.0;
const NAME: Style = Style(13.0, 500.0, 0.0, 1.3);
const TYPED: Style = Style(19.0, 500.0, 0.0, 1.3);

thread_local! {
    /// How many apps stand in a row, and whether they have their names below them.
    static GRID: Cell<(usize, bool)> = const { Cell::new((6, true)) };
}

fn cols() -> usize { GRID.get().0 }
/// The height of one pinned app.
fn deep() -> f32 { if GRID.get().1 { 104.0 } else { 80.0 } }
fn wide() -> f32 { CELL * cols() as f32 + 2.0 * PAD }

/// What lies under the pointer.
#[derive(Clone, PartialEq, Debug)]
enum Thing {
    /// A pinned app or a folder, by its place.
    Tile(usize),
    /// An app in the open folder.
    Inner(usize),
    App(index::App),
    /// The name of the open folder.
    Name,
    /// The glass around it.
    Well,
    /// A letter in the list. A click shows all of them.
    Letter(char),
    Jump(char),
    Hit(usize),
    Field,
}

/// Something that is dragged, or may be.
struct Held {
    tile: Tile,
    /// Its place among the pinned ones, and in which folder it was.
    from: Option<usize>,
    folder: Option<usize>,
    start: (f32, f32),
    moved: bool,
    /// Where it would go, or what it would form a folder with.
    gap: Option<usize>,
    onto: Option<usize>,
}

/// What the menu of the right button is about.
#[derive(Clone)]
pub enum Chosen { App(index::App), Folder(usize), File(index::File) }

pub struct Start {
    pub window: HWND,
    target: Option<IDCompositionTarget>,
    glass: Option<Layer>,
    layer: Option<Layer>,
    drop: Drop,
    home: Rect,
    pub stage: Stage,
    /// The bar it came out of.
    pub of: Who,
    pub open: bool,
    up: Spring,
    show: Spring,
    area: Rect,
    scale: f32,
    scroll: Spring,
    /// How much there is to scroll.
    whole: f32,
    pub field: Field,
    hits: Vec<Hit>,
    files: Vec<File>,
    picked: usize,
    glide: Flow,
    pub icons: HashMap<String, Option<ID2D1Bitmap1>>,
    /// How round it is, from the look.
    pub round: f32,
    /// Its glass is the clear one.
    pub clear: bool,
    pub turn: u32,
    zones: Vec<(Rect, Thing, Act)>,
    mouse: (f32, f32),
    hover: Option<Thing>,
    /// What the arrow keys are on.
    focus: Option<Thing>,
    press: Option<Thing>,
    pressed: Spring,
    held: Option<Held>,
    /// Where each pinned app is right now, so they glide when the order changes.
    spots: HashMap<String, (Spring, Spring)>,
    folder: Option<usize>,
    unfold: Spring,
    naming: Option<Field>,
    /// All letters in place of the list.
    letters: bool,
    power: Spring,
    pub chosen: Option<Chosen>,
    pub blink: (bool, Instant),
    pub stale: bool,
}

impl Start {
    pub fn new(gpu: &Gpu, window: HWND) -> Result<Start> {
        let mut start = Start {
            window, target: None, glass: None, layer: None, drop: Drop::new(), home: Rect::default(), stage: Stage::default(), of: Who::Bar, open: false, up: Spring::new(0.0, SWIFT), show: Spring::new(0.0, CALM),
            area: Rect::default(), scale: 1.0, scroll: Spring::far(0.0, SWIFT), whole: 0.0, field: Field::default(), hits: Vec::new(), files: Vec::new(), picked: 0, glide: Flow::new(0.0), icons: HashMap::new(), round: 0.5, clear: false, turn: 0,
            zones: Vec::new(), mouse: (-1.0, -1.0), hover: None, focus: None, press: None, pressed: Spring::new(1.0, POP), held: None, spots: HashMap::new(), folder: None, unfold: Spring::new(0.0, FOLLOW), naming: None,
            letters: false, power: Spring::new(0.0, FOLLOW), chosen: None, blink: (true, Instant::now()), stale: false,
        };
        start.attach(gpu)?;
        Ok(start)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.window)?;
        (self.glass, self.layer, self.target) = (Some(Layer::new(gpu, &top)?), Some(Layer::new(gpu, &top)?), Some(target));
        self.stale = true;
        Ok(())
    }

    pub fn drop_layers(&mut self) {
        self.icons.clear();
        (self.glass, self.layer, self.target) = (None, None, None);
    }

    /// Its glass as it is now, for the bar to melt into.
    pub fn body(&self) -> Option<(Body, f32)> { (self.open || self.up.at > 0.0).then(|| (self.glass_now(), self.drop.melt.at)) }

    /// What scrolls, how far, and its scale.
    pub fn reel(&mut self) -> Option<(&mut Spring, f32, f32)> { let most = self.whole - self.view().h; (self.open && !self.typed() && !self.letters).then_some((&mut self.scroll, most, self.scale)) }

    pub fn place(&self) -> Option<Rect> { (self.open || self.up.at > 0.0).then_some(self.area) }

    fn glass_now(&self) -> Body {
        let (r, up) = (self.drop.rect(), self.up.at.clamp(0.0, 1.0));
        Body { r, round: (self.round * 64.0 * self.scale).min(r.w.min(r.h) / 2.0), soft: if self.clear { 0.0 } else { up }, dark: 0.34 * up }
    }

    fn high(&self) -> f32 { self.area.h / self.scale }
    fn typed(&self) -> bool { !self.field.text.trim().is_empty() }

    fn awake(&mut self) {
        self.blink = (true, Instant::now() + Duration::from_millis(530));
        self.stale = true;
    }

    /// The part that scrolls.
    fn view(&self) -> Rect { rect(0.0, PAD + FIELD + 10.0, wide(), (self.high() - PAD - FIELD - 10.0 - FOOT).max(10.0)) }

    fn slide(&mut self, to: f32) { self.scroll.kind = SWIFT; self.scroll.goal = to.clamp(0.0, (self.whole - self.view().h).max(0.0)) }

    /// How high the open folder is, with [n] apps in it.
    fn well(n: usize) -> f32 { 56.0 + deep() * n.div_ceil(cols()).max(1) as f32 + 6.0 }
}

/// The place of the pinned app [i], from the top of the grid. An open folder pushes the rows below it down.
fn cell(i: usize, folder: Option<(usize, f32)>) -> (f32, f32) {
    let row = i / cols();
    let more = folder.filter(|f| row > f.0 / cols()).map_or(0.0, |f| f.1);
    (PAD + CELL * (i % cols()) as f32, deep() * row as f32 + more)
}

fn first(name: &str) -> char { name.chars().next().filter(|c| c.is_alphabetic()).map_or('#', |c| c.to_uppercase().next().unwrap_or(c)) }

/// All apps by their letters, those with other signs in front.
fn sorted(apps: &[index::App]) -> Vec<(char, Vec<&index::App>)> {
    let mut all: Vec<&index::App> = apps.iter().collect();
    all.sort_by_cached_key(|a| (first(&a.name) != '#', a.name.to_lowercase()));
    let mut out: Vec<(char, Vec<&index::App>)> = Vec::new();
    for a in all { let c = first(&a.name); match out.last_mut().filter(|l| l.0 == c) { Some(l) => l.1.push(a), None => out.push((c, vec![a])) } }
    out
}

impl App {
    pub fn toggle_start(&mut self) {
        if self.start.open { return self.close_start() }
        if !self.st.bar.on || self.bar.ground.fullscreen { return }
        self.close_find();
        self.panel_away();
        self.tries(1);
        let peek = self.take_peek();
        self.start.of = self.bar.who;
        if self.st.tiles.is_none() { self.st.tiles = Some(self.st.pins.iter().flatten().map(|a| Tile { name: String::new(), apps: vec![a.clone()] }).collect()) }
        let (home, all, scale, front, edge) = self.start_place();
        let menu = self.st.menu.clone();
        GRID.set((menu.cols as usize, menu.names));
        let s = &mut self.start;
        s.scale = scale;
        // The screen without the bar.
        let mut rest = all;
        match edge { Edge::Bottom => rest.h = front - all.y, Edge::Top => (rest.y, rest.h) = (front, all.bottom() - front), Edge::Left => (rest.x, rest.w) = (front, all.right() - front), Edge::Right => rest.w = front - all.x }
        let (w, h) = (wide() * scale, menu.high.min(rest.h / scale - 24.0) * scale);
        let (gap, near) = (10.0 * scale, 9.0 * scale);
        let r = if menu.middle { rect(rest.x + (rest.w - w) / 2.0, rest.y + (rest.h - h) / 2.0, w, h) } else if edge.side() {
            rect(if edge == Edge::Left { front } else { front - w }, (home.y - near).min(all.bottom() - h - gap).max(all.y + gap), w, h)
        } else { rect((home.x - near).min(all.right() - w - gap).max(all.x + gap), if edge == Edge::Top { front } else { front - h }, w, h) };
        s.area = rect(r.x.round(), r.y.round(), w.round(), h.round());
        s.home = home;
        if s.up.at == 0.0 {
            s.drop.jump(peek.unwrap_or(home));
            // One pixel less than the screen, so nobody takes it for a game.
            s.stage.set(rect(all.x, all.y + 1.0, all.w, all.h - 1.0));
        }
        s.drop.go(s.area);
        (s.open, s.up.goal, s.letters, s.naming, s.held, s.focus, s.press) = (true, 1.0, false, None, None, None, None);
        (s.field, s.hits, s.files, s.picked, s.folder) = (Field::default(), Vec::new(), Vec::new(), 0, None);
        s.scroll.jump(0.0);
        s.unfold.jump(0.0);
        s.power.jump(0.0);
        s.show.jump(0.0);
        s.show.goal = 1.0;
        s.spots.clear();
        s.mouse = (-1.0, -1.0);
        s.hover = None;
        s.awake();
        let (stage, window) = (s.stage.screen, s.window);
        s.stage.cut(window, home);
        unsafe { let _ = SetWindowPos(window, HWND_TOPMOST, stage.x as i32, stage.y as i32, stage.w as i32, stage.h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW); }
        crate::come(window);
        self.bar.stale = true;
        index::apps();
        self.start_icons();
    }

    pub fn close_start(&mut self) {
        let s = &mut self.start;
        if !s.open { return }
        self.start_name();
        self.start_back();
        let s = &mut self.start;
        (s.open, s.show.goal) = (false, 0.0);
        s.up.shut();
        s.turn += 1;
        s.drop.go(s.home);
        // Often it is opened again at once, and reading them takes longer than all the rest.
        let turn = s.turn;
        self.after(15_000, act(move |a| if a.start.turn == turn && !a.start.open { a.start.icons.clear() }));
        self.bar.stale = true;
    }

    /// Closes it when another window came to the front. Its own menu does not count. The look is a moment later, because
    /// one window is left before the next one is entered.
    pub fn start_gone(&mut self) {
        if !self.start.open { return }
        self.after(60, act(|a| {
            let front = unsafe { GetForegroundWindow() };
            if crate::pretended().is_empty() && front != a.start.window && a.panel.shown() != Some(Page::Start) { a.close_start() }
        }));
    }

    /// Asks for the icons that are not there yet, those that are seen first in front.
    pub fn start_icons(&mut self) {
        let s = &mut self.start;
        if !s.open { return }
        let mut asks: Vec<String> = Vec::new();
        let mut used: Vec<_> = self.st.used.iter().collect();
        used.sort_by_key(|u| std::cmp::Reverse(u.1));
        let list = sorted(&self.find.apps);
        for p in self.st.tiles.iter().flatten().flat_map(|t| &t.apps).map(|a| &a.path).chain(used.iter().map(|u| &u.0).filter(|p| self.find.apps.iter().any(|a| a.path == **p))).chain(list.iter().flat_map(|l| &l.1).map(|a| &a.path)) {
            if !s.icons.contains_key(p) { s.icons.insert(p.clone(), None); asks.push(p.clone()) }
        }
        if !asks.is_empty() { index::icons(asks, (32.0 * s.scale).round() as i32) }
        s.stale = true;
    }

    pub fn start_icon(&mut self, path: &str, icon: &Option<Picture>) {
        if !self.start.open || !self.start.icons.contains_key(path) { return }
        let made = icon.as_ref().and_then(|(w, h, pixels)| self.gpu.bitmap(*w, *h, pixels).ok());
        self.start.icons.insert(path.into(), made);
        self.start.stale = true;
    }

    pub fn start_seek(&mut self) {
        let s = &mut self.start;
        s.stale = true;
        if !s.typed() { s.hits.clear(); s.files.clear(); return }
        let hits = gather(&self.st, &self.find.apps, &s.files, s.field.text.trim(), ((s.view().h - 8.0) / ROW) as usize);
        let kept = s.hits.get(s.picked).filter(|_| s.picked > 0).and_then(|h| hits.iter().position(|n| n == h)).unwrap_or(0);
        let asks: Vec<String> = hits.iter().filter_map(Hit::path).filter(|p| !s.icons.contains_key(*p)).map(String::from).collect();
        for p in &asks { s.icons.insert(p.clone(), None); }
        if !asks.is_empty() { index::icons(asks, (32.0 * s.scale).round() as i32) }
        (s.hits, s.picked) = (hits, kept);
        s.glide.go(kept as f32);
    }

    pub fn start_files(&mut self, files: Vec<File>) {
        self.start.files = files;
        self.start_seek();
    }

    fn start_sought(&mut self) {
        let s = &mut self.start;
        s.awake();
        s.turn += 1;
        s.picked = 0;
        s.focus = None;
        let turn = s.turn;
        self.start_seek();
        if self.start.field.text.trim().chars().count() < 2 { self.start.files.clear(); return }
        self.after(110, act(move |a| if a.start.turn == turn && a.start.open { index::files(START | turn, a.start.field.text.trim()) }));
    }

    fn start_run(&mut self, app: &index::App) {
        self.st.opened(&app.path);
        index::open(&app.path);
        self.close_start();
    }

    /// Keeps the name that was typed for a folder.
    fn start_name(&mut self) {
        let Some(name) = self.start.naming.take() else { return };
        if let Some(t) = self.start.folder.and_then(|i| self.st.tiles.as_mut()?.get_mut(i)) { t.name = name.text.trim().into() }
        self.start.stale = true;
    }

    fn start_fold(&mut self, to: Option<usize>) {
        self.start_name();
        let s = &mut self.start;
        // From one folder to another it starts anew, at the new place.
        if to.is_some() && s.folder.is_some_and(|f| Some(f) != to) { s.unfold.jump(0.0) }
        match to { Some(_) => (s.folder, s.unfold.goal) = (to, 1.0), None => s.unfold.goal = 0.0 }
        s.stale = true;
        if let Some(i) = to {
            // All of it should be seen.
            let n = self.st.tiles.iter().flatten().nth(i).map_or(0, |t| t.apps.len());
            let low = HEAD + deep() * (i / cols() + 1) as f32 + Start::well(n);
            let view = s.view().h;
            s.whole = s.whole.max(low);
            if low > s.scroll.goal + view { s.slide(low - view) }
        }
    }

    pub fn start_rename(&mut self, i: usize) {
        self.start_fold(Some(i));
        let name = self.st.tiles.iter().flatten().nth(i).map_or(String::new(), |t| t.name.clone());
        self.start.naming = Some(Field::new(&name));
        self.start.awake();
    }

    pub fn start_ungroup(&mut self, i: usize) {
        let Some(tiles) = &mut self.st.tiles else { return };
        if i >= tiles.len() { return }
        let old = tiles.remove(i);
        for (n, a) in old.apps.into_iter().enumerate() { tiles.insert(i + n, Tile { name: String::new(), apps: vec![a] }) }
        (self.start.folder, self.start.naming) = (None, None);
        self.start.unfold.jump(0.0);
        self.start.stale = true;
    }

    pub fn start_pinned(&self, path: &str) -> bool { self.st.tiles.iter().flatten().any(|t| t.apps.iter().any(|a| a.path == path)) }

    pub fn start_pin(&mut self, app: &index::App, on: bool) {
        let tiles = self.st.tiles.get_or_insert_with(Vec::new);
        for t in tiles.iter_mut() { t.apps.retain(|a| a.path != app.path) }
        if on { tiles.push(Tile { name: String::new(), apps: vec![app.clone()] }) }
        self.start_tidy();
    }

    /// Folders without apps go, and one that has a single app left is that app.
    fn start_tidy(&mut self) {
        let s = &mut self.start;
        s.stale = true;
        let Some(tiles) = &mut self.st.tiles else { return };
        let open = s.folder.and_then(|i| tiles.get(i)).filter(|t| t.apps.len() > 1).map(|t| t.apps[0].path.clone());
        tiles.retain(|t| !t.apps.is_empty());
        for t in tiles.iter_mut() { if t.apps.len() == 1 { t.name.clear() } }
        s.folder = open.and_then(|p| tiles.iter().position(|t| t.apps[0].path == p));
        if s.folder.is_none() { s.unfold.jump(0.0); s.naming = None }
    }

    // Dragging.

    fn start_drag(&mut self, x: f32, y: f32) {
        let App { start: s, st, .. } = self;
        let view = s.view();
        let Some(h) = &mut s.held else { return };
        let Some(tiles) = &mut st.tiles else { return };
        if !h.moved {
            if (x - h.start.0).hypot(y - h.start.1) < 8.0 { return }
            h.moved = true;
            s.press = None;
            if let Some(f) = h.folder {
                if let Some(t) = tiles.get_mut(f) { t.apps.retain(|a| a.path != h.tile.apps[0].path) }
            } else {
                // One from the list that is pinned already moves.
                if h.from.is_none() { h.from = tiles.iter().position(|t| t.apps.len() == 1 && t.apps[0].path == h.tile.apps[0].path) }
                if let Some(i) = h.from {
                    tiles.remove(i);
                    h.gap = Some(i);
                    s.folder = None;
                    s.unfold.jump(0.0);
                }
            }
        }
        let fold = s.folder.filter(|_| s.unfold.at > 0.0).and_then(|i| Some((i, Start::well(tiles.get(i)?.apps.len()) * s.unfold.at)));
        let gy = y - view.y + s.scroll.at - HEAD;
        let n = tiles.len();
        let cells = n + h.gap.is_some() as usize;
        h.onto = None;
        let found = (0..cells.max(1)).find(|c| { let (cx, cy) = cell(*c, fold); rect(cx, cy, CELL, deep()).has(x, gy) });
        match found {
            Some(c) if h.gap != Some(c) && c < cells => {
                let t = if h.gap.is_some_and(|g| c > g) { c - 1 } else { c };
                let (cx, cy) = cell(c, fold);
                let far = x - cx - CELL / 2.0;
                let joins = h.tile.apps.len() == 1 && !tiles[t].apps.iter().any(|a| a.path == h.tile.apps[0].path);
                if joins && far.abs() < NEAR && (gy - cy - 10.0 - TILE / 2.0).abs() < NEAR + 6.0 { h.onto = Some(t) }
                else if far.abs() >= NEAR || !joins { h.gap = Some(if far < 0.0 { t } else { t + 1 }) }
            }
            Some(_) => if n == 0 { h.gap = Some(0) },
            // Behind the last one, or away from the pinned apps.
            None => {
                let end = cell(cells.max(1) - 1, fold).1 + deep();
                if view.has(x, y) && gy > -HEAD && gy < end { h.gap = Some(n) } else { h.gap = None }
            }
        }
        s.stale = true;
    }

    fn start_drop(&mut self) {
        let App { start: s, st, .. } = self;
        let Some(h) = s.held.take() else { return };
        s.stale = true;
        if !h.moved { return }
        let tiles = st.tiles.get_or_insert_with(Vec::new);
        // What is let go somewhere else goes back.
        if h.onto.is_none() && h.gap.is_none() { return self.start_return(h) }
        // An app is only pinned once.
        let one = (h.tile.apps.len() == 1).then(|| h.tile.apps[0].path.clone());
        if let Some(p) = &one { for t in tiles.iter_mut().filter(|t| t.apps.len() > 1) { t.apps.retain(|a| a.path != *p) } }
        match (h.onto, h.gap) {
            (Some(i), _) if i < tiles.len() => tiles[i].apps.extend(h.tile.apps),
            (_, gap) => { let to = gap.unwrap_or(tiles.len()).min(tiles.len()); tiles.insert(to, h.tile) }
        }
        self.start_tidy();
    }

    fn start_return(&mut self, h: Held) {
        let tiles = self.st.tiles.get_or_insert_with(Vec::new);
        match (h.folder, h.from) {
            (Some(f), _) if f < tiles.len() => tiles[f].apps.extend(h.tile.apps),
            (_, Some(i)) => tiles.insert(i.min(tiles.len()), h.tile),
            (Some(_), None) => tiles.push(h.tile),
            _ => {}
        }
        self.start_tidy();
    }

    /// The mouse was taken away, or the menu closes, while something was held.
    pub fn start_back(&mut self) {
        if let Some(h) = self.start.held.take() { if h.moved { self.start_return(h) } }
        if self.start.press.take().is_some() { self.start.pressed.goal = 1.0; self.start.stale = true }
    }

    // Mouse and keys.

    fn start_at(&self, x: f32, y: f32) -> Option<(Thing, Act)> { self.start.zones.iter().rev().find(|z| z.0.has(x, y)).map(|z| (z.1.clone(), z.2.clone())) }

    pub fn start_mouse(&mut self, kind: Mouse, x: f32, y: f32) {
        let s = &mut self.start;
        if !s.open { return }
        let (px, py) = (x + s.stage.screen.x, y + s.stage.screen.y);
        let (x, y) = ((px - s.area.x) / s.scale, (py - s.area.y) / s.scale);
        if kind == Mouse::Down && !s.area.has(px, py) { return self.close_start() }
        let moved = (x, y) != s.mouse;
        if kind != Mouse::Leave { s.mouse = (x, y) } else { s.mouse = (-1.0, -1.0) }
        let over = if kind == Mouse::Leave { None } else { self.start_at(x, y) };
        let s = &mut self.start;
        match kind {
            Mouse::Move | Mouse::Leave => {
                if s.held.is_some() { if kind == Mouse::Move { self.start_drag(x, y) } return }
                let over = over.map(|o| o.0);
                if moved && over != s.hover {
                    if let Some(Thing::Hit(i)) = over { s.picked = i; s.glide.go(i as f32) }
                    s.hover = over;
                    s.focus = None;
                    s.stale = true;
                }
            }
            Mouse::Down => {
                if s.naming.is_some() && !matches!(over, Some((Thing::Name, _))) { self.start_name() }
                let s = &mut self.start;
                let Some((thing, _)) = over else { return };
                let tiles = self.st.tiles.as_deref().unwrap_or_default();
                let held = |tile: Tile, from, folder| Some(Held { tile, from, folder, start: (x, y), moved: false, gap: None, onto: None });
                s.held = match &thing {
                    Thing::Tile(i) => tiles.get(*i).and_then(|t| held(t.clone(), Some(*i), None)),
                    Thing::Inner(i) => s.folder.and_then(|f| tiles.get(f)?.apps.get(*i)).and_then(|a| held(Tile { name: String::new(), apps: vec![a.clone()] }, None, s.folder)),
                    Thing::App(a) => held(Tile { name: String::new(), apps: vec![a.clone()] }, None, None),
                    _ => None,
                };
                if thing == Thing::Field { let to = place_in(&self.gpu, &s.field, typed_area(), x, TYPED); s.field.go(to, false); s.awake() }
                s.press = Some(thing);
                s.pressed.jump(0.92);
                s.stale = true;
            }
            Mouse::Up => {
                s.pressed.goal = 1.0;
                s.stale = true;
                let was = s.press.take();
                if s.held.as_ref().is_some_and(|h| h.moved) { return self.start_drop() }
                s.held = None;
                if let Some((thing, act)) = over { if Some(&thing) == was.as_ref() { act(self) } }
            }
            Mouse::Right => {
                let app = match over.map(|o| o.0) {
                    Some(Thing::Tile(i)) => self.st.tiles.iter().flatten().nth(i).map(|t| if t.apps.len() > 1 { Chosen::Folder(i) } else { Chosen::App(t.apps[0].clone()) }),
                    Some(Thing::Inner(i)) => s.folder.and_then(|f| self.st.tiles.as_ref()?.get(f)?.apps.get(i)).map(|a| Chosen::App(a.clone())),
                    Some(Thing::App(a)) => Some(Chosen::App(a)),
                    Some(Thing::Hit(i)) => match s.hits.get(i) { Some(Hit::App(a)) => Some(Chosen::App(a.clone())), Some(Hit::File(f)) => Some(Chosen::File(f.clone())), _ => None },
                    _ => None,
                };
                if app.is_none() { return }
                s.chosen = app;
                self.open_at(Page::Start, px as i32, py as i32);
            }
            Mouse::Middle => {}
        }
    }

    pub fn start_wheel(&mut self, by: f32) {
        let s = &mut self.start;
        if !s.open || s.typed() || s.letters { return }
        let most = (s.whole - s.view().h).max(0.0);
        roll(&mut s.scroll, by, 130.0, most);
        s.stale = true;
    }

    pub fn start_char(&mut self, c: char) {
        if !self.start.open || unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 && unsafe { GetKeyState(VK_MENU.0 as i32) } >= 0 { return }
        if let Some(name) = &mut self.start.naming { name.put(&c.to_string()); return self.start.awake() }
        // A space alone looks for nothing.
        if c == ' ' && self.start.field.text.is_empty() { return }
        self.start.field.put(&c.to_string());
        self.start_sought();
    }

    pub fn start_key(&mut self, key: VIRTUAL_KEY) {
        if !self.start.open { return }
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        let window = self.start.window;
        if let Some(name) = &mut self.start.naming {
            if matches!(key, VK_RETURN | VK_ESCAPE) { return self.start_name() }
            if name.key(key, ctrl, shift, window) { self.start.awake() }
            return;
        }
        let s = &mut self.start;
        let n = s.hits.len();
        match key {
            VK_ESCAPE => {
                if s.held.is_some() { self.start_back() }
                else if !s.field.text.is_empty() { s.field = Field::default(); self.start_sought() }
                else if s.letters { s.letters = false; s.stale = true }
                else { self.close_start() }
            }
            VK_RETURN => {
                if n > 0 { return self.start_hit(self.start.picked) }
                let Some(on) = s.focus.clone() else { return };
                if let Some(z) = s.zones.iter().find(|z| z.1 == on) { let go = z.2.clone(); go(self) }
            }
            VK_UP | VK_DOWN | VK_TAB if n > 0 => {
                let back = key == VK_UP || key == VK_TAB && shift;
                s.picked = if back { (s.picked + n - 1) % n } else { (s.picked + 1) % n };
                s.glide.go(s.picked as f32);
                s.stale = true;
            }
            VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_TAB if !s.typed() => self.start_walk(match key { VK_UP => (0.0, -1.0), VK_DOWN => (0.0, 1.0), VK_LEFT => (-1.0, 0.0), VK_TAB if shift => (-1.0, 0.0), _ => (1.0, 0.0) }),
            _ => {
                let before = s.field.text.clone();
                if s.field.key(key, ctrl, shift, window) { if s.field.text != before { self.start_sought() } else { self.start.awake() } }
            }
        }
    }

    /// Goes to the nearest thing in one direction.
    fn start_walk(&mut self, way: (f32, f32)) {
        let s = &mut self.start;
        let good = |t: &Thing| !matches!(t, Thing::Field | Thing::Well);
        let now = s.focus.as_ref().and_then(|f| s.zones.iter().find(|z| z.1 == *f)).map(|z| z.0);
        let next = match now {
            None => s.zones.iter().find(|z| good(&z.1)),
            Some(r) => {
                let (x, y) = r.middle();
                s.zones.iter().filter(|z| good(&z.1) && Some(&z.1) != s.focus.as_ref()).filter_map(|z| {
                    let (dx, dy) = (z.0.middle().0 - x, z.0.middle().1 - y);
                    let (along, aside) = if way.0 != 0.0 { (dx * way.0, dy.abs()) } else { (dy * way.1, dx.abs()) };
                    (along > 4.0 && (way.0 == 0.0 || aside < 30.0)).then_some((along + aside * 2.0, z))
                }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
            }
        };
        let Some((r, thing, _)) = next.cloned() else { return };
        s.focus = Some(thing);
        let view = s.view();
        let (over, under) = (view.y + 10.0 - r.y, r.bottom() - view.bottom() + 10.0);
        if over > 0.0 { s.slide(s.scroll.goal - over) } else if under > 0.0 { s.slide(s.scroll.goal + under) } else if way.1 != 0.0 { s.slide(s.scroll.goal + way.1 * 30.0) }
        s.stale = true;
    }

    fn start_hit(&mut self, i: usize) {
        let Some(hit) = self.start.hits.get(i).cloned() else { return };
        self.close_start();
        self.follow(hit);
    }

    // Drawing.

    pub fn start_frame(&mut self, seconds: f32) -> bool {
        if !self.start.open && self.start.up.at == 0.0 && self.start.up.goal == 0.0 { return false }
        // What is held at the upper or lower end moves the list along.
        if let Some(h) = &self.start.held {
            let view = self.start.view();
            let y = self.start.mouse.1;
            let by = if !h.moved { 0.0 } else if y < view.y + 36.0 { -900.0 } else if y > view.bottom() - 36.0 { 900.0 } else { 0.0 };
            if by != 0.0 {
                let to = self.start.scroll.goal + by * seconds;
                self.start.slide(to);
                let (x, y) = self.start.mouse;
                self.start_drag(x, y);
            }
        }
        let bar_body = { let b = self.bar_of(self.start.of); (b.body(), b.edge) };
        let App { start: s, gpu, scene, behind, st, find, bar, .. } = self;
        let scene = seen(behind, scene, Who::Start);
        let running = s.drop.step(seconds);
        let faded = s.up.step(seconds) | s.show.step(seconds);
        if running { bar.stale = true }
        if !s.open && s.up.at < 0.02 && s.drop.left() < 4.0 {
            s.up.jump(0.0);
            // Nothing of it stays in memory while it is closed.
            s.hits.clear();
            s.files.clear();
            s.zones.clear();
            s.spots.clear();
            for l in [&mut s.glass, &mut s.layer].into_iter().flatten() { l.clear() }
            unsafe { let _ = ShowWindow(s.window, SW_HIDE); }
            bar.stale = true;
            gpu.rest();
            return false;
        }
        let mut moving = s.scroll.step(seconds) | s.glide.step(seconds) | s.pressed.step(seconds) | s.unfold.step(seconds) | s.power.step(seconds);
        if s.unfold.goal == 0.0 && s.unfold.at == 0.0 && s.folder.is_some() { s.folder = None; s.naming = None }
        for (x, y) in s.spots.values_mut() { moving |= x.step(seconds) | y.step(seconds) }
        if running || faded || s.stage.stale {
            let body = s.glass_now();
            if let Some(l) = &mut s.glass { s.stage.draw(gpu, scene, l, s.scale, &s.drop, s.area, body, Some(bar_body), None) }
        }
        let part = if running { s.stage.span } else { s.area };
        s.stage.cut(s.window, part);
        if s.stale || moving {
            s.stale = false;
            let mut layer = s.layer.take();
            if let Some(l) = &mut layer {
                let mut zones = Vec::new();
                let _ = gpu.paint(l, s.area.w as u32, s.area.h as u32, (s.area.x, s.area.y), s.scale, scene, |p| zones = draw(s, p, &st.menu, st.tiles.as_deref().unwrap_or_default(), &st.used, st.engine, &find.apps, scene.accent));
                crate::say::tell(Who::Start, 0, (s.area.x, s.area.y), s.scale, || zones.iter().enumerate().filter(|(_, z)| z.1 != Thing::Well).map(|(i, z)| Spot { area: z.0, zone: Some(i), is: None }).collect());
                s.zones = zones;
            }
            s.layer = layer;
            // A list that moved has something else under the pointer now.
            if s.held.is_none() {
                let (x, y) = s.mouse;
                let over = s.zones.iter().rev().find(|z| z.0.has(x, y)).map(|z| z.1.clone());
                if over != s.hover && !matches!(over, Some(Thing::Hit(_))) { s.hover = over; s.stale = true; moving = true }
            }
        }
        if let Some(l) = &s.layer {
            s.drop.carry(l, s.area, s.stage.screen, running);
            let room = (1.0 - s.drop.left() / (140.0 * s.scale)).clamp(0.0, 1.0);
            l.fade(gpu, if s.open { (s.show.at * 1.5 - 0.3).clamp(0.0, 1.0) * room } else { s.show.at * 1.4 - 0.5 });
        }
        moving | running | faded
    }

    /// Where it comes from: the start button, the whole screen, the scale, and where the bar ends at which edge.
    fn start_place(&self) -> (Rect, Rect, f32, f32, Edge) {
        let bar = self.bar_of(self.start.of);
        let (home, screen, front) = bar.start_button();
        let a = screen.area;
        let all = rect(a.left as f32, a.top as f32, (a.right - a.left) as f32, (a.bottom - a.top) as f32);
        (home, all, screen.scale, front, bar.edge)
    }

    fn start_power(&mut self, what: Off) {
        self.close_start();
        // The glass is gone before the screen is.
        self.after(300, act(move |_| tasks::power(what)));
    }
}

pub use crate::tasks::Off;

/// Marks questions about files that come from here and not from the search.
pub const START: u32 = 1 << 31;

fn typed_area() -> Rect { rect(PAD + 36.0, PAD, wide() - 2.0 * PAD - 40.0, FIELD) }

/// Draws everything on the glass and says where each thing lies.
#[allow(clippy::too_many_arguments)]
fn draw(s: &mut Start, p: &mut Painter, menu: &Menu, tiles: &[Tile], used: &[(String, u32)], engine: usize, apps: &[index::App], accent: Color) -> Vec<(Rect, Thing, Act)> {
    let mut zones: Vec<(Rect, Thing, Act)> = Vec::new();
    let nothing = act(|_| {});
    let light = bright(accent);
    let (hover, focus, press) = (s.hover.clone(), s.focus.clone(), s.press.clone().map(|t| (t, s.pressed.at)));
    // Something that can be clicked, a little lighter under the pointer and smaller while it is held.
    let button = |p: &mut Painter, zones: &mut Vec<(Rect, Thing, Act)>, area: Rect, round: f32, thing: Thing, go: Act, paint: &mut dyn FnMut(&mut Painter)| {
        let by = press.as_ref().filter(|x| x.0 == thing).map_or(1.0, |x| x.1);
        let (hot, on) = (hover.as_ref() == Some(&thing) && s.held.is_none(), focus.as_ref() == Some(&thing));
        p.zoomed(area, by, |p| {
            if hot { p.fill(area, round, white(0.09)) }
            paint(p);
            if on { p.frame(area.inset(-1.0), round + 1.0, light, 2.0) }
        });
        zones.push((area, thing, go));
    };
    let picture = |p: &Painter, app: &index::App, r: Rect| match s.icons.get(&app.path) { Some(Some(i)) => p.glyph(i, r), _ => p.fill(r.inset(r.w * 0.3), r.w * 0.2, white(0.16)) };
    // The glass of an app or a folder, its middle at [x], its top at [y].
    let tile = |p: &mut Painter, t: &Tile, x: f32, y: f32, by: f32| {
        let r = rect(x - TILE / 2.0, y, TILE, TILE);
        p.zoomed(r, by, |p| {
            p.glass(r, 20.0, Behind::Frost, white(0.1));
            if t.apps.len() == 1 { return picture(p, &t.apps[0], r.inset(14.0)) }
            for (i, a) in t.apps.iter().take(4).enumerate() { picture(p, a, rect(r.x + 11.0 + 20.0 * (i % 2) as f32, r.y + 11.0 + 20.0 * (i / 2) as f32, 16.0, 16.0)) }
        });
    };
    let title = |t: &Tile| if t.apps.len() == 1 { t.apps[0].name.clone() } else if t.name.is_empty() { "Folder".into() } else { t.name.clone() };

    // The search.
    let field = rect(PAD, PAD, wide() - 2.0 * PAD, FIELD);
    p.glass(field, FIELD / 2.0, Behind::Frost, white(0.08));
    p.icon(signs::SEARCH, field.x + 18.0, field.y + (FIELD - 24.0) / 2.0, 24.0, white(0.9));
    words_in(p, typed_area(), &s.field, "Search apps, files and the web", s.naming.is_none(), s.blink.0, accent, TYPED, 20.0);
    zones.push((field, Thing::Field, nothing.clone()));

    let view = s.view();
    let typed = s.typed();
    if typed {
        // What was found.
        let row = |i: f32| rect(PAD, view.y + 2.0 + ROW * i, wide() - 2.0 * PAD, ROW);
        if !s.hits.is_empty() {
            let (from, to) = (s.glide.from(), s.glide.to() + 1.0);
            let r = rect(PAD, row(from).y, wide() - 2.0 * PAD, (to - from) * ROW);
            p.glass(r, ROW / 2.0, Behind::Frost, white(0.12));
        }
        for (i, hit) in s.hits.iter().enumerate() {
            let r = row(i as f32);
            hit.draw(p, r, 28.0, &Seen { icons: &s.icons, engine, accent });
            zones.push((r, Thing::Hit(i), act(move |a| a.start_hit(i))));
        }
    } else if s.letters {
        // All letters. Those without an app are faint.
        let there: Vec<char> = sorted(apps).iter().map(|l| l.0).collect();
        let all: Vec<char> = std::iter::once('#').chain('A'..='Z').chain(there.iter().copied().filter(|c| *c != '#' && !c.is_ascii_uppercase())).collect();
        let size = 70.0;
        for (i, c) in all.iter().enumerate() {
            let r = rect((wide() - size * 7.0) / 2.0 + size * (i % 7) as f32, view.y + 20.0 + size * (i / 7) as f32, size, size).inset(5.0);
            if r.bottom() > view.bottom() { break }
            let c = *c;
            if !there.contains(&c) { p.text(&c.to_string(), r.x, r.y + (r.h - LARGE.high()) / 2.0, r.w, LARGE, white(0.25), Side::Middle, 1); continue }
            button(p, &mut zones, r, r.h / 2.0, Thing::Jump(c), act(move |a| a.start_jump(c)), &mut |p| {
                p.glass(r, r.h / 2.0, Behind::Frost, white(0.08));
                p.text(&c.to_string(), r.x, r.y + (r.h - LARGE.high()) / 2.0, r.w, LARGE, white(1.0), Side::Middle, 1);
            });
        }
    } else {
        let held = s.held.as_ref().filter(|h| h.moved);
        let (gap, onto) = held.map_or((None, None), |h| (h.gap, h.onto));
        let fold = s.folder.and_then(|i| Some((i, tiles.get(i)?, Start::well(tiles[i].apps.len()) * s.unfold.at.max(0.0))));
        // Whole pixels, or words and lines would tremble against each other.
        let top = view.y - (s.scroll.at * s.scale).round() / s.scale;
        let seen = |r: &Rect| r.bottom() > view.y && r.y < view.bottom();
        let mut found: Vec<(Rect, Thing, Act)> = Vec::new();
        let mut y = top;
        p.clipped(view, |p| {
            p.text("Pinned", PAD + 10.0, y + (HEAD - LABEL.high()) / 2.0, 300.0, LABEL, SOFT, Side::Left, 1);
            y += HEAD;
            // The open folder lies in its own glass below its row, and grows out of it.
            if let Some((i, t, high)) = fold.filter(|f| f.2 > 2.0) {
                let well = rect(PAD, y + deep() * (i / cols() + 1) as f32, wide() - 2.0 * PAD, high - 6.0);
                let clear = s.unfold.at.clamp(0.0, 1.0);
                p.glass(well, 26.0f32.min(well.h / 2.0), Behind::Frost, white(0.07));
                found.push((well, Thing::Well, act(|_| {})));
                p.clipped(within_view(well, view), |p| {
                    p.fade = clear;
                    let name = rect(well.x + 8.0, well.y + 8.0, 330.0, 40.0);
                    match &s.naming {
                        Some(f) => {
                            p.fill(name, 20.0, WELL);
                            words_in(p, name, f, "Name of the folder", true, s.blink.0, accent, BODY, 16.0);
                            found.push((name, Thing::Name, act(|_| {})));
                        }
                        None => button(p, &mut found, name, 20.0, Thing::Name, act(move |a| a.start_rename(i)), &mut |p| {
                            let w = p.text(&title(t), name.x + 16.0, name.y + (name.h - BODY.high()) / 2.0, name.w - 60.0, BODY, white(1.0), Side::Left, 1).0;
                            p.icon(signs::EDIT, name.x + 26.0 + w, name.y + 11.0, 18.0, white(0.55));
                        }),
                    }
                    for (n, a) in t.apps.iter().enumerate() {
                        let c = rect(PAD + CELL * (n % cols()) as f32, well.y + 50.0 + deep() * (n / cols()) as f32, CELL, deep());
                        if !seen(&c) { continue }
                        let app = a.clone();
                        button(p, &mut found, c.inset(3.0), 22.0, Thing::Inner(n), act(move |a| a.start_run(&app)), &mut |p| {
                            tile(p, &Tile { name: String::new(), apps: vec![a.clone()] }, c.middle().0, c.y + 10.0, 1.0);
                            if deep() > 90.0 { p.text(&a.name, c.x + 6.0, c.y + 74.0, CELL - 12.0, NAME, white(1.0), Side::Middle, 1); }
                        });
                    }
                    p.fade = 1.0;
                });
            }
            let folded = fold.map(|f| (f.0, f.2));
            for (i, t) in tiles.iter().enumerate() {
                let to = cell(if gap.is_some_and(|g| i >= g) { i + 1 } else { i }, folded);
                // The rows below an open folder go down with it, everything else glides to its place.
                let shift = to.1 - cell(if gap.is_some_and(|g| i >= g) { i + 1 } else { i }, None).1;
                let to = (to.0, to.1 - shift);
                let at = s.spots.entry(t.apps[0].path.clone()).or_insert_with(|| (Spring::far(to.0, FOLLOW), Spring::far(to.1, FOLLOW)));
                (at.0.goal, at.1.goal) = to;
                let c = rect(at.0.at, y + at.1.at + shift, CELL, deep());
                if !seen(&c) { continue }
                let folder = t.apps.len() > 1;
                let app = t.apps[0].clone();
                let open = folded.is_some_and(|f| f.0 == i) && s.unfold.goal > 0.0;
                let go = if folder { act(move |a| a.start_fold(if open { None } else { Some(i) })) } else { act(move |a| a.start_run(&app)) };
                button(p, &mut found, c.inset(3.0), 22.0, Thing::Tile(i), go, &mut |p| {
                    // Two apps about to become a folder: the glass of the lower one swells.
                    if onto == Some(i) { p.glass(rect(c.middle().0 - 37.0, c.y + 2.0, 74.0, 74.0), 26.0, Behind::Frost, white(0.2)) }
                    tile(p, t, c.middle().0, c.y + 10.0, if onto == Some(i) { 0.8 } else { 1.0 });
                    if deep() > 90.0 { p.text(&title(t), c.x + 6.0, c.y + 74.0, CELL - 12.0, NAME, white(1.0), Side::Middle, 1); }
                });
            }
            let cells = tiles.len() + gap.is_some() as usize;
            if cells == 0 { p.text("Drag apps here to keep them at hand.", PAD + 10.0, y + 14.0, wide() - 2.0 * PAD, SMALL, SOFT, Side::Left, 1); }
            y += if cells == 0 { 56.0 } else { cell(cells - 1, folded).1 + deep() + if folded.is_some_and(|f| f.0 / cols() == (cells - 1) / cols()) { folded.unwrap().1 } else { 0.0 } };

            let mut often: Vec<(&index::App, u32)> = used.iter().filter_map(|u| Some((apps.iter().find(|a| a.path == u.0)?, u.1))).collect();
            often.sort_by_key(|u| std::cmp::Reverse(u.1));
            if menu.often && !often.is_empty() {
                p.text("Most used", PAD + 10.0, y + (HEAD - LABEL.high()) / 2.0, 300.0, LABEL, SOFT, Side::Left, 1);
                y += HEAD;
                for (i, (a, _)) in often.iter().take(cols()).enumerate() {
                    let c = rect(PAD + CELL * i as f32, y, CELL, deep());
                    if !seen(&c) { continue }
                    let app = (*a).clone();
                    let mut twin = app.clone();
                    // The same app may be in the list below as well.
                    twin.exe.push_str("|often");
                    button(p, &mut found, c.inset(3.0), 22.0, Thing::App(twin), act(move |a| a.start_run(&app)), &mut |p| {
                        tile(p, &Tile { name: String::new(), apps: vec![(*a).clone()] }, c.middle().0, c.y + 10.0, 1.0);
                        if deep() > 90.0 { p.text(&a.name, c.x + 6.0, c.y + 74.0, CELL - 12.0, NAME, white(1.0), Side::Middle, 1); }
                    });
                }
                y += deep();
            }

            // Without the list, everything is still found by typing.
            if !menu.all { return }
            p.text("All apps", PAD + 10.0, y + (HEAD - LABEL.high()) / 2.0, 300.0, LABEL, SOFT, Side::Left, 1);
            y += HEAD;
            let half = (wide() - 2.0 * PAD) / 2.0;
            for (letter, list) in sorted(apps) {
                let head = rect(PAD, y, 44.0, LETTER);
                if seen(&head) {
                    button(p, &mut found, head, 14.0, Thing::Letter(letter), act(|a| { a.start.letters = true; a.start.focus = None; a.start.stale = true }), &mut |p| {
                        p.text(&letter.to_string(), head.x + 10.0, head.y + (head.h - BODY.high()) / 2.0, 40.0, BODY, light, Side::Left, 1);
                    });
                }
                y += LETTER;
                for (i, a) in list.iter().enumerate() {
                    let r = rect(PAD + half * (i % 2) as f32, y + ROW * (i / 2) as f32, half, ROW);
                    if !seen(&r) { continue }
                    let app = (*a).clone();
                    button(p, &mut found, r.inset(2.0), 23.0, Thing::App(app.clone()), act(move |a| a.start_run(&app)), &mut |p| {
                        picture(p, a, rect(r.x + 14.0, r.y + (ROW - 26.0) / 2.0, 26.0, 26.0));
                        p.text(&a.name, r.x + 54.0, r.y + (ROW - LABEL.high()) / 2.0, r.w - 66.0, LABEL, white(1.0), Side::Left, 1);
                    });
                }
                y += ROW * list.len().div_ceil(2) as f32 + 6.0;
            }
        });
        // What has scrolled out of sight can't be clicked.
        zones.extend(found.into_iter().map(|z| (within_view(z.0, view), z.1, z.2)).filter(|z| z.0.h > 1.0));
        s.whole = y - top + 10.0;
        let most = (s.whole - view.h).max(0.0);
        if s.scroll.goal > most && s.held.is_none() { s.scroll.goal = most }
        if most > 0.0 {
            // How far down the list is.
            let long = (view.h * view.h / s.whole).max(36.0);
            p.fill(rect(wide() - 9.0, view.y + (view.h - long) * (s.scroll.at / most).clamp(0.0, 1.0), 4.0, long), 2.0, white(0.22));
        }
    }

    // Settings and power. The ways to switch off drip out of the power button.
    let foot = s.high() - FOOT;
    let size = 48.0;
    let y = foot + (FOOT - size) / 2.0;
    let last = rect(wide() - PAD - size, y, size, size);
    let out = s.power.at.max(0.0);
    if out > 0.01 {
        let all = [(Off::Lock, "Lock", signs::LOCK), (Off::Sleep, "Sleep", signs::MOON), (Off::Restart, "Restart", signs::AGAIN), (Off::Down, "Shut down", signs::QUIT)];
        let wide = ((last.x - 80.0) / 4.0 - 8.0).min(116.0);
        for (i, (what, name, sign)) in all.into_iter().enumerate() {
            let rest = last.x - 8.0 - (wide + 8.0) * (all.len() - i) as f32 + 8.0;
            let x = last.x + (rest - last.x) * out;
            let r = rect(x, y, size + (wide - size) * out, size);
            p.fade = (out * 1.6 - 0.2).clamp(0.0, 1.0);
            button(p, &mut zones, r, size / 2.0, Thing::Jump(char::from(b'0' + i as u8)), act(move |a| a.start_power(what)), &mut |p| {
                p.glass(r, size / 2.0, Behind::Frost, white(0.08));
                p.icon(sign, r.x + 14.0, r.y + 14.0, 20.0, white(1.0));
                if wide > 100.0 { p.text(name, r.x + 41.0, r.y + (size - NAME.high()) / 2.0, r.w - 44.0, NAME.size(14.0), white(1.0), Side::Left, 1); }
            });
            p.fade = 1.0;
        }
    }
    let round = |p: &mut Painter, zones: &mut Vec<_>, r: Rect, sign, thing, go| button(p, zones, r, size / 2.0, thing, go, &mut |p| {
        p.glass(r, size / 2.0, Behind::Frost, NONE);
        p.icon(sign, r.x + 12.0, r.y + 12.0, 24.0, white(1.0));
    });
    round(p, &mut zones, last, if s.power.goal > 0.0 { signs::CLOSE } else { signs::QUIT }, Thing::Jump('!'), act(|a| { let s = &mut a.start; s.power.goal = 1.0 - s.power.goal; s.stale = true }));
    round(p, &mut zones, rect(PAD, y, size, size), signs::SETTINGS, Thing::Jump('*'), act(|a| { a.close_start(); a.open(Page::Settings) }));

    // What is dragged lies above everything.
    if let Some(h) = s.held.as_ref().filter(|h| h.moved) { tile(p, &h.tile, s.mouse.0, s.mouse.1 - TILE / 2.0, 1.12) }
    zones
}

fn within_view(r: Rect, view: Rect) -> Rect {
    let y = r.y.max(view.y);
    rect(r.x, y, r.w, (r.bottom().min(view.bottom()) - y).max(0.0))
}

impl App {
    /// Goes to a letter in the list.
    fn start_jump(&mut self, to: char) {
        let s = &mut self.start;
        s.letters = false;
        s.stale = true;
        let list = sorted(&self.find.apps);
        let below: f32 = list.iter().skip_while(|l| l.0 != to).map(|l| LETTER + ROW * l.1.len().div_ceil(2) as f32 + 6.0).sum();
        s.slide(s.whole - 10.0 - below);
        let now = s.scroll.goal;
        s.scroll.jump(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> index::App { index::App { name: name.into(), path: name.into(), exe: String::new() } }

    #[test]
    fn apps_are_sorted_by_letters() {
        let all = [app("blender"), app("Access"), app("7-Zip"), app("Brave"), app("Émile")];
        let list = sorted(&all);
        assert_eq!(list.iter().map(|l| l.0).collect::<String>(), "#ABÉ");
        assert_eq!(list[2].1.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["blender", "Brave"]);
    }

    #[test]
    fn an_open_folder_only_moves_what_is_below() {
        assert_eq!(cell(5, Some((2, 100.0))), cell(5, None));
        assert_eq!(cell(6, Some((2, 100.0))).1, cell(6, None).1 + 100.0);
    }
}
