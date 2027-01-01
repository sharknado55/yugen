//! Who uses the microphone and the camera. Windows writes that down in the registry and tells when it changes, so nothing here
//! looks again and again. The microphone can also be muted.

use crate::gpu::{pcw, wide};
use crate::pills::{self, Told};
use crate::{send, Mail};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::Mutex;
use windows::core::{implement, Result, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{eCapture, eCommunications, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA};
use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER};

/// A program that listens or looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Spy {
    pub name: String,
    /// It looks through the camera. Otherwise it listens.
    pub cam: bool,
    /// Its processes.
    pub ids: Vec<u32>,
}

/// An entry of Windows: a program by its path or by the name of its package.
#[derive(Clone, Debug, PartialEq)]
struct Entry { who: String, packed: bool, cam: bool }

/// Windows waits for no more at once.
const MOST: usize = 64;
const PLACE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\";

static WANTED: AtomicBool = AtomicBool::new(false);
/// Wakes the thread up, once there is one.
static WAKE: AtomicIsize = AtomicIsize::new(0);
/// What the microphone should be.
static MUTE: Mutex<Option<bool>> = Mutex::new(None);

/// Begins to look, or stops.
pub fn want(on: bool) {
    if WANTED.swap(on, Relaxed) == on { return }
    if WAKE.load(Relaxed) != 0 { return wake() }
    if !on { return }
    if pills::told_by("SERENITY_SPY", |text| {
        let all = text.lines().filter_map(|l| l.split_once(' ')).filter(|l| matches!(l.0, "mic" | "cam")).map(|(k, n)| Spy { name: n.into(), cam: k == "cam", ids: Vec::new() }).collect();
        send(Mail::Pill(Told::Spies(all)));
    }) { return }
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
    WAKE.store(event.0 as isize, Relaxed);
    crate::aside(|| { let _ = unsafe { work(HANDLE(WAKE.load(Relaxed) as *mut _)) }; });
}

fn wake() { let event = WAKE.load(Relaxed); if event != 0 { unsafe { let _ = SetEvent(HANDLE(event as *mut _)); } } }

/// Mutes the microphone for every program, or opens it again.
pub fn mute(on: bool) {
    // While trying things out nobody's microphone changes.
    if !crate::pretended().is_empty() { return send(Mail::Pill(Told::Mute(on))) }
    *MUTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(on);
    wake();
}

/// The path of a program as the registry writes it, where a name can hold no backslash.
fn path_of(key: &str) -> String { key.replace('#', "\\") }

/// Whether an entry says that it is used right now: it began, and has not stopped.
fn used(began: Option<u64>, stopped: Option<u64>) -> bool { began.is_some_and(|b| b != 0) && stopped == Some(0) }

/// A key that is closed when it is not needed any more.
struct Key(HKEY);
impl Drop for Key { fn drop(&mut self) { unsafe { let _ = RegCloseKey(self.0); } } }

fn open(parent: HKEY, name: &str) -> Option<Key> {
    let (name, mut key) = (wide(name), HKEY::default());
    unsafe { RegOpenKeyExW(parent, pcw(&name), 0, KEY_READ, &mut key) }.ok().ok()?;
    Some(Key(key))
}

fn number(key: &Key, name: &str) -> Option<u64> {
    let (name, mut n, mut size) = (wide(name), 0u64, 8u32);
    unsafe { RegGetValueW(key.0, None, pcw(&name), RRF_RT_REG_QWORD, None, Some(&mut n as *mut u64 as *mut _), Some(&mut size)) }.ok().ok()?;
    Some(n)
}

fn names(key: &Key) -> Vec<String> {
    (0..4000).map_while(|i| {
        let mut text = [0u16; 512];
        let mut n = text.len() as u32;
        unsafe { RegEnumKeyExW(key.0, i, PWSTR(text.as_mut_ptr()), &mut n, None, PWSTR::null(), None, None) }.ok().ok()?;
        Some(String::from_utf16_lossy(&text[..(n as usize).min(text.len())]))
    }).collect()
}

fn entries(key: &Key, cam: bool) -> Vec<Entry> {
    let mut all = Vec::new();
    let mut look = |under: &Key, packed: bool| for name in names(under) {
        if packed && name == "NonPackaged" { continue }
        let Some(one) = open(under.0, &name) else { continue };
        if used(number(&one, "LastUsedTimeStart"), number(&one, "LastUsedTimeStop")) { all.push(Entry { who: if packed { name } else { path_of(&name) }, packed, cam }) }
    };
    look(key, true);
    if let Some(others) = open(key.0, "NonPackaged") { look(&others, false) }
    all
}

/// The process as it can be waited for.
struct Runs { id: u32, handle: HANDLE, path: String }
impl Drop for Runs { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.handle); } } }

/// The processes of these programs.
unsafe fn running(all: &[Entry]) -> Vec<(usize, Runs)> {
    let mut found = Vec::new();
    let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
    let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    while Process32NextW(list, &mut one).is_ok() {
        let file = String::from_utf16_lossy(&one.szExeFile[..one.szExeFile.iter().position(|c| *c == 0).unwrap_or(0)]);
        // Only those are opened that may be meant.
        if one.th32ProcessID == std::process::id() || !all.iter().any(|e| e.packed || e.who.rsplit('\\').next().is_some_and(|n| n.eq_ignore_ascii_case(&file))) { continue }
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, one.th32ProcessID) else { continue };
        let (mut text, mut n) = ([0u16; 1024], 1024u32);
        let path = if QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut n).is_ok() { String::from_utf16_lossy(&text[..n as usize]) } else { String::new() };
        let runs = Runs { id: one.th32ProcessID, handle, path };
        let (mut name, mut n) = ([0u16; 256], 256u32);
        let family = if all.iter().any(|e| e.packed) && GetPackageFamilyName(handle, &mut n, PWSTR(name.as_mut_ptr())).is_ok() { String::from_utf16_lossy(&name[..(n as usize).saturating_sub(1)]) } else { String::new() };
        if let Some(i) = all.iter().position(|e| if e.packed { !family.is_empty() && e.who.eq_ignore_ascii_case(&family) } else { e.who.eq_ignore_ascii_case(&runs.path) }) { found.push((i, runs)) }
    }
    let _ = CloseHandle(list);
    found
}

#[implement(IAudioEndpointVolumeCallback)]
struct Heard;

impl IAudioEndpointVolumeCallback_Impl for Heard_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> { wake(); Ok(()) }
}

/// The microphones that programs get when they don't ask for a special one. That for calls may be another one.
struct Mics { ids: Vec<String>, all: Vec<IAudioEndpointVolume>, heard: IAudioEndpointVolumeCallback }

impl Mics {
    unsafe fn find(before: Option<Mics>) -> Option<Mics> {
        let list: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let (mut ids, mut devices) = (Vec::new(), Vec::new());
        for role in [eConsole, eCommunications] {
            let Ok(device) = list.GetDefaultAudioEndpoint(eCapture, role) else { continue };
            let Ok(raw) = device.GetId() else { continue };
            let id = raw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(raw.0 as *const _));
            if !ids.contains(&id) { ids.push(id); devices.push(device) }
        }
        if let Some(b) = before.filter(|b| b.ids == ids) { return Some(b) }
        let heard: IAudioEndpointVolumeCallback = Heard.into();
        let all: Vec<IAudioEndpointVolume> = devices.iter().filter_map(|d| d.Activate(CLSCTX_ALL, None).ok()).collect();
        for v in &all { let _ = v.RegisterControlChangeNotify(&heard); }
        (!all.is_empty()).then_some(Mics { ids, all, heard })
    }

    unsafe fn muted(&self) -> bool { self.all.iter().all(|v| v.GetMute().is_ok_and(|m| m.as_bool())) }
    unsafe fn mute(&self, on: bool) { for v in &self.all { let _ = v.SetMute(on, std::ptr::null()); } }
}

impl Drop for Mics { fn drop(&mut self) { for v in &self.all { unsafe { let _ = v.UnregisterControlChangeNotify(&self.heard); } } } }

unsafe fn work(wake: HANDLE) -> Result<()> {
    let keys: Vec<(Key, HANDLE, bool)> = [("microphone", false), ("webcam", true)].into_iter().filter_map(|(name, cam)| Some((open(HKEY_CURRENT_USER, &format!("{PLACE}{name}"))?, CreateEventW(None, false, true, None).ok()?, cam))).collect();
    let mut asked = vec![false; keys.len()];
    let mut told = (Vec::new(), false);
    let mut mics: Option<Mics> = None;
    loop {
        let wanted = WANTED.load(Relaxed);
        // Windows tells only once about a key. It is asked before the key is read, so nothing is missed in between.
        for (i, (key, event, _)) in keys.iter().enumerate() { if !asked[i] { asked[i] = RegNotifyChangeKeyValue(key.0, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, *event, true).is_ok() } }
        let all: Vec<Entry> = if wanted { keys.iter().flat_map(|(key, _, cam)| entries(key, *cam)).collect() } else { Vec::new() };
        let runs = if all.is_empty() { Vec::new() } else { running(&all) };
        // One whose program is gone was left behind by a crash.
        let spies: Vec<Spy> = all.iter().filter_map(|e| {
            let mine: Vec<&Runs> = runs.iter().filter(|r| { let o = &all[r.0]; (&o.who, o.packed) == (&e.who, e.packed) }).map(|r| &r.1).collect();
            Some(Spy { name: crate::mixer::title(&mine.first()?.path), cam: e.cam, ids: mine.iter().map(|r| r.id).collect() })
        }).collect();
        mics = if spies.iter().any(|s| !s.cam) { Mics::find(mics) } else { None };
        if let (Some(to), Some(m)) = (MUTE.lock().unwrap_or_else(|e| e.into_inner()).take(), &mics) { m.mute(to) }
        let muted = mics.as_ref().is_some_and(|m| m.muted());
        if muted != told.1 { send(Mail::Pill(Told::Mute(muted))) }
        if spies != told.0 { send(Mail::Pill(Told::Spies(spies.clone()))) }
        told = (spies, muted);
        // The end of such a program is news too, because it says nothing itself when it crashes.
        let mut wait = vec![wake];
        wait.extend(keys.iter().map(|k| k.1));
        wait.extend(runs.iter().map(|r| r.1.handle).take(MOST - wait.len()));
        let came = WaitForMultipleObjects(&wait, false, INFINITE);
        if came == WAIT_FAILED { return Err(windows::core::Error::from_win32()) }
        let at = came.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if at >= 1 && at <= keys.len() { asked[at - 1] = false }
        // A program writes several things at once.
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

/// Brings the window of one of these processes to the front.
pub fn bring(ids: &[u32]) {
    struct Look<'a> { ids: &'a [u32], found: Option<HWND> }
    unsafe extern "system" fn each(window: HWND, look: LPARAM) -> BOOL {
        let look = &mut *(look.0 as *mut Look);
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        if look.ids.contains(&id) && IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0 && GetWindow(window, GW_OWNER).is_ok_and(|o| o.is_invalid()) | GetWindow(window, GW_OWNER).is_err() { look.found = Some(window) }
        look.found.is_none().into()
    }
    let mut look = Look { ids, found: None };
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut look as *mut _ as isize)); }
    if let Some(w) = look.found { crate::tasks::bring(w.0 as isize) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_has_not_stopped_counts() {
        assert!(used(Some(5), Some(0)));
        assert!(!used(Some(5), Some(9)) && !used(Some(0), Some(0)) && !used(None, Some(0)) && !used(Some(5), None));
        assert_eq!(path_of("C:#Program Files#Zoom#Zoom.exe"), "C:\\Program Files\\Zoom\\Zoom.exe");
    }

    /// Only reads what Windows wrote down here.
    #[test]
    #[ignore]
    fn the_list_of_windows_can_be_read() {
        for (name, cam) in [("microphone", false), ("webcam", true)] {
            let key = open(HKEY_CURRENT_USER, &format!("{PLACE}{name}")).unwrap();
            println!("{name}: {} programs, {:?} now", names(&key).len(), entries(&key, cam));
        }
    }
}
