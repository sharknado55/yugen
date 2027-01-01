//! Yugen for Windows: a calm desktop in liquid and frosted glass.
//!
//! One thread draws and handles everything. Windows' messages are only written down while they arrive and are handled one by
//! one afterwards, so nothing here is ever entered twice. Slow things run on threads of their own and send [Mail].

#![windows_subsystem = "windows"]

mod agents;
mod bar;
mod bars;
mod clips;
mod behind;
mod day;
mod desk;
mod drop;
mod eyes;
mod faces;
mod field;
mod find;
mod games;
mod geo;
mod glyph;
mod gpu;
mod hidden;
mod hotkeys;
mod install;
mod index;
mod ink;
mod isle;
mod lay;
mod letters;
mod glow;
mod live;
mod media;
mod more;
mod motion;
mod over;
mod panel;
mod player;
mod land;
mod pulse;
mod wheel;
mod say;
mod scenes;
mod sets;
mod setup;
mod shelf;
mod mixer;
mod wave;
mod switch;
mod lyrics;
mod signs;
mod slider;
mod start;
mod status;
mod store;
mod tasks;
mod tile;
mod touch;
mod tray;
mod ui;
mod wall;
mod weather;
mod pills;
mod spy;
mod loads;
mod ical;
mod agenda;
mod fresh;

use std::{cell::RefCell, collections::{HashMap, VecDeque}, sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed}, sync::Mutex, time::{Duration, Instant}};
use ui::Act;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::System::SystemServices::{GUID_CONSOLE_DISPLAY_STATE, GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS};
use windows::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentProcess, GetCurrentThreadId, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::Pointer::GetPointerType;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The windows Yugen has.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Who { Desk = 1, Panel = 2, Find = 3, Bar = 4, Peek = 5, Shots = 6, Start = 7, Isle = 8, Wall = 9, Switch = 10, Cards = 11, Bar2 = 12, Bar3 = 13, Bar4 = 14, Ring = 15, Over = 16, Flock = 17, Fly = 18, Ink = 19 }
impl Who { pub fn bar(self) -> bool { matches!(self, Who::Bar | Who::Bar2 | Who::Bar3 | Who::Bar4) } }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mouse { Move, Down, Up, Right, Middle, Leave }

#[derive(Debug)]
pub enum Event {
    Mouse(Who, Mouse, f32, f32),
    Wheel(Who, f32),
    Finger(Who, touch::Touch, f32, f32),
    Key(Who, VIRTUAL_KEY),
    Char(Who, char),
    Active(Who, bool),
    /// The capture of the mouse was taken away.
    Lost(Who),
    Search,
    Tray(u32),
    /// Explorer started again.
    Explorer,
    Screens,
    Wallpaper,
    /// Another window came to the front.
    Front(isize),
    /// Some window came up above others.
    Order,
    /// A window went down to the taskbar or came up from there.
    Sunk,
    /// Some window was moved, resized, maximized.
    Moved,
    /// The pointer took a window by its title or its edge, or let it go.
    Hold(isize, bool),
    /// Something is being dragged in another program, or was.
    Drag(bool),
    /// Another program put something into the desktop.
    Guest,
    /// What the shell tells every taskbar about a window.
    Shell(u32, isize),
    /// The taskbar of Windows showed itself.
    TrayShown,
    Power,
    Mail,
    /// Another program clicked here on somebody's behalf.
    Agent,
    /// Yugen was started a second time.
    Again,
    Quit,
}

/// What a thread found out.
pub enum Mail {
    Wall(wall::Raw),
    Weather(store::Place, Option<weather::Forecast>),
    Cities(u32, Option<Vec<store::Place>>),
    Apps(Vec<index::App>),
    Files(u32, Vec<index::File>),
    Icon(String, Option<(u32, u32, Vec<u8>)>),
    /// What is pinned to the taskbar of Windows.
    Pinned(Vec<index::App>),
    /// Whether somebody watches that the taskbar comes back.
    Guarded(bool),
    Sound(f32, bool),
    /// How bright the screen is, in percent.
    Light(u8),
    /// Win and a number, counted from 0, and whether Shift was held.
    Number(usize, bool),
    /// Alt + Tab, and the keys that go with it.
    Switch(switch::Turn),
    /// Win and a key, for the windows that share the screen, or for the overview.
    /// New keys were pressed in the settings.
    Bound(u32, u32),
    Tile(tile::Turn),
    /// A new window has drawn something, or never will.
    Drawn(isize),
    /// How many clear pixels this window has is known now.
    Rims(isize),
    Over,
    /// The Windows key alone.
    Start,
    Status(status::Status),
    Windows(Vec<tasks::Win>),
    /// What is playing. The cover comes only with a new song.
    Song(Option<media::Song>, Option<Option<media::Cover>>),
    Photo(String, Option<index::Picture>),
    /// Two wallpapers that become one another, and two small ones to try that with.
    Ink(Box<ink::Pots>),
    Samples([Option<index::Picture>; 2]),
    Shelf(shelf::News),
    /// Something was copied.
    Copied(Vec<clips::What>),
    /// Something is dragged over the bar or its previews, and where in that window, or it left.
    Haul(Who, Option<(f32, f32)>),
    Mix(mixer::Mix),
    /// The words of a song: its name, who sings it, who was asked, and the lines.
    Lyrics(String, String, u8, lyrics::Lines),
    /// Something plays again after it was quiet.
    Heard,
    /// How busy the graphics card is, in percent.
    Graphics(u8),
    /// The right button was clicked on an empty place of the desktop. The second one is sure of that.
    Land(i32, i32),
    Yard(i32, i32),
    /// How the icons on the desktop lie there.
    Icons(Option<land::Look>),
    /// Headphones or speakers were connected, and how full their battery is.
    Ears(String, Option<u8>, bool),
    /// What a file on the shelf looks like.
    Thumb(String, Option<index::Picture>),
    /// A file that was chosen in a window of Windows, and what for.
    Chosen(sets::For, String),
    /// The wallpaper of a setup, for its picture.
    Preview(usize, Option<(wall::Raw, index::Picture)>),
    /// A setup from a file, or what is wrong with it.
    Setup(std::result::Result<sets::Setup, String>),
    Ground(RECT, tasks::Ground),
    /// The copy of a font that somebody added.
    Font(std::result::Result<std::path::PathBuf, String>),
    /// What came of looking for the hidden icons.
    Tray(hidden::Found),
    /// Icons that are not in the list of Windows yet.
    Fresh(Vec<hidden::Icon>),
    /// About the film that is the wallpaper.
    Live(live::News),
    /// What lies behind a pane of glass now. Nothing when that is only the wallpaper.
    Behind(Who, Option<wall::Raw>),
    /// The screen was turned off or on.
    Dark(bool),
    /// Something for the pills beside the island.
    Pill(pills::Told),
    /// A program reads the windows of Yugen, or presses something in them.
    Asked(say::Asked),
    /// An order from a command line, and where the answer goes.
    Order(String, agents::Back),
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
}
static MAIL: Mutex<Vec<Mail>> = Mutex::new(Vec::new());
static DESK: AtomicIsize = AtomicIsize::new(0);
/// The window with the film, while there is one.
pub static WALL: AtomicIsize = AtomicIsize::new(0);
/// The window in which one wallpaper becomes another one. It lies above the one with the film.
pub static INK: AtomicIsize = AtomicIsize::new(0);
/// Whether the shelf wants to know what is copied.
pub static KEEPS: AtomicBool = AtomicBool::new(false);
/// While true, the desktop window may lie above others, see [App::front].
static RAISED: AtomicBool = AtomicBool::new(false);

const MAIL_CAME: u32 = WM_APP + 1;
pub const TRAY: u32 = WM_APP + 2;
/// Explorer says something about the space of the bar.
pub const SPACE: u32 = WM_APP + 3;
/// Only while trying things out: the number of an app in the bar.
const NUMBER: u32 = WM_APP + 4;
const HOTKEY: i32 = 1;

pub fn send(mail: Mail) {
    MAIL.lock().unwrap().push(mail);
    unsafe { let _ = PostMessageW(HWND(DESK.load(Relaxed) as *mut _), MAIL_CAME, WPARAM(0), LPARAM(0)); }
}

/// Does something slow away from the thread that draws.
pub fn aside(work: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(512 << 10).spawn(move || {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        work();
    });
}

/// One screen, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    pub area: RECT,
    /// Without the taskbar.
    pub work: RECT,
    pub scale: f32,
    pub main: bool,
}

pub struct App {
    pub st: store::State,
    saved: store::State,
    pub gpu: gpu::Gpu,
    pub scene: wall::Scene,
    /// What glass shows where programs lie behind it.
    pub behind: HashMap<Who, wall::Scene>,
    pub moving: behind::Moving,
    pub ink: ink::Ink,
    /// Not for the game that runs now.
    pub game_not: bool,
    pub calm: agents::Calm,
    /// What "Show desktop" put away, from the top, and when.
    pub put_away: (Vec<isize>, Option<Instant>),
    pub screens: Vec<Screen>,
    pub desk: desk::Desk,
    pub panel: panel::Panel,
    pub find: find::Find,
    pub bar: bar::Bar,
    /// The bars of the other screens, and windows for them.
    pub more: Vec<bar::Bar>,
    pub homes: [HWND; 3],
    pub haul: bar::Haul,
    /// The finger on the screen, how many there were, and the window where the last one left something open.
    finger: Option<touch::Finger>,
    touched: u32,
    /// Nothing is carried out of the island by a finger, since Windows only knows that from the mouse.
    by_finger: bool,
    rests: Option<Who>,
    pub start: start::Start,
    pub switch: switch::Switch,
    pub tiles: tile::Tiles,
    pub over: over::Over,
    /// The scene that is being put together, and how many there were.
    pub scene_run: Option<scenes::Run>,
    pub scene_turn: u32,
    pub isle: isle::Isle,
    pub news: pills::News,
    /// How loud it is from 0 to 1, and whether it is muted.
    pub sound: (f32, bool),
    pub status: status::Status,
    /// How much darker the screen is than it can get by itself, in percent.
    pub dim: u8,
    /// When the slider for brightness was moved last.
    pub slid: Option<Instant>,
    pub mix: mixer::Mix,
    pub wave: wave::Wave,
    pub lyrics: lyrics::Lyrics,
    pub song: Option<media::Song>,
    pub tune: player::Tune,
    pub pulse: pulse::Pulse,
    /// How the icons on the desktop of Windows lie there, once somebody asked.
    pub land: Option<land::Look>,
    /// What was dragged out of a page.
    pub carries: Option<desk::Load>,
    /// Files were copied, so the menu of the desktop can paste them.
    pub pastes: bool,
    /// The same as the widgets show it.
    pub eased: pulse::Ease,
    /// How busy the graphics card is, and whether somebody just looks.
    graphics: (u8, bool),
    /// The time the processor was idle and busy until the last look, and when that was.
    pulsed: (pulse::Before, Instant),
    /// Whether somebody listens for songs already.
    listens: bool,
    /// What was tried out in the welcome: the search and the Start menu.
    tried: [bool; 2],
    /// The settings were damaged, and this is a new beginning.
    pub lost: bool,
    pub sets: sets::Sets,
    /// While the wallpaper is read, and whether it has to be read once more.
    reading: (bool, bool),
    second: u16,
    /// Set while a look at the windows is already planned.
    looking: bool,
    /// It looks once more soon whether something still fills the screen.
    doubts: bool,
    sorting: bool,
    pub weather: Vec<weather::Forecast>,
    /// Places that are being asked about, and when to ask again after it went wrong.
    asking: Vec<(store::Place, Instant)>,
    /// What happens later, such as a ticked task going away.
    later: Vec<(Instant, Act)>,
    /// Tasks that were ticked and are about to go.
    pub ticked: Vec<String>,
    pub hotkey: bool,
    wallpaper: Option<std::time::SystemTime>,
    minute: u16,
    quit: bool,
}

impl App {
    pub fn after(&mut self, ms: u64, act: Act) { self.later.push((Instant::now() + Duration::from_millis(ms), act)) }

    /// The screen that shows this place, or the nearest one.
    pub fn screen_at(&self, x: i32, y: i32) -> &Screen {
        let far = |s: &Screen| {
            let dx = (s.area.left - x).max(x - s.area.right + 1).max(0) as i64;
            let dy = (s.area.top - y).max(y - s.area.bottom + 1).max(0) as i64;
            dx * dx + dy * dy
        };
        self.screens.iter().min_by_key(|s| far(s)).unwrap()
    }

    pub fn screen_named(&self, name: &str) -> &Screen { self.screens.iter().find(|s| s.name == name).unwrap_or_else(|| self.screens.iter().find(|s| s.main).unwrap_or(&self.screens[0])) }

    /// A ticked task stays for a moment, then goes. Ticked again it stays for good.
    pub fn tick(&mut self, name: &str) {
        if let Some(at) = self.ticked.iter().position(|t| t == name) {
            self.ticked.remove(at);
            return;
        }
        self.ticked.push(name.into());
        let name = name.to_string();
        self.after(560, ui::act(move |a| {
            let Some(at) = a.ticked.iter().position(|t| *t == name) else { return };
            a.ticked.remove(at);
            a.st.finish(&name);
        }));
    }

    fn read_wallpaper(&mut self) {
        if self.ink.busy() { return }
        if self.reading.0 { self.reading.1 = true; return }
        self.reading = (true, false);
        self.wallpaper = std::fs::metadata(wall::kept()).and_then(|m| m.modified()).ok();
        let (all, look, clear) = (desk::whole(&self.screens), self.st.look.clone(), self.st.clear());
        aside(move || send(Mail::Wall(wall::read(all, &look, clear))));
    }

    pub fn all_stale(&mut self) {
        self.desk.stale();
        (self.panel.stale, self.find.stale, self.start.stale, self.bar.stale, self.isle.stale) = (true, true, true, true, true);
        self.bar.peek_stale();
    }

    /// Puts on the look that was chosen. Only what is made from the wallpaper takes a moment.
    fn wear(&mut self) {
        let (look, before) = (self.st.look.clone(), &self.saved.look);
        let pictures = wall::differs(&look, before) || self.st.clear() != self.saved.clear();
        let icons = (look.icons == store::Icons::Colour) != (before.icons == store::Icons::Colour);
        motion::PACE.set(motion::pace(look.speed));
        animations(look.speed > 0.0);
        self.gpu.write_in(&look.font);
        (self.start.round, self.bar.peek.round) = (look.round, look.round);
        let clear = look.glass == store::Glass::Liquid;
        (self.panel.clear, self.start.clear, self.bar.peek.clear) = (clear, clear, clear);
        self.behind.clear();
        self.scene.set(look);
        if icons { self.icons_again() }
        if pictures { self.read_wallpaper() }
        self.all_stale();
    }

    /// Reads all icons anew, in the way that was chosen for them.
    fn icons_again(&mut self) {
        index::COLOUR.store(self.st.look.icons == store::Icons::Colour, Relaxed);
        for b in self.bars_mut() { b.forget_icons() }
        self.start.icons.clear();
        self.find.forget_icons();
        self.desk.icons.clear();
        self.start_icons();
        self.sort_windows();
        self.settle(false);
    }

    /// Registers the shortcut for the search. Another program may already have it.
    pub fn listen(&mut self, on: bool) {
        unsafe {
            let _ = UnregisterHotKey(self.desk.window, HOTKEY);
            let (mods, key) = self.st.keys;
            self.hotkey = on && pretended().is_empty() && RegisterHotKey(self.desk.window, HOTKEY, HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT, key).is_ok();
        }
    }

    pub fn end(&mut self) { self.quit = true }

    /// Whether everything live stands still, because a game is played or the user said so.
    pub fn games(&self) -> bool { self.st.game || self.st.game_auto && self.bars().any(|b| b.ground.plays) && !self.game_not }

    /// Switches that on or off. Off while a game runs means off until it ends.
    pub fn game_mode(&mut self) {
        let on = !self.games();
        self.game_not = !on;
        // One that came by itself also goes by itself.
        self.st.game = on && !self.games();
        self.game_changed();
    }

    pub fn game_changed(&mut self) { (self.panel.stale, self.isle.stale) = (true, true) }

    /// Forgets everything on the graphics chip and makes it again.
    fn rebuild(&mut self) -> Result<()> {
        self.scene = wall::Scene::empty(self.st.look.clone());
        self.forget_behind();
        self.desk.drop_layers();
        self.panel.drop_layers();
        self.find.drop_layers();
        for b in self.bars_mut() { b.drop_layers() }
        self.start.drop_layers();
        self.isle.drop_layers();
        self.switch.drop_layers();
        self.tiles.drop_layers();
        self.over.drop_layers();
        self.ink_closes();
        self.ink.drop_layers();
        self.gpu = gpu::Gpu::new()?;
        self.gpu.write_in(&self.st.look.font);
        self.desk.attach(&self.gpu)?;
        self.panel.attach(&self.gpu)?;
        self.find.attach(&self.gpu)?;
        for b in std::iter::once(&mut self.bar).chain(&mut self.more) { b.attach(&self.gpu)? }
        self.start.attach(&self.gpu)?;
        self.isle.attach(&self.gpu)?;
        self.switch.attach(&self.gpu)?;
        self.tiles.attach(&self.gpu)?;
        self.over.attach(&self.gpu)?;
        self.start_icons();
        self.sort_windows();
        self.settle(true);
        self.read_wallpaper();
        self.tune = player::Tune::new();
        if self.listens { media::ask(media::Ask::Fresh) }
        Ok(())
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Mouse(Who::Desk, kind, x, y) => self.desk_mouse(kind, x, y),
            Event::Mouse(Who::Panel, kind, x, y) => self.panel_mouse(kind, x, y),
            Event::Mouse(Who::Find, kind, x, y) => self.find_mouse(kind, x, y),
            Event::Mouse(who, Mouse::Leave, ..) if who.bar() && self.left_bar(who) => {}
            Event::Mouse(who @ (Who::Bar | Who::Bar2 | Who::Bar3 | Who::Bar4), kind, x, y) => { self.use_bar(who); self.bar_mouse(kind, x, y) }
            Event::Mouse(who @ (Who::Peek | Who::Shots), kind, x, y) => self.peek_mouse(who, kind, x, y),
            Event::Mouse(Who::Start, kind, x, y) => self.start_mouse(kind, x, y),
            Event::Mouse(Who::Isle, kind, x, y) => self.isle_mouse(kind, x, y),
            Event::Mouse(Who::Wall | Who::Ring | Who::Fly | Who::Ink, ..) => {}
            Event::Mouse(Who::Over | Who::Flock, kind, x, y) => self.over_mouse(kind, x, y),
            Event::Mouse(who @ (Who::Switch | Who::Cards), kind, x, y) => self.switch_mouse(who, kind, x, y),
            Event::Finger(who, what, x, y) => self.finger(who, what, x, y),
            Event::Wheel(Who::Isle, by) => self.isle_wheel(by),
            Event::Lost(Who::Isle) => self.isle_lost(),
            Event::Wheel(Who::Start, by) => self.start_wheel(by),
            Event::Key(Who::Start, key) => self.start_key(key),
            Event::Char(Who::Start, c) => self.start_char(c),
            Event::Lost(Who::Start) => self.start_back(),
            Event::Active(Who::Start, false) => self.start_gone(),
            Event::Wheel(Who::Panel, by) => self.panel_wheel(by),
            Event::Wheel(who, by) if who.bar() => { self.use_bar(who); self.bar_wheel(by) }
            Event::Wheel(..) => {}
            Event::Key(Who::Desk, key) => if key == VK_ESCAPE { self.edit(false) },
            Event::Key(Who::Panel, key) => self.panel_key(key),
            Event::Key(Who::Find, key) => self.find_key(key),
            Event::Key(Who::Over, key) => self.over_key(key),
            Event::Key(..) => {}
            Event::Char(Who::Panel, c) => self.panel_char(c),
            Event::Char(Who::Find, c) => self.find_char(c),
            Event::Char(Who::Over, c) => self.over_char(c),
            Event::Char(..) => {}
            Event::Active(Who::Panel, false) => { self.panel_away(); self.start_gone(); self.find_gone() }
            Event::Active(Who::Find, false) => self.find_gone(),
            Event::Active(Who::Over, false) => self.over_gone(),
            Event::Active(..) => {}
            Event::Lost(who) if who.bar() => if who == self.bar.who { self.bar_lost() },
            Event::Lost(_) => { self.carry_lost(); self.desk_lost() }
            Event::Search => self.toggle_find(),
            Event::Tray(what) => match what {
                WM_LBUTTONUP | WM_CONTEXTMENU | WM_RBUTTONUP => {
                    let mut at = POINT::default();
                    unsafe { let _ = GetCursorPos(&mut at); }
                    self.open_at(panel::Page::Menu(None), at.x, at.y);
                }
                _ => {}
            },
            Event::Explorer => {
                tray::add(self.desk.window);
                self.lower();
                self.tray_came();
                for b in self.bars_mut() { b.forget_room() }
                self.check_guard();
            }
            Event::Screens => {
                let now = screens();
                if !now.is_empty() && now != self.screens {
                    let moved = desk::whole(&now) != desk::whole(&self.screens);
                    self.screens = now;
                    self.place_desk();
                    self.settle(true);
                    self.place_bar();
                    self.place_isle();
                    if moved { self.ink_closes(); self.read_wallpaper() }
                    self.tile_look();
                }
            }
            Event::Wallpaper => { self.ink_told(); self.read_wallpaper() }
            Event::Front(window) => {
                self.came(window);
                if !pretended().is_empty() { return }
                // The order of the windows may only change after the news of it.
                for ms in [150, 500] {
                    self.after(ms, ui::act(|a| {
                        let now = unsafe { GetForegroundWindow() };
                        if !now.is_invalid() { a.came(now.0 as isize) }
                    }));
                }
            }
            // It looks at once, so the bar moves together with a window that is maximized, and once more when things are quiet.
            Event::Order => self.tile_risen(),
            Event::Sunk => self.tile_sunk(),
            Event::Guest => { self.look_for_guest(); self.after(1500, ui::act(|a| a.look_for_guest())) }
            Event::Drag(on) => self.isle_drag(on),
            Event::Hold(window, on) => self.tile_hold(window, on),
            Event::Moved => if { self.tile_moved(); true } && { trace(|| "window moved".into()); self.poke_eyes(); self.minds() } && !self.looking {
                self.looking = true;
                self.look_around();
                self.after(50, ui::act(|a| { a.looking = false; a.look_around() }));
            },
            Event::Shell(what, window) => match what {
                // Windows is about to draw how it goes down to the taskbar or comes back.
                5 => self.tile_sunk(),
                0x8006 => self.bar_calls(window),
                1 | 2 | 6 => if { if what != 6 { self.tile_news(what == 1) } true } && self.st.bar.on && !self.sorting {
                    self.sorting = true;
                    self.look_around();
                    self.after(if what == 6 { 200 } else { 60 }, ui::act(|a| { a.sorting = false; tasks::see(tasks::See::Windows); a.look_around() }));
                },
                _ => {}
            },
            Event::TrayShown => self.tray_came(),
            Event::Power => if self.minds() { status::ask(status::Ask::Look) },
            Event::Mail => for mail in std::mem::take(&mut *MAIL.lock().unwrap()) { self.read(mail) },
            Event::Agent => self.calm_for(),
            Event::Again => self.open(panel::Page::Settings),
            Event::Quit => self.quit = true,
        }
    }

    fn came(&mut self, window: isize) {
        if pretended().is_empty() { self.front(HWND(window as *mut _)); self.climb(false) }
        self.tile_front(window);
        self.took_out(window);
        if !self.st.bar.on { return self.look_around() }
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(HWND(window as *mut _), Some(&mut process)); }
        // A panel of Yugen changes nothing about which app is in use.
        if process != std::process::id() { self.bar_front(window); self.switch.used(window) }
        self.look_around();
    }

    fn read(&mut self, mail: Mail) {
        match mail {
            // It was read before another one was chosen.
            Mail::Wall(_) if self.ink.busy() => self.reading = (false, false),
            Mail::Wall(mut raw) => {
                let t = std::mem::take(&mut raw.tiny);
                // While a film plays, the corners of the windows take their colour from that.
                if !self.moving.film_plays() { self.tiles.wall = (geo::rect(raw.x as f32, raw.y as f32, raw.w as f32, raw.h as f32), t.0, t.1, t.2) }
                self.tiles.repaint();
                if !self.moving.film_plays() {
                    // The old pictures go first, so there are never two of them.
                    self.scene = wall::Scene::empty(self.st.look.clone());
                    if let Ok(scene) = wall::Scene::new(&self.gpu, &raw, self.st.look.clone()) { self.scene = scene }
                    self.all_stale();
                }
                let again = self.reading.1;
                self.reading = (false, false);
                if again { self.read_wallpaper() }
            }
            Mail::Live(news) => self.film_news(news),
            Mail::Ink(pots) => self.ink_ready(*pots),
            Mail::Samples(pictures) => self.ink_samples(pictures),
            Mail::Pill(told) => self.pill_told(told),
            Mail::Asked(what) => self.asked(what),
            Mail::Order(line, back) => { let said = self.order(&line); let _ = back.send(said); }
            Mail::Behind(who, raw) => self.saw(who, raw),
            Mail::Dark(on) => self.moving.dark = on,
            Mail::Land(x, y) => self.land_clicked(x, y),
            Mail::Yard(x, y) => self.land_menu(x, y),
            Mail::Icons(look) => { self.land = look; self.panel.stale = true }
            Mail::Graphics(much) => self.graphics = (much, false),
            Mail::Weather(place, forecast) => {
                let good = forecast.is_some();
                // After an error it waits two minutes.
                self.asking.retain(|a| a.0 != place);
                if !good { self.asking.push((place.clone(), Instant::now() + Duration::from_secs(120))) }
                if let Some(f) = forecast {
                    self.weather.retain(|w| w.place != place);
                    self.weather.push(f);
                    weather::Forecast::save(&self.weather);
                    self.desk.stale();
                }
            }
            Mail::Cities(turn, found) => self.cities(turn, found),
            Mail::Apps(apps) => self.apps(apps),
            Mail::Files(turn, files) => self.files(turn, files),
            Mail::Icon(name, icon) => {
                self.bar_icon(&name, &icon);
                self.start_icon(&name, &icon);
                self.desk_icon(&name, &icon);
                self.panel_icon(&name, &icon);
                self.icon(name, icon);
            }
            Mail::Song(song, cover) => {
                let made = |p: index::Picture| self.gpu.bitmap(p.0, p.1, &p.2).ok();
                let changed = cover.is_some();
                match cover {
                    Some(Some(c)) => { self.desk.cover = made(c.picture); self.tune.dress(self.gpu.picture(c.mix.0, c.mix.1, &c.mix.2).ok(), gpu::rgb(c.tone, 1.0)) }
                    Some(None) => { self.desk.cover = None; self.tune.dress(None, gpu::white(1.0)) }
                    None => if song.is_none() { self.desk.cover = None; self.tune.dress(None, gpu::white(1.0)) }
                }
                let same = !changed && self.song.as_ref().zip(song.as_ref()).is_some_and(|(a, b)| a.same(b));
                let played = self.song.as_ref().is_some_and(|s| s.playing);
                self.song = song;
                self.isle.sang(self.song.as_ref().is_some_and(|s| s.playing), played);
                self.after(12_050, ui::act(|a| a.isle.stale = true));
                if self.song.is_none() && self.panel.shown() == Some(panel::Page::Music) { self.close_panel() }
                self.panel.stale |= self.panel.shown() == Some(panel::Page::Music);
                // Only how far it is: nothing else shows that.
                if same { return }
                self.desk.stale_ones(&self.st, |w| w.kind == store::Kind::Music);
                self.bar.stale = true;
            }
            Mail::Photo(file, picture) => if self.sets.pictures.contains_key(&file) {
                let made = picture.and_then(|(w, h, pixels)| self.gpu.bitmap(w, h, &pixels).ok());
                self.sets.pictures.insert(file, made);
                self.panel.stale = true;
            } else { self.photo(file, picture) },
            Mail::Heard => {}
            Mail::Drawn(w) => self.tile_drawn(w),
            Mail::Rims(w) => self.tile_rims(w),
            Mail::Switch(what) => self.switch(what),
            Mail::Tile(turn) => self.tile_key(turn),
            Mail::Bound(mods, key) => self.bound(mods, key),
            Mail::Over => self.toggle_over(),
            Mail::Lyrics(title, artist, from, lines) => self.sung(title, artist, from, lines),
            Mail::Mix(mix) => self.mixed(mix),
            Mail::Ears(name, left, worn) => self.ears(name, left, worn),
            Mail::Shelf(news) => self.isle_shelf(news),
            Mail::Copied(new) => self.isle_copied(new, false),
            Mail::Haul(who, at) => self.haul(who, at),
            Mail::Thumb(file, picture) => self.isle_thumb(file, picture),
            Mail::Chosen(what, file) => self.chosen_file(what, file),
            Mail::Preview(at, raw) => self.preview(at, raw),
            Mail::Setup(setup) => self.imported(setup),
            Mail::Pinned(pins) => self.pinned(pins),
            Mail::Start => { self.bar_here(); self.toggle_start() }
            // While trying things out a video is chosen without the window of Windows for that.
            Mail::Number(57, _) => if let Ok(file) = std::fs::read_to_string(store::State::folder().join("film.txt")) { if file.is_empty() { self.film_ends() } else { self.set_film(file) } }
            Mail::Number(app, new) => { self.bar_here(); self.number(app, new) }
            Mail::Windows(list) => self.windows_came(list),
            Mail::Ground(screen, ground) => if self.st.bar.on || self.st.isle.on { self.stand(screen, ground) },
            Mail::Guarded(yes) => self.guarded(yes),
            Mail::Font(file) => self.font_came(file),
            Mail::Tray(found) => self.panel.found(found),
            Mail::Fresh(icons) => (self.panel.fresh, self.panel.stale) = (Some(icons), true),
            Mail::Sound(loud, muted) => if (loud, muted) != self.sound && !self.panel.sliding() {
                self.sound = (loud, muted);
                (self.bar.stale, self.panel.stale, self.isle.stale) = (true, true, true);
                if std::mem::replace(&mut self.isle.known[0], true) && self.panel.shown() != Some(panel::Page::Quick) { self.flash(isle::Show::Sound, 1500) }
            },
            Mail::Light(now) => {
                // Windows tells late about each step of the slider, also when that has gone below 0 already.
                let same = self.status.light == Some(now) || self.panel.sliding() || self.slid.is_some_and(|s| s.elapsed() < Duration::from_secs(1));
                if !same {
                    // The keys of a laptop bring the light back too.
                    if self.dim > 0 && self.status.light.is_some_and(|l| now > l) { self.dim = 0; status::ask(status::Ask::Dim(0)) }
                    self.status.light = Some(now);
                    self.panel.stale = true;
                }
                if std::mem::replace(&mut self.isle.known[1], true) && !same && self.panel.shown() != Some(panel::Page::Quick) { self.flash(isle::Show::Light, 1500) }
            }
            Mail::Status(now) => if now != self.status {
                let before = std::mem::replace(&mut self.status, now).battery;
                self.power_news(before, self.status.battery);
                (self.bar.stale, self.panel.stale, self.isle.stale) = (true, true, true);
            },
        }
    }

    /// Asks for each place on the desktop once in half an hour.
    fn ask_weather(&mut self) {
        let now = day::now();
        let places: Vec<_> = self.st.widgets.iter().filter_map(|w| w.place.clone()).chain(self.st.place.clone().filter(|_| self.st.bar.on && self.st.bar.has(store::Part::Weather) || self.st.isle.has(store::Part::Weather))).collect();
        let before = self.weather.len();
        self.weather.retain(|w| places.contains(&w.place));
        if self.weather.len() != before { weather::Forecast::save(&self.weather) }
        self.asking.retain(|a| places.contains(&a.0) && a.1 > Instant::now());
        for place in places {
            if self.asking.iter().any(|a| a.0 == place) || self.weather.iter().any(|w| w.place == place && (0..1_800_000).contains(&(now - w.asked))) { continue }
            self.asking.push((place.clone(), Instant::now() + Duration::from_secs(120)));
            aside(move || { let f = weather::forecast(&place); send(Mail::Weather(place, f)) });
        }
    }

    /// Everything that depends on the clock. Gives back how long nothing will happen.
    fn clock(&mut self) -> Duration {
        let now = Instant::now();
        while let Some(i) = self.later.iter().position(|l| l.0 <= now) {
            let act = self.later.remove(i).1;
            act(self);
        }
        let time = day::local();
        if time.wMinute != self.minute {
            self.minute = time.wMinute;
            self.look_for_guest();
            say::rest();
            self.desk.stale();
            (self.bar.stale, self.isle.stale) = (true, true);
            if self.minds() || self.shows(store::Kind::System) { status::ask(status::Ask::Look) }
            self.check_guard();
            // A slideshow changes the picture without telling anyone.
            if std::fs::metadata(wall::kept()).and_then(|m| m.modified()).ok() != self.wallpaper { self.read_wallpaper() }
        }
        self.ask_weather();
        self.agenda_clock();
        self.fresh_clock();
        if !self.listens && (self.shows(store::Kind::Music) || self.st.isle.on && self.st.isle.music || self.st.bar.on && self.st.bar.has(store::Part::Music)) {
            self.listens = true;
            media::ask(media::Ask::Look);
        }
        let mut next = Duration::from_millis(60_000 - (time.wSecond as u64 * 1000 + time.wMilliseconds as u64).min(59_990) + 5);
        let left = self.st.time_left();
        if self.st.timer_end != 0 && self.st.widgets.iter().any(|w| w.kind == store::Kind::Timer) || left > 0 && self.st.timer_end != 0 {
            if left > 0 { next = next.min(Duration::from_millis((left - 1) as u64 % 1000 + 3)) }
            self.desk.count(left);
        }
        let ticks = |w: &store::Widget| w.kind == store::Kind::Clock && w.seconds;
        if self.st.widgets.iter().any(ticks) || self.st.bar.on && self.st.bar.seconds {
            if time.wSecond != self.second {
                self.second = time.wSecond;
                self.desk.stale_ones(&self.st, ticks);
                self.bar.stale |= self.st.bar.seconds;
            }
            next = next.min(Duration::from_millis(1000 - time.wMilliseconds.min(999) as u64 + 3));
        }
        // A song moves on while it is looked at.
        if (self.panel.shown() == Some(panel::Page::Music) || self.isle.open) && self.song.as_ref().is_some_and(|s| s.playing && s.time.long > 0) {
            // Not each time that something else wakes this up.
            if self.tune.told.elapsed() >= Duration::from_millis(490) {
                (self.panel.stale, self.isle.stale) = (true, true);
                self.tune.told = Instant::now();
            }
            next = next.min(Duration::from_millis(500).saturating_sub(self.tune.told.elapsed()));
        }
        if let Some(wait) = self.feel() { next = next.min(wait) }
        self.isle.count(left);
        let left = if self.st.timer_end != 0 || left > 0 { left } else { 0 };
        for b in self.bars_mut() { b.count(left) }
        if left < 0 && !self.desk.rang { self.ring() }
        if left >= 0 { self.desk.rang = false }
        if let Some(at) = self.later.iter().map(|l| l.0).min() { next = next.min(at.saturating_duration_since(Instant::now())) }
        if let Some(wait) = self.sing() { next = next.min(wait) }
        if let Some(due) = self.wave.due { next = next.min(due.saturating_duration_since(Instant::now())) }
        if let Some(blink) = self.blink() { next = next.min(blink) }
        next
    }

    fn shows(&self, kind: store::Kind) -> bool { self.st.widgets.iter().any(|w| w.kind == kind) }

    /// Looks how busy the computer is, where that is shown. Not behind a game.
    fn feel(&mut self) -> Option<Duration> {
        const EACH: Duration = Duration::from_secs(2);
        let chip = self.st.bar.on && (self.st.bar.has(store::Part::Chip) || self.st.bar.has(store::Part::Keys)) || self.st.isle.has(store::Part::Chip) || self.st.isle.has(store::Part::Keys);
        if !chip && !self.shows(store::Kind::System) || self.filled() { return None }
        let passed = self.pulsed.1.elapsed();
        if passed < EACH { return Some(EACH - passed) }
        let first = self.pulsed.0.first();
        // Only what somebody wants to see is measured.
        let wants = |f: fn(&store::Widget) -> bool| self.st.widgets.iter().any(|w| w.kind == store::Kind::System && f(w));
        let (gpu, net) = (wants(|w| w.gpu), wants(|w| w.down || w.up));
        if gpu && !self.graphics.1 { self.graphics.1 = true; aside(|| send(Mail::Graphics(pulse::graphics()))) }
        let now = pulse::look(&mut self.pulsed.0, if gpu { self.graphics.0 } else { 0 }, net);
        self.pulsed.1 = Instant::now();
        if now != self.pulse {
            self.pulse = now;
            self.eased.go(now);
            self.bar.stale |= chip;
            self.isle.stale |= chip;
        }
        for b in self.bars_mut() { b.hear_keys() }
        // The first look has nothing to compare with.
        if first { self.pulsed.1 -= EACH - Duration::from_millis(300) }
        Some(if first { Duration::from_millis(300) } else { EACH })
    }

    fn ring(&mut self) {
        self.desk.rang = true;
        self.desk.stale();
        // Not for a timer that ran out while the computer was off, and not twice.
        if !self.isle_rings() && day::now() - self.st.timer_end < 600_000 { tray::tell(self.desk.window, "Time's up", self.st.tasks.first().map_or("Take a short break.", |t| t.now())) }
    }

    /// How long until the caret changes, where there is one.
    fn blink(&mut self) -> Option<Duration> {
        let now = Instant::now();
        let mut next = None;
        for (on, since, stale) in [(self.panel.typing(), &mut self.panel.blink, &mut self.panel.stale), (self.over.open, &mut self.over.blink, &mut self.over.stale), (self.find.open, &mut self.find.blink, &mut self.find.stale), (self.start.open, &mut self.start.blink, &mut self.start.stale)] {
            if !on { continue }
            if now >= since.1 { *since = (!since.0, now + Duration::from_millis(530)); *stale = true }
            next = Some(since.1.saturating_duration_since(now).min(next.unwrap_or(Duration::MAX)));
        }
        next
    }

    fn run(&mut self) {
        let mut last = Instant::now();
        // How long the screen shows one picture. While something moves, time goes on in these steps, so uneven frames don't show.
        let mut beat = 0.0;
        loop {
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            while let Some(event) = EVENTS.with_borrow_mut(|e| e.pop_front()) { self.handle(event) }
            let wait = self.clock();
            if self.st != self.saved {
                self.st.keep();
                if self.st.look != self.saved.look || self.st.clear() != self.saved.clear() { self.wear() }
                if self.st.agents != self.saved.agents { self.orders_look() }
                let isle = self.st.isle != self.saved.isle;
                if self.st.order != self.saved.order { self.tile_tuned() }
                self.saved = self.st.clone();
                if isle { self.place_isle() }
                self.settle(false);
                self.panel.stale = true;
            }
            if self.quit { break }
            self.hear_land();
            self.roll();
            let passed = last.elapsed().as_secs_f32();
            // After a hold-up it goes on where it was, instead of jumping ahead.
            let passed = if beat > 0.0 { (passed / beat).round().clamp(1.0, 2.0) * beat } else { passed.min(0.034) };
            last = Instant::now();
            let passed = passed * motion::PACE.get();
            let drawn = Instant::now();
            // While one wallpaper becomes another one, each thing has the accent of the one that is behind it.
            let flows = self.ink_frame(passed);
            self.ink_tint(Who::Panel);
            let panel = self.panel_frame(passed);
            self.ink_tint(Who::Start);
            let (start, bars) = (self.start_frame(passed), self.bars_frame(passed));
            self.ink_tint(Who::Isle);
            let isle = self.isle_frame(passed);
            self.ink_tint(Who::Desk);
            let desk = self.desk_frame(passed);
            let small = self.find_frame(passed) | self.peek_frame(passed) | self.switch_frame(passed);
            // After the others, because they say where it is.
            let (waves, tiles) = (self.wave_frame(passed), self.tile_frame(passed) | self.over_frame(passed));
            let moves = [flows, panel, start, bars, isle, desk, small, waves, tiles];
            let moving = moves.contains(&true);
            self.watch();
            let shown = self.gpu.commit();
            let work = drawn.elapsed();
            if shown && self.gpu.lost() && self.rebuild().is_err() { std::thread::sleep(Duration::from_millis(500)) }
            if moving {
                if beat == 0.0 { beat = self::beat() }
                self.gpu.wait();
                trace(|| format!("frame: drawn in {:.1}, shown after {:.1}, last picture {:.1} ago, by {}", work.as_secs_f32() * 1e3, last.elapsed().as_secs_f32() * 1e3, self.gpu.age(), moves.map(|m| if m { '1' } else { '0' }).iter().collect::<String>()));
                continue;
            }
            beat = 0.0;
            let wait = self.eased.next().map_or(wait, |s| wait.min(Duration::from_secs_f32(s)));
            let due = Instant::now() + wait.min(self.gpu.calm()).min(Duration::from_secs(60)) + Duration::from_millis(1);
            loop {
                let left = due.saturating_duration_since(Instant::now());
                unsafe { MsgWaitForMultipleObjectsEx(None, left.as_millis() as u32 + 1, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
                // Windows also tells of each step of the pointer. When nothing came of it, there is nothing to do.
                let mut msg = MSG::default();
                let news = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) }.as_bool() || EVENTS.with_borrow(|e| !e.is_empty());
                if news || Instant::now() >= due { trace(|| format!("awake: {}", if news { msg.message } else { 0 })); break }
            }
            last = Instant::now() - Duration::from_millis(16);
        }
    }
}

/// Writes down when things happen, for finding out what holds the pictures up. Only with `SERENITY_TRACE`, the name of a file.
pub fn trace(what: impl FnOnce() -> String) {
    static FILE: std::sync::OnceLock<Option<(Instant, Mutex<std::fs::File>)>> = std::sync::OnceLock::new();
    let file = FILE.get_or_init(|| Some((Instant::now(), Mutex::new(std::fs::File::create(std::env::var_os("SERENITY_TRACE")?).ok()?))));
    if let Some((start, file)) = file { let _ = std::io::Write::write_all(&mut *file.lock().unwrap(), format!("{:9.1} {}\n", start.elapsed().as_secs_f64() * 1e3, what()).as_bytes()); }
}

fn beat() -> f32 {
    let mut t = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let _ = unsafe { DwmGetCompositionTimingInfo(None, &mut t) };
    let rate = t.rateRefresh.uiNumerator as f32 / t.rateRefresh.uiDenominator.max(1) as f32;
    if (20.0..1000.0).contains(&rate) { 1.0 / rate } else { 1.0 / 60.0 }
}

pub fn screens() -> Vec<Screen> {
    if !pretended().is_empty() { return pretended().to_vec() }
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let list = &mut *(list.0 as *mut Vec<Screen>);
        let mut info = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() }, ..Default::default() };
        let (mut dpi, mut same) = (96, 96);
        if GetMonitorInfoW(monitor, &mut info as *mut _ as *mut MONITORINFO).as_bool() {
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
            let name = String::from_utf16_lossy(&info.szDevice[..info.szDevice.iter().position(|c| *c == 0).unwrap_or(0)]);
            let m = info.monitorInfo;
            list.push(Screen { name, area: m.rcMonitor, work: m.rcWork, scale: dpi as f32 / 96.0, main: m.dwFlags & MONITORINFOF_PRIMARY != 0 });
        }
        true.into()
    }
    let mut list: Vec<Screen> = Vec::new();
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize)); }
    list
}

/// For trying things out without being in anyone's way: `SERENITY_SCREENS` names screens that are not there, such as
/// `-20000,0,1920,1080,1;-18080,0,2560,1440,1.5`. Then nothing is shown, takes the keyboard, or is opened.
pub fn pretended() -> &'static [Screen] {
    static K: std::sync::OnceLock<Vec<Screen>> = std::sync::OnceLock::new();
    K.get_or_init(|| std::env::var("SERENITY_SCREENS").unwrap_or_default().split(';').enumerate().filter_map(|(i, s)| {
        let n: Vec<f32> = s.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        let &[x, y, w, h, scale] = n.as_slice() else { return None };
        let area = RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 };
        Some(Screen { name: format!("pretended {i}"), area, work: RECT { bottom: area.bottom - (40.0 * scale) as i32, ..area }, scale, main: i == 0 })
    }).collect())
}

/// Brings a window to the front, with the keyboard.
pub fn come(window: HWND) {
    if !pretended().is_empty() { return }
    unsafe {
        if SetForegroundWindow(window).as_bool() && GetForegroundWindow() == window { return }
        // Windows only lets a program come forward that was just used. A key press counts as that.
        hotkeys::nudge(None);
        if SetForegroundWindow(window).as_bool() && GetForegroundWindow() == window { return }
        // The last way is to share the input of the window in front, unless that one hangs.
        let front = GetForegroundWindow();
        if front.is_invalid() || IsHungAppWindow(front).as_bool() { return }
        let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, None));
        if other != 0 && other != me && AttachThreadInput(me, other, true).as_bool() {
            let _ = SetForegroundWindow(window);
            let _ = AttachThreadInput(me, other, false);
        }
    }
}

pub fn note(event: Event) { EVENTS.with_borrow_mut(|e| e.push_back(event)) }

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let who = match GetWindowLongPtrW(hwnd, GWLP_USERDATA) { 1 => Who::Desk, 2 => Who::Panel, 3 => Who::Find, 4 => Who::Bar, 5 => Who::Peek, 6 => Who::Shots, 7 => Who::Start, 8 => Who::Isle, 10 => Who::Switch, 15 => Who::Ring, 16 => Who::Over, 17 => Who::Flock, 11 => Who::Cards, 12 => Who::Bar2, 13 => Who::Bar3, 14 => Who::Bar4, 9 if msg == WM_WINDOWPOSCHANGING => Who::Wall, _ => return DefWindowProcW(hwnd, msg, wp, lp) };
    let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, (lp.0 >> 16 & 0xFFFF) as i16 as f32);
    let mouse = |kind| note(Event::Mouse(who, kind, x, y));
    if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) && agents::injected() { note(Event::Agent) }
    match msg {
        WM_MOUSEMOVE => {
            // Without asking each time, Windows would not say when the pointer leaves.
            if pretended().is_empty() { let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 }); }
            // Only the newest place matters.
            EVENTS.with_borrow_mut(|e| {
                if let Some(Event::Mouse(w, Mouse::Move, a, b)) = e.back_mut() { if *w == who { (*a, *b) = (x, y); return } }
                e.push_back(Event::Mouse(who, Mouse::Move, x, y));
            });
        }
        // Only the first finger counts. A pen stays a mouse.
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED => {
            let mut kind = PT_MOUSE;
            if GetPointerType((wp.0 & 0xFFFF) as u32, &mut kind).is_err() || kind != PT_TOUCH { return DefWindowProcW(hwnd, msg, wp, lp) }
            let mut at = POINT { x: x as i32, y: y as i32 };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut at);
            let what = match msg { WM_POINTERDOWN => touch::Touch::Down, WM_POINTERUPDATE => touch::Touch::Move, WM_POINTERUP => touch::Touch::Up, _ => touch::Touch::Gone };
            // The flags in the message: first finger, and touching.
            let flags = wp.0 >> 16;
            if what == touch::Touch::Gone || flags & 0x2000 != 0 && (what != touch::Touch::Move || flags & 0x4 != 0) { note(Event::Finger(who, what, at.x as f32, at.y as f32)) }
        }
        WM_POINTERACTIVATE if who.bar() || matches!(who, Who::Desk | Who::Peek | Who::Shots | Who::Isle | Who::Switch | Who::Cards | Who::Flock) => return LRESULT(PA_NOACTIVATE as isize),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            SetCapture(hwnd);
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() { ink::touched(r.left as f32 + x, r.top as f32 + y) }
            mouse(Mouse::Down)
        }
        WM_LBUTTONUP => { mouse(Mouse::Up); let _ = ReleaseCapture(); }
        WM_RBUTTONUP => mouse(Mouse::Right),
        WM_MBUTTONUP => mouse(Mouse::Middle),
        WM_MOUSELEAVE => mouse(Mouse::Leave),
        WM_CAPTURECHANGED => note(Event::Lost(who)),
        WM_MOUSEWHEEL => note(Event::Wheel(who, (wp.0 >> 16) as i16 as f32 / 120.0)),
        // The desktop and the bar never come to the front because of a click.
        WM_MOUSEACTIVATE if who.bar() || matches!(who, Who::Desk | Who::Peek | Who::Shots | Who::Isle | Who::Switch | Who::Cards | Who::Flock) => return LRESULT(MA_NOACTIVATE as isize),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            note(Event::Key(who, VIRTUAL_KEY(wp.0 as u16)));
            if msg == WM_SYSKEYDOWN { return DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_CHAR => {
            thread_local!(static HALF: std::cell::Cell<u16> = const { std::cell::Cell::new(0) });
            let unit = wp.0 as u16;
            if (0xD800..0xDC00).contains(&unit) { HALF.set(unit) }
            else if let Some(Ok(c)) = char::decode_utf16([HALF.take(), unit].into_iter().filter(|u| *u != 0)).next() { if !c.is_control() { note(Event::Char(who, c)) } }
        }
        // Alt opens no menu here, and does not beep.
        WM_SYSCHAR => return LRESULT(0),
        WM_SYSCOMMAND if wp.0 & 0xFFF0 == SC_KEYMENU as usize => return LRESULT(0),
        WM_ACTIVATE => note(Event::Active(who, wp.0 & 0xFFFF != WA_INACTIVE as usize)),
        WM_WINDOWPOSCHANGING if who == Who::Desk && !RAISED.load(Relaxed) => {
            // Always behind all other windows.
            let place = &mut *(lp.0 as *mut WINDOWPOS);
            place.hwndInsertAfter = HWND_BOTTOM;
            place.flags &= !SWP_NOZORDER;
            // A film lies even lower.
            let wall = HWND(match INK.load(Relaxed) { 0 => WALL.load(Relaxed), ink => ink } as *mut _);
            if !wall.is_invalid() {
                match GetWindow(wall, GW_HWNDPREV) { Ok(above) if above != hwnd => place.hwndInsertAfter = above, _ => place.flags |= SWP_NOZORDER }
            }
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGING if who == Who::Wall && !RAISED.load(Relaxed) => {
            let place = &mut *(lp.0 as *mut WINDOWPOS);
            place.hwndInsertAfter = HWND_BOTTOM;
            place.flags &= !SWP_NOZORDER;
            return LRESULT(0);
        }
        WM_GETOBJECT => return say::answer(who, hwnd, wp, lp).unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp)),
        WM_HOTKEY => note(Event::Search),
        WM_DISPLAYCHANGE | WM_DPICHANGED if who == Who::Desk => note(Event::Screens),
        WM_SETTINGCHANGE if who == Who::Desk => match SYSTEM_PARAMETERS_INFO_ACTION(wp.0 as u32) {
            SPI_SETDESKWALLPAPER => note(Event::Wallpaper),
            SPI_SETWORKAREA => note(Event::Screens),
            SPI_SETCLIENTAREAANIMATION => animations(motion::PACE.get() > 0.41),
            _ => {}
        },
        WM_SYSCOLORCHANGE if who == Who::Desk => note(Event::Wallpaper),
        WM_POWERBROADCAST if who == Who::Desk => {
            // Windows says how bright the screen is now. Anything else is about the battery.
            if wp.0 as u32 == PBT_POWERSETTINGCHANGE {
                let what = &*(lp.0 as *const POWERBROADCAST_SETTING);
                if what.PowerSetting == GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS && what.DataLength >= 1 { send(Mail::Light(what.Data[0].min(100))) }
                if what.PowerSetting == GUID_CONSOLE_DISPLAY_STATE && what.DataLength >= 1 { send(Mail::Dark(what.Data[0] == 0)) }
            } else { note(Event::Power) }
            return LRESULT(1);
        }
        WM_CLIPBOARDUPDATE => { if KEEPS.load(Relaxed) { clips::came() } }
        WM_ENDSESSION if wp.0 != 0 => note(Event::Quit),
        MAIL_CAME => note(Event::Mail),
        NUMBER if !pretended().is_empty() && wp.0 == 56 => tile::POINTER.with(|p| p.set(Some((x as i32 + pretended()[0].area.left, y as i32 + pretended()[0].area.top)))),
        NUMBER if !pretended().is_empty() => send(if (80..84).contains(&wp.0) { note(Event::Finger(who, [touch::Touch::Down, touch::Touch::Move, touch::Touch::Up, touch::Touch::Gone][wp.0 - 80], x, y)); Mail::Heard } else if wp.0 == 97 { Mail::Copied(clips::pretend()) } else if wp.0 == 96 { note(Event::Drag(lp.0 == 1)); Mail::Heard } else if wp.0 == 99 { Mail::Start } else if wp.0 == 98 { Mail::Haul(who, (lp.0 != -1).then_some((x, y))) } else if (60..80).contains(&wp.0) { use tile::{Turn::*, Way::*}; let way = [Left, Right, Up, Down][(lp.0 & 3) as usize]; Mail::Tile([OnOff, Go(way), Move(way), Push(way), Loose, Cut, Next, Close][(wp.0 - 60).min(7)]) } else if wp.0 == 58 { Mail::Over } else if wp.0 == 59 { note(Event::Front(lp.0)); Mail::Heard } else if wp.0 >= 90 { Mail::Switch([switch::Turn::Next, switch::Turn::Last, switch::Turn::Row(1), switch::Turn::Take, switch::Turn::Leave][(wp.0 - 90).min(4)]) } else { Mail::Number(wp.0, lp.0 != 0) }),
        TRAY => note(Event::Tray(lp.0 as u32 & 0xFFFF)),
        WM_CLOSE => return LRESULT(0),
        _ if msg == shell() => note(Event::Shell(wp.0 as u32, lp.0)),
        _ if msg == again() => note(Event::Again),
        _ if msg == explorer() => note(Event::Explorer),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

fn known(name: PCWSTR, kept: &'static std::sync::OnceLock<u32>) -> u32 { *kept.get_or_init(|| unsafe { RegisterWindowMessageW(name) }) }
fn again() -> u32 { static K: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); known(w!("SerenityOpenedAgain"), &K) }
fn shell() -> u32 { static K: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); known(w!("SHELLHOOK"), &K) }
fn explorer() -> u32 { static K: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); known(w!("TaskbarCreated"), &K) }

unsafe extern "system" fn front(_: HWINEVENTHOOK, what: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Windows says it about the desktop when a window comes up, also when it was in use before.
    if what == EVENT_OBJECT_REORDER { if window == GetDesktopWindow() { EVENTS.with_borrow_mut(|e| if !matches!(e.back(), Some(Event::Order)) { e.push_back(Event::Order) }) } return }
    if object != 0 || child != 0 { return }
    match what {
        EVENT_SYSTEM_FOREGROUND => note(Event::Front(window.0 as isize)),
        // OLE catches the mouse with a window of its own while something is dragged. No other news of that comes from every program.
        EVENT_SYSTEM_CAPTURESTART | EVENT_SYSTEM_CAPTUREEND => if tasks::class(window) == "CLIPBRDWNDCLASS" { note(Event::Drag(what == EVENT_SYSTEM_CAPTURESTART)) },
        EVENT_SYSTEM_MOVESIZESTART | EVENT_SYSTEM_MOVESIZEEND => note(Event::Hold(window.0 as isize, what == EVENT_SYSTEM_MOVESIZESTART)),
        EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND => note(Event::Sunk),
        EVENT_OBJECT_SHOW => if tasks::is_tray(window.0 as isize) { note(Event::TrayShown) },
        // That is how other programs put their wallpaper into the desktop.
        EVENT_OBJECT_PARENTCHANGE => if matches!(tasks::class(GetAncestor(window, GA_ROOT)).as_str(), "WorkerW" | "Progman") { note(Event::Guest) },
        _ => if GetAncestor(window, GA_ROOT) == window && tasks::moved(window) { EVENTS.with_borrow_mut(|e| if !matches!(e.back(), Some(Event::Moved)) { e.push_back(Event::Moved) }) },
    }
}

/// Things only move when Windows and the user both want it.
pub fn animations(wanted: bool) {
    let mut on = BOOL(1);
    unsafe { let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); }
    motion::MOVES.set(on.as_bool() && wanted && !agents::STILL.load(Relaxed));
}

/// Makes one of the windows, still hidden. Those without [glass] are for the live pictures, which Windows draws below glass.
fn make(who: Who, glass: bool) -> Result<HWND> {
    unsafe {
        let me = GetModuleHandleW(None)?;
        let style = if glass { WS_EX_NOREDIRECTIONBITMAP } else { WINDOW_EX_STYLE(0) } | WS_EX_TOOLWINDOW | match who { Who::Desk => WS_EX_NOACTIVATE,
            // Clicks go through the film to the desktop of Windows.
            Who::Wall | Who::Ring | Who::Fly | Who::Ink => WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED, Who::Bar | Who::Bar2 | Who::Bar3 | Who::Bar4 | Who::Peek | Who::Shots | Who::Isle | Who::Switch | Who::Cards | Who::Flock => WS_EX_NOACTIVATE | WS_EX_TOPMOST, _ => WS_EX_TOPMOST };
        let made = CreateWindowExW(style, w!("Yugen"), w!("Yugen"), WS_POPUP, 0, 0, 1, 1, None, None, me, None)?;
        SetWindowLongPtrW(made, GWLP_USERDATA, who as isize);
        say::home(who, made);
        if matches!(who, Who::Wall | Who::Ring | Who::Fly | Who::Ink) { SetLayeredWindowAttributes(made, COLORREF(0), 255, LWA_ALPHA)? }
        Ok(made)
    }
}

/// Leaves a note about what went wrong, because there is no window to say it in.
fn remember_crashes() {
    std::panic::set_hook(Box::new(|what| {
        let time = day::local();
        let _ = std::fs::write(store::State::folder().join("crash.txt"), format!("{:04}-{:02}-{:02} {:02}:{:02}, Yugen {}\n{what}\n", time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, env!("CARGO_PKG_VERSION")));
    }));
}

fn main() -> Result<()> {
    let words: Vec<String> = std::env::args().collect();
    if let [_, guard, process, window] = words.as_slice() { if guard == "--guard" {
        tasks::guard(process.parse().unwrap_or(0), window.split(',').filter_map(|w| w.parse().ok()).collect());
        return Ok(());
    } }
    if let Some(how) = agents::asked(&words) { std::process::exit(how) }
    remember_crashes();
    // A Yugen that runs has fetched this one. Only when something goes wrong a window comes.
    if let Some(old) = install::updates(&words) { return install::replace(old).or_else(|why| setup::run(false, Some(why))) }
    if let Some(removes) = install::asked(&words) { return setup::run(removes, None) }
    unsafe {
        // Both names are from when it was called Serenity, so the old one and the new one never run side by side.
        let _lock = CreateMutexW(None, true, w!("Local\\SerenityForWindows"))?;
        if pretended().is_empty() && GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = PostMessageW(HWND_BROADCAST, again(), WPARAM(0), LPARAM(0));
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let _ = windows::Win32::System::Ole::OleInitialize(None);
        // So a busy computer does not make the glass stutter.
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window),
            hInstance: GetModuleHandleW(None)?.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("Yugen"),
            style: CS_DBLCLKS,
            ..Default::default()
        });
        let desk = make(Who::Desk, true)?;
        DESK.store(desk.0 as isize, Relaxed);
        let gpu = gpu::Gpu::new()?;
        store::State::move_in();
        if pretended().is_empty() { panel::starts_on() }
        let tour = install::wants_tour();
        let (st, found) = store::State::load();
        let screens = screens();
        let mut app = App {
            more: Vec::new(),
            homes: [make(Who::Bar2, true)?, make(Who::Bar3, true)?, make(Who::Bar4, true)?],
            haul: bar::Haul::default(),
            finger: None,
            touched: 0,
            by_finger: false,
            rests: None,
            bar: bar::Bar::new(&gpu, Who::Bar, make(Who::Bar, true)?, [make(Who::Peek, true)?, make(Who::Shots, false)?], screens.iter().find(|s| s.main).unwrap_or(&screens[0]).clone())?,
            start: start::Start::new(&gpu, make(Who::Start, true)?)?,
            scene_run: None, scene_turn: 0,
            over: over::Over::new(&gpu, make(Who::Over, true)?, make(Who::Flock, false)?)?,
            tiles: tile::Tiles::new(&gpu, make(Who::Ring, true)?, make(Who::Fly, false)?)?,
            switch: switch::Switch::new(&gpu, make(Who::Switch, true)?, make(Who::Cards, false)?)?,
            isle: isle::Isle::new(&gpu, make(Who::Isle, true)?, screens.iter().find(|s| s.main).unwrap_or(&screens[0]).clone())?,
            news: Default::default(),
            sound: (0.0, false),
            song: None,
            tune: player::Tune::new(),
            pulse: Default::default(),
            land: None,
            carries: None,
            pastes: false,
            eased: Default::default(),
            graphics: (0, false),
            pulsed: (Default::default(), Instant::now() - Duration::from_secs(2)),
            listens: false,
            tried: [false; 2],
            lost: found == store::Found::Lost,
            sets: sets::Sets::default(),
            reading: (false, false),
            second: 99,
            status: status::Status::default(),
            dim: 0,
            slid: None,
            mix: mixer::Mix::default(),
            wave: wave::Wave::default(),
            lyrics: Default::default(),
            looking: false, doubts: false,
            sorting: false,
            desk: desk::Desk::new(&gpu, desk)?,
            panel: panel::Panel::new(&gpu, make(Who::Panel, true)?)?,
            find: find::Find::new(&gpu, make(Who::Find, true)?)?,
            scene: wall::Scene::empty(st.look.clone()),
            behind: HashMap::new(),
            moving: behind::Moving::new(make(Who::Wall, true)?),
            ink: ink::Ink::new(make(Who::Ink, true)?),
            game_not: false,
            calm: Default::default(),
            put_away: (Vec::new(), None),
            screens,
            weather: weather::Forecast::load(),
            saved: store::State::default(),
            asking: Vec::new(),
            later: Vec::new(),
            ticked: Vec::new(),
            hotkey: false,
            wallpaper: None,
            minute: 99,
            quit: false,
            gpu, st,
        };
        if matches!(found, store::Found::New | store::Found::Lost) { app.first() }
        index::COLOUR.store(app.st.look.icons == store::Icons::Colour, Relaxed);
        app.saved.look = app.st.look.clone();
        app.wear();
        app.place_desk();
        app.read_wallpaper();
        app.settle(true);
        app.listen(true);
        tray::add(desk);
        for what in [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_SHOW, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_REORDER, EVENT_SYSTEM_CAPTURESTART, EVENT_SYSTEM_CAPTUREEND, EVENT_OBJECT_PARENTCHANGE, EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND] { SetWinEventHook(what, what, None, Some(front), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS); }
        let _ = RegisterShellHookWindow(desk);
        if pretended().is_empty() { let _ = windows::Win32::System::DataExchange::AddClipboardFormatListener(desk); }
        if pretended().is_empty() { for what in [&GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS, &GUID_CONSOLE_DISPLAY_STATE] { let _ = RegisterPowerSettingNotification(HANDLE(desk.0), what, DEVICE_NOTIFY_WINDOW_HANDLE); } }
        (app.start.round, app.bar.peek.round) = (app.st.look.round, app.st.look.round);
        shelf::listen(app.isle.window);
        app.isle.things = clips::begin(&app.st.clips, &app.st.isle.files, found == store::Found::Fine);
        if found != store::Found::Fine { app.isle_keep() }
        let [peek, shots] = app.bar.peek.windows();
        for (window, who) in [(app.bar.window, Who::Bar), (app.homes[0], Who::Bar2), (app.homes[1], Who::Bar3), (app.homes[2], Who::Bar4), (peek, Who::Peek), (shots, Who::Shots)] { shelf::notice(window, who) }
        mixer::ask(mixer::Ask::Listen);
        app.place_isle();
        if app.minds() { status::ask(status::Ask::Look) }
        if app.st.bar.on { app.set_bar(true) } else { tasks::free_strip(None); }
        app.hear_keys();
        app.orders_look();
        app.tile_look();
        if !app.st.welcomed || tour { app.open(panel::Page::Hello(0)) }
        app.run();
        if app.st.bar.on { app.end_bar() }
        tray::remove(desk);
        app.st.save();
    }
    Ok(())
}
