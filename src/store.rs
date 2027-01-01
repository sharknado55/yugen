//! What Yugen remembers, in one file.

use crate::{day, signs};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::{fs, path::{Path, PathBuf}, sync::Mutex, time::{Duration, Instant}};
use crate::geo::{rect, Rect};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Kind { Focus, Todo, Timer, Water, Weather, Clock, Calendar, Note, Countdown, Routine, Done, Photo, Music, System, Apps, Search, Waves }

impl Kind {
    pub const ALL: [Kind; 17] = [
        Kind::Focus, Kind::Clock, Kind::Calendar, Kind::Todo, Kind::Routine, Kind::Done, Kind::Timer, Kind::Countdown,
        Kind::Note, Kind::Water, Kind::Weather, Kind::Music, Kind::Waves, Kind::Photo, Kind::Apps, Kind::Search, Kind::System,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Focus => "Focus", Kind::Todo => "To-do", Kind::Timer => "Focus timer", Kind::Water => "Water", Kind::Weather => "Weather",
            Kind::Clock => "Clock", Kind::Calendar => "Calendar", Kind::Note => "Note", Kind::Countdown => "Countdown", Kind::Routine => "Routine",
            Kind::Done => "Done today", Kind::Photo => "Photo", Kind::Music => "Music", Kind::System => "Computer", Kind::Apps => "Apps", Kind::Search => "Search", Kind::Waves => "Sound waves",
        }
    }

    pub fn sign(self) -> &'static str {
        match self {
            Kind::Focus => signs::FLAG, Kind::Todo => signs::LIST, Kind::Timer => signs::TIMER, Kind::Water => signs::DROP, Kind::Weather => signs::WEATHER,
            Kind::Clock => signs::CLOCK, Kind::Calendar => signs::CALENDAR, Kind::Note => signs::NOTE, Kind::Countdown => signs::HOURGLASS, Kind::Routine => signs::ROUTINE,
            Kind::Done => signs::DONE, Kind::Photo => signs::PHOTO, Kind::Music => signs::MUSIC, Kind::System => signs::GAUGE, Kind::Apps => signs::APPS, Kind::Search => signs::SEARCH, Kind::Waves => signs::WAVE,
        }
    }

    /// Whether everything on it can be made larger at once. The others fill their room by themselves, or have a size for their words.
    /// What shows the same in the bar.
    pub fn part(self) -> Option<Part> {
        Some(match self { Kind::Clock => Part::Clock, Kind::Weather => Part::Weather, Kind::Music | Kind::Waves => Part::Music, Kind::System => Part::Chip, Kind::Focus | Kind::Todo => Part::Task, Kind::Search => Part::Search, _ => return None })
    }

    pub fn grows(self) -> bool { matches!(self, Kind::Timer | Kind::Water | Kind::Weather | Kind::Routine | Kind::Done | Kind::Music) }

    /// Columns and rows it takes when it is new, and the fewest it can have.
    pub fn size(self) -> ((i32, i32), (i32, i32)) {
        match self {
            Kind::Focus => ((6, 4), (3, 2)),
            Kind::Todo => ((4, 3), (2, 2)),
            Kind::Timer | Kind::Countdown => ((4, 2), (2, 2)),
            Kind::Water | Kind::Weather => ((2, 2), (2, 2)),
            Kind::Clock => ((4, 2), (2, 1)),
            Kind::Calendar => ((3, 3), (3, 3)),
            Kind::Note | Kind::Photo => ((3, 3), (1, 1)),
            Kind::Routine | Kind::Done => ((3, 3), (2, 2)),
            Kind::Music => ((4, 2), (2, 1)),
            Kind::System => ((4, 2), (1, 1)),
            Kind::Apps => ((4, 1), (1, 1)),
            Kind::Search => ((5, 1), (2, 1)),
            Kind::Waves => ((4, 1), (1, 1)),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// One widget. Its place is in dp from the top left of the free area of its screen.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Widget {
    pub id: u32,
    pub kind: Kind,
    /// The name of its screen. Empty is the main one.
    pub screen: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Width and height of the free area it was placed in, in dp, and how much smaller everything was drawn there. All 0 when
    /// that is not known, see `lay.rs`.
    pub room: [f32; 3],

    // Choices. Each widget reads only its own.
    pub clock: bool,
    pub date: bool,
    pub task: bool,
    pub also: bool,
    pub middle: bool,
    pub face: u8,
    pub whole: Option<bool>,
    /// The size of its words, in percent.
    pub words: u16,
    pub one: bool,
    pub count: bool,
    pub minutes: u16,
    pub goal: u16,
    pub place: Option<Place>,
    pub fahrenheit: bool,
    pub hours: bool,
    pub days: bool,
    pub seconds: bool,
    /// What is written in a note, or what is counted down to.
    pub text: String,
    /// The day that is counted down to, such as 2026-12-31.
    pub day: String,
    pub picture: String,
    pub apps: Vec<crate::index::App>,
    pub names: bool,
    /// The steps of a routine, and those that were ticked on [day].
    pub steps: Vec<String>,
    pub ticked: Vec<String>,
    /// The words of the song, where they have room.
    pub lyrics: bool,
    /// What the computer says about itself.
    pub cpu: bool,
    pub gpu: bool,
    pub memory: bool,
    pub disk: bool,
    pub battery: bool,
    pub down: bool,
    pub up: bool,
    /// Whether its rings flow to a new number, instead of being there at once.
    pub flows: bool,

    // Its own look.
    /// 0 like everywhere, 1 clear, 2 frosted, 3 none at all.
    pub glass: u8,
    pub tint: Option<u32>,
    /// How strong the tint is and how dark the glass, in percent.
    pub strong: u8,
    pub dark: u8,
    /// How round its corners are, in percent. Nothing is like everywhere.
    pub round: Option<u8>,
    /// The colour of what is written on it: 0 white, 1 the accent, 2 black.
    pub ink: u8,
}

impl Default for Widget {
    fn default() -> Self {
        Widget {
            id: 0, kind: Kind::Focus, screen: String::new(), x: 0.0, y: 0.0, w: 0.0, h: 0.0, room: [0.0; 3],
            clock: true, date: true, task: true, also: false, middle: false, face: 0, whole: None, words: 100,
            one: true, count: true, minutes: 25, goal: 8, place: None, fahrenheit: false, hours: true, days: true, seconds: false,
            text: String::new(), day: String::new(), picture: String::new(), apps: Vec::new(), names: false, steps: Vec::new(), ticked: Vec::new(),
            lyrics: true, cpu: true, gpu: false, memory: true, disk: true, battery: true, down: false, up: false, flows: true,
            glass: 0, tint: None, strong: 45, dark: 0, round: None, ink: 0,
        }
    }
}

/// The small steps of a task that are left, and how many are done.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Task {
    pub name: String,
    pub done: usize,
    pub steps: Vec<String>,
}

impl Task {
    /// What to do now: the next small step, or the task itself.
    pub fn now(&self) -> &str { self.steps.first().unwrap_or(&self.name) }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Glass {
    Liquid,
    Frosted,
    /// No glass, only a dark pane.
    Plain,
    /// Even tones of the accent, without anything that shines through.
    Material,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Icons { White, Accent, Colour }

/// How everything looks. The numbers go from 0 to 1 unless it says otherwise.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Look {
    pub glass: Glass,
    /// Frosted glass that bends light at its edges like the liquid one.
    pub real: bool,
    /// Whether the programs behind glass can be seen in it, not only the wallpaper.
    pub through: bool,
    /// How much clear glass is blurred, and how much frost is.
    pub haze: f32,
    pub blur: f32,
    /// Bending, shine and colours: 0.5 is how they were made.
    pub bend: f32,
    pub shine: f32,
    pub rainbow: f32,
    pub vivid: f32,
    pub dark: f32,
    pub stain: f32,
    /// How round widgets and panels are: 0.5 is how they were made.
    pub round: f32,
    /// The accent. Nothing takes it from the wallpaper.
    pub accent: Option<u32>,
    /// The name of the font. Nothing is Google Sans Flex.
    pub font: String,
    pub icons: Icons,
    /// How fast things move: 0.5 is how they were made, 0 is not at all.
    pub speed: f32,
}

/// The colour of Yugen.
pub const PURPLE: u32 = 0xA77BFF;

impl Default for Look {
    fn default() -> Self {
        Look { glass: Glass::Liquid, real: false, through: true, haze: 0.0, blur: 0.4, bend: 0.5, shine: 0.5, rainbow: 0.5, vivid: 0.5, dark: 0.0, stain: 0.0, round: 0.5, accent: Some(PURPLE), font: String::new(), icons: Icons::White, speed: 0.5 }
    }
}

impl Look {
    /// Numbers from a file may be anything.
    pub fn checked(mut self) -> Look {
        for n in [&mut self.haze, &mut self.blur, &mut self.bend, &mut self.shine, &mut self.rainbow, &mut self.vivid, &mut self.dark, &mut self.stain, &mut self.round, &mut self.speed] {
            *n = if n.is_finite() { n.clamp(0.0, 1.0) } else { 0.5 };
        }
        self
    }
}

/// Something that can stand in the bar.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Part { Start, Search, Task, Apps, Hidden, Bell, Net, Sound, Battery, Clock, Music, Weather, Chip, Keys, Views, Desktop, Snip, Files, Trash, Settings, Power }

impl Part {
    pub const ALL: [Part; 21] = [
        Part::Start, Part::Search, Part::Task, Part::Apps, Part::Hidden, Part::Bell, Part::Net, Part::Sound, Part::Battery, Part::Clock, Part::Music,
        Part::Weather, Part::Chip, Part::Keys, Part::Views, Part::Desktop, Part::Snip, Part::Files, Part::Trash, Part::Settings, Part::Power,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Part::Start => "Start", Part::Search => "Search", Part::Task => "The one task", Part::Apps => "Apps", Part::Hidden => "Hidden icons", Part::Bell => "Notifications",
            Part::Net => "Network", Part::Sound => "Sound", Part::Battery => "Battery", Part::Clock => "Clock", Part::Music => "Music", Part::Weather => "Weather",
            Part::Chip => "Processor", Part::Keys => "Keyboard language", Part::Views => "Open windows", Part::Desktop => "Show desktop", Part::Snip => "Screenshot",
            Part::Files => "Downloads", Part::Trash => "Recycle bin", Part::Settings => "Settings", Part::Power => "Power",
        }
    }

    pub fn sign(self) -> &'static str {
        match self {
            Part::Start => signs::DRAWER, Part::Search => signs::SEARCH, Part::Task => signs::FLAG, Part::Apps => signs::APPS, Part::Hidden => signs::UP, Part::Bell => signs::BELL,
            Part::Net => signs::WIFI, Part::Sound => signs::SOUND, Part::Battery => signs::BATTERY, Part::Clock => signs::CLOCK, Part::Music => signs::MUSIC, Part::Weather => signs::WEATHER,
            Part::Chip => signs::CHIP, Part::Keys => signs::KEYS, Part::Views => signs::VIEWS, Part::Desktop => signs::DESKTOP, Part::Snip => signs::SNIP,
            Part::Files => signs::FOLDER, Part::Trash => signs::REMOVE, Part::Settings => signs::SETTINGS, Part::Power => signs::QUIT,
        }
    }
}

/// The edge of the screen the bar is at. In its own measures the bar always lies the same way: the first number goes along that
/// edge, the second one ends at it.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Edge { #[default] Bottom, Top, Left, Right }

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right];

    /// The bar stands upright.
    pub fn side(self) -> bool { matches!(self, Edge::Left | Edge::Right) }

    /// From the measures of the bar to those of its window, which reaches [deep] into the screen.
    pub fn out(self, r: Rect, deep: f32) -> Rect {
        match self {
            Edge::Bottom => r,
            Edge::Top => rect(r.x, deep - r.bottom(), r.w, r.h),
            Edge::Left => rect(deep - r.bottom(), r.x, r.h, r.w),
            Edge::Right => rect(r.y, r.x, r.h, r.w),
        }
    }

    /// The other way.
    pub fn back(self, x: f32, y: f32, deep: f32) -> (f32, f32) {
        match self { Edge::Bottom => (x, y), Edge::Top => (x, deep - y), Edge::Left => (y, deep - x), Edge::Right => (y, x) }
    }

    /// The way to the edge.
    pub fn way(self) -> (f32, f32) { match self { Edge::Bottom => (0.0, 1.0), Edge::Top => (0.0, -1.0), Edge::Left => (-1.0, 0.0), Edge::Right => (1.0, 0.0) } }

    /// What of [all] is not behind [bar], up to whole pixels.
    pub fn beside(self, all: Rect, bar: Rect) -> Rect {
        let (mut x, mut y, mut right, mut bottom) = (all.x, all.y, all.right(), all.bottom());
        match self { Edge::Bottom => bottom = bar.y.floor(), Edge::Top => y = bar.bottom().ceil(), Edge::Left => x = bar.right().ceil(), Edge::Right => right = bar.x.floor() }
        rect(x, y, right - x, bottom - y)
    }

    /// Where something of this size stands that comes out of [home], in front of the bar, whose menus begin at [front].
    pub fn front(self, front: f32, home: Rect, w: f32, h: f32, all: Rect, gap: f32) -> Rect {
        let (x, y) = home.middle();
        let (x, y) = match self { Edge::Bottom => (x - w / 2.0, front - h), Edge::Top => (x - w / 2.0, front), Edge::Left => (front, y - h / 2.0), Edge::Right => (front - w, y - h / 2.0) };
        rect(x.min(all.right() - w - gap).max(all.x + gap), y.min(all.bottom() - h - gap).max(all.y + gap), w, h)
    }
}

/// The bar in place of the taskbar, and what it shows.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Bar {
    pub on: bool,
    /// It goes away until the pointer is at its edge.
    pub hides: bool,
    pub previews: bool,
    pub percent: bool,
    pub date: bool,
    pub seconds: bool,
    /// Dots under apps that are open.
    pub dots: bool,
    /// Grows to the full width over a maximized window.
    pub grows: bool,
    /// What stands on the left, in the middle and on the right.
    pub parts: [Vec<Part>; 3],
    pub edge: Edge,
    /// Its height, its distance from the edge and the size of the app icons, in dp.
    pub high: f32,
    pub lift: f32,
    pub icon: f32,
    /// How much of the screen it takes at least.
    pub long: f32,
    /// The space for one app, in dp.
    pub slot: f32,
    /// The colour of the battery: 0 the accent, 1 white, 2 green.
    pub cell: u8,
    /// Every screen has one, not only the main one.
    pub every: bool,
    /// Alt + Tab shows the windows on glass instead of the way Windows does it.
    pub switch: bool,
    /// What the sound looks like behind the song: 0 nothing, 1 a wave, 2 bars, 3 hills.
    pub wave: u8,

    // From before the parts could be moved. Only read, never written.
    #[serde(skip_serializing)]
    pub task: bool,
    #[serde(skip_serializing)]
    pub hidden: bool,
    #[serde(skip_serializing)]
    pub bell: bool,
    #[serde(skip_serializing)]
    pub net: bool,
    #[serde(skip_serializing)]
    pub sound: bool,
    #[serde(skip_serializing)]
    pub battery: bool,
}

impl Default for Bar {
    fn default() -> Self {
        Bar {
            on: true, hides: false, previews: true, percent: true, date: true, seconds: false, dots: true, grows: true, parts: Default::default(), edge: Edge::Bottom, high: 56.0, lift: 8.0, icon: 25.0, long: 0.84, slot: 50.0, cell: 0, every: true, switch: true, wave: 1,
            task: true, hidden: true, bell: true, net: true, sound: true, battery: true,
        }
    }
}

impl Bar {
    /// Fills in the parts where a file has none yet, and holds the sizes to what can be drawn.
    pub fn checked(mut self) -> Bar {
        if self.parts.iter().all(Vec::is_empty) {
            let some = |all: &[(Part, bool)]| all.iter().filter(|p| p.1).map(|p| p.0).collect();
            self.parts = [
                some(&[(Part::Start, true), (Part::Task, self.task)]),
                vec![Part::Apps],
                some(&[(Part::Hidden, self.hidden), (Part::Bell, self.bell), (Part::Net, self.net), (Part::Sound, self.sound), (Part::Battery, self.battery), (Part::Clock, true), (Part::Search, true)]),
            ];
            (self.task, self.hidden, self.bell, self.net, self.sound, self.battery) = (true, true, true, true, true, true);
        }
        let mut seen = Vec::new();
        for side in &mut self.parts { side.retain(|p| { let new = !seen.contains(p); seen.push(*p); new }) }
        for (n, from, to, usual) in [(&mut self.high, 44.0, 72.0, 56.0), (&mut self.lift, 0.0, 24.0, 8.0), (&mut self.icon, 18.0, 36.0, 25.0), (&mut self.long, 0.3, 1.0, 0.84), (&mut self.slot, 40.0, 70.0, 50.0)] {
            *n = if n.is_finite() { n.clamp(from, to) } else { usual };
        }
        self
    }

    pub fn has(&self, part: Part) -> bool { self.parts.iter().any(|side| side.contains(&part)) }

    pub fn take(&mut self, part: Part) { for side in &mut self.parts { side.retain(|p| *p != part) } }

    /// Puts a part where it usually is.
    pub fn put(&mut self, part: Part) {
        self.take(part);
        match part {
            Part::Start => self.parts[0].insert(0, part),
            Part::Task | Part::Music | Part::Weather | Part::Views | Part::Desktop | Part::Files | Part::Trash => self.parts[0].push(part),
            Part::Apps => self.parts[1].push(part),
            Part::Search | Part::Power | Part::Settings | Part::Snip => self.parts[2].push(part),
            _ => self.parts[2].insert(0, part),
        }
    }
}

/// The dynamic island at the top of the screen.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Isle {
    pub on: bool,
    /// What is there while nothing is going on: 0 nothing, 1 an empty pill, 2 a pill with parts.
    pub idle: u8,
    pub parts: Vec<Part>,
    pub date: bool,
    /// It opens with a click instead of under the pointer.
    pub click: bool,
    /// It hides until the pointer is at the edge.
    pub shy: bool,
    /// 0 glass, 1 black, 2 the accent.
    pub skin: u8,
    /// 0 a pill that floats, 1 a notch in the edge of the screen, 2 a notch whose sides run up to the edge like a ramp.
    pub shape: u8,
    pub music: bool,
    pub timer: bool,
    /// Sound and brightness.
    pub levels: bool,
    pub power: bool,
    pub size: f32,
    /// Its distance from the edge, in dp.
    pub lift: f32,
    /// It keeps what is copied or dragged onto it. And the files that were laid there.
    pub shelf: bool,
    /// Headphones or speakers that were connected.
    pub ears: bool,
    /// The page it opens on: 0 what is going on, then those of [crate::isle::FIRST].
    pub first: u8,
    pub files: Vec<String>,
    /// How many seconds it stays open when a smaller page left the pointer outside.
    pub stays: f32,
    /// The pills beside it: who uses the microphone and the camera, what is downloaded, the next appointment, a new version.
    pub spy: bool,
    pub loads: bool,
    pub meets: bool,
    /// They are only signs until the pointer is on one.
    pub brief: bool,
    pub news: bool,
}

/// The appointments of a calendar on the internet. The address is a secret, so it is never a part of a setup.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Agenda {
    pub link: String,
    /// How many minutes before it begins the next one is shown.
    pub before: u8,
}
impl Default for Agenda { fn default() -> Self { Agenda { link: String::new(), before: 10 } } }

/// Looking for a newer Yugen.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Updates {
    /// 0 every day, 1 every hour, 2 never.
    pub every: u8,
    /// When it worked last, in milliseconds since 1970.
    pub checked: i64,
    /// The newer one that was found then, if there was one.
    pub found: String,
    /// A version that somebody did not want yet, and until when.
    pub later: String,
    pub until: i64,
}

/// For programs that work with the computer on somebody's behalf.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Agents {
    /// Yugen holds still while one clicks in it.
    pub calm: bool,
    /// They may give orders from a command line.
    pub orders: bool,
}

impl Default for Agents { fn default() -> Self { Agents { calm: true, orders: false } } }

/// Something on the shelf that stays for good.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pin {
    pub file: String,
    pub text: String,
    /// The number of a picture, which has a file of its own.
    pub picture: u64,
    pub laid: bool,
}

impl Default for Isle {
    fn default() -> Self { Isle { on: true, idle: 0, parts: vec![Part::Clock, Part::Weather, Part::Battery], date: false, click: false, shy: false, skin: 0, shape: 0, music: true, timer: true, levels: true, power: true, size: 1.0, lift: 7.0, shelf: true, ears: true, first: 0, files: Vec::new(), stays: 1.5, spy: true, loads: true, meets: true, brief: true, news: true } }
}

impl Isle {
    pub fn checked(mut self) -> Isle {
        let mut seen = Vec::new();
        self.parts.retain(|p| { let new = crate::isle::PARTS.contains(p) && !seen.contains(p); seen.push(*p); new });
        self.files.truncate(40);
        self.stays = if self.stays.is_finite() { self.stays.clamp(0.3, 5.0) } else { 1.5 };
        if self.first as usize > crate::isle::FIRST.len() { self.first = 0 }
        self.size = if self.size.is_finite() { self.size.clamp(0.8, 1.4) } else { 1.0 };
        self.lift = if self.lift.is_finite() { self.lift.clamp(0.0, 24.0) } else { 7.0 };
        self
    }

    /// Whether a part can be seen.
    pub fn has(&self, part: Part) -> bool { self.on && self.idle == 2 && self.parts.contains(&part) }
}

/// The words of the song that is playing.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Words {
    pub on: bool,
    /// Who is asked, by its place in the names of [lyrics].
    pub from: u8,
    /// The line that is sung now stands in the small island too.
    pub small: bool,
}

/// How the Start menu looks.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Menu {
    pub cols: u8,
    /// How high it is at most, in dp.
    pub high: f32,
    pub names: bool,
    pub often: bool,
    pub all: bool,
    /// In the middle of the screen, or above its button.
    pub middle: bool,
}

impl Default for Menu {
    fn default() -> Self { Menu { cols: 6, high: 744.0, names: true, often: true, all: true, middle: false } }
}

impl Menu {
    pub fn checked(mut self) -> Menu {
        self.cols = self.cols.clamp(4, 9);
        self.high = if self.high.is_finite() { self.high.clamp(420.0, 1000.0) } else { 744.0 };
        self
    }
}

/// How one wallpaper becomes the next one: whether it flows at all, which way, and how many seconds that takes.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Ink {
    pub on: bool,
    /// Each change takes another one of the ways, instead of [style].
    pub shuffle: bool,
    pub style: u8,
    pub time: f32,
}
impl Default for Ink { fn default() -> Ink { Ink { on: true, shuffle: true, style: 0, time: 1.6 } } }

/// What keys do in a layout, with the ones it starts with: Alt 1, Ctrl 2, Shift 4, Win 8, and the key. The left arrow stands for all four.
pub const BINDS: [(&str, (u32, u32)); 8] = [
    ("Close the window", (8, 0x51)), ("Tiling on or off", (8, 0x54)), ("Next layout", (12, 0x54)), ("Let a window float", (8, 0x46)), ("Turn the split", (8, 0x4F)),
    ("Go to a window", (8, 0x25)), ("Move a window", (12, 0x25)), ("Resize a window", (9, 0x25)),
];

/// A window that was tiled: its program, where it lay before and where its tile was, in pixels of the screen.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Lay {
    pub program: String,
    /// What can be seen of it.
    pub place: [i32; 4],
    /// The same with its clear edges. For a maximized one the place it gets when it is made smaller.
    pub full: [i32; 4],
    pub whole: bool,
    pub tile: [i32; 4],
}

/// How windows share the screen, and the overview of them.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Order {
    pub layout: Layout,
    /// The one that Win + T brings back.
    pub last: Layout,
    /// The room between them and at the edges of the screen, in dp.
    pub gap: f32,
    pub edge: f32,
    /// How round their corners are. Nothing leaves them as Windows draws them.
    pub round: f32,
    /// A rim of light around the one in use, how thick its line is and how much it glows.
    pub rim: bool,
    pub line: f32,
    pub glow: f32,
    /// Whether they glide, how fast, and how far they swing past their place.
    pub moves: bool,
    pub pace: f32,
    pub bounce: f32,
    /// How a new one comes: 0 it grows, 1 it slides in, 2 it fades in.
    pub opens: u8,
    /// How much of the screen the main window has in the master layout.
    pub share: f32,
    /// Whether the keys below do something, and which they are. See BINDS for what each is for.
    pub keys: bool,
    pub binds: Vec<(u32, u32)>,
    /// Programs that always lie free.
    pub free: Vec<String>,
    /// Win + Tab opens the overview.
    pub tab: bool,
    /// Opening a scene minimizes everything that is not in it.
    pub clears: bool,
}

impl Order {
    /// The keys for one of BINDS. Nothing is 0.
    pub fn bind(&self, i: usize) -> (u32, u32) { self.binds.get(i).copied().unwrap_or(BINDS[i].1) }
    /// Gives it other keys. Whatever had them is left without.
    pub fn rebind(&mut self, i: usize, to: (u32, u32)) {
        let mut all: Vec<_> = (0..BINDS.len()).map(|i| self.bind(i)).collect();
        for b in &mut all { if *b == to { *b = (0, 0) } }
        all[i] = to;
        self.binds = all;
    }
}

impl Default for Order {
    fn default() -> Self {
        Order {
            layout: Layout::Drift, last: Layout::Dwindle, gap: 10.0, edge: 10.0, round: 12.0, rim: true, line: 2.5, glow: 0.6, moves: true, pace: 1.0, bounce: 0.3, opens: 0, share: 0.55,
            keys: true, binds: BINDS.iter().map(|b| b.1).collect(), free: Vec::new(), tab: true, clears: true,
        }
    }
}

/// Who decides where windows lie. In the first one everybody does it by hand, as Windows always had it.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub enum Layout { #[default] Drift, Dwindle, Master, Columns, Grid }

impl Layout {
    pub const ALL: [Layout; 5] = [Layout::Drift, Layout::Dwindle, Layout::Master, Layout::Columns, Layout::Grid];
    pub const NAMES: [&'static str; 5] = ["Drift", "Dwindle", "Master", "Columns", "Grid"];
}

impl Order {
    pub fn checked(mut self) -> Order {
        let d = Order::default();
        for (v, usual, from, to) in [
            (&mut self.gap, d.gap, 0.0, 40.0), (&mut self.edge, d.edge, 0.0, 60.0), (&mut self.round, d.round, 0.0, 28.0), (&mut self.line, d.line, 1.0, 6.0), (&mut self.glow, d.glow, 0.0, 1.0),
            (&mut self.pace, d.pace, 0.3, 2.0), (&mut self.bounce, d.bounce, 0.0, 1.0), (&mut self.share, d.share, 0.3, 0.75),
        ] { *v = if v.is_finite() { v.clamp(from, to) } else { usual } }
        if self.last == Layout::Drift { self.last = Layout::Dwindle }
        self
    }

    pub fn tiled(&self) -> bool { self.layout != Layout::Drift }

    /// The spring that carries the windows.
    pub fn glide(&self) -> crate::motion::Kind { (1.0 - 0.5 * self.bounce, 2070.0 * self.pace * self.pace) }
}

/// A pinned app in the Start menu, or a folder when there are more.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Tile {
    pub name: String,
    pub apps: Vec<crate::index::App>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct State {
    pub widgets: Vec<Widget>,
    pub tasks: Vec<Task>,
    /// Glasses drunk, and on which day.
    pub water: u16,
    pub water_day: String,
    /// When the timer ends, in milliseconds since 1970. 0 when it is off.
    pub timer_end: i64,
    /// Milliseconds left while it is paused.
    pub timer_left: i64,
    pub timer_whole: i64,
    pub look: Look,
    /// From before there was more than one switch. Only read, never written.
    #[serde(skip_serializing)]
    liquid: Option<bool>,
    pub snap: bool,
    /// What was ticked today, the newest last, and which day that is.
    pub done: Vec<String>,
    pub done_day: String,
    pub menu: Menu,
    /// The place whose weather the bar shows.
    pub place: Option<Place>,
    /// The name of the setup in use, if it was kept.
    pub setup: String,
    /// The shortcut for the search: Alt 1, Ctrl 2, Shift 4, Win 8, and the key.
    pub keys: (u32, u32),
    pub engine: usize,
    /// How often each app was opened from the search.
    pub used: Vec<(String, u32)>,
    /// Whether the welcome was read.
    pub welcomed: bool,
    pub bar: Bar,
    pub isle: Isle,
    pub order: Order,
    pub scenes: Vec<crate::scenes::Scene>,
    pub agenda: Agenda,
    pub updates: Updates,
    pub agents: Agents,
    /// What is pinned on the shelf of the island.
    pub clips: Vec<Pin>,
    pub lyrics: Words,
    /// A film that is shown instead of the wallpaper. Empty without one.
    pub film: String,
    /// The film stands still while the computer runs on its battery.
    pub film_saves: bool,
    /// It stands still behind a maximized window.
    pub film_rests: bool,
    /// How one wallpaper becomes the next one.
    pub ink: Ink,
    /// The pointer stirs the wallpapers of Afterglow.
    pub film_stirs: bool,
    /// A right click on the empty desktop opens the menu of Yugen.
    pub right: bool,
    /// Everything live stands still.
    pub game: bool,
    /// It does so by itself while a game runs.
    pub game_auto: bool,
    /// The apps that always stay in the bar. Nothing until those of Windows were read.
    pub pins: Option<Vec<crate::index::App>>,
    /// What is pinned in the Start menu. Nothing until it was opened once.
    pub tiles: Option<Vec<Tile>>,
    /// Where windows lay before they were tiled. Most apps open again where they were last, and that can be a tile.
    pub lay: Vec<Lay>,
}

impl Default for State {
    fn default() -> Self {
        State {
            widgets: Vec::new(), tasks: Vec::new(), water: 0, water_day: String::new(), timer_end: 0, timer_left: 0, timer_whole: 0,
            look: Look::default(), liquid: None, snap: true, done: Vec::new(), done_day: String::new(), menu: Menu::default(), place: None, setup: String::new(), keys: (1, 0x20), engine: 0, used: Vec::new(), welcomed: false, bar: Bar::default(), agenda: Agenda::default(), updates: Updates::default(), agents: Agents::default(), order: Order::default(), scenes: Vec::new(), lay: Vec::new(), isle: Isle::default(), clips: Vec::new(), lyrics: Words::default(), film: String::new(), film_saves: true, film_rests: true, ink: Ink::default(), film_stirs: true, right: true, game: false, game_auto: true, pins: None, tiles: None,
        }
    }
}

pub const ENGINES: [(&str, &str); 4] = [
    ("Google", "https://www.google.com/search?q="),
    ("DuckDuckGo", "https://duckduckgo.com/?q="),
    ("Bing", "https://www.bing.com/search?q="),
    ("Brave", "https://search.brave.com/search?q="),
];

fn bring_along(from: &Path, to: &Path) {
    if to.join("state.json").exists() || !from.join("state.json").exists() { return }
    fn all(from: &Path, to: &Path) -> std::io::Result<()> {
        fs::create_dir_all(to)?;
        for f in fs::read_dir(from)?.flatten() {
            let (from, to) = (f.path(), to.join(f.file_name()));
            // The settings come last, so a copy that was cut short starts over.
            if f.file_name() == "state.json" { continue }
            if from.is_dir() { all(&from, &to)? } else { fs::copy(from, to)?; }
        }
        Ok(())
    }
    let _ = all(from, to);
    if let Ok(bytes) = fs::read(from.join("state.json")) { let _ = put(&to.join("state.json"), &bytes); }
}

/// Writes a file so that it is either the old one or the whole new one, even when the power goes off. Without the wait for the
/// disk Windows may keep the name and lose what is in it, and the file is nothing but zeros afterwards.
pub fn put(file: &Path, what: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = file.parent() { fs::create_dir_all(folder)? }
    let new = file.with_file_name(format!("new-{}", file.file_name().unwrap_or_default().to_string_lossy()));
    let done = fs::File::create(&new).and_then(|mut to| { std::io::Write::write_all(&mut to, what)?; to.sync_all() }).and_then(|_| fs::rename(&new, file));
    if done.is_err() { let _ = fs::remove_file(&new); }
    done
}

/// How the settings were found.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Found { Fine, New, /** Only the second copy could be read, or one from another day. */ Copy, /** Some of it made no sense and was left out. */ Mended, /** Damaged, and there was no copy. */ Lost }

/// The settings are there but could neither be read nor copied. They have to be put aside before anything is written.
static ASIDE: AtomicBool = AtomicBool::new(false);

/// Reads as much of the settings as makes sense. What doesn't is left out, down to a single widget, instead of all the rest going
/// with it. Says whether something was missing. Nothing at all when it isn't even JSON.
fn read(bytes: &[u8]) -> Option<(State, bool)> {
    use serde_json::{Map, Value};
    if let Ok(st) = serde_json::from_slice(bytes) { return Some((st, false)) }
    let Value::Object(all) = serde_json::from_slice(bytes).ok()? else { return None };
    let fits = |key: &str, v: &Value| serde_json::from_value::<State>(Value::Object(Map::from_iter([(key.to_string(), v.clone())]))).is_ok();
    let mut good = Map::new();
    for (key, v) in all {
        if fits(&key, &v) { good.insert(key, v); continue }
        let some = match v {
            Value::Array(list) => Value::Array(list.into_iter().filter(|one| fits(&key, &Value::Array(vec![one.clone()]))).collect()),
            Value::Object(parts) => Value::Object(parts.into_iter().filter(|(k, one)| fits(&key, &Value::Object(Map::from_iter([(k.clone(), one.clone())])))).collect()),
            _ => continue,
        };
        if fits(&key, &some) { good.insert(key, some); }
    }
    Some((serde_json::from_value(Value::Object(good)).ok()?, true))
}

static TURN: AtomicU64 = AtomicU64::new(0);
/// The last turn that was written, and when the second copy was.
static LAST: Mutex<(u64, Option<Instant>)> = Mutex::new((0, None));

impl State {
    /// `SERENITY_HOME` moves everything elsewhere, for trying things out.
    pub fn folder() -> PathBuf {
        std::env::var_os("SERENITY_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Yugen"))
    }

    /// Where everything was while it was called Serenity.
    pub fn old() -> PathBuf { PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Serenity") }

    /// Takes everything along from there, once. The old folder stays as it is.
    pub fn move_in() { if std::env::var_os("SERENITY_HOME").is_none() { bring_along(&Self::old(), &Self::folder()) } }

    pub fn load() -> (State, Found) {
        let (st, found) = Self::load_from(&Self::folder());
        // One more copy from another day, in case something goes wrong that the other two take part in.
        if found == Found::Fine { std::thread::spawn(|| Self::daily(&Self::folder())); }
        (st.checked(), found)
    }

    fn daily(folder: &Path) {
        let day = folder.join("state-day.json");
        if fs::metadata(&day).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() < 20 * 3600) { return }
        if let Some(bytes) = fs::read(folder.join("state.json")).ok().filter(|b| read(b).is_some()) { let _ = put(&day, &bytes); }
    }

    fn load_from(folder: &Path) -> (State, Found) {
        let (file, damaged) = (folder.join("state.json"), folder.join("state-damaged.json"));
        let look = |f: &Path| {
            // Right after Windows starts, something else may be looking at it.
            let mut bytes = fs::read(f);
            for _ in 0..20 { if bytes.is_ok() || !f.exists() { break } std::thread::sleep(Duration::from_millis(50)); bytes = fs::read(f) }
            read(&bytes.ok()?)
        };
        if let Some((st, part)) = look(&file) {
            if part { let _ = fs::copy(&file, damaged); return (st, Found::Mended) }
            // Yugen 1.0 went on with nothing at all after its file was damaged, and kept that.
            let old = folder.join("state-unreadable.json");
            if !st.widgets.is_empty() || st.bar.on || !old.exists() { return (st, Found::Fine) }
            let _ = fs::rename(old, damaged);
            return (State::default(), Found::Lost);
        }
        // Never write over something that could not be read.
        let there = file.exists();
        if there && fs::copy(&file, damaged).is_err() { ASIDE.store(true, Relaxed) }
        match ["state-copy.json", "state-day.json"].iter().find_map(|f| look(&folder.join(f))) { Some((st, _)) => (st, Found::Copy), None => (State::default(), if there { Found::Lost } else { Found::New }) }
    }

    pub fn checked(mut self) -> State {
        if self.liquid.take() == Some(false) { self.look.glass = Glass::Frosted }
        (self.look, self.bar, self.menu, self.isle) = (self.look.checked(), self.bar.checked(), self.menu.checked(), self.isle.checked());
        self.order = self.order.checked();
        self.scenes.retain(|s| s.good());
        self
    }

    /// Saves it without keeping anyone waiting.
    pub fn keep(&self) {
        let (now, turn) = (self.clone(), TURN.fetch_add(1, Relaxed) + 1);
        crate::aside(move || now.write(turn));
    }

    pub fn save(&self) { self.write(TURN.fetch_add(1, Relaxed) + 1) }

    fn write(&self, turn: u64) {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        // A newer one was faster, or is on its way. The disk takes a moment for each.
        if turn < last.0 || turn < TURN.load(Relaxed) { return }
        last.0 = turn;
        let folder = Self::folder();
        let Ok(text) = serde_json::to_string_pretty(self) else { return };
        let file = folder.join("state.json");
        if ASIDE.load(Relaxed) {
            if file.exists() && fs::rename(&file, folder.join(format!("state-aside-{}.json", crate::day::now()))).is_err() { return }
            ASIDE.store(false, Relaxed);
        }
        // Something else may be looking at the file just now, a virus scanner for example.
        if (0..5).all(|n| { if n > 0 { std::thread::sleep(Duration::from_millis(80)) } put(&file, text.as_bytes()).is_err() }) { return }
        // The second copy comes after the first is safe, so one of them always is.
        if last.1.is_none_or(|t| t.elapsed().as_secs() >= 600) && put(&folder.join("state-copy.json"), text.as_bytes()).is_ok() { last.1 = Some(Instant::now()) }
    }

    /// Whether anything shows the wallpaper at all.
    pub fn glassy(&self) -> bool { !matches!(self.look.glass, Glass::Plain | Glass::Material) || self.widgets.iter().any(|w| matches!(w.glass, 1 | 2)) }

    /// Whether any glass shows the wallpaper itself.
    pub fn clear(&self) -> bool { self.look.glass == Glass::Liquid || self.widgets.iter().any(|w| w.glass == 1) }

    pub fn widget(&self, id: u32) -> Option<&Widget> { self.widgets.iter().find(|w| w.id == id) }
    pub fn widget_mut(&mut self, id: u32) -> Option<&mut Widget> { self.widgets.iter_mut().find(|w| w.id == id) }
    pub fn free_id(&self) -> u32 { self.widgets.iter().map(|w| w.id).max().unwrap_or(0) + 1 }

    pub fn glasses(&self) -> u16 { if self.water_day == day::today() { self.water } else { 0 } }

    pub fn drink(&mut self, by: i32) {
        self.water = (self.glasses() as i32 + by).clamp(0, 99) as u16;
        self.water_day = day::today();
    }

    /// Ticks the next small step, and the task with its last one.
    pub fn finish(&mut self, name: &str) {
        let Some(at) = self.tasks.iter().position(|t| t.name == name) else { return };
        self.did(self.tasks[at].now().to_string());
        let task = &mut self.tasks[at];
        if task.steps.len() > 1 {
            task.steps.remove(0);
            task.done += 1;
        } else { self.tasks.remove(at); }
    }

    fn did(&mut self, what: String) {
        let today = day::today();
        if self.done_day != today { (self.done, self.done_day) = (Vec::new(), today) }
        self.done.push(what);
    }

    pub fn done_today(&self) -> &[String] { if self.done_day == day::today() { &self.done } else { &[] } }

    /// Ticks a step of a routine, or takes the tick away again. A new day starts with none.
    pub fn step(&mut self, id: u32, step: &str) {
        let today = day::today();
        let Some(w) = self.widget_mut(id) else { return };
        if w.day != today { (w.ticked, w.day) = (Vec::new(), today) }
        match w.ticked.iter().position(|t| t == step) { Some(at) => { w.ticked.remove(at); } None => w.ticked.push(step.into()) }
    }

    /// Makes a task the one thing to do now.
    pub fn promote(&mut self, name: &str) {
        if let Some(at) = self.tasks.iter().position(|t| t.name == name) {
            let task = self.tasks.remove(at);
            self.tasks.insert(0, task);
        }
    }

    /// Milliseconds until the timer ends: 0 when it is off, below 0 once it ran out.
    pub fn time_left(&self) -> i64 {
        if self.timer_left > 0 { return self.timer_left }
        if self.timer_end == 0 { return 0 }
        match self.timer_end - day::now() { 0 => -1, left => left }
    }

    pub fn paused(&self) -> bool { self.timer_left > 0 }

    pub fn start_timer(&mut self, minutes: u16) {
        self.timer_whole = minutes as i64 * 60_000;
        self.timer_end = day::now() + self.timer_whole;
        self.timer_left = 0;
    }

    pub fn pause_timer(&mut self) {
        if self.paused() {
            self.timer_end = day::now() + self.timer_left;
            self.timer_left = 0;
        } else if self.time_left() > 0 {
            self.timer_left = self.time_left();
            self.timer_end = 0;
        }
    }

    pub fn stop_timer(&mut self) {
        self.timer_end = 0;
        self.timer_left = 0;
    }

    pub fn opened(&mut self, app: &str) {
        match self.used.iter_mut().find(|u| u.0 == app) {
            Some(u) => u.1 += 1,
            None => self.used.push((app.into(), 1)),
        }
    }

    pub fn uses(&self, app: &str) -> u32 { self.used.iter().find(|u| u.0 == app).map_or(0, |u| u.1) }
}

/// Whether Windows shows 24 hours.
pub fn whole_day() -> bool {
    let mut text = [0u16; 4];
    unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), LOCALE_ITIME, Some(&mut text)) };
    text[0] == b'1' as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> State {
        State { tasks: vec![Task { name: "Essay".into(), done: 0, steps: vec!["Intro".into(), "End".into()] }, Task { name: "Bill".into(), ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn the_old_folder_is_taken_along_once() {
        let base = std::env::temp_dir().join(format!("yugen-moves-{}", std::process::id()));
        let (old, new) = (base.join("old"), base.join("new"));
        fs::create_dir_all(old.join("setups/Mine")).unwrap();
        fs::write(old.join("state.json"), "1").unwrap();
        fs::write(old.join("setups/Mine/setup.json"), "2").unwrap();
        bring_along(&old, &new);
        assert_eq!(fs::read_to_string(new.join("setups/Mine/setup.json")).unwrap(), "2");
        fs::write(new.join("state.json"), "3").unwrap();
        bring_along(&old, &new);
        assert_eq!((fs::read_to_string(new.join("state.json")).unwrap(), fs::read_to_string(old.join("state.json")).unwrap()), ("3".into(), "1".into()));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn steps_come_before_the_task() {
        let mut s = some();
        assert_eq!(s.tasks[0].now(), "Intro");
        s.finish("Essay");
        assert_eq!((s.tasks[0].now(), s.tasks[0].done), ("End", 1));
        s.finish("Essay");
        assert_eq!(s.tasks[0].name, "Bill");
    }

    #[test]
    fn a_task_can_become_the_one() {
        let mut s = some();
        s.promote("Bill");
        assert_eq!(s.tasks[0].name, "Bill");
        assert_eq!(s.tasks.len(), 2);
    }

    #[test]
    fn the_timer_pauses() {
        let mut s = some();
        s.start_timer(10);
        s.pause_timer();
        assert!(s.paused() && s.time_left() > 599_000);
        s.pause_timer();
        assert!(!s.paused() && s.time_left() > 599_000);
        s.stop_timer();
        assert_eq!(s.time_left(), 0);
    }

    #[test]
    fn the_bar_lies_at_every_edge() {
        let r = rect(100.0, 60.0, 40.0, 50.0);
        assert_eq!(Edge::ALL.map(|e| e.out(r, 120.0)), [r, rect(100.0, 10.0, 40.0, 50.0), rect(10.0, 100.0, 50.0, 40.0), rect(60.0, 100.0, 50.0, 40.0)]);
        for e in Edge::ALL {
            let m = e.out(r, 120.0);
            assert_eq!(e.back(m.middle().0, m.middle().1, 120.0), r.middle());
            // The same distance from the edge, whichever it is.
            let (x, y) = e.way();
            assert_eq!(60.0 - (m.middle().0 - 60.0) * x.abs() * x.signum() - (m.middle().1 - 60.0) * y.abs() * y.signum(), if x != 0.0 || y != 0.0 { 35.0 } else { 0.0 });
        }
        let all = rect(0.0, 0.0, 1000.0, 600.0);
        assert_eq!(Edge::Left.beside(all, rect(8.0, 50.0, 56.4, 500.0)), rect(65.0, 0.0, 935.0, 600.0));
        assert_eq!(Edge::Right.front(928.0, rect(940.0, 0.0, 40.0, 40.0), 200.0, 300.0, all, 8.0), rect(728.0, 8.0, 200.0, 300.0));
        assert_eq!(Edge::Bottom.front(528.0, rect(480.0, 540.0, 40.0, 40.0), 200.0, 300.0, all, 8.0), rect(400.0, 228.0, 200.0, 300.0));
    }

    #[test]
    fn one_bad_part_does_not_take_the_rest_along() {
        let folder = std::env::temp_dir().join(format!("yugen-mended-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let text = r#"{"widgets":[{"id":1,"kind":"Water"},{"id":2,"kind":"FromLater"},{"id":3,"kind":"Note","text":"keep me"}],"look":{"round":"??","blur":0.5},"snap":false,"welcomed":7}"#;
        put(&folder.join("state.json"), text.as_bytes()).unwrap();
        let (st, found) = State::load_from(&folder);
        assert_eq!((found, st.widgets.iter().map(|w| w.id).collect::<Vec<_>>(), st.widgets[1].text.as_str(), st.snap, st.look.round), (Found::Mended, vec![1, 3], "keep me", false, Look::default().round));
        assert_eq!(fs::read_to_string(folder.join("state-damaged.json")).unwrap(), text);
        // Cut short anywhere, the settings are never taken for whole ones.
        let whole = serde_json::to_string_pretty(&State::default()).unwrap();
        assert!((0..whole.len()).all(|n| read(&whole.as_bytes()[..n]).is_none()) && !read(whole.as_bytes()).unwrap().1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_copy_of_another_day_is_the_last_way_back() {
        let folder = std::env::temp_dir().join(format!("yugen-daily-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        put(&folder.join("state.json"), br#"{"widgets":[{"id":3,"kind":"Water"}]}"#).unwrap();
        State::daily(&folder);
        for f in ["state.json", "state-copy.json"] { put(&folder.join(f), &[0; 900]).unwrap() }
        let (st, found) = State::load_from(&folder);
        assert_eq!((st.widgets.len(), found), (1, Found::Copy));
        // Damaged settings never become that copy, and it stays for a day.
        State::daily(&folder);
        assert!(read(&fs::read(folder.join("state-day.json")).unwrap()).is_some());
        fs::remove_file(folder.join("state-day.json")).unwrap();
        State::daily(&folder);
        assert!(!folder.join("state-day.json").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn damaged_settings_come_back() {
        let folder = std::env::temp_dir().join(format!("yugen-damaged-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let (file, copy) = (folder.join("state.json"), folder.join("state-copy.json"));
        let full = r#"{"widgets":[{"id":3,"kind":"Water"}]}"#.as_bytes();
        assert_eq!(State::load_from(&folder).1, Found::New);
        put(&file, full).unwrap();
        assert_eq!(State::load_from(&folder).1, Found::Fine);
        assert!(!folder.join("new-state.json").exists());
        for bad in [vec![0; 5000], Vec::new(), full[..20].to_vec()] {
            put(&file, &bad).unwrap();
            let _ = fs::remove_file(&copy);
            assert_eq!(State::load_from(&folder).1, Found::Lost);
            assert_eq!(fs::read(folder.join("state-damaged.json")).unwrap(), bad);
            put(&copy, full).unwrap();
            let (st, found) = State::load_from(&folder);
            assert_eq!((st.widgets.len(), found), (1, Found::Copy));
        }
        // What 1.0 left behind is mended once. Whoever takes everything away afterwards keeps it that way.
        put(&file, br#"{"widgets":[],"bar":{"on":false},"welcomed":true}"#).unwrap();
        put(&folder.join("state-unreadable.json"), &[0; 5000]).unwrap();
        assert_eq!(State::load_from(&folder).1, Found::Lost);
        assert_eq!(State::load_from(&folder).1, Found::Fine);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn old_files_still_read() {
        let s: State = serde_json::from_str(r#"{"widgets":[{"id":3,"kind":"Water"}],"unknown":1}"#).unwrap();
        assert_eq!((s.widgets[0].goal, s.keys), (8, (1, 0x20)));
    }

    #[test]
    fn old_switches_become_parts() {
        let s = serde_json::from_str::<State>(r#"{"liquid":false,"bar":{"on":true,"bell":false,"task":false,"high":9000}}"#).unwrap().checked();
        assert_eq!((s.look.glass, s.bar.high, s.bar.on), (Glass::Frosted, 72.0, true));
        assert_eq!(s.bar.parts[0], [Part::Start]);
        assert!(!s.bar.has(Part::Bell) && s.bar.has(Part::Net) && s.bar.has(Part::Search));
        let again = serde_json::from_str::<State>(&serde_json::to_string(&s).unwrap()).unwrap().checked();
        assert!(again == s);
    }

    #[test]
    fn a_part_is_there_once() {
        let mut b = Bar { parts: [vec![Part::Clock, Part::Clock], vec![Part::Clock], vec![]], ..Default::default() }.checked();
        assert_eq!(b.parts.iter().map(Vec::len).sum::<usize>(), 1);
        b.put(Part::Start);
        assert_eq!(b.parts[0], [Part::Start, Part::Clock]);
        b.take(Part::Clock);
        assert!(!b.has(Part::Clock));
    }

    #[test]
    fn a_routine_starts_anew_each_day() {
        let mut s = State { widgets: vec![Widget { id: 1, day: "2020-01-01".into(), ticked: vec!["Tea".into()], ..Default::default() }], ..Default::default() };
        s.step(1, "Walk");
        assert_eq!(s.widgets[0].ticked, ["Walk"]);
        s.step(1, "Walk");
        assert!(s.widgets[0].ticked.is_empty());
    }
}
