//! What the search can find: installed apps, their icons, and files from the index of Windows.
//! Everything here is slow and runs on threads of its own.

use crate::gpu::{pcw, wide};
use crate::{send, Mail};
use std::{sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc, Mutex}, time::{Duration, Instant}};
use windows::core::{Interface, Result, BSTR, GUID, PCWSTR, VARIANT};
use windows::Win32::Foundation::{E_FAIL, FILETIME, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::{Com::*, Registry::*};
use windows::Win32::UI::Shell::{PropertiesSystem::{PSGetPropertyKeyFromName, PROPERTYKEY}, *};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct App {
    pub name: String,
    /// What Windows calls it, for opening it and for its icon.
    pub path: String,
    /// The program behind it, where there is one. Its windows are recognised by that.
    pub exe: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    pub path: String,
}

/// The shell of Windows wants a thread with an apartment of its own.
pub fn shell(work: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(1 << 20).spawn(move || {
        unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE); }
        work();
        unsafe { CoUninitialize() }
    });
}

/// Opens an app, a file or an address, as a double click in Explorer would.
pub fn open(target: &str) {
    if !crate::pretended().is_empty() {
        let _ = std::fs::write(crate::store::State::folder().join("opened.txt"), target);
        return;
    }
    let target = target.to_string();
    shell(move || unsafe {
        let target = wide(&target);
        ShellExecuteW(None, PCWSTR::null(), pcw(&target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    });
}

/// Starts a program as administrator. Windows asks whether that may be.
pub fn elevated(program: &str) {
    if !crate::pretended().is_empty() { let _ = std::fs::write(crate::store::State::folder().join("opened.txt"), format!("as administrator {program}")); return }
    let program = program.to_string();
    shell(move || unsafe {
        let program = wide(&program);
        ShellExecuteW(None, windows::core::w!("runas"), pcw(&program), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    });
}

/// Opens the folder something lies in, with that chosen.
pub fn place(file: &str) {
    if !crate::pretended().is_empty() { let _ = std::fs::write(crate::store::State::folder().join("opened.txt"), format!("the place of {file}")); return }
    let file = file.to_string();
    shell(move || unsafe {
        let file = wide(&file);
        let mut id = std::ptr::null_mut();
        if SHParseDisplayName(pcw(&file), None, &mut id, 0, None).is_err() || id.is_null() { return }
        let _ = SHOpenFolderAndSelectItems(id, None, 0);
        CoTaskMemFree(Some(id as *const _));
    });
}

/// Whether Windows can start this file as administrator.
pub fn starts(file: &str) -> bool { file.rsplit_once('.').is_some_and(|f| ["exe", "bat", "cmd", "msc", "lnk"].iter().any(|e| f.1.eq_ignore_ascii_case(e))) }

/// Puts all windows away, or gives back what was put away last.
pub fn desktop(show: bool) {
    if !crate::pretended().is_empty() { return }
    shell(move || unsafe {
        let _ = (|| -> Result<()> {
            let kind = CLSIDFromProgID(windows::core::w!("Shell.Application"))?;
            let shell: IDispatch = CoCreateInstance(&kind, None, CLSCTX_INPROC_SERVER)?;
            invoke(&shell, if show { "ToggleDesktop" } else { "UndoMinimizeALL" }, DISPATCH_METHOD, vec![])?;
            Ok(())
        })();
    });
}

unsafe fn text(item: &IShellItem, kind: SIGDN) -> Result<String> {
    let raw = item.GetDisplayName(kind)?;
    let text = raw.to_string();
    CoTaskMemFree(Some(raw.0 as *const _));
    text.map_err(|_| E_FAIL.into())
}

/// Everything the Start menu has, apps from the Store included. Reading it takes a while, so nothing is sent while it is still
/// the same as the last time.
pub fn apps() {
    static LAST: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
    shell(|| {
        let now = installed();
        if LAST.lock().unwrap().is_some_and(|l| l.0 == now && l.1.elapsed() < Duration::from_secs(1800)) { return }
        let Ok(all) = list() else { return send(Mail::Apps(Vec::new())) };
        *LAST.lock().unwrap() = Some((now, Instant::now()));
        send(Mail::Apps(all));
    })
}

/// A number that is another one after an app came or went: from when the folders of the Start menu and the list of Store apps changed.
fn installed() -> u64 {
    let mut sum = 0u64;
    let mut note = |n: u64| sum = sum.rotate_left(7) ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut left: Vec<std::path::PathBuf> = ["APPDATA", "ProgramData"].iter().filter_map(std::env::var_os).map(|f| std::path::Path::new(&f).join("Microsoft\\Windows\\Start Menu")).collect();
    while let Some(folder) = left.pop() {
        for f in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(about) = f.metadata() else { continue };
            note(about.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos() as u64) ^ about.len());
            if about.is_dir() { left.push(f.path()) }
        }
    }
    unsafe {
        let mut key = HKEY::default();
        let name = windows::core::w!("Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages");
        if RegOpenKeyExW(HKEY_CURRENT_USER, name, 0, KEY_READ, &mut key).is_ok() {
            let (mut count, mut when) = (0, FILETIME::default());
            let _ = RegQueryInfoKeyW(key, windows::core::PWSTR::null(), None, None, Some(&mut count), None, None, None, None, None, None, Some(&mut when));
            let _ = RegCloseKey(key);
            note((when.dwHighDateTime as u64) << 32 | when.dwLowDateTime as u64);
            note(count as u64);
        }
    }
    sum
}

pub fn list() -> Result<Vec<App>> {
    unsafe {
        let name = wide("shell:AppsFolder");
        let folder: IShellItem = SHCreateItemFromParsingName(pcw(&name), None)?;
        let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut list = Vec::new();
        loop {
            let mut one = [None];
            let mut n = 0;
            if all.Next(&mut one, Some(&mut n)).is_err() || n == 0 { break }
            let Some(item) = one[0].take() else { break };
            if let (Ok(name), Ok(id)) = (text(&item, SIGDN_NORMALDISPLAY), text(&item, SIGDN_PARENTRELATIVEPARSING)) {
                if useful(&name, &id) { list.push(App { name, path: format!("shell:AppsFolder\\{id}"), exe: detail(&item, &PKEY_Link_TargetParsingPath) }) }
            }
        }
        list.sort_by_key(|a| a.name.to_lowercase());
        Ok(list)
    }
}

unsafe fn detail(item: &IShellItem, key: &PROPERTYKEY) -> String {
    let Ok(raw) = item.cast::<IShellItem2>().and_then(|i| i.GetString(key)) else { return String::new() };
    let text = raw.to_string().unwrap_or_default();
    CoTaskMemFree(Some(raw.0 as *const _));
    text
}

/// What is pinned to the taskbar of Windows, to begin with the same apps.
pub fn pinned() {
    shell(|| {
        let folder = format!("{}\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar", std::env::var("APPDATA").unwrap_or_default());
        let mut list = Vec::new();
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = file.path().display().to_string();
            let Some(name) = file.path().file_stem().map(|n| n.to_string_lossy().to_string()).filter(|_| path.to_lowercase().ends_with(".lnk")) else { continue };
            let exe = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(pcw(&wide(&path)), None).map(|i| detail(&i, &PKEY_Link_TargetParsingPath)).unwrap_or_default() };
            list.push(App { name, path, exe });
        }
        send(Mail::Pinned(list));
    });
}

/// The Start menu is full of things that are not apps.
fn useful(name: &str, id: &str) -> bool {
    let (name, id) = (name.to_lowercase(), id.to_lowercase());
    let web = id.starts_with("http:") || id.starts_with("https:");
    let page = [".txt", ".html", ".htm", ".chm", ".pdf", ".url", ".rtf"].iter().any(|e| id.ends_with(e));
    !web && !page && !name.starts_with("uninstall") && !name.ends_with("uninstall")
}

pub type Picture = (u32, u32, Vec<u8>);

/// Whether apps keep the icons they came with.
pub static COLOUR: AtomicBool = AtomicBool::new(false);

pub fn is_app(path: &str) -> bool { let p = path.to_lowercase(); p.starts_with("shell:appsfolder") || p.ends_with(".exe") || p.ends_with(".lnk") }

/// Reads the icons one after the other and sends each as it is ready. Those of apps come as white glyphs.
pub fn icons(paths: Vec<String>, size: i32) {
    shell(move || for path in paths {
        let icon = if !is_app(&path) { icon(&path, size) } else if COLOUR.load(Relaxed) { bare(&path).and_then(|file| picture(&file, 96, SIIGBF_THUMBNAILONLY)).or_else(|_| self::icon(&path, 96)) } else { kept(&path) }.ok();
        send(Mail::Icon(path, icon));
    });
}

/// What files look like: a small picture of them, or their icon.
pub fn thumbs(paths: Vec<String>) { shell(move || for path in paths { let p = picture(&path, 112, SIIGBF_RESIZETOFIT).ok(); send(Mail::Thumb(path, p)) }) }

/// With a number at the end that only fits what is before it. These files are not worth waiting for the disk, so a power cut can leave
/// half of one.
fn seal(mut all: Vec<u8>) -> Vec<u8> { let n = sum(&all); all.extend(n.to_le_bytes()); all }
fn sealed(all: &[u8]) -> Option<&[u8]> { let (what, n) = all.split_at_checked(all.len().checked_sub(8)?)?; (n == sum(what).to_le_bytes()).then_some(what) }
fn sum(all: &[u8]) -> u64 { all.iter().fold(0xcbf2_9ce4_8422_2325, |n, b| (n ^ *b as u64).wrapping_mul(0x100_0000_01b3)) }

/// The glyph of an app. It is kept in a file, because making it takes far longer than reading it, and made anew after a week.
fn kept(path: &str) -> Result<Picture> {
    if let Some(own) = crate::glyph::own(path) { return Ok(own) }
    let mut name = 0xcbf2_9ce4_8422_2325u64;
    for b in path.to_lowercase().bytes() { name = (name ^ b as u64).wrapping_mul(0x100_0000_01b3) }
    let folder = crate::store::State::folder().join("glyphs");
    let file = folder.join(format!("{name:016x}-2"));
    let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map_or(u64::MAX, |t| t.as_secs());
    // Nothing can be made of some icons. That may only be for now, so it is tried again after a day.
    if age < 86400 && std::fs::read(&file).is_ok_and(|k| k == NOTHING) { return Err(E_FAIL.into()) }
    let fresh = age < 7 * 86400;
    let side = crate::glyph::SIDE;
    if let Some(kept) = fresh.then(|| std::fs::read(&file).ok()).flatten().and_then(|k| Some(sealed(&k)?.to_vec())).filter(|k| k.len() == side * side && k.iter().any(|a| *a != 0)) {
        return Ok((side as u32, side as u32, kept.into_iter().flat_map(|a| [a; 4]).collect()));
    }
    let _ = std::fs::create_dir_all(&folder);
    let made = match glyph(path) { Ok(made) if made.2.iter().any(|a| *a != 0) => made, other => { let _ = std::fs::write(&file, NOTHING); return other } };
    let _ = std::fs::write(&file, seal(made.2.iter().step_by(4).copied().collect()));
    Ok(made)
}

/// What a file says instead of a glyph that cannot be made. A file that is empty or cut off after a power cut says nothing of the kind.
const NOTHING: &[u8] = b"none";

pub fn glyph(path: &str) -> Result<Picture> {
    // Windows lays the icons of Store apps on a plate in its accent colour. Their own files have them without it.
    let whole = bare(path).and_then(|file| picture(&file, 256, SIIGBF_THUMBNAILONLY)).or_else(|_| icon(path, 192).and_then(|i| if crate::glyph::framed(&i) { icon(path, 48) } else { Ok(i) }))?;
    crate::glyph::white(&whole).ok_or(E_FAIL.into())
}

/// The file with the logo of a Store app that has no plate.
fn bare(path: &str) -> Result<String> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(pcw(&wide(path)), None)?;
        let ask = |name| { let mut key = PROPERTYKEY::default(); PSGetPropertyKeyFromName(name, &mut key).map(|_| detail(&item, &key)) };
        let (folder, logo) = (ask(windows::core::w!("System.AppUserModel.PackageInstallPath"))?, ask(windows::core::w!("System.Tile.SmallLogoPath"))?);
        if folder.is_empty() || logo.is_empty() { return Err(E_FAIL.into()) }
        let whole = std::path::Path::new(&folder).join(logo);
        let (Some(folder), Some(stem)) = (whole.parent(), whole.file_stem()) else { return Err(E_FAIL.into()) };
        let stem = stem.to_string_lossy().to_lowercase();
        let size = |name: &str| name.split("targetsize-").nth(1).and_then(|n| n.split(['_', '.']).next()?.parse::<u32>().ok());
        std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|f| {
            let name = f.file_name().to_string_lossy().to_lowercase();
            // The light ones are black.
            if !name.starts_with(&stem) || !name.contains("altform-unplated") || name.contains("contrast-") { return None }
            Some((size(&name)?, f.path().display().to_string()))
        }).max().map(|f| f.1).ok_or(E_FAIL.into())
    }
}

fn icon(path: &str, size: i32) -> Result<Picture> { picture(path, size, SIIGBF_ICONONLY) }

pub fn picture(path: &str, size: i32, kind: SIIGBF) -> Result<Picture> {
    unsafe {
        let name = wide(path);
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(pcw(&name), None)?;
        let bitmap = item.GetImage(SIZE { cx: size, cy: size }, kind)?;
        let mut info = BITMAP::default();
        GetObjectW(bitmap, size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _));
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        // A negative height is a picture that starts at the top.
        let mut kind = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr() as *mut _), &mut kind, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bitmap);
        if lines == 0 { return Err(E_FAIL.into()) }
        // Some come with colours that are not weakened by their transparency yet.
        if pixels.chunks_exact(4).any(|p| p[3] != 0 && p[..3].iter().any(|c| *c > p[3])) {
            for p in pixels.chunks_exact_mut(4) { for i in 0..3 { p[i] = (p[i] as u16 * p[3] as u16 / 255) as u8 } }
        }
        // Old icons have no transparency at all.
        if pixels.chunks_exact(4).all(|p| p[3] == 0) { for p in pixels.chunks_exact_mut(4) { p[3] = 255 } }
        Ok((w as u32, h as u32, pixels))
    }
}

type Ask = (u32, String);
static ASK: Mutex<Option<mpsc::Sender<Ask>>> = Mutex::new(None);

/// Looks for files whose names have words starting like the ones typed. Only the newest question is answered.
pub fn files(turn: u32, typed: &str) {
    let mut line = ASK.lock().unwrap();
    let ask = (turn, typed.to_string());
    let ask = match line.as_ref().map(|l| l.send(ask.clone())) { Some(Ok(())) => return, _ => ask };
    let (sender, questions) = mpsc::channel::<Ask>();
    let _ = sender.send(ask);
    *line = Some(sender);
    shell(move || {
        let mut index = None;
        // The connection stays open while someone types and is given back soon after.
        while let Ok(mut ask) = questions.recv_timeout(Duration::from_secs(20)) {
            while let Ok(newer) = questions.try_recv() { ask = newer }
            if index.is_none() { index = connect().ok() }
            let found = index.as_ref().ok_or(E_FAIL.into()).and_then(|i| query(i, &ask.1));
            if found.is_err() { index = None }
            send(Mail::Files(ask.0, found.unwrap_or_default()));
        }
    });
}

pub unsafe fn invoke(on: &IDispatch, name: &str, how: DISPATCH_FLAGS, mut with: Vec<VARIANT>) -> Result<VARIANT> {
    let name = wide(name);
    let mut id = 0;
    on.GetIDsOfNames(&GUID::zeroed(), &pcw(&name), 1, 0, &mut id)?;
    with.reverse();
    let mut put = -3; // DISPID_PROPERTYPUT
    let mut with = DISPPARAMS { rgvarg: with.as_mut_ptr(), cArgs: with.len() as u32, ..Default::default() };
    if how == DISPATCH_PROPERTYPUT { (with.rgdispidNamedArgs, with.cNamedArgs) = (&mut put, 1) }
    let mut out = VARIANT::default();
    on.Invoke(id, &GUID::zeroed(), 0, how, &with, Some(&mut out), None, None)?;
    Ok(out)
}

fn connect() -> Result<IDispatch> {
    unsafe {
        let kind = CLSIDFromProgID(windows::core::w!("ADODB.Connection"))?;
        let index: IDispatch = CoCreateInstance(&kind, None, CLSCTX_INPROC_SERVER)?;
        invoke(&index, "CommandTimeout", DISPATCH_PROPERTYPUT, vec![VARIANT::from(3)])?;
        invoke(&index, "Open", DISPATCH_METHOD, vec![VARIANT::from("Provider=Search.CollatorDSO;Extended Properties='Application=Windows'")])?;
        Ok(index)
    }
}

/// Only letters and digits get into the question, so nothing typed can change what it asks.
fn question(typed: &str) -> Option<String> {
    let words: Vec<String> = typed.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(6).map(|w| format!("CONTAINS(System.FileName, '\"{w}*\"')")).collect();
    if words.is_empty() { return None }
    Some(format!("SELECT TOP 40 System.ItemNameDisplay, System.ItemPathDisplay FROM SystemIndex WHERE scope='file:' AND {} ORDER BY System.DateModified DESC", words.join(" AND ")))
}

fn query(index: &IDispatch, typed: &str) -> Result<Vec<File>> {
    let Some(question) = question(typed) else { return Ok(Vec::new()) };
    unsafe {
        let rows = object(&invoke(index, "Execute", DISPATCH_METHOD, vec![VARIANT::from(question.as_str())])?)?;
        let mut found = Vec::new();
        while !bool::try_from(&invoke(&rows, "EOF", DISPATCH_PROPERTYGET, vec![])?)? && found.len() < 6 {
            let text = |i: i32| -> Result<String> { Ok(BSTR::try_from(&invoke(&rows, "Collect", DISPATCH_PROPERTYGET, vec![VARIANT::from(i)])?)?.to_string()) };
            if let (Ok(name), Ok(path)) = (text(0), text(1)) {
                // Shortcuts are found as apps, and nobody looks for what programs keep for themselves.
                if !name.to_lowercase().ends_with(".lnk") && !path.contains("\\AppData\\") && !path.contains("\\.") && !path.contains("\\node_modules\\") { found.push(File { name, path }) }
            }
            invoke(&rows, "MoveNext", DISPATCH_METHOD, vec![])?;
        }
        let _ = invoke(&rows, "Close", DISPATCH_METHOD, vec![]);
        Ok(found)
    }
}

/// The object inside a variant, with a count of its own.
pub unsafe fn object(v: &VARIANT) -> Result<IDispatch> {
    let raw = v.as_raw();
    let inner = &raw.Anonymous.Anonymous;
    if inner.vt != 9 { return Err(E_FAIL.into()) }
    let there = inner.Anonymous.pdispVal;
    IDispatch::from_raw_borrowed(&there).cloned().ok_or(E_FAIL.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_an_icon_is_noticed() {
        let all = seal((0..200).collect());
        assert_eq!(sealed(&all).unwrap().len(), 200);
        let mut torn = all.clone();
        torn[120..].fill(0);
        assert!(sealed(&torn).is_none() && sealed(&all[..150]).is_none() && sealed(&[0; 208]).is_none() && sealed(&[]).is_none());
    }

    #[test]
    fn nothing_typed_gets_out_of_its_quotes() {
        let q = question("a'b\"; DROP x*").unwrap();
        assert_eq!(q.matches("CONTAINS").count(), 4);
        assert!(q.contains("'\"a*\"') AND CONTAINS(System.FileName, '\"b*\"')"));
        assert_eq!(question("  '\"* "), None);
    }

    #[test]
    fn leftovers_of_the_start_menu_are_no_apps() {
        assert!(useful("Notepad", "Microsoft.Windows.Notepad"));
        assert!(!useful("Uninstall Foo", "C:\\foo\\unins.exe"));
        assert!(!useful("Foo on the web", "http://foo.com/"));
        assert!(!useful("Readme", "{1}\\foo\\readme.txt"));
    }
}
