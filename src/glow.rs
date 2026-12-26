//! The wallpapers of Afterglow, drawn by the graphics chip for each picture. Nothing is decoded, and the pointer stirs them like water.
//! What they look like is in afterglow.hlsl and assets/afterglow, both made by tools/afterglow.js.

use crate::motion::{Kind, Spring};
use crate::{pretended, tasks};
use std::time::Instant;
use windows::core::Result;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetCursorPos, WindowFromPoint, GA_ROOT};

/// What the file of a film begins with when it is one of these.
pub const MARK: &str = "afterglow:";

/// How they are called in settings and on the screen, and a small picture. They have the same order as in the shader.
pub const SCENES: [(&str, &str, &[u8]); 12] = [
    ("halo", "Halo", include_bytes!("../assets/afterglow/halo.jpg")), ("strand", "Strand", include_bytes!("../assets/afterglow/strand.jpg")),
    ("burner", "Burner", include_bytes!("../assets/afterglow/burner.jpg")), ("nacre", "Nacre", include_bytes!("../assets/afterglow/nacre.jpg")),
    ("ribbon", "Ribbon", include_bytes!("../assets/afterglow/ribbon.jpg")), ("current", "Current", include_bytes!("../assets/afterglow/current.jpg")),
    ("molten", "Molten", include_bytes!("../assets/afterglow/molten.jpg")), ("petal", "Petal", include_bytes!("../assets/afterglow/petal.jpg")),
    ("flute", "Flute", include_bytes!("../assets/afterglow/flute.jpg")), ("rush", "Rush", include_bytes!("../assets/afterglow/rush.jpg")),
    ("veil", "Veil", include_bytes!("../assets/afterglow/veil.jpg")), ("prism", "Prism", include_bytes!("../assets/afterglow/prism.jpg")),
];

macro_rules! shaders { ($($n:literal)*) => { [$(include_bytes!(concat!(env!("OUT_DIR"), "/glow", $n, ".cso"))),*] } }
static SHADERS: [&[u8]; 12] = shaders!(0 1 2 3 4 5 6 7 8 9 10 11);

/// For each of them: how strong its grain is, where it lies on a tall screen, its numbers, and its colours in a row.
static ABOUT: &[u8] = include_bytes!("../assets/afterglow/scenes.bin");
const NUMBERS: usize = (28 + 52) * 16;
const COLOURS: usize = 1024 * 4;
const EACH: usize = 16 + NUMBERS + COLOURS;

/// How many pictures are drawn in a second. They flow slowly, more would only cost more.
pub const RATE: f32 = 30.0;
/// These draw many layers over each other and have no fine lines, so they are drawn a little smaller.
const HEAVY: [usize; 2] = [5, 7];
/// The size of the water.
const WATER: (u32, u32) = (192, 108);
const CALM: Kind = (0.9, 200.0);

/// Which one a film is, if it is one of them.
pub fn of(file: &str) -> Option<usize> { let id = file.strip_prefix(MARK)?; SCENES.iter().position(|s| s.0 == id) }

#[repr(C)]
struct Head { time: f32, wide: f32, pixel: f32, seed: f32, lean: [f32; 2], at: [f32; 2], grain: f32, liquid: f32, spare: [f32; 2] }

/// The same as in live.hlsl.
#[repr(C)]
struct Push { cell: [f32; 2], from: [f32; 2], to: [f32; 2], push: [f32; 2], wide: f32, keep: f32, size: f32, spare: f32 }

pub struct Glow {
    pub size: (u32, u32),
    shader: ID3D11PixelShader,
    stir: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    push: ID3D11Buffer,
    colours: ID3D11ShaderResourceView,
    water: [(ID3D11ShaderResourceView, ID3D11RenderTargetView); 2],
    grain: f32,
    at: [f32; 2],
    rest: &'static [u8],
    time: f32,
    seed: f32,
    began: Instant,
    last: Instant,
    /// Where the pointer was, when it was over the desktop.
    hand: Option<[f32; 2]>,
    moved: Option<Instant>,
    /// Something that swims by itself while nobody is there.
    ghost: [f32; 2],
    lean: [Spring; 2],
}

fn view_of(device: &ID3D11Device, about: &D3D11_TEXTURE2D_DESC, data: Option<&[u8]>) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    let (mut texture, mut view) = (None, None);
    let first = data.map(|d| D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr() as *const _, SysMemPitch: d.len() as u32, SysMemSlicePitch: 0 });
    unsafe {
        device.CreateTexture2D(about, first.as_ref().map(|f| f as *const _), Some(&mut texture))?;
        let texture: ID3D11Texture2D = texture.unwrap();
        device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
        Ok((texture, view.unwrap()))
    }
}

fn buffer(device: &ID3D11Device, size: usize) -> Result<ID3D11Buffer> {
    let mut made = None;
    unsafe { device.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size as u32, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut made))? }
    Ok(made.unwrap())
}

impl Glow {
    pub fn new(device: &ID3D11Device, which: usize, screens: &[RECT]) -> Result<Glow> {
        let about = &ABOUT[which * EACH..][..EACH];
        let number = |i: usize| f32::from_le_bytes(about[i * 4..][..4].try_into().unwrap());
        // The largest screen decides, the others show a part of it.
        let size = screens.iter().map(|r| ((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32)).max_by_key(|s| s.0 * s.1).unwrap_or((1, 1));
        let size = if HEAVY.contains(&which) { ((size.0 * 4 / 5).max(1), (size.1 * 4 / 5).max(1)) } else { size };
        let plain = |w, h, format, bind: D3D11_BIND_FLAG| D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: bind.0 as u32, ..Default::default() };
        let colours = view_of(device, &plain(1024, 1, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_SHADER_RESOURCE), Some(&about[16 + NUMBERS..]))?.1;
        let water = || -> Result<_> {
            let (texture, view) = view_of(device, &plain(WATER.0, WATER.1, DXGI_FORMAT_R16G16_FLOAT, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET), None)?;
            let mut target = None;
            unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut target))? }
            Ok((view, target.unwrap()))
        };
        let (mut shader, mut stir) = (None, None);
        unsafe {
            device.CreatePixelShader(SHADERS[which], None, Some(&mut shader))?;
            device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/stir.cso")), None, Some(&mut stir))?;
            let water = [water()?, water()?];
            let context = device.GetImmediateContext()?;
            for w in &water { context.ClearRenderTargetView(&w.1, &[0.0; 4]) }
            // On a tall screen the middle of the picture would often be empty.
            let tall = ((1.25 - size.0 as f32 / size.1 as f32) / 0.7).clamp(0.0, 1.0);
            let now = Instant::now();
            Ok(Glow {
                size, shader: shader.unwrap(), stir: stir.unwrap(), numbers: buffer(device, size_of::<Head>() + NUMBERS)?, push: buffer(device, size_of::<Push>())?, colours, water,
                grain: number(0) * 0.75, at: [number(1) * tall, number(2) * tall], rest: &about[16..16 + NUMBERS],
                time: 0.0, seed: 0.0, began: now, last: now, hand: None, moved: None, ghost: [0.0; 2], lean: [Spring::new(0.0, CALM), Spring::new(0.0, CALM)],
            })
        }
    }

    /// Where the pointer is on its screen, from -1 to 1, while nothing lies between it and the wallpaper.
    fn hand(screens: &[RECT]) -> Option<[f32; 2]> {
        if !pretended().is_empty() { return None }
        let mut p = POINT::default();
        unsafe {
            GetCursorPos(&mut p).ok()?;
            let r = screens.iter().find(|r| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom)?;
            if !matches!(tasks::class(GetAncestor(WindowFromPoint(p), GA_ROOT)).as_str(), "WorkerW" | "Progman" | "Yugen" | "YugenSetup") { return None }
            Some([(p.x - r.left) as f32 / (r.right - r.left) as f32 * 2.0 - 1.0, (p.y - r.top) as f32 / (r.bottom - r.top) as f32 * 2.0 - 1.0])
        }
    }

    /// Draws the next picture. The corners and the sampler are set already.
    pub unsafe fn draw(&mut self, c: &ID3D11DeviceContext, to: &ID3D11RenderTargetView, screens: &[RECT], stirs: bool) {
        let now = Instant::now();
        // After a rest it goes on where it was.
        let passed = (now - self.last).as_secs_f32().min(0.05);
        crate::trace(|| format!("glow after {:.1}", (now - self.last).as_secs_f32() * 1e3));
        self.last = now;
        self.time += passed;
        self.seed = (self.seed + 0.137) % 1.0;
        let wide = self.size.0 as f32 / self.size.1 as f32;

        let hand = if stirs { Self::hand(screens) } else { None };
        for i in 0..2 { self.lean[i].goal = hand.map_or(0.0, |h| h[i]); self.lean[i].step(passed); }
        if stirs {
            let from = self.hand.zip(hand).map_or(hand, |(a, _)| Some(a));
            if from != hand { self.moved = Some(now) }
            let place = |p: [f32; 2]| [p[0] * wide, p[1]];
            let (mut a, b, force, size) = if self.moved.is_some_and(|m| (now - m).as_secs_f32() < 2.6) {
                let b = place(hand.or(self.hand).unwrap_or_default());
                (place(from.or(self.hand).unwrap_or_default()), b, 0.62, 0.22)
            } else {
                let t = (now - self.began).as_secs_f32();
                (self.ghost, [(t * 0.37).sin() * 0.8 * wide, (t * 0.53 + 1.0).sin() * 0.7], 1.0, 0.34)
            };
            self.ghost = b;
            if (b[0] - a[0]).hypot(b[1] - a[1]) > if force == 1.0 { 0.2 } else { 1.0 } { a = b }
            if hand.is_some() { self.hand = hand }
            // The water spreads a little with each step, and the website makes 60 of them in a second.
            let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            for (a, b) in [(a, middle), (middle, b)] {
                let by = |i: usize| ((b[i] - a[i]) * force).clamp(-0.16, 0.16);
                let push = Push { cell: [1.0 / WATER.0 as f32, 1.0 / WATER.1 as f32], from: a, to: b, push: [by(0), by(1)], wide, keep: 0.18f32.powf(passed / 2.0), size, spare: 0.0 };
                c.UpdateSubresource(&self.push, 0, None, &push as *const _ as *const _, 0, 0);
                pass(c, &self.stir, &self.push, &[Some(self.water[0].0.clone()), None], &self.water[1].1, WATER);
                self.water.swap(0, 1);
            }
        }

        let head = Head { time: self.time, wide, pixel: 2.0 / self.size.1 as f32, seed: self.seed, lean: [self.lean[0].at, self.lean[1].at], at: self.at, grain: self.grain, liquid: if stirs { 1.0 } else { 0.0 }, spare: [0.0; 2] };
        let mut all = Vec::with_capacity(size_of::<Head>() + NUMBERS);
        all.extend_from_slice(std::slice::from_raw_parts(&head as *const _ as *const u8, size_of::<Head>()));
        all.extend_from_slice(self.rest);
        c.UpdateSubresource(&self.numbers, 0, None, all.as_ptr() as *const _, 0, 0);
        pass(c, &self.shader, &self.numbers, &[Some(self.colours.clone()), Some(self.water[0].0.clone())], to, self.size);
    }
}

unsafe fn pass(c: &ID3D11DeviceContext, how: &ID3D11PixelShader, with: &ID3D11Buffer, from: &[Option<ID3D11ShaderResourceView>; 2], to: &ID3D11RenderTargetView, size: (u32, u32)) {
    c.PSSetShaderResources(0, Some(&[None, None]));
    c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
    c.PSSetConstantBuffers(0, Some(&[Some(with.clone())]));
    c.PSSetShader(how, None);
    c.PSSetShaderResources(0, Some(from));
    c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: size.0 as f32, Height: size.1 as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
    c.Draw(3, 0);
    c.OMSetRenderTargets(None, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scene_is_complete() {
        assert_eq!(ABOUT.len(), SCENES.len() * EACH);
        assert_eq!((size_of::<Head>(), size_of::<Push>()), (48, 48));
        for (i, s) in SCENES.iter().enumerate() { assert_eq!(of(&format!("{MARK}{}", s.0)), Some(i)) }
        assert_eq!((of("afterglow:nothing"), of("C:\\halo.mp4")), (None, None));
    }
}
