//! The desktop of Windows, with its icons. A click with the right button on an empty place opens the menu of Yugen, which can do most of
//! what the one of Windows does. That one is always one click away.

use crate::index::shell;
use crate::panel::Page;
use crate::{pretended, send, App, Mail};
use crate::gpu::wide;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::core::{w, Interface, Result, PCWSTR, VARIANT};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows::Win32::UI::Shell::{Common::ITEMIDLIST, PropertiesSystem::PROPERTYKEY, *};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How the icons lie there now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look { pub size: i32, pub shown: bool, pub alone: bool, pub grid: bool }

/// What the menu can do with them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do { Size(i32), Shown, Alone, Grid, Sort(usize), Refresh, Paste, Folder(i32, i32), More(i32, i32) }

pub const SORTS: [&str; 4] = ["Name", "Size", "Type", "Date"];

static THREAD: AtomicU32 = AtomicU32::new(0);
/// The button went down on an empty place, so its way up belongs to Yugen too.
static HELD: AtomicBool = AtomicBool::new(false);

/// Hears clicks with the right button, but only while there is a desktop to click on.
pub fn listen(on: bool) {
    let thread = THREAD.load(Relaxed);
    if on == (thread != 0) || !pretended().is_empty() { return }
    if !on { THREAD.store(0, Relaxed); unsafe { let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)); } return }
    // A thread of its own, so the pointer never waits for the glass.
    let (ready, there) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let hook = GetModuleHandleW(None).and_then(|me| SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), me, 0));
        let _ = ready.send(if hook.is_ok() { GetCurrentThreadId() } else { 0 });
        let Ok(hook) = hook else { return };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    });
    THREAD.store(there.recv().unwrap_or(0), Relaxed);
}

unsafe extern "system" fn mouse(code: i32, what: WPARAM, info: LPARAM) -> LRESULT {
    let what_ = what.0 as u32;
    if code == HC_ACTION as i32 && (what_ == WM_RBUTTONDOWN || what_ == WM_RBUTTONUP) {
        let at = (*(info.0 as *const MSLLHOOKSTRUCT)).pt;
        // With Shift it goes to Windows, as everything did before.
        if what_ == WM_RBUTTONDOWN { HELD.store(GetAsyncKeyState(VK_SHIFT.0 as i32) >= 0 && empty(at), Relaxed) }
        let ours = if what_ == WM_RBUTTONDOWN { HELD.load(Relaxed) } else { HELD.swap(false, Relaxed) };
        if ours {
            if what_ == WM_RBUTTONUP { send(Mail::Land(at.x, at.y)) }
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, what, info)
}

/// Whether the desktop lies there, and no icon that lights up below the pointer.
unsafe fn empty(at: POINT) -> bool {
    const LVM_GETHOTITEM: u32 = 0x103D;
    let window = WindowFromPoint(at);
    if !matches!(crate::tasks::class(GetAncestor(window, GA_ROOT)).as_str(), "WorkerW" | "Progman") { return false }
    match crate::tasks::class(window).as_str() {
        "SysListView32" => { let mut hot = 0; SendMessageTimeoutW(window, LVM_GETHOTITEM, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 60, Some(&mut hot)).0 != 0 && hot as i32 == -1 }
        "SHELLDLL_DefView" | "WorkerW" | "Progman" => true,
        _ => false,
    }
}

/// The view of the desktop in Explorer, and its window.
fn view() -> Result<(IFolderView2, HWND)> {
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut window = 0;
        let desk = all.FindWindowSW(&VARIANT::from(0i32), &VARIANT::default(), SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = desk.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        let window = view.GetWindow()?;
        Ok((view.cast()?, window))
    }
}

fn list(view: HWND) -> HWND { unsafe { FindWindowExW(view, None, w!("SysListView32"), None) }.unwrap_or_default() }

fn look() -> Result<Look> {
    let (view, window) = view()?;
    unsafe {
        let (mut mode, mut size) = (FOLDERVIEWMODE(0), 0);
        view.GetViewModeAndIconSize(&mut mode, &mut size)?;
        let flags = view.GetCurrentFolderFlags()? as i32;
        Ok(Look { size, shown: IsWindowVisible(list(window)).as_bool(), alone: flags & FWF_AUTOARRANGE.0 != 0, grid: flags & FWF_SNAPTOGRID.0 != 0 })
    }
}

/// The icon at this place of the screen. Explorer is asked where each of them lies.
fn icon_at(x: i32, y: i32) -> Result<Option<i32>> {
    let (view, window) = view()?;
    unsafe {
        let list = list(window);
        if !IsWindowVisible(list).as_bool() { return Ok(None) }
        let mut at = POINT { x, y };
        let _ = ScreenToClient(list, &mut at);
        let (mut mode, mut size, mut each) = (FOLDERVIEWMODE(0), 0, POINT::default());
        view.GetViewModeAndIconSize(&mut mode, &mut size)?;
        view.GetSpacing(&mut each)?;
        for i in 0..view.ItemCount(SVGIO_ALLVIEW)?.min(500) {
            let one: *mut ITEMIDLIST = view.Item(i)?;
            let place = view.GetItemPosition(one);
            CoTaskMemFree(Some(one as *const _));
            if place.is_ok_and(|p| on_icon((at.x - p.x, at.y - p.y), size, (each.x, each.y))) { return Ok(Some(i)) }
        }
    }
    Ok(None)
}

/// Whether a click this far from the corner of an icon hits that or its name below it.
fn on_icon((x, y): (i32, i32), size: i32, (wide, high): (i32, i32)) -> bool {
    let side = (wide - size).max(0) / 2;
    (0..size).contains(&x) && (0..size).contains(&y) || (4 - side..size + side - 4).contains(&x) && (size..high - 10).contains(&y)
}

/// The menu of Windows. Explorer shows it itself, so everything that other programs added is there.
fn menu_of_windows(view: &IFolderView2, window: HWND, icon: Option<i32>, x: i32, y: i32) -> Result<()> {
    unsafe {
        match icon {
            Some(i) => view.SelectItem(i, (SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0 | SVSI_FOCUSED.0) as u32)?,
            None => { let _ = view.cast::<IShellView>()?.SelectItem(std::ptr::null(), SVSI_DESELECTOTHERS.0 as u32); }
        }
        let _ = SetForegroundWindow(GetAncestor(window, GA_ROOT));
        PostMessageW(window, WM_CONTEXTMENU, WPARAM(list(window).0 as usize), LPARAM((y as u16 as isize) << 16 | x as u16 as isize))
    }
}

/// Does it, and tells how the icons lie there afterwards.
fn work(what: Do) -> Result<()> {
    if what == Do::Paste { return paste() }
    let (view, window) = view()?;
    let flag = |f: FOLDERFLAGS| -> Result<()> { unsafe { let now = view.GetCurrentFolderFlags()? as i32 & f.0; view.SetCurrentFolderFlags(f.0 as u32, (f.0 & !now) as u32) } };
    unsafe {
        match what {
            Do::Size(size) => view.SetViewModeAndIconSize(FVM_ICON, size)?,
            // The number of "Show desktop icons" in the menu of Explorer.
            Do::Shown => { SendMessageTimeoutW(window, WM_COMMAND, WPARAM(0x7402), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None); }
            Do::Alone => flag(FWF_AUTOARRANGE)?,
            Do::Grid => flag(FWF_SNAPTOGRID)?,
            Do::Sort(by) => {
                let key: PROPERTYKEY = [PKEY_ItemNameDisplay, PKEY_Size, PKEY_ItemTypeText, PKEY_DateModified][by.min(3)];
                view.SetSortColumns(&[SORTCOLUMN { propkey: key, direction: if by == 3 { SORT_DESCENDING } else { SORT_ASCENDING } }])?;
            }
            Do::Refresh => view.cast::<IShellView>()?.Refresh()?,
            Do::Folder(x, y) => folder(&view, window, x, y)?,
            Do::More(x, y) => menu_of_windows(&view, window, None, x, y)?,
            Do::Paste => {}
        }
    }
    Ok(())
}

fn desktop() -> Result<IShellItem> { unsafe { SHGetKnownFolderItem(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) } }

/// What was copied in Explorer comes onto the desktop, or moves there if it was cut. Windows shows how far it is, and can undo it.
fn paste() -> Result<()> {
    unsafe {
        OleInitialize(None)?;
        let done = (|| {
            let what = OleGetClipboard()?;
            let kind = FORMATETC { cfFormat: RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let cut = what.GetData(&kind).ok().is_some_and(|mut m| {
                let at = GlobalLock(m.u.hGlobal) as *const u32;
                let moves = !at.is_null() && *at & DROPEFFECT_MOVE.0 != 0 && *at & DROPEFFECT_COPY.0 == 0;
                let _ = GlobalUnlock(m.u.hGlobal);
                ReleaseStgMedium(&mut m);
                moves
            });
            let files: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            files.SetOperationFlags(FOF_ALLOWUNDO | FOFX_ADDUNDORECORD | if cut { FILEOPERATION_FLAGS(0) } else { FOF_RENAMEONCOLLISION })?;
            if cut { files.MoveItems(&what, &desktop()?)? } else { files.CopyItems(&what, &desktop()?)? }
            files.PerformOperations()
        })();
        OleUninitialize();
        done
    }
}

/// Whether there are files that could be pasted.
pub fn pastes() -> bool { unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() } }

/// A new folder where the click was, with its name ready to be written.
fn folder(view: &IFolderView2, window: HWND, x: i32, y: i32) -> Result<()> {
    unsafe {
        let raw = desktop()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let base = std::path::PathBuf::from(raw.to_string().unwrap_or_default());
        CoTaskMemFree(Some(raw.0 as *const _));
        let Some(new) = (1..1000).map(|n| base.join(if n == 1 { "New folder".into() } else { format!("New folder ({n})") })).find(|p| !p.exists()) else { return Ok(()) };
        std::fs::create_dir(&new).map_err(|_| windows::core::Error::from(E_FAIL))?;
        let name = wide(&new.display().to_string());
        let mut whole = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut whole, 0, None)?;
        let one = ILFindLastID(whole) as *const ITEMIDLIST;
        let mut at = POINT { x, y };
        let _ = ScreenToClient(list(window), &mut at);
        let _ = SetForegroundWindow(GetAncestor(window, GA_ROOT));
        // Explorer notices the folder only after a moment.
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            if view.GetItemPosition(one).is_err() { continue }
            let _ = view.SelectAndPositionItems(1, &one, Some(&at), (SVSI_EDIT.0 | SVSI_DESELECTOTHERS.0 | SVSI_FOCUSED.0 | SVSI_POSITIONITEM.0) as u32);
            break;
        }
        CoTaskMemFree(Some(whole as *const _));
    }
    Ok(())
}

impl App {
    /// Whether clicks on the desktop are heard now. Behind what fills the screen there is none, and games keep their pointer to themselves.
    pub fn hear_land(&self) { listen(self.st.right && !self.filled() && !self.games()) }

    /// Somebody clicked on the desktop with the right button. If an icon lies there after all, that gets its own menu.
    pub fn land_clicked(&mut self, x: i32, y: i32) {
        shell(move || match icon_at(x, y) {
            Ok(Some(icon)) => { let _ = view().and_then(|(v, w)| menu_of_windows(&v, w, Some(icon), x, y)); }
            _ => send(Mail::Yard(x, y)),
        });
    }

    pub fn land_menu(&mut self, x: i32, y: i32) {
        self.start_gone();
        self.open_at(Page::Land, x, y);
    }

    pub fn land_look(&mut self) {
        if !pretended().is_empty() { self.land = Some(Look { size: 48, shown: true, alone: false, grid: true }); return }
        shell(|| send(Mail::Icons(look().ok())));
    }

    pub fn land_do(&mut self, what: Do) {
        if !pretended().is_empty() {
            crate::trace(|| format!("{what:?}"));
            // So the switches can be tried too.
            if let Some(l) = &mut self.land { match what { Do::Size(s) => l.size = s, Do::Shown => l.shown = !l.shown, Do::Alone => l.alone = !l.alone, Do::Grid => l.grid = !l.grid, _ => {} } }
            self.panel.stale = true;
            return;
        }
        shell(move || { let done = work(what); crate::trace(|| format!("{what:?}: {done:?}")); if !matches!(what, Do::Paste | Do::Folder(..) | Do::More(..)) { send(Mail::Icons(look().ok())) } });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_hits_an_icon_or_its_name() {
        let hit = |x, y| on_icon((x, y), 48, (76, 100));
        assert!(hit(0, 0) && hit(47, 47) && hit(-8, 60) && hit(55, 80));
        assert!(!hit(-3, 20) && !hit(24, -1) && !hit(24, 95) && !hit(-12, 60) && !hit(70, 60));
    }

    /// Only looks at the desktop of this computer: `cargo test icons_of_this -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn icons_of_this_computer() {
        unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
        let since = std::time::Instant::now();
        let (v, w) = view().unwrap();
        println!("{:?} {}", look().unwrap(), pastes());
        unsafe {
            let many = v.ItemCount(SVGIO_ALLVIEW).unwrap();
            let one = v.Item(0).unwrap();
            let mut at = v.GetItemPosition(one).unwrap();
            println!("{many} icons, the first at {at:?}");
            at.x += 5; at.y += 5;
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(list(w), &mut at);
            println!("{:?} {:?} in {:?}", icon_at(at.x, at.y), icon_at(at.x + 900, at.y + 900), since.elapsed());
        }
    }
}
