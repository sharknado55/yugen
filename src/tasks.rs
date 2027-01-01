//! The windows that are open, which app each belongs to, and what can be done with them.

use crate::gpu::wide;
use crate::index::App;
use crate::store::Edge;
use crate::Mail;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows::core::{Interface, PWSTR, VARIANT};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, IsWindowEnabled};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How Windows tells apps apart: a name some of them give themselves, and their program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Badge {
    pub id: String,
    pub exe: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub window: isize,
    pub title: String,
    pub badge: Badge,
}

/// Everything that needs to be known about where windows are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ground {
    pub maximized: bool,
    pub fullscreen: bool,
    /// Windows share the screen in a layout, which leaves as little of it as a maximized one.
    pub tiled: bool,
    /// Another window lies where the pill is.
    pub covered: bool,
    /// A game runs somewhere, also in a window or minimized.
    pub game: bool,
    /// It is what is used right now.
    pub plays: bool,
}

impl Ground { pub fn full(&self) -> bool { self.maximized || self.tiled } }

pub fn title(window: HWND) -> String {
    let mut text = [0u16; 256];
    let n = unsafe { GetWindowTextW(window, &mut text) } as usize;
    String::from_utf16_lossy(&text[..n])
}

pub fn class(window: HWND) -> String {
    let mut text = [0u16; 64];
    let n = unsafe { GetClassNameW(window, &mut text) } as usize;
    String::from_utf16_lossy(&text[..n])
}

pub fn shown(window: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(window).as_bool() { return false }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        cloaked == 0
    }
}

/// Whether a window lies elsewhere or is seen in another way than when it told of this last. Many say that they moved and did not.
pub fn moved(window: HWND) -> bool {
    thread_local!(static LAST: std::cell::RefCell<Vec<(isize, [i32; 4], [bool; 4])>> = const { std::cell::RefCell::new(Vec::new()) });
    let mut r = RECT::default();
    let seen = unsafe {
        let _ = GetWindowRect(window, &mut r);
        [shown(window), IsIconic(window).as_bool(), IsZoomed(window).as_bool(), GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0]
    };
    let place = [r.left, r.top, r.right, r.bottom];
    LAST.with_borrow_mut(|all| {
        let before = all.iter().position(|a| a.0 == window.0 as isize).map(|i| all.remove(i));
        // The ones that moved last stay in front, so the list never has to be cleaned.
        all.insert(0, (window.0 as isize, place, seen));
        all.truncate(40);
        match before { Some(b) => b.1 != place && (seen[0] || b.2[0]) || b.2 != seen, None => seen[0] }
    })
}

/// Whose window it is, for the order of the windows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kin { Own, Desktop, Other }

/// All windows that can be seen, from the top. [desk] is the window with the widgets, everything below the desktop of Windows and it is left out.
pub fn order(desk: HWND) -> Vec<(isize, Kin, bool)> {
    let mut all: Vec<isize> = Vec::new();
    unsafe { let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize)); }
    let me = std::process::id();
    let mut list = Vec::new();
    let (mut own, mut wall) = (false, false);
    for w in all {
        let window = HWND(w as *mut _);
        let mut process = 0;
        let mut r = RECT::default();
        unsafe {
            if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() || GetWindowRect(window, &mut r).is_err() { continue }
            GetWindowThreadProcessId(window, Some(&mut process));
        }
        // Tiny ones and those that let clicks through, such as the ones that Explorer keeps for itself, cover nothing.
        if process != me && (r.right - r.left < 60 || r.bottom - r.top < 60) { continue }
        let kin = if process == me { Kin::Own } else if matches!(class(window).as_str(), "WorkerW" | "Progman") { Kin::Desktop } else { Kin::Other };
        if kin == Kin::Other && !shown(window) { continue }
        list.push((w, kin, unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0));
        own |= window == desk;
        wall |= kin == Kin::Desktop;
        if own && wall { break }
    }
    list
}

/// The windows of programs that can be seen, from the top, and whether each is always on top. Below the desktop there are none.
pub fn standing(desk: HWND) -> Vec<(isize, bool)> {
    order(desk).into_iter().take_while(|o| o.1 != Kin::Desktop).filter(|o| o.1 == Kin::Other && belongs(HWND(o.0 as *mut _))).map(|o| (o.0, o.2)).collect()
}

/// Opens those of [windows] that are still minimized. The first one was in front, so it comes last.
pub fn give_back(windows: Vec<isize>) {
    let small = |w: isize| unsafe { IsWindow(HWND(w as *mut _)).as_bool() && IsWindowVisible(HWND(w as *mut _)).as_bool() && IsIconic(HWND(w as *mut _)).as_bool() };
    let away: Vec<isize> = windows.into_iter().filter(|w| small(*w)).collect();
    crate::trace(|| format!("{} windows did not come back by themselves", away.len()));
    let Some(front) = away.first().copied() else { return };
    crate::aside(move || {
        for w in away.into_iter().rev() {
            // The other way also reaches windows that run as administrator.
            unsafe { if !ShowWindowAsync(HWND(w as *mut _), SW_RESTORE).as_bool() { SwitchToThisWindow(HWND(w as *mut _), true) } }
            // Each one gets a moment, so that they lie in the same order again.
            for _ in 0..12 { if !small(w) { break } std::thread::sleep(std::time::Duration::from_millis(20)) }
        }
        bring(front);
    });
}

/// Which window is used: the one in [front], or the uppermost one while that is a panel of Yugen or of Windows. Nothing is used
/// while somebody looks at the desktop. [apps] are those that can be seen, from the top.
fn used(apps: &[isize], front: isize, desktop: bool) -> Option<isize> { if desktop { None } else { apps.iter().find(|a| **a == front).or(apps.first()).copied() } }

/// Whether another program, such as Lively Wallpaper, shows something in the desktop of Windows, below the icons.
pub fn guest(screens: &[RECT]) -> bool {
    if !crate::pretended().is_empty() { return std::env::var("SERENITY_GUEST").is_ok() }
    unsafe extern "system" fn tops(w: HWND, list: LPARAM) -> BOOL {
        if matches!(class(w).as_str(), "WorkerW" | "Progman") { let _ = EnumChildWindows(w, Some(collect), list); }
        TRUE
    }
    let mut all: Vec<isize> = Vec::new();
    unsafe { let _ = EnumWindows(Some(tops), LPARAM(&mut all as *mut _ as isize)); }
    all.into_iter().any(|w| unsafe {
        let w = HWND(w as *mut _);
        let (mut process, mut shell, mut r) = (0, 0, RECT::default());
        if !IsWindowVisible(w).as_bool() || GetWindowRect(w, &mut r).is_err() { return false }
        GetWindowThreadProcessId(w, Some(&mut process));
        GetWindowThreadProcessId(GetAncestor(w, GA_ROOT), Some(&mut shell));
        // Small things there are gadgets, and no wallpaper.
        process != shell && process != std::process::id() && screens.iter().any(|s| {
            let (wide, high) = (r.right.min(s.right) - r.left.max(s.left), r.bottom.min(s.bottom) - r.top.max(s.top));
            wide * 10 > (s.right - s.left) * 8 && high * 10 > (s.bottom - s.top) * 8
        })
    })
}

/// Whether a window belongs into a taskbar, by the rules of Windows.
pub fn belongs(window: HWND) -> bool {
    unsafe {
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
        if !IsWindowVisible(window).as_bool() { return false }
        if !style.contains(WS_EX_APPWINDOW) && (style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE) || GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid())) { return false }
        // Asking the program for the length of its title would mean waiting for its answer. Windows knows whether there is one.
        InternalGetWindowText(window, &mut [0; 2]) > 0 && shown(window)
    }
}

/// The part of its screen a maximized window has.
pub fn work_of(window: HWND) -> Option<RECT> { space(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }).map(|s| s.1) }

/// The program of a window, with its folder.
pub fn program(window: HWND) -> String { let mut p = 0; unsafe { GetWindowThreadProcessId(window, Some(&mut p)); } crate::games::program(p) }

/// All of the screen a window is on.
pub fn whole_screen(window: HWND) -> Option<RECT> { space(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }).map(|s| s.0) }

pub fn badge(window: HWND) -> Badge {
    if class(window) == "CabinetWClass" { return Badge { id: "Microsoft.Windows.Explorer".into(), exe: String::new() } }
    let mut found = Badge::default();
    unsafe {
        if let Ok(store) = SHGetPropertyStoreForWindow::<_, IPropertyStore>(window) {
            if let Ok(value) = store.GetValue(&PKEY_AppUserModel_ID) { found.id = windows::core::BSTR::try_from(&value).map(|b| b.to_string()).unwrap_or_default() }
        }
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) {
            let mut text = [0u16; 512];
            let mut n = text.len() as u32;
            if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut n).is_ok() { found.exe = String::from_utf16_lossy(&text[..n as usize]) }
            let mut n = text.len() as u32;
            if found.id.is_empty() && GetApplicationUserModelId(process, &mut n, PWSTR(text.as_mut_ptr())) == ERROR_SUCCESS && n > 1 { found.id = String::from_utf16_lossy(&text[..n as usize - 1]) }
            let _ = CloseHandle(process);
        }
    }
    found
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Off { Lock, Sleep, Restart, Down }

/// What the power button of the Start menu offers. Programs with something unsaved can still hold it up.
pub fn power(what: Off) {
    if !crate::pretended().is_empty() {
        let _ = std::fs::write(crate::store::State::folder().join("opened.txt"), format!("{what:?}"));
        return;
    }
    crate::aside(move || unsafe {
        let run = |how: &str| {
            use std::os::windows::process::CommandExt;
            // Without a black window.
            let _ = std::process::Command::new("shutdown.exe").args([how, "/t", "0"]).creation_flags(0x0800_0000).spawn();
        };
        match what {
            Off::Lock => { let _ = windows::Win32::System::Shutdown::LockWorkStation(); }
            Off::Sleep => { let _ = windows::Win32::System::Power::SetSuspendState(false, false, false); }
            Off::Restart => run("/r"),
            Off::Down => run("/s"),
        }
    });
}

/// What the bar wants to know. Asking other programs can take a while, so it is never done where things move.
pub enum See {
    Windows,
    /// Each screen, and where its bar lies while it is small.
    Ground(Vec<(RECT, RECT, Edge)>),
}

pub fn see(what: See) {
    use std::sync::{mpsc::{channel, Sender}, Mutex, OnceLock};
    // Finding out about a new window can take long. Where the bar stands may not wait for that, so each has its own thread.
    static ASK: OnceLock<[Mutex<Sender<See>>; 2]> = OnceLock::new();
    let ask = ASK.get_or_init(|| {
        let ((list, lists), (stand, stands)) = (channel(), channel());
        crate::aside(move || {
            let (mut known, mut list) = (HashMap::new(), Vec::new());
            for _ in lists { list = windows(&mut known, &list); crate::trace(|| "windows read".into()); crate::send(Mail::Windows(list.clone())) }
        });
        crate::aside(move || {
            let mut games = crate::games::Games::default();
            while let Ok(mut what) = stands.recv() {
                // Only the newest question counts.
                while let Ok(newer) = stands.try_recv() { what = newer }
                if let See::Ground(all) = what { for (screen, pill, edge) in all { crate::send(Mail::Ground(screen, ground(screen, pill, edge, &mut games))) } }
            }
        });
        [Mutex::new(list), Mutex::new(stand)]
    });
    let _ = ask[matches!(what, See::Ground(..)) as usize].lock().unwrap().send(what);
}

/// Every window there is, from the top.
pub fn pile() -> Vec<isize> {
    let mut all = Vec::new();
    unsafe { let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize)); }
    all
}

/// All windows for the bar, the ones that were opened first in front. [known] keeps what was found out about each.
fn windows(known: &mut HashMap<isize, Badge>, before: &[Win]) -> Vec<Win> {
    let all = pile();
    known.retain(|w, _| all.contains(w));
    let mut list: Vec<Win> = all.into_iter().filter(|w| belongs(HWND(*w as *mut _))).map(|window| {
        let badge = known.entry(window).or_insert_with(|| badge(HWND(window as *mut _))).clone();
        Win { window, title: title(HWND(window as *mut _)), badge }
    }).collect();
    let place = |w: &Win| before.iter().position(|b| b.window == w.window).unwrap_or(usize::MAX);
    list.sort_by_key(place);
    // Pictures of a pretended screen can leave a program out.
    if !crate::pretended().is_empty() { if let Ok(name) = std::env::var("SERENITY_WITHOUT") { list.retain(|w| !w.badge.exe.contains(&name)) } }
    list
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    (*(list.0 as *mut Vec<isize>)).push(window.0 as isize);
    true.into()
}

/// The app of a window among those that are installed, or one made up from its program.
pub fn owner(badge: &Badge, title: &str, apps: &[App]) -> App {
    let same = |a: &str, b: &str| !a.is_empty() && a.eq_ignore_ascii_case(b);
    let id = |a: &App| a.path.strip_prefix("shell:AppsFolder\\").map(str::to_string).unwrap_or_default();
    if let Some(a) = apps.iter().find(|a| same(&id(a), &badge.id)).or_else(|| apps.iter().find(|a| same(&a.exe, &badge.exe))) { return a.clone() }
    let stem = badge.exe.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe").to_string();
    // Some are started by a helper that updates them, so neither fits. Their name still does.
    if let Some(a) = apps.iter().find(|a| same(&a.name, &stem)) { return a.clone() }
    let mut name = stem.clone();
    if let Some(first) = name.get_mut(0..1) { first.make_ascii_uppercase() }
    if name.is_empty() { name = title.into() }
    App { name, path: if badge.exe.is_empty() { badge.id.clone() } else { badge.exe.clone() }, exe: badge.exe.clone() }
}

/// Looks at the windows on one screen. [pill] is where the bar lies while it is small.
fn ground(screen: RECT, pill: RECT, edge: Edge, games: &mut crate::games::Games) -> Ground {
    let mut all: Vec<isize> = Vec::new();
    unsafe { let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize)); }
    let apps: Vec<HWND> = all.iter().map(|w| HWND(*w as *mut _)).filter(|w| belongs(*w)).collect();
    let mut g = Ground { game: games.any(apps.iter().copied()), ..Default::default() };
    let front = unsafe { GetForegroundWindow() };
    let is_desktop = |w: HWND| matches!(class(w).as_str(), "WorkerW" | "Progman");
    let me = std::process::id();
    let over = |a: &RECT, b: &RECT| a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
    if g.game {
        let seen: Vec<isize> = all.iter().map(|w| HWND(*w as *mut _)).take_while(|w| !is_desktop(*w) || !unsafe { IsWindowVisible(*w) }.as_bool()).filter(|w| {
            let mut r = RECT::default();
            // While trying things out only what lies on the pretended screen counts.
            apps.contains(w) && unsafe { !IsIconic(*w).as_bool() && (crate::pretended().is_empty() || GetWindowRect(*w, &mut r).is_ok() && over(&r, &screen)) }
        }).map(|w| w.0 as isize).collect();
        let real = crate::pretended().is_empty();
        g.plays = used(&seen, if real { front.0 as isize } else { 0 }, real && is_desktop(front)).is_some_and(|w| games.is(HWND(w as *mut _)));
    }
    for w in all {
        let w = HWND(w as *mut _);
        let mut process = 0;
        let mut r = RECT::default();
        unsafe {
            if IsIconic(w).as_bool() || !IsWindowVisible(w).as_bool() || GetWindowRect(w, &mut r).is_err() || !over(&r, &screen) { continue }
            // "Show desktop" lifts the desktop above windows that can't be minimized. They cover nothing then.
            if is_desktop(w) && shown(w) && r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom { break }
            GetWindowThreadProcessId(w, Some(&mut process));
        }
        if process == me || !shown(w) { continue }
        let desktop = matches!(class(w).as_str(), "WorkerW" | "Progman" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd");
        // Something that covers the whole screen is a film or a game, unless it is Start, Alt + Tab or the overview of all windows.
        let passing = matches!(class(w).as_str(), "Windows.UI.Core.CoreWindow" | "MultitaskingViewFrame" | "ForegroundStaging" | "XamlExplorerHostIslandWindow");
        if !passing && (w == front || !crate::pretended().is_empty()) && !desktop && r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom { g.fullscreen = true }
        if desktop || !apps.contains(&w) { continue }
        let middle = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        let here = middle.x >= screen.left && middle.x < screen.right && middle.y >= screen.top && middle.y < screen.bottom;
        // Some programs only make themselves as large as that.
        let mut rest = screen;
        match edge { Edge::Bottom => rest.bottom = pill.top, Edge::Top => rest.top = pill.bottom, Edge::Left => rest.left = pill.right, Edge::Right => rest.right = pill.left }
        let whole = r.left <= rest.left && r.right >= rest.right && r.top <= rest.top && r.bottom >= rest.bottom;
        if unsafe { IsZoomed(w) }.as_bool() || whole { g.maximized |= here } else { g.covered |= over(&r, &pill) }
    }
    g
}

/// Brings a window to the front, also when it is minimized.
pub fn bring(window: isize) {
    let w = HWND(window as *mut _);
    if !crate::pretended().is_empty() {
        let _ = std::fs::write(crate::store::State::folder().join("opened.txt"), format!("brought {window}"));
        return;
    }
    // Windows only lets a program change what is in front that was just used, and some apps hold on to it. A key counts as use.
    crate::hotkeys::nudge(None);
    raise(w);
    // Some answer that it worked and stay in front all the same. Then it is tried once more, unless another one was chosen meanwhile.
    static TURN: AtomicU32 = AtomicU32::new(0);
    let turn = TURN.fetch_add(1, Relaxed) + 1;
    crate::aside(move || {
        let w = HWND(window as *mut _);
        for late in [140, 260] {
            std::thread::sleep(std::time::Duration::from_millis(late));
            if TURN.load(Relaxed) != turn || !unsafe { IsWindow(w) }.as_bool() { return }
            let (f, small) = unsafe { (GetForegroundWindow(), IsIconic(w).as_bool()) };
            let there = !f.is_invalid() && unsafe { f == w || GetWindowThreadProcessId(f, None) == GetWindowThreadProcessId(w, None) };
            // One that waits for an answer to its question can have the keyboard and do nothing with it. The question gets it then.
            if there && !small && unsafe { f != w || IsWindowEnabled(w).as_bool() } { return }
            crate::hotkeys::nudge(None);
            unsafe {
                if small { let _ = ShowWindowAsync(w, SW_RESTORE); }
                let to = asked(w);
                if !small && SetForegroundWindow(to).as_bool() && GetForegroundWindow() == to { return }
                if !small { SwitchToThisWindow(to, true) }
            }
        }
    });
}

/// What can be used of an app: the question it asks, or the window itself while it asks nothing.
fn asked(w: HWND) -> HWND {
    unsafe {
        let good = |a: HWND| a != w && IsWindowVisible(a).as_bool() && IsWindowEnabled(a).as_bool();
        let last = GetLastActivePopup(w);
        if good(last) { return last }
        if IsWindowEnabled(w).as_bool() { return w }
        // Right after it was minimized Windows no longer knows which one was used last.
        pile().into_iter().map(|a| HWND(a as *mut _)).find(|a| good(*a) && GetAncestor(*a, GA_ROOTOWNER) == w).unwrap_or(w)
    }
}

fn raise(w: HWND) {
    unsafe {
        // Restores it and then gives it the keyboard, as Alt + Tab does. One that comes to the front while it is still minimized
        // has nothing that could take the keyboard, and stays without it.
        if IsIconic(w).as_bool() {
            // While an app asks something its window is switched off, and then it does not listen to the word to come back. Roblox
            // Studio stayed minimized that way. So it is opened from outside first, and the word only brings it to the front.
            if !IsWindowEnabled(w).as_bool() { let _ = ShowWindowAsync(w, SW_RESTORE); }
            return SwitchToThisWindow(w, true);
        }
        // While an app asks something, that question is what can be used and not the window behind it.
        let w = asked(w);
        // The other way also reaches windows that run as administrator.
        if !SetForegroundWindow(w).as_bool() { SwitchToThisWindow(w, true) }
    }
}

/// The window in front right now. What belongs to a window of an app counts as that one. A minimized one can have the keyboard, but
/// nobody sees it, so it is not in front.
pub fn in_front(known: isize) -> isize {
    if !crate::pretended().is_empty() { return known }
    unsafe {
        let f = GetForegroundWindow();
        if f.is_invalid() { return 0 }
        let root = GetAncestor(f, GA_ROOTOWNER);
        let root = if root.is_invalid() { f } else { root };
        if IsIconic(root).as_bool() { 0 } else { root.0 as isize }
    }
}

pub fn minimize(window: isize) { if crate::pretended().is_empty() { unsafe { let _ = ShowWindowAsync(HWND(window as *mut _), SW_MINIMIZE); } } }
pub fn close(window: isize) { if crate::pretended().is_empty() { unsafe { let _ = PostMessageW(HWND(window as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0)); } } }

/// The taskbar of Windows on the main screen.
fn tray() -> Option<HWND> { unsafe { FindWindowW(windows::core::w!("Shell_TrayWnd"), None).ok().filter(|w| !w.is_invalid()) } }

/// Those on the other screens.
fn trays() -> Vec<HWND> {
    let mut all = Vec::new();
    unsafe { while let Ok(w) = FindWindowExW(None, all.last().copied().unwrap_or_default(), windows::core::w!("Shell_SecondaryTrayWnd"), None) { if w.is_invalid() { break } all.push(w) } }
    all
}

pub fn is_tray(window: isize) -> bool { tray().into_iter().chain(trays()).any(|t| t.0 as isize == window) }

/// The screens that have a bar.
static COVERED: std::sync::Mutex<Vec<RECT>> = std::sync::Mutex::new(Vec::new());
pub fn cover(screens: Vec<RECT>) { *COVERED.lock().unwrap() = screens }

fn covered(w: HWND) -> bool { space(unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) }).is_some_and(|s| COVERED.lock().unwrap().contains(&s.0)) }

/// Hides or shows it, and those on other screens that have a bar. Its place stays free, so maximized windows end above it as before.
pub fn show_tray(on: bool) {
    if !crate::pretended().is_empty() { return }
    // Somebody asked to see it for a moment.
    if !on && crate::hidden::LENT.load(Relaxed) { return }
    crate::hidden::LENT.store(false, Relaxed);
    if let Some(t) = tray() { unsafe { let _ = ShowWindow(t, if on { SW_SHOWNA } else { SW_HIDE }); } }
    for t in trays() { unsafe { let _ = ShowWindow(t, if on || !covered(t) { SW_SHOWNA } else { SW_HIDE }); } }
    if on { free_strip(None); }
}

/// So much of an edge of the screen.
pub fn strip(screen: RECT, edge: Edge, high: i32) -> RECT {
    let mut r = screen;
    match edge { Edge::Bottom => r.top = screen.bottom - high, Edge::Top => r.bottom = screen.top + high, Edge::Left => r.right = screen.left + high, Edge::Right => r.left = screen.right - high }
    r
}

/// Asks Explorer to keep [high] pixels at an edge of a screen free, so maximized windows end beside the bar.
/// This lasts as long as the window and changes no setting.
pub fn reserve(window: isize, screen: RECT, edge: Edge, high: i32) {
    use windows::Win32::UI::Shell::*;
    if !crate::pretended().is_empty() { return }
    let mut about = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: HWND(window as *mut _), uCallbackMessage: crate::SPACE, uEdge: match edge { Edge::Bottom => ABE_BOTTOM, Edge::Top => ABE_TOP, Edge::Left => ABE_LEFT, Edge::Right => ABE_RIGHT }, rc: strip(screen, edge, high), ..Default::default() };
    unsafe {
        SHAppBarMessage(ABM_NEW, &mut about);
        // Explorer moves it above its own taskbar, which keeps its place while it is hidden. Only the rest is needed.
        SHAppBarMessage(ABM_QUERYPOS, &mut about);
        let (whole, r) = (strip(screen, edge, high), &mut about.rc);
        match edge { Edge::Bottom => r.top = whole.top.min(r.bottom), Edge::Top => r.bottom = whole.bottom.max(r.top), Edge::Left => r.right = whole.right.max(r.left), Edge::Right => r.left = whole.left.min(r.right) }
        SHAppBarMessage(ABM_SETPOS, &mut about);
    }
}

fn space(of: HMONITOR) -> Option<(RECT, RECT)> {
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(of, &mut about) }.as_bool().then_some((about.rcMonitor, about.rcWork))
}

fn state() -> u32 {
    use windows::Win32::UI::Shell::*;
    let mut about = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut about) as u32 }
}

fn hides_itself(on: bool) {
    use windows::Win32::UI::Shell::*;
    let now = state();
    let mut about = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: tray().unwrap_or_default(), lParam: LPARAM(if on { now | ABS_AUTOHIDE } else { now & !ABS_AUTOHIDE } as isize), ..Default::default() };
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut about); }
}

/// There while the taskbar of Windows only hides itself because Yugen said so. It is left behind when the PC loses its power.
fn mark() -> std::path::PathBuf { crate::store::State::folder().join("taskbar.txt") }

/// The guard cannot always read that file, so it is told as well.
fn tell_guard(on: bool) {
    use windows::Win32::System::Threading::*;
    let name = wide(&format!("Local\\YugenHides{}", std::process::id()));
    unsafe { if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, crate::gpu::pcw(&name)) { let _ = if on { SetEvent(e) } else { ResetEvent(e) }; let _ = CloseHandle(e); } }
}

/// The taskbar of Windows keeps its place while it is hidden, and Explorer takes it back at once when a program gives it away.
/// One that hides itself has no place. So this turns that setting on while the bar is at another edge, and off again after that.
/// Whoever had it on before keeps it. Says whether something changed.
pub fn free_strip(edge: Option<Edge>) -> bool {
    use windows::Win32::UI::Shell::*;
    if !crate::pretended().is_empty() { return false }
    let mut about = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    let theirs = if unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut about) } == 0 { None } else { Some(match about.uEdge { ABE_TOP => Edge::Top, ABE_LEFT => Edge::Left, ABE_RIGHT => Edge::Right, _ => Edge::Bottom }) };
    let (away, marked, on) = (edge.is_some() && theirs.is_some() && edge != theirs, mark().exists(), state() & ABS_AUTOHIDE != 0);
    if away {
        if on { if marked { tell_guard(true) } return false }
        // Without that note nobody would know later that it has to be undone.
        if crate::store::put(&mark(), b"Yugen lets the taskbar of Windows hide itself while its own bar is at another edge.").is_err() { return false }
        tell_guard(true);
        hides_itself(true);
        return true;
    }
    if !marked { return false }
    if on { hides_itself(false) }
    let _ = std::fs::remove_file(mark());
    tell_guard(false);
    on
}

pub fn release(window: isize) {
    use windows::Win32::UI::Shell::*;
    if !crate::pretended().is_empty() || window == 0 { return }
    let mut about = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: HWND(window as *mut _), ..Default::default() };
    unsafe { SHAppBarMessage(ABM_REMOVE, &mut about); }
}

fn sign(process: u32) -> Vec<u16> { wide(&format!("Local\\YugenGuard{process}")) }

/// Runs in a process of its own: waits until Yugen is gone, however that happened, and brings the taskbar back.
pub fn guard(process: u32, windows: Vec<isize>) {
    use windows::Win32::System::Threading::*;
    unsafe {
        let Ok(watched) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else { return show_tray(true) };
        // While this exists, Yugen knows that somebody watches.
        let name = sign(process);
        let _here = CreateEventW(None, true, true, crate::gpu::pcw(&name));
        // Whether the taskbar has to stop hiding itself then.
        let name = wide(&format!("Local\\YugenHides{process}"));
        let hides = CreateEventW(None, true, false, crate::gpu::pcw(&name));
        WaitForSingleObject(watched, INFINITE);
        show_tray(true);
        if hides.is_ok_and(|e| WaitForSingleObject(e, 0) == WAIT_OBJECT_0) { hides_itself(false) }
        // The windows are gone, but Explorer still knows their numbers.
        for w in windows { release(w) }
        // Explorer may be starting again at this very moment.
        std::thread::sleep(std::time::Duration::from_secs(2));
        show_tray(true);
    }
}

pub fn guarded() -> bool {
    use windows::Win32::System::Threading::*;
    let name = sign(std::process::id());
    unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, crate::gpu::pcw(&name)).map(|e| { let _ = CloseHandle(e); }).is_ok() }
}

/// Starts the guard and says whether it is there. Explorer starts it, so that nothing that ends Yugen ends both.
pub fn start_guard(windows: Vec<isize>) -> bool {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, DISPATCH_METHOD, DISPATCH_PROPERTYGET};
    use windows::Win32::UI::Shell::{IShellWindows, ShellWindows, SWC_DESKTOP, SWFO_NEEDDISPATCH};
    if guarded() { return true }
    let Ok(exe) = std::env::current_exe().map(|p| p.display().to_string()) else { return false };
    let id = std::process::id();
    let mine = windows.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(",");
    let through_explorer = || -> windows::core::Result<()> { unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let nothing = VARIANT::default();
        let mut window = 0;
        let desktop = all.FindWindowSW(&nothing, &nothing, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)?;
        let view = crate::index::object(&crate::index::invoke(&desktop.cast()?, "Document", DISPATCH_PROPERTYGET, vec![])?)?;
        let shell = crate::index::object(&crate::index::invoke(&view, "Application", DISPATCH_PROPERTYGET, vec![])?)?;
        crate::index::invoke(&shell, "ShellExecute", DISPATCH_METHOD, vec![VARIANT::from(exe.as_str()), VARIANT::from(format!("--guard {id} {mine}").as_str())])?;
        Ok(())
    } };
    let wait = || (0..30).any(|_| { std::thread::sleep(std::time::Duration::from_millis(100)); guarded() });
    if through_explorer().is_ok() && wait() { return true }
    std::process::Command::new(&exe).arg("--guard").arg(id.to_string()).arg(mine).spawn().is_ok() && wait()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the real screen, so only by hand: `WINDOWS=<one>,<other>` go to the front in turns, and the first one from minimized too.
    #[test]
    #[ignore]
    fn real_windows_come_to_the_front() {
        let Ok(all) = std::env::var("WINDOWS") else { return };
        let all: Vec<isize> = all.split(',').filter_map(|w| w.parse().ok()).collect();
        let small = |w: isize| unsafe { IsIconic(HWND(w as *mut _)).as_bool() };
        let mut bad = 0;
        for turn in 0..5 {
            for w in [all[0], all[1]] {
                let was = small(w);
                bring(w);
                let t = std::time::Instant::now();
                while t.elapsed().as_millis() < 900 && (in_front(0) != w || small(w)) { std::thread::sleep(std::time::Duration::from_millis(5)) }
                let took = t.elapsed().as_millis();
                std::thread::sleep(std::time::Duration::from_millis(500));
                let f = unsafe { GetForegroundWindow() };
                let good = in_front(0) == w && !small(w) && unsafe { IsWindowEnabled(f) }.as_bool();
                bad += !good as u32;
                println!("{turn} window {w} minimized before {was}: {} after {took} ms, front {:?}", if good { "there" } else { "NOT THERE" }, f.0);
            }
            if turn > 1 { minimize(all[0]); std::thread::sleep(std::time::Duration::from_millis(350)) }
        }
        assert_eq!(bad, 0);
    }


    /// Only reads: how the windows lie now.
    #[test]
    #[ignore]
    fn the_real_order_can_be_read() {
        let desk = unsafe { FindWindowExW(None, None, windows::core::w!("Progman"), None) }.unwrap();
        for (w, kin, top) in order(desk) { println!("{w} {kin:?} {top} {}", class(HWND(w as *mut _))) }
    }

    #[test]
    fn a_game_only_counts_while_it_is_used() {
        // In front, below a panel of Yugen (99), behind another window that is used, and while the desktop is.
        assert_eq!(used(&[1, 2], 1, false), Some(1));
        assert_eq!(used(&[1, 2], 99, false), Some(1));
        assert_eq!(used(&[1, 2], 2, false), Some(2));
        assert_eq!(used(&[1, 2], 9, true), None);
        assert_eq!(used(&[], 99, false), None);
    }

    #[test]
    fn windows_find_their_app() {
        let app = |n: &str, p: &str, e: &str| App { name: n.into(), path: p.into(), exe: e.into() };
        let apps = [app("Brave", "shell:AppsFolder\\Brave", "C:\\b\\brave.exe"), app("Paint", "shell:AppsFolder\\{1}\\mspaint.exe", "C:\\w\\mspaint.exe")];
        let find = |id: &str, exe: &str| owner(&Badge { id: id.into(), exe: exe.into() }, "x", &apps);
        assert_eq!(find("brave", "C:\\other.exe").name, "Brave");
        assert_eq!(find("", "c:\\W\\MSPAINT.exe").name, "Paint");
        assert_eq!(find("com.brave", "C:\\app-1.0\\Brave.exe").name, "Brave");
        assert_eq!(find("", "C:\\a\\tool.exe"), app("Tool", "C:\\a\\tool.exe", "C:\\a\\tool.exe"));
    }
}

/// The language that the window in front is typed in, such as EN.
pub fn language(window: isize) -> String {
    use windows::Win32::Globalization::{GetLocaleInfoW, LOCALE_SISO639LANGNAME};
    unsafe {
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(HWND(window as *mut _), None));
        let mut text = [0u16; 16];
        let n = GetLocaleInfoW(layout.0 as usize as u32 & 0xFFFF, LOCALE_SISO639LANGNAME, Some(&mut text));
        String::from_utf16_lossy(&text[..(n as usize).saturating_sub(1)]).to_uppercase()
    }
}

/// The window in front is typed in with the next keyboard.
pub fn next_language(window: isize) {
    if !crate::pretended().is_empty() { return }
    // 2 is the next one.
    unsafe { let _ = PostMessageW(HWND(window as *mut _), WM_INPUTLANGCHANGEREQUEST, WPARAM(2), LPARAM(0)); }
}
