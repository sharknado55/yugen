//! The icons near the clock that Windows hides behind an arrow. They belong to Explorer: Yugen only shows, moves and hides
//! Explorer's own list, or presses the icons for whoever clicks on their names.
//!
//! - Windows 10 and the first Windows 11 keep them in a toolbar in a window of its own, `NotifyIconOverflowWindow`.
//! - An icon that Windows never saw before first lies in another toolbar of the taskbar for about 45 seconds.
//! - With "Always show all icons" that toolbar is empty, and they lie in the one of the taskbar, which Yugen hides.
//! - Windows 11 since 22H2 draws them in `TopLevelWindowForOverflowXamlIsland`. Nothing can be read there before it is open, so
//!   Explorer is asked to open it, by a press on the arrow of its taskbar.

use crate::Mail;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use windows::core::{w, Interface, PCWSTR, VARIANT};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// An icon in the toolbar of the taskbar: what it says about itself, and where it can be pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon { pub name: String, bar: isize, at: (i32, i32) }

/// What came of looking for them, when there is no list of Explorer that could be shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// These lie in the taskbar.
    Icons(Vec<Icon>),
    /// Windows says that there are none.
    Nothing,
    /// They could not be read, which does not mean that there are none.
    Unread,
}

/// How large the list of the newer Windows was the last time, in pixels.
static NEW: (AtomicI32, AtomicI32) = (AtomicI32::new(0), AtomicI32::new(0));
/// Whether the taskbar of Windows is there for a moment because somebody asked for it.
pub static LENT: AtomicBool = AtomicBool::new(false);

/// What a pretended screen should show, from `SERENITY_TRAY`: `icons`, `nothing`, `unread`, or `fresh` for the list with new ones below.
fn pretend() -> Option<Found> {
    Some(match std::env::var("SERENITY_TRAY").ok()?.as_str() {
        "fresh" => return None,
        "icons" => Found::Icons(["Discord", "Steam", "Bluetooth devices", "OneDrive: up to date"].map(|n| Icon { name: n.into(), bar: 0, at: (0, 0) }).into()),
        "nothing" => Found::Nothing,
        _ => Found::Unread,
    })
}

fn note(what: &str) { let _ = std::fs::write(crate::store::State::folder().join("opened.txt"), what); }

fn named(class: PCWSTR) -> Option<HWND> { unsafe { FindWindowW(class, None).ok().filter(|w| !w.is_invalid()) } }
fn inside(of: HWND, class: PCWSTR) -> Option<HWND> { unsafe { FindWindowExW(of, None, class, None).ok().filter(|w| !w.is_invalid()) } }
fn old() -> Option<HWND> { named(w!("NotifyIconOverflowWindow")) }
fn new() -> Option<HWND> { named(w!("TopLevelWindowForOverflowXamlIsland")) }

/// The windows of both kinds of list.
pub fn lists() -> impl Iterator<Item = HWND> { old().into_iter().chain(new()) }

/// Whether a window can really be seen. The newer ones are also hidden by covering them up.
fn seen(w: HWND) -> bool {
    let mut covered = 0u32;
    unsafe { let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut covered as *mut _ as *mut _, 4); IsWindowVisible(w).as_bool() && covered == 0 }
}

fn size_of(w: HWND) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(w, &mut r).ok()? }
    Some((r.right - r.left, r.bottom - r.top)).filter(|s| s.0 > 20 && s.1 > 20)
}

/// How large the list is, or how large it is going to be: Explorer gives it a size only when it is opened for the first time.
/// Nothing when there is no list with something in it.
pub fn size() -> Option<(i32, i32)> {
    if !crate::pretended().is_empty() { return pretend().is_none().then_some((92, 84)) }
    match icons() {
        Some((n, w, h)) if n > 0 => Some(old().and_then(size_of).map_or_else(|| room(n, w, h), |now| fit(now, n, w, h))),
        _ => { let w = new()?; let now = if seen(w) { size_of(w) } else { None }; now.or(Some((NEW.0.load(Relaxed), NEW.1.load(Relaxed))).filter(|s| s.0 > 0)) }
    }
}

/// Whether Explorer has laid out its list, so that it can be shown.
pub fn laid() -> bool {
    if !crate::pretended().is_empty() { return pretend().is_none() }
    if icons().is_some_and(|i| i.0 > 0) { return old().and_then(size_of).is_some() }
    let Some((w, h)) = new().filter(|w| seen(*w)).and_then(size_of) else { return false };
    NEW.0.store(w, Relaxed);
    NEW.1.store(h, Relaxed);
    true
}

/// As square as possible, like Explorer does it.
fn room(n: i32, w: i32, h: i32) -> (i32, i32) {
    let across = (1..).find(|c| c * c >= n).unwrap_or(1);
    (across * w + 12, (n + across - 1) / across * h + 4)
}

/// The size its list should have for so many icons. Explorer only thinks about that when it opens the list itself, so icons that came
/// since then would lie below its end.
fn fit(now: (i32, i32), n: i32, w: i32, h: i32) -> (i32, i32) {
    let (across, down) = ((now.0 / w).max(1), (now.1 / h).max(1));
    if across * down >= n && across * (down - 1) < n { return now }
    let across = (1..).find(|c| c * c >= n).unwrap_or(1);
    (across * w + now.0 % w, (n + across - 1) / across * h + now.1 % h)
}

/// Gives the list and the toolbar in it that size.
fn grow(list: HWND, bar: HWND, (n, w, h): (i32, i32, i32)) {
    let (Some(now), Some(inner)) = (size_of(list), size_of(bar)) else { return };
    let to = fit(now, n, w, h);
    if to == now { return }
    const TB_AUTOSIZE: u32 = WM_USER + 33;
    unsafe {
        let _ = SetWindowPos(list, None, 0, 0, to.0, to.1, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = SetWindowPos(bar, None, 0, 0, inner.0 + to.0 - now.0, inner.1 + to.1 - now.1, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    // The icons are put into rows again.
    ask(bar, TB_AUTOSIZE);
}

fn ask(window: HWND, what: u32) -> Option<isize> {
    let mut found = 0usize;
    unsafe { (SendMessageTimeoutW(window, what, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 200, Some(&mut found)).0 != 0).then_some(found as isize) }
}

fn bar() -> Option<HWND> { inside(old()?, w!("ToolbarWindow32")) }

const TB_BUTTONCOUNT: u32 = WM_USER + 24;

/// How many icons are in the list of Windows 10, and how large each is.
fn icons() -> Option<(i32, i32, i32)> {
    const TB_GETBUTTONSIZE: u32 = WM_USER + 58;
    let bar = bar()?;
    let size = ask(bar, TB_GETBUTTONSIZE).unwrap_or(0);
    let or = |n: isize| if n > 10 { n as i32 } else { 40 };
    Some((ask(bar, TB_BUTTONCOUNT)? as i32, or(size & 0xFFFF), or(size >> 16 & 0xFFFF)))
}

fn tray() -> Option<HWND> { named(w!("Shell_TrayWnd")) }

/// Has Explorer open its list for the first time, by a press on the arrow of its taskbar. [last] gives it a size from here instead.
pub fn lay(last: bool) {
    if !crate::pretended().is_empty() || !icons().is_some_and(|i| i.0 > 0) { return }
    unsafe {
        if last {
            let (Some(list), Some(bar), Some((w, h))) = (old(), bar(), size()) else { return };
            let _ = SetWindowPos(list, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            let _ = SetWindowPos(bar, None, 6, 2, w - 12, h - 4, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            return;
        }
        let arrow = tray().and_then(|t| inside(t, w!("TrayNotifyWnd"))).and_then(|n| inside(n, w!("Button")));
        const BM_CLICK: u32 = 0xF5;
        if let Some(a) = arrow { let _ = PostMessageW(a, BM_CLICK, WPARAM(0), LPARAM(0)); }
    }
}

/// Looks for what can be shown, away from the thread that draws, because Explorer may take its time. The answer comes as mail,
/// unless there is a list, which is seen by itself.
pub fn look() {
    if !crate::pretended().is_empty() { if let Some(found) = pretend() { crate::send(Mail::Tray(found)) } return }
    if icons().is_some_and(|i| i.0 > 0) { return }
    crate::aside(|| {
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        // Right after a start Explorer still fills its lists.
        for _ in 0..4 {
            if icons().is_some_and(|i| i.0 > 0) { return }
            let there = in_taskbar();
            if !there.is_empty() { return crate::send(Mail::Tray(Found::Icons(there))) }
            if islands().is_empty() && bar().is_some() { wait(250) } else { break }
        }
        if islands().is_empty() { return crate::send(Mail::Tray(if bar().is_some() { Found::Nothing } else { Found::Unread })) }
        // First with the taskbar hidden as it is. It may be that Explorer only opens its list from one that can be seen.
        for shown in [false, true] {
            if new().is_some_and(seen) { return }
            if shown { lend(true) }
            let pressed = arrow();
            for _ in 0..if pressed { 20 } else { 0 } {
                if new().is_some_and(|w| seen(w) && size_of(w).is_some()) { if shown { lend(false) } return }
                wait(40);
            }
            if shown { lend(false) }
        }
        crate::send(Mail::Tray(Found::Unread));
    });
}

/// The windows inside the taskbar that hold what is drawn the new way.
fn islands() -> Vec<HWND> {
    unsafe extern "system" fn each(w: HWND, all: LPARAM) -> BOOL {
        if crate::tasks::class(w).starts_with("Windows.UI.") { (*(all.0 as *mut Vec<HWND>)).push(w) }
        true.into()
    }
    let mut all = Vec::new();
    if let Some(t) = tray() { unsafe { let _ = EnumChildWindows(t, Some(each), LPARAM(&mut all as *mut _ as isize)); } }
    all
}

/// How sure it is that a button of the new taskbar is the arrow, by its class, its name for programs and its name for people.
fn arrowlike(class: &str, id: &str, name: &str) -> u8 {
    let name = name.to_lowercase();
    if class == "SystemTray.ChevronIconView" { return 4 }
    if matches!(id, "Chevron" | "OverflowButton") { return 3 }
    if !class.starts_with("SystemTray.") || id == "NotifyItemIcon" { return 0 }
    const WORDS: [&str; 17] = ["hidden icon", "overflow", "ausgeblendete", "icônes cachées", "icônes masquées", "iconos ocultos", "ícones ocultos", "icone nascoste", "verborgen pictogram", "ukryte ikony", "скрытые значки", "приховані", "gizli simge", "隐藏", "隱藏", "隠れている", "숨겨진"];
    if WORDS.iter().any(|w| name.contains(w)) { 2 } else { 0 }
}

/// Presses the arrow of the new taskbar.
fn arrow() -> bool {
    unsafe {
        let Ok(eyes) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return false };
        let Ok(all) = eyes.CreateTrueCondition() else { return false };
        let mut best: Option<(u8, i32, IUIAutomationElement)> = None;
        // The first icon with a name for people that no word above knows is still left of all others.
        let mut first: Option<(i32, IUIAutomationElement)> = None;
        let mut icons = i32::MAX;
        for island in islands() {
            let Ok(found) = eyes.ElementFromHandle(island).and_then(|e| e.FindAll(TreeScope_Descendants, &all)) else { continue };
            for i in 0..found.Length().unwrap_or(0) {
                let Ok(e) = found.GetElement(i) else { continue };
                let text = |t: windows::core::Result<windows::core::BSTR>| t.map(|t| t.to_string()).unwrap_or_default();
                let (class, id, name) = (text(e.CurrentClassName()), text(e.CurrentAutomationId()), text(e.CurrentName()));
                let left = e.CurrentBoundingRectangle().map_or(0, |r| r.left);
                if id == "NotifyItemIcon" { icons = icons.min(left) }
                let sure = arrowlike(&class, &id, &name);
                if sure > best.as_ref().map_or(0, |b| b.0) { best = Some((sure, left, e)) }
                else if class.starts_with("SystemTray.") && id == "SystemTrayIcon" && first.as_ref().map_or(true, |f| left < f.0) { first = Some((left, e)) }
            }
        }
        let Some(e) = best.map(|b| b.2).or(first.filter(|f| f.0 < icons && icons < i32::MAX).map(|f| f.1)) else { return false };
        if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) { if p.Invoke().is_ok() { return true } }
        if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) { if p.Toggle().is_ok() { return true } }
        if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) { if p.Expand().is_ok() { return true } }
        e.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId).is_ok_and(|p| p.DoDefaultAction().is_ok())
    }
}

/// The icons that lie in the taskbar itself.
fn in_taskbar() -> Vec<Icon> {
    let Some(notes) = tray().and_then(|t| inside(t, w!("TrayNotifyWnd"))) else { return Vec::new() };
    let mut all = inside(notes, w!("SysPager")).and_then(|p| inside(p, w!("ToolbarWindow32"))).map(read).unwrap_or_default();
    all.extend(waiting().map(read).unwrap_or_default());
    all
}

/// Where new icons lie until Windows puts them into its list.
fn waiting() -> Option<HWND> { tray().and_then(|t| inside(t, w!("TrayNotifyWnd"))).and_then(|n| inside(n, w!("ToolbarWindow32"))) }

/// Whether there are such.
pub fn waits() -> bool {
    if !crate::pretended().is_empty() { return std::env::var("SERENITY_TRAY").is_ok_and(|t| t == "fresh") }
    waiting().and_then(|w| ask(w, TB_BUTTONCOUNT)).is_some_and(|n| n > 0)
}

/// Finds out what they are. The answer comes as mail, also when there are none.
pub fn fresh() {
    if !crate::pretended().is_empty() { return crate::send(Mail::Fresh(if waits() { ["Antigravity", "A program with a rather long name, and more"].map(|n| Icon { name: n.into(), bar: 0, at: (0, 0) }).into() } else { Vec::new() })) }
    crate::aside(|| crate::send(Mail::Fresh(waiting().map(read).unwrap_or_default())));
}

/// What stands on the buttons of a toolbar of another program, the way screen readers get to know it.
fn read(bar: HWND) -> Vec<Icon> {
    if ask(bar, TB_BUTTONCOUNT).unwrap_or(0) < 1 { return Vec::new() }
    unsafe {
        let mut raw = std::ptr::null_mut();
        if AccessibleObjectFromWindow(bar, OBJID_CLIENT.0 as u32, &IAccessible::IID, &mut raw).is_err() || raw.is_null() { return Vec::new() }
        let it = IAccessible::from_raw(raw);
        (1..=it.accChildCount().unwrap_or(0).min(100)).filter_map(|n| {
            let n = VARIANT::from(n);
            let name = it.get_accName(&n).ok()?.to_string();
            let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
            it.accLocation(&mut x, &mut y, &mut w, &mut h, &n).ok()?;
            let mut at = POINT { x: x + w / 2, y: y + h / 2 };
            let _ = ScreenToClient(bar, &mut at);
            // Some say more than one line about themselves.
            let name = name.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", ");
            (w > 2 && h > 2 && !name.is_empty()).then_some(Icon { name, bar: bar.0 as isize, at: (at.x, at.y) })
        }).collect()
    }
}

/// Clicks on an icon of the taskbar, with the right button for its menu.
pub fn press(icon: &Icon, right: bool) {
    if !crate::pretended().is_empty() { return note(&format!("tray {} {right}", icon.name)) }
    let (bar, at) = (HWND(icon.bar as *mut _), LPARAM((icon.at.1 as isize & 0xFFFF) << 16 | icon.at.0 as isize & 0xFFFF));
    unsafe {
        // Its program may come to the front with a menu or a window.
        let _ = AllowSetForegroundWindow(u32::MAX);
        let _ = PostMessageW(bar, WM_MOUSEMOVE, WPARAM(0), at);
        let (down, up, held) = if right { (WM_RBUTTONDOWN, WM_RBUTTONUP, 2) } else { (WM_LBUTTONDOWN, WM_LBUTTONUP, 1) };
        let _ = PostMessageW(bar, down, WPARAM(held), at);
        let _ = PostMessageW(bar, up, WPARAM(0), at);
    }
}

/// The taskbar of Windows itself for a moment, or away again.
pub fn lend(on: bool) {
    if !crate::pretended().is_empty() { if on { note("taskbar") } return }
    let Some(t) = tray() else { return };
    unsafe {
        if on {
            LENT.store(true, Relaxed);
            let _ = ShowWindow(t, SW_SHOWNA);
            // Above the bar of Yugen, which is always on top as well.
            for over in [HWND_NOTOPMOST, HWND_TOPMOST] { let _ = SetWindowPos(t, over, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
        } else if LENT.swap(false, Relaxed) { let _ = ShowWindow(t, SW_HIDE); }
    }
}

/// Whether the pointer is on the taskbar of Windows, or on the list that belongs to it.
pub fn on_lent() -> bool {
    let mut at = POINT::default();
    unsafe { let _ = GetCursorPos(&mut at); }
    [tray(), old(), new()].into_iter().flatten().filter(|w| seen(*w)).any(|w| { let mut r = RECT::default(); unsafe { GetWindowRect(w, &mut r) }.is_ok() && at.x >= r.left && at.x < r.right && at.y >= r.top && at.y < r.bottom })
}

/// Lays Explorer's list at a place of the screen, or puts it away.
pub fn show(at: Option<(i32, i32)>) {
    if !crate::pretended().is_empty() { return }
    let first = icons().is_some_and(|i| i.0 > 0);
    unsafe {
        match at {
            Some((x, y)) => {
                let Some(w) = (if first { old() } else { new() }) else { return };
                if let (true, Some(bar), Some(icons)) = (first, bar(), icons()) { grow(w, bar, icons) }
                let _ = SetWindowPos(w, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
                let _ = SetForegroundWindow(w);
            }
            None => {
                if let Some(w) = old() { let _ = ShowWindow(w, SW_HIDE); }
                // The newer one goes when it is no longer in use. Hidden from outside, its arrow would believe it is still open.
                let Some(w) = new().filter(|w| seen(*w)) else { return };
                let _ = PostMessageW(w, WM_ACTIVATE, WPARAM(WA_INACTIVE as usize), LPARAM(0));
                let w = w.0 as isize;
                crate::aside(move || {
                    let there = || { std::thread::sleep(std::time::Duration::from_millis(250)); seen(HWND(w as *mut _)) };
                    if there() { arrow(); if there() { let _ = ShowWindowAsync(HWND(w as *mut _), SW_HIDE); } }
                });
            }
        }
    }
}

pub fn shown() -> bool { !crate::pretended().is_empty() || old().is_some_and(|w| unsafe { IsWindowVisible(w) }.as_bool()) || new().is_some_and(seen) }

#[cfg(test)]
mod tests {
    use super::*;

    /// Only reads: what Explorer says about its icons.
    #[test]
    #[ignore]
    fn the_real_icons_can_be_read() {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        println!("list {:?}, laid {:?}, size {:?}, islands {}", icons(), laid(), size(), islands().len());
        println!("in the taskbar: {:?}", in_taskbar());
        println!("new ones: {:?}", waiting().map(read));
        println!("in the list: {:?}", bar().map(read));
    }

    #[test]
    fn the_list_is_almost_square() {
        assert_eq!((room(4, 40, 40), room(7, 40, 40), room(1, 40, 40)), ((92, 84), (132, 124), (52, 44)));
    }

    #[test]
    fn the_arrow_is_told_from_other_icons() {
        assert_eq!(arrowlike("SystemTray.ChevronIconView", "", ""), 4);
        assert_eq!(arrowlike("SystemTray.NormalButton", "SystemTrayIcon", "Show Hidden Icons"), 2);
        assert_eq!(arrowlike("SystemTray.NormalButton", "SystemTrayIcon", "Ausgeblendete Symbole einblenden"), 2);
        assert_eq!(arrowlike("SystemTray.NormalButton", "NotifyItemIcon", "Overflow, a game"), 0);
        assert_eq!(arrowlike("Taskbar.TaskListButton", "Appid: x", "hidden icon"), 0);
    }

    /// Icons that came after Explorer opened its list the last time get a row too.
    #[test]
    fn the_list_has_room_for_every_icon() {
        assert_eq!(fit((120, 80), 9, 40, 40), (120, 120));
        assert_eq!(fit((120, 80), 6, 40, 40), (120, 80));
        assert_eq!(fit((120, 80), 10, 40, 40), (160, 120));
        assert_eq!(fit((132, 124), 4, 40, 40), (92, 84));
        use windows::Win32::UI::Controls::*;
        unsafe {
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES });
            let home = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), None, WS_POPUP, -20000, 0, 120, 80, None, None, None, None).unwrap();
            // With the style that the one of Explorer has.
            let bar = CreateWindowExW(WINDOW_EX_STYLE(0), w!("ToolbarWindow32"), None, WINDOW_STYLE(0x56008B4D), 0, 0, 120, 80, home, None, None, None).unwrap();
            SendMessageW(bar, TB_BUTTONSTRUCTSIZE, WPARAM(std::mem::size_of::<TBBUTTON>()), LPARAM(0));
            SendMessageW(bar, TB_SETBUTTONSIZE, WPARAM(0), LPARAM(40 << 16 | 40));
            for i in 0..10 {
                let b = TBBUTTON { iBitmap: I_IMAGENONE, idCommand: i, fsState: TBSTATE_ENABLED as u8, ..Default::default() };
                SendMessageW(bar, TB_ADDBUTTONSW, WPARAM(1), LPARAM(&b as *const _ as isize));
            }
            let size = ask(bar, TB_GETBUTTONSIZE).unwrap();
            let (w, h) = ((size & 0xFFFF) as i32, (size >> 16) as i32);
            grow(home, bar, (10, w, h));
            let (list, mut last) = (size_of(home).unwrap(), RECT::default());
            SendMessageW(bar, TB_GETITEMRECT, WPARAM(9), LPARAM(&mut last as *mut _ as isize));
            assert!(last.right <= list.0 && last.bottom <= list.1, "{last:?} in {list:?}");
            assert_eq!(size_of(bar), Some(list));
            let _ = DestroyWindow(home);
        }
    }

    /// A toolbar in a hidden window, as in the hidden taskbar: its buttons are read and pressed from outside.
    #[test]
    fn buttons_of_a_hidden_toolbar_can_be_pressed() {
        use std::sync::atomic::AtomicU32;
        use windows::Win32::UI::Controls::*;
        static CAME: AtomicU32 = AtomicU32::new(0);
        unsafe extern "system" fn parent(w: HWND, msg: u32, a: WPARAM, b: LPARAM) -> LRESULT {
            if msg == WM_COMMAND { CAME.store(a.0 as u32 & 0xFFFF, Relaxed) }
            if msg == WM_NOTIFY && (*(b.0 as *const NMHDR)).code == NM_RCLICK { CAME.store(1000 + (*(b.0 as *const NMMOUSE)).dwItemSpec as u32, Relaxed) }
            DefWindowProcW(w, msg, a, b)
        }
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES });
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(parent), lpszClassName: w!("YugenTestTray"), ..Default::default() });
            let home = CreateWindowExW(WS_EX_TOOLWINDOW, w!("YugenTestTray"), None, WS_POPUP, -20000, 0, 400, 40, None, None, None, None).unwrap();
            let bar = CreateWindowExW(WINDOW_EX_STYLE(0), w!("ToolbarWindow32"), None, WS_CHILD | WINDOW_STYLE(TBSTYLE_LIST), 0, 0, 400, 40, home, None, None, None).unwrap();
            SendMessageW(bar, TB_BUTTONSTRUCTSIZE, WPARAM(std::mem::size_of::<TBBUTTON>()), LPARAM(0));
            let names = [crate::gpu::wide("One"), crate::gpu::wide("Two")];
            for (i, n) in names.iter().enumerate() {
                let b = TBBUTTON { iBitmap: I_IMAGENONE, idCommand: 7 + i as i32, fsState: TBSTATE_ENABLED as u8, fsStyle: BTNS_AUTOSIZE as u8, iString: n.as_ptr() as isize, ..Default::default() };
                SendMessageW(bar, TB_ADDBUTTONSW, WPARAM(1), LPARAM(&b as *const _ as isize));
            }
            SendMessageW(bar, TB_AUTOSIZE, WPARAM(0), LPARAM(0));
            let found = read(bar);
            assert_eq!(found.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
            for (right, wanted) in [(false, 8), (true, 1008)] {
                press(&found[1], right);
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&msg); }
                assert_eq!(CAME.load(Relaxed), wanted);
            }
            let _ = DestroyWindow(home);
        }
    }
}
