//! What browsers are downloading. They write into files with an ending of their own and give them their real name at the end,
//! so it is enough to watch the folder. Nothing is ever changed there.

use crate::gpu::{pcw, wide};
use crate::pills::Told;
use crate::{pretended, send, Mail};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};
use windows::Win32::UI::Shell::FOLDERID_Downloads;

/// A file that is on its way.
#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    /// Empty while only the browser knows it.
    pub name: String,
    pub bytes: u64,
    /// In bytes a second.
    pub speed: f64,
}

/// What browsers call a file that is not complete.
const ENDS: [&str; 6] = [".crdownload", ".part", ".opdownload", ".partial", ".download", ".filepart"];
/// One that did not grow for so long is not shown any more, until it does.
const STUCK: Duration = Duration::from_secs(25);
const EACH: u32 = 900;

/// The name a partial file will have. Nothing when it is no partial file.
pub fn partial(file: &str) -> Option<String> {
    let low = file.to_lowercase();
    let end = ENDS.iter().find(|e| low.ends_with(*e))?;
    let name = file.get(..file.len() - end.len())?;
    if name.is_empty() || name.starts_with("Unconfirmed ") { return Some(String::new()) }
    // Firefox puts eight letters before the ending, so that the name is free: film.q7Xc2aBz.mp4.part
    let parts: Vec<&str> = name.split('.').collect();
    let odd = |p: &str| p.len() == 8 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && p.chars().any(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) && p.chars().any(|c| c.is_ascii_alphabetic());
    if *end == ".part" && parts.len() > 2 && odd(parts[parts.len() - 2]) { return Some([&parts[..parts.len() - 2], &parts[parts.len() - 1..]].concat().join(".")) }
    Some(name.into())
}

/// Something that happened in the folder.
#[derive(Clone, Debug, PartialEq)]
pub enum Step { Came(String), Went(String), Renamed(String, String) }

struct Going { file: String, name: String, bytes: u64, speed: f64, looked: Instant, grew: Instant }

/// All downloads that are going on.
#[derive(Default)]
pub struct List { all: Vec<Going> }

impl List {
    /// Takes in what happened. Gives back the files that are complete now.
    pub fn take(&mut self, steps: Vec<Step>, now: Instant) -> Vec<String> {
        let mut done = Vec::new();
        for step in steps {
            match step {
                Step::Came(file) => if let Some(name) = partial(&file) {
                    match self.all.iter_mut().find(|g| g.file == file) { Some(g) => g.grew = now, None => self.all.push(Going { file, name, bytes: 0, speed: 0.0, looked: now, grew: now }) }
                },
                Step::Went(file) => self.all.retain(|g| g.file != file),
                Step::Renamed(from, to) => if let Some(i) = self.all.iter().position(|g| g.file == from) {
                    match partial(&to) { Some(name) => { let g = &mut self.all[i]; (g.file, g.name) = (to, name) } None => { self.all.remove(i); done.push(to) } }
                } else if partial(&to).is_some() { done.extend(self.take(vec![Step::Came(to)], now)) },
            }
        }
        done
    }

    /// Looks how large they are now. Without a size a file is gone.
    pub fn look(&mut self, size: impl Fn(&str) -> Option<u64>, now: Instant) {
        self.all.retain_mut(|g| {
            let Some(bytes) = size(&g.file) else { return false };
            let passed = now.duration_since(g.looked).as_secs_f64();
            if bytes != g.bytes { g.grew = now }
            if passed > 0.2 {
                let new = bytes.saturating_sub(g.bytes) as f64 / passed;
                // The first look says nothing about speed, and later ones should not make the number jump.
                g.speed = if g.bytes == 0 { 0.0 } else if g.speed == 0.0 { new } else { g.speed * 0.6 + new * 0.4 };
                if now.duration_since(g.grew) > Duration::from_secs(4) { g.speed = 0.0 }
                (g.bytes, g.looked) = (bytes, now);
            }
            true
        });
    }

    /// Those that can be seen.
    pub fn shown(&self, now: Instant) -> Vec<Load> { self.all.iter().filter(|g| now.duration_since(g.grew) < STUCK).map(|g| Load { name: g.name.clone(), bytes: g.bytes, speed: g.speed }).collect() }
}

/// The folder for downloads, wherever it was moved to. While trying things out it is one of its own.
pub fn folder() -> PathBuf {
    if !pretended().is_empty() { return std::env::var_os("SERENITY_LOADS").map(PathBuf::from).unwrap_or_default() }
    crate::install::known(&FOLDERID_Downloads)
}

/// Shows a file in its folder.
pub fn show(file: &str) {
    use std::os::windows::process::CommandExt;
    if !pretended().is_empty() { let _ = std::fs::write(crate::store::State::folder().join("opened.txt"), format!("shown {file}")); return }
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{file}\"")).spawn();
}

static WANTED: AtomicBool = AtomicBool::new(false);
static WAKE: AtomicIsize = AtomicIsize::new(0);

/// Begins to watch the folder, or stops.
pub fn want(on: bool) {
    if WANTED.swap(on, Relaxed) == on { return }
    let event = WAKE.load(Relaxed);
    if event != 0 { unsafe { let _ = SetEvent(HANDLE(event as *mut _)); } return }
    if !on || folder().as_os_str().is_empty() { return }
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
    WAKE.store(event.0 as isize, Relaxed);
    crate::aside(|| loop {
        let event = HANDLE(WAKE.load(Relaxed) as *mut _);
        if WANTED.load(Relaxed) {
            unsafe { watch(&folder(), event) };
            send(Mail::Pill(Told::Loads(Vec::new())));
            // The folder may be gone for a while, such as one on another drive.
            if WANTED.load(Relaxed) { unsafe { WaitForMultipleObjects(&[event], false, 60_000) }; }
        } else { unsafe { WaitForMultipleObjects(&[event], false, INFINITE) }; }
    });
}

/// Reads the list of changes as Windows lays it out: how far to the next one, what it is, how long its name is, and the name.
fn steps(bytes: &[u8]) -> Vec<Step> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let (mut all, mut at, mut old) = (Vec::new(), 0, None);
    while let (Some(next), Some(what), Some(long)) = (word(at), word(at + 4), word(at + 8)) {
        let Some(name) = bytes.get(at + 12..at + 12 + long) else { break };
        let name = String::from_utf16_lossy(&name.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>());
        match FILE_ACTION(what as u32) {
            FILE_ACTION_ADDED | FILE_ACTION_MODIFIED => all.push(Step::Came(name)),
            FILE_ACTION_REMOVED => all.push(Step::Went(name)),
            FILE_ACTION_RENAMED_OLD_NAME => old = Some(name),
            FILE_ACTION_RENAMED_NEW_NAME => all.push(Step::Renamed(old.take().unwrap_or_default(), name)),
            _ => {}
        }
        if next == 0 { break }
        at += next;
    }
    all
}

/// Watches until nobody wants it any more or the folder is gone.
unsafe fn watch(folder: &Path, wake: HANDLE) {
    let name = wide(&folder.display().to_string());
    let Ok(open) = CreateFileW(pcw(&name), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None) else { return };
    let Ok(event) = CreateEventW(None, false, false, None) else { let _ = CloseHandle(open); return };
    let mut list = List::default();
    let mut told = Vec::new();
    // Windows writes into both while this waits, so they stay where they are.
    let mut room = vec![0u32; 4096].into_boxed_slice();
    let mut over = Box::new(OVERLAPPED { hEvent: event, ..Default::default() });
    let size = |f: &str| std::fs::metadata(folder.join(f)).ok().map(|m| m.len());
    let mut asked = false;
    loop {
        if !asked {
            if ReadDirectoryChangesW(open, room.as_mut_ptr() as *mut _, (room.len() * 4) as u32, false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE, None, Some(&mut *over), None).is_err() { break }
            asked = true;
        }
        // Only while something grows it looks by itself, because Windows tells late about the size.
        let came = WaitForMultipleObjects(&[event, wake], false, if told.is_empty() { INFINITE } else { EACH });
        if !WANTED.load(Relaxed) { break }
        let now = Instant::now();
        let mut done = Vec::new();
        if came == WAIT_OBJECT_0 {
            asked = false;
            let mut n = 0;
            if GetOverlappedResult(open, &*over, &mut n, false).is_err() { break }
            let bytes = std::slice::from_raw_parts(room.as_ptr() as *const u8, (n as usize).min(room.len() * 4));
            done = list.take(steps(bytes), now);
        }
        list.look(size, now);
        for file in done {
            // Some browsers leave an empty file where something was called off.
            let path = folder.join(&file);
            if std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() > 0) { send(Mail::Pill(Told::Loaded(path.display().to_string()))) }
        }
        let shown = list.shown(now);
        if shown != told { send(Mail::Pill(Told::Loads(shown.clone()))); told = shown }
    }
    if asked {
        let _ = CancelIo(open);
        let mut n = 0;
        let _ = GetOverlappedResult(open, &*over, &mut n, true);
    }
    let _ = (CloseHandle(event), CloseHandle(open));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_files_have_endings_of_their_own() {
        let p = |f: &str| partial(f);
        assert_eq!(p("film.mp4.crdownload").as_deref(), Some("film.mp4"));
        assert_eq!(p("Unconfirmed 482913.crdownload").as_deref(), Some(""));
        assert_eq!(p("film.q7Xc2aBz.mp4.part").as_deref(), Some("film.mp4"));
        assert_eq!(p("my.holiday.mp4.part").as_deref(), Some("my.holiday.mp4"));
        assert_eq!(p("setup.exe.opdownload").as_deref(), Some("setup.exe"));
        assert_eq!((p("film.mp4"), p("part.zip")), (None, None));
    }

    #[test]
    fn a_download_grows_and_arrives() {
        let (mut l, t) = (List::default(), Instant::now());
        let at = |s: f32| t + Duration::from_secs_f32(s);
        assert!(l.take(vec![Step::Came("notes.txt".into()), Step::Came("Unconfirmed 1.crdownload".into())], t).is_empty());
        l.look(|_| Some(1_000_000), at(1.0));
        l.take(vec![Step::Renamed("Unconfirmed 1.crdownload".into(), "a.zip.crdownload".into())], at(1.1));
        l.look(|f| { assert_eq!(f, "a.zip.crdownload"); Some(3_000_000) }, at(2.0));
        assert_eq!(l.shown(at(2.0)), [Load { name: "a.zip".into(), bytes: 3_000_000, speed: 2_000_000.0 }]);
        // Another one is called off.
        l.take(vec![Step::Came("b.zip.part".into()), Step::Went("b.zip.part".into())], at(2.1));
        assert_eq!(l.shown(at(2.2)).len(), 1);
        // One that hangs goes, and comes back when it goes on.
        assert!(l.shown(at(60.0)).is_empty());
        l.look(|_| Some(4_000_000), at(60.0));
        assert_eq!(l.shown(at(60.0)).len(), 1);
        assert_eq!(l.take(vec![Step::Renamed("a.zip.crdownload".into(), "a.zip".into())], at(61.0)), ["a.zip"]);
        assert!(l.shown(at(61.0)).is_empty());
    }

    #[test]
    fn the_changes_of_windows_are_read() {
        let one = |next: u32, what: u32, name: &str| {
            let text: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let mut b: Vec<u8> = [next, what, text.len() as u32].iter().flat_map(|n| n.to_le_bytes()).collect();
            b.extend(text);
            b.resize(b.len().next_multiple_of(4), 0);
            if next > 0 { b.resize(next as usize, 0) }
            b
        };
        let all = [one(40, 1, "x.part"), one(40, 4, "x.part"), one(0, 5, "x.zip")].concat();
        assert_eq!(steps(&all), [Step::Came("x.part".into()), Step::Renamed("x.part".into(), "x.zip".into())]);
        assert!(steps(&[]).is_empty() && steps(&all[..14]).is_empty());
    }
}
