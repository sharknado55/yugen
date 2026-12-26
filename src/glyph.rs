//! Turns the icon of any app into a white glyph, the way the Serenity launcher for Android does it.

use crate::index::Picture;

const N: usize = 192;
const ALL: usize = N * N;
/// The side of a finished glyph, enough for a screen at 250 %.
pub const SIDE: usize = 96;
/// Colours closer than this count as one.
const ALIKE: f32 = 28.0;
/// The faintest white inside a glyph.
const FAINT: f32 = 0.36;

type Rgb = [f32; 3];

struct Icon {
    alpha: Vec<u8>,
    color: Vec<Rgb>,
}

#[derive(Clone, Copy)]
struct Bounds { x0: usize, y0: usize, x1: usize, y1: usize }

impl Bounds {
    fn w(&self) -> usize { self.x1 - self.x0 }
    fn h(&self) -> usize { self.y1 - self.y0 }
}

fn far(a: Rgb, b: Rgb) -> f32 { ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() }
fn light(c: Rgb) -> f32 { c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114 }
fn bin(c: Rgb) -> usize { (c[0] as usize >> 5) << 6 | (c[1] as usize >> 5) << 3 | c[2] as usize >> 5 }

/// The white glyph of an app, with [name] for icons nothing can be made of.
pub fn white(icon: &Picture) -> Option<Picture> {
    let icon = square(icon)?;
    let solid: Vec<u8> = icon.alpha.clone();
    let covered = solid.iter().filter(|a| **a > 128).count() as f32 / ALL as f32;
    let shape = if covered < 0.55 && clean(&solid) { solid } else {
        // Whatever differs from the plate it lies on. Without a plate the whole picture, with its main colours as shades.
        let whole = bounds(&solid)?;
        let most = |of: &Vec<u8>| bounds(of).is_some_and(|b| b.w() * 10 > whole.w() * 6 && b.h() * 10 > whole.h() * 6 || b.w() * b.h() * 10 > whole.w() * whole.h() && even(&solid, whole, true));
        plate(&icon).filter(|p| even(&solid, whole, false) && most(p)).unwrap_or(solid)
    };
    finish(&shaded(shape, &icon))
}

/// Icons that turn into nothing one can tell apart are drawn by hand, from the id or the file of the app.
pub fn own(path: &str) -> Option<Picture> {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_ascii_lowercase();
    let draw: fn(f32, f32) -> f32 = match name.as_str() {
        "chrome" | "chrome.exe" => chrome,
        "microsoft.windows.explorer" | "explorer.exe" => folder,
        _ => return None,
    };
    let mut out = vec![0u8; SIDE * SIDE * 4];
    for (i, p) in out.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % SIDE) as f32, (i / SIDE) as f32);
        let sum: f32 = (0..16).map(|k| draw((x + (k % 4) as f32 / 4.0 + 0.125) / SIDE as f32, (y + (k / 4) as f32 / 4.0 + 0.125) / SIDE as f32)).sum();
        p.fill((sum / 16.0 * 255.0 * (1.0 - 0.2 * y / SIDE as f32)) as u8);
    }
    Some((SIDE as u32, SIDE as u32, out))
}

/// Three parts that swirl around a middle, with clear gaps between all of them. [x] and [y] go from 0 to 1.
fn chrome(x: f32, y: f32) -> f32 {
    const HUB: f32 = 0.2;
    const RING: f32 = 0.27;
    const GAP: f32 = 0.066;
    let (x, y) = (x - 0.5, y - 0.5);
    let far = x.hypot(y);
    if far < HUB { return 1.0 }
    if !(RING..0.5).contains(&far) { return 0.0 }
    // Each gap leaves the ring as a tangent.
    let third = std::f32::consts::TAU / 3.0;
    if (0..3).any(|k| { let (s, c) = (k as f32 * third).sin_cos(); x * c + y * s > 0.0 && (0.0..GAP).contains(&(y * c - x * s + RING)) }) { return 0.0 }
    let from = (-RING).atan2((far * far - RING * RING).max(0.0).sqrt());
    [0.62, 0.84, 1.0][((y.atan2(x) - from).rem_euclid(3.0 * third) / third) as usize % 3]
}

/// A folder: its back with the tab, and a front that stands clear of it.
fn folder(x: f32, y: f32) -> f32 {
    let inside = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let (dx, dy) = ((x - (x0 + x1) / 2.0).abs() - (x1 - x0) / 2.0 + r, (y - (y0 + y1) / 2.0).abs() - (y1 - y0) / 2.0 + r);
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) < r
    };
    if inside(0.02, 0.39, 0.98, 0.9, 0.1) { return 1.0 }
    if inside(0.02, 0.345, 0.98, 0.9, 0.1) { return 0.0 }
    // The tab runs down to the back with a slope.
    let slope = ((x - 0.4) / 0.1).clamp(0.0, 1.0);
    let top = 0.1 + 0.11 * slope * slope * (3.0 - 2.0 * slope);
    if inside(0.02, 0.1, 0.98, 0.6, 0.09) && y > top && (x < 0.6 || inside(0.3, 0.21, 0.98, 0.6, 0.09)) && y < 0.45 { 0.62 } else { 0.0 }
}

/// The icon in the middle of N by N pixels, without what its transparency did to the colours.
fn square((w, h, pixels): &Picture) -> Option<Icon> {
    let (w, h) = (*w as usize, *h as usize);
    if w == 0 || h == 0 { return None }
    let (mut alpha, mut color) = (vec![0u8; ALL], vec![[0.0; 3]; ALL]);
    let by = w.max(h) as f32 / N as f32;
    for y in 0..N { for x in 0..N {
        let (sx, sy) = ((x as f32 + 0.5) * by - (w.max(h) - w) as f32 / 2.0, (y as f32 + 0.5) * by - (w.max(h) - h) as f32 / 2.0);
        if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 { continue }
        let p = &pixels[(sy as usize * w + sx as usize) * 4..][..4];
        let a = p[3] as f32;
        alpha[y * N + x] = p[3];
        if a > 0.0 { color[y * N + x] = [2, 1, 0].map(|i| (p[i] as f32 * 255.0 / a).min(255.0)) }
    } }
    Some(Icon { alpha, color })
}

/// Whether the left half looks like the right one, and with [both] the upper like the lower. Plates do, folders don't.
fn even(alpha: &[u8], b: Bounds, both: bool) -> bool {
    let at = |x: usize, y: usize| alpha[y * N + x] > 128;
    let (mut same, mut all) = (0, 0);
    for y in b.y0..b.y1 { for x in b.x0..b.x1 {
        all += 1;
        same += (at(x, y) == at(b.x0 + b.x1 - 1 - x, y) && (!both || at(x, y) == at(x, b.y0 + b.y1 - 1 - y))) as usize;
    } }
    same * 100 > all * 95
}

/// Windows puts icons that only exist in a small size into the middle of a thin frame.
pub fn framed((w, h, pixels): &Picture) -> bool {
    let (w, h) = (*w as usize, *h as usize);
    let row = |y: usize| (0..w).filter(|x| pixels[(y * w + x) * 4 + 3] > 40).count();
    h > 100 && (0..3).any(|y| row(y) * 10 > w * 9) && (h / 12..h / 6).all(|y| row(y) * 10 < w)
}

fn bounds(alpha: &[u8]) -> Option<Bounds> {
    let mut b = Bounds { x0: N, y0: N, x1: 0, y1: 0 };
    for y in 0..N { for x in 0..N { if alpha[y * N + x] > 60 { b = Bounds { x0: b.x0.min(x), y0: b.y0.min(y), x1: b.x1.max(x + 1), y1: b.y1.max(y + 1) } } } }
    (b.x1 > b.x0 + 4 && b.y1 > b.y0 + 4).then_some(b)
}

/// For icons that paint their own plate: whatever differs from the colour around the edge.
fn plate(icon: &Icon) -> Option<Vec<u8>> {
    let b = bounds(&icon.alpha)?;
    let mut bins = vec![(0u32, [0.0f32; 3]); 512];
    for y in b.y0..b.y1 { for x in b.x0..b.x1 {
        let edge = (x - b.x0).min(y - b.y0).min(b.x1 - 1 - x).min(b.y1 - 1 - y);
        let i = y * N + x;
        if edge > b.w() / 6 || icon.alpha[i] < 250 { continue }
        let c = icon.color[i];
        let one = &mut bins[bin(c)];
        one.0 += 1;
        for k in 0..3 { one.1[k] += c[k] }
    } }
    let best = bins.iter().max_by_key(|b| b.0).filter(|b| b.0 > 0)?;
    let back = best.1.map(|s| s / best.0 as f32);
    let away: Vec<f32> = (0..ALL).map(|i| far(icon.color[i], back) * icon.alpha[i] as f32 / 255.0).collect();
    let mut sorted = away.clone();
    sorted.sort_by(f32::total_cmp);
    let top = sorted[(ALL as f32 * 0.985) as usize];
    if top < 45.0 { return None }
    let cut = split(&away, top).clamp(top * 0.15, top * 0.5);
    let (low, high) = (cut * 0.8, cut * 1.2);
    let mask: Vec<u8> = away.iter().map(|f| (((f - low) / (high - low)).clamp(0.0, 1.0) * 255.0) as u8).collect();
    clean(&mask).then_some(mask)
}

/// The best cut between "background" and "glyph" (Otsu's method), so a shaded plate stays background.
fn split(values: &[f32], top: f32) -> f32 {
    let mut bins = [0u32; 64];
    for v in values { bins[((v / top * 63.0) as usize).min(63)] += 1 }
    let total = values.len() as f64;
    let all: f64 = bins.iter().enumerate().map(|(i, n)| i as f64 * *n as f64).sum();
    let (mut below, mut sum, mut best, mut cut) = (0.0, 0.0, 0.0, 0);
    for (i, n) in bins.iter().enumerate() {
        below += *n as f64;
        sum += i as f64 * *n as f64;
        if below == 0.0 || below == total { continue }
        let gap = sum / below - (all - sum) / (total - below);
        let score = below * (total - below) * gap * gap;
        if score > best { (best, cut) = (score, i) }
    }
    (cut + 1) as f32 / 64.0 * top
}

/// Rejects blobs, specks and busy artwork.
fn clean(alpha: &[u8]) -> bool {
    let covered = alpha.iter().map(|a| *a as u64).sum::<u64>() as f32 / 255.0 / ALL as f32;
    if !(0.02..=0.6).contains(&covered) { return false }
    let changes = (0..ALL).filter(|i| i % N != 0 && (alpha[*i] > 128) != (alpha[i - 1] > 128)).count();
    (changes as f32) / (N as f32) < 8.0
}

/// Whether a glyph is one solid shape: a short outline around a lot of white. Thin lines inside don't count.
fn solid(alpha: &[u8]) -> bool {
    let Some(b) = bounds(alpha) else { return false };
    let mut sums = vec![0u32; (N + 1) * (N + 1)];
    for y in 0..N { for x in 0..N { sums[(y + 1) * (N + 1) + x + 1] = alpha[y * N + x] as u32 + sums[y * (N + 1) + x + 1] + sums[(y + 1) * (N + 1) + x] - sums[y * (N + 1) + x] } }
    let soft: Vec<bool> = (0..ALL).map(|i| {
        let (x, y) = (i % N, i / N);
        let (l, r, t, d) = (x.saturating_sub(3), (x + 4).min(N), y.saturating_sub(3), (y + 4).min(N));
        sums[d * (N + 1) + r] + sums[t * (N + 1) + l] - sums[t * (N + 1) + r] - sums[d * (N + 1) + l] > 128 * 49
    }).collect();
    let outline: usize = (0..ALL).map(|i| (i % N > 0 && soft[i] != soft[i - 1]) as usize + (i >= N && soft[i] != soft[i - N]) as usize).sum();
    let side = b.w().max(b.h()) as f32;
    (outline as f32) < 1.7 * 2.0 * (b.w() + b.h()) as f32 && soft.iter().filter(|s| **s).count() as f32 > 0.38 * side * side
}

/// Gives a solid shape its inside back. Its two or three main colours become brighter and fainter white, so a
/// speech bubble keeps its dots and a clock its hands. Colours that only fade into each other stay one.
fn shaded(alpha: Vec<u8>, icon: &Icon) -> Vec<u8> {
    if !solid(&alpha) { return alpha }
    // Away from the rim, where the shape blends with what is behind it.
    let inner: Vec<bool> = (0..ALL).map(|i| {
        let (x, y) = (i % N, i / N);
        (2..N - 2).contains(&x) && (2..N - 2).contains(&y) && (0..5).all(|d| alpha[i + d - 2] > 200 && alpha[i + d * N - 2 * N] > 200)
            && [i - N - 1, i - N + 1, i + N - 1, i + N + 1].iter().all(|k| alpha[*k] > 200)
    }).collect();
    let spots: Vec<usize> = (0..ALL).filter(|i| inner[*i]).collect();
    if spots.len() < 200 { return alpha }
    let mean = |of: &mut dyn Iterator<Item = usize>| -> Option<Rgb> {
        let (mut sum, mut n) = ([0.0f64; 3], 0.0);
        for i in of { for k in 0..3 { sum[k] += icon.color[i][k] as f64 } n += 1.0 }
        (n > 0.0).then(|| sum.map(|s| (s / n) as f32))
    };
    // The most common colour first, then whatever is least like the ones there are.
    let mut counts = vec![0u32; 512];
    for i in &spots { counts[bin(icon.color[*i])] += 1 }
    let most = (0..512).max_by_key(|b| counts[*b]).unwrap();
    let mut tones = vec![mean(&mut spots.iter().copied().filter(|i| bin(icon.color[*i]) == most)).unwrap()];
    while tones.len() < 3 {
        let away: Vec<f32> = spots.iter().map(|i| tones.iter().map(|t| far(icon.color[*i], *t)).fold(f32::MAX, f32::min)).collect();
        let mut sorted = away.clone();
        sorted.sort_by(f32::total_cmp);
        let top = sorted[(away.len() as f32 * 0.985) as usize];
        if top < ALIKE { break }
        let Some(t) = mean(&mut spots.iter().zip(&away).filter(|s| *s.1 >= top * 0.9).map(|s| *s.0)) else { break };
        tones.push(t);
    }
    let closest = |c: Rgb, tones: &[Rgb]| (0..tones.len()).min_by(|a, b| far(c, tones[*a]).total_cmp(&far(c, tones[*b]))).unwrap();
    for _ in 0..8 {
        let of: Vec<usize> = spots.iter().map(|i| closest(icon.color[*i], &tones)).collect();
        for t in 0..tones.len() { if let Some(m) = mean(&mut spots.iter().zip(&of).filter(|s| *s.1 == t).map(|s| *s.0)) { tones[t] = m } }
    }
    let mut label: Vec<i8> = (0..ALL).map(|i| if inner[i] { closest(icon.color[i], &tones) as i8 } else { -1 }).collect();

    let mut left: Vec<usize> = (0..tones.len()).collect();
    while left.len() > 1 {
        let size = |t: usize| label.iter().filter(|l| **l == t as i8).count();
        // Whether two colours meet at an edge and don't just fade into each other.
        let edge = |a: usize, b: usize| {
            let step = far(tones[a], tones[b]) * 0.55;
            let (mut met, mut sharp) = (0, 0);
            for i in &spots { for d in [1, N] {
                if *i < 2 * d || i + 3 * d >= ALL { continue }
                let (before, after) = (i - 2 * d, i + 2 * d);
                if label[before] < 0 || label[after] < 0 { continue }
                let (one, next) = (label[*i], label[i + d]);
                if !(one == a as i8 && next == b as i8 || one == b as i8 && next == a as i8) { continue }
                met += 1;
                if far(icon.color[after], icon.color[before]) > step { sharp += 1 }
            } }
            met <= 12 || sharp * 2 >= met
        };
        let mut order = left.clone();
        order.sort_by_key(|t| size(*t));
        let found = order.iter().find_map(|t| {
            let others = left.iter().copied().filter(|o| o != t);
            let same = if (size(*t) as f32) < 0.012 * spots.len() as f32 { others.min_by(|a, b| far(tones[*a], tones[*t]).total_cmp(&far(tones[*b], tones[*t]))) }
                else { others.into_iter().find(|o| far(tones[*o], tones[*t]) < ALIKE || !edge(*t, *o)) };
            same.map(|s| (*t, s))
        });
        let Some((from, to)) = found else { break };
        let (a, b) = (size(from) as f32, size(to) as f32);
        tones[to] = [0, 1, 2].map(|k| (tones[from][k] * a + tones[to][k] * b) / (a + b).max(1.0));
        for l in &mut label { if *l == from as i8 { *l = to as i8 } }
        left.retain(|t| *t != from);
    }
    left.sort_by(|a, b| light(tones[*a]).total_cmp(&light(tones[*b])));
    if left.len() < 2 || light(tones[*left.last().unwrap()]) - light(tones[left[0]]) < 14.0 { return alpha }

    let mut shade: Vec<f32> = label.iter().map(|l| if *l < 0 { 0.0 } else { FAINT + (1.0 - FAINT) * left.iter().position(|t| *t == *l as usize).unwrap() as f32 / (left.len() - 1) as f32 }).collect();
    let around = |i: usize| [i - 1, i + 1, i - N, i + N];
    // The rim takes the shade beside it.
    for _ in 0..6 {
        let old = shade.clone();
        for y in 1..N - 1 { for x in 1..N - 1 {
            let i = y * N + x;
            if old[i] > 0.0 { continue }
            let near: Vec<f32> = around(i).iter().map(|k| old[*k]).filter(|s| *s > 0.0).collect();
            if !near.is_empty() { shade[i] = near.iter().sum::<f32>() / near.len() as f32 }
        } }
    }
    (0..ALL).map(|i| {
        if shade[i] == 0.0 || i < N + 1 || i >= ALL - N - 1 { return alpha[i] }
        let (mut sum, mut n) = (shade[i] * 4.0, 4.0);
        for k in around(i) { if shade[k] > 0.0 { sum += shade[k]; n += 1.0 } }
        (alpha[i] as f32 * sum / n) as u8
    }).collect()
}

/// Crops to the glyph and centres it in a square, so every glyph ends up the same size. Light falls on it from above.
fn finish(alpha: &[u8]) -> Option<Picture> {
    let b = bounds(alpha)?;
    let side = b.w().max(b.h());
    let (dx, dy) = ((side - b.w()) as f32 / 2.0, (side - b.h()) as f32 / 2.0);
    let by = side as f32 / SIDE as f32;
    let mut out = vec![0u8; SIDE * SIDE * 4];
    for ty in 0..SIDE { for tx in 0..SIDE {
        // The mean of what falls into this pixel.
        let mut sum = 0.0;
        for k in 0..16 {
            let (x, y) = ((tx as f32 + (k % 4) as f32 / 4.0 + 0.125) * by - dx, (ty as f32 + (k / 4) as f32 / 4.0 + 0.125) * by - dy);
            if x >= 0.0 && y >= 0.0 && (x as usize) < b.w() && (y as usize) < b.h() { sum += alpha[(b.y0 + y as usize) * N + b.x0 + x as usize] as f32 }
        }
        out[(ty * SIDE + tx) * 4..][..4].fill((sum / 16.0 * (1.0 - 0.2 * ty as f32 / SIDE as f32)) as u8);
    } }
    Some((SIDE as u32, SIDE as u32, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(f: impl Fn(f32, f32) -> [u8; 4]) -> Picture { (64, 64, (0..64 * 64).flat_map(|i| f((i % 64) as f32 - 31.5, (i / 64) as f32 - 31.5)).collect()) }

    #[test]
    fn a_plate_goes_and_the_glyph_stays() {
        // A white disc on an orange plate with corners in another colour, like that of a Store app.
        let icon = picture(|x, y| if x.hypot(y) < 12.0 { [255; 4] } else if x.abs().max(y.abs()) < 29.0 { [40, 90, 220, 255] } else { [90, 140, 90, 255] });
        let (w, _, out) = white(&icon).unwrap();
        let at = |x: u32, y: u32| out[((y * w + x) * 4 + 3) as usize];
        assert!(at(w / 2, w / 2) > 200);
        assert!(out.chunks(4).all(|p| p[0] == p[3] && p[1] == p[3] && p[2] == p[3]));
    }

    #[test]
    fn a_loose_glyph_keeps_its_shape() {
        let (w, h, out) = white(&picture(|x, y| if x.abs() < 5.0 && y.abs() < 24.0 { [200, 20, 20, 255] } else { [0; 4] })).unwrap();
        assert_eq!(w, h);
        assert_eq!((out[3], out[((h / 2 * w + w / 2) * 4 + 3) as usize] > 200), (0, true));
    }

    #[test]
    fn hand_drawn_icons_are_found_and_have_gaps() {
        for path in ["shell:AppsFolder\\Chrome", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "shell:AppsFolder\\Microsoft.Windows.Explorer"] {
            let (w, h, out) = own(path).unwrap();
            assert_eq!(out.len(), (w * h * 4) as usize);
            assert!(out.chunks(4).any(|p| p[3] == 0) && out.chunks(4).any(|p| p[3] > 200));
        }
        assert!(own("shell:AppsFolder\\Microsoft.WindowsTerminal").is_none());
        // To look at them: the alpha of both, one after the other.
        if let Ok(to) = std::env::var("GLYPHS_OWN") { std::fs::write(to, ["chrome", "explorer.exe"].map(|n| own(n).unwrap().2.iter().step_by(4).copied().collect::<Vec<_>>()).concat()).unwrap() }
    }

    /// Draws the glyph of every app into the file that GLYPHS names, to look at them.
    #[test]
    #[ignore]
    fn sheet() {
        let Ok(to) = std::env::var("GLYPHS") else { return };
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED); }
        let apps = crate::index::list().unwrap();
        let (cols, cell) = (16, 96usize);
        let rows = apps.len().div_ceil(cols);
        let (w, h) = (cols * cell, rows * cell);
        let mut out = vec![60u8; w * h * 3];
        let start = std::time::Instant::now();
        for (n, app) in apps.iter().enumerate() {
            let Ok((s, _, glyph)) = crate::index::glyph(&app.path) else { println!("none: {}", app.name); continue };
            for y in 0..64 { for x in 0..64 {
                let a = glyph[((y * s as usize / 64) * s as usize + x * s as usize / 64) * 4 + 3] as usize;
                let i = ((n / cols * cell + 16 + y) * w + n % cols * cell + 16 + x) * 3;
                for k in 0..3 { out[i + k] = (60 + (255 - 60) * a / 255) as u8 }
            } }
        }
        println!("{} apps in {:?}: {}", apps.len(), start.elapsed(), apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "));
        std::fs::write(to, [format!("P6 {w} {h} 255\n").as_bytes(), &out].concat()).unwrap();
    }
}
