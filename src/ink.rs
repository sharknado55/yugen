//! How one wallpaper becomes the next one. It spreads from the place that was clicked, and the glass and the accent of whatever
//! lies there change at the moment its edge passes. What each way looks like is in ink.hlsl.
//!
//! A window over the wallpaper of Windows, and below the widgets, shows both pictures while that lasts. Windows gets its new
//! wallpaper below it, and once that is there the window and the pictures go again.

use crate::gpu::{root, Canvas, Color, Dip, Dye, Layer};
use crate::motion::MOVES;
use crate::ui::act;
use crate::wall::{self, Raw, Scene};
use crate::{aside, desk, pretended, send, App, Mail, Who, INK, RAISED};
use std::cell::Cell;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::Graphics::DirectComposition::IDCompositionTarget;
use windows::Win32::UI::WindowsAndMessaging::*;

type Picture = ID3D11ShaderResourceView;

/// The ways there are, in the order of the shader.
pub const WAYS: [&str; 6] = ["Ink", "Ripple", "Brush", "Fans", "Burn", "Mist"];
/// How long it may take, in seconds.
pub const TIMES: (f32, f32) = (0.6, 4.0);
/// Windows blends its old wallpaper into the new one by itself, and is done with that so long after it said that there is a new one.
const SETTLES: f32 = 1.6;
/// What the small pictures in the settings show, and how large they are.
const SAMPLES: [usize; 2] = [3, 9];
const SAMPLE: (u32, u32) = (272, 153);
/// How far they are while nothing plays.
const REST: [f32; 6] = [0.30, 0.42, 0.50, 0.50, 0.42, 0.52];

thread_local! { static HAND: Cell<Option<(f32, f32, Instant)>> = const { Cell::new(None) }; }

/// Somebody clicked there, on the screen.
pub fn touched(x: f32, y: f32) { HAND.set(Some((x, y, Instant::now()))) }

#[derive(Clone)]
/// The wallpaper of Windows, or a film. Without a file it is the one that Windows has already, below a film that ends.
pub enum Goal { Picture(Option<String>), Film }

/// The pixels for it, made on another thread.
pub struct Pots { number: u32, goal: Goal, all: RECT, old: Option<Vec<u8>>, new: Option<(Vec<u8>, Raw)> }

/// One of the two wallpapers, and what glass is made from it.
#[derive(Clone, Default)]
struct Side { sharp: Option<Picture>, clear: Option<Picture>, frost: Option<Picture>, dim: f32, natural: Color, accent: Color }

struct Run {
    goal: Goal,
    /// 0 shows all of it, 1 lets the film below be seen as the new one, 2 as the old one. 3 is for the soft picture of glass.
    mode: f32,
    from: Side,
    to: Side,
    /// A new film has no picture yet.
    waits: bool,
    part: f32,
    /// Where it begins, the height of a screen and how far it has to go, in pixels from the corner of all screens.
    at: (f32, f32),
    unit: f32,
    far: f32,
    /// What is chosen in the settings meanwhile changes nothing here.
    style: usize,
    seed: f32,
    all: RECT,
    clear: Option<Canvas>,
    frost: Option<Canvas>,
    /// What its edge has passed.
    passed: Vec<bool>,
    began: Instant,
    /// When Windows was told, and when it said that it is done.
    told: Option<Instant>,
    done: Option<Instant>,
}

/// The small pictures in the settings.
struct Tries { two: [Picture; 2], all: Vec<Canvas>, part: [f32; 6], drawn: [f32; 6] }

pub struct Ink {
    window: HWND,
    target: Option<(IDCompositionTarget, Layer)>,
    dye: Option<Dye>,
    /// Goes up with each wallpaper, so pictures for one that nobody wants any more are told apart.
    number: u32,
    /// The way the wallpaper changed last.
    last: Option<usize>,
    asked: bool,
    /// The film stays as it is until the window lies over it.
    pub holds: bool,
    run: Option<Run>,
    tries: Option<Tries>,
    asks: bool,
    /// Which of the small ones the pointer is on.
    pub over: Cell<Option<usize>>,
}

impl Ink {
    pub fn new(window: HWND) -> Ink { Ink { window, target: None, dye: None, number: 0, last: None, asked: false, holds: false, run: None, tries: None, asks: false, over: Cell::new(None) } }
    /// The wallpaper is about to become another one, and is read when that is done.
    pub fn busy(&self) -> bool { self.asked || self.run.is_some() }
    /// The pictures of a film go into the mixture, and not right into the glass.
    pub fn mixes(&self) -> bool { self.run.as_ref().is_some_and(|r| r.part < 1.0 && (r.mode == 2.0 || r.mode == 1.0 && !self.holds)) }
    pub fn sample(&self, n: usize) -> Option<&Canvas> { self.tries.as_ref().map(|t| &t.all[n]) }
    /// Everything on the graphics chip is gone.
    pub fn drop_layers(&mut self) { (self.target, self.dye, self.tries, self.run, self.holds, self.asks) = (None, None, None, None, false, false) }

    /// The accent of something with its middle there.
    pub fn tone(&self, (x, y): (f32, f32)) -> Option<Color> {
        let r = self.run.as_ref().filter(|r| r.part < 1.0)?;
        Some(if r.passed(x, y) { r.to.accent } else { r.from.accent })
    }
}

/// How far the edge is in the radial ones: quick at first, and slower the farther it gets.
fn slow(t: f32) -> f32 { 1.0 - (1.0 - t.clamp(0.0, 1.0)).powf(1.4) }

/// One of the ways by chance, but never the same one twice in a row.
fn another(last: Option<usize>, dice: usize) -> usize {
    let n = WAYS.len();
    match last { Some(l) => (l + 1 + dice % (n - 1)) % n, None => dice % n }
}

/// Whether the new wallpaper has reached a place: [d] away from the click, and at [u], [v] of the whole picture. The same sums as
/// in the shader, without what makes the edge uneven.
fn reached(style: usize, part: f32, d: f32, far: f32, u: f32, v: f32) -> bool {
    if part <= 0.0 { return false }
    if part >= 1.0 { return true }
    match style {
        0 => (far + 0.75) * slow(part) - 0.11 > d,
        1 => (far + 0.45) * (0.35 * part + 0.65 * slow(part)) > d,
        2 => {
            let row = (v * 5.0).clamp(0.0, 4.99) as usize;
            let t = ((part - row as f32 * 0.135) / 0.46).clamp(0.0, 1.0);
            -0.3 + 1.8 * t * t * (3.0 - 2.0 * t) > if row % 2 == 1 { 1.0 - u } else { u }
        }
        3 => (part - d / far * 0.62) / 0.38 > 0.3,
        4 => (far + 0.5) * (0.5 * part + 0.5 * slow(part)) - 0.1 > d,
        _ => part * 1.75 - 0.22 - d / far * 0.4 - 0.3 > 0.27,
    }
}

impl Run {
    fn passed(&self, x: f32, y: f32) -> bool {
        let (x, y) = (x - self.all.left as f32, y - self.all.top as f32);
        let (w, h) = ((self.all.right - self.all.left) as f32, (self.all.bottom - self.all.top) as f32);
        reached(self.style, self.part, (x - self.at.0).hypot(y - self.at.1) / self.unit, self.far, (x / w).clamp(0.0, 1.0), (y / h).clamp(0.0, 1.0))
    }

    /// The numbers for the shader when it is drawn [by] times as large as the screen.
    fn dip(&self, mode: f32, by: f32, size: (u32, u32)) -> Dip {
        let c = self.to.accent;
        Dip { size: [size.0 as f32, size.1 as f32], from: [self.at.0 * by, self.at.1 * by], offset: [0.0; 2], unit: self.unit * by, far: self.far, part: self.part, style: self.style as f32, mode, seed: self.seed, tone: [c.r, c.g, c.b, 1.0] }
    }
}

/// Puts the icons of the desktop, which are what [seen] has and [old] has not, on the new picture too.
fn icons(new: &mut [u8], seen: &[u8], old: &[u8]) {
    for ((n, s), o) in new.chunks_exact_mut(4).zip(seen.chunks_exact(4)).zip(old.chunks_exact(4)) {
        let d = (0..3).map(|i| s[i].abs_diff(o[i])).max().unwrap_or(0) as i32;
        let a = ((d - 24) * 6).clamp(0, 256);
        if a > 0 { for i in 0..3 { n[i] = (n[i] as i32 + (s[i] as i32 - n[i] as i32) * a / 256) as u8 } }
    }
}

/// Whether a photo of the desktop shows this wallpaper at all.
fn alike(seen: &[u8], old: &[u8]) -> bool {
    let each = seen.chunks_exact(4).zip(old.chunks_exact(4)).step_by(97);
    let (mut all, mut far) = (0, 0);
    for (s, o) in each { all += 1; far += (0..3).any(|i| s[i].abs_diff(o[i]) > 24) as usize }
    far * 3 < all
}

/// Each thread that reads pictures has to say so first.
fn pictures() { use windows::Win32::System::Com::*; unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); } }

/// Everything that takes a while. [film] is the window of the film that plays now.
fn fill(number: u32, goal: Goal, all: RECT, film: Option<isize>, look: crate::store::Look, clear: bool) -> Pots {
    let (mut old, mut seen, mut new) = (None, None, None);
    std::thread::scope(|s| {
        // Below a film that goes, its old picture is never seen.
        let back = film.is_some() && matches!(goal, Goal::Picture(_));
        if let (Some(w), false) = (film, back) { seen = wall::photo(HWND(w as *mut _), all) } else {
            if !back { s.spawn(|| { pictures(); old = Some(wall::paper(all, None)) }); }
            if pretended().is_empty() && !back { s.spawn(|| seen = wall::desktop(all)); }
        }
        if let Goal::Picture(file) = &goal { s.spawn(|| {
            pictures();
            let pixels = wall::paper(all, file.as_deref());
            let raw = wall::made(all, pixels.clone(), &look, clear);
            new = Some((pixels, raw));
        }); }
    });
    if let Some(seen) = seen {
        match &old {
            Some(o) if !alike(&seen, o) => {}
            Some(o) => {
                if let (Some(n), true) = (&mut new, wall::has_icons()) { icons(&mut n.0, &seen, o) }
                old = Some(seen);
            }
            None => old = Some(seen),
        }
    }
    Pots { number, goal, all, old, new }
}

impl App {
    /// Lets the wallpaper flow into another one. False when it just has to change, and nothing was done.
    pub fn ink_goes(&mut self, goal: Goal) -> bool {
        let film = self.moving.film_plays();
        let seen = !self.covered() && !self.filled() && !self.games() && !self.moving.dark && !self.moving.guest;
        if !self.st.ink.on || !MOVES.get() || !seen || !self.moving.still() && !film { return false }
        self.ink.number += 1;
        (self.ink.asked, self.ink.holds) = (true, true);
        let (number, all, look, clear) = (self.ink.number, desk::whole(&self.screens), self.st.look.clone(), self.st.clear());
        let window = film.then(|| self.moving.window.0 as isize);
        aside(move || send(Mail::Ink(Box::new(fill(number, goal, all, window, look, clear)))));
        true
    }

    /// Both pictures are there.
    pub fn ink_ready(&mut self, pots: Pots) {
        if pots.number != self.ink.number { return }
        self.ink.asked = false;
        let goal = pots.goal.clone();
        if let Err(why) = self.ink_starts(pots) {
            crate::trace(|| format!("ink: {why}"));
            self.ink_ends();
            self.ink_closes();
            match goal { Goal::Picture(Some(file)) => self.wall_goes(file), Goal::Picture(None) => self.read_wallpaper(), Goal::Film => {} }
        }
    }

    fn ink_starts(&mut self, pots: Pots) -> windows::core::Result<()> {
        let none = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
        let all = desk::whole(&self.screens);
        if pots.all != all { return Err(none()) }
        let (w, h) = ((all.right - all.left) as u32, (all.bottom - all.top) as u32);
        let style = if self.st.ink.shuffle {
            let dice = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.subsec_nanos() / 100);
            another(self.ink.last, dice as usize)
        } else { (self.st.ink.style as usize).min(WAYS.len() - 1) };
        self.ink.last = Some(style);
        crate::trace(|| format!("ink style {style}"));
        let film = self.moving.film_plays();
        let look = self.st.look.clone();

        // One that is still on its way is the old picture as far as it got.
        let mut from = Side { sharp: None, clear: self.scene.clear.clone(), frost: self.scene.frost.clone(), dim: self.scene.dim, natural: self.scene.natural, accent: self.scene.accent };
        let before = if let Some(r) = self.ink.run.take_if(|r| matches!(r.goal, Goal::Picture(_))) {
            from.accent = r.to.accent;
            if r.part < 1.0 && r.mode == 0.0 {
                let (canvas, dye) = (self.gpu.canvas(w, h)?, self.ink.dye.as_ref().ok_or_else(none)?);
                self.gpu.dip_on(dye, &canvas, r.dip(0.0, 1.0, (w, h)), [&r.from.sharp, &r.to.sharp, &r.from.frost, &r.to.frost]);
                Some(canvas.view)
            } else { r.to.sharp.clone() }
        } else { None };
        if self.ink.run.is_some() { self.ink_ends(); self.ink.run = None }
        self.ink.holds = true;

        let mut mode = 0.0;
        from.sharp = match (&pots.goal, before, &pots.old) {
            (_, Some(b), _) => Some(b),
            (Goal::Picture(_), None, _) if film => { mode = 2.0; None }
            (_, None, Some(pixels)) => Some(self.gpu.picture(w, h, pixels)?),
            _ => return Err(none()),
        };
        drop(pots.old);
        let (mut to, mut waits) = (Side::default(), false);
        match (&pots.goal, pots.new) {
            (Goal::Film, _) => (mode, waits) = (1.0, true),
            (_, Some((pixels, mut raw))) => {
                let t = std::mem::take(&mut raw.tiny);
                self.tiles.wall = (crate::geo::rect(raw.x as f32, raw.y as f32, raw.w as f32, raw.h as f32), t.0, t.1, t.2);
                self.tiles.repaint();
                to.sharp = Some(self.gpu.picture(w, h, &pixels)?);
                let scene = Scene::new(&self.gpu, &raw, look)?;
                (to.clear, to.frost, to.dim, to.natural, to.accent) = (scene.clear, scene.frost, scene.dim, scene.natural, scene.accent);
            }
            _ => return Err(none()),
        }

        // It begins at the last click, and without one in the middle of the main screen.
        let hand = HAND.get().filter(|h| h.2.elapsed().as_secs() < 90).map(|h| (h.0, h.1));
        let (x, y) = hand.filter(|h| h.0 >= all.left as f32 && h.0 < all.right as f32 && h.1 >= all.top as f32 && h.1 < all.bottom as f32).unwrap_or_else(|| {
            let a = self.screens[0].area;
            ((a.left + a.right) as f32 / 2.0, (a.top + a.bottom) as f32 / 2.0)
        });
        let a = self.screen_at(x as i32, y as i32).area;
        let (at, unit) = ((x - all.left as f32, y - all.top as f32), (a.bottom - a.top).max(1) as f32);
        let far = at.0.max(w as f32 - at.0).hypot(at.1.max(h as f32 - at.1)) / unit;
        // No two of them have the same edge.
        let seed = (self.ink.number as f32 * 0.381 + 0.13).fract();
        // Canvases as large as the pictures of the new one. With sharp glass they are all of the screen.
        let size = |p: &Option<Picture>| p.as_ref().map(|p| self.gpu.extent(p));
        let clear = if !self.st.clear() { None } else { size(&to.clear).or_else(|| size(&from.clear)) };
        let frost = size(&to.frost).or_else(|| size(&from.frost));
        let canvas = |s: Option<(u32, u32)>| s.map(|s| self.gpu.canvas(s.0, s.1)).transpose();
        let (clear, frost) = (canvas(clear)?, canvas(frost)?);
        if self.ink.dye.is_none() { self.ink.dye = Some(self.gpu.dye()?) }
        if self.ink.target.is_none() {
            let (target, top) = root(&self.gpu, self.ink.window)?;
            self.ink.target = Some((target, Layer::new(&self.gpu, &top)?));
        }
        self.ink.run = Some(Run { goal: pots.goal, mode, from, to, waits, part: 0.0, at, unit, far, style, seed, all, clear, frost, passed: Vec::new(), began: Instant::now(), told: None, done: None });
        self.ink_paint()?;
        INK.store(self.ink.window.0 as isize, Relaxed);
        unsafe { SetWindowPos(self.ink.window, self.desk.window, all.left, all.top, w as i32, h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW)? }
        self.ink_seat();
        if pretended().is_empty() && !above_desktop(self.ink.window) { return Err(none()) }
        // What lies below changes once this window can be seen.
        let number = self.ink.number;
        self.after(50, act(move |a| if a.ink.number == number { a.ink_under() }));
        Ok(())
    }

    /// The new wallpaper comes below the window.
    fn ink_under(&mut self) {
        let Some(r) = &mut self.ink.run else { return };
        r.told = Some(Instant::now());
        match r.goal.clone() { Goal::Picture(Some(file)) => self.wall_goes(file), Goal::Picture(None) => {} Goal::Film => self.ink.holds = false }
    }

    /// Right below the widgets, wherever they are now.
    fn ink_seat(&self) {
        let (ink, desk) = (self.ink.window, self.desk.window);
        if unsafe { GetWindow(ink, GW_HWNDPREV) }.is_ok_and(|w| w == desk) { return }
        unsafe { let _ = SetWindowPos(ink, desk, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
        if RAISED.load(Relaxed) && pretended().is_empty() { self.lift_film(ink) }
    }

    fn ink_paint(&mut self) -> windows::core::Result<()> {
        let Ink { run: Some(r), target: Some((_, layer)), dye: Some(dye), .. } = &mut self.ink else { return Ok(()) };
        let size = ((r.all.right - r.all.left) as u32, (r.all.bottom - r.all.top) as u32);
        self.gpu.dip_layer(dye, layer, size, r.dip(r.mode, 1.0, size), [&r.from.sharp, &r.to.sharp, &r.from.frost, &r.to.frost])
    }

    /// Windows says that it has another wallpaper.
    pub fn ink_told(&mut self) { if let Some(r) = &mut self.ink.run { r.done = Some(Instant::now()) } }

    /// The film has another picture.
    pub fn ink_films(&mut self, clear: Option<Picture>, soft: Option<wall::Soft>) {
        let accent = |n: Color| self.st.look.accent.map_or(n, |c| crate::gpu::rgb(c, 1.0));
        let Some(r) = &mut self.ink.run else { return };
        let side = if r.mode == 1.0 { &mut r.to } else { &mut r.from };
        side.clear = clear;
        if let Some(s) = soft {
            // The picture of the old wallpaper is never written into.
            if let Ok(frost) = self.gpu.moving_picture(side.frost.take(), s.w as u32, s.h as u32, &s.pixels) { side.frost = Some(frost) }
            side.dim = if r.waits || side.dim == 0.0 { s.dim } else { side.dim + (s.dim - side.dim) * 0.2 };
            if r.waits { (side.natural, side.accent, r.waits, r.began) = (s.accent, accent(s.accent), false, Instant::now()) }
        }
    }

    /// Where everything is that has an accent.
    fn ink_places(&self) -> Vec<Option<(f32, f32)>> {
        let mut all: Vec<_> = self.desk.middles().map(Some).collect();
        for b in self.bars() { let r = b.pill(); all.push(Some(((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0))) }
        all.extend([Some(self.ink_isle()), self.panel.place().map(|r| r.middle()), self.start.place().map(|r| r.middle())]);
        all
    }

    fn ink_isle(&self) -> (f32, f32) { let a = self.bar_of(Who::Bar).screen.area; ((a.left + a.right) as f32 / 2.0, a.top as f32) }

    /// Each thing is drawn with the accent of the wallpaper that is behind it now.
    pub fn ink_tint(&mut self, who: Who) {
        if !self.ink.run.as_ref().is_some_and(|r| r.part < 1.0) { return }
        let at = match who {
            Who::Isle => Some(self.ink_isle()),
            Who::Panel => self.panel.place().map(|r| r.middle()),
            Who::Start => self.start.place().map(|r| r.middle()),
            who if who.bar() => { let r = self.bar.pill(); Some(((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0)) }
            _ => self.ink.run.as_ref().map(|r| (r.at.0 + r.all.left as f32, r.at.1 + r.all.top as f32)),
        };
        let Some(c) = at.and_then(|p| self.ink.tone(p)) else { return };
        self.scene.accent = c;
        if let Some(s) = self.behind.get_mut(&who) { s.accent = c }
    }

    pub fn ink_frame(&mut self, seconds: f32) -> bool {
        let tries = self.tries_frame(seconds);
        let time = self.st.ink.time.clamp(TIMES.0, TIMES.1);
        let Some(r) = &mut self.ink.run else { return tries };
        if r.part >= 1.0 { return tries }
        if r.waits {
            // A film that never comes is not waited for.
            if r.began.elapsed().as_secs_f32() > 4.0 { self.ink_closes(); self.read_wallpaper(); }
            return tries;
        }
        r.part = (r.part + seconds / time).min(1.0);
        let (part, glassy) = (r.part, self.st.glassy());
        if self.ink_paint().is_err() { self.ink_ends(); return true }
        self.ink_seat();
        let Ink { run: Some(r), dye: Some(dye), .. } = &mut self.ink else { return tries };
        if glassy {
            let high = (r.all.bottom - r.all.top) as f32;
            for (canvas, a, b, mode) in [(&r.clear, &r.from.clear, &r.to.clear, 0.0), (&r.frost, &r.from.frost, &r.to.frost, 3.0)] {
                let Some(c) = canvas else { continue };
                // Where one of them has only frost, that is what is mixed.
                let (a, b) = (if a.is_some() { a } else { &r.from.frost }, if b.is_some() { b } else { &r.to.frost });
                self.gpu.dip_on(dye, c, r.dip(mode, c.size.1 as f32 / high, c.size), [a, b, &r.from.frost, &r.to.frost]);
            }
            if let Some(c) = &r.clear { self.scene.clear = Some(c.view.clone()) }
            if let Some(c) = &r.frost { self.scene.frost = Some(c.view.clone()) }
            self.scene.dim = r.from.dim + (r.to.dim - r.from.dim) * part;
            self.scene_moves();
        }
        // Words and signs are only drawn again where the edge has just passed.
        let places = self.ink_places();
        let Some(r) = &mut self.ink.run else { return tries };
        let now: Vec<bool> = places.iter().map(|p| p.is_some_and(|p| r.passed(p.0, p.1))).collect();
        let before = std::mem::replace(&mut r.passed, now.clone());
        if r.from.accent != r.to.accent {
            let slots = self.desk.middles().count();
            for (i, _) in now.iter().enumerate().filter(|(i, n)| before.get(*i).copied().unwrap_or(false) != **n) {
                if i < slots { self.desk.stale_at(i) } else if i == now.len() - 3 { self.isle.stale = true } else if i == now.len() - 2 { self.panel.stale = true } else if i == now.len() - 1 { self.start.stale = true } else { self.bar.stale = true }
            }
        }
        if part >= 1.0 { self.ink_ends() }
        true
    }

    /// The new one is everywhere.
    fn ink_ends(&mut self) {
        let Some(r) = &mut self.ink.run else { return };
        r.part = 1.0;
        if !r.waits {
            self.scene.area = crate::geo::rect(r.all.left as f32, r.all.top as f32, (r.all.right - r.all.left) as f32, (r.all.bottom - r.all.top) as f32);
            (self.scene.clear, self.scene.frost, self.scene.dim, self.scene.natural) = (r.to.clear.take(), r.to.frost.take(), r.to.dim, r.to.natural);
            self.scene.set(self.st.look.clone());
        }
        (r.from, r.clear, r.frost) = (Side::default(), None, None);
        let wall = matches!(r.goal, Goal::Picture(_));
        // A film that was the old one may stop now, and its last picture is not needed any more.
        self.ink.holds = false;
        if wall { self.moving.forget() }
        if self.st.glassy() { self.scene_moves() }
        for s in self.behind.values_mut() { s.accent = self.scene.accent }
        if !wall { self.ink_closes(); return }
        let _ = self.ink_paint();
        // A film below has to be gone by then.
        let number = self.ink.number;
        self.after(150, act(move |a| if a.ink.number == number && !a.ink.asked { a.ink_waits() }));
    }

    /// The window stays until Windows shows the new wallpaper below it.
    fn ink_waits(&mut self) {
        let Some(r) = &self.ink.run else { return };
        let since = |t: Option<Instant>| t.map_or(0.0, |t| t.elapsed().as_secs_f32());
        let ready = if pretended().is_empty() && !matches!(r.goal, Goal::Picture(None)) { since(r.done) > SETTLES || since(r.told) > 8.0 } else { true };
        if ready {
            self.ink_closes();
            return self.read_wallpaper();
        }
        let number = self.ink.number;
        self.after(200, act(move |a| if a.ink.number == number && !a.ink.asked { a.ink_waits() }));
    }

    /// Puts the window away, and its pictures.
    pub fn ink_closes(&mut self) {
        INK.store(0, Relaxed);
        self.ink.holds = false;
        if self.ink.run.take().is_none() && self.ink.target.is_none() { return }
        unsafe { let _ = ShowWindow(self.ink.window, SW_HIDE); }
        self.ink.target = None;
        // Whatever Windows moved meanwhile, the bar and the island lie above the desktop again.
        self.climb_soon();
        crate::gpu::changed();
        if self.ink.tries.is_none() { self.ink.dye = None }
        self.gpu.rest();
    }

    /// The small pictures in the settings are the real thing, only smaller. They play once when the page comes, and while the
    /// pointer is on one of them.
    fn tries_frame(&mut self, seconds: f32) -> bool {
        let open = self.panel.shown() == Some(crate::panel::Page::Walls) && self.st.ink.on;
        if !open { if self.ink.tries.take().is_some() && self.ink.run.is_none() { self.ink.dye = None } self.ink.over.set(None); return false }
        let Some(t) = &mut self.ink.tries else {
            if !std::mem::replace(&mut self.ink.asks, true) {
                aside(|| send(Mail::Samples(SAMPLES.map(|n| wall::load(wall::From::Bytes(crate::sets::WALLS[n].1), SAMPLE.0).ok()))));
            }
            return false;
        };
        let Some(dye) = &self.ink.dye else { return false };
        let (mut moving, mut fresh) = (false, false);
        for i in 0..WAYS.len() {
            let over = self.ink.over.get() == Some(i);
            let p = &mut t.part[i];
            // It goes on to its end, and then stops where it is easy to recognize.
            if over && *p == REST[i] { *p = 0.0 }
            if !MOVES.get() { *p = REST[i] } else if *p != REST[i] || over {
                let from = *p;
                *p += seconds / 1.7;
                if !over && from < REST[i] && *p >= REST[i] { *p = REST[i] } else if *p > 1.25 { *p = if over { 0.0 } else { -0.05 } }
                moving = true;
            }
            if t.drawn[i] == *p { continue }
            (t.drawn[i], fresh) = (*p, true);
            let (w, h) = (SAMPLE.0 as f32, SAMPLE.1 as f32);
            let at = [[0.30, 0.42], [0.38, 0.45], [0.5, 0.5], [0.30, 0.85], [0.24, 0.66], [0.2, 0.3]][i];
            let c = self.scene.accent;
            let far = (w * f32::max(at[0], 1.0 - at[0])).hypot(h * f32::max(at[1], 1.0 - at[1])) / h;
            let dip = Dip { size: [w, h], from: [w * at[0], h * at[1]], offset: [0.0; 2], unit: h, far, part: p.clamp(0.0, 1.0), style: i as f32, mode: 0.0, seed: 0.37, tone: [c.r, c.g, c.b, 1.0] };
            let [a, b] = [Some(t.two[0].clone()), Some(t.two[1].clone())];
            self.gpu.dip_on(dye, &t.all[i], dip, [&a, &b, &a, &b]);
        }
        self.panel.stale |= fresh;
        moving
    }

    pub fn ink_samples(&mut self, pictures: [Option<crate::index::Picture>; 2]) {
        self.ink.asks = false;
        let [Some(a), Some(b)] = pictures else { return };
        let made = || -> windows::core::Result<(Tries, Dye)> {
            let two = [self.gpu.picture(a.0, a.1, &a.2)?, self.gpu.picture(b.0, b.1, &b.2)?];
            let all = WAYS.iter().map(|_| self.gpu.canvas(SAMPLE.0, SAMPLE.1)).collect::<Result<_, _>>()?;
            // One after the other.
            Ok((Tries { two, all, part: std::array::from_fn(|i| -0.3 - i as f32 * 0.16), drawn: [9.0; 6] }, self.gpu.dye()?))
        }();
        if let Ok((t, dye)) = made { self.ink.tries = Some(t); if self.ink.dye.is_none() { self.ink.dye = Some(dye) } }
    }
}

/// Whether it lies over the desktop of Windows, where it can be seen.
fn above_desktop(window: HWND) -> bool {
    let mut next = window;
    while let Ok(w) = unsafe { GetWindow(next, GW_HWNDNEXT) } {
        if crate::tasks::class(w) == "Progman" { return true }
        next = w;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chance_brings_every_way_and_none_twice_in_a_row() {
        for last in 0..WAYS.len() {
            let all: std::collections::BTreeSet<usize> = (0..60).map(|d| another(Some(last), d)).collect();
            assert!(!all.contains(&last) && all.len() == WAYS.len() - 1);
        }
        assert_eq!((0..60).map(|d| another(None, d)).collect::<std::collections::BTreeSet<_>>().len(), WAYS.len());
        let old: crate::store::Ink = serde_json::from_str(r#"{"on":true,"style":3,"time":1.6}"#).unwrap();
        assert!(old.shuffle && old.style == 3);
    }

    #[test]
    fn everything_is_passed_once() {
        for style in 0..WAYS.len() {
            for (d, u, v) in [(0.0, 0.5, 0.5), (0.4, 0.1, 0.05), (0.9, 0.9, 0.3), (1.4, 0.02, 0.95), (1.5, 0.98, 0.5)] {
                let all: Vec<bool> = (0..=100).map(|p| reached(style, p as f32 / 100.0, d, 1.5, u, v)).collect();
                assert!(!all[0] && all[100], "{style}");
                assert_eq!(all.windows(2).filter(|w| w[0] != w[1]).count(), 1, "{} at {d}", WAYS[style]);
            }
        }
    }

    #[test]
    fn what_is_near_changes_first() {
        for style in [0, 1, 3, 4, 5] {
            let when = |d| (0..=100).find(|p| reached(style, *p as f32 / 100.0, d, 1.5, 0.5, 0.5)).unwrap();
            assert!(when(0.1) < when(0.7) && when(0.7) < when(1.3), "{}", WAYS[style]);
        }
    }

    #[test]
    fn icons_stay_on_the_new_picture() {
        let (old, mut seen, mut new) = (vec![40u8; 16], vec![42u8; 16], vec![200u8; 16]);
        seen[4..8].copy_from_slice(&[255, 255, 255, 255]);
        icons(&mut new, &seen, &old);
        assert_eq!((new[0], new[4], new[8]), (200, 255, 200));
        assert!(alike(&vec![42; 4000], &vec![40; 4000]) && !alike(&vec![0; 4000], &vec![90; 4000]));
    }
}
