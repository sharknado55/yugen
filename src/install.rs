//! Puts Yugen on the PC and takes it away again, for one person and without an administrator. What it looks like is in setup.rs.

use crate::gpu::{pcw, wide};
use crate::pretended;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::{fs, path::{Path, PathBuf}, time::{Duration, Instant}};
use windows::core::{w, Interface, GUID, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, STGM};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{OpenMutexW, OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_ENDSESSION};

/// Where everything goes. While trying things out that is a folder and a key of their own.
struct Places { folder: PathBuf, menu: PathBuf, desktop: PathBuf, key: String, run: String }

pub fn known(id: &GUID) -> PathBuf {
    unsafe {
        let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) else { return PathBuf::new() };
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        text.into()
    }
}

fn places() -> Places {
    if !pretended().is_empty() {
        let all = PathBuf::from(std::env::var_os("SERENITY_INSTALL").unwrap_or_else(|| crate::store::State::folder().join("install").into()));
        return Places { folder: all.join("Programs\\Yugen"), menu: all.join("Start"), desktop: all.join("Desktop"), key: "Software\\YugenTest\\Uninstall".into(), run: "Software\\YugenTest\\Run".into() };
    }
    Places {
        folder: known(&FOLDERID_LocalAppData).join("Programs\\Yugen"), menu: known(&FOLDERID_Programs), desktop: known(&FOLDERID_Desktop),
        key: "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Yugen".into(), run: "Software\\Microsoft\\Windows\\CurrentVersion\\Run".into(),
    }
}

/// The program once it is installed.
pub fn program() -> PathBuf { places().folder.join("yugen.exe") }

/// Whether this copy is the installed one.
pub fn here() -> bool { std::env::current_exe().is_ok_and(|me| me.as_os_str().eq_ignore_ascii_case(program().as_os_str())) }

/// The version that is there, if there is one.
pub fn there() -> Option<String> { if program().exists() { read(&places().key, "DisplayVersion") } else { None } }

fn read(key: &str, name: &str) -> Option<String> {
    let (key, name, mut text, mut size) = (wide(key), wide(name), [0u16; 512], 1024u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, pcw(&key), pcw(&name), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr() as *mut _), Some(&mut size)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]))
}

fn write(key: &str, name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) -> windows::core::Result<()> {
    let (key, name) = (wide(key), wide(name));
    unsafe {
        let mut open = HKEY::default();
        RegCreateKeyW(HKEY_CURRENT_USER, pcw(&key), &mut open).ok()?;
        let done = RegSetValueExW(open, pcw(&name), 0, kind, Some(bytes)).ok();
        let _ = RegCloseKey(open);
        done
    }
}

fn say(key: &str, name: &str, text: &str) -> windows::core::Result<()> { write(key, name, REG_SZ, &wide(text).iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>()) }

fn link(at: &Path, to: &Path) -> windows::core::Result<()> {
    unsafe {
        let made: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        made.SetPath(&HSTRING::from(to.as_os_str()))?;
        if let Some(folder) = to.parent() { made.SetWorkingDirectory(&HSTRING::from(folder.as_os_str()))? }
        made.SetDescription(w!("A calm desktop for Windows"))?;
        made.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
    }
}

/// Whether a shortcut leads to this program. One that somebody made to another copy stays.
fn leads(at: &Path, to: &Path) -> bool {
    let read = || -> windows::core::Result<String> { unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        link.cast::<IPersistFile>()?.Load(&HSTRING::from(at.as_os_str()), STGM(0))?;
        let mut text = [0u16; 1024];
        link.GetPath(&mut text, std::ptr::null_mut(), 0)?;
        Ok(String::from_utf16_lossy(&text[..text.iter().position(|c| *c == 0).unwrap_or(0)]))
    } };
    read().is_ok_and(|p| Path::new(&p).as_os_str().eq_ignore_ascii_case(to.as_os_str()))
}

fn running() -> bool { unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\SerenityForWindows")).map(|m| { let _ = CloseHandle(m); }).is_ok() } }

/// Asks a Yugen that runs to quit, which also brings the taskbar back, and waits until it has.
fn quiet() -> Result<(), String> {
    if !pretended().is_empty() { return end(OLD.load(Relaxed)) }
    if !running() { return Ok(()) }
    unsafe extern "system" fn each(window: HWND, _: LPARAM) -> BOOL {
        if crate::tasks::class(window) == "Yugen" { let _ = PostMessageW(window, WM_ENDSESSION, WPARAM(1), LPARAM(0)); }
        true.into()
    }
    unsafe { let _ = EnumWindows(Some(each), LPARAM(0)); }
    let since = Instant::now();
    while running() {
        if since.elapsed() > Duration::from_secs(8) { return Err("Yugen is still open. Quit it, then try again.".into()) }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// The Yugen that started this one to be replaced by it.
static OLD: AtomicU32 = AtomicU32::new(0);

/// The same for only one of them, by the number of its process, while trying things out.
fn end(process: u32) -> Result<(), String> {
    if process == 0 { return Ok(()) }
    unsafe extern "system" fn each(window: HWND, process: LPARAM) -> BOOL {
        let mut whose = 0;
        GetWindowThreadProcessId(window, Some(&mut whose));
        if whose as isize == process.0 && crate::tasks::class(window) == "Yugen" { let _ = PostMessageW(window, WM_ENDSESSION, WPARAM(1), LPARAM(0)); }
        true.into()
    }
    unsafe {
        let Ok(open) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else { return Ok(()) };
        let _ = EnumWindows(Some(each), LPARAM(process as isize));
        let gone = WaitForSingleObject(open, 8000) == WAIT_OBJECT_0;
        let _ = CloseHandle(open);
        if gone { Ok(()) } else { Err("Yugen is still open. Quit it, then try again.".into()) }
    }
}

/// Whether a Yugen that runs started this one to take its place, and which.
pub fn updates(words: &[String]) -> Option<u32> { words.iter().position(|w| w == "--update").map(|i| words.get(i + 1).and_then(|n| n.parse().ok()).unwrap_or(0)) }

/// Takes the place of the old one without asking anything, and opens it again. When that fails the old one goes on.
pub fn replace(old: u32) -> Result<(), String> {
    unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE); }
    OLD.store(old, Relaxed);
    // Nobody had it installed, so there is nothing to replace.
    if !program().exists() { return Err("Yugen is not installed here.".into()) }
    let done = install(false, |_| {});
    OLD.store(0, Relaxed);
    if !running() || !pretended().is_empty() { start(false) }
    done
}

/// Tries for a while. The guard of the old one still holds its file for a moment.
fn patient<T>(mut what: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let since = Instant::now();
    loop {
        match what() { Err(_) if since.elapsed() < Duration::from_secs(6) => std::thread::sleep(Duration::from_millis(120)), done => return done }
    }
}

fn failed(what: &str, why: String) -> String { format!("{what} {why}") }
fn why(e: std::io::Error) -> String { let t = e.to_string(); t.split(" (os error").next().unwrap_or(&t).into() }

/// What happens while it is installed or removed, in this order.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Now { Quits, Copies, Adds, Tidies, Done }

pub fn install(desktop: bool, now: impl Fn(Now)) -> Result<(), String> {
    let p = places();
    let to = p.folder.join("yugen.exe");
    now(Now::Quits);
    quiet()?;
    now(Now::Copies);
    let me = std::env::current_exe().and_then(fs::read).map_err(|e| failed("The setup could not be read.", why(e)))?;
    fs::create_dir_all(&p.folder).map_err(|e| failed("The folder could not be made.", why(e)))?;
    // First beside the old one, so there is always a whole program.
    let new = p.folder.join("yugen.new");
    let put = crate::store::put(&new, &me).and_then(|_| patient(|| fs::rename(&new, &to)));
    if let Err(e) = put { let _ = fs::remove_file(&new); return Err(failed("Yugen could not be copied.", why(e))) }
    now(Now::Adds);
    let _ = (fs::create_dir_all(&p.menu), fs::create_dir_all(&p.desktop));
    link(&p.menu.join("Yugen.lnk"), &to).map_err(|e| failed("The Start menu could not be changed.", e.message()))?;
    if desktop { let _ = link(&p.desktop.join("Yugen.lnk"), &to); }
    let path = to.display().to_string();
    let about = || -> windows::core::Result<()> {
        for (name, text) in [
            ("DisplayName", "Yugen"), ("DisplayVersion", env!("CARGO_PKG_VERSION")), ("Publisher", "sharknado55"), ("DisplayIcon", &path), ("InstallLocation", &p.folder.display().to_string()),
            ("UninstallString", &format!("\"{path}\" --uninstall")), ("URLInfoAbout", "https://github.com/sharknado55/yugen"),
        ] { say(&p.key, name, text)? }
        for (name, n) in [("EstimatedSize", me.len() as u32 / 1024), ("NoModify", 1), ("NoRepair", 1)] { write(&p.key, name, REG_DWORD, &n.to_le_bytes())? }
        // Whoever let an older copy start with Windows wants the new one to.
        if read(&p.run, "Yugen").is_some() { say(&p.run, "Yugen", &format!("\"{path}\""))? }
        Ok(())
    };
    about().map_err(|e| failed("Windows could not be told about it.", e.message()))?;
    now(Now::Done);
    Ok(())
}

/// Takes away what [install] made. [settings] also removes what somebody set up.
pub fn remove(settings: bool, now: impl Fn(Now)) -> Result<(), String> {
    let p = places();
    let to = p.folder.join("yugen.exe");
    now(Now::Quits);
    quiet()?;
    now(Now::Copies);
    unsafe {
        let run = wide(&p.run);
        // Only when it starts this copy.
        if read(&p.run, "Yugen").is_some_and(|r| r.trim_matches('"').eq_ignore_ascii_case(&to.display().to_string())) { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, pcw(&run), w!("Yugen")); }
    }
    for folder in [&p.menu, &p.desktop] { let at = folder.join("Yugen.lnk"); if leads(&at, &to) { let _ = fs::remove_file(at); } }
    now(Now::Adds);
    if settings {
        let folder = crate::store::State::folder();
        // An empty name for the place of all settings must never lead anywhere else.
        if folder.is_absolute() && folder.join("state.json").exists() { patient(|| fs::remove_dir_all(&folder)).map_err(|e| failed("The settings could not be deleted.", why(e)))? }
    }
    now(Now::Tidies);
    let gone = if std::env::current_exe().is_ok_and(|me| me.as_os_str().eq_ignore_ascii_case(to.as_os_str())) {
        // A program that runs cannot be deleted, but it can be moved out of the way. [forget_me] does the rest.
        away().iter().fold(Err(std::io::ErrorKind::NotFound.into()), |done, at| done.or_else(|_| fs::rename(&to, at)))
    } else if to.exists() { patient(|| fs::remove_file(&to)) } else { Ok(()) };
    gone.map_err(|e| failed("The program could not be deleted.", why(e)))?;
    // Only when nothing else is in there.
    let _ = fs::remove_dir(&p.folder);
    unsafe { let key = wide(&p.key); let _ = RegDeleteTreeW(HKEY_CURRENT_USER, pcw(&key)); }
    now(Now::Done);
    Ok(())
}

/// Where the program goes to be deleted. The second place is on the same drive for sure, which moving it needs.
fn away() -> [PathBuf; 2] {
    let name = format!("yugen-removed-{}.exe", std::process::id());
    [std::env::temp_dir().join(&name), places().folder.with_file_name(name)]
}

/// Deletes the program that was moved away, a moment after it has ended.
pub fn forget_me() {
    use std::os::windows::process::CommandExt;
    for file in away().iter().filter(|f| f.exists()) { let _ = std::process::Command::new("cmd.exe").raw_arg(format!("/d /c ping -n 4 127.0.0.1 >nul & del /f /q \"{}\"", file.display())).creation_flags(0x0800_0000).spawn(); }
}

/// Left for the installed one, which then begins with the tour even when somebody used Yugen before.
fn tour() -> PathBuf { crate::store::State::folder().join("tour.txt") }
pub fn wants_tour() -> bool { fs::remove_file(tour()).is_ok() }

/// Starts the installed one. Explorer does it, so it never runs as an administrator only because the setup did.
pub fn start(with_tour: bool) {
    if with_tour { let _ = fs::create_dir_all(crate::store::State::folder()).and_then(|_| fs::write(tour(), "The setup asked for the tour.")); }
    if !pretended().is_empty() { let _ = fs::write(places().folder.join("started.txt"), "yes"); return }
    let _ = std::process::Command::new("explorer.exe").arg(program()).spawn();
}

/// Whether this copy was started to install or to remove Yugen. A browser may put a number behind the name of the file.
pub fn asked(words: &[String]) -> Option<bool> {
    if words.iter().any(|w| w == "--uninstall") { return Some(true) }
    let name = Path::new(words.first()?).file_stem()?.to_string_lossy().to_lowercase();
    name.contains("setup").then_some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_the_file_decides() {
        let ask = |w: &[&str]| asked(&w.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(ask(&["C:\\Downloads\\Yugen-Setup (1).exe"]), Some(false));
        assert_eq!(ask(&["C:\\Setup\\yugen.exe"]), None);
        assert_eq!(ask(&["C:\\x\\yugen.exe", "--uninstall"]), Some(true));
        assert_eq!(ask(&["yugen.exe", "--guard", "12"]), None);
        let old = |w: &[&str]| updates(&w.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!((old(&["Yugen-Setup.exe", "--update", "42"]), old(&["Yugen-Setup.exe", "--update"]), old(&["Yugen-Setup.exe"])), (Some(42), Some(0), None));
    }
}
