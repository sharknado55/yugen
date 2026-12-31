//! Sees what lies behind Yugen's own windows, so glass can bend the programs under it too.
//!
//! The magnifier of Windows is the one way to look at the screen while leaving some windows out, without hiding them from
//! anybody else's screenshots. It cannot say when something changed, so it looks often while things move and seldom otherwise.

use crate::store::Look;
use crate::{pretended, send, wall, Mail, Who};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::{w, Result};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::HRGN;
use windows::Win32::UI::Magnification::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How often it looks while something moves, and while nothing does.
const FAST: Duration = Duration::from_millis(15);
const SLOW: Duration = Duration::from_millis(120);
const AWAKE: Duration = Duration::from_millis(400);
/// Without a program behind any glass it is enough to look now and then, because it is told when one moves.
const IDLE: Duration = Duration::from_millis(1000);
/// How long it leaves a place alone that Windows did not show. That happens while the computer is locked.
const LATER: Duration = Duration::from_secs(3);

/// A pane of glass, and the part of the screen that shines through it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot { pub who: Who, pub area: RECT }

/// What to look at, without which windows, and how the glass is made.
#[derive(Clone, PartialEq)]
pub struct Watch {
    pub spots: Vec<Spot>,
    pub without: Vec<isize>,
    /// The window with the widgets. Only the picture of the desktop itself is taken without it.
    pub desk: isize,
    /// How often the desktop is looked at, while the wallpaper of another program moves there.
    pub often: Duration,
    pub look: Look,
}

enum Do { Watch(Watch), Now, Dim(u8) }

/// False once Windows refused. Then glass shows the wallpaper, as it would without this.
pub static SEES: AtomicBool = AtomicBool::new(true);
/// The last picture was not used yet.
pub static BUSY: AtomicBool = AtomicBool::new(false);

fn tell(what: Do) {
    static TO: std::sync::OnceLock<std::sync::Mutex<Sender<Do>>> = std::sync::OnceLock::new();
    let to = TO.get_or_init(|| { let (to, orders) = channel(); crate::aside(move || run(orders)); std::sync::Mutex::new(to) });
    let _ = to.lock().unwrap().send(what);
}

pub fn watch(what: Watch) { tell(Do::Watch(what)) }
/// Something moved, so it is worth looking at once.
pub fn now() { tell(Do::Now) }
/// Makes the whole screen darker, by so many percent. That happens here because Windows only lets the first thread of a program that
/// uses its magnifier change the colours of the screen, and refuses all others without a word.
pub fn dim(by: u8) { tell(Do::Dim(by)) }

thread_local!(static SEEN: RefCell<(usize, usize, Vec<u8>)> = const { RefCell::new((0, 0, Vec::new())) });

unsafe extern "system" fn picture(_: HWND, from: *mut core::ffi::c_void, about: MAGIMAGEHEADER, _: *mut core::ffi::c_void, _: MAGIMAGEHEADER, _: RECT, _: RECT, _: HRGN) -> BOOL {
    SEEN.with_borrow_mut(|s| {
        let (w, h, line) = (about.width as usize, about.height as usize, about.stride as usize);
        (s.0, s.1) = (w, h);
        s.2.clear();
        if from.is_null() || line < w * 4 || about.cbSize < line * h { (s.0, s.1) = (0, 0); return }
        let all = std::slice::from_raw_parts(from as *const u8, line * h);
        if line == w * 4 { s.2.extend_from_slice(all) } else { for l in all.chunks_exact(line) { s.2.extend_from_slice(&l[..w * 4]) } }
    });
    TRUE
}

/// One magnifier for one size. Changing the size of one that was used ends in a crash inside of Windows.
struct Glass { host: HWND, lens: HWND, size: (i32, i32) }

impl Glass {
    fn new(size: (i32, i32), without: &[isize]) -> Result<Glass> {
        unsafe {
            let host = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None)?;
            let made = CreateWindowExW(WINDOW_EX_STYLE(0), WC_MAGNIFIERW, w!(""), WS_CHILD | WS_VISIBLE, 0, 0, size.0, size.1, host, None, None, None);
            let g = Glass { host, lens: made.unwrap_or_default(), size };
            if g.lens.is_invalid() || !MagSetImageScalingCallback(g.lens, Some(picture)).as_bool() { return Err(windows::core::Error::from_win32()) }
            let mut out: Vec<HWND> = without.iter().map(|w| HWND(*w as *mut _)).collect();
            if !MagSetWindowFilterList(g.lens, MW_FILTERMODE_EXCLUDE, out.len() as i32, out.as_mut_ptr()).as_bool() { return Err(windows::core::Error::from_win32()) }
            Ok(g)
        }
    }

    fn look(&self, at: RECT) -> bool {
        SEEN.with_borrow_mut(|s| (s.0, s.1) = (0, 0));
        unsafe { MagSetWindowSource(self.lens, at).as_bool() && SEEN.with_borrow(|s| (s.0 as i32, s.1 as i32) == self.size) }
    }
}

impl Drop for Glass { fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.host); } } }

struct Eye { spot: Spot, glass: Option<Glass>, last: Vec<u8>, spare: Vec<u8>, told: bool, covered: bool, failed: Option<Instant>, looked: Instant, changed: Instant, took: Duration }

impl Eye {
    /// How long until the desktop is worth another look. A wallpaper that stands still is looked at less often.
    fn wait(&self, often: Duration) -> Duration { (if self.changed.elapsed() < Duration::from_secs(2) { often.max(self.took * 3) } else { often.max(Duration::from_millis(400)) }).saturating_sub(self.looked.elapsed()) }
}

fn run(orders: Receiver<Do>) {
    let mut started = false;
    let mut dark: Option<u8> = None;
    let mut watch = Watch { spots: Vec::new(), without: Vec::new(), desk: 0, often: SLOW, look: Look::default() };
    let mut eyes: Vec<Eye> = Vec::new();
    let (mut moved, mut looked, mut next) = (Instant::now(), Instant::now() - SLOW, Instant::now());
    loop {
        // Without anything to look at it only waits.
        let order = if eyes.is_empty() { match orders.recv() { Ok(o) => Some(o), Err(_) => return } } else {
            let desk = eyes.iter().find(|e| e.spot.who == Who::Desk).map(|e| e.wait(watch.often).max(Duration::from_millis(1)));
            match orders.recv_timeout(next.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)).min(desk.unwrap_or(IDLE))) { Ok(o) => Some(o), Err(RecvTimeoutError::Timeout) => None, Err(_) => return }
        };
        let mut poked = order.is_some();
        for order in order.into_iter().chain(orders.try_iter()) {
            poked = true;
            let new = match order {
                Do::Watch(new) => new,
                Do::Now => { moved = Instant::now(); continue }
                Do::Dim(by) => { dark = Some(by); continue }
            };
            let same = new.look == watch.look && new.without == watch.without && new.desk == watch.desk;
            watch = new;
            let mut old = std::mem::take(&mut eyes);
            for spot in &watch.spots {
                let size = (spot.area.right - spot.area.left, spot.area.bottom - spot.area.top);
                if size.0 < 2 || size.1 < 2 { continue }
                let mut eye = match old.iter().position(|e| e.spot.who == spot.who) { 
                    Some(i) if same => old.remove(i),
                    // Whoever has a picture from before still has to hear when nothing is there any more.
                    at => Eye { spot: *spot, glass: None, last: Vec::new(), spare: Vec::new(), told: at.is_some_and(|i| old[i].told), covered: false, failed: None, looked: Instant::now() - IDLE, changed: Instant::now(), took: Duration::ZERO },
                };
                if eye.spot.area != spot.area { eye.last.clear() }
                if eye.glass.as_ref().is_some_and(|g| g.size != size) { eye.glass = None }
                eye.spot = *spot;
                eyes.push(eye);
            }
        }
        // Its windows belong to this thread, and somebody may be waiting for an answer from them.
        unsafe { let mut msg = MSG::default(); while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&msg); } }
        if let Some(by) = dark.take() { started = darken(by, started, eyes.iter().any(|e| e.glass.is_some())) }
        if eyes.is_empty() || !SEES.load(Relaxed) { continue }
        if !started && pretended().is_empty() {
            started = true;
            if !unsafe { MagInitialize() }.as_bool() { SEES.store(false, Relaxed); continue }
        }
        if poked || looked.elapsed() >= SLOW {
            looked = Instant::now();
            let windows = windows(&watch.without);
            for e in &mut eyes { e.covered = !pretended().is_empty() && e.spot.who != Who::Desk || windows.iter().any(|r| r.left < e.spot.area.right && e.spot.area.left < r.right && r.top < e.spot.area.bottom && e.spot.area.top < r.bottom) }
        }
        if BUSY.load(Relaxed) { next = Instant::now() + FAST; continue }
        let due = poked || Instant::now() >= next;
        if due { next = Instant::now() + if !eyes.iter().any(|e| e.covered && e.spot.who != Who::Desk) { IDLE } else if moved.elapsed() < AWAKE { FAST } else { SLOW } }
        for e in &mut eyes {
            let desk = e.spot.who == Who::Desk;
            if if desk { !e.wait(watch.often).is_zero() } else { !due } { continue }
            e.looked = Instant::now();
            if !e.covered && !desk {
                // Only the wallpaper is behind it, and that one is known already.
                if e.told { (e.told, e.glass) = (false, None); e.last.clear(); send(Mail::Behind(e.spot.who, None)) }
                continue;
            }
            let a = e.spot.area;
            let size = (a.right - a.left, a.bottom - a.top);
            if pretended().is_empty() {
                if e.failed.is_some_and(|f| f.elapsed() < LATER) { continue }
                if e.glass.is_none() { e.glass = Glass::new(size, &watch.without.iter().copied().chain(desk.then_some(watch.desk)).collect::<Vec<_>>()).ok(); }
                if !e.glass.as_ref().is_some_and(|g| g.look(a)) {
                    (e.glass, e.failed) = (None, Some(Instant::now()));
                    if e.told { e.told = false; e.last.clear(); send(Mail::Behind(e.spot.who, None)) }
                    continue;
                }
                e.failed = None;
            } else if !instead(a) { continue }
            // All of the desktop would take too long at its full size.
            if desk { SEEN.with_borrow_mut(|s| { let mut half = std::mem::take(&mut e.spare); (s.0, s.1) = wall::halve(&s.2, s.0, s.1, &mut half); e.spare = std::mem::replace(&mut s.2, half) }) }
            let new = SEEN.with_borrow_mut(|s| { if s.2 == e.last { false } else { std::mem::swap(&mut s.2, &mut e.last); true } });
            if !new { continue }
            e.changed = Instant::now();
            if !desk { moved = Instant::now(); }
            e.told = true;
            BUSY.store(true, Relaxed);
            let mut raw = if desk { wall::behind_half(a, e.last.clone(), size.0 as usize / 2, size.1 as usize / 2, &watch.look) } else { wall::behind(a, &e.last, &watch.look) };
            // On a slow computer it looks less often, instead of doing nothing else.
            e.took = e.looked.elapsed();
            // With other windows on the desktop its colours are not only those of the wallpaper.
            if desk && e.covered { raw.accent.a = 0.0 }
            send(Mail::Behind(e.spot.who, Some(raw)));
        }
    }
}

/// Every colour on the screen gets darker, in the way the magnifier of Windows does it. It ends with this program. Tells whether the
/// magnifier is still in use after that.
fn darken(by: u8, started: bool, needed: bool) -> bool {
    unsafe {
        if by == 0 && !started { return false }
        if !started && !MagInitialize().as_bool() { return false }
        let done = MagSetFullscreenColorEffect(&crate::status::shade(by)).as_bool();
        crate::trace(|| format!("darker by {by}: {done}"));
        // Glass that looks through it still needs it.
        if by == 0 && !needed { let _ = MagUninitialize(); return false }
        true
    }
}

/// Where other windows are that can be seen.
fn windows(without: &[isize]) -> Vec<RECT> {
    unsafe extern "system" fn each(w: HWND, list: LPARAM) -> BOOL { (*(list.0 as *mut Vec<isize>)).push(w.0 as isize); TRUE }
    let mut all: Vec<isize> = Vec::new();
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)); }
    let me = std::process::id();
    all.into_iter().filter(|w| !without.contains(w)).filter_map(|w| unsafe {
        let w = HWND(w as *mut _);
        if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() { return None }
        let (mut process, mut hidden, mut r) = (0, 0u32, RECT::default());
        GetWindowThreadProcessId(w, Some(&mut process));
        if process == me { return None }
        let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut hidden as *mut _ as *mut _, 4);
        let mut name = [0u16; 32];
        let n = GetClassNameW(w, &mut name) as usize;
        let desktop = matches!(String::from_utf16_lossy(&name[..n]).as_str(), "WorkerW" | "Progman" | "Shell_TrayWnd");
        // Windows that let everything through are mostly there to draw nothing.
        let ghost = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & (WS_EX_TRANSPARENT | WS_EX_LAYERED).0 == (WS_EX_TRANSPARENT | WS_EX_LAYERED).0;
        (hidden == 0 && !desktop && !ghost && GetWindowRect(w, &mut r).is_ok() && r.right > r.left && r.bottom > r.top).then_some(r)
    }).collect()
}

/// While trying things out there is nothing behind. `SERENITY_BEHIND` names a picture that moves along there instead.
fn instead(a: RECT) -> bool {
    thread_local!(static PICTURE: Option<crate::index::Picture> = std::env::var("SERENITY_BEHIND").ok().and_then(|f| wall::load(wall::From::File(&f), 1920).ok()));
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let still = std::env::var("SERENITY_STILL").is_ok();
    let on = if still { 0 } else { (START.get_or_init(Instant::now).elapsed().as_millis() / 33 * 4) as usize };
    PICTURE.with(|p| {
        let Some((w, h, pixels)) = p else { return false };
        let (w, h) = (*w as usize, *h as usize);
        let s = &pretended()[0].area;
        SEEN.with_borrow_mut(|seen| {
            (seen.0, seen.1) = ((a.right - a.left) as usize, (a.bottom - a.top) as usize);
            seen.2.clear();
            // In whole pieces of a line, so that pretending costs next to nothing.
            for y in a.top - s.top..a.bottom - s.top {
                let line = &pixels[y.max(0) as usize % h * w * 4..][..w * 4];
                let (mut at, mut left) = (((a.left - s.left).max(0) as usize + on) % w, seen.0);
                while left > 0 { let n = left.min(w - at); seen.2.extend_from_slice(&line[at * 4..(at + n) * 4]); (at, left) = (0, left - n) }
            }
        });
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Glass and the darker screen share the magnifier. Needs a real screen and `SERENITY_TRACE`, but changes no colour.
    #[test]
    #[ignore]
    fn the_screen_can_get_darker_while_glass_looks() {
        let spot = |who| Spot { who, area: RECT { left: 0, top: 0, right: 200, bottom: 100 } };
        // As the program does it: other threads ask, before there is glass, with it, and after it.
        for spots in [vec![], vec![spot(Who::Desk)], vec![]] {
            watch(Watch { spots, without: Vec::new(), desk: 0, often: FAST, look: Look::default() });
            std::thread::sleep(Duration::from_millis(700));
            BUSY.store(false, Relaxed);
            std::thread::spawn(|| dim(0)).join().unwrap();
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// How long it takes to look at a whole screen. Needs a real one, shows nothing and keeps nothing.
    #[test]
    #[ignore]
    fn a_whole_screen_is_seen_fast_enough() {
        assert!(unsafe { MagInitialize() }.as_bool());
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let g = Glass::new((w, h), &[]).unwrap();
        let mut half = Vec::new();
        for _ in 0..4 {
            let start = Instant::now();
            assert!(g.look(RECT { left: 0, top: 0, right: w, bottom: h }));
            let looked = start.elapsed();
            SEEN.with_borrow(|s| wall::halve(&s.2, s.0, s.1, &mut half));
            println!("looked {looked:?}, with half of it {:?}", start.elapsed());
        }
    }

    /// Needs a real screen. It shows nothing and keeps nothing, it only counts.
    #[test]
    #[ignore]
    fn sees_the_screen_without_serenity() {
        use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
        assert!(unsafe { MagInitialize() }.as_bool());
        let high = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        let area = RECT { left: 0, top: high - 100, right: 1600, bottom: high };
        let mut own = Vec::new();
        unsafe extern "system" fn each(w: HWND, list: LPARAM) -> BOOL {
            let mut name = [0u16; 32];
            let n = GetClassNameW(w, &mut name) as usize;
            if String::from_utf16_lossy(&name[..n]) == "Yugen" { (*(list.0 as *mut Vec<isize>)).push(w.0 as isize) }
            TRUE
        }
        unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut own as *mut _ as isize)); }
        let (all, less) = (Glass::new((1600, 100), &[]).unwrap(), Glass::new((1600, 100), &own).unwrap());
        assert!(all.look(area));
        let with = SEEN.with_borrow(|s| s.2.clone());
        let same = unsafe {
            let dc = GetDC(None);
            let n = (0..160).filter(|i| {
                let (x, y) = (i * 10, 50);
                let (c, at) = (GetPixel(dc, x, high - 100 + y).0, ((y * 1600 + x) * 4) as usize);
                (0..3).all(|k| (with[at + k] as i32 - (c >> (16 - 8 * k) & 255) as i32).abs() < 12)
            }).count();
            ReleaseDC(None, dc);
            n
        };
        let start = Instant::now();
        for _ in 0..20 { assert!(less.look(area)) }
        let each = start.elapsed() / 20;
        let other = SEEN.with_borrow(|s| s.2.chunks_exact(4).zip(with.chunks_exact(4)).filter(|(a, b)| a[..3] != b[..3]).count());
        SEEN.with_borrow(|s| for y in (0..100).step_by(12) {
            let mean = |p: &[u8]| p[y * 6400..(y + 1) * 6400].chunks_exact(4).map(|c| c[0] as u32 + c[1] as u32 + c[2] as u32).sum::<u32>() / 4800;
            println!("line {y}: light {} with Yugen, {} without", mean(&with), mean(&s.2));
        });
        println!("{same} of 160 places as on the screen, {} windows of Yugen left out change {other} of 160000 pixels, {each:?} each", own.len());
        assert!(same > 130);
    }
}
