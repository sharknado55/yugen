//! The panel in front of everything: menus, settings, the choices of a widget and the page of a task.

use crate::drop::{Drop, Stage};
use crate::field::Field;
use crate::find::Hit;
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::land::{self, Do};
use crate::desk::Load;
use crate::lyrics::Stand;
use crate::wheel::{self, Reel, Wheel};
use crate::motion::*;
use crate::say::{Kind as Says, Spot, What};
use crate::signs;
use crate::slider::{self, Glider, Track};
use crate::start::Chosen;
use crate::behind::seen;
use crate::store::{whole_day, Edge, Glass, Icons, Kind, Layout, Look, Part, Place, Task, Widget, ENGINES};
use crate::ui::{act, hit, Act, Ui, Zone};
use crate::status::{self, Ask, Net};
use crate::{aside, day, hidden, send, index, mixer, more, sets, tasks, weather, App, Mail, Mouse, Who};
use std::{collections::HashMap, rc::Rc, time::{Duration, Instant}};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectComposition::IDCompositionTarget;
use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegGetValueW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    /// What a click with the right button opens, on a widget or on the icon beside the clock.
    Menu(Option<u32>),
    /// The same on an empty place of the desktop, and how the icons lie there.
    Land,
    Icons,
    Add,
    /// Shown once, step by step, because everything else lies behind the open windows.
    Hello(u8),
    Settings,
    Widget(u32),
    /// A task by its place in the list, or a new one.
    Task(Option<usize>),
    /// The weather's place, for a widget or, with 0, for the bar.
    City(u32),
    /// The address of the calendar whose appointments are shown.
    Agenda,
    /// What is written in a note.
    Note(u32),
    /// The steps of a routine.
    Routine(u32),
    /// The apps of a widget.
    Apps(u32),
    /// The glass, the colours and the corners of one widget.
    Dress(u32),
    /// What to do with all widgets.
    Widgets,
    /// How everything looks.
    Look,
    Font,
    Walls,
    /// How the bar looks and behaves.
    Bar,
    /// While the parts of the bar can be moved.
    Parts,
    /// How the Start menu looks.
    Tiles,
    /// What the dynamic island shows, and how.
    Isle,
    /// How windows share the screen.
    Windows,
    Setups,
    /// A name for the setup that is saved.
    Keep,
    /// A name for the scene that is saved.
    Scene,
    /// The ways to switch off, above the bar.
    Power,
    /// Sound, brightness, network and battery, above the bar.
    Quick,
    /// How loud each program is, and through what they play.
    Mixer,
    /// What is playing, above the bar.
    Music,
    /// The app in the bar that was clicked with the right button.
    App,
    /// Something the search found.
    Hit,
    /// An app or a folder in the Start menu.
    Start,
    /// A place for the icons that Explorer hides.
    Hidden,
}

/// The steps of the welcome, and the one that asks for a city.
/// Half of the player, from where it is opened to its middle.
pub const PLAYER: f32 = 196.0;
const STEPS: u8 = 8;
const CITY: u8 = 6;

enum Item {
    Title(String),
    /// A title with the way back to another page.
    Back(String, Page),
    /// Things that belong together lie on a pane of their own, up to the next of these.
    Group(&'static str, &'static str),
    /// The last of them ends here.
    End,
    Note(String),
    Say(String),
    Row { sign: &'static str, name: String, more: String, go: Act },
    Switch { name: &'static str, on: bool, go: Act },
    Choice { name: &'static str, names: Vec<&'static str>, chosen: usize, go: Vec<Act> },
    /// A choice between things that are easier to recognize than to read about.
    Looks { name: &'static str, kind: Kinds, names: Vec<&'static str>, chosen: usize, go: Vec<Act> },
    Player,
    /// Two small desktops: on one the windows are placed by hand, on the other by themselves.
    Ways,
    /// The layouts there are for the second one.
    Layouts,
    /// The ways in which one wallpaper becomes another one.
    Inks,
    /// What lies between two of these unfolds and folds up again.
    Fold,
    /// A thin line between the parts of a menu.
    Line,
    /// Room for something that is not drawn here.
    Space(f32),
    /// What it means can be clicked, and an arrow may lead further.
    Slider { sign: &'static str, value: f32, text: String, set: Slide, tap: Option<Act>, more: Option<Act> },
    /// A program that plays something: its icon, its name and how loud it is.
    Voice { exe: String, name: String, value: f32, muted: bool, set: Slide, tap: Act },
    /// The most important thing of a page, with a line on what it does.
    Big { sign: &'static str, name: &'static str, more: &'static str, go: Act },
    /// Something good to know.
    Tip { sign: &'static str, name: String, more: &'static str, done: bool },
    /// Which step of how many this is.
    Dots(usize, usize),
    /// A few words with a link at their end.
    Link { text: &'static str, name: &'static str, go: Act },
    /// A slider with a name and what is chosen in words.
    Range { name: &'static str, value: f32, text: String, hue: bool, set: Slide },
    /// Colours to choose from. Nothing stands for none of its own.
    Swatches { name: &'static str, none: Option<Color>, chosen: Option<u32>, set: Rc<dyn Fn(&mut App, Option<u32>)> },
    /// Icons with their names, in three columns.
    Tiles(Vec<(&'static str, &'static str, Act)>),
    /// Many short names, in four columns.
    Chips { name: &'static str, names: Vec<&'static str>, chosen: usize, go: Vec<Act> },
    /// Small pictures with their names, by their key in the pictures of [sets].
    Pictures(Vec<(String, String, Act)>),
    /// One large picture with a way to the ones beside it.
    Show { key: String, name: String, more: String, last: Act, next: Act },
    /// A font, written in itself.
    /// [gone] takes away one that somebody added.
    Face { font: String, name: String, chosen: bool, go: Act, gone: Option<Act> },
    /// Room for several lines of text.
    Area { slot: usize, hint: &'static str },
    Step { name: &'static str, value: String, less: Act, more: Act },
    /// Wheels beside each other.
    Reels(Vec<Reel>, wheel::Set),
    Field { slot: usize, hint: &'static str },
    Buttons(Vec<(&'static str, bool, Act)>),
}

/// What small pictures show.
#[derive(Clone, Copy, PartialEq)]
enum Kinds { Glass, Icons, Cell, Skin, Shape }

/// The pages in the list at the side of the settings.
pub const SHELF: [(Page, &str, &str); 9] = [
    (Page::Settings, signs::SETTINGS, "General"), (Page::Look, signs::PALETTE, "Look"), (Page::Walls, signs::WALLPAPER, "Wallpaper"), (Page::Setups, signs::SETUP, "Setups"),
    (Page::Widgets, signs::WIDGET, "Widgets"), (Page::Bar, signs::TUNE, "Bar"), (Page::Tiles, signs::DRAWER, "Start menu"), (Page::Isle, signs::ISLAND, "Dynamic island"), (Page::Windows, signs::LAYOUT, "Windows"),
];

/// Other words for what can be set.
const ALSO: [(&str, &str); 23] = [
    ("taskbar", "bar"), ("film", "video"), ("live", "video"), ("theme", "glass"), ("style", "glass"), ("transparent", "glass"), ("animation", "speed"), ("dark", "darkness"),
    ("shortcut", "keys"), ("hotkey", "keys"), ("autostart", "start with windows"), ("startup", "start with windows"), ("background", "wallpaper"), ("bug", "problem"),
    ("tiling", "layout"), ("tiled", "layout"), ("hyprland", "layout"), ("corners", "rounded"), ("border", "light around"), ("task view", "overview"), ("workspace", "scene"),
    ("transition", "flow in"), ("ink", "flow in"),
];

/// Whether a page belongs to the settings, which keep their size from page to page.
fn large(page: Page) -> bool { page == Page::Font || SHELF.iter().any(|s| s.0 == page) }

/// Stands at the end of a row that leads further.
const ON: &str = ">";

/// So many seconds pass until a new page has all come.
const COMES: f32 = 1.05;

/// The height of what stays on top of them.
const HEAD: f32 = 68.0;

/// Sets something to a part from 0 to 1.
type Slide = Rc<dyn Fn(&mut App, f32)>;

fn set(f: impl Fn(&mut App, f32) + 'static) -> Slide { Rc::new(f) }

/// What an accent or a tint can be.
const COLOURS: [u32; 11] = [crate::store::PURPLE, 0x7C83FF, 0x7CC4FF, 0x0A9BFF, 0xFF7AB6, 0xFF6257, 0xFF9F43, 0xFFD166, 0x5FE08A, 0x2EC4B6, 0xFFFFFF];

/// The colour at a place around the wheel, from 0 to 1.
fn hue(at: f32) -> u32 {
    let part = |shift: f32| { let k = (at * 6.0 + shift).rem_euclid(6.0); let c = 1.0 - (k.min(4.0 - k)).clamp(0.0, 1.0) * 0.66; (c * 255.0) as u32 };
    part(5.0) << 16 | part(3.0) << 8 | part(1.0)
}

/// Where a colour is on the wheel.
fn wheel(c: u32) -> f32 {
    let [r, g, b] = [c >> 16 & 255, c >> 8 & 255, c & 255].map(|n| n as f32);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let d = most - least;
    // White and grey are nowhere on it.
    if d < 1.0 { return -1.0 }
    (if most == r { (g - b) / d } else if most == g { 2.0 + (b - r) / d } else { 4.0 + (r - g) / d } / 6.0).rem_euclid(1.0)
}

fn percent(n: f32) -> String { format!("{:.0}%", n * 100.0) }

const PAD: f32 = 22.0;

pub struct Panel {
    pub window: HWND,
    target: Option<IDCompositionTarget>,
    /// The glass flows, what is written on it stays as it is.
    glass: Option<Layer>,
    layer: Option<Layer>,
    drop: Drop,
    /// Where it came from and goes back to, and whether that is the bar.
    home: Rect,
    pub from_bar: bool,
    pub of: Who,
    /// Set by the bar right before it opens something: the button it comes out of.
    pub source: Option<Rect>,
    show: Spring,
    pub stage: Stage,
    page: Option<Page>,
    up: Spring,
    /// Its place on the screen, in pixels.
    area: Rect,
    pub scale: f32,
    /// What there is instead of the list of hidden icons.
    tray: Option<hidden::Found>,
    /// Icons that Windows does not have in its list yet, once that is known.
    pub fresh: Option<Vec<hidden::Icon>>,
    /// Where it was opened, and whether it grows from there or lies in the middle.
    anchor: (i32, i32, bool),
    /// An upright bar it lies beside: at which edge, where things in front of that begin, and what it came out of.
    leans: Option<(Edge, f32, Rect)>,
    /// The same for the page that opens next, and whether that takes the place of this one.
    pub next: Option<(Edge, f32, Rect)>,
    stays: bool,
    pub zones: Vec<Zone>,
    /// Which zones are fields.
    pub slots: Vec<(usize, usize, Rect)>,
    /// Which zones are sliders, and the one that is held.
    pub slides: Vec<(usize, usize, Rect, Slide)>,
    /// Icons of the programs in the mixer.
    faces: HashMap<String, Option<ID2D1Bitmap1>>,
    /// The one that is held, by its place on the page.
    slide: Option<(usize, Rect, Slide)>,
    /// Their knobs, by their place on the page.
    gliders: HashMap<usize, Glider>,
    /// The tiles by their zones, and where the button went down, in pixels of the screen.
    tiles: Vec<(usize, &'static str)>,
    grabbed: (f32, f32),
    /// The wheels by their item and place there, where they are, and which one is held.
    wheels: HashMap<(usize, usize), Wheel>,
    turns: Vec<wheel::Place>,
    turned: Option<wheel::Place>,
    /// A finger is on one of them, so the page stays where it is.
    pub spins: bool,
    /// What is left of the steps of the wheel of the mouse.
    rolled: f32,
    /// How round it is, from the look.
    round: f32,
    /// The glass in use is the clear one.
    pub clear: bool,
    /// The key of the picture of the wallpaper there is now, if it is one of those on its page.
    paper: String,
    /// The names of fonts or wallpapers, read when their page opens.
    pub names: Vec<String>,
    hover: Option<usize>,
    press: Option<usize>,
    pressed: Spring,
    pub focus: Option<usize>,
    flows: HashMap<usize, Flow>,
    /// How much of the drop of a choice is there. None is, while what is set is not one of its names.
    drops: HashMap<usize, Spring>,
    scroll: Spring,
    /// Where the pointer is, in dp.
    mouse: (f32, f32),
    tall: f32,
    pub fields: Vec<Field>,
    pub slot: Option<usize>,
    draft: Task,
    cities: Vec<Place>,
    turn: u32,
    pub said: String,
    /// The words of the song beside the player.
    pub stand: Stand,
    recording: bool,
    /// Which keys of the layouts are asked for.
    binding: Option<usize>,
    /// Where the drop in the list at the side is.
    shelf: Flow,
    /// A new page pours out of this place, since so many seconds. The one before runs back into the list meanwhile.
    from: (f32, f32),
    came: f32,
    /// How far everything about tiling is unfolded.
    fold: Spring,
    /// The next beat of the small desktops is planned already.
    beats: bool,
    old: Option<Layer>,
    away: Spring,
    was: String,
    /// So many zones stay where they are when the page scrolls.
    fixed: usize,
    pub blink: (bool, Instant),
    pub stale: bool,
}

impl Panel {
    pub fn new(gpu: &Gpu, window: HWND) -> Result<Panel> {
        let mut panel = Panel {
            window, tray: None, fresh: None, target: None, glass: None, layer: None, drop: Drop::new(), home: Rect::default(), from_bar: false, of: Who::Bar, source: None, show: Spring::new(0.0, CALM), stage: Stage::default(), page: None, up: Spring::new(0.0, (0.84, 520.0)), area: Rect::default(), scale: 1.0, leans: None, next: None, stays: false, anchor: (0, 0, false), zones: Vec::new(), slots: Vec::new(), slides: Vec::new(), faces: HashMap::new(), slide: None, gliders: HashMap::new(), tiles: Vec::new(), grabbed: (0.0, 0.0), wheels: HashMap::new(), turns: Vec::new(), turned: None, spins: false, rolled: 0.0, round: 0.5, clear: false, paper: String::new(), names: Vec::new(),
            hover: None, press: None, pressed: Spring::new(1.0, POP), focus: None, flows: HashMap::new(), drops: HashMap::new(), scroll: Spring::far(0.0, SWIFT), mouse: (-1.0, -1.0), tall: 0.0, fields: Vec::new(), slot: None, draft: Task::default(),
            cities: Vec::new(), turn: 0, said: String::new(), stand: Stand::new(), recording: false, binding: None, shelf: Flow::new(0.0), from: (0.0, 0.0), came: 9.0, fold: Spring::new(0.0, (0.82, 210.0)), beats: false, old: None, away: Spring::new(0.0, (1.0, 700.0)), was: String::new(), fixed: 0, blink: (true, Instant::now()), stale: false,
        };
        panel.attach(gpu)?;
        Ok(panel)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.window)?;
        (self.glass, self.old, self.layer) = (Some(Layer::new(gpu, &top)?), Some(Layer::new(gpu, &top)?), Some(Layer::new(gpu, &top)?));
        self.away.jump(0.0);
        self.target = Some(target);
        self.stale = true;
        Ok(())
    }

    /// What lies there. What stays in place lies above what scrolls.
    fn over(&self, x: f32, y: f32) -> Option<usize> {
        let p = self;
        if p.page.is_some_and(large) && (y < HEAD || x < p.zones[..p.fixed.min(p.zones.len())].iter().map(|z| z.area.x + z.area.w).filter(|r| *r < 260.0).fold(0.0, f32::max)) { hit(&p.zones[..p.fixed.min(p.zones.len())], x, y) } else { hit(&p.zones, x, y) }
    }

    /// Whether a wheel lies there, in pixels of the window.
    pub fn wheel_below(&self, x: f32, y: f32) -> bool {
        let (x, y) = ((x + self.stage.screen.x - self.area.x) / self.scale, (y + self.stage.screen.y - self.area.y) / self.scale);
        self.turns.iter().any(|t| t.area.has(x, y))
    }

    /// Scrolls there by itself.
    fn slide_to(&mut self, to: f32) { self.scroll.kind = (1.0, 420.0); self.scroll.goal = to }

    pub fn drop_layers(&mut self) { self.faces.clear(); (self.glass, self.old, self.layer, self.target) = (None, None, None, None) }
    pub fn typing(&self) -> bool { self.page.is_some() && self.slot.is_some() }

    pub fn sliding(&self) -> bool { self.slide.is_some() }
    /// The page that is open, if it is not just going away.
    pub fn shown(&self) -> Option<Page> { self.page.filter(|_| self.up.goal > 0.0) }
    pub fn closed(&self) -> bool { self.shown().is_none() }
    pub fn found(&mut self, tray: hidden::Found) { if self.shown() == Some(Page::Hidden) { (self.tray, self.stale) = (Some(tray), true) } }

    /// What scrolls, how far, and its scale.
    pub fn reel(&mut self) -> Option<(&mut Spring, f32, f32)> { let most = self.tall - self.area.h / self.scale; (self.up.goal > 0.0 && !self.spins).then_some((&mut self.scroll, most, self.scale)) }
    pub fn beside_bar(&self) -> bool { matches!(self.shown(), Some(Page::Quick | Page::App | Page::Hidden | Page::Power | Page::Music | Page::Mixer)) || self.from_bar && !self.closed() }

    /// The bar goes away, so it closes into itself.
    pub fn leave_bar(&mut self) {
        if !self.from_bar { return }
        self.from_bar = false;
        let (x, y) = self.area.middle();
        self.home = rect(x - 14.0 * self.scale, y - 14.0 * self.scale, 28.0 * self.scale, 28.0 * self.scale);
    }

    /// Its glass as it is now, for the bar to melt into. In pixels of the screen, the reach in dp.
    pub fn body(&self) -> Option<(Body, f32)> { (self.from_bar && self.page.is_some()).then(|| (self.glass_now(), self.drop.melt.at)) }

    pub fn place(&self) -> Option<Rect> { self.page.map(|_| self.area) }

    fn glass_now(&self) -> Body {
        let r = self.drop.rect();
        let up = self.up.at.clamp(0.0, 1.0);
        Body { r, round: (self.round * if self.wide_round() { 64.0 } else { 52.0 } * self.scale).min(r.w.min(r.h) / 2.0), soft: if self.clear { 0.0 } else { up }, dark: 0.34 * up }
    }

    fn wide_round(&self) -> bool { !self.page.is_some_and(menu) }

    fn awake(&mut self) {
        self.blink = (true, Instant::now() + Duration::from_millis(530));
        self.stale = true;
    }
}

/// The name of a shortcut, such as Alt + Space.
pub fn keys((mods, key): (u32, u32)) -> String {
    let mut parts: Vec<String> = [(8, "Win"), (2, "Ctrl"), (1, "Alt"), (4, "Shift")].iter().filter(|m| mods & m.0 != 0).map(|m| m.1.into()).collect();
    parts.push(match key {
        0x20 => "Space".into(),
        0x70..=0x87 => format!("F{}", key - 0x6F),
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(key).unwrap().into(),
        _ => {
            let mut name = [0u16; 32];
            let n = unsafe { GetKeyNameTextW((MapVirtualKeyW(key, MAPVK_VK_TO_VSC) << 16) as i32, &mut name) };
            String::from_utf16_lossy(&name[..n as usize])
        }
    });
    parts.join(" + ")
}

/// The same for the keys of the layouts, where one may stand for all arrows or there may be none.
fn bound((mods, key): (u32, u32)) -> String {
    if key == 0 { return "None".into() }
    let all = keys((mods, key));
    if key == 0x25 { format!("{} + Arrows", all.rsplit_once(" + ").map_or("", |a| a.0)) } else { all }
}

/// Whether Yugen starts with Windows, and changing that. Windows keeps such programs in a list of its own.
fn starts(set: Option<bool>) -> bool {
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), &mut key).is_err() { return false }
        match set {
            Some(true) => {
                let path = wide(&format!("\"{}\"", std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()));
                let bytes = std::slice::from_raw_parts(path.as_ptr() as *const u8, path.len() * 2);
                let _ = RegSetValueExW(key, w!("Yugen"), 0, REG_SZ, Some(bytes));
            }
            Some(false) => { let _ = RegDeleteValueW(key, w!("Yugen")); }
            None => {}
        }
        let on = RegQueryValueExW(key, w!("Yugen"), None, None, None, None).is_ok();
        let _ = RegCloseKey(key);
        on
    }
}

/// It was called Serenity before. If that started with Windows, this one does.
pub fn starts_on() {
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), &mut key).is_err() { return }
        if RegDeleteValueW(key, w!("Serenity")).is_ok() { starts(Some(true)); }
        let _ = RegCloseKey(key);
    }
}

/// Where a problem can be written down, with what helps to find it. Nothing is sent before that is done there.
fn report() -> String {
    let about = format!("What happened:\n\n\nWhat I expected:\n\n\nYugen {}, Windows build {}", env!("CARGO_PKG_VERSION"), build());
    format!("https://github.com/sharknado55/yugen/issues/new?body={}", weather::encode(&about))
}

/// Which Windows this is.
pub fn build() -> String {
    let (mut text, mut size) = ([0u16; 16], 32);
    unsafe {
        let _ = RegGetValueW(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"), w!("CurrentBuildNumber"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr() as *mut _), Some(&mut size));
    }
    String::from_utf16_lossy(&text).trim_end_matches('\0').into()
}

/// Pages that are only as large as they need to be.
/// How wide the hidden icons are when some of them are shown by their names.
pub const NAMES: f32 = 230.0;

fn menu(page: Page) -> bool { matches!(page, Page::Menu(_) | Page::Land | Page::Add | Page::App | Page::Quick | Page::Hidden | Page::Start | Page::Hit | Page::Power | Page::Music | Page::Mixer) }

/// Whether a page has names for its fields that are written down at once.
fn live(page: Page) -> bool { matches!(page, Page::Note(_) | Page::Widget(_) | Page::Routine(_)) }

fn change(id: u32, f: impl Fn(&mut Widget) + 'static) -> Act { act(move |a| if let Some(w) = a.st.widget_mut(id) { f(w) }) }

impl App {
    /// Opens a page where it belongs: beside its widget, or in the middle of the screen in use.
    pub fn open(&mut self, page: Page) {
        let mut at = Default::default();
        unsafe { let _ = GetCursorPos(&mut at); }
        self.show(page, (at.x, at.y, matches!(page, Page::Add)));
    }

    /// Another page of the bar takes the place of this one.
    pub fn beside(&mut self, page: Page) { let (x, y, _) = self.panel.anchor; self.panel.stays = true; self.show(page, (x, y, true)) }

    /// New programs may start to play while the mixer is open.
    fn watch_mix(&mut self) {
        if self.panel.shown() != Some(Page::Mixer) { return }
        if !self.panel.sliding() { mixer::ask(mixer::Ask::Look) }
        self.panel.turn += 1;
        let turn = self.panel.turn;
        self.after(1500, act(move |a| if a.panel.turn == turn { a.watch_mix() }));
    }

    pub fn mixed(&mut self, mix: mixer::Mix) {
        if self.panel.sliding() || self.mix == mix { return }
        let new: Vec<String> = mix.voices.iter().map(|v| v.exe.clone()).filter(|e| !e.is_empty() && !self.panel.faces.contains_key(e)).collect();
        for e in &new { self.panel.faces.insert(e.clone(), None); }
        if !new.is_empty() { index::icons(new, 48) }
        self.mix = mix;
        if self.panel.shown() == Some(Page::Mixer) { self.panel.stale = true }
    }

    pub fn panel_icon(&mut self, path: &str, icon: &Option<index::Picture>) {
        let Some(kept) = self.panel.faces.get_mut(path) else { return };
        *kept = icon.as_ref().and_then(|(w, h, pixels)| self.gpu.bitmap(*w, *h, pixels).ok());
        self.panel.stale = true;
    }

    pub fn open_at(&mut self, page: Page, x: i32, y: i32) { self.show(page, (x, y, true)) }

    fn show(&mut self, page: Page, anchor: (i32, i32, bool)) {
        // One page after another stays where the first one was.
        let going = self.panel.page.is_some() && !anchor.2 && !self.panel.anchor.2;
        let there = self.panel.page.is_some();
        // From one page of the settings to the next only the page itself changes.
        let turns = there && large(page) && self.panel.up.goal > 0.0 && self.panel.page.is_some_and(large);
        hidden::show(None);
        let peek = self.take_peek();
        let old = if turns { self.items().into_iter().next().map_or(String::new(), |i| match i { Item::Title(t) | Item::Back(t, _) => t, _ => String::new() }) } else { String::new() };
        let p = &mut self.panel;
        (p.tray, p.fresh) = (None, None);
        if p.page.is_none() { p.fold.jump(self.st.order.tiled() as u8 as f32) }
        p.page = Some(page);
        let leans = p.next.take().or(p.leans.filter(|_| p.stays));
        p.stays = false;
        if !going { (p.anchor, p.leans) = (anchor, leans) }
        (p.slide, p.turned) = (None, None);
        p.wheels.clear();
        (p.hover, p.press, p.focus, p.slot, p.recording, p.binding) = (None, None, None, None, false, None);
        crate::hotkeys::record(false);
        p.scroll.jump(0.0);
        p.flows.clear();
        p.drops.clear();
        p.gliders.clear();
        p.zones.clear();
        p.fields.clear();
        p.said.clear();
        match page {
            Page::Task(at) => {
                p.draft = at.and_then(|i| self.st.tasks.get(i)).cloned().unwrap_or_default();
                p.fields = vec![Field::new(&p.draft.name), Field::default()];
                p.slot = Some(0);
            }
            Page::City(_) | Page::Hello(CITY) => {
                p.cities.clear();
                p.fields = vec![Field::default()];
                p.slot = Some(0);
            }
            Page::Agenda => {
                p.fields = vec![Field::default()];
                if self.st.agenda.link.is_empty() { p.slot = Some(0) }
            }
            Page::Note(id) => {
                p.fields = vec![Field::long(self.st.widget(id).map_or("", |w| &w.text))];
                p.slot = Some(0);
            }
            Page::Widget(id) if self.st.widget(id).is_some_and(|w| matches!(w.kind, Kind::Countdown)) => p.fields = vec![Field::new(&self.st.widget(id).unwrap().text)],
            Page::Routine(id) => {
                p.fields = vec![Field::new(self.st.widget(id).map_or("", |w| &w.text)), Field::default()];
                p.slot = Some(1);
            }
            Page::Apps(_) => {
                p.fields = vec![Field::default()];
                p.slot = Some(0);
                index::apps();
            }
            Page::Keep => {
                p.fields = vec![Field::new(&self.st.setup)];
                p.slot = Some(0);
            }
            Page::Scene => {
                p.fields = vec![Field::default()];
                p.slot = Some(0);
                index::apps();
            }
            Page::Font => p.names = self.gpu.installed(),
            _ => {}
        }
        if large(page) {
            p.fields = vec![Field::default()];
            let at = SHELF.iter().position(|s| s.0 == page).unwrap_or(1) as f32;
            // It comes out of its name in the list, and the fonts out of the row that was clicked.
            let row = 72.0 + 44.0 * (at + 0.5);
            p.from = if page == Page::Font && p.mouse.1 > HEAD { p.mouse } else { (0.0, row) };
            if turns {
                p.shelf.go(at);
                std::mem::swap(&mut p.layer, &mut p.old);
                if let Some(l) = &p.layer { l.scale(1.0, 1.0, 0.0, 0.0) }
                p.away.jump(1.0);
                p.away.goal = 0.0;
                (p.was, p.came) = (old, 0.0);
            } else { p.shelf.jump(at); p.away.jump(0.0); p.was.clear(); p.came = -0.16 }
        } else {
            p.came = 9.0;
            p.away.jump(0.0);
        }
        if page == Page::Walls { self.panel.names = self.walls() }
        self.paper_now();
        if page == Page::Land { self.pastes = land::pastes() }
        if page == Page::Hello(2) { self.sets.said.clear(); self.sets_read() }
        if matches!(page, Page::Setups | Page::Hello(2)) { if page == Page::Setups && self.sets.list.is_empty() { self.sets_read() } self.sets_picture(); }
        let p = &mut self.panel;
        p.awake();
        if !there { p.up.jump(0.0) }
        p.up.goal = 1.0;
        if !turns { p.show.jump(0.0) }
        p.show.goal = 1.0;
        let (x, y, _) = p.anchor;
        let (work, all, scale) = { let s = self.screen_at(x, y); (s.work, s.area, s.scale) };
        self.panel.scale = scale;
        let source = self.panel.source.take();
        if source.is_some() || !there { self.panel.from_bar = source.is_some() }
        if source.is_some() { self.panel.of = self.bar.who }
        // It grows out of what was touched: a button of the bar, a widget, or the place of the pointer.
        let point = |x: f32, y: f32, size: f32| rect(x - size * scale / 2.0, y - size * scale / 2.0, size * scale, size * scale);
        let from = source.unwrap_or_else(|| match page {
            Page::Widget(id) | Page::Dress(id) | Page::Note(id) | Page::Routine(id) | Page::Apps(id) => self.desk.place_of(id).map(|r| point(r.middle().0, r.middle().1, 72.0)),
            Page::Hello(_) => Some(point((all.left + all.right) as f32 / 2.0, (all.top + all.bottom) as f32 / 2.0, 72.0)),
            _ => None,
        }.unwrap_or(point(x as f32, y as f32, 28.0)));
        let p = &mut self.panel;
        if source.is_some() || !there { p.home = from }
        if !there { p.drop.jump(peek.filter(|_| source.is_some()).unwrap_or(from)) }
        // One pixel less than the screen, so nobody takes it for a game.
        p.stage.set(rect(all.left as f32, all.top as f32 + 1.0, (all.right - all.left) as f32, (all.bottom - all.top) as f32 - 1.0));
        p.area = Rect::default();
        self.fit(work, true);
        let (s, window) = (self.panel.stage.screen, self.panel.window);
        // One page after another would vanish for a moment otherwise.
        if !there { self.panel.stage.cut(window, from) }
        unsafe {
            let _ = SetWindowPos(window, HWND_TOPMOST, s.x as i32, s.y as i32, s.w as i32, s.h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        if page == Page::Quick { mixer::ask(mixer::Ask::Look) }
        if page == Page::Mixer { self.watch_mix() }
        if page == Page::Hidden { self.watch_hidden(0) } else { crate::come(window) }
    }

    pub fn close_panel(&mut self) {
        if self.panel.recording { self.record(false) }
        self.ask_bind(None);
        if matches!(self.panel.page, Some(Page::Hello(_))) { self.st.welcomed = true }
        if self.panel.page == Some(Page::Hidden) { hidden::show(None) }
        let p = &mut self.panel;
        (p.up.goal, p.show.goal, p.slot) = (0.0, 0.0, None);
        if p.page == Some(Page::Start) && self.start.open { crate::come(self.start.window) }
        if p.page == Some(Page::Hit) && self.find.open { crate::come(self.find.window) }
        let p = &mut self.panel;
        p.drop.go(p.home);
    }

    /// Another window was clicked. What was typed for a task is kept.
    pub fn panel_away(&mut self) {
        // The welcome stays until it was answered. Starting Yugen from another window would close it at once.
        if self.panel.page.is_none() || self.panel.up.goal == 0.0 || matches!(self.panel.page, Some(Page::Hello(_))) { return }
        if let Some(Page::Task(_)) = self.panel.page { self.keep_task() }
        self.close_panel();
    }

    /// Asks for new keys for one of store::BINDS, or stops asking.
    fn ask_bind(&mut self, what: Option<usize>) {
        (self.panel.binding, self.panel.stale) = (what, true);
        crate::hotkeys::record(what.is_some());
    }

    /// These were pressed while keys were asked for.
    pub fn bound(&mut self, mods: u32, key: u32) {
        let Some(i) = self.panel.binding else { return };
        // The ones with the arrows only differ in what is held with them.
        let (key, arrows) = (if (0x25..=0x28).contains(&key) { 0x25 } else { key }, crate::store::BINDS[i].1.1 == 0x25);
        match key {
            0x1B => return self.ask_bind(None),
            0x08 | 0x2E if mods == 0 => self.st.order.rebind(i, (0, 0)),
            // A letter alone would take that letter away from every other program.
            _ if mods & !4 == 0 && !(0x70..=0x87).contains(&key) || arrows != (key == 0x25) => return,
            _ => self.st.order.rebind(i, (mods, key)),
        }
        self.ask_bind(None);
        self.hear_keys();
    }

    fn record(&mut self, on: bool) {
        self.panel.recording = on;
        self.panel.stale = true;
        // While the keys are asked for, the old ones must reach this window too.
        self.listen(!on);
    }

    fn keep_task(&mut self) {
        let Some(Page::Task(at)) = self.panel.page else { return };
        let step = self.panel.fields[1].text.trim().to_string();
        let mut task = self.panel.draft.clone();
        task.name = self.panel.fields[0].text.trim().into();
        if !step.is_empty() { task.steps.push(step) }
        if task.name.is_empty() { return }
        // Tasks are told apart by their names.
        if self.st.tasks.iter().enumerate().any(|(i, t)| t.name == task.name && Some(i) != at) { return }
        match at.filter(|i| *i < self.st.tasks.len()) { Some(i) => self.st.tasks[i] = task, None => self.st.tasks.push(task) }
    }

    fn add_step(&mut self) {
        let step = std::mem::take(&mut self.panel.fields[1]).text.trim().to_string();
        if !step.is_empty() { self.panel.draft.steps.push(step) }
        self.panel.awake();
    }

    fn ask_city(&mut self) {
        let name = self.panel.fields[0].text.trim().to_string();
        if name.chars().count() < 2 { return }
        self.panel.turn += 1;
        self.panel.said = "Looking".into();
        let turn = self.panel.turn;
        aside(move || { let found = weather::places(&name); send(Mail::Cities(turn, found)) });
    }

    /// What can be done with something that was found, besides the usual.
    fn deeds(&self, hit: &Hit, all: &mut Vec<Item>) {
        let Some(path) = hit.path().map(String::from) else { return };
        // Apps from the Store have no program of their own that could be found or started in another way.
        let file = match hit { Hit::App(a) => if std::path::Path::new(&a.exe).is_file() { a.exe.clone() } else { String::new() }, _ => path.clone() };
        let row = |sign, name: &str, more: &str, go| Item::Row { sign, name: name.into(), more: more.into(), go };
        let leaves = |go: Box<dyn Fn()>| act(move |a| { a.close_panel(); a.close_find(); a.close_start(); go() });
        let open = self.bar.runs(&path);
        let hit = hit.clone();
        all.push(row(signs::PLUS, if open { "New window" } else { "Open" }, "", act(move |a| { a.close_panel(); a.close_find(); a.close_start(); a.follow(hit.clone()) })));
        if index::starts(&file) { let file = file.clone(); all.push(row(signs::SHIELD, "Run as administrator", "", leaves(Box::new(move || index::elevated(&file))))) }
        if !file.is_empty() { all.push(row(signs::FOLDER, "Open file location", "", leaves(Box::new(move || index::place(&file))))) }
    }

    /// The place chosen in the welcome counts everywhere that has none yet.
    fn live_in(&mut self, place: &Place) {
        self.st.place = Some(place.clone());
        for w in self.st.widgets.iter_mut().filter(|w| w.kind == Kind::Weather && w.place.is_none()) { w.place = Some(place.clone()) }
        self.panel.cities.clear();
        self.panel.fields = vec![Field::default()];
        self.panel.awake();
    }

    /// Something of the welcome was tried out.
    pub fn tries(&mut self, what: usize) {
        if !matches!(self.panel.page, Some(Page::Hello(_))) { return }
        self.tried[what] = true;
        self.panel.stale = true;
    }

    pub fn cities(&mut self, turn: u32, found: Option<Vec<Place>>) {
        if turn != self.panel.turn { return }
        self.panel.said = match &found { None => "No connection".into(), Some(f) if f.is_empty() => "No such place found".into(), _ => String::new() };
        self.panel.cities = found.unwrap_or_default();
        self.panel.stale = true;
    }

    fn kinds_of_glass(&self) -> Item {
        const KINDS: [Glass; 4] = [Glass::Liquid, Glass::Frosted, Glass::Material, Glass::Plain];
        Item::Looks {
            name: "Everything is made of", kind: Kinds::Glass, names: vec!["Liquid", "Frosted", "Material", "None"],
            chosen: KINDS.iter().position(|g| *g == self.st.look.glass).unwrap_or(0), go: KINDS.map(|g| act(move |a| a.st.look.glass = g)).into(),
        }
    }

    /// The setup that is looked at, with the way to the ones beside it.
    fn show_setup(&self, all: &mut Vec<Item>) {
        let (at, many) = (self.sets.at, self.sets.list.len());
        let Some(s) = self.sets.list.get(at) else { return };
        let go = move |by: usize| act(move |a| { a.sets.at = (at + by) % many; a.sets.said.clear(); a.sets_picture(); a.panel.stale = true });
        all.push(Item::Show { key: format!("set:{}", s.name), name: s.name.clone(), more: if s.name == sets::BEFORE { "What you had until now".into() } else { format!("{} of {many}", at + 1) }, last: go(many - 1), next: go(1) });
    }

    fn items(&self) -> Vec<Item> {
        match self.panel.page {
            Some(page) if large(page) && self.panel.fields.first().is_some_and(|f| !f.text.trim().is_empty()) => self.sought_items(),
            Some(page) => self.items_of(page),
            None => Vec::new(),
        }
    }

    /// Every setting that has something to do with what was typed. They work here just as on their own pages.
    fn sought_items(&self) -> Vec<Item> {
        let typed = self.panel.fields[0].text.to_lowercase().replace("color", "colour");
        let words: Vec<&str> = typed.split_whitespace().collect();
        let mut all = vec![Item::Title("Found".into())];
        for (page, sign, name) in SHELF {
            let fits = |text: &str| words.iter().all(|w| text.contains(w) || ALSO.iter().any(|(also, means)| w.len() > 2 && also.starts_with(w) && text.contains(means)));
            let mut found = Vec::new();
            let mut group = "";
            for item in self.items_of(page) {
                if let Item::Group(_, name) = &item { group = name }
                if said(&item).is_some_and(|text| fits(&format!("{text} {group} {name}").to_lowercase())) { found.push(item) }
            }
            if found.is_empty() { continue }
            all.push(Item::Group(sign, name));
            all.extend(found);
            all.push(Item::End);
        }
        if all.len() == 1 { all.push(Item::Note("Nothing here is called that.".into())) }
        all
    }

    fn items_of(&self, page: Page) -> Vec<Item> {
        let row = |sign, name: &str, more: &str, go| Item::Row { sign, name: name.into(), more: more.into(), go };
        let mut all = Vec::new();
        match page {
            Page::Menu(id) => {
                if let Some(w) = id.and_then(|id| self.st.widget(id)) {
                    let id = w.id;
                    if w.kind == Kind::Water && self.st.glasses() > 0 { all.push(row(signs::MINUS, "One glass less", "", act(|a| { a.st.drink(-1); a.close_panel() }))) }
                    all.push(row(signs::SETTINGS, &format!("Change {}", w.kind.name().to_lowercase()), "", act(move |a| { let p = a.panel.anchor; a.panel.anchor.2 = false; a.show(Page::Widget(id), (p.0, p.1, false)) })));
                    all.push(row(signs::PALETTE, "Glass and colours", "", act(move |a| { let p = a.panel.anchor; a.panel.anchor.2 = false; a.show(Page::Dress(id), (p.0, p.1, false)) })));
                    all.push(row(signs::REMOVE, "Remove", "", act(move |a| { a.remove(id); a.close_panel() })));
                }
                if id.is_none() && self.panel.from_bar {
                    if let Some(part) = self.bar.chosen_part { all.push(row(signs::REMOVE, "Take out of the bar", "", act(move |a| { a.st.bar.take(part); a.bar.arranged(); a.close_panel() }))) }
                    all.push(row(signs::MOVE, "Arrange the bar", "", act(|a| a.arrange_bar())));
                }
                all.push(row(signs::WIDGET, if self.desk.editing { "Done editing" } else { "Move and resize widgets" }, "", act(|a| { a.close_panel(); let on = !a.desk.editing; a.edit(on) })));
                all.push(row(signs::PLUS, "Add a widget", "", act(|a| { let p = a.panel.anchor; a.show(Page::Add, p) })));
                if id.is_none() { all.push(row(signs::SEARCH, "Search", &if self.hotkey { keys(self.st.keys) } else { String::new() }, act(|a| { a.close_panel(); a.toggle_find() }))) }
                if id.is_none() { all.push(row(signs::GAME, "Game mode", if self.st.game { "On" } else if self.games() { "Automatic" } else { "Off" }, act(|a| { a.close_panel(); a.game_mode() }))) }
                if id.is_none() { all.push(row(signs::GAUGE, "Task manager", "", act(|a| { a.close_panel(); index::open("taskmgr.exe") }))) }
                all.push(row(signs::SETTINGS, "Settings", "", act(|a| { let p = a.panel.anchor; a.panel.anchor.2 = false; a.panel.page = None; a.show(Page::Settings, (p.0, p.1, false)) })));
                if id.is_none() { all.push(row(signs::QUIT, "Quit Yugen", "", act(|a| a.end()))) }
            }
            Page::Land => {
                let (x, y, _) = self.panel.anchor;
                let does = move |what: Do| act(move |a: &mut App| { a.close_panel(); a.land_do(what) });
                let opens = |to: &'static str| act(move |a: &mut App| { a.close_panel(); index::open(to) });
                all.push(row(signs::PLUS, "Add a widget", "", act(|a| { let p = a.panel.anchor; a.show(Page::Add, p) })));
                all.push(row(signs::WIDGET, if self.desk.editing { "Done editing" } else { "Move and resize widgets" }, "", act(|a| { a.close_panel(); let on = !a.desk.editing; a.edit(on) })));
                all.push(row(signs::SETTINGS, "Settings of Yugen", "", act(|a| { let p = a.panel.anchor; a.panel.anchor.2 = false; a.panel.page = None; a.show(Page::Settings, (p.0, p.1, false)) })));
                all.push(Item::Line);
                all.push(row(signs::VIEWS, "View and sort", ON, act(|a| { a.land_look(); let p = a.panel.anchor; a.show(Page::Icons, p) })));
                all.push(row(signs::AGAIN, "Refresh", "", does(Do::Refresh)));
                if self.pastes { all.push(row(signs::IMPORT, "Paste", "", does(Do::Paste))) }
                all.push(row(signs::FOLDER, "New folder", "", does(Do::Folder(x, y))));
                all.push(row(signs::DESKTOP, "Display settings", "", opens("ms-settings:display")));
                all.push(row(signs::PALETTE, "Personalise", "", opens("ms-settings:personalization-background")));
                all.push(Item::Line);
                all.push(row(signs::LIST, "More options", ON, does(Do::More(x, y))));
            }
            Page::Icons => {
                all.push(Item::Back("View and sort".into(), Page::Land));
                let Some(l) = self.land else { all.push(Item::Note("Explorer does not say how the icons lie there.".into())); return all };
                let does = |what: Do| act(move |a: &mut App| a.land_do(what));
                const SIZES: [i32; 3] = [32, 48, 96];
                all.push(Item::Switch { name: "Show the icons", on: l.shown, go: does(Do::Shown) });
                if l.shown {
                    all.push(Item::Choice { name: "Size", names: vec!["Small", "Medium", "Large"], chosen: SIZES.iter().position(|s| *s == l.size).unwrap_or(usize::MAX), go: SIZES.map(|s| does(Do::Size(s))).into() });
                    all.push(Item::Switch { name: "Keep them in order", on: l.alone, go: does(Do::Alone) });
                    all.push(Item::Switch { name: "Align them to a grid", on: l.grid, go: does(Do::Grid) });
                    all.push(Item::Chips { name: "Sort them now by", names: land::SORTS.to_vec(), chosen: usize::MAX, go: (0..4).map(|n| does(Do::Sort(n))).collect() });
                }
            }
            Page::Add => { all.push(Item::Tiles(Kind::ALL.iter().map(|k| { let kind = *k; (kind.sign(), kind.name(), act(move |a| { a.close_panel(); a.add(kind) })) }).collect())); all.push(Item::Note("Drag one to its place on the desktop or into the bar, or click it.".into())) }
            Page::Hello(step) => {
                let next = act(move |a: &mut App| a.open(Page::Hello(step + 1)));
                let back = act(move |a: &mut App| a.open(Page::Hello(step.max(1) - 1)));
                match step {
                    0 if self.lost => {
                        all.push(Item::Title("Your settings got lost".into()));
                        all.push(Item::Say("The file was damaged, probably because the computer lost its power. Yugen begins anew, and keeps a second copy from now on.".into()));
                        all.push(Item::Say("Setups you kept are still there, two steps from here.".into()));
                    }
                    0 => {
                        all.push(Item::Title("Welcome to Yugen".into()));
                        all.push(Item::Say("A calm desktop in glass: widgets behind your windows, a quick search, a bar, a Start menu and a dynamic island.".into()));
                        all.push(Item::Say("Seven short steps set it up. You see each choice at once, and everything can be changed later in Settings.".into()));
                        if self.st.bar.on { all.push(Item::Note("The bar of Yugen stands in for the taskbar, which comes back when Yugen quits. You can turn that off in the step about the bar.".into())) }
                    }
                    1 => {
                        let l = &self.st.look;
                        all.push(Item::Title("How should it look?".into()));
                        all.push(self.kinds_of_glass());
                        all.push(Item::Swatches { name: "Accent", none: Some(self.scene.natural), chosen: l.accent, set: Rc::new(|a, c| a.st.look.accent = c) });
                        all.push(Item::Looks {
                            name: "Icons of apps", kind: Kinds::Icons, names: vec!["White", "Accent", "Original"], chosen: match l.icons { Icons::White => 0, Icons::Accent => 1, Icons::Colour => 2 },
                            go: [Icons::White, Icons::Accent, Icons::Colour].map(|i| act(move |a| a.st.look.icons = i)).into(),
                        });
                        all.push(Item::Note("The first accent follows your wallpaper, the second is the purple of Yugen.".into()));
                    }
                    2 => {
                        all.push(Item::Title("Start with a setup".into()));
                        self.show_setup(&mut all);
                        all.push(Item::Buttons(vec![("Use this setup", false, act(|a| { a.sets_use(); a.sets_picture(); a.panel.stale = true }))]));
                        all.push(Item::Note("Optional. A setup changes the widgets, the look and the wallpaper of Windows. What you have now is kept as Before.".into()));
                    }
                    3 => {
                        let b = &self.st.bar;
                        all.push(Item::Title("Your bar".into()));
                        all.push(Item::Switch { name: "Yugen bar in place of the taskbar", on: b.on, go: act(|a| { let on = !a.st.bar.on; a.set_bar(on) }) });
                        if b.on {
                            all.push(Item::Choice { name: "Edge of the screen", names: vec!["Bottom", "Top", "Left", "Right"], chosen: Edge::ALL.iter().position(|e| *e == b.edge).unwrap_or(0), go: Edge::ALL.iter().map(|e| { let e = *e; act(move |a| a.move_bar(e)) }).collect() });
                            all.push(Item::Switch { name: "Hide it until it is needed", on: b.hides, go: act(|a| a.st.bar.hides = !a.st.bar.hides) });
                            all.push(Item::Tip { sign: signs::MOVE, name: "Its parts can move".into(), more: "Hold one to drag it. The right button adds more or takes one out.", done: false });
                        }
                        all.push(Item::Note("The taskbar of Windows is only hidden. It comes back when Yugen quits.".into()));
                    }
                    4 => {
                        all.push(Item::Title("Your windows".into()));
                        all.push(Item::Ways);
                        if !self.folded() {
                            all.push(Item::Fold);
                            all.push(Item::Layouts);
                            all.push(Item::Fold);
                        }
                        if self.st.order.bind(1) != (0, 0) { all.push(Item::Note(format!("{} goes from one to the other.", bound(self.st.order.bind(1))))) }
                    }
                    5 => {
                        let i = &self.st.isle;
                        all.push(Item::Title("Dynamic island".into()));
                        all.push(Item::Switch { name: "Show it at the top of the screen", on: i.on, go: act(|a| a.st.isle.on = !a.st.isle.on) });
                        if i.on {
                            all.push(Item::Looks { name: "Shape", kind: Kinds::Shape, names: vec!["Pill", "Notch", "Ramp"], chosen: i.shape.min(2) as usize, go: (0..3).map(|n| act(move |a| a.st.isle.shape = n)).collect() });
                            all.push(Item::Looks { name: "Made of", kind: Kinds::Skin, names: vec!["Glass", "Black", "Accent"], chosen: i.skin.min(2) as usize, go: (0..3).map(|n| act(move |a| a.st.isle.skin = n)).collect() });
                        }
                        all.push(Item::Note("Music, the timer, sound, brightness and charging. Rest the pointer on it to open it, or drop a file on it to keep it at hand.".into()));
                    }
                    CITY => {
                        all.push(Item::Title("Where are you?".into()));
                        if let Some(p) = &self.st.place { all.push(Item::Tip { sign: signs::PLACE, name: p.name.split(',').next().unwrap_or("").into(), more: "Shown in the bar, the island and the weather widget.", done: true }) }
                        all.push(Item::Field { slot: 0, hint: "City, for the weather" });
                        for place in self.panel.cities.iter().take(4) {
                            let (city, more) = place.name.split_once(", ").unwrap_or((&place.name, ""));
                            let place = place.clone();
                            all.push(row(signs::PLACE, city, more, act(move |a| a.live_in(&place))));
                        }
                        all.push(Item::Note(if !self.panel.said.is_empty() { self.panel.said.clone() } else { "Optional. The name is looked up at Open-Meteo.com, and only the place you choose is asked about.".into() }));
                    }
                    _ => {
                        all.push(Item::Title("Try it once".into()));
                        all.push(Item::Tip { sign: signs::SEARCH, name: format!("Press {}", keys(self.st.keys)), more: if self.hotkey { "Finds apps, files and the web from anywhere. The same keys close it." } else { "Should open the search, but another program uses it. Choose a different one in Settings." }, done: self.tried[0] });
                        if self.st.bar.on { all.push(Item::Tip { sign: signs::DRAWER, name: "Press the Windows key".into(), more: "Opens the Start menu, with your apps and the power buttons.", done: self.tried[1] }) }
                        all.push(Item::Tip { sign: signs::WIDGET, name: "Hold a widget to move it".into(), more: "Dropped on the bar, it moves in there. The right button changes it, and on an empty place it adds more.", done: false });
                        all.push(Item::Switch { name: "Start with Windows", on: starts(None), go: act(|a| { starts(Some(!starts(None))); a.panel.stale = true }) });
                    }
                }
                all.push(Item::Dots(step as usize, STEPS as usize));
                let done = act(|a: &mut App| { a.st.welcomed = true; a.close_panel(); a.show_desktop() });
                all.push(Item::Buttons(vec![if step == 0 { ("Skip", false, act(|a: &mut App| a.close_panel())) } else { ("Back", false, back) }, if step + 1 < STEPS { ("Next", true, next) } else { ("Show my desktop", true, done) }]));
            }
            Page::Settings => {
                all.push(Item::Title("General".into()));
                all.push(Item::Group(signs::DESKTOP, "Desktop"));
                all.push(Item::Switch { name: "Yugen bar in place of the taskbar", on: self.st.bar.on, go: act(|a| { let on = !a.st.bar.on; a.set_bar(on) }) });
                all.push(Item::Switch { name: "Dynamic island at the top", on: self.st.isle.on, go: act(|a| a.st.isle.on = !a.st.isle.on) });
                all.push(Item::Switch { name: "Yugen's menu on a right click", on: self.st.right, go: act(|a| a.st.right = !a.st.right) });
                all.push(Item::Switch { name: "Start with Windows", on: starts(None), go: act(|a| { starts(Some(!starts(None))); a.panel.stale = true }) });
                all.push(Item::Group(signs::SEARCH, "Search"));
                all.push(row("", "Keys that open it", &if self.panel.recording { "Press the new keys".into() } else { keys(self.st.keys) }, act(|a| { let on = !a.panel.recording; a.record(on) })));
                if !self.hotkey && !self.panel.recording { all.push(Item::Note("Another program uses these keys. Choose different ones.".into())) }
                all.push(Item::Choice {
                    name: "Search the web with", names: ENGINES.iter().map(|e| e.0).collect(), chosen: self.st.engine.min(ENGINES.len() - 1),
                    go: (0..ENGINES.len()).map(|i| act(move |a| a.st.engine = i)).collect(),
                });
                all.push(Item::Group(signs::GAME, "Games"));
                all.push(Item::Switch { name: "Game mode", on: self.games(), go: act(|a| a.game_mode()) });
                all.push(Item::Switch { name: "Turn it on while you play", on: self.st.game_auto, go: act(|a| a.st.game_auto = !a.st.game_auto) });
                all.push(Item::Note("The live wallpaper, the windows behind the glass and the moving bars stand still, which leaves more of the computer to the game.".into()));
                all.push(Item::Group(signs::CURSOR, "AI agents"));
                all.push(Item::Switch { name: "Hold still while one works", on: self.st.agents.calm, go: act(|a| { a.st.agents.calm = !a.st.agents.calm; if !a.st.agents.calm && a.calm() { a.calm_hand(false) } }) });
                all.push(Item::Switch { name: "Let programs give Yugen commands", on: self.st.agents.orders, go: act(|a| a.st.agents.orders = !a.st.agents.orders) });
                all.push(Item::Note("When an app clicks for you, nothing moves or opens by itself. Commands come from yugen.exe --do, and --list shows them.".into()));
                all.extend(self.fresh_items());
                all.push(Item::Group(signs::BELL, "Help"));
                all.push(row(signs::AGAIN, "Take the tour again", "", act(|a| { a.tried = [false; 2]; a.open(Page::Hello(0)) })));
                all.push(row(signs::FLAG, "Report a problem", "Opens GitHub", act(|a| { a.close_panel(); index::open(&report()) })));
                all.push(Item::End);
                all.push(Item::Link { text: "Made by", name: "sharknado55", go: act(|a| { a.close_panel(); index::open("https://github.com/sharknado55") }) });
                all.push(Item::Note(format!("Yugen {}. Weather data by Open-Meteo.com, city names from GeoNames.", env!("CARGO_PKG_VERSION"))));
            }
            Page::Widgets => {
                all.push(Item::Title("Widgets".into()));
                all.push(Item::Group(signs::MOVE, "Arrange them"));
                all.push(row(signs::WIDGET, "Move and resize widgets", "", act(|a| { a.close_panel(); a.edit(true) })));
                all.push(Item::Switch { name: "Snap widgets to the grid", on: self.st.snap, go: act(|a| { a.st.snap = !a.st.snap; if a.st.snap { a.tidy() } }) });
                all.push(Item::Group(signs::PLUS, "Add another one"));
                all.extend(self.items_of(Page::Add));
                all.push(Item::End);
                all.push(Item::Note("The right button on a widget changes only that one.".into()));
            }
            Page::Look => {
                all.push(Item::Title("Look".into()));
                let l = &self.st.look;
                let range = |name, value: f32, f: fn(&mut Look) -> &mut f32| Item::Range { name, value, text: percent(value), hue: false, set: set(move |a, to| *f(&mut a.st.look) = to) };
                let glass = !matches!(l.glass, Glass::Plain | Glass::Material);
                all.push(Item::Group(signs::DROP, "Glass"));
                all.push(self.kinds_of_glass());
                if l.glass == Glass::Material { all.push(Item::Note("Even tones of the accent, without glass or blur.".into())) }
                if glass { all.push(Item::Switch { name: "Show the windows behind it", on: l.through, go: act(|a| a.st.look.through = !a.st.look.through) }) }
                if l.glass == Glass::Frosted { all.push(Item::Switch { name: "Bends light like real glass", on: l.real, go: act(|a| a.st.look.real = !a.st.look.real) }) }
                if l.glass == Glass::Liquid { all.push(range("Blur of clear glass", l.haze, |l| &mut l.haze)) }
                if glass { all.push(range(if l.glass == Glass::Liquid { "Blur of frosted parts" } else { "Blur" }, l.blur, |l| &mut l.blur)) }
                if l.glass == Glass::Liquid || l.glass == Glass::Frosted && l.real {
                    all.push(range("Bending at the edges", l.bend, |l| &mut l.bend));
                    all.push(range("Rainbow at the edges", l.rainbow, |l| &mut l.rainbow));
                }
                if glass { all.push(range("Shine", l.shine, |l| &mut l.shine)) }
                all.push(Item::Group(signs::PALETTE, "Colour"));
                all.push(Item::Swatches { name: "Accent", none: Some(self.scene.natural), chosen: l.accent, set: Rc::new(|a, c| a.st.look.accent = c) });
                all.push(Item::Range { name: "Any other colour", value: l.accent.map_or(-1.0, wheel), text: String::new(), hue: true, set: set(|a, to| a.st.look.accent = Some(hue(to.min(0.999)))) });
                if l.glass != Glass::Material { all.push(range("Tint of the accent", l.stain, |l| &mut l.stain)) }
                if glass { all.push(range("Colours behind it", l.vivid, |l| &mut l.vivid)) }
                all.push(range("Darkness", l.dark, |l| &mut l.dark));
                all.push(Item::Group(signs::LETTERS, "Icons and words"));
                all.push(Item::Looks {
                    name: "Icons of apps", kind: Kinds::Icons, names: vec!["White", "Accent", "Original"], chosen: match l.icons { Icons::White => 0, Icons::Accent => 1, Icons::Colour => 2 },
                    go: [Icons::White, Icons::Accent, Icons::Colour].map(|i| act(move |a| a.st.look.icons = i)).into(),
                });
                all.push(row("", "Font", if l.font.is_empty() || !self.gpu.knows(&l.font) { FONT } else { &l.font }, act(|a| a.open(Page::Font))));
                all.push(Item::Group(signs::GAUGE, "Shape and movement"));
                all.push(range("Round corners", l.round, |l| &mut l.round));
                all.push(Item::Range { name: "Speed of movements", value: l.speed, text: if l.speed == 0.0 { "Off".into() } else { percent(l.speed) }, hue: false, set: set(|a, to| a.st.look.speed = if to < 0.03 { 0.0 } else { to }) });
                all.push(Item::End);
                all.push(Item::Buttons(vec![("As it was made", false, act(|a| a.st.look = Look::default()))]));
            }
            Page::Font => {
                all.push(Item::Back("Font".into(), Page::Look));
                let now = if self.st.look.font.is_empty() || !self.gpu.knows(&self.st.look.font) { FONT } else { &self.st.look.font };
                let mut own = self.gpu.own.clone();
                let added = |n: &String| self.gpu.added.iter().any(|a| a.0 == *n);
                own.sort_by_key(|n| (n != FONT, !added(n)));
                all.push(row(signs::PLUS, "Add a font file", "", act(|_| sets::choose(sets::For::Font))));
                if !self.panel.said.is_empty() { all.push(Item::Note(self.panel.said.clone())) }
                for name in own.iter().chain(&self.panel.names) {
                    let font = if name == FONT { String::new() } else { name.clone() };
                    let to = font.clone();
                    all.push(Item::Face { font, name: name.clone(), chosen: name == now, go: act(move |a| a.st.look.font = to.clone()), gone: added(name).then(|| { let name = name.clone(); act(move |a| a.remove_font(&name)) }) });
                }
            }
            Page::Walls => {
                all.push(Item::Title("Wallpaper".into()));
                all.push(Item::Group(signs::WALLPAPER, "Pictures"));
                all.push(Item::Pictures(self.panel.names.iter().map(|n| { let name = n.clone(); (format!("wall:{n}"), n.clone(), act(move |a| { a.use_wall(&name); a.panel.paper = format!("wall:{name}"); a.panel.names = a.walls(); a.panel.stale = true })) }).collect()));
                all.push(row(signs::PHOTO, "Your own picture", "", act(|_| sets::choose(sets::For::Wall))));
                all.push(Item::Note("A click changes the wallpaper of Windows. The one you had stays here as Yours.".into()));
                let i = self.st.ink.clone();
                all.push(Item::Group(signs::DROP, "When it changes"));
                all.push(Item::Switch { name: "Let it flow in from where you click", on: i.on, go: act(|a| { a.st.ink.on = !a.st.ink.on; a.panel.stale = true }) });
                if i.on {
                    all.push(Item::Switch { name: "Shuffle", on: i.shuffle, go: act(|a| { a.st.ink.shuffle = !a.st.ink.shuffle; a.panel.stale = true }) });
                    all.push(Item::Inks);
                    let (from, to) = crate::ink::TIMES;
                    all.push(Item::Range { name: "How long it takes", value: (i.time - from) / (to - from), text: format!("{:.1} s", i.time), hue: false, set: set(move |a, x| a.st.ink.time = ((from + (to - from) * x) * 10.0).round() / 10.0) });
                }
                let rests = |a: &App| Item::Switch { name: "Pause it while a window is maximized", on: a.st.film_rests, go: act(|a| a.st.film_rests = !a.st.film_rests) };
                let saves = |a: &App| Item::Switch { name: "Pause it on battery", on: a.st.film_saves, go: act(|a| a.st.film_saves = !a.st.film_saves) };
                all.push(Item::Group(signs::DROP, "Afterglow"));
                all.push(Item::Pictures(crate::glow::SCENES.iter().map(|(id, name, _)| (format!("glow:{id}"), name.to_string(), act(move |a| { a.set_film(format!("{}{id}", crate::glow::MARK)); a.paper_now(); a.panel.stale = true }))).collect()));
                let glows = crate::glow::of(&self.st.film);
                if glows.is_some() {
                    all.push(Item::Switch { name: "The pointer stirs it", on: self.st.film_stirs, go: act(|a| a.st.film_stirs = !a.st.film_stirs) });
                    all.push(rests(self));
                    if self.status.battery.is_some() { all.push(saves(self)) }
                    all.push(row(signs::CLOSE, "Back to the picture", "", act(|a| { a.film_ends(); a.paper_now(); a.panel.stale = true })));
                }
                all.push(Item::Link { text: "They rest while something fills the screen. From", name: "Afterglow", go: act(|_| index::open("https://sharknado55.github.io/afterglow/")) });
                all.push(Item::Group(signs::PLAY, "Your own video"));
                let film = if glows.is_some() { String::new() } else { std::path::Path::new(&self.st.film).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() };
                all.push(row(signs::PLAY, if film.is_empty() { "Choose a video" } else { "Another video" }, &film, act(|_| sets::choose(sets::For::Film))));
                if !film.is_empty() {
                    all.push(row(signs::CLOSE, "Back to the picture", "", act(|a| { a.film_ends(); a.paper_now(); a.panel.stale = true })));
                    all.push(rests(self));
                    if self.status.battery.is_some() { all.push(saves(self)) }
                }
                all.push(Item::Note(if self.moving.guest { "Another program shows a live wallpaper, such as Lively. Yugen follows that one, and its own waits until it is closed.".into() } else if self.moving.said.is_empty() { "It plays without sound and rests while something fills the screen. Icons on the desktop lie behind it.".into() } else { self.moving.said.clone() }));
                all.push(Item::End);
            }
            Page::Setups => {
                all.push(Item::Title("Setups".into()));
                let Some(s) = self.sets.list.get(self.sets.at) else { return all };
                let own = s.own.is_none();
                let name = s.name.clone();
                self.show_setup(&mut all);
                let mut buttons = Vec::new();
                if own {
                    buttons.push(("Delete", false, act(|a| { a.sets_remove(); a.sets_picture(); a.panel.stale = true })));
                    buttons.push(("Share", false, act(move |_| sets::choose(sets::For::Export(name.clone())))));
                }
                buttons.push(("Use it", true, act(|a| { a.sets_use(); a.sets_picture(); a.panel.stale = true })));
                all.push(Item::Buttons(buttons));
                all.push(Item::Group(signs::SETUP, "Your own"));
                all.push(row(signs::PLUS, "Save what you have now", "", act(|a| a.open(Page::Keep))));
                all.push(row(signs::IMPORT, "Open a setup from a file", "", act(|_| sets::choose(sets::For::Import))));
                all.push(Item::End);
                all.push(Item::Note(if self.sets.said.is_empty() { "A setup is the widgets, the look, the bar, the Start menu and the wallpaper. What you have now is kept as Before when you use one.".into() } else { self.sets.said.clone() }));
            }
            Page::Keep => {
                all.push(Item::Title("Save this setup".into()));
                all.push(Item::Field { slot: 0, hint: "Name" });
                if !self.panel.said.is_empty() { all.push(Item::Note(self.panel.said.clone())) }
                all.push(Item::Buttons(vec![("Cancel", false, act(|a| a.open(Page::Setups))), ("Save", true, act(|a| a.keep_setup()))]));
            }
            Page::Scene => {
                all.push(Item::Title("Save this scene".into()));
                all.push(Item::Field { slot: 0, hint: "Name" });
                all.push(Item::Note(if self.panel.said.is_empty() { "The windows that are open now, and where each one lies. Minimized ones are left out.".into() } else { self.panel.said.clone() }));
                all.push(Item::Buttons(vec![("Cancel", false, act(|a| a.open(Page::Windows))), ("Save", true, act(|a| a.keep_scene()))]));
            }
            Page::Tiles => {
                all.push(Item::Title("Start menu".into()));
                if !self.st.bar.on { all.push(Item::Note("It opens from the bar of Yugen, which is off. General has the switch.".into())); return all }
                all.push(Item::Group(signs::DRAWER, "Size"));
                let m = &self.st.menu;
                let switch = |name, on: bool, f: fn(&mut crate::store::Menu) -> &mut bool| Item::Switch { name, on, go: act(move |a| { let b = f(&mut a.st.menu); *b = !*b }) };
                all.push(Item::Step { name: "Apps in a row", value: m.cols.to_string(), less: act(|a| a.st.menu.cols = (a.st.menu.cols - 1).max(4)), more: act(|a| a.st.menu.cols = (a.st.menu.cols + 1).min(9)) });
                all.push(Item::Range { name: "Height", value: (m.high - 420.0) / 580.0, text: format!("{:.0}", m.high), hue: false, set: set(|a, to| a.st.menu.high = (420.0 + 580.0 * to).round()) });
                all.push(switch("In the middle of the screen", m.middle, |m| &mut m.middle));
                all.push(Item::Group(signs::APPS, "What is in it"));
                all.push(switch("Names below the icons", m.names, |m| &mut m.names));
                all.push(switch("Most used apps", m.often, |m| &mut m.often));
                all.push(switch("All apps from A to Z", m.all, |m| &mut m.all));
            }
            Page::Windows => {
                let o = &self.st.order;
                all.push(Item::Title("Windows".into()));
                let switch = |name, on: bool, f: fn(&mut crate::store::Order) -> &mut bool| Item::Switch { name, on, go: act(move |a| { let b = f(&mut a.st.order); *b = !*b }) };
                let range = |name, value: f32, (from, to): (f32, f32), text: String, f: fn(&mut crate::store::Order) -> &mut f32| Item::Range { name, value: (value - from) / (to - from), text, hue: false, set: set(move |a, x| { let n = from + (to - from) * x; *f(&mut a.st.order) = if to > 9.0 { n.round() } else { (n * 50.0).round() / 50.0 } }) };
                all.push(Item::Group(signs::LAYOUT, "Layout"));
                all.push(Item::Ways);
                if !self.folded() {
                    all.push(Item::Fold);
                    all.push(Item::Layouts);
                    if o.last == Layout::Master { all.push(range("Size of the main window", o.share, (0.3, 0.75), percent(o.share), |o| &mut o.share)) }
                    all.push(Item::Group(signs::TUNE, "Room and corners"));
                    all.push(range("Space between windows", o.gap, (0.0, 40.0), format!("{:.0}", o.gap), |o| &mut o.gap));
                    all.push(range("Space at the edges", o.edge, (0.0, 60.0), format!("{:.0}", o.edge), |o| &mut o.edge));
                    all.push(range("Rounded corners", o.round, (0.0, 28.0), if o.round < 1.0 { "As in Windows".into() } else { format!("{:.0}", o.round) }, |o| &mut o.round));
                    all.push(Item::Group(signs::PALETTE, "Light around the window in use"));
                    all.push(switch("Show it", o.rim, |o| &mut o.rim));
                    if o.rim {
                        all.push(range("Thickness", o.line, (1.0, 6.0), format!("{:.1}", o.line), |o| &mut o.line));
                        all.push(range("Glow", o.glow, (0.0, 1.0), percent(o.glow), |o| &mut o.glow));
                    }
                    all.push(Item::Group(signs::MOVE, "Motion"));
                    all.push(switch("Windows glide to their place", o.moves, |o| &mut o.moves));
                    if o.moves {
                        all.push(range("Speed", o.pace, (0.3, 2.0), percent(o.pace), |o| &mut o.pace));
                        all.push(range("Bounce", o.bounce, (0.0, 1.0), percent(o.bounce), |o| &mut o.bounce));
                        all.push(Item::Choice { name: "New windows", names: vec!["Grow", "Slide in", "Fade in"], chosen: o.opens.min(2) as usize, go: (0..3).map(|i| act(move |a| a.st.order.opens = i)).collect() });
                    }
                    all.push(Item::Group(signs::KEYS, "Keys"));
                    all.push(switch("Keys for the layout", o.keys, |o| &mut o.keys));
                    if o.keys {
                        for (i, (name, _)) in crate::store::BINDS.iter().enumerate() {
                            let now = if self.panel.binding == Some(i) { "Press the new keys".into() } else { bound(o.bind(i)) };
                            all.push(row("", name, &now, act(move |a| { let to = (a.panel.binding != Some(i)).then_some(i); a.ask_bind(to) })));
                        }
                        all.push(Item::Note("Click one and press other keys. Backspace leaves it without any.".into()));
                    }
                    if !o.free.is_empty() {
                        all.push(Item::Group(signs::PIN, "Kept out of the layout"));
                        for name in &o.free { let gone = name.clone(); all.push(row(signs::CLOSE, name.trim_end_matches(".exe"), "Take it back in", act(move |a| { let n = gone.clone(); a.st.order.free.retain(|f| *f != n) }))) }
                    }
                    all.push(Item::Fold);
                }
                all.push(Item::Group(signs::APPS, "Scenes"));
                for s in &self.st.scenes {
                    let (one, two) = (s.name.clone(), s.name.clone());
                    all.push(Item::Face { font: String::new(), name: format!("{}, {}", s.name, s.says()), chosen: false, go: act(move |a| { a.close_panel(); a.scene_open(&one) }), gone: Some(act(move |a| a.st.scenes.retain(|s| s.name != two))) });
                }
                all.push(row(signs::PLUS, "Save the open windows as a scene", "", act(|a| a.open(Page::Scene))));
                if !self.st.scenes.is_empty() { all.push(switch("Minimize everything else", o.clears, |o| &mut o.clears)) }
                all.push(Item::Note("A scene opens some apps, each in its place. The search finds it by its name.".into()));
                all.push(Item::Group(signs::VIEWS, "Overview"));
                all.push(switch("Win + Tab shows all windows", o.tab, |o| &mut o.tab));
                all.push(row("", "Show it now", "", act(|a| { a.close_panel(); a.toggle_over() })));
            }
            Page::Isle => {
                all.push(Item::Title("Dynamic island".into()));
                let i = &self.st.isle;
                let switch = |name, on: bool, f: fn(&mut crate::store::Isle) -> &mut bool| Item::Switch { name, on, go: act(move |a| { let b = f(&mut a.st.isle); *b = !*b }) };
                all.push(Item::Group(signs::ISLAND, "Island"));
                all.push(switch("Show it at the top of the screen", i.on, |i| &mut i.on));
                if !i.on { return all }
                all.push(Item::Looks { name: "Shape", kind: Kinds::Shape, names: vec!["Pill", "Notch", "Ramp"], chosen: i.shape.min(2) as usize, go: (0..3).map(|n| act(move |a| a.st.isle.shape = n)).collect() });
                all.push(Item::Looks { name: "Made of", kind: Kinds::Skin, names: vec!["Glass", "Black", "Accent"], chosen: i.skin.min(2) as usize, go: (0..3).map(|n| act(move |a| a.st.isle.skin = n)).collect() });
                all.push(Item::Range { name: "Size", value: (i.size - 0.8) / 0.6, text: percent(i.size), hue: false, set: set(|a, to| a.st.isle.size = ((0.8 + 0.6 * to) * 100.0).round() / 100.0) });
                if i.shape == 0 { all.push(Item::Range { name: "Distance from the edge", value: i.lift / 24.0, text: format!("{:.0}", i.lift), hue: false, set: set(|a, to| a.st.isle.lift = (24.0 * to).round()) }) }
                all.push(Item::Group(signs::MOON, "While nothing is going on"));
                all.push(Item::Choice { name: "It is", names: vec!["Gone", "Empty", "With parts"], chosen: i.idle.min(2) as usize, go: (0..3).map(|n| act(move |a| a.st.isle.idle = n)).collect() });
                if i.idle == 2 {
                    all.push(Item::Note("Drag the parts in the island to arrange them. Drag one down to take it out.".into()));
                    let left: Vec<_> = crate::isle::PARTS.iter().filter(|p| !i.parts.contains(p) && (**p != Part::Battery || self.status.battery.is_some())).map(|p| { let part = *p; (part.sign(), part.name(), act(move |a| a.st.isle.parts.push(part))) }).collect();
                    if !left.is_empty() { all.push(Item::Tiles(left)) }
                    if i.parts.contains(&Part::Clock) { all.push(switch("Date beside the time", i.date, |i| &mut i.date)) }
                    if i.parts.contains(&Part::Weather) { all.push(row(signs::PLACE, "Place of the weather", self.st.place.as_ref().map_or("Choose", |p| p.name.split(',').next().unwrap_or("")), act(|a| a.open(Page::City(0))))) }
                }
                all.push(Item::Group(signs::BELL, "What it shows"));
                all.push(switch("Music", i.music, |i| &mut i.music));
                all.push(switch("Timer", i.timer, |i| &mut i.timer));
                all.push(switch("Sound and brightness", i.levels, |i| &mut i.levels));
                if self.status.battery.is_some() { all.push(switch("Battery and charging", i.power, |i| &mut i.power)) }
                all.push(switch("Headphones when they connect", i.ears, |i| &mut i.ears));
                all.push(switch("Keeps what you copy or drag onto it", i.shelf, |i| &mut i.shelf));
                all.extend(self.pill_items());
                all.push(Item::Group(signs::LYRICS, "Lyrics"));
                let words = |name, on: bool, f: fn(&mut crate::store::Words) -> &mut bool| Item::Switch { name, on, go: act(move |a| { let b = f(&mut a.st.lyrics); *b = !*b; a.isle.stale = true }) };
                let l = &self.st.lyrics;
                all.push(Item::Switch { name: "Lyrics beside the music", on: l.on, go: act(|a| a.lyrics_turn()) });
                if l.on {
                    all.push(Item::Choice { name: "From", names: crate::lyrics::NAMES.to_vec(), chosen: l.from.min(2) as usize, go: (0..3).map(|n| act(move |a| a.st.lyrics.from = n)).collect() });
                    all.push(words("The line of the moment in the small island", l.small, |l| &mut l.small));
                }
                all.push(Item::Note("They stand beside the cover in the island, in the player of the bar and on the music widget. They are looked up on the internet: the service learns the names of the songs you play.".into()));
                all.push(Item::Group(signs::TUNE, "How it behaves"));
                let mut pages = vec!["What is going on"];
                pages.extend(crate::isle::FIRST);
                all.push(Item::Chips { name: "It opens on", chosen: i.first as usize, go: (0..pages.len()).map(|n| act(move |a| a.st.isle.first = n as u8)).collect(), names: pages });
                all.push(switch("Open with a click", i.click, |i| &mut i.click));
                all.push(switch("Hide it until the pointer is at the top", i.shy, |i| &mut i.shy));
                all.push(Item::Range { name: "Stays open after you change the page", value: (i.stays - 0.3) / 4.7, text: format!("{:.1} s", i.stays), hue: false, set: set(|a, to| a.st.isle.stays = ((0.3 + 4.7 * to) * 10.0).round() / 10.0) });
                all.push(Item::End);
            }
            Page::Parts => {
                all.push(Item::Title("Arrange the bar".into()));
                all.push(Item::Note("Drag anything in the bar to a new place, or up and away to take it out. Drag one of these into it, or click it.".into()));
                let left: Vec<_> = Part::ALL.iter().filter(|p| !self.st.bar.has(**p) && (**p != Part::Battery || self.status.battery.is_some())).map(|p| { let part = *p; (part.sign(), part.name(), act(move |a| { a.st.bar.put(part); a.bar.arranged() })) }).collect();
                if !left.is_empty() { all.push(Item::Tiles(left)) }
                all.push(Item::Buttons(vec![
                    ("As it was made", false, act(|a| { a.st.bar.parts = crate::store::Bar::default().checked().parts; a.bar.arranged() })),
                    ("Done", true, act(|a| a.close_panel())),
                ]));
            }
            Page::Bar => {
                all.push(Item::Title("Bar".into()));
                if !self.st.bar.on {
                    all.push(Item::Group(signs::TUNE, "Bar"));
                    all.push(Item::Switch { name: "Yugen bar in place of the taskbar", on: false, go: act(|a| a.set_bar(true)) });
                    all.push(Item::Note("The taskbar of Windows is only hidden. It comes back when Yugen quits.".into()));
                    return all;
                }
                all.push(Item::Big { sign: signs::MOVE, name: "Arrange it and add more", more: "Drag parts around, add or remove them", go: act(|a| a.arrange_bar()) });
                let switch = |name, on: bool, f: fn(&mut crate::store::Bar) -> &mut bool| Item::Switch { name, on, go: act(move |a| { let b = f(&mut a.st.bar); *b = !*b; a.bar.stale = true }) };
                let range = |name, value: f32, (from, to): (f32, f32), f: fn(&mut crate::store::Bar) -> &mut f32| {
                    let text = if to > 1.0 { format!("{value:.0}") } else { percent(value) };
                    Item::Range { name, value: (value - from) / (to - from), text, hue: false, set: set(move |a, x| { let n = from + (to - from) * x; *f(&mut a.st.bar) = if to > 1.0 { n.round() } else { (n * 100.0).round() / 100.0 }; a.bar.stale = true }) }
                };
                let b = &self.st.bar;
                all.push(Item::Group(signs::TUNE, "Size and place"));
                all.push(Item::Choice { name: "Edge of the screen", names: vec!["Bottom", "Top", "Left", "Right"], chosen: Edge::ALL.iter().position(|e| *e == b.edge).unwrap_or(0), go: Edge::ALL.iter().map(|e| { let e = *e; act(move |a| a.move_bar(e)) }).collect() });
                all.push(range("Height", b.high, (44.0, 72.0), |b| &mut b.high));
                all.push(range("Distance from the edge", b.lift, (0.0, 24.0), |b| &mut b.lift));
                all.push(range("Length", b.long, (0.3, 1.0), |b| &mut b.long));
                all.push(Item::Group(signs::APPS, "Apps"));
                all.push(range("Size of the icons", b.icon, (18.0, 36.0), |b| &mut b.icon));
                all.push(range("Space between apps", b.slot, (40.0, 70.0), |b| &mut b.slot));
                all.push(switch("Pictures of open windows", b.previews, |b| &mut b.previews));
                if self.screens.len() > 1 { all.push(Item::Switch { name: "On every screen", on: b.every, go: act(|a| { a.st.bar.every = !a.st.bar.every; a.place_bar(); a.look_around() }) }) }
                all.push(Item::Switch { name: "Alt + Tab on glass", on: b.switch, go: act(|a| { a.st.bar.switch = !a.st.bar.switch; crate::hotkeys::switches(a.st.bar.switch) }) });
                all.push(switch("Dots below open apps", b.dots, |b| &mut b.dots));
                all.push(Item::Group(signs::MOVE, "How it behaves"));
                all.push(switch("Full width over a maximized window", b.grows, |b| &mut b.grows));
                all.push(switch("Hide it until the pointer is at the edge", b.hides, |b| &mut b.hides));
                if self.status.battery.is_some() && b.has(Part::Battery) {
                    all.push(Item::Group(signs::BATTERY, "Battery"));
                    all.push(switch("Number in the battery", b.percent, |b| &mut b.percent));
                    all.push(Item::Looks { name: "Colour of the battery", kind: Kinds::Cell, names: vec!["Accent", "White", "Green"], chosen: b.cell.min(2) as usize, go: (0..3).map(|i| act(move |a| { a.st.bar.cell = i; a.bar.stale = true })).collect() });
                }
                if b.has(Part::Clock) {
                    all.push(Item::Group(signs::CLOCK, "Clock"));
                    all.push(switch("Date", b.date, |b| &mut b.date));
                    all.push(switch("Seconds", b.seconds, |b| &mut b.seconds));
                }
                if b.has(Part::Music) {
                    all.push(Item::Group(signs::MUSIC, "Music"));
                    all.push(Item::Choice { name: "Sound behind the song", names: [&["Off"][..], &crate::wave::NAMES].concat(), chosen: b.wave.min(3) as usize, go: (0..4).map(|i| act(move |a| { a.st.bar.wave = i; (a.bar.stale, a.wave.stale) = (true, true) })).collect() });
                }
                if b.has(Part::Weather) {
                    all.push(Item::Group(signs::WEATHER, "Weather"));
                    all.push(row(signs::PLACE, "Place of the weather", self.st.place.as_ref().map_or("Choose", |p| p.name.split(',').next().unwrap_or("")), act(|a| a.open(Page::City(0)))));
                }
                all.push(Item::End);
            }
            Page::Quick => {
                let (loud, muted) = self.sound;
                all.push(Item::Slider { sign: if muted || loud < 0.005 { signs::MUTE } else if loud < 0.4 { signs::QUIET } else { signs::SOUND }, value: if muted { 0.0 } else { loud }, text: format!("{:.0}", if muted { 0.0 } else { loud * 100.0 }), set: set(|a, to| {
                    a.sound = (to, false);
                    a.bar.stale = true;
                    status::ask(Ask::Volume(to));
                }), tap: Some(act(|a| { a.sound.1 = !a.sound.1; a.bar.stale = true; status::ask(Ask::Mute(a.sound.1)) })), more: Some(act(|a| a.beside(Page::Mixer))) });
                let text = if self.dim > 0 { format!("-{}", self.dim) } else { self.status.light.unwrap_or(100).to_string() };
                all.push(Item::Slider { sign: if self.dim > 0 { signs::MOON } else { signs::SUN }, value: status::to_slider(self.status.light, self.dim), text, set: set(|a, at| {
                    a.slid = Some(Instant::now());
                    let (light, dim) = status::from_slider(a.status.light.is_some(), at);
                    if light != a.status.light { a.status.light = light; if let Some(l) = light { status::ask(Ask::Light(l)) } }
                    if dim != a.dim { a.dim = dim; status::ask(Ask::Dim(dim)) }
                }), tap: (self.dim > 0).then(|| act(|a| { a.dim = 0; status::ask(Ask::Dim(0)) })), more: None });
                let (sign, name) = match &self.status.net { Net::Cable => (signs::CABLE, "Network cable".to_string()), Net::Wifi(name, _) => (signs::WIFI, name.clone()), Net::None => (signs::WIFI, "Not connected".into()) };
                all.push(row(sign, &name, "Networks", act(|a| { a.close_panel(); index::open("ms-availablenetworks:") })));
                if let Some((left, plugged)) = self.status.battery { all.push(row(if plugged { signs::BOLT } else { signs::BATTERY }, &format!("{left}%"), if plugged { "Plugged in" } else { "On battery" }, act(|a| { a.close_panel(); index::open("ms-settings:batterysaver") }))) }
                all.push(row(signs::SETTINGS, "Sound settings", "", act(|a| { a.close_panel(); index::open("ms-settings:sound") })));
            }
            Page::Mixer => {
                all.push(Item::Back("Volume mixer".into(), Page::Quick));
                if self.mix.voices.is_empty() { all.push(Item::Note("No program plays sound".into())) }
                for v in &self.mix.voices {
                    let (one, two, on) = (v.exe.clone(), v.exe.clone(), !v.muted);
                    all.push(Item::Voice { exe: v.exe.clone(), name: v.name.clone(), value: if v.muted { 0.0 } else { v.loud }, muted: v.muted, set: set(move |a, to| {
                        for v in &mut a.mix.voices { if v.exe == one { (v.loud, v.muted) = (to, false) } }
                        mixer::ask(mixer::Ask::Loud(one.clone(), to));
                    }), tap: act(move |a| {
                        for v in &mut a.mix.voices { if v.exe == two { v.muted = on } }
                        mixer::ask(mixer::Ask::Mute(two.clone(), on));
                    }) });
                }
                if self.mix.outlets.len() > 1 {
                    all.push(Item::Say("Plays through".into()));
                    for o in &self.mix.outlets {
                        let id = o.id.clone();
                        all.push(row(if o.worn { signs::EARS } else { signs::SOUND }, &o.name, if o.used { "In use" } else { "" }, act(move |a| {
                            for o in &mut a.mix.outlets { o.used = o.id == id }
                            mixer::ask(mixer::Ask::Out(id.clone()));
                        })));
                    }
                }
            }
            Page::Music => all.push(if self.song.is_some() { Item::Player } else { Item::Note("Nothing is playing".into()) }),
            Page::Power => for (what, name, sign) in [(tasks::Off::Lock, "Lock", signs::LOCK), (tasks::Off::Sleep, "Sleep", signs::MOON), (tasks::Off::Restart, "Restart", signs::AGAIN), (tasks::Off::Down, "Shut down", signs::QUIT)] {
                all.push(row(sign, name, "", act(move |a| { a.close_panel(); a.after(300, act(move |_| tasks::power(what))) })));
            },
            Page::Hidden => match hidden::size() {
                Some((_, h)) => {
                    all.push(Item::Space(h as f32 / self.panel.scale));
                    for icon in self.panel.fresh.iter().flatten() { let one = icon.clone(); all.push(row("", &icon.name, "", act(move |a| a.press_icon(&one, false)))) }
                }
                None => match &self.panel.tray {
                    None => all.push(Item::Note("Looking for icons".into())),
                    Some(hidden::Found::Nothing) => all.push(Item::Note("No hidden icons".into())),
                    Some(hidden::Found::Icons(icons)) => for icon in icons { let one = icon.clone(); all.push(row("", &icon.name, "", act(move |a| a.press_icon(&one, false)))) },
                    Some(hidden::Found::Unread) => {
                        all.push(Item::Note("Windows did not let Yugen read the hidden icons.".into()));
                        all.push(row(signs::DESKTOP, "Show the Windows taskbar", "", act(|a| a.lend_taskbar())));
                    }
                },
            },
            Page::App => {
                let Some((app, wins, pinned)) = self.chosen_app() else { return all };
                let path = app.path.clone();
                all.push(row(signs::PLUS, if wins.is_empty() { "Open" } else { "New window" }, "", act(move |a| { a.close_panel(); index::open(&path) })));
                all.push(row(signs::PIN, if pinned { "Take out of the bar" } else { "Keep in the bar" }, "", act(move |a| { a.pin(!pinned); a.close_panel() })));
                if let (true, Some(w)) = (self.st.order.tiled(), wins.first()) {
                    let (free, all_of) = (self.st.order.free.contains(&crate::tile::program(*w)), wins.clone());
                    all.push(row(signs::LAYOUT, if free { "Put into the layout" } else { "Keep out of the layout" }, "", act(move |a| { a.tile_free(&all_of, !free); a.close_panel() })));
                }
                if !wins.is_empty() { all.push(row(signs::CLOSE, if wins.len() > 1 { "Close all windows" } else { "Close" }, "", act(move |a| { for w in &wins { tasks::close(*w) } a.close_panel() }))) }
            }
            Page::Hit => if let Some(hit) = &self.find.asked { self.deeds(hit, &mut all) },
            Page::Start => match self.start.chosen.clone() {
                Some(Chosen::App(app)) => {
                    let (here, bar) = (self.start_pinned(&app.path), self.st.pins.iter().flatten().any(|p| p.path == app.path));
                    self.deeds(&Hit::App(app.clone()), &mut all);
                    let (one, two) = (app.clone(), app);
                    all.push(row(signs::DRAWER, if here { "Take out of Start" } else { "Pin to Start" }, "", act(move |a| { a.start_pin(&one, !here); a.close_panel() })));
                    all.push(row(signs::PIN, if bar { "Take out of the bar" } else { "Keep in the bar" }, "", act(move |a| { a.pin_app(&two, !bar); a.close_panel() })));
                }
                Some(Chosen::File(f)) => self.deeds(&Hit::File(f), &mut all),
                Some(Chosen::Folder(i)) => {
                    all.push(row(signs::EDIT, "Rename", "", act(move |a| { a.close_panel(); a.start_rename(i) })));
                    all.push(row(signs::CLOSE, "Take the folder apart", "", act(move |a| { a.start_ungroup(i); a.close_panel() })));
                }
                None => {}
            },
            Page::Widget(id) => {
                let Some(w) = self.st.widget(id) else { return all };
                all.push(Item::Title(w.kind.name().into()));
                let whole = w.whole.unwrap_or_else(whole_day);
                let size = Item::Step { name: "Size of the words", value: format!("{}%", w.words), less: change(id, |w| w.words = (w.words - 10).max(80)), more: change(id, |w| w.words = (w.words + 10).min(150)) };
                match w.kind {
                    Kind::Focus => {
                        all.push(Item::Switch { name: "Clock", on: w.clock, go: change(id, |w| w.clock = !w.clock || !(w.date || w.task)) });
                        all.push(Item::Switch { name: "Date", on: w.date, go: change(id, |w| w.date = !w.date || !(w.clock || w.task)) });
                        all.push(Item::Switch { name: "The one task", on: w.task, go: change(id, |w| w.task = !w.task || !(w.clock || w.date)) });
                        if w.task { all.push(Item::Switch { name: "Other tasks below it", on: w.also, go: change(id, |w| w.also = !w.also) }) }
                        if w.clock {
                            all.push(Item::Choice { name: "Clock style", names: vec!["Classic", "Light", "Heavy"], chosen: w.face.min(2) as usize, go: (0..3).map(|i| change(id, move |w| w.face = i)).collect() });
                            all.push(Item::Switch { name: "24 hours", on: whole, go: change(id, move |w| w.whole = Some(!whole)) });
                        }
                        all.push(Item::Choice { name: "Side", names: vec!["Left", "Middle"], chosen: w.middle as usize, go: vec![change(id, |w| w.middle = false), change(id, |w| w.middle = true)] });
                        all.push(size);
                    }
                    Kind::Todo => {
                        all.push(Item::Switch { name: "Show the one task here too", on: w.one, go: change(id, |w| w.one = !w.one) });
                        all.push(Item::Switch { name: "Show how many there are", on: w.count, go: change(id, |w| w.count = !w.count) });
                        all.push(size);
                    }
                    Kind::Timer => {
                        const LENGTHS: [u16; 5] = [10, 15, 25, 45, 60];
                        let one = |many, at: u16, label| Reel { many, at: at as usize, say: |n| n.to_string(), label, round: true };
                        all.push(Item::Reels(vec![one(24, w.minutes / 60, "hours"), one(60, w.minutes % 60, "min")], Rc::new(move |a, nth, to| if let Some(w) = a.st.widget_mut(id) {
                            w.minutes = (if nth == 0 { to as u16 * 60 + w.minutes % 60 } else { w.minutes / 60 * 60 + to as u16 }).max(1);
                        })));
                        all.push(Item::Choice {
                            name: "Often used", names: vec!["10 min", "15 min", "25 min", "45 min", "1 h"], chosen: LENGTHS.iter().position(|l| *l == w.minutes).unwrap_or(usize::MAX),
                            go: LENGTHS.iter().map(|l| { let l = *l; change(id, move |w| w.minutes = l) }).collect(),
                        });
                    }
                    Kind::Water => all.push(Item::Step { name: "Glasses a day", value: w.goal.to_string(), less: change(id, |w| w.goal = (w.goal - 1).max(1)), more: change(id, |w| w.goal = (w.goal + 1).min(20)) }),
                    Kind::Weather => {
                        all.push(row("", "Place", w.place.as_ref().map_or("Choose", |p| p.name.split(',').next().unwrap_or("")), act(move |a| a.open(Page::City(id)))));
                        all.push(Item::Choice { name: "Temperature", names: vec!["Celsius", "Fahrenheit"], chosen: w.fahrenheit as usize, go: vec![change(id, |w| w.fahrenheit = false), change(id, |w| w.fahrenheit = true)] });
                        all.push(Item::Switch { name: "Next hours", on: w.hours, go: change(id, |w| w.hours = !w.hours) });
                        all.push(Item::Switch { name: "Next days", on: w.days, go: change(id, |w| w.days = !w.days) });
                        all.push(Item::Switch { name: "24 hours", on: whole, go: change(id, move |w| w.whole = Some(!whole)) });
                        all.push(Item::Note("Make the widget larger to see hours and days.".into()));
                    }
                    Kind::Clock => {
                        all.push(Item::Chips { name: "Style", names: more::CLOCKS.to_vec(), chosen: w.face as usize, go: (0..more::CLOCKS.len()).map(|i| change(id, move |w| w.face = i as u8)).collect() });
                        all.push(Item::Switch { name: "Date", on: w.date, go: change(id, |w| w.date = !w.date) });
                        all.push(Item::Switch { name: "Seconds", on: w.seconds, go: change(id, |w| w.seconds = !w.seconds) });
                        all.push(Item::Switch { name: "24 hours", on: whole, go: change(id, move |w| w.whole = Some(!whole)) });
                        all.push(Item::Choice { name: "Side", names: vec!["Left", "Middle"], chosen: w.middle as usize, go: vec![change(id, |w| w.middle = false), change(id, |w| w.middle = true)] });
                    }
                    Kind::Calendar => {
                        all.push(self.agenda_row());
                        all.push(Item::Note("The arrows show other months, a click on the name of the month brings back this one.".into()));
                    }
                    Kind::Note => {
                        all.push(row(signs::EDIT, "Write", "", act(move |a| a.open(Page::Note(id)))));
                        all.push(Item::Choice { name: "Side", names: vec!["Left", "Middle"], chosen: w.middle as usize, go: vec![change(id, |w| w.middle = false), change(id, |w| w.middle = true)] });
                        all.push(size);
                    }
                    Kind::Countdown => {
                        all.push(Item::Field { slot: 0, hint: "What are you waiting for?" });
                        let now = day::local();
                        let (y, m, d) = day::parse(&w.day).unwrap_or((now.wYear as i32, now.wMonth as i32, now.wDay as i32));
                        let to = move |y: i32, m: i32, d: i32| change(id, move |w| { let (y, m) = day::month(y, m, 0); w.day = format!("{:04}-{m:02}-{:02}", y.clamp(1970, 2200), d.clamp(1, day::length(y, m))) });
                        all.push(Item::Reels(vec![
                            Reel { many: day::length(y, m) as usize, at: d as usize - 1, say: |n| (n + 1).to_string(), label: "", round: true },
                            Reel { many: 12, at: m as usize - 1, say: |n| day::MONTHS[n].into(), label: "", round: true },
                            Reel { many: 231, at: (y - 1970).clamp(0, 230) as usize, say: |n| (n + 1970).to_string(), label: "", round: false },
                        ], Rc::new(move |a, nth, n| { let n = n as i32; let go = match nth { 0 => to(y, m, n + 1), 1 => to(y, n + 1, d), _ => to(n + 1970, m, d) }; go(a) })));
                    }
                    Kind::Routine => all.push(row(signs::EDIT, "Change the steps", "", act(move |a| a.open(Page::Routine(id))))),
                    Kind::Done => all.push(row(signs::AGAIN, "Clear the list", "", act(|a| a.st.done.clear()))),
                    Kind::Photo => all.push(row(signs::PHOTO, if w.picture.is_empty() { "Choose a picture" } else { "Another picture" }, "", act(move |a| a.pick_photo(id)))),
                    Kind::Music => {
                        let on = w.lyrics && self.st.lyrics.on;
                        all.push(Item::Switch { name: "Lyrics", on, go: act(move |a| {
                            if let Some(w) = a.st.widget_mut(id) { w.lyrics = !on }
                            if !on && !a.st.lyrics.on { a.lyrics_turn() }
                        }) });
                        all.push(Item::Note(if w.w < 140.0 || w.h < 140.0 { "The lyrics have room from two rows on. Make the widget higher to see them." } else { "The names of the songs you play are sent to the service that knows the lyrics." }.into()));
                    }
                    Kind::System => {
                        let mut one = |name, on, f: fn(&mut Widget)| all.push(Item::Switch { name, on, go: change(id, f) });
                        one("Processor", w.cpu, |w| w.cpu = !w.cpu);
                        one("Graphics card", w.gpu, |w| w.gpu = !w.gpu);
                        one("Memory", w.memory, |w| w.memory = !w.memory);
                        one("Disk", w.disk, |w| w.disk = !w.disk);
                        if self.status.battery.is_some() { one("Battery", w.battery, |w| w.battery = !w.battery) }
                        one("Download", w.down, |w| w.down = !w.down);
                        one("Upload", w.up, |w| w.up = !w.up);
                        one("Moving rings", w.flows, |w| w.flows = !w.flows);
                        all.push(Item::Note("The rings glide to each new number. Without that they jump, which takes less power.".into()));
                    }
                    Kind::Apps => {
                        all.push(row(signs::APPS, "Choose the apps", "", act(move |a| a.open(Page::Apps(id)))));
                        all.push(Item::Switch { name: "Names below the icons", on: w.names, go: change(id, |w| w.names = !w.names) });
                    }
                    Kind::Search => {}
                    Kind::Waves => {
                        all.push(Item::Choice { name: "Looks like", names: crate::wave::NAMES.to_vec(), chosen: w.face.min(2) as usize, go: (0..3).map(|i| act(move |a| { if let Some(w) = a.st.widget_mut(id) { w.face = i } a.wave.stale = true })).collect() });
                        all.push(Item::Note("Moves with whatever the computer plays. It rests in silence and in game mode.".into()));
                    }
                }
                all.push(row(signs::PALETTE, "Glass and colours", "", act(move |a| a.open(Page::Dress(id)))));
                all.push(Item::Buttons(vec![("Remove", false, act(move |a| { a.remove(id); a.close_panel() })), ("Done", true, act(|a| a.close_panel()))]));
            }
            Page::Dress(id) => {
                let Some(w) = self.st.widget(id) else { return all };
                all.push(Item::Back(w.kind.name().into(), Page::Widget(id)));
                all.push(Item::Choice { name: "Glass", names: vec!["Like all", "Clear", "Frosted", "Material", "None"], chosen: [0, 1, 2, 4, 3][w.glass.min(4) as usize], go: [0, 1, 2, 4, 3].map(|i| change(id, move |w| w.glass = i)).into() });
                if w.glass != 3 {
                    all.push(Item::Swatches { name: "Tint", none: None, chosen: w.tint, set: Rc::new(move |a, c| if let Some(w) = a.st.widget_mut(id) { w.tint = c }) });
                    all.push(Item::Range { name: "Any other colour", value: w.tint.map_or(-1.0, wheel), text: String::new(), hue: true, set: set(move |a, to| if let Some(w) = a.st.widget_mut(id) { w.tint = Some(hue(to.min(0.999))) }) });
                    if w.tint.is_some() { all.push(Item::Range { name: "Strength of the tint", value: w.strong as f32 / 90.0, text: format!("{}%", w.strong), hue: false, set: set(move |a, to| if let Some(w) = a.st.widget_mut(id) { w.strong = (to * 90.0) as u8 }) }) }
                    all.push(Item::Range { name: "Darkness", value: w.dark as f32 / 80.0, text: format!("{}%", w.dark), hue: false, set: set(move |a, to| if let Some(w) = a.st.widget_mut(id) { w.dark = (to * 80.0) as u8 }) });
                }
                let round = w.round.map_or(self.st.look.round, |r| r as f32 / 100.0);
                all.push(Item::Range { name: "Round corners", value: round, text: if w.round.is_none() { "Like all".into() } else { percent(round) }, hue: false, set: set(move |a, to| if let Some(w) = a.st.widget_mut(id) { w.round = Some((to * 100.0) as u8) }) });
                all.push(Item::Choice { name: "Words", names: vec!["White", "Accent", "Black"], chosen: w.ink.min(2) as usize, go: (0..3).map(|i| change(id, move |w| w.ink = i)).collect() });
                if w.kind.grows() { all.push(Item::Step { name: "Size of everything on it", value: format!("{}%", w.words), less: change(id, |w| w.words = (w.words - 10).max(70)), more: change(id, |w| w.words = (w.words + 10).min(160)) }) }
                all.push(Item::Buttons(vec![
                    ("Like all others", false, change(id, |w| { let d = Widget::default(); (w.glass, w.tint, w.strong, w.dark, w.round, w.ink) = (d.glass, d.tint, d.strong, d.dark, d.round, d.ink) })),
                    ("Done", true, act(|a| a.close_panel())),
                ]));
            }
            Page::Note(_) => {
                all.push(Item::Area { slot: 0, hint: "Write something" });
                all.push(Item::Buttons(vec![("Done", true, act(|a| a.close_panel()))]));
            }
            Page::Routine(id) => {
                let Some(w) = self.st.widget(id) else { return all };
                all.push(Item::Title("Every day".into()));
                all.push(Item::Field { slot: 0, hint: "Name, such as Morning" });
                for (i, step) in w.steps.iter().enumerate() { all.push(row(signs::CLOSE, step, "", change(id, move |w| { if i < w.steps.len() { w.steps.remove(i); } }))) }
                all.push(Item::Field { slot: 1, hint: "Next step" });
                all.push(Item::Buttons(vec![("Done", true, act(|a| { a.add_daily(); a.close_panel() }))]));
            }
            Page::Apps(id) => {
                let Some(w) = self.st.widget(id) else { return all };
                all.push(Item::Title("Apps".into()));
                for (i, app) in w.apps.iter().enumerate() { all.push(row(signs::CLOSE, &app.name, "", change(id, move |w| { if i < w.apps.len() { w.apps.remove(i); } }))) }
                all.push(Item::Field { slot: 0, hint: "Find an app" });
                for app in self.found_apps(id) { let name = app.name.clone(); all.push(row(signs::PLUS, &name, "", act(move |a| a.add_app(id, &app)))) }
                all.push(Item::Buttons(vec![("Done", true, act(|a| a.close_panel()))]));
            }
            Page::Task(at) => {
                all.push(Item::Title(match at { Some(0) => "The one thing", Some(_) => "Task", None if self.st.tasks.is_empty() => "The one thing", None => "New task" }.into()));
                all.push(Item::Field { slot: 0, hint: "What is it?" });
                for (i, step) in self.panel.draft.steps.iter().enumerate() {
                    all.push(row(signs::CLOSE, step, "", act(move |a| { a.panel.draft.steps.remove(i); a.panel.stale = true })));
                }
                all.push(Item::Field { slot: 1, hint: if self.panel.draft.steps.is_empty() { "Split it into small steps" } else { "Next small step" } });
                let save = act(|a: &mut App| { a.keep_task(); a.close_panel() });
                all.push(Item::Buttons(match at {
                    Some(i) => vec![("Delete", false, act(move |a| { if i < a.st.tasks.len() { a.st.tasks.remove(i); } a.close_panel() })), ("Save", true, save)],
                    None => vec![("Cancel", false, act(|a| a.close_panel())), ("Add", true, save)],
                }));
            }
            Page::Agenda => all = self.agenda_items(),
            Page::City(id) => {
                all.push(Item::Title("Weather for".into()));
                all.push(Item::Field { slot: 0, hint: "City" });
                for place in &self.panel.cities {
                    let (city, more) = place.name.split_once(", ").unwrap_or((&place.name, ""));
                    let place = place.clone();
                    all.push(row(signs::PLACE, city, more, act(move |a| { if id == 0 { a.st.place = Some(place.clone()) } else if let Some(w) = a.st.widget_mut(id) { w.place = Some(place.clone()) } a.close_panel() })));
                }
                all.push(Item::Note(if !self.panel.said.is_empty() { self.panel.said.clone() } else { "The name is looked up at Open-Meteo.com, and only the place you choose is asked about.".into() }));
            }
        }
        all
    }

    fn wide(&self) -> f32 { match self.panel.page { Some(Page::Hidden) => hidden::size().map_or(if matches!(self.panel.tray, Some(hidden::Found::Icons(_) | hidden::Found::Unread)) { 290.0 } else { 190.0 }, |s| (s.0 as f32 / self.panel.scale + 20.0).max(if self.panel.fresh.as_ref().is_some_and(|f| !f.is_empty()) { NAMES } else { 60.0 })), Some(Page::Menu(_) | Page::Land) => 290.0, Some(Page::Add) => 400.0, Some(Page::App | Page::Start) => 270.0, Some(Page::Quick | Page::Mixer) => 370.0, Some(Page::Music) => self.song.as_ref().map_or(380.0, |s| crate::player::size(s, self.worded()).0), Some(Page::Power) => 230.0,
        Some(page) if large(page) => { let w = self.screen_at(self.panel.anchor.0, self.panel.anchor.1).work; ((w.right - w.left) as f32 / self.panel.scale - 28.0).min(780.0) }
        _ => 440.0,
    } }

    /// How wide the list at the side is, where what is on the page begins, and how wide that is.
    fn sides(&self) -> (f32, f32, f32) {
        let wide = self.wide();
        if !self.panel.page.is_some_and(large) { return (0.0, PAD, wide - 2.0 * PAD) }
        let rail = if wide < 640.0 { 70.0 } else { 222.0 };
        (rail, rail + 26.0, wide - rail - 56.0)
    }

    /// How high the main screen is for its width.
    fn shape(&self) -> f32 { let a = self.screen_named("").area; ((a.bottom - a.top) as f32 / (a.right - a.left).max(1) as f32).clamp(0.3, 1.2) }

    /// Apps that fit what was typed, without those that were chosen already.
    fn found_apps(&self, id: u32) -> Vec<index::App> {
        let typed = self.panel.fields[0].text.trim().to_lowercase();
        let there = self.st.widget(id).map_or(&[][..], |w| &w.apps);
        let mut all: Vec<_> = self.find.apps.iter().filter(|a| a.name.to_lowercase().contains(&typed) && !there.iter().any(|t| t.path == a.path)).collect();
        // Those that begin with it stand first, then the ones that are used most.
        all.sort_by_key(|a| (!a.name.to_lowercase().starts_with(&typed), u32::MAX - self.st.uses(&a.path), a.name.to_lowercase()));
        all.into_iter().take(6).cloned().collect()
    }

    fn add_app(&mut self, id: u32, app: &index::App) {
        if let Some(w) = self.st.widget_mut(id) { if w.apps.len() < 24 { w.apps.push(app.clone()) } }
        self.panel.fields[0] = Field::default();
        self.panel.slot = Some(0);
        self.panel.awake();
    }

    fn add_daily(&mut self) {
        let Some(Page::Routine(id)) = self.panel.page else { return };
        let step = std::mem::take(&mut self.panel.fields[1]).text.trim().to_string();
        if let Some(w) = self.st.widget_mut(id) { if !step.is_empty() && !w.steps.contains(&step) { w.steps.push(step) } }
        self.panel.awake();
    }

    fn keep_scene(&mut self) {
        let name = self.panel.fields[0].text.trim().to_string();
        if name.is_empty() { self.panel.said = "It needs a name.".into(); return self.panel.awake() }
        self.scene_keep(&name);
        if !self.st.scenes.iter().any(|s| s.name == name) { self.panel.said = "No window is open right now.".into(); return self.panel.awake() }
        self.open(Page::Windows);
    }

    fn keep_setup(&mut self) {
        let name = self.panel.fields[0].text.trim().to_string();
        if name.is_empty() || name == sets::BEFORE {
            self.panel.said = "It needs a name of its own.".into();
            return self.panel.awake();
        }
        self.sets_keep(&name);
        self.open(Page::Setups);
    }

    /// How much of what belongs to tiling is unfolded.
    fn folded(&self) -> bool { !self.st.order.tiled() && self.panel.fold.at < 0.01 }

    /// How high each item is right now. What unfolds opens from the top, one after the other.
    fn highs(&self, items: &[Item]) -> Vec<f32> {
        let mut all: Vec<f32> = items.iter().map(|i| self.tall(i)).collect();
        let far = self.panel.fold.at;
        if far > 0.999 && !self.panel.fold.moving() { return all }
        let mut ends = items.iter().enumerate().filter(|i| matches!(i.1, Item::Fold)).map(|i| i.0);
        if let (Some(a), Some(b)) = (ends.next(), ends.next()) {
            // What lies further down than can be seen does not take part.
            let mut room = far.max(0.0) * all[a..b].iter().sum::<f32>().min(640.0);
            for h in &mut all[a..b] { *h = h.min(room); room -= *h }
        }
        all
    }

    /// Whether the player has words to show.
    fn worded(&self) -> bool { self.st.lyrics.on && !self.lyrics.lines.is_empty() }

    /// How high an item is.
    fn tall(&self, item: &Item) -> f32 {
        let w = self.sides().2;
        match item {
            Item::Group(..) => 50.0,
            Item::End => 14.0,
            Item::Looks { .. } => 26.0 + LOOK + 28.0 + 10.0,
            Item::Ways => (w - 12.0) / 2.0 * DESK + 54.0,
            Item::Layouts => (w - 30.0) / 4.0 * DESK + 40.0,
            Item::Fold => 0.0,
            Item::Inks => 2.0 * ((w - 20.0) / 3.0 * 0.5625 + 32.0) + 6.0,
            Item::Title(_) | Item::Back(..) => NAME.high() + 14.0,
            Item::Range { .. } => 24.0 + slider::TALL,
            Item::Big { .. } => 84.0,
            Item::Link { .. } => 40.0,
            Item::Tip { more, .. } => (BODY.high() + self.gpu.measure(more, SMALL, w - 58.0, 3).1 + 18.0).max(62.0),
            Item::Dots(..) => 26.0,
            Item::Swatches { .. } => 66.0,
            Item::Tiles(all) => all.len().div_ceil(3) as f32 * 84.0 + 6.0,
            Item::Chips { names, .. } => 26.0 + names.len().div_ceil(4) as f32 * 46.0 + 6.0,
            Item::Pictures(all) => all.len().div_ceil(3) as f32 * ((w - 20.0) / 3.0 * 0.5625 + 32.0) + 6.0,
            Item::Show { .. } => w * self.shape() + 58.0,
            Item::Face { .. } => 46.0,
            Item::Area { slot, .. } => (self.gpu.measure(&(self.panel.fields[*slot].text.clone() + "|"), LARGE.size(19.0), w - 40.0, 400).1 + 36.0).max(200.0) + 8.0,
            Item::Note(text) => self.gpu.measure(text, SMALL, w, 4).1 + 12.0,
            Item::Say(text) => self.gpu.measure(text, BODY, w, 6).1 + 14.0,
            Item::Slider { .. } => slider::TALL + 12.0,
            Item::Voice { .. } => 22.0 + slider::TALL,
            Item::Space(h) => *h,
            Item::Line => 13.0,
            Item::Player => self.song.as_ref().map_or(60.0, |s| crate::player::size(s, self.worded()).1) - 20.0,
            Item::Row { .. } | Item::Switch { .. } | Item::Step { .. } => 46.0,
            Item::Choice { .. } => 26.0 + 46.0 + 10.0,
            Item::Reels(..) => wheel::TALL + 14.0,
            Item::Field { .. } => 62.0,
            Item::Buttons(_) => 64.0,
        }
    }

    /// Puts the window where the page has room.
    fn fit(&mut self, work: RECT, fresh: bool) {
        let wide = self.wide();
        let menu = self.panel.page.is_some_and(menu);
        let edge = if menu { 10.0 } else { PAD };
        let big = self.panel.page.is_some_and(large);
        let tall: f32 = if big { HEAD + self.highs(&self.items()).iter().skip(1).sum::<f32>() + PAD } else { self.highs(&self.items()).iter().sum::<f32>() + 2.0 * edge };
        let beside = match self.panel.page { Some(Page::Widget(id) | Page::Dress(id) | Page::Note(id) | Page::Routine(id) | Page::Apps(id)) => self.desk.place_of(id), _ => None };
        // The way on through the welcome is never below the edge of a low screen.
        if matches!(self.panel.page, Some(Page::Hello(_))) {
            let scale = self.screen_at(work.left, work.top).scale;
            self.panel.scale = scale.min((work.bottom - work.top) as f32 * 0.9 / tall).max(scale * 0.7);
        }
        let p = &mut self.panel;
        let s = p.scale;
        let (ww, wh) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
        p.tall = tall;
        let (w, h) = ((wide * s).round(), (if big { 680.0 } else { tall } * s).min(wh * 0.9).round());
        let gap = 14.0 * s;
        let (ax, ay, at) = p.anchor;
        let (x, y) = if let Some(b) = beside {
            (if b.right() + gap + w <= work.right as f32 { b.right() + gap } else { b.x - gap - w }, b.y)
        } else if let Some((edge, front, home)) = p.leans {
            let r = edge.front(front, home, w, h, rect(work.left as f32, work.top as f32, ww, wh), gap);
            (r.x, r.y)
        } else if at {
            // A menu opens away from the edge it is next to. The player grows to both sides when words come.
            (if p.page == Some(Page::Music) { ax as f32 + PLAYER * s - w / 2.0 } else { ax as f32 }, if ay as f32 + h > work.bottom as f32 { ay as f32 - h } else { ay as f32 })
        } else { (work.left as f32 + (ww - w) / 2.0, if fresh { work.top as f32 + (wh - h) / 2.0 } else { p.area.y }) };
        let x = x.clamp(work.left as f32 + gap, (work.right as f32 - w - gap).max(work.left as f32 + gap)).round();
        let y = y.clamp(work.top as f32 + gap, (work.bottom as f32 - h - gap).max(work.top as f32 + gap)).round();
        let area = rect(x, y, w, h);
        if area != p.area {
            p.area = area;
            p.stale = true;
            // While something unfolds, the glass is exactly as far as that is.
            if p.up.goal > 0.0 && p.fold.moving() && p.drop.left() < 1.0 { p.drop.jump(area); p.stage.stale = true } else if p.up.goal > 0.0 { p.drop.go(area) }
        }
        let most = (tall - h / s).max(0.0);
        if p.scroll.goal > most { p.scroll.goal = most }
    }

    pub fn panel_frame(&mut self, seconds: f32) -> bool {
        if self.panel.page.is_none() { return false }
        self.panel.round = self.st.look.round;
        let moved = self.panel.up.step(seconds) | self.panel.show.step(seconds);
        let running = self.panel.drop.step(seconds);
        let pressed = self.panel.pressed.step(seconds);
        let mut flowing = false;
        for f in self.panel.flows.values_mut() { flowing |= f.step(seconds) }
        for d in self.panel.drops.values_mut() { flowing |= d.step(seconds) }
        if self.panel.page == Some(Page::Music) {
            flowing |= self.tune.step(seconds) | self.panel.stand.step(seconds);
            let seen = self.panel.show.at > 0.1 && !self.panel.zones.is_empty();
            self.panel.stand.follow(&self.lyrics, self.song.as_ref().filter(|_| self.st.lyrics.on), seen);
            flowing |= self.panel.stand.line.moving() || self.panel.stand.how.moving();
        }
        for g in self.panel.gliders.values_mut() { flowing |= g.step(seconds) }
        for w in self.panel.wheels.values_mut() { flowing |= w.step(seconds) }
        let rolls = self.panel.scroll.step(seconds);
        flowing |= self.panel.shelf.step(seconds) | rolls;
        let leaves = self.panel.away.step(seconds);
        // What belongs to tiling comes down once that is chosen.
        self.panel.fold.goal = self.st.order.tiled() as u8 as f32;
        if !matches!(self.panel.page, Some(Page::Windows | Page::Hello(4))) || self.panel.came == 0.0 { let goal = self.panel.fold.goal; self.panel.fold.jump(goal) }
        flowing |= self.panel.fold.step(seconds);
        // The small desktops live as long as they can be seen.
        if matches!(self.panel.page, Some(Page::Windows | Page::Hello(4))) && self.panel.up.goal > 0.0 {
            match crate::tile::show_rests() {
                None => flowing = true,
                Some(ms) => if !self.panel.beats { self.panel.beats = true; self.after(ms, act(|a| { a.panel.beats = false; a.panel.stale = true })) },
            }
        }
        if self.panel.came < COMES { self.panel.came = if MOVES.get() { self.panel.came + seconds } else { COMES }; flowing = true }
        if self.panel.up.goal == 0.0 && self.panel.up.at < 0.02 && self.panel.drop.left() < 4.0 && self.carries.is_none() {
            self.panel.page = None;
            self.panel.up.jump(0.0);
            self.panel.zones.clear();
            self.panel.from_bar = false;
            self.bar.stale = true;
            for l in [&mut self.panel.glass, &mut self.panel.old, &mut self.panel.layer].into_iter().flatten() { l.clear() }
            self.gpu.rest();
            unsafe { let _ = ShowWindow(self.panel.window, SW_HIDE); }
            return false;
        }
        let mut fresh = false;
        if self.panel.stale || pressed || flowing {
            self.panel.stale = false;
            fresh = true;
            let work = self.screen_at(self.panel.area.x as i32 + 1, self.panel.area.y as i32 + 1).work;
            if self.panel.up.goal > 0.0 { self.fit(work, false) }
            self.draw_panel();
            // What lies under the pointer changes while the page moves below it.
            let p = &mut self.panel;
            if rolls && p.press.is_none() && p.slide.is_none() && p.mouse.0 >= 0.0 { let over = p.over(p.mouse.0, p.mouse.1); if over != p.hover { p.hover = over; p.stale = true } }
        }
        let rail = self.sides().0;
        if let Some(l) = &self.panel.old {
            let p = &self.panel;
            let (s, by) = (p.scale, p.away.at.clamp(0.0, 1.0));
            if by > 0.01 {
                l.put(p.area.x - p.stage.screen.x, p.area.y - p.stage.screen.y);
                l.clip(Some(rect(rail * s, HEAD * s, p.area.w - rail * s, p.area.h - HEAD * s)));
                l.scale(0.9 + 0.1 * by, 0.94 + 0.06 * by, p.from.0 * s, p.from.1 * s);
            }
            l.fade(&self.gpu, if by > 0.01 { by * by } else { 0.0 });
        }
        if fresh && (running || moved || self.panel.page == Some(Page::Music)) || running || moved || fresh && self.panel.stage.span.w < 2.0 || self.panel.stage.stale { self.draw_glass() }
        let p = &self.panel;
        if let Some(l) = &p.layer {
            p.drop.carry(l, p.area, p.stage.screen, running);
            // The words come once the glass has room for them, and go before it leaves.
            let room = (1.0 - p.drop.left() / (90.0 * p.scale)).clamp(0.0, 1.0);
            l.fade(&self.gpu, if p.up.goal > 0.0 { (p.show.at * 1.5 - 0.3).clamp(0.0, 1.0) * room } else { p.show.at * 1.4 - 0.5 });
        }
        if running && self.panel.from_bar { self.bar.stale = true }
        let p = &mut self.panel;
        let part = if running { p.stage.span } else { p.area };
        p.stage.cut(p.window, part);
        moved | pressed | flowing | running | leaves
    }

    fn draw_glass(&mut self) {
        let bar = { let b = self.bar_of(self.panel.of); (b.body(), b.edge) };
        let App { panel: p, gpu, scene, behind, tune, .. } = self;
        let scene = seen(behind, scene, Who::Panel);
        let body = p.glass_now();
        let music = p.page == Some(Page::Music);
        let how = crate::player::strength(scene.look.glass) * p.up.at.clamp(0.0, 1.0);
        let Some(layer) = &mut p.glass else { return };
        p.stage.draw(gpu, scene, layer, p.scale, &p.drop, p.area, body, p.from_bar.then_some(bar), if music { tune.over(how) } else { None });
        layer.fade(gpu, if p.from_bar { 1.0 } else { p.up.at * 5.0 });
    }

    /// The hidden icons appear on the glass once it is there. A click anywhere else closes both.
    fn watch_hidden(&mut self, turn: u32) {
        self.after(60, act(move |a| {
            if a.panel.shown() != Some(Page::Hidden) { return }
            let p = &a.panel;
            // After a restart Explorer has not laid out its list yet.
            let laid = hidden::laid();
            if turn == 0 { hidden::fresh() }
            if !laid { match turn { 0 => { hidden::lay(false); hidden::look() } 12 => hidden::lay(true), _ => {} } }
            // Whatever takes the place of the list needs no watching.
            if a.panel.tray.is_some() && !laid { return a.keep_hidden() }
            if !laid { return if turn < 100 { a.watch_hidden(turn + 1) } else { a.panel.found(hidden::Found::Unread) } }
            // The glass takes the size of the list first.
            let room = a.wide() * p.scale;
            if a.panel.fresh.is_none() && turn < 20 { return a.watch_hidden(turn + 1) }
            if p.drop.left() > 3.0 || (p.area.w - room).abs() > 3.0 { a.panel.stale = true; if turn < 160 { return a.watch_hidden(turn + 1) } }
            let p = &a.panel;
            // Names below it make the glass wider than the list.
            let at = (p.area.x + (p.area.w - hidden::size().map_or(0.0, |s| s.0 as f32)) / 2.0, p.area.y + 10.0 * p.scale);
            hidden::show(Some((at.0 as i32, at.1 as i32)));
            // Presses from before don't count.
            unsafe { for k in [VK_LBUTTON, VK_RBUTTON] { GetAsyncKeyState(k.0 as i32); } }
            a.keep_hidden();
        }));
    }

    fn keep_hidden(&mut self) {
        self.after(80, act(|a| {
            if a.panel.shown() != Some(Page::Hidden) { return }
            let mut at = POINT::default();
            let pressed = unsafe { let _ = GetCursorPos(&mut at); [VK_LBUTTON, VK_RBUTTON, VK_ESCAPE].iter().any(|k| GetAsyncKeyState(k.0 as i32) != 0) };
            let inside = a.panel.area.has(at.x as f32, at.y as f32);
            if pressed && !inside && crate::pretended().is_empty() || a.panel.tray.is_none() && !hidden::shown() && !(pressed && inside) { a.close_panel() } else { a.keep_hidden() }
        }));
    }

    fn press_icon(&mut self, icon: &hidden::Icon, right: bool) {
        self.close_panel();
        // Its menu closes at once when something else comes to the front after it.
        let icon = icon.clone();
        self.after(120, act(move |_| hidden::press(&icon, right)));
    }

    /// Shows the taskbar of Windows until the pointer has been away from it for a while.
    fn lend_taskbar(&mut self) {
        self.close_panel();
        hidden::lend(true);
        self.watch_lent(-8);
    }

    fn watch_lent(&mut self, away: i32) {
        self.after(250, act(move |a| {
            if !hidden::LENT.load(std::sync::atomic::Ordering::Relaxed) { return }
            if away > 10 { hidden::lend(false) } else { a.watch_lent(if hidden::on_lent() { 0 } else { away + 1 }) }
        }));
    }

    fn draw_panel(&mut self) {
        let items = self.items();
        let highs: Vec<f32> = self.highs(&items);
        let whole: Vec<f32> = items.iter().map(|i| self.tall(i)).collect();
        let menu = self.panel.page.is_some_and(menu);
        let shape = self.shape();
        let tall_screen = { let a = self.screen_named("").area; (a.bottom - a.top) as f32 / (a.right - a.left).max(1) as f32 };
        let heard = self.heard();
        let (rail, left, room) = self.sides();
        let big = rail > 0.0;
        let found = big && self.panel.fields.first().is_some_and(|f| !f.text.trim().is_empty());
        let App { panel, gpu, scene, sets, song, desk, tune, lyrics, st, ink, .. } = self;
        let Panel { layer, area, scale, zones, slots, slides, faces, gliders, tiles, wheels, turns, paper, hover, press, pressed, focus, flows, drops, scroll, fields, slot, blink, shelf, from, came, was, fixed, page, stand, .. } = panel;
        let Some(layer) = layer else { return };
        // Switches and choices flow to where they are now.
        for (i, item) in items.iter().enumerate() {
            if let Item::Slider { value, .. } | Item::Range { value, .. } | Item::Voice { value, .. } = item { gliders.entry(i).or_insert_with(|| Glider::new(value.clamp(0.0, 1.0))).follow(*value) }
            if let Item::Reels(all, _) = item { for (n, r) in all.iter().enumerate() { wheels.entry((i, n)).or_insert_with(|| Wheel::new(r.at)).follow(r.at, r.many, r.round) } }
            if let Item::Player = item { gliders.entry(i).or_insert_with(|| Glider::new(heard)).follow(heard) }
            let to = match item {
                Item::Switch { on, .. } => *on as usize as f32,
                Item::Choice { chosen, names, .. } => {
                    let one = *chosen < names.len();
                    let drop = drops.entry(i).or_insert_with(|| Spring::new(one as u8 as f32, SWIFT));
                    drop.goal = one as u8 as f32;
                    // It goes where it stands, and comes back where it belongs, without crossing the names between.
                    if !one { flows.entry(i).or_insert_with(|| Flow::new(0.0)); continue }
                    if drop.at < 0.3 { if let Some(f) = flows.get_mut(&i) { f.jump(*chosen as f32) } }
                    *chosen as f32
                }
                _ => continue,
            };
            flows.entry(i).or_insert_with(|| Flow::new(to)).go(to);
        }
        let (w, h) = (area.w / *scale, area.h / *scale);
        let accent = scene.accent;
        let (hover, press, focus, at) = (*hover, press.map(|i| (i, pressed.at)), *focus, (scroll.at * *scale).round() / *scale);
        let (from, came) = (*from, *came);
        slots.clear();
        slides.clear();
        turns.clear();
        tiles.clear();
        let mut made = Vec::new();
        let _ = gpu.paint(layer, area.w as u32, area.h as u32, (area.x, area.y), *scale, scene, |p| {
            let all = rect(0.0, 0.0, w, h);
            p.clipped(all.inset(1.0), |p| {
                let mut ui = Ui { p, zones: Vec::new(), hover, press, focus, accent };
                let edge = if menu { 10.0 } else { PAD };
                let wide = room;
                let mut y = edge - at;
                if big {
                    side(&mut ui, (w, h, rail), shelf, if found { None } else { *page }, &fields[0], *slot == Some(0), blink.0, slots);
                    match &items[0] {
                        Item::Back(text, to) => {
                            let to = *to;
                            ui.bare(rect(left - 12.0, 20.0, 38.0, 38.0), signs::LEFT, act(move |a| a.open(to)));
                            ui.p.text(text, left + 30.0, 22.0, wide - 80.0, NAME, white(1.0), Side::Left, 1);
                        }
                        Item::Title(text) => {
                            // One name rises while the next one comes from below.
                            let s = after(came, (0.78, 300.0));
                            let gone = (1.0 - came * 9.0).clamp(0.0, 1.0);
                            if gone > 0.0 && !was.is_empty() { ui.p.text(was, left - 8.0, 22.0 - (1.0 - gone) * 12.0, wide - 40.0, NAME, white(gone), Side::Left, 1); }
                            ui.p.text(text, left - 8.0, 22.0 + (1.0 - s) * 16.0, wide - 40.0, NAME, white(((s - 0.2) * 1.4).clamp(0.0, 1.0)), Side::Left, 1);
                        }
                        _ => {}
                    }
                    ui.round(rect(w - 52.0, 18.0, 36.0, 36.0), signs::CLOSE, act(|a| a.close_panel()));
                    y = HEAD - at;
                }
                *fixed = ui.zones.len();
                let view = rect(rail, if big { HEAD } else { 0.0 }, w - rail, h - if big { HEAD } else { 0.0 });
                let zones = std::mem::take(&mut ui.zones);
                let p = ui.p;
                p.clipped(if big { view } else { all.inset(1.0) }, |p| {
                let mut ui = Ui { p, zones, hover, press, focus, accent };
                // What belongs together lies on one pane.
                if big {
                    let (mut line, mut top) = (y, None);
                    let mut nth = 0;
                    let mut pane = |p: &mut Painter, a: f32, b: f32| {
                        // Each one is a drop first, whose front hurries ahead of its back.
                        let t = came - 0.045 * nth as f32;
                        if b > 0.0 && a < h { nth += 1 }
                        let (front, back) = (after(t, (0.70, 330.0)), after(t, (0.80, 170.0)));
                        let go = |a: f32, b: f32, by: f32| a + (b - a) * by;
                        // They leave the list one below the other, or they would pile up.
                        let (x, y) = (from.0.max(rail - 30.0), go(from.1, (a.max(HEAD) + b.min(h)) / 2.0, 0.72));
                        let (up, down) = if (a + b) / 2.0 < from.1 { (front, back) } else { (back, front) };
                        let (l, r) = (go(x - 14.0, left - 16.0, back), go(x + 14.0, left + wide + 16.0, front));
                        let (t, b) = (go(y - 18.0, a - 6.0, up), go(y + 18.0, b + 6.0, down));
                        if front > 0.0 { p.fill(rect(l, t, (r - l).max(8.0), (b - t).max(8.0)), 22.0 + 70.0 * (1.0 - front).clamp(0.0, 1.0), white(0.07 + 0.11 * (1.0 - front).clamp(0.0, 1.0))) }
                    };
                    for (i, item) in items.iter().enumerate().skip(1) {
                        if let Item::Group(..) | Item::End = item { if let Some(top) = top.take() { if line - top > 16.0 { pane(ui.p, top, line) } } }
                        line += highs[i];
                        if let Item::Group(..) = item { top = Some(line) }
                    }
                    if let Some(top) = top { if line - top > 16.0 { pane(ui.p, top, line) } }
                }
                let (mut nth, mut folds) = (0, false);
                for (i, item) in items.iter().enumerate().skip(big as usize) {
                    let high = highs[i];
                    if let Item::Fold = item { folds = !folds }
                    ui.p.mute = y + high < -20.0 || y > h + 20.0;
                    // Its words follow one after the other.
                    let mut stood = None;
                    if big && came < COMES && y + high > 0.0 && y < h {
                        let s = after(came - 0.05 - 0.024 * nth as f32, (0.74, 260.0));
                        nth += 1;
                        ui.p.mute = s < 0.12;
                        stood = Some(ui.p.lean(rect(left, y, wide, high), 0.92 + 0.08 * s, ((s - 1.0) * 40.0, (1.0 - s) * (from.1 - y) * 0.12), ((s - 0.12) * 1.3).clamp(0.0, 1.0)));
                    }
                    // What unfolds comes down from behind what is above it.
                    let open = if folds && whole[i] > 0.0 { high / whole[i] } else { 1.0 };
                    if open < 0.999 && stood.is_none() {
                        ui.p.mute |= open < 0.2;
                        stood = Some(ui.p.lean(rect(left, y, wide, high.max(1.0)), 0.92 + 0.08 * open, (0.0, (open - 1.0) * 16.0), ((open - 0.2) * 1.4).clamp(0.0, 1.0)));
                    }
                    let middle = |style: Style| y + (high - style.high()) / 2.0;
                    match item {
                        Item::Group(sign, name) => {
                            ui.p.icon(sign, left - 8.0, y + 17.0, 18.0, bright(accent));
                            ui.p.text(name, left + 18.0, y + 26.0 - LABEL.high() / 2.0, wide, Style(LABEL.0, 650.0, LABEL.2, LABEL.3), white(1.0), Side::Left, 1);
                        }
                        Item::End => {}
                        Item::Looks { name, kind, names, chosen, go } => {
                            ui.p.text(name, left, y + 2.0, wide, LABEL, SOFT, Side::Left, 1);
                            let each = (wide + 10.0) / names.len() as f32;
                            for (k, (name, go)) in names.iter().zip(go).enumerate() {
                                let spot = rect(left + each * k as f32, y + 26.0, each - 10.0, LOOK + 28.0);
                                ui.button(spot, 18.0, go.clone(), |p| {
                                    let pic = rect(spot.x, spot.y, spot.w, LOOK);
                                    small_look(p, pic, *kind, k, accent);
                                    p.picks(pic, k == *chosen);
                                    if k == *chosen { p.frame(pic, 18.0, white(1.0), 2.5) }
                                    p.text(name, spot.x, spot.y + LOOK + 4.0, spot.w, LABEL, if k == *chosen { white(1.0) } else { SOFT }, Side::Middle, 1);
                                });
                            }
                        }
                        Item::Fold => {}
                        Item::Ways | Item::Layouts => {
                            let (o, two) = (&st.order, matches!(item, Item::Ways));
                            let (n, gap) = if two { (2, 12.0) } else { (4, 10.0) };
                            let each = (wide - gap * (n - 1) as f32) / n as f32;
                            for k in 0..n {
                                let (to, shown, on) = if !two { (Layout::ALL[k + 1], Layout::ALL[k + 1], o.layout == Layout::ALL[k + 1]) } else if k == 0 { (Layout::Drift, Layout::Drift, !o.tiled()) } else { (o.last, o.last, o.tiled()) };
                                let pic = rect(left + (each + gap) * k as f32, y + 2.0, each, each * DESK);
                                let round = if two { 20.0 } else { 13.0 };
                                ui.button(rect(pic.x, pic.y, pic.w, high - 8.0), round, act(move |a| { a.tile_layout(to); a.panel.stale = true }), |p| {
                                    p.inside(pic, round, |p| { crate::tile::show(p, pic, shown, two && k == 1, o, accent); if !on { p.fill(pic, 0.0, rgb(0x0A0E14, 0.24)) } });
                                    p.picks(pic, on);
                                    if on { p.frame(pic.inset(-1.0), round + 1.0, white(1.0), 2.5) }
                                    let c = if on { white(1.0) } else { SOFT };
                                    if two {
                                        p.text(["Drift", "Tiling"][k], pic.x, pic.bottom() + 6.0, pic.w, Style(BODY.0, 650.0, BODY.2, BODY.3), c, Side::Middle, 1);
                                        p.text(["You place them", "They place themselves"][k], pic.x, pic.bottom() + 27.0, pic.w, SMALL, SOFT, Side::Middle, 1);
                                    } else { p.text(Layout::NAMES[k + 1], pic.x, pic.bottom() + 7.0, pic.w, LABEL, c, Side::Middle, 1); }
                                });
                            }
                        }
                        Item::Space(_) => {}
                        Item::Player => if let Some(song) = song.as_ref() {
                            let at = rect(0.0, y - edge, w, high + 2.0 * edge);
                            if let Some(area) = crate::player::draw(&mut ui, at, &crate::player::View { song, cover: desk.cover.as_ref(), seek: &gliders[&i], to: tune.to, lyrics, wanted: st.lyrics.on, stand }) {
                                slides.push((ui.zones.len(), i, area, set(|a, to| a.song_to(to))));
                                ui.zones.push(Zone { area, act: act(|_| {}) });
                            }
                        },
                        // Long lists: what cannot be seen only keeps its place.
                        Item::Face { go, gone, .. } if y + high < 0.0 || y > h => for act in std::iter::once(go).chain(gone) { ui.zones.push(Zone { area: rect(left - 12.0, y + 1.0, wide + 24.0, high - 2.0), act: act.clone() }) },
                        Item::Face { font, name, chosen, go, gone } => { ui.button(rect(left - 12.0, y + 1.0, wide + 24.0, high - 2.0), 18.0, go.clone(), |p| {
                            let before = p.gpu.write_in(font);
                            p.text(name, left, middle(BODY), wide - 80.0, BODY, white(1.0), Side::Left, 1);
                            p.gpu.write_in(&before);
                            if *chosen { p.icon(signs::CHECK, left + wide - if gone.is_some() { 64.0 } else { 24.0 }, y + high / 2.0 - 11.0, 22.0, bright(accent)) }
                        });
                            if let Some(gone) = gone { ui.bare(rect(left + wide - 32.0, y + high / 2.0 - 18.0, 36.0, 36.0), signs::REMOVE, gone.clone()) }
                        }
                        Item::Back(text, to) => {
                            let to = *to;
                            ui.bare(rect(left - 12.0, y - 2.0, 38.0, 38.0), signs::LEFT, act(move |a| if self::menu(to) { a.beside(to) } else { a.open(to) }));
                            ui.p.text(text, left + 30.0, y, wide - 30.0, NAME, white(1.0), Side::Left, 1);
                        }
                        Item::Range { name, value, text, hue: wheel, set } => {
                            let g = &gliders[&i];
                            ui.p.slides(rect(left - 2.0, y + 22.0, wide + 4.0, slider::TALL), name, *value, text);
                            ui.p.text(name, left, y + 3.0, wide * 0.7, LABEL, SOFT, Side::Left, 1);
                            ui.p.text(text, left + wide * 0.7, y + 3.0, wide * 0.3, LABEL, white(1.0), Side::Right, 1);
                            let area = rect(left - 2.0, y + 22.0, wide + 4.0, slider::TALL);
                            slides.push((ui.zones.len(), i, area, set.clone()));
                            if ui.focus == Some(ui.zones.len()) { ui.p.frame(area.inset(3.0), 18.0, bright(accent), 2.0) }
                            ui.zones.push(Zone { area, act: act(|_| {}) });
                            slider::draw(ui.p, area, g, if *wheel { Track::Wheel(hue, *value >= 0.0 || g.held()) } else { Track::Fill(bright(accent)) });
                        }
                        Item::Swatches { name, none, chosen, set } => {
                            ui.p.text(name, left, y + 3.0, wide, LABEL, SOFT, Side::Left, 1);
                            let each = (wide + 6.0) / (COLOURS.len() + 1) as f32;
                            for (k, c) in [None].into_iter().chain(COLOURS.map(Some)).enumerate() {
                                let spot = rect(left - 3.0 + each * k as f32, y + 27.0, each, each);
                                let set = set.clone();
                                ui.button(spot, each / 2.0, act(move |a| set(a, c)), |p| {
                                    let (x, y) = spot.middle();
                                    p.names(spot, Says::Choice, &c.map_or(format!("{name}: none of its own"), |c| format!("{name}: #{c:06X}")), Some(*chosen == c));
                                    match c.map(|c| rgb(c, 1.0)).or(*none) { Some(c) => p.disc(x, y, 12.0, c), None => p.ring(x, y, 11.0, SOFT, 1.6) }
                                    if c.is_none() { p.icon(if none.is_some() { signs::WALLPAPER } else { signs::CLOSE }, x - 7.0, y - 7.0, 14.0, none.map_or(SOFT, on)) }
                                    if *chosen == c { p.ring(x, y, 14.5, white(1.0), 2.0) }
                                });
                            }
                        }
                        Item::Tiles(all) => {
                            let each = (wide + 24.0) / 3.0;
                            for (k, (sign, name, go)) in all.iter().enumerate() {
                                let spot = rect(left - 12.0 + each * (k % 3) as f32, y + 84.0 * (k / 3) as f32, each, 84.0).inset(3.0);
                                tiles.push((ui.zones.len(), name));
                                ui.button(spot, 20.0, go.clone(), |p| {
                                    p.icon(sign, spot.middle().0 - 14.0, spot.y + 12.0, 28.0, bright(accent));
                                    p.text(name, spot.x, spot.y + 48.0, spot.w, LABEL, white(1.0), Side::Middle, 1);
                                });
                            }
                        }
                        Item::Chips { name, names, chosen, go } => {
                            ui.p.text(name, left, y + 2.0, wide, LABEL, SOFT, Side::Left, 1);
                            let each = (wide + 6.0) / 4.0;
                            for (k, (name, go)) in names.iter().zip(go).enumerate() {
                                let spot = rect(left + each * (k % 4) as f32, y + 26.0 + 46.0 * (k / 4) as f32, each - 6.0, 40.0);
                                ui.button(spot, 20.0, go.clone(), |p| {
                                    p.picks(spot, k == *chosen);
                                    if k == *chosen { p.glass(spot, 20.0, Behind::Frost, white(0.26)) } else { p.fill(spot, 20.0, WELL) }
                                    p.text(name, spot.x, spot.y + 20.0 - LABEL.high() / 2.0, spot.w, LABEL, if k == *chosen { white(1.0) } else { SOFT }, Side::Middle, 1);
                                });
                            }
                        }
                        Item::Inks => {
                            let each = (wide - 20.0) / 3.0;
                            let tall = each * 0.5625;
                            ink.over.set(None);
                            for (k, name) in crate::ink::WAYS.iter().enumerate() {
                                let spot = rect(left + (each + 10.0) * (k % 3) as f32, y + (tall + 32.0) * (k / 3) as f32, each, tall);
                                if ui.hover == Some(ui.zones.len()) { ink.over.set(Some(k)) }
                                let on = !st.ink.shuffle && st.ink.style as usize == k;
                                ui.button(spot, 14.0, act(move |a| { (a.st.ink.style, a.st.ink.shuffle) = (k as u8, false); a.panel.stale = true }), |p| match ink.sample(k) { Some(c) => p.photo(&c.bitmap, spot, 14.0), _ => p.fill(spot, 14.0, WELL) });
                                ui.p.names(spot, Says::Choice, name, Some(on));
                                if on { ui.p.frame(rect(spot.x - 3.0, spot.y - 3.0, spot.w + 6.0, spot.h + 6.0), 17.0, bright(accent), 2.5) }
                                ui.p.text(name, spot.x, spot.bottom() + 5.0, each, LABEL, if on { white(1.0) } else { SOFT }, Side::Middle, 1);
                            }
                        }
                        Item::Pictures(all) => {
                            let each = (wide - 20.0) / 3.0;
                            let tall = each * 0.5625;
                            for (k, (key, name, go)) in all.iter().enumerate() {
                                let spot = rect(left + (each + 10.0) * (k % 3) as f32, y + (tall + 32.0) * (k / 3) as f32, each, tall);
                                ui.button(spot, 14.0, go.clone(), |p| match sets.pictures.get(key) { Some(Some(b)) => p.photo(b, spot, 14.0), _ => p.fill(spot, 14.0, WELL) });
                                ui.p.names(spot, Says::Choice, name, Some(*key == *paper));
                                if *key == *paper {
                                    ui.p.frame(rect(spot.x - 3.0, spot.y - 3.0, spot.w + 6.0, spot.h + 6.0), 17.0, bright(accent), 2.5);
                                    ui.p.disc(spot.right() - 17.0, spot.y + 17.0, 11.0, accent);
                                    ui.p.icon(signs::CHECK, spot.right() - 25.0, spot.y + 9.0, 16.0, on(accent));
                                }
                                ui.p.text(name, spot.x, spot.bottom() + 5.0, each, LABEL, SOFT, Side::Middle, 1);
                            }
                        }
                        Item::Show { key, name, more, last, next } => {
                            // A screen that stands on its side is shown whole, with room beside it.
                            let slim = (wide * shape / tall_screen).min(wide);
                            let spot = rect(left + (wide - slim) / 2.0, y, slim, wide * shape);
                            match sets.pictures.get(key) { Some(Some(b)) => ui.p.photo(b, spot, 18.0), _ => ui.p.fill(spot, 18.0, WELL) }
                            ui.p.frame(spot, 18.0, white(0.16), 1.0);
                            let line = spot.bottom() + 8.0;
                            ui.round(rect(left, line, 40.0, 40.0), signs::LEFT, last.clone());
                            ui.p.text(name, left + 50.0, line - 1.0, wide - 100.0, BODY, white(1.0), Side::Middle, 1);
                            ui.p.text(more, left + 50.0, line + 22.0, wide - 100.0, SMALL.size(13.5), SOFT, Side::Middle, 1);
                            ui.round(rect(left + wide - 40.0, line, 40.0, 40.0), signs::RIGHT, next.clone());
                        }
                        Item::Area { slot: n, hint } => {
                            let n = *n;
                            let area = rect(left, y + 4.0, wide, high - 8.0);
                            slots.push((ui.zones.len(), n, area));
                            ui.zones.push(Zone { area, act: act(move |a| { a.panel.slot = Some(n); a.panel.awake() }) });
                            let (f, style, inner) = (&fields[n], LARGE.size(19.0), wide - 40.0);
                            ui.p.says(area, || What::Is { kind: Says::Edit, name: Some(hint.to_string()), value: Some(f.text.clone()), on: None, level: None });
                            ui.p.fill(area, 24.0, WELL);
                            let (x, top) = (area.x + 20.0, area.y + 18.0);
                            if f.text.is_empty() { ui.p.text(hint, x, top, inner, style, white(0.55), Side::Left, 1); }
                            let (from, to) = f.span();
                            if from != to { for r in spans(ui.p.gpu, &f.text, from, to, inner, style) { ui.p.fill(r.moved(x, top), 4.0, alpha(accent, 0.5)) } }
                            ui.p.text(&f.text, x, top, inner, style, white(1.0), Side::Left, 400);
                            if *slot == Some(n) && blink.0 { let c = caret(ui.p.gpu, &f.text, f.at, inner, style); ui.p.fill(rect(x + c.0, top + c.1 + 1.0, 2.0, style.high() - 2.0), 1.0, bright(accent)) }
                        }
                        Item::Title(text) => { ui.p.text(text, left, y, wide, NAME, white(1.0), Side::Left, 1); }
                        Item::Note(text) => { ui.p.text(text, left, y + 6.0, wide, SMALL, SOFT, Side::Left, 4); }
                        Item::Say(text) => { ui.p.text(text, left, y, wide, BODY, white(0.92), Side::Left, 6); }
                        Item::Row { sign, name, more, go } => {
                            let line = rect(left - 12.0, y + 1.0, wide + 24.0, high - 2.0);
                            let c = bright(accent);
                            ui.button(line, 18.0, go.clone(), |p| {
                                let past = if sign.is_empty() { 0.0 } else { 36.0 };
                                if past > 0.0 { p.icon(sign, left, y + high / 2.0 - 11.0, 22.0, c) }
                                let room = if more.is_empty() { wide - past } else { wide * 0.62 - past };
                                let (nw, _) = p.text(name, left + past, middle(BODY), room, BODY, white(1.0), Side::Left, 1);
                                if more == ON { p.icon(signs::RIGHT, left + wide - 22.0, y + high / 2.0 - 12.0, 24.0, SOFT) } else { p.text(more, left + past + nw + 12.0, middle(LABEL), wide - nw - past - 12.0, LABEL, SOFT, Side::Right, 1); }
                            });
                        }
                        Item::Switch { name, go, .. } => {
                            let flow = flows[&i];
                            ui.button(rect(left - 12.0, y + 1.0, wide + 24.0, high - 2.0), 18.0, go.clone(), |p| { p.text(name, left, middle(BODY), wide - 60.0, BODY, white(1.0), Side::Left, 1); });
                            ui.switch(left + wide - 48.0, y + high / 2.0 - 14.0, &flow);
                        }
                        Item::Choice { name, names, chosen, go } => {
                            ui.p.text(name, left, y + 2.0, wide, LABEL, SOFT, Side::Left, 1);
                            let flow = flows[&i];
                            ui.choice(rect(left, y + 26.0, wide, 46.0), names, &flow, drops[&i].at, *chosen, go.clone());
                        }
                        Item::Slider { sign, text, set, tap, more, value } => {
                            let area = rect(left + 34.0, y + 6.0, wide - 34.0 - 42.0 - 26.0, slider::TALL);
                            let line = area.middle().1;
                            if let Some(tap) = tap {
                                ui.p.names(rect(left - 6.0, line - 17.0, 34.0, 34.0), Says::Button, if *sign == signs::SUN { "Brightness" } else { "Sound on or off" }, None);
                                ui.zones.push(Zone { area: rect(left - 6.0, line - 17.0, 34.0, 34.0), act: tap.clone() })
                            }
                            slides.push((ui.zones.len(), i, area, set.clone()));
                            if ui.focus == Some(ui.zones.len()) { ui.p.frame(area.inset(3.0), 18.0, bright(accent), 2.0) }
                            ui.zones.push(Zone { area, act: act(|_| {}) });
                            ui.p.icon(sign, left, line - 11.0, 22.0, bright(accent));
                            ui.p.slides(area, if *sign == signs::SUN { "Brightness" } else { "Sound" }, *value, text);
                            slider::draw(ui.p, area, &gliders[&i], Track::Fill(bright(accent)));
                            ui.p.text(text, left + wide - 64.0, line - LABEL.high() / 2.0, 38.0, LABEL, white(1.0), Side::Right, 1);
                            if let Some(more) = more {
                                let at = rect(left + wide - 20.0, line - 19.0, 28.0, 38.0);
                                ui.p.names(at, Says::Button, "Sound of each app", None);
                                ui.button(at, 12.0, more.clone(), |p| p.icon(signs::PAGE_NEXT, at.middle().0 - 11.0, line - 11.0, 22.0, white(0.85)));
                            }
                        }
                        Item::Voice { exe, name, value, muted, set, tap } => {
                            let area = rect(left + 40.0, y + 18.0, wide - 40.0 - 42.0, slider::TALL);
                            let line = area.middle().1;
                            let at = rect(left - 5.0, y + high / 2.0 - 17.0, 38.0, 38.0);
                            ui.button(at, 12.0, tap.clone(), |p| match faces.get(exe) {
                                _ if *muted => p.icon(signs::MUTE, left + 2.0, at.y + 7.0, 24.0, SOFT),
                                Some(Some(face)) => p.glyph(face, rect(left, at.y + 5.0, 28.0, 28.0)),
                                _ => p.icon(signs::SOUND, left + 2.0, at.y + 7.0, 24.0, white(0.9)),
                            });
                            ui.p.slides(area, name, *value, "");
                            ui.p.names(at, Says::Switch, &format!("Mute {name}"), Some(*muted));
                            ui.p.text(name, area.x + 2.0, y + 2.0, area.w, LABEL, if *muted { SOFT } else { white(1.0) }, Side::Left, 1);
                            slides.push((ui.zones.len(), i, area, set.clone()));
                            if ui.focus == Some(ui.zones.len()) { ui.p.frame(area.inset(3.0), 18.0, bright(accent), 2.0) }
                            ui.zones.push(Zone { area, act: act(|_| {}) });
                            slider::draw(ui.p, area, &gliders[&i], Track::Fill(bright(accent)));
                            ui.p.text(&format!("{:.0}", value * 100.0), left + wide - 40.0, line - LABEL.high() / 2.0, 40.0, LABEL, white(1.0), Side::Right, 1);
                        }
                        Item::Big { sign, name, more, go } => {
                            let line = rect(left - 6.0, y + 4.0, wide + 12.0, high - 12.0);
                            ui.button(line, 24.0, go.clone(), |p| {
                                p.glass(line, 24.0, Behind::Frost, alpha(accent, STAIN));
                                let c = on(accent);
                                p.disc(line.x + 38.0, line.middle().1, 22.0, alpha(c, 0.14));
                                p.icon(sign, line.x + 25.0, line.middle().1 - 13.0, 26.0, c);
                                let top = line.middle().1 - (BODY.high() + SMALL.high()) / 2.0;
                                p.text(name, line.x + 74.0, top, line.w - 116.0, Style(BODY.0, 650.0, BODY.2, BODY.3), c, Side::Left, 1);
                                p.text(more, line.x + 74.0, top + BODY.high(), line.w - 116.0, SMALL, alpha(c, 0.8), Side::Left, 1);
                                p.icon(signs::RIGHT, line.right() - 38.0, line.middle().1 - 12.0, 24.0, c);
                            });
                        }
                        Item::Tip { sign, name, more, done } => {
                            ui.p.fill(rect(left, y + 4.0, 44.0, 44.0), 22.0, if *done { accent } else { white(0.1) });
                            ui.p.icon(if *done { signs::CHECK } else { sign }, left + 11.0, y + 15.0, 22.0, if *done { on(accent) } else { bright(accent) });
                            ui.p.text(name, left + 58.0, y + 2.0, wide - 58.0, BODY, white(1.0), Side::Left, 1);
                            ui.p.text(more, left + 58.0, y + 2.0 + BODY.high(), wide - 58.0, SMALL, SOFT, Side::Left, 3);
                        }
                        Item::Dots(at, of) => {
                            let mut x = left + (wide - (*of as f32 * 14.0 + 10.0)) / 2.0;
                            for k in 0..*of {
                                let long = if k == *at { 18.0 } else { 7.0 };
                                ui.p.fill(rect(x, y + 12.0, long, 7.0), 3.5, if k == *at { bright(accent) } else { white(0.3) });
                                x += long + 7.0;
                            }
                        }
                        Item::Link { text, name, go } => {
                            let (w, _) = ui.p.text(text, left, middle(LABEL), wide, LABEL, SOFT, Side::Left, 1);
                            let long = ui.p.gpu.measure(name, LABEL, wide, 1).0;
                            let spot = rect(left + w - 2.0, y + 4.0, long + 16.0, high - 8.0);
                            ui.button(spot, spot.h / 2.0, go.clone(), |p| { p.text(name, spot.x + 8.0, middle(LABEL), long + 4.0, LABEL, bright(accent), Side::Left, 1); });
                        }
                        Item::Step { name, value, less, more } => {
                            ui.p.text(name, left, middle(BODY), wide - 170.0, BODY, white(1.0), Side::Left, 1);
                            ui.round(rect(left + wide - 152.0, y + 4.0, 38.0, 38.0), signs::MINUS, less.clone());
                            ui.p.names(rect(left + wide - 152.0, y + 4.0, 38.0, 38.0), Says::Button, &format!("{name}: less"), None);
                            ui.p.names(rect(left + wide - 38.0, y + 4.0, 38.0, 38.0), Says::Button, &format!("{name}: more"), None);
                            ui.p.text(value, left + wide - 114.0, middle(BODY), 76.0, BODY, white(1.0), Side::Middle, 1);
                            ui.round(rect(left + wide - 38.0, y + 4.0, 38.0, 38.0), signs::PLUS, more.clone());
                        }
                        Item::Line => ui.p.fill(rect(left, y + 6.0, wide, 1.0), 0.0, white(0.14)),
                        Item::Reels(all, set) => {
                            let pane = rect(left, y + 4.0, wide, wheel::TALL);
                            ui.p.fill(pane, 24.0, WELL);
                            ui.p.fill(rect(pane.x + 8.0, pane.middle().1 - 19.0, pane.w - 16.0, 38.0), 14.0, white(0.12));
                            let each = (pane.w - 24.0) / all.len() as f32;
                            for (n, r) in all.iter().enumerate() {
                                let area = rect(pane.x + 12.0 + each * n as f32, pane.y, each, pane.h);
                                let zone = ui.zones.len();
                                if ui.focus == Some(zone) { ui.p.frame(rect(area.x + 2.0, area.middle().1 - 17.0, area.w - 4.0, 34.0), 12.0, bright(accent), 2.0) }
                                turns.push(wheel::Place { zone, item: i, nth: n, area, many: r.many, round: r.round, set: set.clone() });
                                ui.zones.push(Zone { area, act: act(|_| {}) });
                                wheels[&(i, n)].draw(ui.p, area, r);
                            }
                        }
                        Item::Field { slot: n, hint } => {
                            let n = *n;
                            let area = rect(left, y + 4.0, wide, 50.0);
                            slots.push((ui.zones.len(), n, area));
                            ui.zones.push(Zone { area, act: act(move |a| { a.panel.slot = Some(n); a.panel.awake() }) });
                            draw_field(ui.p, area, &fields[n], hint, *slot == Some(n), blink.0, accent, LARGE.size(19.0));
                        }
                        Item::Buttons(all) => {
                            let each = (wide - 10.0 * (all.len() - 1) as f32) / all.len() as f32;
                            for (k, (name, strong, go)) in all.iter().enumerate() { ui.pill(rect(left + (each + 10.0) * k as f32, y + 10.0, each, 48.0), name, *strong, go.clone()) }
                        }
                    }
                    if let Some(stood) = stood { ui.p.back(stood) }
                    ui.p.mute = false;
                    y += high;
                }
                made = ui.zones;
                });
            });
        });
        crate::say::tell(Who::Panel, 0, (area.x, area.y), *scale, || Spot::of(&made));
        *zones = made;
    }

    pub fn panel_mouse(&mut self, kind: Mouse, x: f32, y: f32) {
        let (px, py) = (x + self.panel.stage.screen.x, y + self.panel.stage.screen.y);
        // What was taken out of the page goes on below the pointer, which still belongs to this window.
        if self.carries.is_some() { return self.carry_on(kind, px, py) }
        if self.panel.up.goal == 0.0 { return }
        if let (Mouse::Move, Some(z)) = (kind, self.panel.press) {
            let from = self.panel.grabbed;
            if (px - from.0).hypot(py - from.1) > 8.0 * self.panel.scale {
                let name = self.panel.tiles.iter().find(|t| t.0 == z).map(|t| t.1);
                let load = name.and_then(|n| match self.panel.page { Some(Page::Parts) => Part::ALL.into_iter().find(|p| p.name() == n).map(Load::Part), Some(Page::Add | Page::Widgets) => Kind::ALL.into_iter().find(|k| k.name() == n).map(Load::Widget), _ => None });
                if let Some(load) = load { return self.carry(load, px, py) }
            }
        }
        let p = &mut self.panel;
        if kind == Mouse::Down && !p.area.has(px, py) { return self.panel_away() }
        let (x, y) = ((px - p.area.x) / p.scale, (py - p.area.y) / p.scale);
        p.mouse = if kind == Mouse::Leave { (-1.0, -1.0) } else { (x, y) };
        let over = p.over(x, y);
        match kind {
            Mouse::Move if p.slide.is_some() => return self.slide(x),
            Mouse::Move if p.turned.is_some() => {
                if let (Some(t), wheels) = (&p.turned, &mut p.wheels) { if let Some(w) = wheels.get_mut(&(t.item, t.nth)) { w.pull(y, t.many, t.round) } }
                p.stale = true;
            }
            Mouse::Move => if p.hover != over { p.hover = over; p.stale = true },
            Mouse::Leave => { p.hover = None; p.stale = true }
            Mouse::Down => {
                p.press = over;
                p.grabbed = (px, py);
                p.focus = None;
                p.pressed.jump(0.95);
                p.stale = true;
                if let Some((_, i, area, set)) = over.and_then(|o| p.slides.iter().find(|s| s.0 == o)).cloned() {
                    (p.slide, p.press) = (Some((i, area, set)), None);
                    // Taking hold of the knob itself chooses nothing yet.
                    if p.gliders.get_mut(&i).is_some_and(|g| g.take(area, x)) { return }
                    return self.slide(x);
                }
                if let Some(t) = over.and_then(|o| p.turns.iter().find(|t| t.zone == o)).cloned() {
                    if let Some(w) = p.wheels.get_mut(&(t.item, t.nth)) { w.take(y) }
                    (p.turned, p.press, p.slot) = (Some(t), None, None);
                    return;
                }
                if let Some((_, n, area)) = over.and_then(|o| p.slots.iter().find(|s| s.0 == o)).copied() {
                    p.slot = Some(n);
                    p.press = None;
                    let style = if p.page.is_some_and(large) { LABEL.size(16.0) } else { LARGE.size(19.0) };
                    let area = if p.page.is_some_and(large) { rect(area.x + 18.0, area.y, area.w - 18.0, area.h) } else { area };
                    let to = if p.fields[n].long { nearest(&self.gpu, &p.fields[n].text, x - area.x - 20.0, y - area.y - 18.0, area.w - 40.0, style) } else { place_in(&self.gpu, &p.fields[n], area, x, style) };
                    p.fields[n].go(to, false);
                    p.awake();
                }
            }
            Mouse::Up if p.turned.is_some() => {
                let Some(t) = p.turned.take() else { return };
                p.pressed.goal = 1.0;
                self.spin(&t, |w, t| w.drop(y - t.area.middle().1, t.many, t.round));
            }
            Mouse::Up => {
                if let Some(g) = p.slide.take().and_then(|s| p.gliders.get_mut(&s.0)) { g.drop() }
                self.song_set();
                let p = &mut self.panel;
                let was = p.press.take();
                p.pressed.goal = 1.0;
                p.stale = true;
                if let Some(z) = over.filter(|o| Some(*o) == was) {
                    let go = p.zones[z].act.clone();
                    go(self);
                }
            }
            Mouse::Right => if let (Some(Page::Hidden), Some(hidden::Found::Icons(icons)), Some(at)) = (p.page, &p.tray, over) {
                if let Some(icon) = icons.get(at).cloned() { self.press_icon(&icon, true) }
            } else if let (Some(Page::Hidden), Some(icon), Some(_)) = (p.page, over.and_then(|at| p.fresh.as_ref()?.get(at).cloned()), hidden::size()) { self.press_icon(&icon, true) },
            Mouse::Middle => {}
        }
    }

    /// Turns a wheel and tells what it is for where it goes.
    fn spin(&mut self, t: &wheel::Place, how: impl FnOnce(&mut Wheel, &wheel::Place) -> usize) {
        let Some(to) = self.panel.wheels.get_mut(&(t.item, t.nth)).map(|w| how(w, t)) else { return };
        (t.set)(self, t.nth, to);
        self.panel.stale = true;
    }

    /// The wheel that the keys turn: the one that was reached with them, or the one below the pointer.
    fn wheel_in_use(&self) -> Option<wheel::Place> {
        let p = &self.panel;
        p.turns.iter().find(|t| p.focus.map_or(t.area.has(p.mouse.0, p.mouse.1), |f| f == t.zone)).cloned()
    }

    /// Finds out which wallpaper is the one in use.
    fn paper_now(&mut self) {
        if self.panel.page != Some(Page::Walls) { return }
        self.panel.paper = match crate::glow::of(&self.st.film) { Some(n) => format!("glow:{}", crate::glow::SCENES[n].0), None if self.st.film.is_empty() => format!("wall:{}", sets::in_use()), None => String::new() };
    }

    pub fn panel_let_go(&mut self) { let p = &mut self.panel; (p.press, p.pressed.goal, p.stale) = (None, 1.0, true) }

    fn slide(&mut self, x: f32) {
        let Some((i, area, set)) = self.panel.slide.clone() else { return };
        let Some(to) = self.panel.gliders.get_mut(&i).map(|g| g.pull(area, x)) else { return };
        set(self, to);
        self.panel.stale = true;
    }

    pub fn panel_wheel(&mut self, by: f32) {
        let p = &mut self.panel;
        if p.up.goal == 0.0 { return }
        if let Some(t) = p.turns.iter().find(|t| t.area.has(p.mouse.0, p.mouse.1)).cloned() {
            // A touchpad sends many small steps.
            p.rolled += by;
            let whole = p.rolled.trunc();
            p.rolled -= whole;
            return if whole != 0.0 { self.spin(&t, |w, t| w.turn(-whole, t.many, t.round)) };
        }
        let most = p.tall - p.area.h / p.scale;
        roll(&mut p.scroll, by, 100.0, most);
    }

    pub fn panel_char(&mut self, c: char) {
        if unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 && unsafe { GetKeyState(VK_MENU.0 as i32) } >= 0 { return }
        // In the settings it looks for what is typed, without a click on the field.
        if self.panel.slot.is_none() && self.panel.shown().is_some_and(large) && !self.panel.recording && self.panel.binding.is_none() && !c.is_control() && !c.is_whitespace() { self.panel.slot = Some(0) }
        if let (Some(d), Some(t), None) = (c.to_digit(10), self.wheel_in_use(), self.panel.slot) { return self.spin(&t, |w, t| w.digit(d as usize, t.many, t.round)) }
        let Some(n) = self.panel.slot else { return };
        self.panel.fields[n].put(&c.to_string());
        self.typed();
    }

    /// The page scrolls along with a long text.
    fn follow_caret(&mut self) {
        let Some(n) = self.panel.slot.filter(|n| self.panel.fields[*n].long) else { return };
        let work = self.screen_at(self.panel.area.x as i32 + 1, self.panel.area.y as i32 + 1).work;
        self.fit(work, false);
        let y = PAD + 22.0 + caret(&self.gpu, &self.panel.fields[n].text, self.panel.fields[n].at, self.panel_words(), LARGE.size(19.0)).1;
        let p = &mut self.panel;
        let h = p.area.h / p.scale;
        p.slide_to(p.scroll.goal.clamp((y + 60.0 - h).max(0.0), y.max(PAD + 22.0) - 22.0).clamp(0.0, (p.tall - h).max(0.0)));
    }

    /// The width of the lines in a long text.
    fn panel_words(&self) -> f32 { self.wide() - 2.0 * PAD - 40.0 }

    /// The city is looked for once the typing stops.
    fn typed(&mut self) {
        self.panel.awake();
        if self.panel.page.is_some_and(large) {
            let p = &mut self.panel;
            p.scroll.jump(0.0);
            (p.focus, p.hover) = (None, None);
            p.flows.clear();
        p.drops.clear();
            p.gliders.clear();
            return;
        }
        self.follow_caret();
        let first = self.panel.fields[0].text.clone();
        if let Some(Page::Note(id) | Page::Widget(id) | Page::Routine(id)) = self.panel.page.filter(|p| live(*p)) { if let Some(w) = self.st.widget_mut(id) { w.text = first } }
        if self.panel.page == Some(Page::Agenda) { self.panel.said.clear() }
        if let Some(Page::City(_) | Page::Hello(CITY)) = self.panel.page {
            self.panel.turn += 1;
            let turn = self.panel.turn;
            self.after(450, act(move |a| if a.panel.turn == turn && matches!(a.panel.page, Some(Page::City(_) | Page::Hello(CITY))) { a.ask_city() }));
        }
    }

    pub fn panel_key(&mut self, key: VIRTUAL_KEY) {
        if self.carries.is_some() && key == VK_ESCAPE { return self.carry_back() }
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let (ctrl, shift, alt) = (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU));
        if self.panel.binding.is_some() {
            if matches!(key, VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN) { return }
            return self.bound(alt as u32 | (ctrl as u32) << 1 | (shift as u32) << 2 | ((down(VK_LWIN) || down(VK_RWIN)) as u32) << 3, key.0 as u32);
        }
        if self.panel.recording {
            if key == VK_ESCAPE { return self.record(false) }
            if matches!(key, VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN) { return }
            let mods = alt as u32 | (ctrl as u32) << 1 | (shift as u32) << 2 | ((down(VK_LWIN) || down(VK_RWIN)) as u32) << 3;
            // A letter alone would take that letter away from every other program.
            if mods & !4 == 0 && !(VK_F1.0..=VK_F24.0).contains(&key.0) { return }
            let before = self.st.keys;
            self.st.keys = (mods, key.0 as u32);
            self.record(false);
            if !self.hotkey {
                self.st.keys = before;
                self.listen(true);
                self.panel.said = String::new();
            }
            return;
        }
        if self.panel.up.goal == 0.0 { return }
        if let Some(n) = self.panel.slot {
            let window = self.panel.window;
            if self.panel.fields[n].long {
                let style = LARGE.size(19.0);
                let wide = self.panel_words();
                match key {
                    VK_RETURN => { self.panel.fields[n].put("\n"); return self.typed() }
                    VK_UP | VK_DOWN => {
                        let (gpu, f) = (&self.gpu, &mut self.panel.fields[n]);
                        let (x, y) = caret(gpu, &f.text, f.at, wide, style);
                        let to = nearest(gpu, &f.text, x, y + style.high() * if key == VK_UP { -0.5 } else { 1.5 }, wide, style);
                        f.go(to, shift);
                        self.panel.awake();
                        return self.follow_caret();
                    }
                    _ => {}
                }
            }
            let before = self.panel.fields[n].text.clone();
            if self.panel.fields[n].key(key, ctrl, shift, window) {
                if self.panel.fields[n].text != before { self.typed() } else { self.panel.awake(); self.follow_caret() }
                return;
            }
        }
        match key {
            VK_LEFT | VK_RIGHT => if let Some((_, _, _, go)) = self.panel.focus.and_then(|f| self.panel.slides.iter().find(|s| s.0 == f)).cloned() {
                let at = self.items().iter().filter_map(|i| match i { Item::Slider { value, .. } | Item::Range { value, .. } | Item::Voice { value, .. } => Some(*value), _ => None }).nth(self.panel.slides.iter().position(|s| Some(s.0) == self.panel.focus).unwrap_or(0)).unwrap_or(0.0);
                go(self, (at.max(0.0) + if key == VK_LEFT { -0.05 } else { 0.05 }).clamp(0.0, 1.0));
                self.panel.stale = true;
            },
            VK_UP | VK_DOWN if self.panel.slot.is_none() && self.wheel_in_use().is_some() => if let Some(t) = self.wheel_in_use() { self.spin(&t, |w, t| w.turn(if key == VK_UP { -1.0 } else { 1.0 }, t.many, t.round)) },
            VK_ESCAPE if self.panel.page.is_some_and(large) && !self.panel.fields[0].text.is_empty() => { self.panel.fields[0] = Field::default(); self.typed() }
            VK_ESCAPE => self.close_panel(),
            VK_RETURN => match (self.panel.focus, self.panel.page, self.panel.slot) {
                (_, Some(Page::Task(_)), Some(1)) if !self.panel.fields[1].text.trim().is_empty() => self.add_step(),
                (_, Some(Page::Task(_)), Some(_)) => { self.keep_task(); self.close_panel() }
                (_, Some(Page::City(_) | Page::Hello(CITY)), Some(_)) => self.ask_city(),
                (_, Some(Page::Agenda), Some(_)) => self.keep_agenda(),
                (_, Some(Page::Routine(_)), Some(1)) => self.add_daily(),
                (_, Some(Page::Apps(id)), Some(_)) => if let Some(app) = self.found_apps(id).first().filter(|_| !self.panel.fields[0].text.trim().is_empty()) { let app = app.clone(); self.add_app(id, &app) },
                (_, Some(Page::Keep), Some(_)) => self.keep_setup(),
                (_, Some(Page::Scene), Some(_)) => self.keep_scene(),
                (_, Some(Page::Widget(_)), Some(_)) => self.close_panel(),
                (Some(z), ..) if z < self.panel.zones.len() => { let go = self.panel.zones[z].act.clone(); go(self) }
                _ => {}
            },
            VK_SPACE if self.panel.slot.is_none() => if let Some(z) = self.panel.focus.filter(|z| *z < self.panel.zones.len()) { let go = self.panel.zones[z].act.clone(); go(self) },
            VK_TAB | VK_DOWN | VK_UP => {
                let p = &mut self.panel;
                let n = p.zones.len();
                if n == 0 { return }
                let back = key == VK_UP || key == VK_TAB && shift;
                let now = p.slot.and_then(|s| p.slots.iter().find(|z| z.1 == s)).map(|z| z.0).or(p.focus);
                let to = match now { None => if back { n - 1 } else { 0 }, Some(i) => if back { (i + n - 1) % n } else { (i + 1) % n } };
                p.slot = p.slots.iter().find(|z| z.0 == to).map(|z| z.1);
                p.focus = if p.slot.is_none() { Some(to) } else { None };
                // It scrolls along.
                let (a, h) = (p.zones[to].area, p.area.h / p.scale);
                let top = if p.page.is_some_and(large) { HEAD + 8.0 } else { PAD };
                if to < p.fixed { } else if a.y < top { p.slide_to((p.scroll.at + a.y - top).max(0.0)) } else if a.bottom() > h - PAD { p.slide_to(p.scroll.at + a.bottom() - h + PAD) }
                p.awake();
            }
            _ => {}
        }
    }
}

/// The height of the small pictures of a choice.
const LOOK: f32 = 78.0;
/// How high a small desktop is for its width.
const DESK: f32 = 0.64;

/// What a setting is called, with everything that can be chosen there.
fn said(item: &Item) -> Option<String> {
    Some(match item {
        Item::Row { name, .. } => name.clone(),
        Item::Switch { name, .. } | Item::Range { name, .. } | Item::Step { name, .. } => name.to_string(),
        Item::Swatches { name, .. } => format!("{name} colour"),
        Item::Big { name, more, .. } => format!("{name} {more}"),
        Item::Choice { name, names, .. } | Item::Looks { name, names, .. } | Item::Chips { name, names, .. } => format!("{name} {}", names.join(" ")),
        _ => return None,
    })
}

/// The list beside the settings, with the field that finds them.
#[allow(clippy::too_many_arguments)]
fn side(ui: &mut Ui, (_, h, rail): (f32, f32, f32), shelf: &Flow, page: Option<Page>, field: &Field, active: bool, lit: bool, slots: &mut Vec<(usize, usize, Rect)>) {
    const EACH: f32 = 44.0;
    let accent = ui.accent;
    ui.p.fill(rect(10.0, 10.0, rail - 14.0, h - 20.0), 24.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.18 });
    let slim = rail < 100.0;
    let area = rect(20.0, 20.0, rail - 34.0, 40.0);
    if !slim {
        slots.push((ui.zones.len(), 0, area));
        ui.zones.push(Zone { area, act: act(|a| { a.panel.slot = Some(0); a.panel.awake() }) });
        ui.p.fill(area, 20.0, WELL);
        if active { ui.p.frame(area, 20.0, alpha(bright(accent), 0.7), 1.5) }
        ui.p.icon(signs::SEARCH, area.x + 12.0, area.y + 11.0, 18.0, SOFT);
        words_in(ui.p, rect(area.x + 18.0, area.y, area.w - 18.0, area.h), field, "Find", active, lit, accent, LABEL.size(16.0), 20.0);
    }
    let top = if slim { 20.0 } else { 72.0 };
    if page.is_some() {
        let (from, to) = (shelf.from() * EACH, (shelf.to() + 1.0) * EACH);
        let wide = thin(rail - 34.0, to - from, EACH);
        ui.p.glass(rect(20.0 + (rail - 34.0 - wide) / 2.0, top + from + 1.0, wide, to - from - 2.0), 21.0, Behind::Frost, white(0.2));
    }
    let line = |ui: &mut Ui, y: f32, sign: &'static str, name: &str, on: bool, go: Act| {
        let spot = rect(20.0, y + 1.0, rail - 34.0, EACH - 2.0);
        ui.button(spot, 21.0, go, |p| {
            p.icon(sign, if slim { spot.middle().0 - 10.0 } else { spot.x + 13.0 }, spot.middle().1 - 10.0, 20.0, if on { white(1.0) } else { bright(accent) });
            if !slim { p.text(name, spot.x + 44.0, spot.middle().1 - LABEL.size(16.0).high() / 2.0, spot.w - 50.0, LABEL.size(16.0), if on { white(1.0) } else { white(0.88) }, Side::Left, 1); }
        });
    };
    for (i, (to, sign, name)) in SHELF.into_iter().enumerate() {
        let on = page == Some(to) || page == Some(Page::Font) && to == Page::Look;
        line(ui, top + EACH * i as f32, sign, name, on, act(move |a| if a.panel.page != Some(to) || !a.panel.fields[0].text.is_empty() { a.open(to) }));
    }
    let end = h - 20.0 - EACH;
    if end > top + EACH * SHELF.len() as f32 { line(ui, end, signs::QUIT, "Quit Yugen", false, act(|a| a.end())) }
}

/// A small picture of what a choice looks like.
fn small_look(p: &mut Painter, pic: Rect, kind: Kinds, which: usize, accent: Color) {
    let (mx, my) = pic.middle();
    let deep = |by: f32| Color { r: accent.r * by, g: accent.g * by, b: accent.b * by, a: 1.0 };
    let back = bright(accent);
    let near = |by: f32| Color { r: back.r * by, g: back.g * by, b: back.b * by, a: 1.0 };
    p.wash(pic, 18.0, (pic.x, pic.y), (pic.right(), pic.bottom()), &[(0.0, near(0.8)), (0.5, near(0.5)), (1.0, near(0.22))]);
    let words = |p: &mut Painter, c: Color| { p.fill(rect(mx - 17.0, my - 5.5, 34.0, 4.0), 2.0, c); p.fill(rect(mx - 17.0, my + 2.5, 22.0, 4.0), 2.0, alpha(c, c.a * 0.6)) };
    match kind {
        Kinds::Glass => {
            // The same two balls lie behind each of them.
            let balls = |p: &mut Painter, by: f32, a: f32| { p.disc(mx - 24.0 * by, my + 10.0 * by, 17.0 * by, alpha(rgb(0xFF7AB6, 1.0), a)); p.disc(mx + 25.0 * by, my - 11.0 * by, 13.0 * by, alpha(rgb(0xFFD166, 1.0), a)) };
            balls(p, 1.0, 1.0);
            let pane = rect(mx - 32.0, my - 20.0, 64.0, 40.0);
            match which {
                0 => {
                    p.inside(pane, 14.0, |p| { p.fill(pane, 14.0, deep(0.42)); balls(p, 0.72, 1.0); p.fill(pane, 14.0, white(0.1)) });
                    p.rim(pane, 14.0, &[(0.0, white(0.95)), (0.5, white(0.2)), (1.0, white(0.8))], 1.6);
                }
                1 => {
                    p.inside(pane, 14.0, |p| {
                        p.fill(pane, 14.0, deep(0.5));
                        for i in 0..6 { let by = 1.0 + i as f32 * 0.09; p.disc(mx - 24.0, my + 10.0, 14.0 * by, rgb(0xFF7AB6, 0.13)); p.disc(mx + 25.0, my - 11.0, 11.0 * by, rgb(0xFFD166, 0.13)) }
                        p.fill(pane, 14.0, white(0.18));
                    });
                    p.frame(pane, 14.0, white(0.3), 1.0);
                }
                2 => p.fill(pane, 14.0, crate::gpu::tone(accent, 0.5, 0.24)),
                _ => p.fill(pane, 14.0, rgb(0x141A22, 1.0)),
            }
            words(p, white(1.0));
        }
        Kinds::Icons => for (i, sign) in [signs::MUSIC, signs::GLOBE, signs::FOLDER].into_iter().enumerate() {
            let c = match which { 0 => white(1.0), 1 => bright(accent), _ => rgb([0xFF6257, 0x4DB5FF, 0xFFC94D][i], 1.0) };
            p.icon(sign, mx - 11.0 + (i as f32 - 1.0) * 31.0, my - 11.0, 22.0, c);
        },
        Kinds::Cell => p.zoomed(pic, 1.35, |p| crate::bar::cell(p, mx, my, 71, false, true, crate::bar::shade(which as u8, accent))),
        Kinds::Skin | Kinds::Shape => {
            let c = match (kind, which) { (Kinds::Skin, 0) => white(0.24), (Kinds::Skin, 2) => accent, _ => rgb(0x040506, 1.0) };
            let (l, r, t, b) = (mx - 27.0, mx + 27.0, pic.y, pic.y + 19.0);
            if kind == Kinds::Skin || which == 0 {
                let pill = if kind == Kinds::Skin { rect(mx - 32.0, my - 11.0, 64.0, 22.0) } else { rect(l, t + 8.0, 54.0, 17.0) };
                p.fill(pill, pill.h / 2.0, c);
                if kind == Kinds::Skin && which == 0 { p.rim(pill, pill.h / 2.0, &[(0.0, white(0.9)), (0.5, white(0.2)), (1.0, white(0.7))], 1.3) }
                let ink = if which == 2 { on(accent) } else { white(1.0) };
                p.disc(pill.x + pill.h / 2.0, pill.middle().1, 3.0, ink);
                p.fill(rect(pill.right() - pill.h / 2.0 - 11.0, pill.middle().1 - 1.5, 12.0, 3.0), 1.5, ink);
            } else {
                use crate::geo::Step::*;
                let (o, i) = (if which == 1 { 3.0 } else { 15.0 }, 8.0);
                p.shape([Move(l - o, t), Arc(o, false, true, l, t + o.min(11.0)), Line(l, b - i), Arc(i, false, false, l + i, b), Line(r - i, b), Arc(i, false, false, r, b - i), Line(r, t + o.min(11.0)), Arc(o, false, true, r + o, t), Close], Some((pic, 18.0)), c);
                p.disc(l + 9.0, t + 9.0, 3.0, white(1.0));
                p.fill(rect(r - 18.0, t + 7.5, 12.0, 3.0), 1.5, white(1.0));
            }
        }
    }
}

/// The settings of the pills beside the island.
impl App {
    fn pill_items(&self) -> Vec<Item> {
        let i = &self.st.isle;
        let switch = |name, on: bool, f: fn(&mut crate::store::Isle) -> &mut bool| Item::Switch { name, on, go: act(move |a| { let b = f(&mut a.st.isle); *b = !*b }) };
        let mut all = vec![
            Item::Group(signs::VIEWS, "Pills beside it"),
            switch("Who uses the microphone and the camera", i.spy, |i| &mut i.spy),
            switch("Downloads", i.loads, |i| &mut i.loads),
            switch("A new version of Yugen", i.news, |i| &mut i.news),
            switch("The next appointment", i.meets, |i| &mut i.meets),
            switch("Only icons until you point at them", i.brief, |i| &mut i.brief),
        ];
        if i.meets { all.push(self.agenda_row()) }
        if i.meets && !self.st.agenda.link.is_empty() {
            const BEFORE: [u8; 3] = [5, 10, 30];
            all.push(Item::Choice { name: "It comes", names: vec!["5 min before", "10 min before", "30 min before"], chosen: BEFORE.iter().position(|b| *b == self.st.agenda.before).unwrap_or(1), go: BEFORE.map(|b| act(move |a| a.st.agenda.before = b)).into() });
        }
        all
    }

    /// Leads to the calendar whose appointments are shown.
    fn agenda_row(&self) -> Item {
        let more = if self.st.agenda.link.is_empty() { "Choose" } else if self.news.agenda.said.is_empty() { "Connected" } else { "No answer" };
        Item::Row { sign: signs::CALENDAR, name: "Your calendar".into(), more: more.into(), go: act(|a| a.open(Page::Agenda)) }
    }

    fn agenda_items(&self) -> Vec<Item> {
        let mut all = vec![Item::Title("Your calendar".into())];
        let said = |all: &mut Vec<Item>, text: &str| all.push(Item::Note(text.into()));
        if self.st.agenda.link.is_empty() {
            all.push(Item::Field { slot: 0, hint: "Its secret address" });
            if !self.panel.said.is_empty() { said(&mut all, &self.panel.said) }
            said(&mut all, "Google Calendar: Settings, then your calendar on the left, then \u{201C}Secret address in iCal format\u{201D}.");
            said(&mut all, "Outlook: Settings, Calendar, Shared calendars, publish it, then copy the ICS link.");
            said(&mut all, "Whoever has this address can read the calendar. It stays on this PC and is not part of a setup you share.");
            all.push(Item::Buttons(vec![("Cancel", false, act(|a| a.close_panel())), ("Connect", true, act(|a| a.keep_agenda()))]));
            return all;
        }
        let (dates, now) = (crate::ical::all(), day::now());
        if !self.news.agenda.said.is_empty() { said(&mut all, self.news.agenda.said) } else if self.agenda_waits() && dates.days.is_empty() { said(&mut all, "Looking") } else if dates.next.is_empty() { said(&mut all, "It is connected. There is nothing in the next weeks.") }
        for m in dates.next.iter().filter(|m| m.end > now).take(4) {
            let link = m.link.clone();
            all.push(Item::Row { sign: signs::CALENDAR, name: m.name.clone(), more: self.says_when(m, now), go: act(move |a| if let Some(l) = &link { a.close_panel(); index::open(l) }) });
        }
        all.push(Item::Line);
        all.push(Item::Row { sign: signs::REMOVE, name: "Disconnect it".into(), more: String::new(), go: act(|a| { a.agenda_from(String::new()); a.open(Page::Agenda) }) });
        all
    }

    /// The day and the time of an appointment in a few words.
    fn says_when(&self, m: &crate::ical::Meet, now: i64) -> String { crate::more::says_when(m, now, self.st.widgets.iter().find_map(|w| w.whole).unwrap_or_else(crate::store::whole_day)) }

    fn keep_agenda(&mut self) {
        let text = self.panel.fields[0].text.trim().to_string();
        if text.is_empty() { return }
        if crate::ical::address(&text).is_none() {
            self.panel.said = "That does not look right. It begins with https:// or webcal://".into();
            return self.panel.awake();
        }
        self.agenda_from(text);
        self.open(Page::Agenda);
    }

    /// Looking for a newer Yugen.
    fn fresh_items(&self) -> Vec<Item> {
        let n = &self.news.fresh;
        let mut all = vec![Item::Group(signs::STAR, "Updates")];
        if let Some(r) = &n.found {
            use crate::fresh::Stage::*;
            let more = match &n.stage { Ready if crate::fresh::can() => "Update".into(), Ready => "Opens GitHub".into(), Loading(part) => format!("{:.0}%", part * 100.0), Installing => "Opens again in a moment".into(), Failed(_) => "Try again".into() };
            all.push(Item::Row { sign: signs::BOLT, name: format!("Yugen {}", r.name), more, go: act(|a| a.fresh_go()) });
            if let Failed(why) = &n.stage { all.push(Item::Note(why.clone())) }
            let page = r.page.clone();
            all.push(Item::Row { sign: signs::NOTE, name: "What is new".into(), more: "Opens GitHub".into(), go: act(move |a| { a.close_panel(); index::open(&page) }) });
        }
        all.push(Item::Choice { name: "Look for a new version", names: vec!["Every day", "Every hour", "Never"], chosen: self.st.updates.every.min(2) as usize, go: (0..3).map(|i| act(move |a: &mut App| a.st.updates.every = i)).collect() });
        all.push(Item::Row { sign: signs::AGAIN, name: "Check now".into(), more: self.fresh_says(), go: act(|a| a.fresh_ask()) });
        all
    }
}

/// How far the text of a field is pushed to the left so the caret can be seen.
fn push(gpu: &Gpu, f: &Field, room: f32, style: Style) -> f32 { (gpu.measure(&f.text[..f.at], style, 1e5, 1).0 - room + 2.0).max(0.0) }

#[allow(clippy::too_many_arguments)]
pub fn draw_field(p: &mut Painter, area: Rect, f: &Field, hint: &str, active: bool, lit: bool, accent: Color, style: Style) {
    p.fill(area, area.h / 2.0, WELL);
    if active { p.frame(area, area.h / 2.0, alpha(bright(accent), 0.7), 1.5) }
    words_in(p, area, f, hint, active, lit, accent, style, 20.0);
}

/// The words, the caret and what is selected.
#[allow(clippy::too_many_arguments)]
pub fn words_in(p: &mut Painter, area: Rect, f: &Field, hint: &str, active: bool, lit: bool, accent: Color, style: Style, pad: f32) {
    let inner = rect(area.x + pad, area.y, area.w - 2.0 * pad, area.h);
    let y = area.y + (area.h - style.high()) / 2.0;
    p.says(area, || What::Is { kind: Says::Edit, name: Some(hint.into()), value: Some(f.text.clone()), on: None, level: None });
    p.clipped(rect(inner.x - 2.0, inner.y, inner.w + 4.0, inner.h), |p| {
        if f.text.is_empty() { p.text(hint, inner.x, y, inner.w, style, white(0.55), Side::Left, 1); }
        let x = inner.x - if active { push(p.gpu, f, inner.w, style) } else { 0.0 };
        let at = |i: usize| x + p.gpu.measure(&f.text[..i], style, 1e5, 1).0;
        let (from, to) = f.span();
        if active && from != to { p.fill(rect(at(from), y, at(to) - at(from), style.high()), 4.0, alpha(accent, 0.5)) }
        p.text(&f.text, x, y, if active { 1e5 } else { inner.w }, style, white(1.0), Side::Left, 1);
        if active && lit { p.fill(rect(at(f.at), y + 1.0, 2.0, style.high() - 2.0), 1.0, bright(accent)) }
    });
}

/// The place in the text nearest to a click.
pub fn place_in(gpu: &Gpu, f: &Field, area: Rect, x: f32, style: Style) -> usize {
    let to = x - area.x - 20.0 + push(gpu, f, area.w - 40.0, style);
    f.text.char_indices().map(|c| c.0).chain([f.text.len()]).min_by(|a, b| {
        let far = |i: usize| (gpu.measure(&f.text[..i], style, 1e5, 1).0 - to).abs();
        far(*a).total_cmp(&far(*b))
    }).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn colours_find_their_place_on_the_wheel() {
        for i in 0..20 { let at = i as f32 / 20.0; let far = (super::wheel(super::hue(at)) - at).abs(); assert!(far.min(1.0 - far) < 0.02, "{at}") }
        assert_eq!(super::hue(0.0) >> 16, 255);
    }

    #[test]
    fn shortcuts_have_names() {
        assert_eq!(super::keys((1, 0x20)), "Alt + Space");
        assert_eq!(super::keys((6, 0x4B)), "Ctrl + Shift + K");
        assert_eq!(super::keys((8, 0x74)), "Win + F5");
        assert_eq!((super::bound((12, 0x25)), super::bound((8, 0x51)), super::bound((0, 0))), ("Win + Shift + Arrows".into(), "Win + Q".into(), "None".into()));
        let mut o = crate::store::Order::default();
        o.rebind(3, (8, 0x51));
        assert_eq!((o.bind(0), o.bind(3), o.bind(1)), ((0, 0), (8, 0x51), (8, 0x54)));
    }
}
