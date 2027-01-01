//! Reads the wallpaper as Windows shows it, and makes glass and an accent from it. The sums are those of `Frost.kt` in serenity-kit.

use crate::geo::{rect, Rect};
use crate::gpu::{pcw, rgb, wide, Color, Gpu};
use crate::store::{Glass, Look};
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{GENERIC_READ, HWND, RECT};
use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HDC};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, GetWindowRect, IsWindowVisible};
use windows::Win32::Graphics::{Direct3D11::ID3D11ShaderResourceView, Imaging::*};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper, DESKTOP_WALLPAPER_POSITION, DWPOS_CENTER, DWPOS_FIT, DWPOS_FILL, DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE};

const SHRINK: usize = 10;
/// How light glass may be on average, and where it begins to hold back bright parts.
const GLASS: f32 = 0.42;
const BRIGHT: f32 = 0.46;
const HUES: usize = 36;
const NEUTRAL: u32 = 0xB9C7DC;

/// What glass is made from, ready to be drawn. [area] is where the picture lies on the screen, in pixels.
pub struct Scene {
    pub area: Rect,
    pub clear: Option<ID3D11ShaderResourceView>,
    pub frost: Option<ID3D11ShaderResourceView>,
    pub accent: Color,
    /// The accent of the wallpaper, even while another one is chosen.
    pub natural: Color,
    pub dim: f32,
    pub look: Look,
}

impl Scene {
    pub fn empty(look: Look) -> Scene { Scene { area: rect(0.0, 0.0, 1.0, 1.0), clear: None, frost: None, accent: rgb(crate::store::PURPLE, 1.0), natural: rgb(crate::store::PURPLE, 1.0), dim: 1.0, look } }

    pub fn new(gpu: &Gpu, raw: &Raw, look: Look) -> Result<Scene> {
        let clear = if raw.pixels.is_empty() { None } else { Some(gpu.picture(raw.cw as u32, raw.ch as u32, &raw.pixels)?) };
        Ok(Scene::of(raw, clear, gpu.picture(raw.fw as u32, raw.fh as u32, &raw.frost)?, look))
    }

    /// For what lies behind a pane and is another picture all the time. The memory of the one from [before] is used again.
    pub fn next(gpu: &Gpu, raw: &Raw, look: Look, before: Option<Scene>) -> Result<Scene> {
        let (clear, frost) = before.map_or((None, None), |b| (b.clear, b.frost));
        let clear = if raw.pixels.is_empty() { None } else { Some(gpu.moving_picture(clear, raw.cw as u32, raw.ch as u32, &raw.pixels)?) };
        Ok(Scene::of(raw, clear, gpu.moving_picture(frost, raw.fw as u32, raw.fh as u32, &raw.frost)?, look))
    }

    fn of(raw: &Raw, clear: Option<ID3D11ShaderResourceView>, frost: ID3D11ShaderResourceView, look: Look) -> Scene {
        let mut scene = Scene {
            area: rect(raw.x as f32, raw.y as f32, raw.w as f32, raw.h as f32),
            clear,
            frost: Some(frost),
            accent: raw.accent,
            natural: raw.accent,
            dim: raw.dim,
            look: Look::default(),
        };
        scene.set(look);
        scene
    }

    /// Everything of a look that needs no new pictures.
    pub fn set(&mut self, look: Look) {
        self.accent = look.accent.map_or(self.natural, |c| rgb(c, 1.0));
        self.look = look;
    }
}

/// The wallpaper of all screens as pixels in memory: blue, green, red and one unused byte.
pub struct Raw {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
    /// What clear glass shows, smaller where it is blurred. Empty when there is no clear glass.
    pub pixels: Vec<u8>,
    pub cw: usize,
    pub ch: usize,
    pub fw: usize,
    pub fh: usize,
    pub frost: Vec<u8>,
    pub accent: Color,
    pub dim: f32,
    /// A quarter of its size, and still sharp. Empty for what is not the wallpaper.
    pub tiny: (usize, usize, Vec<u8>),
}

fn text(from: windows::core::PWSTR) -> String {
    unsafe {
        let s = from.to_string().unwrap_or_default();
        CoTaskMemFree(Some(from.0 as *const _));
        s
    }
}

/// The copy that Windows keeps of the wallpaper it shows.
pub fn kept() -> String { format!("{}\\Microsoft\\Windows\\Themes\\TranscodedWallpaper", std::env::var("APPDATA").unwrap_or_default()) }

/// Another picture instead of the wallpaper, while trying things out.
pub static INSTEAD: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// One picture as if it were the wallpaper of a screen of this size.
pub fn picture(file: &str, w: i32, h: i32, look: &Look) -> Option<Raw> {
    let all = RECT { left: 0, top: 0, right: w, bottom: h };
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    lay(file, all, all, all, DWPOS_FILL, &mut pixels, w as usize).ok()?;
    Some(made(all, pixels, look, true))
}

/// The same with a picture that was read already. It fills the screen, and what is too much is cut off.
pub fn filled((pw, ph, from): &crate::index::Picture, w: i32, h: i32, look: &Look) -> (Raw, crate::index::Picture) {
    let (pw, ph, wide, high) = (*pw as usize, *ph as usize, w.max(1) as usize, h.max(1) as usize);
    let by = (pw as f32 / wide as f32).min(ph as f32 / high as f32);
    let (left, top) = ((pw as f32 - wide as f32 * by) / 2.0, (ph as f32 - high as f32 * by) / 2.0);
    let spot = |n: usize, from: f32, most: usize| { let at = ((n as f32 + 0.5) * by + from - 0.5).clamp(0.0, most as f32 - 1.0); (at as usize, (at as usize + 1).min(most - 1), at.fract()) };
    let mut pixels = Vec::with_capacity(wide * high * 4);
    for y in 0..high {
        let (y0, y1, fy) = spot(y, top, ph);
        for x in 0..wide {
            let (x0, x1, fx) = spot(x, left, pw);
            for c in 0..4 {
                let at = |x: usize, y: usize| from[(y * pw + x) * 4 + c] as f32;
                let (a, b) = (at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx, at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx);
                pixels.push((a + (b - a) * fy).round() as u8);
            }
        }
    }
    (made(RECT { left: 0, top: 0, right: w, bottom: h }, pixels.clone(), look, true), (wide as u32, high as u32, pixels))
}

/// Takes a while, so not for the thread that draws. [all] is the area of all screens together, [clear] whether there is any clear glass.
pub fn read(all: RECT, look: &Look, clear: bool) -> Raw { made(all, paper(all, None), look, clear) }

/// The wallpaper on all screens as Windows shows it, or [other] as if it were that.
pub fn paper(all: RECT, other: Option<&str>) -> Vec<u8> {
    let (w, h) = ((all.right - all.left).max(1) as usize, (all.bottom - all.top).max(1) as usize);
    let mut pixels = vec![0u8; w * h * 4];
    unsafe {
        if let Ok(shell) = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) {
            let back = shell.GetBackgroundColor().map(|c| c.0).unwrap_or(0);
            for p in pixels.chunks_exact_mut(4) { p.copy_from_slice(&[(back >> 16) as u8, (back >> 8) as u8, back as u8, 255]) }
            let position = shell.GetPosition().unwrap_or(DESKTOP_WALLPAPER_POSITION(4));
            for i in 0..shell.GetMonitorDevicePathCount().unwrap_or(0) {
                let Ok(id) = shell.GetMonitorDevicePathAt(i).map(text) else { continue };
                let id = wide(&id);
                // Screens that are switched off have no place.
                let Ok(place) = shell.GetMonitorRECT(pcw(&id)) else { continue };
                if place.right <= place.left { continue }
                let file = other.map_or_else(|| shell.GetWallpaper(pcw(&id)).map(text).unwrap_or_default(), str::to_string);
                // Without a picture there is only the plain colour.
                if file.is_empty() { continue }
                for file in [file, if other.is_none() { kept() } else { String::new() }] {
                    if lay(&file, place, if position == DWPOS_SPAN { all } else { place }, all, position, &mut pixels, w).is_ok() { break }
                }
            }
        }
    }
    let instead = other.map(str::to_string).or_else(|| INSTEAD.lock().unwrap().clone());
    for s in crate::pretended() { let _ = lay(&instead.clone().or(std::env::var("SERENITY_WALL").ok()).unwrap_or(kept()), s.area, s.area, all, DWPOS_FILL, &mut pixels, w); }
    pixels
}

/// What another window shows, even where others lie over it. [all] is the part of the screen that is asked for.
pub fn photo(window: HWND, all: RECT) -> Option<Vec<u8>> {
    #[link(name = "user32")]
    extern "system" { fn PrintWindow(window: HWND, on: HDC, how: u32) -> i32; }
    let (w, h) = ((all.right - all.left).max(1), (all.bottom - all.top).max(1));
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(window, &mut r).ok()?;
        if r.left > all.left || r.top > all.top || r.right < all.right || r.bottom < all.bottom { return None }
        let (rw, rh) = (r.right - r.left, r.bottom - r.top);
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: rw, biHeight: -rh, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let Ok(map) = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) else { let _ = DeleteDC(dc); return None };
        let old = SelectObject(dc, map);
        // 2 asks for what the graphics chip has drawn as well.
        let done = PrintWindow(window, dc, 2) != 0;
        let _ = GdiFlush();
        let pixels = done.then(|| {
            let all_of = std::slice::from_raw_parts(bits as *const u8, rw as usize * rh as usize * 4);
            let mut out = Vec::with_capacity(w as usize * h as usize * 4);
            for y in 0..h as usize { let from = ((y + (all.top - r.top) as usize) * rw as usize + (all.left - r.left) as usize) * 4; out.extend_from_slice(&all_of[from..from + w as usize * 4]) }
            for p in out.chunks_exact_mut(4) { p[3] = 255 }
            out
        });
        SelectObject(dc, old);
        let _ = (DeleteObject(map), DeleteDC(dc));
        pixels
    }
}

fn icon_list() -> Option<(HWND, HWND)> {
    unsafe {
        let top = FindWindowW(windows::core::w!("Progman"), None).ok()?;
        let view = FindWindowExW(top, None, windows::core::w!("SHELLDLL_DefView"), None).ok()?;
        Some((top, FindWindowExW(view, None, windows::core::w!("SysListView32"), None).ok()?))
    }
}

/// The desktop of Windows with its icons.
pub fn desktop(all: RECT) -> Option<Vec<u8>> { photo(unsafe { FindWindowW(windows::core::w!("Progman"), None) }.ok()?, all) }
pub fn has_icons() -> bool { icon_list().is_some_and(|l| unsafe { IsWindowVisible(l.1) }.as_bool()) }

pub fn made(all: RECT, pixels: Vec<u8>, look: &Look, clear: bool) -> Raw {
    let (w, h) = ((all.right - all.left).max(1) as usize, (all.bottom - all.top).max(1) as usize);
    let raw = frost(&pixels, w, h, look.blur);
    let (mut two, mut four) = (Vec::new(), Vec::new());
    let (hw, hh) = halve(&pixels, w, h, &mut two);
    let (tw, th) = halve(&two, hw, hh, &mut four);
    let (cw, ch, pixels) = if !clear { (0, 0, Vec::new()) } else if look.haze > 0.01 { haze(&pixels, w, h, look.haze) } else { (w, h, pixels) };
    Raw { x: all.left, y: all.top, w, h, pixels, cw, ch, fw: raw.0, fh: raw.1, frost: raw.2, accent: raw.3, dim: raw.4, tiny: (tw, th, four) }
}

/// How far hazy glass blurs, in pixels, and how much smaller its picture may be for that.
pub fn reach(by: f32) -> f32 { 1.5 + 32.0 * by.powf(1.6) }
pub fn coarse(by: f32) -> u32 { ((reach(by) / 1.5) as u32).clamp(2, 8) }

/// The size of the picture that frost is made from.
pub fn small(w: usize, h: usize) -> (usize, usize) { ((w / SHRINK).max(1), (h / SHRINK).max(1)) }

/// A part of the screen with whatever is there, ready for glass.
pub fn behind(a: RECT, pixels: &[u8], look: &Look) -> Raw {
    let (w, h) = ((a.right - a.left).max(1) as usize, (a.bottom - a.top).max(1) as usize);
    let f = frost(pixels, w, h, look.blur);
    let (cw, ch, pixels) = if look.glass != Glass::Liquid { (0, 0, Vec::new()) } else if look.haze > 0.01 { haze(pixels, w, h, look.haze) } else {
        let mut copy = SPARE.lock().unwrap().pop().unwrap_or_default();
        copy.clear();
        copy.extend_from_slice(pixels);
        (w, h, copy)
    };
    Raw { x: a.left, y: a.top, w, h, pixels, cw, ch, fw: f.0, fh: f.1, frost: f.2, accent: f.3, dim: f.4, tiny: Default::default() }
}

/// Memory of pictures that were used, for the next ones. Many times a second it is quicker than asking Windows for more.
static SPARE: std::sync::Mutex<Vec<Vec<u8>>> = std::sync::Mutex::new(Vec::new());
pub fn used(raw: Raw) { let mut spare = SPARE.lock().unwrap(); if spare.len() < 2 && !raw.pixels.is_empty() { spare.push(raw.pixels) } }
pub fn no_spare() { SPARE.lock().unwrap().clear() }

/// The same from a picture of half the size, for a whole desktop that moves.
pub fn behind_half(a: RECT, pixels: Vec<u8>, w: usize, h: usize, look: &Look) -> Raw {
    let f = frost(&pixels, w, h, look.blur);
    let far = if look.haze > 0.01 { reach(look.haze) / 2.0 } else { 0.0 };
    // Half the size is a little out of focus already.
    let (cw, ch, pixels) = if look.glass != Glass::Liquid { (0, 0, Vec::new()) } else if far < 2.2 { (w, h, pixels) } else { hazed(&pixels, w, h, far, ((far / 1.5) as usize).clamp(2, 8)) };
    Raw { x: a.left, y: a.top, w: (a.right - a.left) as usize, h: (a.bottom - a.top) as usize, pixels, cw, ch, fw: f.0, fh: f.1, frost: f.2, accent: f.3, dim: f.4, tiny: Default::default() }
}

/// Four pixels become one.
pub fn halve(from: &[u8], w: usize, h: usize, to: &mut Vec<u8>) -> (usize, usize) {
    let (hw, hh) = (w / 2, h / 2);
    to.clear();
    to.reserve(hw * hh * 4);
    for y in 0..hh {
        let (a, b) = (&from[y * 2 * w * 4..][..hw * 8], &from[(y * 2 + 1) * w * 4..][..hw * 8]);
        for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
            let mix = |i: usize| ((a[i] as u16 + a[i + 4] as u16 + b[i] as u16 + b[i + 4] as u16 + 2) >> 2) as u8;
            to.extend_from_slice(&[mix(0), mix(1), mix(2), 255]);
        }
    }
    (hw, hh)
}

/// The wallpaper a little out of focus. A blurred picture has no small details, so it can be smaller too.
fn haze(pixels: &[u8], w: usize, h: usize, by: f32) -> (usize, usize, Vec<u8>) { hazed(pixels, w, h, reach(by), coarse(by) as usize) }

fn hazed(pixels: &[u8], w: usize, h: usize, far: f32, k: usize) -> (usize, usize, Vec<u8>) {
    let (cw, ch) = ((w / k).max(1), (h / k).max(1));
    let radius = (((4.0 * (far / k as f32).powi(2) + 1.0).sqrt() - 1.0) / 2.0).round().max(1.0) as usize;
    // With a side that is known beforehand, several squares are worked out at once.
    let mut values = match k { 2 => squares(pixels, w, h, 2), 3 => squares(pixels, w, h, 3), 4 => squares(pixels, w, h, 4), _ => squares(pixels, w, h, k) };
    for _ in 0..3 { blur(&mut values, cw, radius) }
    let mut out = vec![255u8; cw * ch * 4];
    // The fourth is that of the picture, which means nothing there.
    // Safe because the middle of bytes is never more than a byte. Rust would look at each number otherwise, which takes longest of all.
    for (to, v) in out.iter_mut().zip(values.as_flattened()) { *to = unsafe { (*v + 0.5).to_int_unchecked::<i32>() } as u8 }
    for p in out.chunks_exact_mut(4) { p[3] = 255 }
    (cw, ch, out)
}

/// The middle of each square of [k] by [k] pixels. The lines are added up first, all of a line at once.
#[inline(always)]
fn squares(pixels: &[u8], w: usize, h: usize, k: usize) -> Vec<[f32; 4]> {
    let (cw, ch) = ((w / k).max(1), (h / k).max(1));
    // Only a picture smaller than one such square has fewer pixels than are asked for.
    let k_wide = k.min(w);
    let part = 1.0 / (k_wide * k) as f32;
    let mut values = Vec::with_capacity(cw * ch);
    let (mut sums, mut lights) = (vec![0u16; cw * k_wide * 4], vec![[0f32; 4]; cw * k_wide]);
    for y in 0..ch {
        sums.fill(0);
        for yy in y * k..(y + 1) * k { for (sum, p) in sums.iter_mut().zip(&pixels[yy.min(h - 1) * w * 4..]) { *sum += *p as u16 } }
        for (to, sum) in lights.as_flattened_mut().iter_mut().zip(&sums) { *to = *sum as f32 * part }
        values.extend(lights.chunks_exact(k_wide).map(|s| { let mut sum = s[0]; for p in &s[1..] { for c in 0..4 { sum[c] += p[c] } } sum }));
    }
    values
}

/// Whether [now] needs other pictures than [before].
pub fn differs(now: &Look, before: &Look) -> bool { (now.haze, now.blur) != (before.haze, before.blur) || (now.glass == Glass::Liquid) != (before.glass == Glass::Liquid) }

/// Puts one picture where Windows would. [over] is what it is fitted to, [place] the screen it is cut to.
fn lay(file: &str, place: RECT, over: RECT, all: RECT, position: DESKTOP_WALLPAPER_POSITION, pixels: &mut [u8], w: usize) -> Result<()> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)?;
        let name = wide(file);
        let frame = wic.CreateDecoderFromFilename(PCWSTR(name.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut pw, mut ph) = (0, 0);
        frame.GetSize(&mut pw, &mut ph)?;
        let (ow, oh) = ((over.right - over.left) as f32, (over.bottom - over.top) as f32);
        let (sx, sy) = scale(position, pw as f32, ph as f32, ow, oh);
        let (nw, nh) = (((pw as f32 * sx).round() as u32).max(1), ((ph as f32 * sy).round() as u32).max(1));
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, nw, nh, if nw < pw { WICBitmapInterpolationModeFant } else { WICBitmapInterpolationModeCubic })?;
        let plain = wic.CreateFormatConverter()?;
        plain.Initialize(&scaler, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let tiled = position == DWPOS_TILE;
        let (left, top) = if tiled { (over.left, over.top) } else { (over.left + (ow as i32 - nw as i32).div_euclid(2), over.top + (oh as i32 - nh as i32).div_euclid(2)) };
        let mut ty = top;
        loop {
            let mut tx = left;
            loop {
                let (x0, y0) = (tx.max(place.left).max(all.left), ty.max(place.top).max(all.top));
                let (x1, y1) = ((tx + nw as i32).min(place.right).min(all.right), (ty + nh as i32).min(place.bottom).min(all.bottom));
                if x1 > x0 && y1 > y0 {
                    let from = WICRect { X: x0 - tx, Y: y0 - ty, Width: x1 - x0, Height: y1 - y0 };
                    let start = ((y0 - all.top) as usize * w + (x0 - all.left) as usize) * 4;
                    let end = start + ((y1 - y0 - 1) as usize * w + (x1 - x0) as usize) * 4;
                    plain.CopyPixels(&from, w as u32 * 4, &mut pixels[start..end])?;
                }
                tx += nw as i32;
                if !tiled || tx >= place.right { break }
            }
            ty += nh as i32;
            if !tiled || ty >= place.bottom { break }
        }
        Ok(())
    }
}

pub enum From<'a> { File(&'a str), Bytes(&'a [u8]) }

/// Any picture, turned upright and not larger than [most] on its longer side.
pub fn load(from: From, most: u32) -> Result<crate::index::Picture> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)?;
        let frame = match from {
            From::File(name) => wic.CreateDecoderFromFilename(PCWSTR(wide(name).as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?,
            From::Bytes(bytes) => { let s = wic.CreateStream()?; s.InitializeFromMemory(bytes)?; wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnLoad)? }
        }.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let by = (most as f32 / w.max(h).max(1) as f32).min(1.0);
        let (w, h) = (((w as f32 * by).round() as u32).max(1), ((h as f32 * by).round() as u32).max(1));
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let plain = wic.CreateFormatConverter()?;
        plain.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        // Cameras save which way they were held.
        let turn = (|| -> Result<u16> {
            let mut value = windows::core::PROPVARIANT::default();
            frame.GetMetadataQueryReader()?.GetMetadataByName(windows::core::w!("/app1/ifd/{ushort=274}"), &mut value)?;
            u16::try_from(&value)
        })().unwrap_or(1);
        let turn = match turn { 3 => WICBitmapTransformRotate180, 6 => WICBitmapTransformRotate90, 8 => WICBitmapTransformRotate270, _ => WICBitmapTransformRotate0 };
        // Turning needs all of it in memory, or it reads every column anew.
        let all = wic.CreateBitmapFromSource(&plain, WICBitmapCacheOnLoad)?;
        let turned = wic.CreateBitmapFlipRotator()?;
        turned.Initialize(&all, turn)?;
        let (mut w, mut h) = (0, 0);
        turned.GetSize(&mut w, &mut h)?;
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        turned.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        Ok((w, h, pixels))
    }
}

fn scale(position: DESKTOP_WALLPAPER_POSITION, pw: f32, ph: f32, w: f32, h: f32) -> (f32, f32) {
    match position {
        DWPOS_CENTER | DWPOS_TILE => (1.0, 1.0),
        DWPOS_STRETCH => (w / pw, h / ph),
        DWPOS_FIT => ((w / pw).min(h / ph), (w / pw).min(h / ph)),
        _ => ((w / pw).max(h / ph), (w / pw).max(h / ph)),
    }
}

#[inline(always)]
fn light(p: &[u8]) -> f32 {
    // Taken apart from one number, so that several pixels can be worked out at once.
    let all = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
    let part = |by: u32| (all >> by & 255) as i32 as f32;
    (0.299 * part(16) + 0.587 * part(8) + 0.114 * part(0)) / 255.0
}

type Frost = (usize, usize, Vec<u8>, Color, f32);

/// A small blurred copy, the accent, and how much clear glass is darkened.
fn frost(pixels: &[u8], w: usize, h: usize, by: f32) -> Frost {
    let (fw, fh) = self::small(w, h);
    let mut small = vec![0u8; fw * fh * 4];
    // How bright each pixel of every other line is. All of a line at once is much quicker than one by one.
    let mut lights: Vec<f32> = Vec::new();
    for y in 0..fh {
        let (y0, y1) = (y * h / fh, ((y + 1) * h / fh).max(y * h / fh + 1));
        lights.clear();
        for yy in (y0..y1).step_by(2) { lights.extend(pixels[yy * w * 4..][..w * 4].chunks_exact(4).map(light)) }
        for x in 0..fw {
            let (x0, x1) = (x * w / fw, ((x + 1) * w / fw).max(x * w / fw + 1));
            let mut sum = [0u32; 4];
            for yy in y0..y1 { for p in pixels[(yy * w + x0) * 4..(yy * w + x1) * 4].chunks_exact(4) { for c in 0..4 { sum[c] += p[c] as u32 } } }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            let to = &mut small[(y * fw + x) * 4..][..4];
            for c in 0..3 { to[c] = (sum[c] / n) as u8 }
            // How far the light of each pixel is from the light around it. Every other line is enough.
            let middle = light(to);
            let (mut far, mut count) = (0.0, 0.0);
            for line in lights.chunks_exact(w) { for l in &line[x0..x1] { far += (l - middle).abs() } count += (x1 - x0) as f32 }
            to[3] = (far / count * 255.0).min(255.0) as u8;
        }
    }
    let s = soft(small, fw, fh, by);
    (fw, fh, s.pixels, s.accent, s.dim)
}

/// Frost, and what else is known about a picture once it is made.
pub struct Soft { pub w: usize, pub h: usize, pub pixels: Vec<u8>, pub accent: Color, pub dim: f32, /** The same as it is on the screen. */ pub plain: Vec<u8> }

/// Makes frost of a small picture whose alpha says how busy it is there.
pub fn soft(mut small: Vec<u8>, fw: usize, fh: usize, by: f32) -> Soft {
    let mut busy: Vec<[f32; 1]> = small.chunks_exact(4).map(|p| [p[3] as f32]).collect();
    let average = small.chunks_exact(4).map(light).sum::<f32>() / (fw * fh) as f32;
    let (accent, plain) = (accent(&small), small.clone());
    let most = if average > GLASS { GLASS / average } else { 2.2 };
    soften(&mut small, fw, fh, (3.0 + 33.0 * by * by).round() as usize, most);
    for _ in 0..2 { blur(&mut busy, fw, 5) }
    for (p, b) in small.chunks_exact_mut(4).zip(&busy) { p[3] = b[0].min(255.0) as u8 }
    Soft { w: fw, h: fh, pixels: small, accent, dim: most.min(1.0), plain }
}

fn accent(pixels: &[u8]) -> Color {
    let count = (pixels.len() / 4) as f32;
    let mut strength = [0f32; HUES];
    let (mut vivid, mut all) = (0f32, 0f32);
    for p in pixels.chunks_exact(4) {
        let (b, g, r) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
        let most = r.max(g).max(b);
        let chroma = most - r.min(g).min(b);
        all += chroma;
        if chroma < 0.06 { continue }
        if chroma > 0.22 { vivid += 1.0 }
        let hue = if most == r { ((g - b) / chroma).rem_euclid(6.0) } else if most == g { (b - r) / chroma + 2.0 } else { (r - g) / chroma + 4.0 };
        strength[(hue / 6.0 * HUES as f32) as usize % HUES] += chroma * chroma;
    }
    // A small bright spot in a grey picture is enough, and so is a light tint over all of it. Less than that is grey.
    if vivid < count * 0.008 && all / count < 0.075 { return rgb(NEUTRAL, 1.0) }
    let near = |i: usize, by: usize| strength[(i + by) % HUES];
    let around = |i: usize| near(i, HUES - 1) + near(i, 0) + near(i, 1);
    let best = (0..HUES).max_by(|a, b| around(*a).total_cmp(&around(*b))).unwrap_or(0);
    let hue = (best as f32 + 0.5 + (near(best, 1) - near(best, HUES - 1)) / around(best).max(1e-6)) * 360.0 / HUES as f32;
    hsl(hue.rem_euclid(360.0), if vivid > count * 0.05 { 0.85 } else { 0.65 }, 0.58)
}

pub fn hsl(h: f32, s: f32, l: f32) -> Color {
    let a = s * l.min(1.0 - l);
    let part = |n: f32| { let k = (n + h / 30.0) % 12.0; l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0) };
    Color { r: part(0.0), g: part(8.0), b: part(4.0), a: 1.0 }
}

/// Three box blurs look like a real one, and share [reach] between them. Then dark pictures are lifted so the glass can glow.
fn soften(pixels: &mut [u8], w: usize, h: usize, reach: usize, most: f32) {
    let mut values: Vec<[f32; 4]> = pixels.chunks_exact(4).map(|p| [p[0] as f32, p[1] as f32, p[2] as f32, 0.0]).collect();
    for i in 0..3 { blur(&mut values, w, (reach + i) / 3) }
    let mut lights: Vec<f32> = values.iter().map(|v| v[0].max(v[1]).max(v[2])).collect();
    let at = (lights.len() as f32 * 0.95) as usize;
    let lift = (165.0 / lights.select_nth_unstable_by(at, f32::total_cmp).1.max(1.0)).clamp(most.min(1.0), most);
    debug_assert_eq!(values.len(), w * h);
    for (v, p) in values.iter().zip(pixels.chunks_exact_mut(4)) {
        let bright = (0.299 * v[2] + 0.587 * v[1] + 0.114 * v[0]) * lift / 255.0;
        let held = if bright > BRIGHT { lift * (BRIGHT + (bright - BRIGHT) * 0.3) / bright } else { lift };
        for c in 0..3 { p[c] = (v[c] * held).min(255.0) as u8 }
        p[3] = 255;
    }
}

/// Along the lines and then across them. The sum of the pixels around only takes one in and lets one go at each step, for all [N]
/// colours at once, and across the lines for a whole line at once.
fn blur<const N: usize>(values: &mut [[f32; N]], w: usize, radius: usize) {
    let (h, part) = (values.len() / w, 1.0 / (2 * radius + 1) as f32);
    let mut line = vec![[0f32; N]; w];
    for row in values.chunks_exact_mut(w) {
        line.copy_from_slice(row);
        // So few neighbours are quicker added up anew, for many pixels at once.
        if radius == 1 && w > 2 {
            third(row[1..w - 1].as_flattened_mut(), line.as_flattened(), line[1..].as_flattened(), line[2..].as_flattened());
            for (at, a, b) in [(0, 0, 1), (w - 1, w - 1, w - 2)] { for c in 0..N { row[at][c] = (line[a][c] * 2.0 + line[b][c]) * part } }
            continue;
        }
        let mut sum = [0f32; N];
        for i in 0..=2 * radius { let v = line[i.saturating_sub(radius).min(w - 1)]; for c in 0..N { sum[c] += v[c] } }
        let mut step = |to: &mut [f32; N], comes: &[f32; N], goes: &[f32; N]| for c in 0..N { to[c] = sum[c] * part; sum[c] += comes[c] - goes[c] };
        // Only at the ends of the line there is anything to watch out for.
        let from = radius.min(w);
        let to = w.saturating_sub(radius + 1).max(from);
        for i in 0..from { step(&mut row[i], &line[(i + radius + 1).min(w - 1)], &line[0]) }
        for ((to, comes), goes) in row[from..to].iter_mut().zip(&line[(from + radius + 1).min(w)..]).zip(&line[..]) { step(to, comes, goes) }
        for i in to..w { step(&mut row[i], &line[w - 1], &line[i.saturating_sub(radius)]) }
    }
    if radius == 1 && h > 1 {
        // Of what is written over, only the line above is needed again.
        let mut above = values[..w].to_vec();
        for y in 0..h {
            let (now, below) = values[y * w..].split_at_mut(w);
            line.copy_from_slice(now);
            third(now.as_flattened_mut(), above.as_flattened(), line.as_flattened(), if y + 1 < h { below[..w].as_flattened() } else { line.as_flattened() });
            std::mem::swap(&mut above, &mut line);
        }
        return;
    }
    let before = values.to_vec();
    let row = |y: usize| before[y.min(h - 1) * w..][..w].as_flattened();
    let mut sums = vec![0f32; w * N];
    for i in 0..=2 * radius { for (s, v) in sums.iter_mut().zip(row(i.saturating_sub(radius))) { *s += v } }
    for (y, to) in values.chunks_exact_mut(w).enumerate() {
        for (((to, sum), comes), goes) in to.as_flattened_mut().iter_mut().zip(&mut sums).zip(row(y + radius + 1)).zip(row(y.saturating_sub(radius))) { *to = *sum * part; *sum += comes - goes }
    }
}

/// What lies in the middle of three. All of them are cut to one length first, so the compiler can take several numbers at once.
fn third(to: &mut [f32], a: &[f32], b: &[f32], c: &[f32]) {
    let n = to.len();
    let (a, b, c) = (&a[..n], &b[..n], &c[..n]);
    for i in 0..n { to[i] = (a[i] + b[i] + c[i]) * (1.0 / 3.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same said as simply as possible.
    fn blur_slowly(values: &mut [f32], lines: usize, length: usize, step: usize, next: usize, radius: usize) {
        for n in 0..lines {
            let line: Vec<f32> = (0..length).map(|i| values[n * next + i * step]).collect();
            for i in 0..length {
                let sum: f32 = (0..=2 * radius).map(|k| line[(i + k).saturating_sub(radius).min(length - 1)]).sum();
                values[n * next + i * step] = sum / (2 * radius + 1) as f32;
            }
        }
    }

    #[test]
    fn quick_haze_is_the_same_haze() {
        for (w, h) in [(61, 38), (200, 9), (5, 40), (1, 1), (3, 2), (8, 8)] {
            let pixels: Vec<u8> = (0..w * h * 4).map(|i| (i * 7919 % 256) as u8).collect();
            for by in [0.02, 0.06, 0.3, 0.6, 1.0] {
                let (k, far) = (coarse(by) as usize, reach(by));
                let (cw, ch, quick) = hazed(&pixels, w, h, far, k);
                assert_eq!((cw, ch, quick.len()), ((w / k).max(1), (h / k).max(1), cw * ch * 4));
                let radius = (((4.0 * (far / k as f32).powi(2) + 1.0).sqrt() - 1.0) / 2.0).round().max(1.0) as usize;
                for c in 0..3 {
                    let mut slow: Vec<f32> = (0..cw * ch).map(|i| {
                        let all: Vec<f32> = (0..k * k).map(|n| (i % cw * k + n % k, i / cw * k + n / k)).filter(|p| p.0 < w).map(|(x, y)| pixels[(y.min(h - 1) * w + x) * 4 + c] as f32).collect();
                        all.iter().sum::<f32>() / all.len() as f32
                    }).collect();
                    for _ in 0..3 { blur_slowly(&mut slow, ch, cw, 1, cw, radius); blur_slowly(&mut slow, cw, ch, cw, 1, radius) }
                    assert!(slow.iter().zip(quick.chunks_exact(4)).all(|(s, q)| (s - q[c] as f32).abs() < 0.51 && q[3] == 255), "{w} {h} {by} {c}");
                }
            }
        }
    }

    #[test]
    #[ignore = "only says how long it takes"]
    fn how_quick_haze_is() {
        let pixels: Vec<u8> = (0..1920 * 160 * 4).map(|i| (i * 7919 % 256) as u8).collect();
        // The quickest of many, because the computer has other things to do as well.
        let time = |what: &str, f: &mut dyn FnMut()| println!("{what}: {:.2} ms", (0..200).map(|_| { let start = std::time::Instant::now(); f(); start.elapsed() }).min().unwrap().as_secs_f32() * 1e3);
        for by in [0.06, 0.3, 1.0] { time(&format!("haze {by}"), &mut || { std::hint::black_box(haze(&pixels, 1920, 160, by)); }) }
        let mut values = squares(&pixels, 1920, 160, 2);
        time("only the squares", &mut || { std::hint::black_box(squares(&pixels, 1920, 160, 2)); });
        time("only one blur of 1", &mut || blur(std::hint::black_box(&mut values), 960, 1));
        time("only one blur of 3", &mut || blur(std::hint::black_box(&mut values), 960, 3));
        time("frost", &mut || { std::hint::black_box(frost(&pixels, 1920, 160, 0.4)); });
    }

    #[test]
    fn a_quick_blur_is_the_same_blur() {
        let (w, h) = (37, 23);
        let from: Vec<[f32; 4]> = (0..w * h).map(|i| [0, 1, 2, 3].map(|c| (i * 7919 + c * 104729) as f32 % 251.0)).collect();
        for radius in [0, 1, 4, 12, 40] {
            let mut quick = from.clone();
            blur(&mut quick, w, radius);
            for c in 0..4 {
                let mut slow: Vec<f32> = from.iter().map(|v| v[c]).collect();
                blur_slowly(&mut slow, h, w, 1, w, radius);
                blur_slowly(&mut slow, w, h, w, 1, radius);
                assert!(quick.iter().zip(&slow).all(|(q, s)| (q[c] - s).abs() < 0.01), "{radius} {c}");
            }
        }
    }

    fn plain(b: u8, g: u8, r: u8) -> Vec<u8> { [b, g, r, 255].repeat(200 * 100) }

    #[test]
    fn half_the_size_shows_the_same() {
        let pixels: Vec<u8> = (0..80 * 40).flat_map(|i| [(i % 80) as u8 * 3, 40, 200, 0]).collect();
        let mut half = Vec::new();
        assert_eq!(halve(&pixels, 80, 40, &mut half), (40, 20));
        assert_eq!((&half[..4], &half[39 * 4..40 * 4]), (&[2u8, 40, 200, 255][..], &[236u8, 40, 200, 255][..]));
        let a = RECT { left: 5, top: 7, right: 85, bottom: 47 };
        for haze in [0.0, 0.3, 1.0] {
            let look = Look { glass: Glass::Liquid, haze, ..Look::default() };
            let (small, whole) = (behind_half(a, half.clone(), 40, 20, &look), behind(a, &pixels, &look));
            assert_eq!((small.x, small.y, small.w, small.h), (whole.x, whole.y, whole.w, whole.h));
            assert!((small.dim - whole.dim).abs() < 0.05);
            let mid = |r: &Raw| r.pixels[(r.ch / 2 * r.cw + r.cw / 2) * 4] as i32;
            assert!((mid(&small) - mid(&whole)).abs() < 16, "{haze}: {} {}", mid(&small), mid(&whole));
        }
    }

    #[test]
    fn grey_gets_a_neutral_accent() { assert_eq!(frost(&plain(90, 90, 90), 200, 100, 0.4).3, rgb(NEUTRAL, 1.0)) }

    #[test]
    fn blue_stays_blue() {
        let c = frost(&plain(200, 60, 20), 200, 100, 0.4).3;
        assert!(c.b > c.r && c.b > c.g);
    }

    #[test]
    fn bright_pictures_are_darkened() {
        let (_, _, small, _, dim) = frost(&plain(250, 250, 250), 200, 100, 0.4);
        assert!(light(&small[..4]) < 0.47 && dim < 0.5);
    }

    #[test]
    fn haze_softens_and_keeps_the_light() {
        let half: Vec<u8> = (0..200 * 100).flat_map(|i| if i % 200 < 100 { [255, 255, 255, 255] } else { [0, 0, 0, 255] }).collect();
        for by in [0.02, 0.4, 1.0] {
            let (w, h, out) = haze(&half, 200, 100, by);
            let line = &out[(h / 2) * w * 4..][..w * 4];
            assert!(line.chunks_exact(4).any(|p| (60..200).contains(&p[0])), "{by}");
            let all = out.chunks_exact(4).map(|p| p[0] as f32).sum::<f32>() / (w * h) as f32;
            assert!((all - 127.5).abs() < 6.0, "{by} {all}");
        }
    }

    #[test]
    fn details_count_as_busy() {
        let dots: Vec<u8> = (0..200 * 100).flat_map(|i| if i % 3 == 0 { [255, 255, 255, 255] } else { [0, 0, 0, 255] }).collect();
        assert!(frost(&dots, 200, 100, 0.4).2[3] > 60);
        assert_eq!(frost(&plain(90, 200, 90), 200, 100, 0.4).2[3], 0);
    }

    #[test]
    fn a_picture_fills_the_screen() { assert_eq!(scale(DESKTOP_WALLPAPER_POSITION(4), 1000.0, 1000.0, 1920.0, 1080.0), (1.92, 1.92)) }
}
