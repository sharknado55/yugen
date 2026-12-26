//! The icon beside the clock, which is the way to settings and to quitting.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static ICON: &[u8] = include_bytes!("../assets/tray.png");

fn data(window: HWND) -> NOTIFYICONDATAW { NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() } }

fn put(to: &mut [u16], text: &str) {
    for (i, unit) in text.encode_utf16().take(to.len() - 1).enumerate() { to[i] = unit }
}

pub fn add(window: HWND) {
    if !crate::pretended().is_empty() { return }
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON);
        let mut d = data(window);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = crate::TRAY;
        d.hIcon = CreateIconFromResourceEx(ICON, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR).unwrap_or_default();
        put(&mut d.szTip, "Yugen");
        let _ = Shell_NotifyIconW(NIM_ADD, &d);
    }
}

pub fn remove(window: HWND) { unsafe { let _ = Shell_NotifyIconW(NIM_DELETE, &data(window)); } }

/// A notification of Windows.
pub fn tell(window: HWND, title: &str, text: &str) {
    let mut d = data(window);
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_USER | NIIF_RESPECT_QUIET_TIME;
    put(&mut d.szInfoTitle, title);
    put(&mut d.szInfo, text);
    unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &d); }
}
