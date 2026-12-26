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
    /// Another window lies where the pill is.
    pub covered: bool,
    /// A game runs somewhere, also in a window or minimized.
    pub game: bool,
}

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

fn shown(window: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(window).as_bool() { return false }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        cloaked == 0
    }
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
fn belongs(window: HWND) -> bool {
    unsafe {
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
        if !shown(window) || GetWindowTextLengthW(window) == 0 { return false }
        if style.contains(WS_EX_APPWINDOW) { return true }
        !style.contains(WS_EX_TOOLWINDOW) && !style.contains(WS_EX_NOACTIVATE) && GetWindow(window, GW_OWNER).map_or(true, |o| o.is_invalid())
    }
}

fn badge(window: HWND) -> Badge {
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
    let mut g = Ground { game: games.any(all.iter().map(|w| HWND(*w as *mut _)).filter(|w| belongs(*w))), ..Default::default() };
    let front = unsafe { GetForegroundWindow() };
    let me = std::process::id();
    let over = |a: &RECT, b: &RECT| a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
    for w in all {
        let w = HWND(w as *mut _);
        let mut process = 0;
        let mut r = RECT::default();
        unsafe {
            if IsIconic(w).as_bool() || !shown(w) || GetWindowRect(w, &mut r).is_err() { continue }
            GetWindowThreadProcessId(w, Some(&mut process));
        }
        if process == me || !over(&r, &screen) { continue }
        let desktop = matches!(class(w).as_str(), "WorkerW" | "Progman" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd");
        // Something that covers the whole screen is a film or a game, unless it is Start, Alt + Tab or the overview of all windows.
        let passing = matches!(class(w).as_str(), "Windows.UI.Core.CoreWindow" | "MultitaskingViewFrame" | "ForegroundStaging" | "XamlExplorerHostIslandWindow");
        if !passing && (w == front || !crate::pretended().is_empty()) && !desktop && r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom { g.fullscreen = true }
        if desktop || !belongs(w) { continue }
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
    let first = raise(w);
    // Some answer that it worked and stay in front all the same. Then it is tried once more, unless another one was chosen meanwhile.
    static TURN: AtomicU32 = AtomicU32::new(0);
    let turn = TURN.fetch_add(1, Relaxed) + 1;
    let window = first.0 as isize;
    crate::aside(move || {
        std::thread::sleep(std::time::Duration::from_millis(140));
        let w = HWND(window as *mut _);
        let there = unsafe { let f = GetForegroundWindow(); !f.is_invalid() && (f == w || GetWindowThreadProcessId(f, None) == GetWindowThreadProcessId(w, None)) };
        if there || TURN.load(Relaxed) != turn || !unsafe { IsWindow(w) }.as_bool() { return }
        crate::hotkeys::nudge(None);
        unsafe { SwitchToThisWindow(w, true) }
    });
}

/// Says which window that was in the end.
fn raise(w: HWND) -> HWND {
    unsafe {
        // Restores it and then gives it the keyboard, as Alt + Tab does. One that comes to the front while it is still minimized
        // has nothing that could take the keyboard, and stays without it.
        if IsIconic(w).as_bool() { SwitchToThisWindow(w, true); return w }
        // While an app asks something, that question is what can be used and not the window behind it.
        let asks = GetLastActivePopup(w);
        let w = if asks != w && IsWindowVisible(asks).as_bool() && IsWindowEnabled(asks).as_bool() { asks } else { w };
        // The other way also reaches windows that run as administrator.
        if !SetForegroundWindow(w).as_bool() { SwitchToThisWindow(w, true) }
        w
    }
}

/// The window in front right now. What belongs to a window of an app counts as that one.
pub fn in_front(known: isize) -> isize {
    if !crate::pretended().is_empty() { return known }
    unsafe {
        let f = GetForegroundWindow();
        if f.is_invalid() { return 0 }
        let root = GetAncestor(f, GA_ROOTOWNER);
        if root.is_invalid() { f.0 as isize } else { root.0 as isize }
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
    if let Some(t) = tray() { unsafe { let _ = ShowWindow(t, if on { SW_SHOWNA } else { SW_HIDE }); } }
    for t in trays() { unsafe { let _ = ShowWindow(t, if on || !covered(t) { SW_SHOWNA } else { SW_HIDE }); } }
    if on { unmend() }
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

/// The taskbar of Windows keeps its place while it is hidden. With the bar at another edge that would be an empty strip, so
/// this is what the space for windows should be instead, if it is not that already. [tray] is that taskbar.
fn mended(screen: RECT, work: RECT, tray: RECT, edge: Edge, high: i32) -> Option<RECT> {
    let (at, wide) = (RECT { left: tray.left.max(screen.left), top: tray.top.max(screen.top), right: tray.right.min(screen.right), bottom: tray.bottom.min(screen.bottom) }, tray.right - tray.left > tray.bottom - tray.top);
    if at.right <= at.left || at.bottom <= at.top { return None }
    let theirs = match (wide, at.top <= screen.top, at.left <= screen.left) { (true, true, _) => Edge::Top, (true, ..) => Edge::Bottom, (_, _, true) => Edge::Left, _ => Edge::Right };
    if theirs == edge { return None }
    let mut to = work;
    // Only when nothing else lies there than that taskbar.
    match theirs {
        Edge::Bottom if work.bottom == at.top => to.bottom = screen.bottom,
        Edge::Top if work.top == at.bottom => to.top = screen.top,
        Edge::Left if work.left == at.right => to.left = screen.left,
        Edge::Right if work.right == at.left => to.right = screen.right,
        _ => return None,
    }
    // Explorer may not have made room for the bar yet.
    let mine = strip(screen, edge, high);
    let ready = match edge { Edge::Bottom => work.bottom <= mine.top, Edge::Top => work.top >= mine.bottom, Edge::Left => work.left >= mine.right, Edge::Right => work.right <= mine.left };
    ready.then_some(to)
}

fn space(of: HMONITOR) -> Option<(RECT, RECT)> {
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(of, &mut about) }.as_bool().then_some((about.rcMonitor, about.rcWork))
}

/// Gives the strip of the hidden taskbar to the windows. Says whether something had to be done. No setting is changed.
pub fn mend(screen: RECT, edge: Edge, high: i32) -> bool {
    if !crate::pretended().is_empty() { return false }
    let mut done = false;
    for t in tray().into_iter().chain(trays()) {
        let mut at = RECT::default();
        let Some((area, work)) = space(unsafe { MonitorFromWindow(t, MONITOR_DEFAULTTONEAREST) }) else { continue };
        if area != screen || unsafe { GetWindowRect(t, &mut at) }.is_err() { continue }
        if let Some(mut to) = mended(screen, work, at, edge, high) {
            done |= unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, Some(&mut to as *mut _ as *mut _), SPIF_SENDCHANGE) }.is_ok();
        }
    }
    done
}

/// Once the taskbar is back, windows end beside it again.
pub fn unmend() {
    use windows::Win32::UI::Shell::*;
    if !crate::pretended().is_empty() { return }
    let mut about = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    // One that hides itself never had a place.
    if unsafe { SHAppBarMessage(ABM_GETSTATE, &mut about) } as u32 & ABS_AUTOHIDE != 0 { return }
    for t in tray().into_iter().chain(trays()) {
        let mut at = RECT::default();
        let Some((area, work)) = space(unsafe { MonitorFromWindow(t, MONITOR_DEFAULTTONEAREST) }) else { continue };
        if unsafe { GetWindowRect(t, &mut at) }.is_err() { continue }
        let wide = at.right - at.left > at.bottom - at.top;
        let mut to = work;
        if wide { if at.top <= area.top { to.top = to.top.max(at.bottom) } else { to.bottom = to.bottom.min(at.top) } } else if at.left <= area.left { to.left = to.left.max(at.right) } else { to.right = to.right.min(at.left) }
        if to != work { unsafe { let _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some(&mut to as *mut _ as *mut _), SPIF_SENDCHANGE); } }
    }
}

pub fn release(window: isize) {
    use windows::Win32::UI::Shell::*;
    if !crate::pretended().is_empty() || window == 0 { return }
    let mut about = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: HWND(window as *mut _), ..Default::default() };
    unsafe { SHAppBarMessage(ABM_REMOVE, &mut about); }
}

/// The list of hidden icons belongs to Explorer. Yugen only shows, moves and hides it.
pub fn hidden() -> Option<HWND> { unsafe { FindWindowW(windows::core::w!("NotifyIconOverflowWindow"), None).ok().filter(|w| !w.is_invalid()) } }

/// How large the list is, or how large it is going to be: Explorer gives it a size only when it is opened for the first time.
pub fn hidden_size() -> Option<(i32, i32)> {
    if !crate::pretended().is_empty() { return Some((92, 84)) }
    hidden_laid().or_else(|| { let (n, w, h) = hidden_icons()?; (n > 0).then(|| hidden_room(n, w, h)) })
}

/// The size Explorer gave it.
pub fn hidden_laid() -> Option<(i32, i32)> {
    if !crate::pretended().is_empty() { return Some((92, 84)) }
    let mut r = RECT::default();
    unsafe { GetWindowRect(hidden()?, &mut r).ok()? }
    Some((r.right - r.left, r.bottom - r.top)).filter(|s| s.0 > 20 && s.1 > 20)
}

/// As square as possible, like Explorer does it.
fn hidden_room(n: i32, w: i32, h: i32) -> (i32, i32) {
    let across = (1..).find(|c| c * c >= n).unwrap_or(1);
    (across * w + 12, (n + across - 1) / across * h + 4)
}

fn ask(window: HWND, what: u32) -> Option<isize> {
    let mut found = 0usize;
    unsafe { (SendMessageTimeoutW(window, what, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 200, Some(&mut found)).0 != 0).then_some(found as isize) }
}

fn hidden_bar() -> Option<HWND> { unsafe { FindWindowExW(hidden()?, None, windows::core::w!("ToolbarWindow32"), None).ok().filter(|w| !w.is_invalid()) } }

/// How many icons are hidden, and how large each is.
fn hidden_icons() -> Option<(i32, i32, i32)> {
    const TB_BUTTONCOUNT: u32 = WM_USER + 24;
    const TB_GETBUTTONSIZE: u32 = WM_USER + 58;
    let bar = hidden_bar()?;
    let size = ask(bar, TB_GETBUTTONSIZE).unwrap_or(0);
    let or = |n: isize| if n > 10 { n as i32 } else { 40 };
    Some((ask(bar, TB_BUTTONCOUNT)? as i32, or(size & 0xFFFF), or(size >> 16 & 0xFFFF)))
}

/// Has Explorer open its list for the first time, by a press on the arrow of its taskbar. [last] gives it a size from here instead.
pub fn lay_hidden(last: bool) {
    if !crate::pretended().is_empty() { return }
    unsafe {
        if last {
            let (Some(list), Some(bar), Some((w, h))) = (hidden(), hidden_bar(), hidden_size()) else { return };
            let _ = SetWindowPos(list, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            let _ = SetWindowPos(bar, None, 6, 2, w - 12, h - 4, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            return;
        }
        let Some(t) = tray() else { return };
        let inside = |of: HWND, class| FindWindowExW(of, None, class, None).ok().filter(|w| !w.is_invalid());
        let arrow = inside(t, windows::core::w!("TrayNotifyWnd")).and_then(|n| inside(n, windows::core::w!("Button")));
        const BM_CLICK: u32 = 0xF5;
        if let Some(a) = arrow { let _ = PostMessageW(a, BM_CLICK, WPARAM(0), LPARAM(0)); }
    }
}

pub fn show_hidden(at: Option<(i32, i32)>) {
    if !crate::pretended().is_empty() { return }
    let Some(w) = hidden() else { return };
    unsafe {
        match at {
            Some((x, y)) => {
                let _ = SetWindowPos(w, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
                let _ = SetForegroundWindow(w);
            }
            None => { let _ = ShowWindow(w, SW_HIDE); }
        }
    }
}

pub fn hidden_shown() -> bool { !crate::pretended().is_empty() || hidden().is_some_and(|w| unsafe { IsWindowVisible(w) }.as_bool()) }

fn sign(process: u32) -> Vec<u16> { wide(&format!("Local\\YugenGuard{process}")) }

/// Runs in a process of its own: waits until Yugen is gone, however that happened, and brings the taskbar back.
pub fn guard(process: u32, windows: Vec<isize>) {
    use windows::Win32::System::Threading::*;
    unsafe {
        let Ok(watched) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else { return show_tray(true) };
        // While this exists, Yugen knows that somebody watches.
        let name = sign(process);
        let _here = CreateEventW(None, true, true, crate::gpu::pcw(&name));
        WaitForSingleObject(watched, INFINITE);
        show_tray(true);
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

    /// Only reads: how the windows lie now, and what Explorer says about its hidden icons.
    #[test]
    #[ignore]
    fn the_real_order_can_be_read() {
        let desk = unsafe { FindWindowExW(None, None, windows::core::w!("Progman"), None) }.unwrap();
        for (w, kin, top) in order(desk) { println!("{w} {kin:?} {top} {}", class(HWND(w as *mut _))) }
        println!("hidden icons {:?}, laid {:?}, size {:?}", hidden_icons(), hidden_laid(), hidden_size());
    }

    #[test]
    fn the_strip_of_the_hidden_taskbar_is_used() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let (screen, tray) = (r(0, 0, 1920, 1080), r(0, 1040, 1920, 1080));
        // The bar at the left, room was made for it already.
        assert_eq!(mended(screen, r(72, 0, 1920, 1040), tray, Edge::Left, 72), Some(r(72, 0, 1920, 1080)));
        // Not yet, done already, at the same edge, or something else lies there too.
        assert_eq!(mended(screen, r(0, 0, 1920, 1040), tray, Edge::Left, 72), None);
        assert_eq!(mended(screen, r(72, 0, 1920, 1080), tray, Edge::Left, 72), None);
        assert_eq!(mended(screen, r(0, 0, 1920, 1016), tray, Edge::Bottom, 64), None);
        assert_eq!(mended(screen, r(0, 72, 1920, 1000), tray, Edge::Top, 72), None);
        assert_eq!(mended(screen, r(62, 72, 1920, 1080), r(0, 0, 62, 1080), Edge::Top, 72), Some(r(0, 72, 1920, 1080)));
        // On the screen beside it.
        assert_eq!(mended(r(1920, 0, 3840, 1080), r(1992, 0, 3840, 1080), tray, Edge::Left, 72), None);
    }

    #[test]
    fn the_list_of_hidden_icons_is_almost_square() {
        assert_eq!(hidden_room(4, 40, 40), (92, 84));
        assert_eq!(hidden_room(7, 40, 40), (132, 124));
        assert_eq!(hidden_room(1, 40, 40), (52, 44));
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
