//! For programs that work with the computer on somebody's behalf. While one clicks, Yugen holds still: nothing moves, nothing
//! opens just because the pointer passes, and what usually hides stays. And where the user allows it, `yugen.exe --do "..."`
//! gives orders to the Yugen that runs, and `yugen.exe --list` says what there is. Nothing of that removes anything, sends
//! anything or switches the computer off.

use crate::find::fits;
use crate::store::Layout;
use crate::ui::act;
use crate::{glow, index, note, panel, say, send, sets, tasks, App, Event, Mail, Who};
use std::sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc::{channel, Sender}};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::{Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1}, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
use windows::Win32::System::Pipes::*;
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMO_INJECTED, INPUT_MESSAGE_SOURCE};

/// For so long after the last thing it did, a program still counts as working.
const LASTS: Duration = Duration::from_secs(120);

/// Whether Yugen holds still.
#[derive(Default)]
pub struct Calm {
    /// The user, or an order, wants it until further notice.
    pub hand: bool,
    until: Option<Instant>,
    /// The user ended it, and it does not come back by itself before this.
    not: Option<Instant>,
}

/// The same, for whoever asks in the middle of a message.
pub static STILL: AtomicBool = AtomicBool::new(false);

/// Whether the message that is handled now was made by a program and not by a mouse.
pub fn injected() -> bool {
    let mut from = INPUT_MESSAGE_SOURCE::default();
    unsafe { GetCurrentInputMessageSource(&mut from) }.is_ok() && from.originId == IMO_INJECTED
}

impl App {
    pub fn calm(&self) -> bool { self.calm.hand || self.calm.until.is_some_and(|u| u > Instant::now()) }

    /// A program did something here.
    pub fn calm_for(&mut self) {
        let now = Instant::now();
        if self.calm.not.is_some_and(|n| n > now) { self.calm.not = Some(now + LASTS); return }
        if !self.st.agents.calm { return }
        let was = self.calm.until.replace(now + LASTS).is_some();
        if !was { self.calm_changed(); self.after(LASTS.as_millis() as u64 + 50, act(|a| a.calm_look())) }
    }

    /// It ends by itself once nothing was done for a while.
    fn calm_look(&mut self) {
        let Some(until) = self.calm.until else { return };
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() { self.calm.until = None; self.calm_changed() } else { self.after(left.as_millis() as u64 + 50, act(|a| a.calm_look())) }
    }

    pub fn calm_hand(&mut self, on: bool) {
        self.calm = Calm { hand: on, until: None, not: (!on).then(|| Instant::now() + LASTS) };
        self.calm_changed();
    }

    fn calm_changed(&mut self) {
        STILL.store(self.calm(), Relaxed);
        crate::animations(self.st.look.speed > 0.0);
        self.all_stale();
    }

    /// Lets others in, or no longer.
    pub fn orders_look(&mut self) { if self.st.agents.orders { listen() } HEARS.store(self.st.agents.orders, Relaxed) }

    /// Does what was asked for. What went wrong begins with "Error".
    pub fn order(&mut self, line: &str) -> String {
        let (what, rest) = line.trim().split_once(char::is_whitespace).unwrap_or((line.trim(), ""));
        let rest = rest.trim().trim_matches('"');
        let low = rest.to_lowercase();
        self.calm_for();
        // The best of what fits, such as vsc for Visual Studio Code.
        fn best<'a, T>(all: impl Iterator<Item = &'a T>, name: impl Fn(&T) -> &str, typed: &str) -> Option<&'a T> { if typed.is_empty() { return None } all.filter_map(|t| Some((fits(name(t), typed)?, t))).max_by_key(|f| (f.0, std::cmp::Reverse(name(f.1).chars().count()))).map(|f| f.1) }
        let no = |kind: &str| format!("Error: there is no {kind} called \"{rest}\". yugen.exe --list says what there is.");
        match what.to_lowercase().as_str() {
            "open" => {
                let Some(app) = best(self.find.apps.iter(), |a| &a.name, &low).cloned() else { return no("app") };
                self.st.opened(&app.path);
                index::open(&app.path);
                format!("Opening {}", app.name)
            }
            "page" => {
                let Some((page, _, name)) = best(panel::SHELF.iter(), |p| p.2, &low) else { return no("page") };
                self.open(*page);
                format!("The page {name} is open")
            }
            "setup" => {
                self.sets_read();
                let Some(name) = best(self.sets.list.iter(), |s| &s.name, &low).map(|s| s.name.clone()) else { return no("setup") };
                self.sets_show(&name);
                self.sets_use();
                format!("Using {name}. The setup \"{}\" has what was there before.", sets::BEFORE)
            }
            "layout" => {
                let Some(i) = Layout::NAMES.iter().position(|n| n.to_lowercase() == low) else { return no("layout") };
                self.tile_layout(Layout::ALL[i]);
                format!("The layout is {}", Layout::NAMES[i])
            }
            "wallpaper" => {
                if let Some(w) = sets::WALLS.iter().find(|w| w.0.to_lowercase() == low) { self.use_wall(w.0); return format!("The wallpaper is {}", w.0) }
                let Some(s) = low.strip_prefix("live ").and_then(|l| glow::SCENES.iter().find(|s| s.1.to_lowercase() == l)) else { return no("wallpaper") };
                self.set_film(format!("{}{}", glow::MARK, s.0));
                format!("The live wallpaper is {}", s.1)
            }
            "scene" => {
                let Some(name) = best(self.st.scenes.iter(), |s| &s.name, &low).map(|s| s.name.clone()) else { return no("scene") };
                self.scene_open(&name);
                format!("Opening {name}")
            }
            "search" => {
                if self.find.open { self.close_find() }
                self.toggle_find();
                for c in rest.chars().filter(|c| !c.is_control()) { note(Event::Char(Who::Find, c)) }
                "The search is open".into()
            }
            "start" => { if !self.start.open { self.toggle_start() } if self.start.open { "The Start menu is open".into() } else { "Error: the Start menu can't open now".into() } }
            "close" => { self.close_start(); self.close_find(); self.close_panel(); self.isle_open(false); "Closed what Yugen had open".into() }
            "windows" => {
                let all: Vec<String> = self.bar.wins.iter().filter(|w| !w.title.is_empty()).map(|w| format!("  {}", w.title)).collect();
                if all.is_empty() { "No window is open".into() } else { format!("Windows\n{}", all.join("\n")) }
            }
            "front" => {
                let Some((w, title)) = best(self.bar.wins.iter(), |w| &w.title, &low).map(|w| (w.window, w.title.clone())) else { return no("window") };
                tasks::bring(w);
                format!("Bringing {title} to the front")
            }
            "calm" => match low.as_str() {
                "on" => { self.calm_hand(true); "Yugen holds still".into() }
                "off" => { self.calm_hand(false); "Yugen moves again".into() }
                _ => "Error: calm takes on or off".into(),
            },
            "list" => self.orders_list(),
            _ => format!("Error: \"{what}\" is not something Yugen does. yugen.exe --list says what is."),
        }
    }

    fn orders_list(&mut self) -> String {
        self.sets_read();
        let line = |what: &str, names: Vec<&str>| if names.is_empty() { String::new() } else { format!("  {what}: {}\n", names.join(", ")) };
        let mut all = String::from("yugen.exe --do \"...\"\n  see                 what Yugen shows now, with the place of each thing on the screen\n  open <app>          opens an app\n  search <text>       opens the search with that text\n  start               opens the Start menu\n  close               closes what Yugen has open\n  windows             the open windows\n  front <title>       brings a window to the front\n  page <name>         opens a page of the settings\n  setup <name>        changes the widgets, the look and the wallpaper\n  layout <name>       how windows share the screen\n  wallpaper <name>    another wallpaper, or \"live\" and the name of one that moves\n  scene <name>        opens several apps, each in its place\n  calm on|off         holds still, so that screenshots and clicks are reliable\n\nNames\n");
        all += &line("page", panel::SHELF.iter().map(|p| p.2).collect());
        all += &line("setup", self.sets.list.iter().map(|s| s.name.as_str()).collect());
        all += &line("layout", Layout::NAMES.to_vec());
        all += &line("wallpaper", sets::WALLS.iter().map(|w| w.0).collect());
        all += &line("wallpaper live", glow::SCENES.iter().map(|s| s.1).collect());
        all += &line("scene", self.st.scenes.iter().map(|s| s.name.as_str()).collect());
        all += &line("app", self.find.apps.iter().map(|a| a.name.as_str()).collect());
        all
    }
}

// The way in: a pipe that only the same user on the same computer can open.

static HEARS: AtomicBool = AtomicBool::new(false);
/// The longest order, in bytes.
const LONG: usize = 2000;

/// Each folder with settings has a pipe of its own, so that trying things out never reaches the real one.
fn name() -> Vec<u16> {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    crate::store::State::folder().hash(&mut h);
    crate::gpu::wide(&format!("\\\\.\\pipe\\Yugen-{:016x}", h.finish()))
}

fn listen() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| { let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(|| unsafe {
        let name = name();
        let mut who = PSECURITY_DESCRIPTOR::default();
        // Everything for the one it belongs to, and nothing for anybody else.
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:P(A;;GA;;;OW)"), SDDL_REVISION_1, &mut who, None).is_err() { return }
        let may = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: who.0, bInheritHandle: false.into() };
        // Nobody else may have taken the name before.
        let pipe = CreateNamedPipeW(PCWSTR(name.as_ptr()), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 64 << 10, 4 << 10, 0, Some(&may));
        let _ = LocalFree(HLOCAL(who.0));
        if pipe.is_invalid() { return }
        loop {
            if ConnectNamedPipe(pipe, None).is_err() && GetLastError() != ERROR_PIPE_CONNECTED { std::thread::sleep(Duration::from_secs(1)) }
            let mut text = vec![0u8; LONG];
            let mut read = 0;
            if ReadFile(pipe, Some(&mut text), Some(&mut read), None).is_ok() {
                let line = String::from_utf8_lossy(&text[..read as usize]).into_owned();
                let said = reply(&line);
                let _ = WriteFile(pipe, Some(said.as_bytes()), None, None);
                let _ = FlushFileBuffers(pipe);
            }
            let _ = DisconnectNamedPipe(pipe);
        }
    }); });
}

fn reply(line: &str) -> String {
    if !HEARS.load(Relaxed) { return NOT.into() }
    if line.trim().eq_ignore_ascii_case("see") { return say::written() }
    let (to, from) = channel();
    send(Mail::Order(line.into(), to));
    from.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| "Error: Yugen does not answer".into())
}

const NOT: &str = "Error: Yugen takes no commands. The user can allow them in its settings: General, AI agents.";

pub type Back = Sender<String>;

/// Whether this was started to give an order to the Yugen that runs. Then it says the answer and how that went.
pub fn asked(words: &[String]) -> Option<i32> {
    let line = match words.get(1).map(String::as_str) { Some("--list") => "list".to_string(), Some("--do") => words[2..].join(" "), _ => return None };
    let said = if line.trim().is_empty() || line.len() > LONG { "Error: say what to do, such as yugen.exe --do \"open Notepad\"".into() } else { ask(&line).unwrap_or(NOT.into()) };
    write(&format!("{said}\n"));
    Some(said.starts_with("Error") as i32)
}

fn ask(line: &str) -> Option<String> {
    let name = name();
    unsafe {
        let from = Instant::now();
        let pipe = loop {
            // Whoever is on the other side learns nothing about this one.
            match CreateFileW(PCWSTR(name.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_NONE, None, OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS, None) {
                Ok(p) => break p,
                Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() && from.elapsed() < Duration::from_secs(8) => { let _ = WaitNamedPipeW(PCWSTR(name.as_ptr()), 500); }
                Err(_) => return None,
            }
        };
        let sent = WriteFile(pipe, Some(line.as_bytes()), None, None).is_ok();
        let (mut all, mut part) = (Vec::new(), vec![0u8; 16 << 10]);
        while sent {
            let mut read = 0;
            // A long answer comes in pieces.
            let more = ReadFile(pipe, Some(&mut part), Some(&mut read), None).is_err();
            all.extend_from_slice(&part[..read as usize]);
            if !more || read == 0 { break }
        }
        let _ = CloseHandle(pipe);
        (!all.is_empty()).then(|| String::from_utf8_lossy(&all).into_owned())
    }
}

/// Says something where this was started. A program with windows has no place for that unless it is given one.
fn write(text: &str) {
    unsafe {
        let mut to = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
        let given = !to.is_invalid() && to != HANDLE::default();
        if given { let _ = WriteFile(to, Some(text.as_bytes()), None, None); return }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() { return }
        to = CreateFileW(w!("CONOUT$"), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).unwrap_or_default();
        let wide: Vec<u16> = format!("\n{text}").encode_utf16().collect();
        let _ = windows::Win32::System::Console::WriteConsoleW(to, &wide, None, None);
    }
}
