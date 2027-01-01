//! The Windows key for the Start menu, and Win + 1 to 9 for the apps in the bar. Windows keeps these keys for its own, so they
//! are caught on their way. Every other key goes on untouched. All that is noted is whether one came while Win was held.

use crate::{send, switch::Turn as Next, tile::{Turn, Way}, Mail};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The thread that listens, 0 while nobody does.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// The number that is held, so its release is kept back too.
static HELD: AtomicU32 = AtomicU32::new(0);

/// Whether Alt + Tab is ours, whether its pictures are open, and whether the press of Tab was kept back.
static SWITCH: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
static TAB: AtomicBool = AtomicBool::new(false);

/// True from the press of the Windows key until another key comes.
static ALONE: AtomicBool = AtomicBool::new(false);
/// False while a game or film has the screen. The Windows key then does what it always does.
static OURS: AtomicBool = AtomicBool::new(true);

/// Marks the keys that Yugen presses itself. Those of other programs count like the ones of the keyboard.
const OURS_: usize = 0x5975_6765;

/// Whether the bar hears Win and the numbers, the windows hear Win and the arrows, and the overview hears Win + Tab.
static BAR: AtomicBool = AtomicBool::new(false);
static TILES: AtomicBool = AtomicBool::new(false);
static TILED: AtomicBool = AtomicBool::new(false);
static OVER: AtomicBool = AtomicBool::new(false);
/// The key that was kept back, so its release is too.
static KEPT: AtomicU32 = AtomicU32::new(0);

/// Who wants keys. Without anyone none are listened to.
pub fn hear(bar: bool, tiles: bool, tiled: bool, over: bool) {
    for (to, on) in [(&BAR, bar), (&TILES, tiles), (&TILED, tiled), (&OVER, over)] { to.store(on, Relaxed) }
    listen(bar || tiles || over);
}

/// The keys of the layouts, in the order of store::BINDS: what is held, and the key.
static BINDS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
pub fn bind(to: [(u32, u32); 8]) { for (b, (mods, key)) in BINDS.iter().zip(to) { b.store(mods << 16 | key, Relaxed) } }

/// The settings ask for new keys. They are caught here, because Windows would do something of its own with many of them.
static ASKS: AtomicBool = AtomicBool::new(false);
pub fn record(on: bool) { ASKS.store(on, Relaxed) }

/// The keys of the layouts, and Win + Tab. True for a key that goes no further.
unsafe fn windows(k: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    if !down { return k.vkCode != 0 && KEPT.compare_exchange(k.vkCode, 0, Relaxed, Relaxed).is_ok() }
    let key = VIRTUAL_KEY(k.vkCode as u16);
    if matches!(key, VK_LWIN | VK_RWIN | VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU) { return false }
    let arrow = match key { VK_LEFT => Some(Way::Left), VK_RIGHT => Some(Way::Right), VK_UP => Some(Way::Up), VK_DOWN => Some(Way::Down), _ => None };
    let code = if arrow.is_some() { VK_LEFT.0 as u32 } else { k.vkCode };
    let asks = ASKS.load(Relaxed);
    if !asks && key != VK_TAB && !BINDS.iter().any(|b| b.load(Relaxed) & 0xFFFF == code) { return false }
    let held = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
    let mods = held(VK_MENU) as u32 | (held(VK_CONTROL) as u32) << 1 | (held(VK_SHIFT) as u32) << 2 | ((held(VK_LWIN) || held(VK_RWIN)) as u32) << 3;
    let again = KEPT.load(Relaxed) == k.vkCode;
    if asks {
        KEPT.store(k.vkCode, Relaxed);
        if !again { nudge(None); send(Mail::Bound(mods, code)) }
        return true;
    }
    if !OURS.load(Relaxed) { return false }
    let (keys, tiled) = (TILES.load(Relaxed), TILES.load(Relaxed) && TILED.load(Relaxed));
    // Without a layout only the one that switches it on does something.
    let turn = match BINDS.iter().position(|b| b.load(Relaxed) == mods << 16 | code).filter(|i| if *i == 1 { keys } else { tiled }) {
        Some(i) => match (i, arrow) {
            (0, _) => Some(Turn::Close), (1, _) => Some(Turn::OnOff), (2, _) => Some(Turn::Next), (3, _) => Some(Turn::Loose), (4, _) => Some(Turn::Cut),
            (5, Some(way)) => Some(Turn::Go(way)), (6, Some(way)) => Some(Turn::Move(way)), (7, Some(way)) => Some(Turn::Push(way)),
            _ => return false,
        },
        None if key == VK_TAB && mods == 8 && OVER.load(Relaxed) => None,
        None => return false,
    };
    KEPT.store(k.vkCode, Relaxed);
    if !again { nudge(None) }
    // A held key only goes on pushing.
    match turn { Some(t) => if !again || matches!(t, Turn::Push(_)) { send(Mail::Tile(t)) }, None => if !again { send(Mail::Over) } }
    true
}

pub fn allow(ours: bool) { OURS.store(ours, Relaxed) }
pub fn switches(ours: bool) { SWITCH.store(ours, Relaxed) }
/// A window was chosen some other way.
pub fn switched() { OPEN.store(false, Relaxed) }

/// Alt + Tab, and what can be pressed while Alt is still held. True for a key that goes no further.
unsafe fn tab(k: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let key = VIRTUAL_KEY(k.vkCode as u16);
    let held = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
    let turn = |t| { send(Mail::Switch(t)); true };
    if key == VK_TAB {
        if !down { return TAB.swap(false, Relaxed) }
        // In a game Windows does it, because it can get out of any of them.
        if !k.flags.contains(LLKHF_ALTDOWN) || !(OPEN.load(Relaxed) || SWITCH.load(Relaxed) && OURS.load(Relaxed)) || held(VK_CONTROL) || held(VK_LWIN) || held(VK_RWIN) { return false }
        TAB.store(true, Relaxed);
        // Without this the program in front would open its menu when Alt is let go.
        if !OPEN.swap(true, Relaxed) { nudge(None) }
        return turn(if held(VK_SHIFT) { Next::Last } else { Next::Next });
    }
    if !OPEN.load(Relaxed) { return false }
    match key {
        VK_MENU | VK_LMENU | VK_RMENU if !down => { OPEN.store(false, Relaxed); send(Mail::Switch(Next::Take)); false }
        VK_ESCAPE if down => { OPEN.store(false, Relaxed); turn(Next::Leave) }
        VK_RIGHT if down => turn(Next::Next),
        VK_LEFT if down => turn(Next::Last),
        VK_UP if down => turn(Next::Row(-1)),
        VK_DOWN if down => turn(Next::Row(1)),
        _ => false,
    }
}

fn one(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT { INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, dwExtraInfo: OURS_, ..Default::default() } } } }

/// Presses a key that does nothing. Windows then does not open its own Start when Win is let go, and lets Yugen come forward.
pub fn nudge(also: Option<VIRTUAL_KEY>) {
    let mut keys = vec![one(VIRTUAL_KEY(0xE8), KEYBD_EVENT_FLAGS(0)), one(VIRTUAL_KEY(0xE8), KEYEVENTF_KEYUP)];
    if let Some(k) = also { keys.push(one(k, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY)) }
    unsafe { SendInput(&keys, size_of::<INPUT>() as i32); }
}

fn listen(on: bool) {
    if !crate::pretended().is_empty() { return }
    let thread = THREAD.load(Relaxed);
    if !on {
        if thread != 0 { THREAD.store(0, Relaxed); unsafe { let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)); } }
        return;
    }
    if thread != 0 { return }
    // A thread of its own, so typing never waits for the glass.
    let (ready, there) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let hook = GetModuleHandleW(None).and_then(|me| SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), me, 0));
        let _ = ready.send(if hook.is_ok() { GetCurrentThreadId() } else { 0 });
        let Ok(hook) = hook else { return };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    });
    THREAD.store(there.recv().unwrap_or(0), Relaxed);
}

unsafe extern "system" fn key(code: i32, what: WPARAM, info: LPARAM) -> LRESULT {
    let k = &*(info.0 as *const KBDLLHOOKSTRUCT);
    if code == HC_ACTION as i32 && k.dwExtraInfo != OURS_ {
        let win = matches!(VIRTUAL_KEY(k.vkCode as u16), VK_LWIN | VK_RWIN);
        match what.0 as u32 {
            // A held key repeats itself. That it was alone at first still counts.
            WM_KEYDOWN | WM_SYSKEYDOWN if win => {
                let held = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
                if !held(VK_LWIN) && !held(VK_RWIN) { ALONE.store(!held(VK_CONTROL) && !held(VK_MENU) && !held(VK_SHIFT), Relaxed) }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => ALONE.store(false, Relaxed),
            _ if win && ALONE.swap(false, Relaxed) && OURS.load(Relaxed) && BAR.load(Relaxed) => {
                // The release goes on behind the key that does nothing.
                nudge(Some(VIRTUAL_KEY(k.vkCode as u16)));
                send(Mail::Start);
                return LRESULT(1);
            }
            _ => {}
        }
    }
    if code == HC_ACTION as i32 && k.dwExtraInfo != OURS_ && windows(k, matches!(what.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) { return LRESULT(1) }
    if code == HC_ACTION as i32 && k.dwExtraInfo != OURS_ && tab(k, matches!(what.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) { return LRESULT(1) }
    if code == HC_ACTION as i32 && BAR.load(Relaxed) && (0x31..=0x39).contains(&k.vkCode) && k.dwExtraInfo != OURS_ {
        let down = matches!(what.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if !down && HELD.load(Relaxed) == k.vkCode { HELD.store(0, Relaxed); return LRESULT(1) }
        let held = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
        if down && (held(VK_LWIN) || held(VK_RWIN)) && !held(VK_CONTROL) && !held(VK_MENU) {
            if HELD.swap(k.vkCode, Relaxed) != k.vkCode {
                nudge(None);
                send(Mail::Number((k.vkCode - 0x31) as usize, held(VK_SHIFT)));
            }
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, what, info)
}
