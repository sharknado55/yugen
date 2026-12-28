//! What lies on the shelf of the island: files, and everything that was copied. Only what is pinned, and files that were laid
//! there by hand, are still known after a restart. All the rest is in memory only, and nothing of it is sent anywhere.

use crate::gpu::wide;
use crate::store::{Pin, State};
use crate::{pretended, send, Mail};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STREAM_SEEK_END};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// How many things that are not pinned are kept, and how large all their pictures may be together.
const MOST: usize = 40;
const ROOM: usize = 16 << 20;
/// Longer texts are left where they are.
const LONG: usize = 1_000_000;

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    File(String),
    Text(String),
    Link(String),
    /// A picture as a file would hold it.
    Picture(Arc<Vec<u8>>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Thing {
    pub id: u64,
    pub what: What,
    pub pinned: bool,
    /// A file that was laid here, so it stays until it is taken away.
    pub laid: bool,
}

impl Thing {
    pub fn new(what: What, laid: bool) -> Thing {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let laid = laid && matches!(what, What::File(_));
        Thing { id: (crate::day::now() as u64) << 12 | NEXT.fetch_add(1, Relaxed) & 0xFFF, what, pinned: false, laid }
    }

    /// What its small picture is called.
    pub fn key(&self) -> String { match &self.what { What::File(f) => f.clone(), _ => format!("clip:{}", self.id) } }

    /// The words that stand for it, on one line.
    pub fn name(&self) -> String {
        match &self.what {
            What::File(f) => f.trim_end_matches('\\').rsplit('\\').next().unwrap_or(f).to_string(),
            What::Text(t) => t.split_whitespace().take(40).collect::<Vec<_>>().join(" ").chars().take(160).collect(),
            What::Link(l) => l.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").trim_end_matches('/').chars().take(160).collect(),
            What::Picture(_) => "Picture".into(),
        }
    }
}

/// Text that is nothing but one address of the web is a link.
pub fn said(text: String) -> Option<What> {
    let bare = text.trim();
    if bare.is_empty() || text.len() > LONG { return None }
    let link = (bare.starts_with("https://") || bare.starts_with("http://")) && bare.len() > 10 && !bare.contains(char::is_whitespace);
    Some(if link { What::Link(bare.into()) } else { What::Text(text) })
}

/// Puts new things in front. What was there already only moves there.
pub fn add(all: &mut Vec<Thing>, new: Vec<What>, laid: bool) {
    for what in new.into_iter().rev() {
        let thing = match all.iter().position(|t| t.what == what) {
            Some(i) => { let mut t = all.remove(i); t.laid |= laid && matches!(t.what, What::File(_)); t }
            None => Thing::new(what, laid),
        };
        all.insert(0, thing);
    }
    let (mut count, mut room) = (0, 0);
    all.retain(|t| {
        if t.pinned { return true }
        count += 1;
        if let What::Picture(p) = &t.what { room += p.len(); if room > ROOM && count > 1 { return false } }
        count <= MOST
    });
}

fn pins() -> std::path::PathBuf { State::folder().join("pins") }

/// A picture that is whole at both ends. After a power cut a file may be nothing but zeros.
fn whole(png: &[u8]) -> bool { png.starts_with(b"\x89PNG") && png.windows(4).rev().take(12).any(|w| w == b"IEND") }

/// What is still known from before. [sure] is whether the settings were found as they were left. If not, pictures that they say
/// nothing about were pinned as well, and are again.
pub fn begin(pinned: &[Pin], files: &[String], sure: bool) -> Vec<Thing> { begin_in(&pins(), pinned, files, sure) }

fn begin_in(pins: &std::path::Path, pinned: &[Pin], files: &[String], sure: bool) -> Vec<Thing> {
    let picture = |id: u64| std::fs::read(pins.join(format!("{id}.png"))).ok().filter(|p| whole(p)).map(|p| What::Picture(Arc::new(p)));
    let kept = pinned.iter().filter_map(|p| {
        let what = if !p.file.is_empty() { What::File(p.file.clone()) } else if p.picture != 0 { picture(p.picture)? } else { said(p.text.clone())? };
        let mut t = Thing::new(what, p.laid);
        if p.picture != 0 { t.id = p.picture }
        t.pinned = true;
        Some(t)
    });
    let mut all: Vec<Thing> = kept.chain(files.iter().map(|f| Thing::new(What::File(f.clone()), true))).collect();
    // Pictures nobody needs any more.
    for f in std::fs::read_dir(pins).into_iter().flatten().flatten() {
        let id = f.file_name().to_string_lossy().strip_suffix(".png").and_then(|n| n.parse::<u64>().ok());
        if id.is_some_and(|id| all.iter().any(|t| t.id == id)) { continue }
        if sure { let _ = std::fs::remove_file(f.path()); continue }
        if let Some((id, what)) = id.and_then(|id| Some((id, picture(id)?))) { all.push(Thing { id, what, pinned: true, laid: false }) }
    }
    all
}

/// What has to be known next time: the pinned things, and the files that were laid here.
pub fn lasting(all: &[Thing]) -> (Vec<Pin>, Vec<String>) {
    let pin = |t: &Thing| match &t.what {
        What::File(f) => Pin { file: f.clone(), laid: t.laid, ..Default::default() },
        What::Text(x) | What::Link(x) => Pin { text: x.clone(), ..Default::default() },
        What::Picture(_) => Pin { picture: t.id, ..Default::default() },
    };
    (all.iter().filter(|t| t.pinned).map(pin).collect(), all.iter().filter(|t| t.laid && !t.pinned).filter_map(|t| match &t.what { What::File(f) => Some(f.clone()), _ => None }).collect())
}

/// Only the picture of a pinned thing has a file of its own.
pub fn keep_picture(t: &Thing) {
    let What::Picture(p) = &t.what else { return };
    let file = pins().join(format!("{}.png", t.id));
    if t.pinned { let _ = crate::store::put(&file, p); } else { let _ = std::fs::remove_file(file); }
}

// The clipboard.

pub fn format(name: PCWSTR) -> u16 { unsafe { RegisterClipboardFormatW(name) as u16 } }

/// A copy of what lies in memory that Windows hands over.
pub unsafe fn bytes(from: HGLOBAL) -> Vec<u8> {
    let at = GlobalLock(from) as *const u8;
    if at.is_null() { return Vec::new() }
    let all = std::slice::from_raw_parts(at, GlobalSize(from)).to_vec();
    let _ = GlobalUnlock(from);
    all
}

pub unsafe fn global(from: &[u8]) -> Result<HGLOBAL> {
    let g = GlobalAlloc(GMEM_MOVEABLE, from.len().max(1))?;
    let at = GlobalLock(g) as *mut u8;
    if at.is_null() { return Err(E_FAIL.into()) }
    std::ptr::copy_nonoverlapping(from.as_ptr(), at, from.len());
    let _ = GlobalUnlock(g);
    Ok(g)
}

pub fn text_of(raw: &[u8]) -> String { String::from_utf16_lossy(&raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|c| *c != 0).collect::<Vec<_>>()) }

pub unsafe fn files_of(list: HDROP) -> Vec<String> {
    (0..DragQueryFileW(list, u32::MAX, None)).map(|i| {
        let mut name = vec![0u16; DragQueryFileW(list, i, None) as usize + 1];
        let n = DragQueryFileW(list, i, Some(&mut name)) as usize;
        String::from_utf16_lossy(&name[..n])
    }).filter(|n| !n.is_empty()).collect()
}

/// A picture from memory, which has no head of a file, as a file.
pub fn from_dib(dib: &[u8]) -> Result<Vec<u8>> {
    let n = |i: usize| dib.get(i..i + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
    let (head, bits, how, used) = (n(0), n(12) >> 16, n(16), n(32));
    if head < 40 || dib.len() < head as usize { return Err(E_FAIL.into()) }
    let table = if used > 0 { used * 4 } else if bits <= 8 { 4 << bits } else { 0 } + if how == 3 && head == 40 { 12 } else { 0 };
    let mut file = b"BM".to_vec();
    for v in [14 + dib.len() as u32, 0, 14 + head + table] { file.extend(v.to_le_bytes()) }
    file.extend(dib);
    // The fourth byte of these is mostly not said to be anything. Without a word about it, it is not seen.
    let (w, h, mut pixels) = crate::wall::load(crate::wall::From::Bytes(&file), u32::MAX)?;
    if pixels.chunks_exact(4).all(|p| p[3] == 0) { for p in pixels.chunks_exact_mut(4) { p[3] = 255 } }
    to_png(w, h, &pixels)
}

pub fn to_png(w: u32, h: u32, pixels: &[u8]) -> Result<Vec<u8>> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)?;
        let out = CreateStreamOnHGlobal(None, true)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromIStream(&out)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        let picture = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, pixels)?;
        frame.WriteSource(&picture, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut end = 0;
        out.Seek(0, STREAM_SEEK_END, Some(&mut end))?;
        let mut all = bytes(GetHGlobalFromStream(&out)?);
        all.truncate(end as usize);
        Ok(all)
    }
}

/// Clipboards of older programs only know pictures in this form.
pub fn to_dib(file: &[u8]) -> Result<Vec<u8>> {
    let (w, h, pixels) = crate::wall::load(crate::wall::From::Bytes(file), u32::MAX)?;
    let mut all = Vec::with_capacity(40 + pixels.len());
    for v in [40, w, h, 32 << 16 | 1, 0, w * h * 4, 0, 0, 0, 0] { all.extend(v.to_le_bytes()) }
    for line in pixels.chunks_exact(w as usize * 4).rev() { all.extend_from_slice(line) }
    Ok(all)
}

pub fn to_drop(files: &[String]) -> Vec<u8> {
    let mut all = Vec::new();
    for v in [20u32, 0, 0, 0, 1] { all.extend(v.to_le_bytes()) }
    for f in files { for c in wide(f) { all.extend(c.to_le_bytes()) } }
    all.extend([0, 0]);
    all
}

pub fn to_text(text: &str) -> Vec<u8> { wide(text).into_iter().flat_map(u16::to_le_bytes).collect() }

/// The number of the clipboard after something was put there from here.
static MINE: AtomicU32 = AtomicU32::new(0);

struct Open;
impl Open {
    /// Another program may still be busy with it.
    fn new(window: HWND) -> Option<Open> {
        for _ in 0..10 {
            if unsafe { OpenClipboard(window) }.is_ok() { return Some(Open) }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        None
    }
}
impl Drop for Open { fn drop(&mut self) { unsafe { let _ = CloseClipboard(); } } }

/// What was copied, unless its program says that nobody should keep it, as managers of passwords do.
pub fn read() -> Vec<What> {
    unsafe {
        if GetClipboardSequenceNumber() == MINE.load(Relaxed) { return Vec::new() }
        let there = |f: u16| IsClipboardFormatAvailable(f as u32).is_ok();
        if there(format(w!("ExcludeClipboardContentFromMonitorProcessing"))) || there(format(w!("Clipboard Viewer Ignore"))) { return Vec::new() }
        let Some(open) = Open::new(HWND::default()) else { return Vec::new() };
        let get = |f: u16| there(f).then(|| GetClipboardData(f as u32).ok()).flatten().map(|h| HGLOBAL(h.0));
        if get(format(w!("CanIncludeInClipboardHistory"))).is_some_and(|g| bytes(g).iter().take(4).all(|b| *b == 0)) { return Vec::new() }
        if let Some(g) = get(CF_HDROP.0) { return files_of(HDROP(g.0)).into_iter().take(MOST / 2).map(What::File).collect() }
        if let Some(what) = get(CF_UNICODETEXT.0).and_then(|g| said(text_of(&bytes(g)))) { return vec![what] }
        let picture = match get(format(w!("PNG"))).map(|g| bytes(g)).filter(|b| b.starts_with(b"\x89PNG")) { Some(p) => Some(Ok(p)), None => get(CF_DIB.0).map(|g| Err(bytes(g))) };
        // Others may want it while the picture is made smaller.
        drop(open);
        picture.and_then(|p| p.or_else(|dib| from_dib(&dib)).ok()).map(|p| vec![What::Picture(Arc::new(p))]).unwrap_or_default()
    }
}

/// Something was copied somewhere. A program may need a moment until all of it is there.
pub fn came() {
    crate::aside(|| {
        std::thread::sleep(std::time::Duration::from_millis(60));
        let new = read();
        if !new.is_empty() { send(Mail::Copied(new)) }
    });
}

/// Everything a program might ask for when it takes this.
pub fn forms(what: &What) -> Vec<(u16, Vec<u8>)> {
    match what {
        What::File(f) => vec![(CF_HDROP.0, to_drop(std::slice::from_ref(f)))],
        What::Text(t) | What::Link(t) => vec![(CF_UNICODETEXT.0, to_text(t))],
        What::Picture(p) => [Some((format(w!("PNG")), p.to_vec())), to_dib(p).ok().map(|d| (CF_DIB.0, d))].into_iter().flatten().collect(),
    }
}

/// Small pictures of these, by their keys.
pub fn thumbs(of: Vec<(String, What)>) {
    let mut files = Vec::new();
    for (key, what) in of {
        match what {
            What::Picture(p) => crate::aside(move || { let made = crate::wall::load(crate::wall::From::Bytes(&p), 300).ok(); send(Mail::Thumb(key, made)) }),
            What::File(f) => files.push(f),
            _ => {}
        }
    }
    if !files.is_empty() { crate::index::thumbs(files) }
}

/// Things to try it with, one on each line. Only used without a real screen.
pub fn pretend() -> Vec<What> {
    let text = std::fs::read_to_string(State::folder().join("clips.txt")).unwrap_or_default();
    text.lines().rev().filter_map(|l| if let Some(f) = l.strip_prefix("file:") { Some(What::File(f.into())) } else if let Some(f) = l.strip_prefix("picture:") { std::fs::read(f).ok().map(|b| What::Picture(Arc::new(b))) } else { said(l.replace("\\n", "\n")) }).collect()
}

/// Copies it again.
pub fn copy(window: HWND, what: &What) -> bool {
    if !pretended().is_empty() {
        let _ = std::fs::write(State::folder().join("opened.txt"), format!("copied {}", match what { What::File(x) | What::Text(x) | What::Link(x) => x.clone(), What::Picture(p) => format!("a picture of {} bytes", p.len()) }));
        return true;
    }
    put(window, what)
}

fn put(window: HWND, what: &What) -> bool {
    let forms = forms(what);
    let Some(_open) = Open::new(window) else { return false };
    unsafe {
        if EmptyClipboard().is_err() { return false }
        let done = forms.iter().filter(|(f, b)| global(b).and_then(|g| SetClipboardData(*f as u32, HANDLE(g.0))).is_ok()).count() > 0;
        drop(_open);
        MINE.store(GetClipboardSequenceNumber(), Relaxed);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> What { said(t.into()).unwrap() }

    #[test]
    fn pinned_pictures_outlive_the_settings() {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        let folder = std::env::temp_dir().join(format!("yugen-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let png = to_png(2, 1, &[9, 8, 7, 255, 1, 2, 3, 255]).unwrap();
        for (id, what) in [(5, &png[..]), (6, &png[..]), (7, &[0; 300]), (8, &png[..png.len() / 2])] { crate::store::put(&folder.join(format!("{id}.png")), what).unwrap() }
        let known = [Pin { picture: 5, ..Default::default() }, Pin { picture: 7, ..Default::default() }];
        let ids = |all: Vec<Thing>| { let mut n: Vec<u64> = all.iter().filter(|t| t.pinned).map(|t| t.id).collect(); n.sort(); n };
        // The settings were lost: every whole picture is pinned again, and nothing is thrown away.
        assert_eq!((ids(begin_in(&folder, &[], &[], false)), ids(begin_in(&folder, &known, &[], false))), (vec![5, 6], vec![5, 6]));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4);
        // As they were left: what they don't name goes.
        assert_eq!(ids(begin_in(&folder, &known, &[], true)), vec![5]);
        assert!(!folder.join("6.png").exists() && folder.join("5.png").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn links_are_told_from_text() {
        assert_eq!(text(" https://example.org/a "), What::Link("https://example.org/a".into()));
        assert!(matches!(text("see https://example.org"), What::Text(_)));
        assert_eq!((said("  \n".into()), text("a\n b  c")), (None, What::Text("a\n b  c".into())));
        assert_eq!(Thing::new(text("a\n b  c"), false).name(), "a b c");
        assert_eq!(Thing::new(What::Link("https://www.example.org/x/".into()), false).name(), "example.org/x");
    }

    #[test]
    fn the_newest_is_first_and_pins_stay() {
        let mut all = Vec::new();
        add(&mut all, vec![text("old")], false);
        all[0].pinned = true;
        for i in 0..60 { add(&mut all, vec![text(&format!("text {i}"))], false) }
        assert_eq!((all.len(), &all[0].what, &all.last().unwrap().what), (MOST + 1, &text("text 59"), &text("old")));
        // Copied again it comes to the front and is still pinned.
        add(&mut all, vec![text("old")], false);
        assert_eq!((all.len(), all[0].pinned, &all[0].what), (MOST + 1, true, &text("old")));
        add(&mut all, vec![What::File("C:\\a.txt".into()), What::File("C:\\b.txt".into())], true);
        assert_eq!((all[0].name(), all[1].name()), ("a.txt".into(), "b.txt".into()));
        let (pins, files) = lasting(&all);
        assert_eq!((pins.len(), pins[0].text.as_str(), files), (1, "old", vec!["C:\\a.txt".to_string(), "C:\\b.txt".into()]));
    }

    #[test]
    fn large_pictures_push_old_ones_out() {
        let mut all = Vec::new();
        for i in 0..4u8 { add(&mut all, vec![What::Picture(Arc::new(vec![i; 7 << 20]))], false) }
        assert_eq!(all.len(), 2);
        assert!(matches!(&all[0].what, What::Picture(p) if p[0] == 3));
    }

    #[test]
    fn pictures_go_there_and_back() {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        let pixels: Vec<u8> = (0..6u8).flat_map(|i| [i * 20, 200, 90, 255]).collect();
        let png = to_png(3, 2, &pixels).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        let again = from_dib(&to_dib(&png).unwrap()).unwrap();
        assert_eq!(crate::wall::load(crate::wall::From::Bytes(&again), 99).unwrap(), (3, 2, pixels));
        // As many programs give it: 24 bits, nothing about the rest.
        let mut plain = Vec::new();
        for v in [40u32, 2, 1, 24 << 16 | 1, 0, 0, 0, 0, 0, 0] { plain.extend(v.to_le_bytes()) }
        plain.extend([1, 2, 3, 4, 5, 6, 0, 0]);
        assert_eq!(crate::wall::load(crate::wall::From::Bytes(&from_dib(&plain).unwrap()), 99).unwrap().2, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    /// Changes the clipboard, so it only runs in a window station of its own: tools of the project start it there.
    #[test]
    #[ignore]
    fn the_clipboard_is_read_and_written() {
        if std::env::var("SERENITY_ALONE").is_err() { return }
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            use windows::Win32::UI::WindowsAndMessaging::*;
            let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();
            let png = Arc::new(to_png(2, 1, &[9, 8, 7, 255, 1, 2, 3, 255]).unwrap());
            for what in [text("Grüße\r\nzwei"), text("https://example.org"), What::File("C:\\Windows\\win.ini".into()), What::Picture(png)] {
                assert!(put(window, &what));
                // What comes from here is no news.
                assert_eq!(read(), []);
                MINE.store(0, Relaxed);
                assert_eq!(read(), [what]);
            }
            // As a manager of passwords does it.
            for (name, value) in [(w!("ExcludeClipboardContentFromMonitorProcessing"), [1u8, 0, 0, 0]), (w!("CanIncludeInClipboardHistory"), [0; 4])] {
                assert!(put(window, &text("secret")));
                let open = Open::new(window).unwrap();
                SetClipboardData(format(name) as u32, HANDLE(global(&value).unwrap().0)).unwrap();
                drop(open);
                MINE.store(0, Relaxed);
                assert_eq!(read(), []);
            }
        }
    }
}
