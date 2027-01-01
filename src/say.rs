//! Names for everything that is drawn, so that screen readers and programs that work the screen can read Yugen and press things
//! in it. What is drawn says what it is on the way, each window puts that together once it is painted, and UI Automation reads
//! it from there. As long as nobody asks, nothing of this runs.

// The names of UI Automation are written like this.
#![allow(non_upper_case_globals)]

use crate::geo::{rect, Rect};
use crate::ui::{act, Zone};
use crate::{note, send, signs, App, Event, Mail, Mouse, Who};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::{atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}, Mutex};
use std::time::{Duration, Instant};
use windows::core::{implement, Interface, Result, BSTR, IUnknown, VARIANT};
use windows::Win32::Foundation::{BOOL, E_FAIL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::VT_I4;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind { Text, Button, Switch, Choice, Slider, Edit }

/// What something says about itself while it is drawn.
pub enum What {
    Text(String),
    Sign(&'static str),
    /// More than can be seen from words and signs. What is missing is found out from those.
    Is { kind: Kind, name: Option<String>, value: Option<String>, on: Option<bool>, level: Option<f32> },
}

struct Heard { area: Rect, seen: bool, what: What }

/// Something that can be read or pressed. Its place is in pixels of the screen.
#[derive(Clone, Debug)]
pub struct Node {
    pub id: i32,
    pub kind: Kind,
    pub name: String,
    pub value: String,
    pub on: Option<bool>,
    /// Where a slider is, from 0 to 1.
    pub level: Option<f32>,
    pub area: Rect,
    /// Not scrolled out of sight.
    pub seen: bool,
    pub zone: Option<usize>,
}

/// What another program wants.
#[derive(Debug)]
pub enum Asked {
    /// Somebody wants to read, so everything is drawn once more.
    Names,
    Press(Who, i32),
    Slide(Who, i32, f32),
    Write(Who, i32, String),
}

static ON: AtomicBool = AtomicBool::new(false);
/// Everything was drawn since.
static READY: AtomicBool = AtomicBool::new(false);
/// When somebody asked last, in milliseconds since the start.
static LAST: AtomicU64 = AtomicU64::new(0);
static ALL: Mutex<BTreeMap<(u8, u32), Vec<Node>>> = Mutex::new(BTreeMap::new());
static HOMES: Mutex<BTreeMap<u8, isize>> = Mutex::new(BTreeMap::new());
thread_local!(static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) });

/// For so long after the last question it goes on.
const STAYS: u64 = 120_000;

fn time() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Whether somebody reads along.
pub fn on() -> bool { ON.load(Relaxed) }
/// A new picture is drawn. What was said for the last one is not needed any more.
pub fn begin() { if on() { HEARD.with_borrow_mut(|h| h.clear()) } }
pub fn hear(area: Rect, seen: bool, what: What) { HEARD.with_borrow_mut(|h| if h.len() < 4000 { h.push(Heard { area, seen, what }) }) }
pub fn home(who: Who, window: HWND) { HOMES.lock().unwrap().insert(who as u8, window.0 as isize); }
fn window_of(who: Who) -> HWND { HWND(HOMES.lock().unwrap().get(&(who as u8)).copied().unwrap_or(0) as *mut _) }

/// Somebody asks. The first time it takes a moment until everything was drawn with its names.
fn wake() {
    LAST.store(time(), Relaxed);
    if !ON.swap(true, Relaxed) { READY.store(false, Relaxed); send(Mail::Asked(Asked::Names)) }
}

/// Waits for the names. Never on the thread that draws them.
fn wait() {
    wake();
    let me = unsafe { GetCurrentThreadId() };
    if unsafe { GetWindowThreadProcessId(window_of(Who::Desk), None) } == me { return }
    let from = Instant::now();
    while !READY.load(Relaxed) && from.elapsed() < Duration::from_millis(900) { std::thread::sleep(Duration::from_millis(10)) }
}

/// Once in a while: nobody asked for long, so it stops.
pub fn rest() {
    if on() && time().saturating_sub(LAST.load(Relaxed)) > STAYS {
        ON.store(false, Relaxed);
        READY.store(false, Relaxed);
        ALL.lock().unwrap().clear();
        HEARD.with_borrow_mut(|h| *h = Vec::new());
    }
}

/// What a sign without words means. Nothing where the words beside it say more.
fn word(sign: &str) -> &'static str {
    use signs::*;
    const ALL: [(&str, &str); 52] = [
        (SEARCH, "Search"), (CLOSE, "Close"), (PLUS, "Add"), (MINUS, "Less"), (REMOVE, "Remove"), (SETTINGS, "Settings"), (QUIT, "Power"), (PLAY, "Play"), (PAUSE, "Pause"), (NEXT, "Next song"), (LAST, "Previous song"),
        (LEFT, "Back"), (RIGHT, "Forward"), (PAGE_NEXT, "Next page"), (PAGE_LAST, "Previous page"), (SOUND, "Sound"), (QUIET, "Sound"), (MUTE, "Sound off"), (SUN, "Brightness"), (EDIT, "Rename"), (AGAIN, "Again"),
        (TIMER, "Timer"), (CLOCK, "Clock"), (WEATHER, "Weather"), (PLACE, "Place"), (PIN, "Pin"), (BELL, "Notifications"), (UP, "Hidden icons"), (WIFI, "Network"), (CABLE, "Network"), (BATTERY, "Battery"),
        (CALENDAR, "Calendar"), (NOTE, "What is new"), (MUSIC, "Music"), (LYRICS, "Lyrics"), (WAVE, "Sound wave"), (MIC, "Microphone on"), (MIC_OFF, "Microphone off"), (CAMERA, "Camera"), (FOLDER, "Show in folder"),
        (DRAWER, "Start"), (DESKTOP, "Show desktop"), (VIEWS, "All windows"), (SNIP, "Screenshot"), (GAUGE, "Task manager"), (MOVE, "Move"), (DROP, "Water"), (LOCK, "Lock"), (MOON, "Sleep"), (GLOBE, "Web"), (WIDGET, "App"), (STAR, "New version"),
    ];
    ALL.iter().find(|s| s.0 == sign).map_or("", |s| s.1)
}

/// What can be clicked in a picture, in dp, and what is known about it besides.
/// Where its name is known, what is written on it follows that name, unless the name says all.
pub struct Spot { pub area: Rect, pub zone: Option<usize>, pub is: Option<(Kind, String, bool)> }
impl Spot {
    pub fn of(zones: &[Zone]) -> Vec<Spot> { zones.iter().enumerate().map(|(i, z)| Spot { area: z.area, zone: Some(i), is: None }).collect() }
}

/// Puts together what was just drawn: a picture of a window, where that lies on the screen, its scale and what can be clicked.
pub fn tell(who: Who, part: u32, at: (f32, f32), scale: f32, spots: impl FnOnce() -> Vec<Spot>) {
    if !on() { return }
    let heard = HEARD.with_borrow_mut(std::mem::take);
    let nodes = together(heard, &spots(), at, scale, who as u8 as u32 * 1000 + part);
    ALL.lock().unwrap().insert((who as u8, part), nodes);
}

/// The same for what was not put together from a single picture.
pub fn put(who: Who, part: u32, nodes: Vec<(Kind, String, Rect)>) {
    if !on() { return }
    let heard = nodes.iter().map(|(kind, name, r)| Heard { area: *r, seen: true, what: What::Is { kind: *kind, name: Some(name.clone()), value: None, on: None, level: None } }).collect();
    let spots: Vec<Spot> = nodes.iter().map(|(.., r)| Spot { area: *r, zone: None, is: None }).collect();
    ALL.lock().unwrap().insert((who as u8, part), together(heard, &spots, (0.0, 0.0), 1.0, who as u8 as u32 * 1000 + part));
}

/// Only these parts of a window are still there.
pub fn keep(who: Who, parts: impl Fn(u32) -> bool) { if on() { ALL.lock().unwrap().retain(|k, _| k.0 != who as u8 || parts(k.1)) } }

fn together(heard: Vec<Heard>, spots: &[Spot], at: (f32, f32), scale: f32, seed: u32) -> Vec<Node> {
    let areas: Vec<Rect> = spots.iter().map(|s| s.area.times(scale)).collect();
    let mut mine: Vec<Vec<usize>> = spots.iter().map(|_| Vec::new()).collect();
    let mut free = Vec::new();
    for (i, h) in heard.iter().enumerate() {
        let (x, y) = h.area.middle();
        // The last one lies on top, as for a click.
        match areas.iter().rposition(|a| a.has(x, y)) { Some(z) => mine[z].push(i), None => free.push(i) }
    }
    let mut all: Vec<(usize, Node)> = Vec::new();
    let text = |h: &Heard| match &h.what { What::Text(t) if !t.trim().is_empty() => Some(t.trim().to_string()), _ => None };
    for (z, spot) in spots.iter().enumerate() {
        let said: Vec<&Heard> = mine[z].iter().map(|i| &heard[*i]).collect();
        let is = said.iter().rev().find_map(|h| match &h.what { What::Is { kind, name, value, on, level } => Some((*kind, name.clone(), value.clone(), *on, *level)), _ => None });
        let (kind, name, value, on, level) = is.unwrap_or((Kind::Button, None, None, None, None));
        let mut words: Vec<String> = said.iter().filter_map(|h| text(h)).collect();
        // The same words drawn twice, one over the other, are said once.
        words.dedup();
        let (kind, name) = match &spot.is { Some((k, n, whole)) => (*k, Some(if *whole || words.is_empty() { n.clone() } else { format!("{n}: {}", words.join(", ")) })), None => (kind, name) };
        let sign = || said.iter().filter_map(|h| match h.what { What::Sign(s) => Some(word(s)).filter(|w| !w.is_empty()), _ => None }).next_back().map(String::from);
        // A circle or a switch without words belongs to what is written beside it.
        let beside = || {
            let a = areas[z];
            heard.iter().filter(|h| a.y <= h.area.middle().1 && h.area.middle().1 < a.bottom()).filter_map(|h| Some((((h.area.x - a.right()).max(a.x - h.area.right())).abs(), text(h)?))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1)
        };
        let name = name.filter(|n| !n.is_empty()).or_else(|| (!words.is_empty()).then(|| words.join(", "))).or_else(sign).or_else(beside).unwrap_or_default();
        if name.is_empty() && mine[z].is_empty() && spot.zone.is_none() { continue }
        let first = mine[z].first().copied().unwrap_or_else(|| heard.iter().position(|h| h.area.y > areas[z].y).unwrap_or(heard.len()));
        let seen = if said.is_empty() { true } else { said.iter().any(|h| h.seen) };
        all.push((first, Node { id: 0, kind, name: if name.is_empty() { "Unnamed".into() } else { name }, value: value.unwrap_or_default(), on, level, area: areas[z].moved(at.0, at.1), seen, zone: spot.zone }));
    }
    for i in free {
        let h = &heard[i];
        let (kind, name, value, on, level) = match &h.what {
            What::Is { kind, name: Some(name), value, on, level } => (*kind, name.clone(), value.clone().unwrap_or_default(), *on, *level),
            _ => match text(h) { Some(t) => (Kind::Text, t, String::new(), None, None), None => continue },
        };
        all.push((i, Node { id: 0, kind, name, value, on, level, area: h.area.moved(at.0, at.1), seen: h.seen, zone: None }));
    }
    all.sort_by_key(|n| n.0);
    let mut nodes: Vec<Node> = Vec::with_capacity(all.len());
    for (_, mut n) in all {
        if n.kind == Kind::Text && nodes.last().is_some_and(|l| l.kind == Kind::Text && l.name == n.name) { continue }
        let nth = nodes.iter().filter(|o| o.kind == n.kind && o.name == n.name).count();
        let mut h = std::hash::DefaultHasher::new();
        (seed, n.kind, &n.name, nth).hash(&mut h);
        n.id = (h.finish() & 0x7FFF_FFFF) as i32;
        nodes.push(n);
    }
    nodes
}

/// What can be read in a window now, in the order it was drawn.
fn nodes(who: Who) -> Vec<Node> {
    if !unsafe { IsWindowVisible(window_of(who)) }.as_bool() { return Vec::new() }
    ALL.lock().unwrap().iter().filter(|(k, _)| k.0 == who as u8).flat_map(|(_, n)| n.iter().cloned()).collect()
}

fn node(who: Who, id: i32) -> Option<Node> { nodes(who).into_iter().find(|n| n.id == id) }

pub fn called(who: Who) -> &'static str {
    match who {
        Who::Desk => "Yugen desktop", Who::Panel => "Yugen panel", Who::Find => "Yugen search", Who::Bar => "Yugen bar", Who::Bar2 => "Yugen bar 2", Who::Bar3 => "Yugen bar 3", Who::Bar4 => "Yugen bar 4",
        Who::Peek => "Yugen window previews", Who::Start => "Yugen Start menu", Who::Isle => "Yugen island", Who::Switch => "Yugen window switcher", Who::Over => "Yugen overview", _ => "Yugen",
    }
}

const READ: [Who; 12] = [Who::Bar, Who::Bar2, Who::Bar3, Who::Bar4, Who::Isle, Who::Desk, Who::Start, Who::Find, Who::Panel, Who::Peek, Who::Switch, Who::Over];

/// Everything that is there, as lines to read: a window, then what is in it with its place on the screen.
pub fn written() -> String {
    wait();
    let mut all = String::new();
    for who in READ {
        let list: Vec<Node> = nodes(who).into_iter().filter(|n| n.seen).collect();
        if list.is_empty() { continue }
        all += &format!("{}\n", called(who));
        for n in list {
            let (x, y) = n.area.middle();
            let state = match (n.on, n.level) { (Some(on), _) => if on { " (on)" } else { " (off)" }.into(), (_, Some(l)) => format!(" ({:.0}%)", l * 100.0), _ => String::new() };
            let value = if n.value.is_empty() { String::new() } else { format!(": {}", n.value.replace('\n', " ")) };
            all += &format!("  {} \"{}\"{value}{state} at {x:.0},{y:.0}\n", format!("{:?}", n.kind).to_lowercase(), n.name.replace('\n', " "));
        }
    }
    all
}

impl App {
    pub fn asked(&mut self, what: Asked) {
        match what {
            Asked::Names => {
                self.all_stale();
                (self.switch.stale, self.over.stale) = (true, true);
                self.after(60, act(|_| READY.store(true, Relaxed)));
            }
            Asked::Press(who, id) => {
                self.calm_for();
                let Some(n) = node(who, id) else { return };
                // In the panel it is what the keys do, which also reaches what is scrolled away.
                if who == Who::Panel { if let Some(go) = n.zone.and_then(|z| self.panel.zones.get(z)).map(|z| z.act.clone()) { go(self); self.panel.stale = true; return } }
                let Some((x, y)) = free_place(who, &n) else { return };
                note(Event::Mouse(who, Mouse::Move, x, y));
                note(Event::Mouse(who, Mouse::Down, x, y));
                self.after(70, act(move |_| note(Event::Mouse(who, Mouse::Up, x, y))));
                self.after(500, act(move |_| note(Event::Mouse(who, Mouse::Leave, -1.0, -1.0))));
            }
            Asked::Slide(who, id, to) => {
                self.calm_for();
                let Some(n) = node(who, id) else { return };
                if who != Who::Panel { return }
                let Some(set) = n.zone.and_then(|z| self.panel.slides.iter().find(|s| s.0 == z)).map(|s| s.3.clone()) else { return };
                set(self, to.clamp(0.0, 1.0));
                self.song_set();
                self.panel.stale = true;
            }
            Asked::Write(who, id, text) => {
                self.calm_for();
                let Some(n) = node(who, id) else { return };
                let field = match who {
                    Who::Find => &mut self.find.field,
                    Who::Start => &mut self.start.field,
                    Who::Over => &mut self.over.field,
                    Who::Panel => {
                        let Some(slot) = n.zone.and_then(|z| self.panel.slots.iter().find(|s| s.0 == z)).map(|s| s.1) else { return };
                        (self.panel.slot, self.panel.focus) = (Some(slot), None);
                        &mut self.panel.fields[slot]
                    }
                    _ => return,
                };
                // As if everything was selected first, so what is typed takes its place.
                (field.mark, field.at) = (0, field.text.len());
                if text.is_empty() { note(Event::Key(who, windows::Win32::UI::Input::KeyboardAndMouse::VK_BACK)) }
                for c in text.chars().filter(|c| !c.is_control()) { note(Event::Char(who, c)) }
            }
        }
    }
}

/// A point of something where nothing else lies above it, in pixels of its window.
fn free_place(who: Who, n: &Node) -> Option<(f32, f32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(window_of(who), &mut r).ok()?; }
    let all = ALL.lock().unwrap();
    let others: Vec<Rect> = all.iter().filter(|(k, _)| k.0 == who as u8).flat_map(|(_, l)| l).filter(|o| o.id != n.id && o.kind != Kind::Text && o.area.w * o.area.h < n.area.w * n.area.h).map(|o| o.area).collect();
    let at = |a: f32| (n.area.x + n.area.w * a, n.area.middle().1);
    let (x, y) = [0.5, 0.3, 0.7, 0.15, 0.85].map(at).into_iter().find(|(x, y)| !others.iter().any(|o| o.has(*x, *y))).unwrap_or(at(0.5));
    Some((x - r.left as f32, y - r.top as f32))
}

/// Answers Windows when a program asks what is in one of our windows.
pub fn answer(who: Who, window: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if lp.0 as i32 != UiaRootObjectId || !READ.contains(&who) { return None }
    wake();
    let root: IRawElementProviderSimple = Root { who, window: window.0 as isize }.into();
    Some(unsafe { UiaReturnRawElementProvider(window, wp, lp, &root) })
}

/// What is gone says so.
fn gone<T>() -> Result<T> { Err(windows::core::Error::from(windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))) }
/// Windows takes nothing for an answer where something is not there.
fn none<T>() -> Result<T> { Err(windows::core::Error::empty()) }

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root { who: Who, window: isize }

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, IToggleProvider, IRangeValueProvider, IValueProvider)]
struct Leaf { who: Who, window: isize, id: i32 }

impl Root {
    fn leaf(&self, id: i32) -> IRawElementProviderFragment { Leaf { who: self.who, window: self.window, id }.into() }
}

fn place(r: Rect) -> UiaRect { UiaRect { left: r.x as f64, top: r.y as f64, width: r.w as f64, height: r.h as f64 } }

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> { Ok(ProviderOptions_ServerSideProvider) }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> { none() }
    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match what {
            UIA_NamePropertyId => VARIANT::from(BSTR::from(called(self.who))),
            UIA_AutomationIdPropertyId => VARIANT::from(BSTR::from(format!("{:?}", self.who))),
            UIA_ControlTypePropertyId => VARIANT::from(UIA_PaneControlTypeId.0),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => VARIANT::from(true),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> { unsafe { UiaHostProviderFromHwnd(HWND(self.window as *mut _)) } }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, way: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if way != NavigateDirection_FirstChild && way != NavigateDirection_LastChild { return none() }
        wait();
        let all = nodes(self.who);
        let to = if way == NavigateDirection_FirstChild { all.first() } else { all.last() };
        match to { Some(n) => Ok(self.leaf(n.id)), None => none() }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(HWND(self.window as *mut _), &mut r)?; }
        Ok(place(rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)))
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn SetFocus(&self) -> Result<()> { Ok(()) }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> { Ok(Root { who: self.who, window: self.window }.into()) }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        wait();
        let found = nodes(self.who).into_iter().filter(|n| n.seen && n.area.has(x as f32, y as f32)).min_by(|a, b| (a.area.w * a.area.h).total_cmp(&(b.area.w * b.area.h)));
        match found { Some(n) => Ok(self.leaf(n.id)), None => none() }
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> { none() }
}

impl Leaf {
    fn node(&self) -> Result<Node> { wake(); node(self.who, self.id).map_or_else(gone, Ok) }
    fn ask(&self, what: Asked) -> Result<()> { self.node()?; send(Mail::Asked(what)); Ok(()) }
}

impl IRawElementProviderSimple_Impl for Leaf_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> { Ok(ProviderOptions_ServerSideProvider) }
    fn GetPatternProvider(&self, what: UIA_PATTERN_ID) -> Result<IUnknown> {
        let n = self.node()?;
        let has = match what {
            UIA_InvokePatternId => matches!(n.kind, Kind::Button | Kind::Switch | Kind::Choice),
            UIA_TogglePatternId => n.on.is_some(),
            UIA_RangeValuePatternId => n.level.is_some(),
            UIA_ValuePatternId => n.kind == Kind::Edit || n.level.is_some() && !n.value.is_empty(),
            _ => false,
        };
        if has { IRawElementProviderSimple::from(Leaf { who: self.who, window: self.window, id: self.id }).cast() } else { none() }
    }
    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let n = self.node()?;
        Ok(match what {
            UIA_NamePropertyId => VARIANT::from(BSTR::from(n.name)),
            UIA_ControlTypePropertyId => VARIANT::from(match n.kind { Kind::Text => UIA_TextControlTypeId, Kind::Button => UIA_ButtonControlTypeId, Kind::Switch => UIA_CheckBoxControlTypeId, Kind::Choice => UIA_RadioButtonControlTypeId, Kind::Slider => UIA_SliderControlTypeId, Kind::Edit => UIA_EditControlTypeId }.0),
            UIA_IsOffscreenPropertyId => VARIANT::from(!n.seen),
            UIA_IsEnabledPropertyId | UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => VARIANT::from(true),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> { none() }
}

impl IRawElementProviderFragment_Impl for Leaf_Impl {
    fn Navigate(&self, way: NavigateDirection) -> Result<IRawElementProviderFragment> {
        wake();
        if way == NavigateDirection_Parent { return Ok(Root { who: self.who, window: self.window }.into()) }
        let all = nodes(self.who);
        let Some(at) = all.iter().position(|n| n.id == self.id) else { return none() };
        let to = match way { NavigateDirection_NextSibling => all.get(at + 1), NavigateDirection_PreviousSibling => at.checked_sub(1).and_then(|i| all.get(i)), _ => None };
        match to { Some(n) => Ok(Leaf { who: self.who, window: self.window, id: n.id }.into()), None => none() }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        unsafe {
            let list = SafeArrayCreateVector(VT_I4, 0, 2);
            if list.is_null() { return Err(E_FAIL.into()) }
            for (i, v) in [UiaAppendRuntimeId as i32, self.id].iter().enumerate() { SafeArrayPutElement(list, &(i as i32), v as *const i32 as *const _)? }
            Ok(list)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> { Ok(place(self.node()?.area)) }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn SetFocus(&self) -> Result<()> { Ok(()) }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> { Ok(Root { who: self.who, window: self.window }.into()) }
}

impl IInvokeProvider_Impl for Leaf_Impl { fn Invoke(&self) -> Result<()> { self.ask(Asked::Press(self.who, self.id)) } }
impl IToggleProvider_Impl for Leaf_Impl {
    fn Toggle(&self) -> Result<()> { self.ask(Asked::Press(self.who, self.id)) }
    fn ToggleState(&self) -> Result<ToggleState> { Ok(if self.node()?.on == Some(true) { ToggleState_On } else { ToggleState_Off }) }
}
impl IRangeValueProvider_Impl for Leaf_Impl {
    fn SetValue(&self, to: f64) -> Result<()> { self.ask(Asked::Slide(self.who, self.id, to as f32 / 100.0)) }
    fn Value(&self) -> Result<f64> { Ok((self.node()?.level.unwrap_or(0.0) * 100.0) as f64) }
    fn IsReadOnly(&self) -> Result<BOOL> { Ok((self.who != Who::Panel).into()) }
    fn Maximum(&self) -> Result<f64> { Ok(100.0) }
    fn Minimum(&self) -> Result<f64> { Ok(0.0) }
    fn LargeChange(&self) -> Result<f64> { Ok(10.0) }
    fn SmallChange(&self) -> Result<f64> { Ok(1.0) }
}
impl IValueProvider_Impl for Leaf_Impl {
    fn SetValue(&self, to: &windows::core::PCWSTR) -> Result<()> { let text = unsafe { to.to_string() }.unwrap_or_default(); self.ask(Asked::Write(self.who, self.id, text)) }
    fn Value(&self) -> Result<BSTR> { Ok(BSTR::from(self.node()?.value)) }
    fn IsReadOnly(&self) -> Result<BOOL> { Ok((self.node()?.kind != Kind::Edit).into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(x: f32, y: f32, t: &str) -> Heard { Heard { area: rect(x, y, 40.0, 10.0), seen: true, what: What::Text(t.into()) } }
    fn spot(x: f32, y: f32, w: f32, h: f32, zone: usize) -> Spot { Spot { area: rect(x, y, w, h), zone: Some(zone), is: None } }

    #[test]
    fn words_belong_to_what_lies_on_top() {
        let heard = vec![text(0.0, 0.0, "Title"), text(10.0, 40.0, "Save"), text(10.0, 52.0, "as a file"), Heard { area: rect(110.0, 45.0, 10.0, 10.0), seen: true, what: What::Sign(signs::CLOSE) }];
        let all = together(heard, &[spot(0.0, 30.0, 130.0, 40.0, 0), spot(100.0, 40.0, 30.0, 20.0, 1)], (1000.0, 0.0), 1.0, 1);
        let names: Vec<_> = all.iter().map(|n| (n.kind, n.name.as_str())).collect();
        assert_eq!(names, [(Kind::Text, "Title"), (Kind::Button, "Save, as a file"), (Kind::Button, "Close")]);
        assert_eq!(all[2].area.x, 1100.0);
    }

    #[test]
    fn a_switch_is_called_like_the_line_it_is_in_and_a_circle_like_the_words_beside_it() {
        let is = Heard { area: rect(200.0, 5.0, 40.0, 20.0), seen: true, what: What::Is { kind: Kind::Switch, name: None, value: None, on: Some(true), level: None } };
        let all = together(vec![text(5.0, 10.0, "Game mode"), is, text(40.0, 60.0, "Water the plants")], &[spot(0.0, 0.0, 250.0, 30.0, 0), spot(5.0, 50.0, 30.0, 30.0, 1)], (0.0, 0.0), 1.0, 1);
        assert_eq!((all[0].kind, all[0].name.as_str(), all[0].on), (Kind::Switch, "Game mode", Some(true)));
        assert!(all.iter().any(|n| n.kind == Kind::Button && n.name == "Water the plants"));
    }

    #[test]
    fn the_same_names_get_numbers_of_their_own_that_stay() {
        let make = || together(vec![text(0.0, 0.0, "Close"), text(0.0, 30.0, "Close")], &[spot(0.0, 0.0, 50.0, 20.0, 0), spot(0.0, 30.0, 50.0, 20.0, 1)], (0.0, 0.0), 1.0, 7);
        let (a, b) = (make(), make());
        assert_ne!(a[0].id, a[1].id);
        assert_eq!((a[0].id, a[1].id), (b[0].id, b[1].id));
    }
}
