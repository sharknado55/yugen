//! The dynamic island: a drop of glass at the top of the main screen. It is as small as what it has to say, and flows out of the
//! edge, into other shapes and back. Under the pointer it opens.

use crate::bar::{cell, shade};
use crate::clips::{self, Thing, What};
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::lyrics::Stand;
use crate::motion::*;
use crate::panel::Page;
use crate::pills::{holds, Pills};
use crate::say::{Kind as Says, Spot};
use crate::slider::Glider;
use crate::status::Net;
use crate::behind::seen;
use crate::store::{whole_day, Glass, Kind, Part};
use crate::ui::{act, hit, Ui, Zone};
use crate::{day, media, player, pretended, signs, status, weather, App, Mouse, Screen, Who};
use std::{collections::HashMap, time::{Duration, Instant}};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectComposition::IDCompositionTarget;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The room it has at the top of the screen with the pills beside it, in dp, and how much of that is for itself.
const ROOM: (f32, f32) = (1240.0, 420.0);
const WIDE: f32 = 620.0;
/// How high it is while it is small.
const SMALL_HIGH: f32 = 34.0;
/// How far the ramp of a notch reaches to each side.
const RAMP: f32 = 40.0;
const WORDS: Style = Style(14.5, 620.0, 0.0, 1.25);
const GAP: f32 = 14.0;
/// The room each arrow takes beside a page.
const ARROW: f32 = 26.0;
/// One thing on the shelf with the gap to the next, how many lie side by side, and how much of them can be seen at once.
const CARD: (f32, f32) = (142.0, 90.0);
const BETWEEN: f32 = 8.0;
const ACROSS: usize = 3;
const VIEW: f32 = 300.0;
/// How long something has to be dragged before it comes out for that.
const HAUL: u64 = 180;
/// How long a song that was stopped is still shown.
const QUIET: Duration = Duration::from_secs(12);
/// How often it looks whether the pointer is still on it, in milliseconds, and how long that may be away until it closes.
const WATCH: u64 = 110;
const LEAVES: Duration = Duration::from_millis(280);
const SOON: Duration = Duration::from_millis(90);
/// How long it takes at most until a new page has its size.
const TURNS: Duration = Duration::from_millis(700);
/// The pages it can always open on.
pub const FIRST: [&str; 4] = ["Time", "Music", "Timer", "Shelf"];
/// The parts it can hold while nothing is going on.
pub const PARTS: [Part; 8] = [Part::Clock, Part::Weather, Part::Battery, Part::Task, Part::Net, Part::Sound, Part::Chip, Part::Keys];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Show { Gone, Empty, Parts, Live, Sound, Light, Power, Ears, Ring, Open, Drop }

/// What the open island can show, each on a page of its own.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Leaf { Home, Music, Timer, Shelf }

struct Hold { part: Part, grip: f32, now: (f32, f32), moved: bool }

pub struct Isle {
    pub window: HWND,
    target: Option<IDCompositionTarget>,
    layer: Option<Layer>,
    /// Four small bars that Windows moves by itself, so a song costs nothing.
    bars: Vec<Layer>,
    /// The colour and size the bars were drawn in, and whether they dance.
    danced: Option<(Color, f32, bool)>,
    screen: Screen,
    wide: Spring,
    tall: Spring,
    /// 0 is behind the edge of the screen, 1 in its place.
    out: Spring,
    /// How far what is on it has appeared.
    fresh: Spring,
    wash: Spring,
    show: Show,
    /// Something that is only shown for a moment.
    flash: Option<(Show, Instant)>,
    /// The pointer is on it.
    near: bool,
    /// The pointer is on a pill beside it, or was a moment ago. Until that is over a hidden island stays there with its pills.
    rides: bool,
    pub open: bool,
    /// The page it shows, the one that leaves and to which side, and how far that is.
    pub leaf: Leaf,
    gone: Option<(Leaf, f32)>,
    slide: Spring,
    /// What was connected, how full its battery is, and whether it is worn.
    ears: (String, Option<u8>, bool),
    /// The words of the song, and how far the line in the small island has come.
    stand: Stand,
    said: (String, Spring),
    /// Something is held over it.
    held: bool,
    /// It already looks whether the pointer is still there, since when that is away, and how long it waits for it then.
    watched: bool,
    away: Option<Instant>,
    stays: Duration,
    /// When the user went to another page, which may be a smaller one.
    turned: Option<Instant>,
    /// What the window was told last about the pointer.
    touched: bool,
    /// Something is dragged anywhere, so it waits for that.
    drags: bool,
    /// What lies on the shelf, the newest first.
    pub things: Vec<Thing>,
    roll: Spring,
    /// What was copied from there a moment ago.
    told: Option<(u64, Instant)>,
    /// Where things lie that can be carried away. Nothing means all files.
    tiles: Vec<(Rect, Option<u64>)>,
    grab: Option<(Option<u64>, f32, f32)>,
    /// Counts what is dragged, so that an old question does not end a new one.
    hauls: u32,
    thumbs: HashMap<String, Option<ID2D1Bitmap1>>,
    zones: Vec<Zone>,
    hover: Option<usize>,
    press: Option<usize>,
    pressed: Spring,
    seek: Glider,
    /// Where the song can be pulled along.
    slot: Option<Rect>,
    pulls: bool,
    hold: Option<Hold>,
    /// Where each part is, and how far it still has to go there.
    pieces: HashMap<Part, (f32, f32, Spring)>,
    quiet: Option<Instant>,
    second: i64,
    /// The first news of something is no change.
    pub known: [bool; 2],
    /// How much of the upper edge the bar takes, in pixels.
    pub under: i32,
    /// Where it takes the pointer: the glass, and what else belongs to it at the edge.
    region: [[i32; 4]; 2],
    /// The pills beside it, and how far what is drawn reaches from the middle because of them, in dp.
    pub pills: Pills,
    reach: f32,
    pub stale: bool,
    /// Only what lies behind its glass changed.
    pub dull: bool,
}

impl Isle {
    pub fn new(gpu: &Gpu, window: HWND, screen: Screen) -> Result<Isle> {
        let mut isle = Isle {
            window, target: None, layer: None, bars: Vec::new(), danced: None, screen, wide: Spring::far(60.0, (0.74, 330.0)), tall: Spring::far(SMALL_HIGH, (0.78, 360.0)), out: Spring::new(0.0, (0.72, 260.0)), fresh: Spring::new(0.0, CALM), wash: Spring::new(0.0, CALM),
            show: Show::Gone, flash: None, near: false, rides: false, open: false, leaf: Leaf::Home, gone: None, slide: Spring::new(1.0, (0.82, 300.0)), ears: Default::default(), stand: Stand::new(), said: (String::new(), Spring::new(1.0, (0.9, 260.0))), held: false, watched: false, away: None, stays: LEAVES, turned: None, touched: false, drags: false, things: Vec::new(), roll: Spring::far(0.0, SWIFT), told: None, tiles: Vec::new(), grab: None, hauls: 0, thumbs: HashMap::new(), zones: Vec::new(), hover: None, press: None, pressed: Spring::new(1.0, POP), seek: Glider::new(0.0), slot: None, pulls: false, hold: None, pieces: HashMap::new(),
            quiet: None, second: 0, known: [false; 2], under: 0, region: [[-1; 4]; 2], pills: Pills::default(), reach: WIDE / 2.0, stale: true, dull: false,
        };
        isle.attach(gpu)?;
        Ok(isle)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.window)?;
        self.layer = Some(Layer::new(gpu, &top)?);
        self.bars = (0..4).map(|_| Layer::new(gpu, &top)).collect::<Result<_>>()?;
        (self.target, self.danced, self.stale) = (Some(target), None, true);
        Ok(())
    }

    pub fn drop_layers(&mut self) {
        self.bars.clear();
        self.thumbs.clear();
        (self.layer, self.target) = (None, None);
    }

    /// The time left of the timer. Only a new second is news.
    pub fn count(&mut self, left: i64) {
        let second = if left > 0 { (left + 999) / 1000 } else { left.signum() };
        if second != self.second { self.second = second; self.stale = true }
    }

    /// Something of what is played changed.
    pub fn sang(&mut self, playing: bool, before: bool) {
        if before && !playing { self.quiet = Some(Instant::now()) }
        if playing { self.quiet = None }
        self.stale = true;
    }
}

/// Everything its parts say.
struct Facts<'a> { clock: String, degrees: String, sky: &'static str, says: &'static str, battery: Option<(u8, bool)>, busy: String, net: &'a Net, sound: (f32, bool), keys: &'a str, task: &'a str }

impl Facts<'_> {
    fn wide(&self, gpu: &Gpu, part: Part) -> f32 {
        let long = |t: &str| if t.is_empty() { 0.0 } else { gpu.measure(t, WORDS, 180.0, 1).0.min(180.0) };
        match part {
            Part::Clock => long(&self.clock),
            Part::Weather => if self.degrees.is_empty() { 0.0 } else { long(&self.degrees) + 23.0 },
            Part::Battery => if self.battery.is_some() { 44.0 } else { 0.0 },
            Part::Task => long(self.task),
            Part::Chip => gpu.measure("88%", WORDS, 90.0, 1).0 + 23.0,
            Part::Keys => long(self.keys),
            _ => 20.0,
        }
    }

    fn draw(&self, p: &mut Painter, part: Part, x: f32, middle: f32, w: f32, colour: Color) {
        let words = |p: &Painter, t: &str, x: f32| { p.text(t, x, middle - WORDS.high() / 2.0, w + 4.0, WORDS, white(1.0), Side::Left, 1); };
        let sign = |p: &Painter, s: &'static str, c| p.icon(s, x, middle - 10.0, 20.0, c);
        match part {
            Part::Clock => words(p, &self.clock, x),
            Part::Weather => { p.icon(self.sky, x, middle - 9.5, 19.0, white(1.0)); words(p, &self.degrees, x + 23.0) }
            Part::Battery => if let Some((left, plugged)) = self.battery { { let ink = p.ink.take(); cell(p, x + w / 2.0, middle, left, plugged, true, colour); p.ink = ink } },
            Part::Task => words(p, self.task, x),
            Part::Chip => { p.icon(signs::CHIP, x, middle - 9.5, 19.0, white(1.0)); words(p, &self.busy, x + 23.0) }
            Part::Keys => words(p, self.keys, x),
            Part::Sound => sign(p, loud(self.sound), white(1.0)),
            Part::Net => match self.net {
                Net::Cable => sign(p, signs::CABLE, white(1.0)),
                net => { let bars = if let Net::Wifi(_, n) = net { *n } else { 0 }; for (i, wave) in signs::WAVES.iter().enumerate() { sign(p, wave, white(if i < bars as usize { 1.0 } else { 0.35 })) } }
            },
            _ => {}
        }
    }
}

fn loud((loud, muted): (f32, bool)) -> &'static str { if muted || loud < 0.005 { signs::MUTE } else if loud < 0.4 { signs::QUIET } else { signs::SOUND } }

/// The order of the parts when [held] lies at [x]: before the first one whose middle is further right.
fn order(parts: &[Part], held: Part, x: f32, middle: impl Fn(Part) -> f32) -> Vec<Part> {
    let mut next: Vec<Part> = parts.iter().copied().filter(|p| *p != held).collect();
    let at = next.iter().position(|p| middle(*p) > x).unwrap_or(next.len());
    next.insert(at, held);
    next
}

impl App {
    /// Puts it where it belongs, or takes it away.
    pub fn place_isle(&mut self) {
        self.isle.screen = self.screen_named("").clone();
        // With the bar at the upper edge it hangs below that.
        self.isle.under = self.bar_of(Who::Bar).below();
        if self.st.bar.on { self.isle.screen.area.top += self.isle.under }
        crate::KEEPS.store(self.st.isle.on && self.st.isle.shelf, std::sync::atomic::Ordering::Relaxed);
        self.isle.region = [[-1; 4]; 2];
        self.isle.stale = true;
        self.pill_watch();
        if !self.st.isle.on { (self.isle.open, self.isle.flash) = (false, None); return }
        let (s, a) = (self.isle_scale(), self.isle.screen.area);
        let (w, h) = ((ROOM.0 * s) as i32, (ROOM.1 * s) as i32);
        unsafe { let _ = SetWindowPos(self.isle.window, HWND_TOPMOST, (a.left + a.right - w) / 2, a.top, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW); }
        self.look_around();
    }

    /// The part of the screen its glass can show, in pixels, while it is there and of glass.
    pub fn isle_place(&self) -> Option<RECT> {
        let i = &self.isle;
        if !self.st.isle.on || self.st.isle.skin != 0 || i.out.goal == 0.0 && i.out.at < 0.02 && !i.pills.any() { return None }
        let (s, a) = (self.isle_scale(), i.screen.area);
        let (w, h) = ((i.reach * 2.0 * s) as i32, (if i.show == Show::Open { ROOM.1 } else { 120.0 } * s) as i32);
        let left = (a.left + a.right - w) / 2;
        Some(RECT { left: left.max(a.left), top: a.top, right: (left + w).min(a.right), bottom: a.top + h })
    }

    fn isle_scale(&self) -> f32 { self.isle.screen.scale * self.st.isle.size }

    /// Something to listen with was connected.
    pub fn ears(&mut self, name: String, left: Option<u8>, worn: bool) {
        self.isle.ears = (name, left, worn);
        self.flash(Show::Ears, 4500);
    }

    /// Shows something for a moment.
    pub fn flash(&mut self, what: Show, ms: u64) {
        let i = &self.st.isle;
        if !i.on || !(match what { Show::Power => i.power, Show::Ears => i.ears, _ => i.levels }) { return }
        self.isle.flash = Some((what, Instant::now() + Duration::from_millis(ms)));
        self.isle.stale = true;
        self.after(ms + 15, act(|a| a.isle.stale = true));
    }

    /// The battery was plugged in, unplugged, or is running low.
    pub fn power_news(&mut self, before: Option<(u8, bool)>, now: Option<(u8, bool)>) {
        let (Some(b), Some(n)) = (before, now) else { return };
        let fell = |to: u8| b.0 > to && n.0 <= to && !n.1;
        if b.1 != n.1 { self.flash(Show::Power, 3200) } else if fell(20) || fell(10) { self.flash(Show::Power, 6000) }
    }

    /// Whether the island says that the timer ended.
    pub fn isle_rings(&self) -> bool { self.st.isle.on && self.st.isle.timer && !self.ground().fullscreen }

    fn isle_arranging(&self) -> bool { self.panel.shown() == Some(Page::Isle) && self.st.isle.idle == 2 }

    fn isle_sings(&self) -> bool { self.st.isle.music && self.song.as_ref().is_some_and(|s| s.playing || self.isle.quiet.is_some_and(|q| q.elapsed() < QUIET)) }

    fn isle_shows(&self) -> Show {
        let (i, left) = (&self.st.isle, self.st.time_left());
        if !i.on || self.ground().fullscreen { return Show::Gone }
        if self.isle_arranging() { return Show::Parts }
        if self.isle.open { return Show::Open }
        if self.isle.drags { return Show::Drop }
        if let Some((what, until)) = self.isle.flash { if until > Instant::now() { return what } }
        if i.timer && left < 0 && day::now() - self.st.timer_end < 600_000 { return Show::Ring }
        if i.shy && !self.isle.near && !self.isle.rides { return Show::Gone }
        if self.isle_sings() || i.timer && left > 0 { return Show::Live }
        // Called back to the edge, something has to be there.
        if i.shy && i.idle == 0 { return Show::Empty }
        [Show::Gone, Show::Empty, Show::Parts][i.idle.min(2) as usize]
    }

    pub fn isle_mouse(&mut self, kind: Mouse, x: f32, y: f32) {
        let s = self.isle_scale();
        let (x, y) = (x / s, y / s);
        let over = if kind == Mouse::Leave { None } else { hit(&self.isle.zones, x, y) };
        self.isle.touched = kind != Mouse::Leave;
        self.isle_watch();
        let busy = self.isle.press.is_some() || self.isle.pulls || self.isle.hold.is_some() || self.isle.grab.is_some();
        if !busy && self.pill_mouse(kind, x, y) {
            // It is beside the island now, which goes on its own way.
            (self.isle.touched, self.isle.rides) = (false, self.st.isle.shy);
            if !self.isle.open { self.isle.near = false }
            if self.isle.hover.take().is_some() { self.isle.stale = true }
            return;
        }
        match kind {
            Mouse::Move => {
                if self.isle.pulls { let slot = self.isle.slot.unwrap_or_default(); let to = self.isle.seek.pull(slot, x); self.song_to(to); self.isle.stale = true; return }
                if self.isle.hold.is_some() { return self.isle_carry(x, y) }
                if let Some((which, a, b)) = self.isle.grab.filter(|_| !self.by_finger) { return if (x - a).hypot(y - b) > 5.0 { self.isle_give(which) } }
                self.isle_back();
                if !self.isle.near {
                    (self.isle.near, self.isle.rides, self.isle.stale) = (true, false, true);
                    // Only passing over it on the way to a window opens nothing.
                    if !self.st.isle.click && !self.calm() && !self.isle_arranging() { self.after(170, act(|a| if a.isle.near && !a.isle_arranging() && !matches!(a.isle_shows(), Show::Gone | Show::Drop) { a.isle_open(true) })) }
                }
                if over != self.isle.hover { (self.isle.hover, self.isle.stale) = (over, true) }
            }
            Mouse::Leave => if !self.isle.pulls && self.isle.hold.is_none() && self.isle.grab.is_none() {
                (self.isle.hover, self.isle.stale) = (None, true);
            },
            Mouse::Down => {
                self.isle.press = over;
                self.isle.pressed.jump(0.93);
                self.isle.stale = true;
                if self.isle_arranging() {
                    let found = self.isle.pieces.iter().find(|(_, p)| x >= p.0 - GAP / 2.0 && x < p.0 + p.1 + GAP / 2.0).map(|(k, p)| (*k, x - p.0));
                    self.isle.hold = found.map(|(part, grip)| Hold { part, grip, now: (x, y), moved: false });
                } else if let Some(slot) = self.isle.slot.filter(|a| a.has(x, y)) {
                    self.isle.pulls = true;
                    if !self.isle.seek.take(slot, x) { let to = self.isle.seek.pull(slot, x); self.song_to(to) }
                } else if self.isle.open && over.is_none_or(|z| z == 0 || self.isle.tiles.iter().any(|t| t.0 == self.isle.zones[z].area)) {
                    self.isle.grab = self.isle.tiles.iter().find(|t| t.0.has(x, y)).map(|t| (t.1, x, y));
                }
            }
            Mouse::Up => {
                self.isle.pressed.goal = 1.0;
                self.isle.stale = true;
                let was = self.isle.press.take();
                self.isle.grab = None;
                if self.isle.hold.is_some() { return self.isle_lay() }
                if std::mem::take(&mut self.isle.pulls) { self.isle.seek.drop(); return self.song_set() }
                if let Some(z) = over.filter(|_| over == was) { let go = self.isle.zones[z].act.clone(); go(self) }
            }
            Mouse::Right => { self.isle_open(false); self.open(Page::Isle) }
            Mouse::Middle => {}
        }
    }

    /// What scrolls in it, how far, and its scale.
    pub fn isle_reel(&mut self) -> Option<(&mut Spring, f32, f32)> {
        let scale = self.isle_scale();
        let i = &mut self.isle;
        (i.show == Show::Open && i.leaf == Leaf::Shelf).then(|| { let most = shelf_tall(i.things.len()) - VIEW; (&mut i.roll, most, scale) })
    }

    /// How many pixels a dp is in a window.
    pub fn scale_of(&self, who: Who) -> f32 { match who { Who::Isle => self.isle_scale(), Who::Panel => self.panel.scale, _ => self.bar.screen.scale } }

    pub fn isle_wheel(&mut self, by: f32) {
        if self.isle.show == Show::Open && self.isle.leaf == Leaf::Shelf {
            let most = shelf_tall(self.isle.things.len()) - VIEW;
            roll(&mut self.isle.roll, by, CARD.1, most);
            self.isle.stale = true;
            return;
        }
        self.sound.0 = (self.sound.0 + by * 0.04).clamp(0.0, 1.0);
        status::ask(status::Ask::Volume(self.sound.0));
        self.bar.stale = true;
        self.flash(Show::Sound, 1500);
    }

    /// The mouse was taken away while something was held.
    pub fn isle_lost(&mut self) {
        self.pill_lost();
        if self.isle.hold.is_some() { self.isle_lay() }
        if std::mem::take(&mut self.isle.pulls) { self.isle.seek.drop(); self.song_set() }
        self.isle.grab = None;
        if self.isle.press.take().is_some() { (self.isle.pressed.goal, self.isle.stale) = (1.0, true) }
    }

    pub fn isle_open(&mut self, on: bool) {
        if self.isle.open == on { self.isle.stale = true; return }
        (self.isle.open, self.isle.stale, self.isle.slot) = (on, true, None);
        // Small pictures are only kept while they can be seen.
        if !on { self.after(700, act(|a| if !a.isle.open { a.isle.thumbs.clear() })) }
        if on { self.isle_watch(); self.isle_begin(); self.isle.flash = None; let at = self.heard(); self.isle.seek = Glider::new(at); if self.isle_sings() { media::ask(media::Ask::Time) } }
    }

    /// The pages there are now, from the left.
    fn isle_leaves(&self) -> Vec<Leaf> {
        let i = &self.st.isle;
        [(Leaf::Home, true), (Leaf::Music, i.music && self.song.is_some()), (Leaf::Timer, i.timer && self.st.time_left() > 0), (Leaf::Shelf, i.shelf)].into_iter().filter(|l| l.1).map(|l| l.0).collect()
    }

    /// It opens on the page the user chose, or on what is going on.
    fn isle_begin(&mut self) {
        let chosen = [None, Some(Leaf::Home), Some(Leaf::Music), Some(Leaf::Timer), Some(Leaf::Shelf)][self.st.isle.first.min(4) as usize].filter(|l| self.isle_leaves().contains(l));
        let now = if self.isle.held { Leaf::Shelf } else if let Some(l) = chosen { l } else if self.isle_sings() { Leaf::Music } else if self.st.isle.timer && self.st.time_left() > 0 { Leaf::Timer } else { Leaf::Home };
        (self.isle.leaf, self.isle.gone) = (now, None);
        self.isle.slide.jump(1.0);
        self.isle_look();
    }

    /// To the next page, or the one before.
    fn isle_page(&mut self, by: isize) {
        let all = self.isle_leaves();
        let at = all.iter().position(|l| *l == self.isle.leaf).unwrap_or(0) as isize;
        self.isle_go(all[(at + by).rem_euclid(all.len() as isize) as usize], by as f32);
        // A smaller page may leave the pointer outside. That is no wish to close it.
        let stays = self.isle.stays.max(Duration::from_secs_f32(self.st.isle.stays));
        (self.isle.turned, self.isle.stays, self.isle.away) = (Some(Instant::now()), stays, None);
    }

    /// The pointer is on it. If it came back after a change of pages, or never left, the short time counts again.
    fn isle_back(&mut self) {
        let away = self.isle.away.take().is_some();
        if self.isle.turned.is_some_and(|t| away || t.elapsed() > TURNS) { (self.isle.turned, self.isle.stays) = (None, LEAVES) }
    }

    fn isle_go(&mut self, to: Leaf, side: f32) {
        if to == self.isle.leaf { return }
        self.isle.gone = Some((std::mem::replace(&mut self.isle.leaf, to), side));
        self.isle.slide.jump(0.0);
        self.isle.slide.goal = 1.0;
        (self.isle.stale, self.isle.slot, self.isle.hover) = (true, None, None);
        self.isle_look();
    }

    /// Reads what lies on the shelf. Files that are gone are taken off.
    fn isle_look(&mut self) {
        if self.isle.leaf != Leaf::Shelf { return }
        let before = self.isle.things.len();
        self.isle.things.retain(|t| if let What::File(f) = &t.what { std::path::Path::new(f).exists() } else { true });
        if self.isle.things.len() != before { self.isle_keep() }
        let i = &mut self.isle;
        i.thumbs.retain(|k, _| i.things.iter().any(|t| t.key() == *k));
        let new: Vec<(String, What)> = i.things.iter().filter(|t| matches!(t.what, What::File(_) | What::Picture(_))).map(|t| (t.key(), t.what.clone())).filter(|t| !i.thumbs.contains_key(&t.0)).collect();
        for t in &new { i.thumbs.insert(t.0.clone(), None); }
        clips::thumbs(new);
        i.stale = true;
    }

    /// Only this much of the shelf is known after a restart.
    pub fn isle_keep(&mut self) { (self.st.clips, self.st.isle.files) = clips::lasting(&self.isle.things) }

    /// Something was copied, or laid on the shelf.
    pub fn isle_copied(&mut self, new: Vec<What>, laid: bool) {
        if !self.st.isle.on || !self.st.isle.shelf || new.is_empty() { return }
        clips::add(&mut self.isle.things, new, laid);
        self.isle_keep();
        self.isle.roll.goal = 0.0;
        self.isle.stale = true;
        if self.isle.open { self.isle_look() }
    }

    /// Copies something from the shelf again.
    fn isle_copy(&mut self, id: u64) {
        let Some(t) = self.isle.things.iter().find(|t| t.id == id) else { return };
        if !clips::copy(self.isle.window, &t.what) { return }
        (self.isle.told, self.isle.stale) = (Some((id, Instant::now())), true);
        self.after(1000, act(|a| a.isle.stale = true));
    }

    fn isle_pin(&mut self, id: u64) {
        let Some(t) = self.isle.things.iter_mut().find(|t| t.id == id) else { return };
        t.pinned = !t.pinned;
        clips::keep_picture(t);
        self.isle_keep();
        self.isle.stale = true;
    }

    fn isle_take_off(&mut self, id: u64) {
        let Some(n) = self.isle.things.iter().position(|t| t.id == id) else { return };
        let mut t = self.isle.things.remove(n);
        if std::mem::take(&mut t.pinned) { clips::keep_picture(&t) }
        self.isle_keep();
        self.isle_look();
    }

    /// Something is dragged somewhere, or was. The island comes out and waits for it.
    pub fn isle_drag(&mut self, on: bool) {
        let i = &mut self.isle;
        if !on { if i.drags { (i.drags, i.stale) = (false, true) } i.hauls += 1; return }
        if !self.st.isle.on || !self.st.isle.shelf || self.games() { return }
        self.isle.hauls += 1;
        let haul = self.isle.hauls;
        self.after(HAUL, act(move |a| a.isle_hauls(haul)));
    }

    /// Not every program says that it let go, so the buttons of the mouse are asked too.
    fn isle_hauls(&mut self, haul: u32) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
        if self.isle.hauls != haul { return }
        if pretended().is_empty() && ![VK_LBUTTON, VK_RBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0) { return self.isle_drag(false) }
        if !self.isle.drags { (self.isle.drags, self.isle.stale) = (true, true) }
        self.after(150, act(move |a| a.isle_hauls(haul)));
    }

    pub fn isle_thumb(&mut self, file: String, picture: Option<crate::index::Picture>) {
        let Some(kept) = self.isle.thumbs.get_mut(&file) else { return };
        *kept = picture.and_then(|(w, h, pixels)| self.gpu.bitmap(w, h, &pixels).ok());
        self.isle.stale = true;
    }

    pub fn isle_shelf(&mut self, news: crate::shelf::News) {
        use crate::shelf::News;
        if !self.st.isle.on || !self.st.isle.shelf { return }
        self.isle.stale = true;
        match news {
            News::Over(true) => {
                (self.isle.held, self.isle.near) = (true, true);
                if self.isle.open { self.isle_go(Leaf::Shelf, 1.0) } else { self.isle_open(true) }
                return;
            }
            News::Over(false) => self.isle.held = false,
            News::Laid(new) => {
                self.isle.held = false;
                self.isle_copied(new, true);
            }
        }
        // It stays for a moment, so that one can see what lies there now.
        (self.isle.away, self.isle.stays) = (None, Duration::from_millis(1400));
        self.isle_watch();
    }

    /// One thing, or all files, go where the user carries them.
    fn isle_give(&mut self, which: Option<u64>) {
        (self.isle.grab, self.isle.press) = (None, None);
        self.isle.pressed.goal = 1.0;
        let gives: Vec<Thing> = self.isle.things.iter().filter(|t| match which { Some(id) => t.id == id, None => matches!(t.what, What::File(_)) }).cloned().collect();
        if gives.is_empty() { return }
        unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture(); }
        // A file that only waited here has arrived now. Everything else can be used again.
        let what: Vec<What> = gives.iter().map(|t| t.what.clone()).collect();
        if crate::shelf::carry(self.isle.window, &what) {
            self.isle.things.retain(|t| t.pinned || !t.laid || !gives.iter().any(|g| g.id == t.id));
            self.isle_keep();
        }
        self.isle.stale = true;
        // Explorer moves files by itself, a little later and without saying so.
        for ms in [600, 2500] { self.after(ms, act(|a| a.isle_look())) }
        (self.isle.away, self.isle.stays) = (None, Duration::from_millis(900));
        self.isle_watch();
    }

    fn isle_carry(&mut self, x: f32, y: f32) {
        let Some(h) = &mut self.isle.hold else { return };
        h.moved |= (x - h.now.0).hypot(y - h.now.1) > 4.0;
        h.now = (x, y);
        self.isle.stale = true;
        if !h.moved { return }
        let (part, at) = (h.part, x - h.grip);
        let pieces = &self.isle.pieces;
        let next = order(&self.st.isle.parts, part, at + pieces[&part].1 / 2.0, |p| pieces.get(&p).map_or(0.0, |p| p.0 + p.1 / 2.0));
        self.st.isle.parts = next;
    }

    fn isle_lay(&mut self) {
        let Some(h) = self.isle.hold.take() else { return };
        self.isle.stale = true;
        // Dragged down and away it goes.
        if h.moved && h.now.1 > if self.st.isle.shape == 0 { self.st.isle.lift } else { 0.0 } + SMALL_HIGH + 34.0 { self.st.isle.parts.retain(|p| *p != h.part) }
        // From the hand it flows into its place.
        if let Some(p) = self.isle.pieces.get_mut(&h.part) { p.0 = h.now.0 - h.grip; p.2.jump(0.0) }
    }

    pub fn isle_frame(&mut self, seconds: f32) -> bool {
        let to = self.isle_shows();
        let (sings, heard, scale, arranging, games) = (self.isle_sings(), self.heard(), self.isle_scale(), self.isle_arranging(), self.games());
        // The pills of a hidden island hide and come with it.
        let hid = self.st.isle.shy && to == Show::Gone;
        if self.isle.stale || hid != self.isle.pills.hid { let faces = if hid { Vec::new() } else { self.faces() }; (self.isle.pills.brief, self.isle.pills.hid) = (self.st.isle.brief, hid); self.isle.pills.take(faces, &self.gpu) }
        let leaves = self.isle_leaves();
        if self.isle.open && !leaves.contains(&self.isle.leaf) { self.isle_go(Leaf::Home, -1.0) }
        let forecast = self.st.place.as_ref().or(self.st.widgets.iter().find_map(|w| w.place.as_ref())).and_then(|p| self.weather.iter().find(|f| f.place == *p));
        let full = self.ground().fullscreen;
        let App { isle: i, gpu, scene, behind, st, song, tune, desk, status, sound, pulse, bar, lyrics, .. } = self;
        let scene = seen(behind, scene, Who::Isle);
        if to != i.show {
            // What it says now appears while the glass is on its way.
            if to != Show::Gone { i.fresh.jump(0.0); i.fresh.goal = 1.0 }
            if i.show == Show::Gone && i.out.at < 0.02 { i.wide.jump(40.0); i.tall.jump(SMALL_HIGH * 0.7) }
            if to != Show::Gone { i.show = to } else { i.open = false }
            i.stale = true;
        }
        let there = (to != Show::Gone) as i32 as f32;
        if i.out.goal != there { i.out.goal = there; i.stale = true }
        if i.stale && i.show == Show::Open { i.seek.follow(heard) }
        let mut moving = i.wide.step(seconds) | i.tall.step(seconds) | i.out.step(seconds) | i.fresh.step(seconds) | i.wash.step(seconds) | i.pressed.step(seconds) | i.seek.step(seconds) | i.slide.step(seconds) | i.stand.step(seconds) | i.roll.step(seconds) | i.said.1.step(seconds);
        if !i.slide.moving() { i.gone = None }
        if i.show == Show::Open { moving |= tune.step(seconds) }
        for p in i.pieces.values_mut() { moving |= p.2.step(seconds) }
        // The pills need more room between them where each has a ramp.
        let gap = if st.isle.shape == 2 { 34.0 } else { 8.0 };
        let most = (ROOM.0 / 2.0).min((i.screen.area.right - i.screen.area.left) as f32 / scale / 2.0) - 8.0;
        let runs = i.pills.step(gpu, seconds, st.isle.on && !full, if to == Show::Gone { 0.0 } else { i.wide.goal / 2.0 }, most, gap) || i.pills.any() && moving;
        let loose = std::mem::replace(&mut i.pills.loose, runs);
        moving |= runs;
        let dull = std::mem::take(&mut i.dull) && i.show != Show::Gone;
        if !moving && !loose && !i.stale && (!dull || i.layer.as_mut().is_none_or(|l| gpu.glaze(l, scene, None))) { return false }
        i.stale = false;
        let Some(layer) = &mut i.layer else { return false };

        // Behind the edge nothing is left of it. Only a thin line may call it back.
        if to == Show::Gone && i.out.at < 0.01 && !i.out.moving() {
            i.show = Show::Gone;
        }
        if i.show == Show::Gone && to == Show::Gone && !i.pills.any() {
            layer.clear();
            for b in &mut i.bars { b.clear() }
            (i.danced, i.reach) = (None, WIDE / 2.0);
            cut(i.window, &mut i.region, &mut i.pills.spots, [thread(st, full, scale), [0; 4]], Vec::new());
            return false;
        }

        let time = day::local();
        let whole = st.widgets.iter().find_map(|w| w.whole).unwrap_or_else(whole_day);
        let clock = format!("{}:{:02}", day::hour(time.wHour, whole), time.wMinute);
        let warm = |t: f32| format!("{}°", (if st.widgets.iter().any(|w| w.kind == Kind::Weather && w.fahrenheit) { t * 1.8 + 32.0 } else { t }).round() as i32);
        let facts = Facts {
            clock: if st.isle.date { format!("{clock}  {}", day::short(&time)) } else { clock.clone() },
            degrees: forecast.map(|f| warm(f.now.temp)).unwrap_or_default(), sky: forecast.map_or(signs::WEATHER, |f| weather::sign(f.now.code, f.now.day)), says: forecast.map_or("", |f| weather::says(f.now.code, f.now.day)),
            battery: status.battery, busy: format!("{}%", pulse.cpu), net: &status.net, sound: *sound, keys: &bar.keys, task: st.tasks.first().map_or("", |t| t.now()),
        };
        let left = st.time_left();
        let timer = st.isle.timer && left > 0;
        let rest = day::left(left);
        let rest_wide = gpu.measure(&rest.chars().map(|c| if c == ':' { ':' } else { '0' }).collect::<String>(), WORDS, 99.0, 1).0;
        let song = song.as_ref().filter(|_| sings || i.show == Show::Open && st.isle.music);
        let with_parts = i.show == Show::Parts || i.show == Show::Live && st.isle.idle == 2;
        let parts: Vec<(Part, f32)> = if with_parts { st.isle.parts.iter().map(|p| (*p, facts.wide(gpu, *p))).filter(|p| p.1 > 0.0).collect() } else { Vec::new() };
        let long = parts.iter().map(|p| p.1 + GAP).sum::<f32>() - if parts.is_empty() { 0.0 } else { GAP };

        let arrows = if leaves.len() > 1 { ARROW } else { 0.0 };
        // The words of the song: which line it is at, for the page and for the small island.
        let worded = i.stand.follow(lyrics, song.filter(|_| st.lyrics.on), i.show == Show::Open && i.leaf == Leaf::Music && i.fresh.at > 0.1);
        moving |= i.stand.line.moving() || i.stand.how.moving();
        let leaf_room = |leaf: Leaf| match leaf {
            Leaf::Home => (320.0, 108.0),
            Leaf::Music => song.map_or((392.0, 180.0), |s| player::size(s, worded)),
            Leaf::Timer => (300.0, 72.0),
            Leaf::Shelf => if i.things.is_empty() { (300.0, 108.0) } else { (ACROSS as f32 * CARD.0 - BETWEEN + 36.0, 52.0 + shelf_tall(i.things.len()).min(VIEW) + 6.0) },
        };
        let sung = song.and_then(|s| lyrics.line(s.at() + crate::lyrics::EARLY));
        let line_now = if st.lyrics.on && st.lyrics.small && i.show == Show::Live && song.is_some_and(|s| s.playing) { sung.map_or("", |n| lyrics.lines[n].1.as_str()) } else { "" };
        if i.said.0 != line_now { i.said.0 = line_now.into(); i.said.1.jump(0.0); i.said.1.goal = 1.0; moving = true }
        const LINE: Style = Style(15.0, 600.0, -0.005, 1.3);
        let said_wide = if line_now.is_empty() { 0.0 } else { gpu.measure(line_now, LINE, 330.0, 1).0.min(330.0) };
        let long = if said_wide > 0.0 { said_wide } else { long };
        // How large it has to be.
        let (w, h) = match i.show {
            Show::Gone => (60.0, SMALL_HIGH),
            Show::Empty => (116.0, 30.0),
            Show::Parts => ((long + 32.0).max(60.0), SMALL_HIGH),
            Show::Live => {
                let mut all = if song.is_some() { 6.0 + 24.0 + GAP + 20.0 + 13.0 } else { 26.0 };
                if long > 0.0 { all += long + GAP }
                if timer { all += rest_wide + 23.0 + GAP }
                (all.max(if song.is_some() { 150.0 } else { 0.0 }), SMALL_HIGH)
            }
            Show::Sound | Show::Light => (236.0, SMALL_HIGH),
            Show::Power => (204.0, SMALL_HIGH + 2.0),
            Show::Ears => ((gpu.measure(&i.ears.0, BODY, 220.0, 1).0 + if i.ears.1.is_some() { 148.0 } else { 84.0 }).max(180.0), 52.0),
            Show::Ring => (290.0, 58.0),
            Show::Drop => (268.0, 66.0),
            Show::Open => {
                let (w, h) = leaf_room(i.leaf);
                (w + 2.0 * arrows, h)
            }
        };
        let shape = st.isle.shape;
        let lift = if shape == 0 { st.isle.lift } else { 0.0 };
        // It greets the pointer a little before it opens.
        let more = if i.near && i.show != Show::Open && !arranging { 1.05 } else { 1.0 };
        (i.wide.goal, i.tall.goal) = ((w * more).min(WIDE - if shape == 2 { 2.0 * RAMP + 8.0 } else { 20.0 }), (h * more).min(ROOM.1 - 40.0));
        i.wash.goal = (i.show == Show::Open && song.is_some() && i.leaf == Leaf::Music) as i32 as f32;
        moving |= i.wide.moving() | i.tall.moving() | i.wash.moving();

        let out = i.out.at;
        let half = out.clamp(0.0, 1.0);
        let (bw, bh) = ((i.wide.at * (0.4 + 0.6 * half)).max(8.0), i.tall.at.max(8.0));
        let y = lift - (1.0 - out) * (bh + lift + 12.0);
        let body = rect((ROOM.0 - bw) / 2.0, y, bw, bh);
        let round = (bh / 2.0).min(17.0 + 17.0 * ((bh - SMALL_HIGH) / 70.0).clamp(0.0, 1.0) * (0.4 + 1.2 * st.look.round)) * if shape == 0 { 1.0 } else { 0.8 };
        // A notch goes on above the edge, so only its lower corners are seen.
        let whole = if shape == 0 { body } else { rect(body.x, body.y - 60.0, body.w, body.h + 60.0) };
        // What is drawn for its final size, around the middle of what is there now.
        let (gw, gh) = (i.wide.goal, i.tall.goal);
        let area = rect((ROOM.0 - gw) / 2.0, if lift > y { y + bh - gh } else { lift }, gw, gh);
        let seen = (i.fresh.at * 1.5 - 0.35).clamp(0.0, 1.0) * ((out - 0.45) * 2.4).clamp(0.0, 1.0);
        let accent = scene.accent;
        let skin = st.isle.skin;
        // On a ground of the accent the battery is a deeper one, with its words always white.
        let colour = if skin == 2 { Color { r: accent.r * 0.35, g: accent.g * 0.35, b: accent.b * 0.35, a: 1.0 } } else { shade(st.bar.cell, accent) };
        let ink = (skin == 2).then(|| on(accent));
        let (hover, press) = (i.hover, i.press.map(|z| (z, i.pressed.at)));
        let (mut zones, mut slot, mut dance) = (Vec::new(), None, None);
        let mut tiles = Vec::new();

        // The pills beside it. Their places depend on how wide it is right now, so they ride along with its sides.
        let high = SMALL_HIGH + (bh.clamp(30.0, SMALL_HIGH) - SMALL_HIGH) * half;
        i.pills.place(ROOM.0 / 2.0, bw / 2.0, half, gap, lift, high, high + lift + 12.0);
        // What is drawn grows with them in large steps, because each new size is a new surface.
        if i.pills.any() { i.reach = i.reach.max((i.pills.reach((bw.max(i.wide.goal) / 2.0) * half, gap) / 80.0).ceil() * 80.0).min(ROOM.0 / 2.0) } else { i.reach = WIDE / 2.0 }
        let from = ((ROOM.0 / 2.0 - i.reach) * scale).round() / scale;
        let pill = |r: Rect, soft, dark| Body { r: if shape == 0 { r } else { rect(r.x, r.y - 60.0, r.w, r.h + 60.0) }, round: (r.h / 2.0).min(17.0) * if shape == 0 { 1.0 } else { 0.8 }, soft, dark };

        let corner = { let a = i.screen.area; (((a.left + a.right) as f32 - (ROOM.0 * scale).floor()) / 2.0 + from * scale, a.top as f32) };
        layer.put(from * scale, 0.0);
        let _ = gpu.paint(layer, (i.reach * 2.0 * scale) as u32, (ROOM.1 * scale) as u32, corner, scale, scene, |p| p.shifted(-from, 0.0, |p| {
            // Out of the edge it comes as a drop that lets go.
            let soft = if skin == 0 && st.look.glass == Glass::Liquid { 0.0 } else { 1.0 };
            let dark = if skin == 0 { 0.32 } else { 0.0 };
            let (edge, melt) = match shape {
                0 => (Body { r: rect(ROOM.0 / 2.0 - 80.0, -60.0, 160.0, 58.0), round: 29.0, soft, dark: 0.3 }, 40.0 * (1.0 - half) + if out < 0.98 { 6.0 } else { 0.0 }),
                1 => (Body::default(), 0.0),
                // The edge of the screen itself is the other glass, and between both it runs up like a ramp.
                _ => (Body { r: rect(-60.0, -100.0, ROOM.0 + 120.0, 99.5), round: 0.0, soft, dark }, RAMP * ((y + bh) / SMALL_HIGH).clamp(0.0, 1.0)),
            };
            p.bright = shape == 2;
            let mine = Body { r: whole, round, soft, dark };
            let tint = match skin { 1 => Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }, 2 => alpha(accent, 0.86), _ => NONE };
            if skin == 1 { (p.kind, p.line) = (Some(Glass::Frosted), 0.0) }
            p.wash = tune.over(i.wash.at.clamp(0.0, 1.0) * match skin { 0 => player::strength(st.look.glass), 1 => 0.4, _ => 0.0 });
            // While nothing holds on to the edge, it and the pills are a row in which each melts into the next one.
            let row = shape != 2 && out >= 0.98;
            if out > 0.001 && !(row && i.pills.any()) { p.melted(mine, (melt > 1.0).then_some((edge, melt)), tint) }
            let wash = p.wash.take();
            if row && i.pills.any() {
                // Two that touch are drawn as one, from the middle of the first to the middle of the second. So nothing is drawn twice.
                for side in [-1.0, 1.0] {
                    let all: Vec<(Body, f32)> = std::iter::once((mine, 0.0)).chain(i.pills.beside(side).map(|l| (pill(l.area, soft, dark), l.melt))).collect();
                    let cut = |b: &Body| (b.r.middle().0 * scale).round() / scale;
                    for (k, (body, _)) in all.iter().enumerate() {
                        let next = all.get(k + 1);
                        let (a, b) = (cut(body), next.map_or(ROOM.0 / 2.0 + side * ROOM.0, |n| cut(&n.0)));
                        p.wash = if k == 0 { wash.clone() } else { None };
                        p.clipped(rect(a.min(b), -100.0, (a - b).abs(), ROOM.1 + 200.0), |p| {
                            let melts = next.filter(|n| n.1 > 1.0);
                            p.melted(*body, melts.map(|n| (n.0, n.1)), tint);
                            p.wash = None;
                            if let Some(n) = next.filter(|_| melts.is_none()) { p.melted(n.0, None, tint) }
                        });
                    }
                }
            } else {
                for l in i.pills.list.iter().filter(|l| l.out.at > 0.001) {
                    let (mine, x) = (pill(l.area, soft, dark), l.area.middle().0);
                    // Straight out of the edge, as the island itself.
                    let edge = if shape == 2 { Some((edge, RAMP * 0.62 * (l.area.bottom() / SMALL_HIGH).clamp(0.0, 1.0))) } else if shape == 0 { Some((Body { r: rect(x - 46.0, -60.0, 92.0, 58.0), round: 29.0, soft, dark: 0.3 }, holds(l.out.at) * (1.0 - half))) } else { None };
                    p.melted(mine, edge.filter(|e| e.1 > 1.0), tint);
                }
            }
            (p.kind, p.line, p.wash, p.bright) = (None, 1.0, None, false);
            p.ink = ink;
            i.pills.write(p, accent);
            p.ink = ink;
            p.fade = seen;
            let mut ui = Ui { p, zones: Vec::new(), hover, press, focus: None, accent };
            // A click on the glass itself opens it.
            ui.zones.push(Zone { area: body, act: act(|a| if !a.isle.open && a.isle.show != Show::Ring { a.isle_open(true) }) });
            ui.p.clipped(body, |p| {
                let mut ui = Ui { p, zones: std::mem::take(&mut ui.zones), hover: hover.filter(|z| *z > 0), press: press.filter(|z| z.0 > 0), focus: None, accent };
                let line = area.middle().1;
                let mut lay = |ui: &mut Ui, mut x: f32| {
                    let held = i.hold.as_ref().filter(|h| h.moved);
                    for (part, w) in &parts {
                        let piece = i.pieces.entry(*part).or_insert_with(|| (x, *w, Spring::far(0.0, FOLLOW)));
                        // From where it was it flows to where it is now.
                        if piece.0 != x && arranging { piece.2.at += piece.0 - x }
                        (piece.0, piece.1, piece.2.goal) = (x, *w, 0.0);
                        if piece.2.moving() { moving = true }
                        let mine = held.filter(|h| h.part == *part);
                        let at = mine.map_or(x + piece.2.at, |h| h.now.0 - h.grip);
                        let down = mine.map_or(0.0, |h| (h.now.1 - line).clamp(-4.0, 4.0));
                        let gone = mine.is_some_and(|h| h.now.1 > lift + SMALL_HIGH + 34.0);
                        let before = ui.p.fade;
                        if gone { ui.p.fade *= 0.35 }
                        ui.p.shifted(0.0, down, |p| {
                            facts.draw(p, *part, at, line, *w, colour);
                            if arranging { p.frame(rect(at - 5.5, line - 13.0, w + 11.0, 26.0), 13.0, white(0.4), 1.2) }
                        });
                        ui.p.fade = before;
                        x += w + GAP;
                    }
                    x
                };
                match i.show {
                    Show::Gone | Show::Empty => {}
                    Show::Parts => { lay(&mut ui, area.x + (gw - long) / 2.0); }
                    Show::Live => {
                        let mut x = area.x + if song.is_some() { 6.0 } else { 13.0 };
                        if song.is_some() {
                            let spot = rect(x, line - 12.0, 24.0, 24.0);
                            match &desk.cover { Some(c) => ui.p.photo(c, spot, 12.0), None => ui.p.icon(signs::MUSIC, x + 2.0, line - 10.0, 20.0, white(1.0)) }
                            x += 24.0 + GAP;
                            dance = Some((area.right() - 33.0, line));
                        }
                        if said_wide > 0.0 {
                            let how = i.said.1.at;
                            let fade = ui.p.fade;
                            ui.p.fade = fade * how.clamp(0.0, 1.0);
                            ui.p.text(line_now, x, line - LINE.high() / 2.0 + (1.0 - how) * 9.0, said_wide + 2.0, LINE, white(1.0), Side::Left, 1);
                            ui.p.fade = fade;
                            x += said_wide + GAP;
                        } else if long > 0.0 { x = lay(&mut ui, x) }
                        if timer {
                            // Without parts between, the time stands before the bars.
                            let from = if song.is_some() { area.right() - 33.0 - GAP - rest_wide - 23.0 } else { x };
                            ui.p.icon(signs::TIMER, from, line - 9.5, 19.0, if ink.is_some() { white(1.0) } else { bright(accent) });
                            ui.p.text(&rest, from + 23.0, line - WORDS.high() / 2.0, rest_wide + 4.0, WORDS, white(if st.paused() { 0.6 } else { 1.0 }), Side::Left, 1);
                        }
                    }
                    Show::Sound | Show::Light => {
                        let (sign, value) = if i.show == Show::Sound { (loud(*sound), if sound.1 { 0.0 } else { sound.0 }) } else { (signs::SUN, status.light.unwrap_or(0) as f32 / 100.0) };
                        ui.p.icon(sign, area.x + 12.0, line - 10.0, 20.0, white(1.0));
                        let tube = rect(area.x + 42.0, line - 4.0, gw - 42.0 - 48.0, 8.0);
                        ui.p.fill(tube, 4.0, white(0.22));
                        if value > 0.004 { ui.p.fill(rect(tube.x, tube.y, (tube.w * value).max(8.0), 8.0), 4.0, white(1.0)) }
                        ui.p.text(&format!("{:.0}", value * 100.0), area.right() - 46.0, line - WORDS.high() / 2.0, 32.0, WORDS, white(1.0), Side::Right, 1);
                    }
                    Show::Ears => {
                        let (name, left, worn) = &i.ears;
                        ui.p.disc(area.x + 28.0, line, 17.0, white(0.14));
                        ui.p.icon(if *worn { signs::EARS } else { signs::SOUND }, area.x + 17.0, line - 11.0, 22.0, white(1.0));
                        let room = area.w - if left.is_some() { 122.0 } else { 74.0 };
                        ui.p.text(name, area.x + 54.0, line - BODY.high() / 2.0, room, BODY, white(1.0), Side::Left, 1);
                        if let Some(n) = left {
                            ui.p.ink = None;
                            cell(ui.p, area.right() - 40.0, line, *n, false, true, colour);
                            ui.p.ink = ink;
                        }
                    }
                    Show::Power => {
                        let (n, plugged) = status.battery.unwrap_or((0, false));
                        ui.p.text(if plugged { "Charging" } else if n <= 20 { "Battery low" } else { "On battery" }, area.x + 18.0, line - WORDS.high() / 2.0, 120.0, WORDS, white(1.0), Side::Left, 1);
                        { ui.p.ink = None; cell(ui.p, area.right() - 37.0, line, n, plugged, true, colour); ui.p.ink = ink };
                    }
                    Show::Ring => {
                        ui.p.icon(signs::BELL, area.x + 18.0, line - 13.0, 26.0, if ink.is_some() { white(1.0) } else { bright(accent) });
                        ui.p.text("Time's up", area.x + 56.0, line - BODY.high() / 2.0, 120.0, BODY, white(1.0), Side::Left, 1);
                        let done = rect(area.right() - 100.0, line - 20.0, 88.0, 40.0);
                        ui.button(done, 20.0, act(|a| { a.st.stop_timer(); a.desk.stale(); a.isle.stale = true }), |p| {
                            p.fill(done, 20.0, white(0.2));
                            p.text("Done", done.x, done.middle().1 - LABEL.high() / 2.0, done.w, LABEL, white(1.0), Side::Middle, 1);
                        });
                    }
                    Show::Drop => {
                        ui.p.frame(area.inset(7.0), (area.h / 2.0 - 7.0).min(round - 5.0).max(6.0), white(0.32), 1.5);
                        let w = ui.p.gpu.measure("Drop it here to keep it", BODY, 220.0, 1).0;
                        let x = area.middle().0 - (w + 30.0) / 2.0;
                        ui.p.icon(signs::IMPORT, x, line - 11.0, 22.0, white(1.0));
                        ui.p.text("Drop it here to keep it", x + 30.0, line - BODY.high() / 2.0, w + 4.0, BODY, white(1.0), Side::Left, 1);
                    }
                    Show::Open => {
                        let mut page = |ui: &mut Ui, leaf: Leaf| {
                            let (w, h) = leaf_room(leaf);
                            let area = rect((ROOM.0 - w) / 2.0, area.y, w, h);
                            let line = area.middle().1;
                            match leaf {
                                Leaf::Home => {
                                    let big = Style(42.0, 700.0, -0.03, 1.1);
                                    ui.p.text(&clock, area.x + 24.0, area.y + 16.0, 170.0, big, white(1.0), Side::Left, 1);
                                    ui.p.text(&day::date(&time), area.x + 25.0, area.y + 65.0, 200.0, SMALL, SOFT, Side::Left, 1);
                                    let end = area.right() - 24.0;
                                    if !facts.degrees.is_empty() {
                                        let deg = Style(26.0, 650.0, -0.02, 1.15);
                                        let w = gpu.measure(&facts.degrees, deg, 90.0, 1).0;
                                        ui.p.text(&facts.degrees, end - w - 2.0, area.y + 25.0, w + 4.0, deg, white(1.0), Side::Left, 1);
                                        ui.p.icon(facts.sky, end - w - 36.0, area.y + 26.0, 28.0, white(1.0));
                                        ui.p.text(facts.says, end - 130.0, area.y + 65.0, 130.0, SMALL, SOFT, Side::Right, 1);
                                    } else if let Some((n, plugged)) = facts.battery { { ui.p.ink = None; cell(ui.p, end - 20.0, line, n, plugged, true, colour); ui.p.ink = ink } }
                                }
                                Leaf::Music => if let Some(song) = song {
                                    slot = player::draw(ui, area, &player::View { song, cover: desk.cover.as_ref(), seek: &i.seek, to: tune.to, lyrics, wanted: st.lyrics.on, stand: &i.stand });
                                    // Holding the knob is no click.
                                    if let Some(a) = slot { ui.zones.push(Zone { area: a, act: act(|_| {}) }) }
                                },
                                Leaf::Timer => {
                                    let x = area.x + 40.0;
                                    ui.p.ring(x, line, 18.0, white(0.25), 3.0);
                                    let part = left as f32 / st.timer_whole.max(1) as f32;
                                    ui.p.slice(x, line, 12.0, part.clamp(0.0, 1.0), if ink.is_some() { white(0.9) } else { bright(accent) });
                                    let big = Style(26.0, 700.0, -0.02, 1.15);
                                    ui.p.text(&rest, x + 32.0, line - big.high() / 2.0, 130.0, big, white(if st.paused() { 0.6 } else { 1.0 }), Side::Left, 1);
                                    ui.bare(rect(area.right() - 106.0, line - 21.0, 42.0, 42.0), if st.paused() { signs::PLAY } else { signs::PAUSE }, act(|a| { a.st.pause_timer(); a.desk.stale(); a.isle.stale = true }));
                                    ui.bare(rect(area.right() - 60.0, line - 21.0, 42.0, 42.0), signs::CLOSE, act(|a| { a.st.stop_timer(); a.desk.stale(); a.isle.stale = true }));
                                }
                                Leaf::Shelf => tiles = shelf(ui, area, &i.things, &i.thumbs, i.held, i.roll.at, i.told.filter(|t| t.1.elapsed() < Duration::from_millis(950)).map(|t| t.0)),
                            }
                        };
                        let how = i.slide.at;
                        let (before, base) = (ui.zones.len(), ui.p.fade);
                        // The page from before leaves to one side while the new one comes from the other.
                        if let Some((old, side)) = i.gone {
                            ui.p.fade = base * (1.0 - how * 1.7).clamp(0.0, 1.0);
                            let x = -side * how * 150.0;
                            let back = ui.p.lean(area, 1.0 - 0.06 * how.clamp(0.0, 1.0), (x, 0.0), 1.0);
                            page(&mut ui, old);
                            ui.p.back(back);
                            ui.zones.truncate(before);
                        }
                        ui.p.fade = base * (how * 1.6 - 0.3).clamp(0.0, 1.0);
                        let back = ui.p.lean(area, 0.94 + 0.06 * how, (i.gone.map_or(0.0, |g| g.1) * (1.0 - how) * 150.0, 0.0), 1.0);
                        page(&mut ui, i.leaf);
                        ui.p.back(back);
                        ui.p.fade = base;
                        if arrows > 0.0 {
                            let tall = (gh - 12.0).min(64.0);
                            for (sign, x, by) in [(signs::PAGE_LAST, area.x + 4.0, -1), (signs::PAGE_NEXT, area.right() - 4.0 - ARROW, 1)] {
                                let at = rect(x, line - tall / 2.0, ARROW, tall);
                                ui.button(at, 11.0, act(move |a| a.isle_page(by)), |p| p.icon(sign, at.middle().0 - 14.0, line - 14.0, 28.0, white(0.72)));
                            }
                        }
                    }
                }
                zones = std::mem::take(&mut ui.zones);
            });
        }));
        i.pieces.retain(|k, _| parts.iter().any(|p| p.0 == *k));
        crate::say::tell(Who::Isle, 0, corner, scale, || {
            // The first one is the island itself, below everything that is on it.
            let open = i.open;
            let mine = zones.iter().enumerate().skip(open as usize).filter(|(_, z)| z.area.bottom() > 1.0).map(|(n, z)| Spot { area: z.area.moved(-from, 0.0), zone: Some(n), is: (!open && n == 0).then(|| (Says::Button, "Island".into(), false)) });
            mine.chain(i.pills.named().into_iter().map(|(area, is)| Spot { area: area.moved(-from, 0.0), zone: None, is })).collect()
        });
        (i.zones, i.slot, i.tiles) = (zones, slot, tiles);

        // The bars dance only where they can be seen.
        let tone = if skin == 2 { on(accent) } else { bright(tune.tone) };
        let plays = song.is_some_and(|s| s.playing) && MOVES.get() && !games;
        let (tall, thick) = (16.0 * scale, 3.0 * scale);
        if dance.is_some() && i.danced != Some((tone, scale, plays)) {
            i.danced = Some((tone, scale, plays));
            for (k, b) in i.bars.iter_mut().enumerate() {
                let _ = gpu.paint(b, thick.ceil() as u32, tall.ceil() as u32, (0.0, 0.0), scale, scene, |p| p.fill(rect(0.0, 0.0, 3.0, 16.0), 1.5, tone));
                b.sway(gpu, plays.then_some(([1.15, 1.7, 1.35, 0.95][k], [0.0, 130.0, 250.0, 60.0][k])), tall / 2.0);
            }
        }
        for (k, b) in i.bars.iter().enumerate() {
            if let Some((x, line)) = dance { b.put((x + 5.6 * k as f32) * scale, (line - 8.0) * scale) }
            b.fade(gpu, if dance.is_some() { seen } else { 0.0 });
        }

        // Clicks beside it go to the window below.
        let n = crate::drop::union(body, if to == Show::Gone { body } else { area }).inset(if i.show == Show::Drop { -26.0 } else { -2.0 }).times(scale);
        let px = |x: f32| (x * scale) as i32;
        let glass = if i.hold.is_some() { [0, 0, px(ROOM.0), px(ROOM.1)] } else { [n.x as i32, n.y.max(0.0) as i32, n.right().ceil() as i32, n.bottom().max(0.0).ceil() as i32 + if out < 0.98 { 24 } else { 0 }] };
        let call = if st.isle.shy { 90.0 } else { 0.0 };
        let more = if shape == 2 { let reach = (bw / 2.0 + RAMP).max(call); [px(ROOM.0 / 2.0 - reach), 0, px(ROOM.0 / 2.0 + reach) + 1, px(RAMP)] }
            // The pointer that called it rests at the edge, above the glass. That is still on it, or it would go and come forever. So
            // this reaches as far as the glass does, which can be much wider than the line that calls it.
            else if st.isle.shy { [glass[0].min(px(ROOM.0 / 2.0 - 90.0)), 0, glass[2].max(px(ROOM.0 / 2.0 + 90.0)), glass[1] + 4] } else { [0; 4] };
        // Behind the edge nothing of the island itself is left, only the pills.
        let mine = if to == Show::Gone && out < 0.01 { [thread(st, full, scale), [0; 4]] } else { [glass, more] };
        let ramp = RAMP * 0.62;
        let mut spots: Vec<[i32; 4]> = i.pills.list.iter().filter(|l| l.out.at > 0.001 && l.area.bottom() > 0.0).flat_map(|l| {
            let mut a = l.area;
            // A neck to the one before belongs to it.
            if l.melt > 1.0 && l.far > 0.0 { a = rect(if l.side > 0.0 { a.x - l.far } else { a.x }, a.y, a.w + l.far, a.h) }
            if shape != 0 { a = rect(a.x, a.y.min(0.0), a.w, a.bottom() - a.y.min(0.0)) }
            let sides = (shape == 2).then(|| rect(a.x - ramp, a.y, a.w + 2.0 * ramp, a.h.min(ramp)));
            [a.inset(-2.0)].into_iter().chain(sides).map(|r| { let r = r.times(scale); [r.x as i32, r.y.max(0.0) as i32, r.right().ceil() as i32, r.bottom().ceil().max(0.0) as i32] })
        }).collect();
        if i.pills.loose && !spots.is_empty() {
            let (l, r, low) = spots.iter().fold((i32::MAX, 0, 0), |a, s| (a.0.min(s[0]), a.1.max(s[2]), a.2.max(s[3])));
            let more = (60.0 * scale) as i32;
            spots.push([(l - more).max(0), 0, r + more, low + (6.0 * scale) as i32]);
        }
        cut(i.window, &mut i.region, &mut i.pills.spots, mine, spots);
        moving
    }

    /// While the pointer may be on it, it looks every now and then whether that is still so. Windows doesn't say when the glass shrinks
    /// away from the pointer, and not always when the pointer leaves.
    fn isle_watch(&mut self) {
        if self.isle.watched { return }
        self.isle.watched = true;
        self.after(WATCH, act(|a| a.isle_look_out()));
    }

    fn isle_look_out(&mut self) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
        self.isle.watched = false;
        if self.isle.pills.near.is_some() && pretended().is_empty() && self.finger.is_none() && self.rests != Some(Who::Isle) {
            let (mut at, a, s) = (Default::default(), self.isle.screen.area, self.isle_scale());
            unsafe { let _ = GetCursorPos(&mut at); }
            let (x, y) = (at.x - (a.left + a.right - (ROOM.0 * s) as i32) / 2, at.y - a.top);
            if !self.isle.pills.spots.iter().any(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]) { self.pill_mouse(Mouse::Leave, 0.0, 0.0); }
        }
        if !self.isle.near && !self.isle.open {
            if self.isle.pills.near.is_some() { self.isle.away = None; return self.isle_watch() }
            // From a pill the way to the island leads over a gap.
            if self.isle.rides && self.isle.away.get_or_insert_with(Instant::now).elapsed() < SOON { return self.isle_watch() }
            if std::mem::take(&mut self.isle.rides) { self.isle.stale = true }
            self.isle.away = None;
            return;
        }
        // Someone may still pull something there. Without a button that is over, whatever was said about it.
        let pressed = if pretended().is_empty() { [VK_LBUTTON, VK_RBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0) } else { self.isle.press.is_some() || self.isle.held };
        if !pressed {
            self.isle.held = false;
            if self.isle.pulls || self.isle.hold.is_some() || self.isle.grab.is_some() { self.isle_lost() }
        }
        let on = if pretended().is_empty() {
            let mut at = Default::default();
            unsafe { let _ = GetCursorPos(&mut at); }
            let a = self.isle.screen.area;
            let (x, y) = (at.x - (a.left + a.right - (ROOM.0 * self.isle_scale()) as i32) / 2, at.y - a.top);
            self.isle.region.iter().any(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3])
        } else { self.isle.touched };
        // A finger leaves no pointer behind.
        let on = on || self.finger.is_some() || self.rests == Some(Who::Isle);
        if on || pressed { self.isle_back() } else {
            let since = *self.isle.away.get_or_insert_with(Instant::now);
            // What was laid on it, or was called there by hand, is left a moment longer.
            if since.elapsed() >= if self.isle.open { self.isle.stays } else { SOON } {
                (self.isle.near, self.isle.away, self.isle.stays, self.isle.turned) = (false, None, LEAVES, None);
                if self.isle.rides { self.isle_watch() }
                return self.isle_open(false);
            }
        }
        self.isle_watch();
    }
}

/// How high everything on the shelf is together.
fn shelf_tall(many: usize) -> f32 { many.div_ceil(ACROSS) as f32 * CARD.1 - BETWEEN + 8.0 }

/// Draws what lies on the shelf, and gives back where. The place without a name carries all files.
fn shelf(ui: &mut Ui, area: Rect, things: &[Thing], thumbs: &HashMap<String, Option<ID2D1Bitmap1>>, held: bool, at: f32, told: Option<u64>) -> Vec<(Rect, Option<u64>)> {
    let mut tiles = Vec::new();
    if things.is_empty() || held {
        let well = area.inset(12.0);
        ui.p.fill(well, 20.0, white(if held { 0.2 } else { 0.08 }));
        if things.is_empty() {
            let line = well.middle().1;
            let words = if held { "Let go" } else { "Copy something or drag it here" };
            let w = ui.p.gpu.measure(words, BODY, 240.0, 1).0;
            let x = well.middle().0 - (w + 32.0) / 2.0;
            ui.p.icon(signs::IMPORT, x, line - 11.0, 22.0, white(0.9));
            ui.p.text(words, x + 32.0, line - BODY.high() / 2.0, w + 4.0, BODY, white(0.9), Side::Left, 1);
            return tiles;
        }
    }
    let line = area.y + 28.0;
    let files = things.iter().filter(|t| matches!(t.what, What::File(_))).count();
    if files > 1 {
        let count = format!("Drag all {files} files");
        let wide = ui.p.gpu.measure(&count, LABEL, 160.0, 1).0;
        let all = rect(area.x + 14.0, line - 15.0, wide + 44.0, 30.0);
        ui.button(all, 15.0, act(|_| {}), |p| {
            p.fill(all, 15.0, white(0.14));
            p.icon(signs::MOVE, all.x + 9.0, line - 9.0, 18.0, white(0.9));
            p.text(&count, all.x + 32.0, line - LABEL.high() / 2.0, wide + 4.0, LABEL, white(1.0), Side::Left, 1);
        });
        tiles.push((all, None));
    } else { ui.p.text("Click to copy, or drag it out", area.x + 18.0, line - SMALL.high() / 2.0, 260.0, SMALL, SOFT, Side::Left, 1); }
    if things.iter().any(|t| !t.pinned) {
        let clear = rect(area.right() - 84.0, line - 15.0, 64.0, 30.0);
        ui.button(clear, 15.0, act(|a| { a.isle.things.retain(|t| t.pinned); a.isle.roll.goal = 0.0; a.isle_keep(); a.isle_look(); a.isle.stale = true }), |p| { p.text("Clear", clear.x, line - LABEL.high() / 2.0, clear.w, LABEL, SOFT, Side::Middle, 1); });
    }
    let view = rect(area.x, area.y + 50.0, area.w, area.h - 50.0);
    let before = ui.zones.len();
    let (hover, press, accent) = (ui.hover, ui.press, ui.accent);
    let mut zones = std::mem::take(&mut ui.zones);
    ui.p.clipped(view, |p| {
        let mut ui = Ui { p, zones: std::mem::take(&mut zones), hover, press, focus: None, accent };
        for (n, thing) in things.iter().enumerate() {
            let card = rect(area.x + 14.0 + (n % ACROSS) as f32 * CARD.0, view.y + 2.0 + (n / ACROSS) as f32 * CARD.1 - at, CARD.0 - BETWEEN, CARD.1 - BETWEEN);
            if card.bottom() < view.y || card.y > view.bottom() { continue }
            face(&mut ui, card, thing, thumbs.get(&thing.key()).and_then(|t| t.as_ref()), told == Some(thing.id));
            tiles.push((within(card, view), Some(thing.id)));
        }
        zones = std::mem::take(&mut ui.zones);
    });
    // What has scrolled out of sight can't be clicked.
    for z in &mut zones[before..] { z.area = within(z.area, view) }
    ui.zones = zones;
    let whole = shelf_tall(things.len());
    if whole > view.h + 1.0 {
        let long = (view.h * view.h / whole).max(30.0);
        ui.p.fill(rect(area.right() - 16.0, view.y + (view.h - 10.0 - long) * (at / (whole - VIEW)).clamp(0.0, 1.0), 3.0, long), 1.5, white(0.24));
    }
    tiles
}

fn within(r: Rect, view: Rect) -> Rect { let (top, low) = (r.y.max(view.y), r.bottom().min(view.bottom())); rect(r.x, top, r.w, (low - top).max(0.0)) }

/// One thing on the shelf. A click copies it, under the pointer it can be pinned and taken off.
fn face(ui: &mut Ui, card: Rect, thing: &Thing, thumb: Option<&ID2D1Bitmap1>, told: bool) {
    const ROUND: f32 = 14.0;
    let words = Style(12.5, 520.0, 0.0, 1.3);
    let (id, mine) = (thing.id, ui.zones.len());
    let opens = match &thing.what { What::File(f) => Some((signs::FOLDER, f.clone())), What::Link(l) => Some((signs::GLOBE, l.clone())), _ => None };
    let buttons = 2 + opens.is_some() as usize;
    let hover = ui.hover.is_some_and(|h| h >= mine && h <= mine + buttons);
    ui.button(card, ROUND, act(move |a| a.isle_copy(id)), |p| {
        p.fill(card, ROUND, white(0.1));
        let name = |p: &mut Painter, text: &str| { p.text(text, card.x + 9.0, card.bottom() - 22.0, card.w - 18.0, words, white(0.94), Side::Middle, 1); };
        match &thing.what {
            What::Text(t) => {
                // Lines as they are, without empty ones at the start.
                let t: String = t.trim().lines().map(str::trim_end).take(6).collect::<Vec<_>>().join("\n").chars().take(220).collect();
                p.text(&t, card.x + 11.0, card.y + 8.0, card.w - 22.0, words, white(0.94), Side::Left, 4);
            }
            What::Link(_) => {
                p.icon(signs::GLOBE, card.x + 10.0, card.y + 9.0, 18.0, white(0.8));
                p.text(&thing.name(), card.x + 11.0, card.y + 31.0, card.w - 22.0, words, white(0.94), Side::Left, 3);
            }
            What::Picture(_) => match thumb { Some(t) => p.photo(t, card.inset(3.0), ROUND - 3.0), None => p.icon(signs::PHOTO, card.middle().0 - 14.0, card.middle().1 - 14.0, 28.0, SOFT) },
            What::File(_) => {
                let (cx, cy) = (card.middle().0, card.y + 33.0);
                match thumb {
                    Some(t) => {
                        let size = unsafe { t.GetSize() };
                        let by = (46.0 / size.height.max(1.0)).min(110.0 / size.width.max(1.0));
                        let (w, h) = (size.width * by, size.height * by);
                        p.image(t, rect(cx - w / 2.0, cy - h / 2.0, w, h));
                    }
                    None => p.icon(signs::FOLDER, cx - 17.0, cy - 17.0, 34.0, SOFT),
                }
                name(p, &thing.name());
            }
        }
        if told {
            p.fill(card, ROUND, rgb(0x000000, 0.62));
            let w = p.gpu.measure("Copied", LABEL, 90.0, 1).0;
            let x = card.middle().0 - (w + 24.0) / 2.0;
            p.icon(signs::CHECK, x, card.middle().1 - 9.0, 18.0, white(1.0));
            p.text("Copied", x + 24.0, card.middle().1 - LABEL.high() / 2.0, w + 4.0, LABEL, white(1.0), Side::Left, 1);
        }
    });
    let spot = |n: usize| rect(card.right() - 28.0 - 26.0 * n as f32, card.y + 4.0, 24.0, 24.0);
    let mut small = |n: usize, sign: &'static str, seen: bool, go: crate::ui::Act| {
        let r = spot(n);
        ui.button(r, 12.0, go, |p| if seen { p.disc(r.middle().0, r.middle().1, 12.0, rgb(0x000000, 0.62)); p.icon(sign, r.x + 5.0, r.y + 5.0, 14.0, white(1.0)) });
    };
    let bare = hover && !told;
    small(0, signs::CLOSE, bare, act(move |a| a.isle_take_off(id)));
    small(1, signs::PIN, bare || thing.pinned && !told, act(move |a| a.isle_pin(id)));
    if let Some((sign, path)) = opens { small(2, sign, bare, act(move |_| crate::index::open(&path))) }
}

/// What is left of a hidden island at the edge, so that it can be called and things can be dragged there.
fn thread(st: &crate::store::State, full: bool, scale: f32) -> [i32; 4] {
    if !st.isle.on || !(st.isle.shy || st.isle.shelf) || full { return [0; 4] }
    let (half, m) = ((90.0 * scale) as i32, (ROOM.0 * scale / 2.0) as i32);
    [m - half, 0, m + half, if st.isle.shy { 2 } else { 1 }]
}

/// Takes the pointer only in these places.
fn cut(window: HWND, now: &mut [[i32; 4]; 2], spots: &mut Vec<[i32; 4]>, to: [[i32; 4]; 2], new: Vec<[i32; 4]>) {
    if *now == to && *spots == new { return }
    (*now, *spots) = (to, new);
    unsafe {
        let a = CreateRectRgn(0, 0, 0, 0);
        for r in to.iter().chain(spots.iter()) {
            let b = CreateRectRgn(r[0], r[1], r[2], r[3]);
            CombineRgn(a, a, b, RGN_OR);
            let _ = DeleteObject(b);
        }
        SetWindowRgn(window, a, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_goes_where_it_is_held() {
        let parts = [Part::Clock, Part::Weather, Part::Battery];
        let middle = |p: Part| match p { Part::Clock => 20.0, Part::Weather => 80.0, _ => 140.0 };
        assert_eq!(order(&parts, Part::Clock, 100.0, middle), [Part::Weather, Part::Clock, Part::Battery]);
        assert_eq!(order(&parts, Part::Battery, 0.0, middle), [Part::Battery, Part::Clock, Part::Weather]);
        assert_eq!(order(&parts, Part::Weather, 80.0, middle), parts);
    }
}
