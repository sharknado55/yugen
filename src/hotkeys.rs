//! The Windows key for the Start menu, and Win + 1 to 9 for the apps in the bar. Windows keeps these keys for its own, so they
//! are caught on their way. Every other key goes on untouched. All that is noted is whether one came while Win was held.

use crate::{send, switch::Turn, Mail};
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
        return turn(if held(VK_SHIFT) { Turn::Last } else { Turn::Next });
    }
    if !OPEN.load(Relaxed) { return false }
    match key {
        VK_MENU | VK_LMENU | VK_RMENU if !down => { OPEN.store(false, Relaxed); send(Mail::Switch(Turn::Take)); false }
        VK_ESCAPE if down => { OPEN.store(false, Relaxed); turn(Turn::Leave) }
        VK_RIGHT if down => turn(Turn::Next),
        VK_LEFT if down => turn(Turn::Last),
        VK_UP if down => turn(Turn::Row(-1)),
        VK_DOWN if down => turn(Turn::Row(1)),
        _ => false,
    }
}

fn one(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT { INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, ..Default::default() } } } }

/// Presses a key that does nothing. Windows then does not open its own Start when Win is let go, and lets Yugen come forward.
pub fn nudge(also: Option<VIRTUAL_KEY>) {
    let mut keys = vec![one(VIRTUAL_KEY(0xE8), KEYBD_EVENT_FLAGS(0)), one(VIRTUAL_KEY(0xE8), KEYEVENTF_KEYUP)];
    if let Some(k) = also { keys.push(one(k, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY)) }
    unsafe { SendInput(&keys, size_of::<INPUT>() as i32); }
}

pub fn listen(on: bool) {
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
    if code == HC_ACTION as i32 && !k.flags.contains(LLKHF_INJECTED) {
        let win = matches!(VIRTUAL_KEY(k.vkCode as u16), VK_LWIN | VK_RWIN);
        match what.0 as u32 {
            // A held key repeats itself. That it was alone at first still counts.
            WM_KEYDOWN | WM_SYSKEYDOWN if win => {
                let held = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
                if !held(VK_LWIN) && !held(VK_RWIN) { ALONE.store(!held(VK_CONTROL) && !held(VK_MENU) && !held(VK_SHIFT), Relaxed) }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => ALONE.store(false, Relaxed),
            _ if win && ALONE.swap(false, Relaxed) && OURS.load(Relaxed) => {
                // The release goes on behind the key that does nothing.
                nudge(Some(VIRTUAL_KEY(k.vkCode as u16)));
                send(Mail::Start);
                return LRESULT(1);
            }
            _ => {}
        }
    }
    if code == HC_ACTION as i32 && !k.flags.contains(LLKHF_INJECTED) && tab(k, matches!(what.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) { return LRESULT(1) }
    if code == HC_ACTION as i32 && (0x31..=0x39).contains(&k.vkCode) && !k.flags.contains(LLKHF_INJECTED) {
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
