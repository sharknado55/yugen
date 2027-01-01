//! Everything that draws: glass with Direct3D, words and shapes with Direct2D, and layers that Windows puts together.

use crate::geo::{path, rect, Rect, Step};
use crate::say::What;
use crate::store::{Glass, Icons};
use crate::wall::Scene;
use std::{cell::{Cell, RefCell}, collections::HashMap, ffi::c_void, rc::Rc};
use windows::core::{implement, w, Interface, Result, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, HMODULE, HWND, POINT, RECT};
use windows::Win32::Graphics::{Direct2D::Common::*, Direct2D::*, Direct3D::*, Direct3D11::*, DirectComposition::*, DirectWrite::*, Dxgi::Common::*, Dxgi::*};

pub type Color = D2D1_COLOR_F;

pub const fn rgb(hex: u32, a: f32) -> Color {
    Color { r: (hex >> 16 & 255) as f32 / 255.0, g: (hex >> 8 & 255) as f32 / 255.0, b: (hex & 255) as f32 / 255.0, a }
}
pub const fn white(a: f32) -> Color { Color { r: 1.0, g: 1.0, b: 1.0, a } }
pub const NONE: Color = white(0.0);
pub const SOFT: Color = white(0.78);
pub const WELL: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.28 };
pub const SCRIM: u32 = 0x0A0E14;
pub const NIGHT: u32 = 0x0B1220;

pub fn alpha(c: Color, a: f32) -> Color { Color { a, ..c } }

/// How much of its colour coloured glass keeps. The rest is what lies behind it.
pub const STAIN: f32 = 0.76;

pub fn luminance(c: Color) -> f32 {
    let part = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
}

/// Words on a colour: black or white, whichever is easier to read.
pub fn on(c: Color) -> Color { if luminance(c) > 0.4 { rgb(NIGHT, 1.0) } else { white(1.0) } }

/// The accent for thin lines and small signs, which get lost on dark glass in a deep colour.
pub fn bright(c: Color) -> Color {
    let by = ((0.45 - luminance(c)) * 1.3).clamp(0.0, 0.5);
    let mix = |v: f32| v + (1.0 - v) * by;
    Color { r: mix(c.r), g: mix(c.g), b: mix(c.b), a: c.a }
}

/// The same colour in another lightness, with so much of its strength. What is nearly grey becomes grey, because the
/// slightest trace of a hue looks like a colour of its own on a large pane.
pub fn tone(c: Color, strength: f32, light: f32) -> Color {
    let (most, least) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let chroma = most - least;
    if chroma < 0.02 { return Color { r: light, g: light, b: light, a: 1.0 } }
    let hue = if most == c.r { ((c.g - c.b) / chroma).rem_euclid(6.0) } else if most == c.g { (c.b - c.r) / chroma + 2.0 } else { (c.r - c.g) / chroma + 4.0 };
    let vivid = chroma / (1.0 - (most + least - 1.0).abs()).max(0.01);
    crate::wall::hsl(hue * 60.0, vivid.min(1.0) * strength * ((chroma - 0.05) / 0.25).clamp(0.0, 1.0), light)
}

fn blend(a: Color, b: Color, by: f32) -> Color { Color { r: a.r + (b.r - a.r) * by, g: a.g + (b.g - a.g) * by, b: a.b + (b.b - a.b) * by, a: 1.0 } }

/// What a pane is made of without glass: a tone of the accent, lighter for what lies on another pane.
fn material(accent: Color, raised: bool, tint: Color) -> Color {
    let own = if raised { tone(accent, 0.42, 0.29) } else { tone(accent, 0.5, 0.18) };
    if tint.a < 0.01 { return own }
    if tint.r + tint.g + tint.b > 2.99 { return blend(own, tint, tint.a * 0.5) }
    // A button in the accent is all of it.
    if raised { alpha(tint, 1.0) } else { blend(own, tint, tint.a) }
}

/// The words, their font, style and width, and how many lines they have.
type Laid = (String, u64, [u32; 5], u32);

/// Words that were laid out, and how much room they take. Asking Windows for that again and again costs more than drawing them.
struct Line { what: Laid, side: Side, struck: bool, layout: IDWriteTextLayout, room: DWRITE_TEXT_METRICS, used: u32 }

fn mixed(bytes: impl IntoIterator<Item = u8>, from: u64) -> u64 { bytes.into_iter().fold(from, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) }

/// Size, weight, tracking in em and height of a line in em.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style(pub f32, pub f32, pub f32, pub f32);

pub const NAME: Style = Style(31.0, 700.0, -0.03, 1.05);
pub const SECTION: Style = Style(24.0, 700.0, -0.02, 1.15);
pub const LARGE: Style = Style(21.0, 500.0, 0.0, 1.3);
pub const BODY: Style = Style(18.0, 500.0, 0.0, 1.3);
pub const SMALL: Style = Style(15.0, 400.0, 0.0, 1.3);
pub const LABEL: Style = Style(15.0, 500.0, 0.0, 1.3);

impl Style {
    pub fn size(self, size: f32) -> Style { Style(size, self.1, self.2, self.3) }
    pub fn times(self, by: f32) -> Style { Style(self.0 * by, self.1, self.2, self.3) }
    pub fn high(&self) -> f32 { self.0 * self.3 }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side { Left, Middle, Right }

/// What glass shows: the wallpaper itself, or the blurred one.
#[derive(Clone, Copy, PartialEq)]
pub enum Behind { Clear, Frost }

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Pane {
    at: [f32; 2],
    size: [f32; 2],
    shift: [f32; 2],
    origin: [f32; 2],
    screen: [f32; 2],
    corner: f32,
    rim: f32,
    amount: f32,
    thin: f32,
    vivid: f32,
    split: f32,
    shine: f32,
    white: f32,
    dim: f32,
    frosted: f32,
    tint: [f32; 4],
    fade: f32,
    edge: f32,
    melt: f32,
    corner2: f32,
    at2: [f32; 2],
    size2: [f32; 2],
    soft: [f32; 2],
    dark: [f32; 2],
    rim2: f32,
    amount2: f32,
    upper: f32,
    bright: f32,
    washed: [f32; 2],
    side: [f32; 2],
}

/// Colours over glass: the picture there now, the one from before, and how much of each.
#[derive(Clone)]
pub struct Wash { pub now: Option<ID3D11ShaderResourceView>, pub old: Option<ID3D11ShaderResourceView>, pub how: [f32; 2] }

/// A pane of glass that may melt into another one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Body {
    pub r: Rect,
    pub round: f32,
    /// 0 is clear glass, 1 is frost.
    pub soft: f32,
    /// How much of the night is laid over it, so words are easy to read.
    pub dark: f32,
}

/// A picture that is drawn anew each time, to be shown and to be seen through glass.
pub struct Canvas { pub view: ID3D11ShaderResourceView, pub bitmap: ID2D1Bitmap1, pub size: (u32, u32), to: ID3D11RenderTargetView, whole: ID3D11VertexShader }

/// What mixes two wallpapers, and its numbers, which are the same as in ink.hlsl.
pub struct Dye { shader: ID3D11PixelShader, whole: ID3D11VertexShader, numbers: ID3D11Buffer }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Dip { pub size: [f32; 2], pub from: [f32; 2], pub offset: [f32; 2], pub unit: f32, pub far: f32, pub part: f32, pub style: f32, pub mode: f32, pub seed: f32, pub tone: [f32; 4] }

/// Holds words and shapes, but no glass. They are laid over the glass at the end.
struct Sheet {
    view: ID3D11RenderTargetView,
    words: ID3D11ShaderResourceView,
    bitmap: ID2D1Bitmap1,
    w: u32,
    h: u32,
}

/// A pane as it was asked for, with the pixels it can reach.
struct Drawn { numbers: Pane, cut: RECT, clear: bool, wash: Option<Wash> }

/// All of a layer in the order it is put together: panes of glass, and one sheet over them.
#[derive(Default)]
struct Parts { panes: Vec<Drawn>, words: RECT, flat: bool }

/// What a layer needs to get other glass while its words stay as they are.
struct Kept { asked: std::time::Instant, sheet: Option<Rc<Sheet>>, parts: Parts, at: (f32, f32), clear: bool, accent: Color }

/// How long the words of a layer are kept after its glass was last made anew.
const KEEP: std::time::Duration = std::time::Duration::from_secs(4);

pub struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    corners: ID3D11VertexShader,
    pane: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    even: ID3D11SamplerState,
    blend: ID3D11BlendState,
    /// Cuts a pane out of what is there already, and puts one below it.
    cut: ID3D11BlendState,
    under: ID3D11BlendState,
    words: ID3D11PixelShader,
    raster: ID3D11RasterizerState,
    shapes: ID2D1Factory1,
    dc: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    letters: IDWriteFactory6,
    fonts: IDWriteFontCollection2,
    loader: IDWriteInMemoryFontFileLoader,
    formats: RefCell<HashMap<(u32, u32, u64), IDWriteTextFormat3>>,
    /// Words that were laid out already. Whatever moves is drawn many times with the same ones.
    laid: RefCell<HashMap<u64, Line>>,
    rests: Cell<Option<std::time::Instant>>,
    /// Goes up with each layer that is drawn, so words nobody asked for lately can go first.
    turn: Cell<u32>,
    /// The font in use and the ones Yugen brings along. Any other is one of Windows.
    font: RefCell<String>,
    pub own: Vec<String>,
    /// Fonts that somebody added, each with its file.
    pub added: Vec<(String, std::path::PathBuf)>,
    known: RefCell<HashMap<String, bool>>,
    /// What the letters of a text cover, and where the middle of a font's letters is.
    covers: RefCell<HashMap<Laid, Rect>>,
    middles: RefCell<HashMap<(u64, u32), f32>>,
    icons: RefCell<HashMap<usize, ID2D1PathGeometry1>>,
    scratch: RefCell<Option<Rc<Sheet>>>,
    /// Windows hands out the same few pictures again and again to draw layers on.
    views: RefCell<Vec<(usize, ID3D11RenderTargetView)>>,
    pub desktop: IDCompositionDesktopDevice,
    screen: Option<IDXGIOutput>,
}

pub const FONT: &str = "Google Sans Flex";
static FONTS: [&[u8]; 8] = [
    include_bytes!("../assets/google_sans_flex.ttf"), include_bytes!("../assets/fonts/dm_sans.ttf"), include_bytes!("../assets/fonts/inter.ttf"), include_bytes!("../assets/fonts/lexend.ttf"),
    include_bytes!("../assets/fonts/manrope.ttf"), include_bytes!("../assets/fonts/nunito.ttf"), include_bytes!("../assets/fonts/outfit.ttf"), include_bytes!("../assets/fonts/quicksand.ttf"),
];

impl Gpu {
    pub fn new() -> Result<Gpu> {
        unsafe {
            let (mut device, mut context) = (None, None);
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
            let made = |kind, device: *mut _, context: *mut _| D3D11CreateDevice(None, kind, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(device), None, Some(context));
            // Without a graphics chip, Windows can still draw everything itself.
            if made(D3D_DRIVER_TYPE_HARDWARE, &mut device, &mut context).is_err() { made(D3D_DRIVER_TYPE_WARP, &mut device, &mut context)? }
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
            let dxgi: IDXGIDevice = device.cast()?;
            // An app that starts must not hold up the glass.
            let _ = dxgi.SetGPUThreadPriority(4);
            let screen = dxgi.GetAdapter().and_then(|a| a.EnumOutputs(0)).ok();

            let (mut corners, mut pane, mut words, mut numbers, mut even, mut blend, mut cut, mut under, mut raster) = (None, None, None, None, None, None, None, None, None);
            device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/words.cso")), None, Some(&mut words))?;
            device.CreateVertexShader(include_bytes!(concat!(env!("OUT_DIR"), "/corners.cso")), None, Some(&mut corners))?;
            device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/pane.cso")), None, Some(&mut pane))?;
            device.CreateBuffer(&D3D11_BUFFER_DESC {
                ByteWidth: size_of::<Pane>() as u32,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            }, None, Some(&mut numbers))?;
            device.CreateSamplerState(&D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                ..Default::default()
            }, Some(&mut even))?;
            let mut over = D3D11_BLEND_DESC::default();
            over.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            device.CreateBlendState(&over, Some(&mut blend))?;
            (over.RenderTarget[0].SrcBlend, over.RenderTarget[0].SrcBlendAlpha) = (D3D11_BLEND_ZERO, D3D11_BLEND_ZERO);
            device.CreateBlendState(&over, Some(&mut cut))?;
            (over.RenderTarget[0].SrcBlend, over.RenderTarget[0].SrcBlendAlpha) = (D3D11_BLEND_INV_DEST_ALPHA, D3D11_BLEND_INV_DEST_ALPHA);
            (over.RenderTarget[0].DestBlend, over.RenderTarget[0].DestBlendAlpha) = (D3D11_BLEND_ONE, D3D11_BLEND_ONE);
            device.CreateBlendState(&over, Some(&mut under))?;
            device.CreateRasterizerState(&D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: true.into(),
                ScissorEnable: true.into(),
                ..Default::default()
            }, Some(&mut raster))?;

            let shapes: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let flat = shapes.CreateDevice(&dxgi)?;
            flat.SetMaximumTextureMemory(8 << 20);
            let dc = flat.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = dc.CreateSolidColorBrush(&white(1.0), None)?;

            let letters: IDWriteFactory6 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let loader = letters.CreateInMemoryFontFileLoader()?;
            letters.RegisterFontFileLoader(&loader)?;
            let (fonts, added) = gather(&letters, &loader, crate::letters::files())?;

            Ok(Gpu {
                desktop: DCompositionCreateDevice2(&dxgi)?,
                corners: corners.unwrap(),
                pane: pane.unwrap(),
                numbers: numbers.unwrap(),
                even: even.unwrap(),
                blend: blend.unwrap(),
                cut: cut.unwrap(),
                under: under.unwrap(),
                words: words.unwrap(),
                views: Default::default(),
                raster: raster.unwrap(),
                formats: Default::default(),
                laid: Default::default(),
                turn: Default::default(),
                // What starting needed goes as well.
                rests: Cell::new(Some(std::time::Instant::now() + std::time::Duration::from_secs(15))),
                own: families(&fonts),
                added,
                known: Default::default(),
                covers: Default::default(),
                middles: Default::default(),
                font: RefCell::new(FONT.into()),
                icons: Default::default(),
                scratch: Default::default(),
                device, context, shapes, dc, brush, letters, fonts, loader, screen,
            })
        }
    }

    /// True once the graphics chip was reset or taken away. Then everything has to be made again.
    pub fn lost(&self) -> bool { unsafe { self.device.GetDeviceRemovedReason().is_err() } }

    /// Shows what changed since the last time, if anything did.
    pub fn commit(&self) -> bool {
        let changed = CHANGED.take();
        if changed { unsafe { let _ = self.desktop.Commit(); } }
        changed
    }

    /// Waits for the screen to show the next picture. Waiting for Windows instead can take a tenth of a second while it brings up
    /// another window, although it goes on showing pictures meanwhile.
    pub fn wait(&self) {
        let from = std::time::Instant::now();
        let done = self.screen.as_ref().is_some_and(|s| unsafe { s.WaitForVBlank() }.is_ok());
        // A screen that is off does not wait.
        if !done || from.elapsed().as_micros() < 300 { unsafe { let _ = windows::Win32::Graphics::Dwm::DwmFlush(); } }
    }

    /// How long ago Windows showed its last picture, in milliseconds.
    pub fn age(&self) -> f64 {
        let mut s = DCOMPOSITION_FRAME_STATISTICS::default();
        unsafe { let _ = self.desktop.GetFrameStatistics(&mut s); }
        (s.currentTime - s.lastFrameTime) as f64 / s.timeFrequency.max(1) as f64 * 1e3
    }

    /// Something large was closed. What is only kept to be quick goes too, unless it is opened again soon.
    pub fn rest(&self) { self.rests.set(Some(std::time::Instant::now() + std::time::Duration::from_secs(15))) }

    /// Gives back memory once it is time for that, and says how long until then.
    pub fn calm(&self) -> std::time::Duration {
        let Some(due) = self.rests.get() else { return std::time::Duration::MAX };
        let left = due.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { self.rests.set(None); self.give_back(); return std::time::Duration::MAX }
        left
    }

    fn give_back(&self) {
        crate::wall::no_spare();
        *self.scratch.borrow_mut() = None;
        self.views.borrow_mut().clear();
        self.laid.borrow_mut().clear();
        self.covers.borrow_mut().clear();
        unsafe {
            self.dc.SetTarget(None);
            if let Ok(d) = self.dc.GetDevice() { d.ClearResources(0) }
            self.context.ClearState();
            self.context.Flush();
            if let Ok(d) = self.device.cast::<IDXGIDevice3>() { d.Trim() }
        }
    }

    pub fn picture(&self, w: u32, h: u32, pixels: &[u8]) -> Result<ID3D11ShaderResourceView> {
        unsafe {
            let (mut texture, mut view) = (None, None);
            self.device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            }, Some(&D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr() as *const c_void, SysMemPitch: w * 4, SysMemSlicePitch: 0 }), Some(&mut texture))?;
            self.device.CreateShaderResourceView(texture.as_ref().unwrap(), None, Some(&mut view))?;
            Ok(view.unwrap())
        }
    }

    /// The same for a picture that is another one all the time. If the one from [before] has this size it is filled anew.
    pub fn moving_picture(&self, before: Option<ID3D11ShaderResourceView>, w: u32, h: u32, pixels: &[u8]) -> Result<ID3D11ShaderResourceView> {
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default()
            };
            let old = before.and_then(|v| {
                let texture = v.GetResource().ok()?.cast::<ID3D11Texture2D>().ok()?;
                let mut is = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut is);
                (is == desc).then_some((texture, v))
            });
            let (texture, view) = match old {
                Some(o) => o,
                None => {
                    let (mut texture, mut view) = (None, None);
                    self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
                    let texture: ID3D11Texture2D = texture.unwrap();
                    self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
                    (texture, view.unwrap())
                }
            };
            let mut to = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&texture, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut to))?;
            let line = w as usize * 4;
            for (y, from) in pixels.chunks_exact(line).take(h as usize).enumerate() { std::ptr::copy_nonoverlapping(from.as_ptr(), (to.pData as *mut u8).add(y * to.RowPitch as usize), line) }
            self.context.Unmap(&texture, 0);
            Ok(view)
        }
    }

    /// A picture that another thread draws on a device of its own.
    pub fn shared(&self, handle: isize) -> Result<ID3D11ShaderResourceView> {
        unsafe {
            let (mut texture, mut view) = (None::<ID3D11Texture2D>, None);
            self.device.OpenSharedResource(windows::Win32::Foundation::HANDLE(handle as *mut _), &mut texture)?;
            self.device.CreateShaderResourceView(texture.as_ref().unwrap(), None, Some(&mut view))?;
            Ok(view.unwrap())
        }
    }

    pub fn canvas(&self, w: u32, h: u32) -> Result<Canvas> {
        unsafe {
            let (mut texture, mut view, mut to, mut whole) = (None, None, None, None);
            self.device.CreateVertexShader(include_bytes!(concat!(env!("OUT_DIR"), "/whole.cso")), None, Some(&mut whole))?;
            self.device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32, ..Default::default()
            }, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.unwrap();
            self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            self.device.CreateRenderTargetView(&texture, None, Some(&mut to))?;
            let bitmap = self.dc.CreateBitmapFromDxgiSurface(&texture.cast::<IDXGISurface>()?, Some(&D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE }, dpiX: 96.0, dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE, colorContext: std::mem::ManuallyDrop::new(None),
            }))?;
            Ok(Canvas { view: view.unwrap(), bitmap, size: (w, h), to: to.unwrap(), whole: whole.unwrap() })
        }
    }

    pub fn dye(&self) -> Result<Dye> {
        let (mut shader, mut whole, mut numbers) = (None, None, None);
        unsafe {
            self.device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/ink.cso")), None, Some(&mut shader))?;
            self.device.CreateVertexShader(include_bytes!(concat!(env!("OUT_DIR"), "/whole.cso")), None, Some(&mut whole))?;
            self.device.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size_of::<Dip>() as u32, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut numbers))?;
        }
        Ok(Dye { shader: shader.unwrap(), whole: whole.unwrap(), numbers: numbers.unwrap() })
    }

    /// How large a picture is.
    pub fn extent(&self, picture: &ID3D11ShaderResourceView) -> (u32, u32) {
        let mut is = D3D11_TEXTURE2D_DESC::default();
        if let Ok(t) = unsafe { picture.GetResource() }.and_then(|r| r.cast::<ID3D11Texture2D>()) { unsafe { t.GetDesc(&mut is) } }
        (is.Width.max(1), is.Height.max(1))
    }

    fn dip(&self, dye: &Dye, to: &ID3D11RenderTargetView, how: Dip, from: [&Option<ID3D11ShaderResourceView>; 4]) {
        unsafe {
            let c = &self.context;
            c.UpdateSubresource(&dye.numbers, 0, None, &how as *const Dip as *const c_void, 0, 0);
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&dye.whole, None);
            c.GSSetShader(None, None);
            c.PSSetShader(&dye.shader, None);
            c.PSSetConstantBuffers(0, Some(&[Some(dye.numbers.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.even.clone())]));
            c.OMSetBlendState(None, None, u32::MAX);
            c.OMSetDepthStencilState(None, 0);
            c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
            c.RSSetState(None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: how.offset[0], TopLeftY: how.offset[1], Width: how.size[0], Height: how.size[1], MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.PSSetShaderResources(0, Some(&from.map(Clone::clone)));
            c.Draw(3, 0);
            c.PSSetShaderResources(0, Some(&[None, None, None, None]));
            c.OMSetRenderTargets(None, None);
        }
    }

    /// Mixes two wallpapers on a picture that glass or something else shows.
    pub fn dip_on(&self, dye: &Dye, canvas: &Canvas, how: Dip, from: [&Option<ID3D11ShaderResourceView>; 4]) { self.dip(dye, &canvas.to, how, from) }

    /// The same for a layer that is as large as all of them.
    pub fn dip_layer(&self, dye: &Dye, layer: &mut Layer, size: (u32, u32), how: Dip, from: [&Option<ID3D11ShaderResourceView>; 4]) -> Result<()> {
        unsafe {
            if layer.surface.is_none() || layer.size != size {
                let surface = self.desktop.CreateSurface(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                layer.visual.SetContent(&surface)?;
                (layer.surface, layer.size) = (Some(surface), size);
            }
            CHANGED.set(true);
            let surface = layer.surface.as_ref().unwrap();
            let mut offset = POINT::default();
            let target: ID3D11Texture2D = surface.BeginDraw(None, &mut offset)?;
            let done = self.view_of(&target).map(|v| self.dip(dye, &v, Dip { offset: [offset.x as f32, offset.y as f32], ..how }, from));
            surface.EndDraw()?;
            done
        }
    }

    pub fn glow(&self, which: usize, area: RECT) -> Result<crate::glow::Glow> { crate::glow::Glow::new(&self.device, which, &[area]) }

    /// Draws the next picture of a wallpaper that moves. [area] is where it lies on the screen.
    pub fn flow(&self, glow: &mut crate::glow::Glow, on: &Canvas, area: RECT) {
        unsafe {
            let c = &self.context;
            c.ClearState();
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&on.whole, None);
            c.PSSetSamplers(0, Some(&[Some(self.even.clone())]));
            glow.draw(c, &on.to, &[area], true);
        }
    }

    /// A small picture with see-through parts, such as the icon of an app.
    pub fn bitmap(&self, w: u32, h: u32, pixels: &[u8]) -> Result<ID2D1Bitmap1> {
        unsafe {
            self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(pixels.as_ptr() as *const c_void), w * 4, &D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                colorContext: std::mem::ManuallyDrop::new(None),
            })
        }
    }

    fn sheet(&self, w: u32, h: u32) -> Result<Rc<Sheet>> {
        unsafe {
            self.dc.SetTarget(None);
            let (mut texture, mut view, mut words) = (None, None, None);
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
                ..Default::default()
            };
            self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.unwrap();
            self.device.CreateRenderTargetView(&texture, None, Some(&mut view))?;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut words))?;
            let bitmap = self.dc.CreateBitmapFromDxgiSurface(&texture.cast::<IDXGISurface>()?, Some(&D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            }))?;
            Ok(Rc::new(Sheet { view: view.unwrap(), words: words.unwrap(), bitmap, w, h }))
        }
    }

    /// The sheet that all layers share, at least this large.
    fn shared_sheet(&self, w: u32, h: u32) -> Result<Rc<Sheet>> {
        let mut scratch = self.scratch.borrow_mut();
        let (mut nw, mut nh) = (w, h);
        if let Some(s) = &*scratch {
            if s.w >= w && s.h >= h { return Ok(s.clone()) }
            (nw, nh) = (nw.max(s.w), nh.max(s.h));
        }
        *scratch = None;
        let made = self.sheet(nw, nh)?;
        *scratch = Some(made.clone());
        Ok(made)
    }

    fn wipe(&self, view: &ID3D11RenderTargetView, area: RECT) -> Result<()> { unsafe { self.context.cast::<ID3D11DeviceContext1>()?.ClearView(view, &[0.0; 4], Some(&[area])) } Ok(()) }

    /// Everything that panes and sheets have in common. The top left corner of the layer lies at [offset].
    fn ready(&self, view: &ID3D11RenderTargetView, offset: POINT, (w, h): (u32, u32), blend: &ID3D11BlendState) {
        unsafe {
            let c = &self.context;
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.corners, None);
            c.GSSetShader(None, None);
            c.PSSetShader(&self.pane, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.even.clone())]));
            c.OMSetBlendState(blend, None, u32::MAX);
            c.OMSetDepthStencilState(None, 0);
            c.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            c.RSSetState(&self.raster);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: offset.x as f32, TopLeftY: offset.y as f32, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
        }
    }

    fn lay_pane(&self, d: &Drawn, scene: &Scene, offset: POINT) {
        let mut numbers = d.numbers;
        numbers.shift = [numbers.shift[0] - offset.x as f32, numbers.shift[1] - offset.y as f32];
        (numbers.origin, numbers.screen, numbers.dim) = ([scene.area.x, scene.area.y], [scene.area.w, scene.area.h], scene.dim);
        let picture = if d.clear { &scene.clear } else { &scene.frost };
        unsafe {
            let c = &self.context;
            c.UpdateSubresource(&self.numbers, 0, None, &numbers as *const Pane as *const c_void, 0, 0);
            c.PSSetShaderResources(0, Some(&[picture.clone(), scene.frost.clone(), d.wash.as_ref().and_then(|w| w.now.clone()), d.wash.as_ref().and_then(|w| w.old.clone())]));
            c.RSSetScissorRects(Some(&[RECT { left: d.cut.left + offset.x, top: d.cut.top + offset.y, right: d.cut.right + offset.x, bottom: d.cut.bottom + offset.y }]));
            c.Draw(3, 0);
        }
    }

    /// Puts a layer together on [view], where its top left corner is at [offset].
    fn together(&self, view: &ID3D11RenderTargetView, offset: POINT, size: (u32, u32), sheet: &Sheet, parts: &Parts, scene: &Scene) -> Result<()> {
        self.wipe(view, RECT { left: offset.x, top: offset.y, right: offset.x + size.0 as i32, bottom: offset.y + size.1 as i32 })?;
        self.ready(view, offset, size, &self.blend);
        for d in &parts.panes { self.lay_pane(d, scene, offset) }
        unsafe {
            let (c, r) = (&self.context, parts.words);
            if r.right > r.left && r.bottom > r.top {
                let numbers = Pane { shift: [-offset.x as f32, -offset.y as f32], ..Default::default() };
                c.UpdateSubresource(&self.numbers, 0, None, &numbers as *const Pane as *const c_void, 0, 0);
                c.PSSetShader(&self.words, None);
                c.PSSetShaderResources(0, Some(&[Some(sheet.words.clone())]));
                c.RSSetScissorRects(Some(&[RECT { left: r.left + offset.x, top: r.top + offset.y, right: r.right + offset.x, bottom: r.bottom + offset.y }]));
                c.Draw(3, 0);
            }
            c.PSSetShaderResources(0, Some(&[None, None, None, None]));
            c.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// Draws the words of something, and notes its panes.
    #[allow(clippy::too_many_arguments)]
    fn work(&self, sheet: &Sheet, w: u32, h: u32, at: (f32, f32), scale: f32, scene: &Scene, draw: impl FnOnce(&mut Painter)) -> Result<Parts> {
        self.wipe(&sheet.view, RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 })?;
        unsafe {
            self.dc.SetTarget(&sheet.bitmap);
            self.dc.BeginDraw();
            let mut painter = Painter {
                gpu: self, scene, view: &sheet.view, extent: (w, h), at, scale, x: 0.0, y: 0.0, zoom: 1.0, fade: 1.0, line: 1.0, upper: None, bright: false, wash: None, kind: None, ink: None, mute: false, clip: None,
                panes: Vec::new(), marks: Default::default(), flat: false,
            };
            painter.place();
            draw(&mut painter);
            let (panes, flat) = (std::mem::take(&mut painter.panes), painter.flat);
            let all = painter.marks.borrow().iter().copied().reduce(crate::drop::union).unwrap_or_default();
            self.dc.EndDraw(None, None)?;
            let words = RECT { left: all.x.max(0.0) as i32, top: all.y.max(0.0) as i32, right: all.right().ceil().min(w as f32) as i32, bottom: all.bottom().ceil().min(h as f32) as i32 };
            Ok(Parts { panes, words, flat })
        }
    }

    /// Lets Windows show a layer the way it is put together now.
    fn show(&self, layer: &mut Layer, size: (u32, u32), sheet: &Sheet, parts: &Parts, scene: &Scene) -> Result<()> {
        unsafe {
            if layer.surface.is_none() || layer.size != size {
                let surface = self.desktop.CreateSurface(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                layer.visual.SetContent(&surface)?;
                layer.surface = Some(surface);
                layer.size = size;
            }
            CHANGED.set(true);
            let surface = layer.surface.as_ref().unwrap();
            let mut offset = Default::default();
            let target: ID3D11Texture2D = surface.BeginDraw(None, &mut offset)?;
            let done = self.view_of(&target).and_then(|v| self.together(&v, offset, size, sheet, parts, scene));
            surface.EndDraw()?;
            done
        }
    }

    fn view_of(&self, target: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        let (key, mut views) = (target.as_raw() as usize, self.views.borrow_mut());
        if let Some(i) = views.iter().position(|v| v.0 == key) { return Ok(views[i].1.clone()) }
        let mut view = None;
        unsafe { self.device.CreateRenderTargetView(target, None, Some(&mut view))? }
        let view: ID3D11RenderTargetView = view.unwrap();
        // Each of them keeps its picture in memory.
        if views.len() >= 6 { views.remove(0); }
        views.push((key, view.clone()));
        Ok(view)
    }

    /// Only the glass of a layer is out of date, because of what lies behind it or because it moved [to] another place. False when
    /// all of it has to be drawn again, and from then on it can do this.
    pub fn glaze(&self, layer: &mut Layer, scene: &Scene, to: Option<(f32, f32)>) -> bool {
        let Some(mut k) = layer.kept.take() else {
            layer.kept = Some(Kept { asked: std::time::Instant::now(), sheet: None, parts: Parts::default(), at: (0.0, 0.0), clear: false, accent: NONE });
            return false;
        };
        if let Some(to) = to {
            let by = [to.0 - k.at.0, to.1 - k.at.1];
            k.at = to;
            for p in &mut k.parts.panes { let n = &mut p.numbers; for v in [&mut n.at, &mut n.shift, &mut n.at2] { for i in 0..2 { v[i] += by[i] } } }
        }
        k.asked = std::time::Instant::now();
        // Without any glass in it nothing looks different.
        if k.sheet.is_some() && !k.parts.flat && k.parts.panes.is_empty() { layer.kept = Some(k); return true }
        let same = !k.parts.flat && k.clear == scene.clear.is_some() && k.accent == scene.accent && scene.frost.is_some() && layer.surface.is_some();
        let done = same && k.sheet.as_ref().is_some_and(|s| self.show(layer, layer.size, s, &k.parts, scene).is_ok());
        layer.kept = Some(k);
        done
    }

    /// Draws a layer again. [w] and [h] are pixels, [at] is its place on the screen in pixels and [scale] the size of one dp.
    pub fn paint(&self, layer: &mut Layer, w: u32, h: u32, at: (f32, f32), scale: f32, scene: &Scene, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let (w, h) = (w.max(1), h.max(1));
        CHANGED.set(true);
        crate::say::begin();
        self.turn.set(self.turn.get().wrapping_add(1));
        let kept = layer.kept.take().filter(|k| k.asked.elapsed() < KEEP);
        let sheet = match &kept {
            Some(k) => match &k.sheet { Some(s) if (s.w, s.h) == (w, h) => s.clone(), _ => self.sheet(w, h)? },
            None => self.shared_sheet(w, h)?,
        };
        let parts = self.work(&sheet, w, h, at, scale, scene, draw)?;
        self.show(layer, (w, h), &sheet, &parts, scene)?;
        if let Some(k) = kept { layer.kept = Some(Kept { asked: k.asked, sheet: Some(sheet), parts, at, clear: scene.clear.is_some(), accent: scene.accent }) }
        Ok(())
    }

    /// Draws a picture of its own that can be shown later.
    pub fn still(&self, w: u32, h: u32, scale: f32, scene: &Scene, draw: impl FnOnce(&mut Painter)) -> Result<ID2D1Bitmap1> {
        unsafe {
            let (mut texture, mut view) = (None, None);
            self.device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32, ..Default::default()
            }, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.unwrap();
            self.device.CreateRenderTargetView(&texture, None, Some(&mut view))?;
            let view: ID3D11RenderTargetView = view.unwrap();
            let bitmap = self.dc.CreateBitmapFromDxgiSurface(&texture.cast::<IDXGISurface>()?, Some(&D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, colorContext: std::mem::ManuallyDrop::new(None),
            }))?;
            let sheet = self.shared_sheet(w, h)?;
            let parts = self.work(&sheet, w, h, (0.0, 0.0), scale, scene, draw)?;
            self.together(&view, POINT::default(), (w, h), &sheet, &parts, scene)?;
            self.dc.SetTarget(None);
            Ok(bitmap)
        }
    }

    fn format(&self, style: Style) -> Result<IDWriteTextFormat3> {
        let font = self.font.borrow();
        let key = ((style.0 * 64.0) as u32, style.1 as u32, font.bytes().fold(5381u64, |h, b| h.wrapping_mul(33) ^ b as u64));
        if let Some(found) = self.formats.borrow().get(&key) { return Ok(found.clone()) }
        let axis = |name: &[u8; 4], value| DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG(u32::from_le_bytes(*name)), value };
        let own: Option<IDWriteFontCollection> = self.own.contains(&*font).then(|| self.fonts.cast()).transpose()?;
        let made = unsafe { self.letters.CreateTextFormat(pcw(&wide(&font)), own.as_ref(), &[axis(b"wght", style.1), axis(b"ROND", 100.0)], style.0, w!("en-us"))? };
        self.formats.borrow_mut().insert(key, made.clone());
        Ok(made)
    }

    /// Everything is written in this font from now on. Gives back the one before.
    pub fn write_in(&self, font: &str) -> String { self.font.replace(if font.is_empty() || !self.knows(font) { FONT.into() } else { font.into() }) }

    /// Whether a font is there. One may have been removed, or come with the setup of another computer.
    pub fn knows(&self, font: &str) -> bool {
        if self.own.iter().any(|o| o == font) { return true }
        *self.known.borrow_mut().entry(font.into()).or_insert_with(|| unsafe {
            let (mut at, mut there) = (0, BOOL(0));
            let all = self.letters.GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC).and_then(|a| a.cast::<IDWriteFontCollection>());
            all.and_then(|a| a.FindFamilyName(pcw(&wide(font)), &mut at, &mut there)).is_ok() && there.as_bool()
        })
    }

    /// Reads the fonts again after one was added or removed.
    pub fn gather(&mut self) {
        let Ok((fonts, added)) = gather(&self.letters, &self.loader, crate::letters::files()) else { return };
        (self.own, self.fonts, self.added) = (families(&fonts), fonts, added);
        self.formats.borrow_mut().clear();
        self.laid.borrow_mut().clear();
        self.known.borrow_mut().clear();
        self.covers.borrow_mut().clear();
        self.middles.borrow_mut().clear();
    }

    /// Whether everything is written in the font that Yugen was made with.
    pub fn plain(&self) -> bool { *self.font.borrow() == FONT }

    /// All fonts that Windows has, by name.
    pub fn installed(&self) -> Vec<String> {
        let all = unsafe { self.letters.GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC) };
        let mut names = all.and_then(|a| a.cast()).map(|a| families(&a)).unwrap_or_default();
        names.retain(|n| !n.starts_with('@') && !self.own.contains(n));
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    pub fn layout(&self, text: &str, style: Style, wide: f32, lines: u32) -> Result<IDWriteTextLayout> { self.line(text, style, wide, lines, Side::Left, false).map(|l| l.0) }

    fn line(&self, text: &str, style: Style, wide: f32, lines: u32, side: Side, struck: bool) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let font = self.font.borrow().bytes().fold(5381u64, |h, b| h.wrapping_mul(33) ^ b as u64);
        let how = [style.0, style.1, style.2, style.3, wide].map(f32::to_bits);
        let key = mixed(how.iter().flat_map(|n| n.to_le_bytes()).chain([lines as u8, side as u8, struck as u8]).chain(text.bytes()), font);
        if let Some(l) = self.laid.borrow_mut().get_mut(&key).filter(|l| l.what.0 == text && (l.what.1, l.what.2, l.what.3, l.side, l.struck) == (font, how, lines, side, struck)) {
            l.used = self.turn.get();
            return Ok((l.layout.clone(), l.room));
        }
        let layout = self.lay(text, style, wide, lines)?;
        let mut room = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.SetTextAlignment(match side { Side::Left => DWRITE_TEXT_ALIGNMENT_LEADING, Side::Middle => DWRITE_TEXT_ALIGNMENT_CENTER, Side::Right => DWRITE_TEXT_ALIGNMENT_TRAILING })?;
            if struck { layout.SetStrikethrough(BOOL(1), DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX })? }
            layout.GetMetrics(&mut room)?;
        }
        let mut laid = self.laid.borrow_mut();
        if laid.len() >= 400 {
            let now = self.turn.get();
            laid.retain(|_, l| now.wrapping_sub(l.used) < 40);
            if laid.len() >= 400 { laid.clear() }
        }
        laid.insert(key, Line { what: (text.to_string(), font, how, lines), side, struck, layout: layout.clone(), room, used: self.turn.get() });
        Ok((layout, room))
    }

    fn lay(&self, text: &str, style: Style, wide: f32, lines: u32) -> Result<IDWriteTextLayout> {
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.format(style)?;
            let layout = self.letters.CreateTextLayout(&units, &format, wide.max(1.0), style.high() * lines as f32 + 1.0)?;
            layout.SetWordWrapping(if lines == 1 { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_WRAP })?;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, style.high(), style.high() * 0.5 + style.0 * self.middle(style.1))?;
            let sign = self.letters.CreateEllipsisTrimmingSign(&format)?;
            layout.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &sign)?;
            if style.2 != 0.0 {
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, style.2 * style.0, 0.0, DWRITE_TEXT_RANGE { startPosition: 0, length: units.len() as u32 })?;
            }
            Ok(layout)
        }
    }

    /// How far above the line the middle of capitals and numbers is, in em. In some fonts they are much smaller or lie lower.
    fn middle(&self, weight: f32) -> f32 {
        const USUAL: f32 = 0.36;
        if self.plain() { return USUAL }
        let key = (self.font.borrow().bytes().fold(5381u64, |h, b| h.wrapping_mul(33) ^ b as u64), weight as u32);
        if let Some(found) = self.middles.borrow().get(&key) { return *found }
        let found = (|| -> Result<f32> {
            unsafe {
                let layout = self.letters.CreateTextLayout(&"H0".encode_utf16().collect::<Vec<_>>(), &self.format(Style(100.0, weight, 0.0, 2.0))?, 999.0, 200.0)?;
                layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 200.0, 100.0)?;
                let o = layout.GetOverhangMetrics()?;
                Ok((100.0 - (200.0 + o.bottom - o.top) / 2.0) / 100.0)
            }
        })().ok().filter(|m| (0.1..0.7).contains(m)).unwrap_or(USUAL);
        self.middles.borrow_mut().insert(key, found);
        found
    }

    /// What the letters of a text really cover, from the corner where it begins. In fonts that look like handwriting they reach
    /// out of the room they ask for. In the usual font it is just that room.
    pub fn cover(&self, text: &str, style: Style, wide: f32, lines: u32) -> Rect {
        let room = self.measure(text, style, wide, lines);
        let room = rect(0.0, 0.0, room.0, room.1);
        if self.plain() || text.trim().is_empty() { return room }
        let font = self.font.borrow().bytes().fold(5381u64, |h, b| h.wrapping_mul(33) ^ b as u64);
        let key = (text.to_string(), font, [style.0, style.1, style.2, style.3, wide].map(f32::to_bits), lines);
        if let Some(found) = self.covers.borrow().get(&key) { return *found }
        let found = self.layout(text, style, wide, lines).and_then(|l| unsafe {
            let (o, w, h) = (l.GetOverhangMetrics()?, l.GetMaxWidth(), l.GetMaxHeight());
            Ok(rect(-o.left, -o.top, w + o.right + o.left, h + o.bottom + o.top))
        });
        // Letters that nobody can see cover nothing.
        let found = found.ok().filter(|r| r.w > 0.0 && r.h > 0.0 && r.w < 3e4).unwrap_or(room);
        let mut covers = self.covers.borrow_mut();
        if covers.len() >= 200 { covers.clear() }
        covers.insert(key, found);
        found
    }

    /// How much room a text takes.
    pub fn measure(&self, text: &str, style: Style, wide: f32, lines: u32) -> (f32, f32) {
        match self.line(text, style, wide, lines, Side::Left, false) {
            Ok((_, m)) => (m.widthIncludingTrailingWhitespace.min(wide), style.high() * m.lineCount.min(lines).max(1) as f32),
            Err(_) => (0.0, style.high()),
        }
    }

    fn geometry(&self, steps: impl IntoIterator<Item = Step>) -> Result<ID2D1PathGeometry1> {
        unsafe {
            let made = self.shapes.CreatePathGeometry()?;
            let sink = made.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            let mut open = false;
            for step in steps {
                match step {
                    Step::Move(x, y) => {
                        if open { sink.EndFigure(D2D1_FIGURE_END_OPEN) }
                        sink.BeginFigure(D2D_POINT_2F { x, y }, D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Step::Line(x, y) => sink.AddLine(D2D_POINT_2F { x, y }),
                    Step::Curve([ax, ay, bx, by, x, y]) => sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: D2D_POINT_2F { x: ax, y: ay }, point2: D2D_POINT_2F { x: bx, y: by }, point3: D2D_POINT_2F { x, y } }),
                    Step::Arc(r, large, clockwise, x, y) => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: D2D_POINT_2F { x, y },
                        size: D2D_SIZE_F { width: r, height: r },
                        rotationAngle: 0.0,
                        sweepDirection: if clockwise { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Step::Close => {
                        if open { sink.EndFigure(D2D1_FIGURE_END_CLOSED) }
                        open = false;
                    }
                }
            }
            if open { sink.EndFigure(D2D1_FIGURE_END_OPEN) }
            sink.Close()?;
            Ok(made)
        }
    }
}

/// Where the caret stands in a text of several lines. [at] counts in bytes.
pub fn caret(gpu: &Gpu, text: &str, at: usize, w: f32, style: Style) -> (f32, f32) {
    let Ok(layout) = gpu.layout(text, style, w, 400) else { return (0.0, 0.0) };
    let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
    unsafe { let _ = layout.HitTestTextPosition(text[..at].encode_utf16().count() as u32, false, &mut x, &mut y, &mut m); }
    (x, y)
}

/// What a part of such a text covers, line by line.
pub fn spans(gpu: &Gpu, text: &str, from: usize, to: usize, w: f32, style: Style) -> Vec<Rect> {
    let Ok(layout) = gpu.layout(text, style, w, 400) else { return Vec::new() };
    let units = |i: usize| text[..i].encode_utf16().count() as u32;
    let mut all = vec![DWRITE_HIT_TEST_METRICS::default(); 400];
    let mut n = 0;
    unsafe { let _ = layout.HitTestTextRange(units(from), units(to) - units(from), 0.0, 0.0, Some(&mut all), &mut n); }
    all.iter().take(n as usize).map(|m| rect(m.left, m.top, m.width.max(4.0), m.height)).collect()
}

/// The place in a text of several lines that is nearest to a point, in bytes.
pub fn nearest(gpu: &Gpu, text: &str, x: f32, y: f32, w: f32, style: Style) -> usize {
    let Ok(layout) = gpu.layout(text, style, w, 400) else { return 0 };
    let (mut after, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
    unsafe { let _ = layout.HitTestPoint(x, y, &mut after, &mut inside, &mut m); }
    let units = m.textPosition as usize + if after.as_bool() { m.length as usize } else { 0 };
    let mut n = 0;
    for (i, c) in text.char_indices() { if n >= units { return i } n += c.len_utf16() }
    text.len()
}

/// Draws the letters of a text as lines.
#[implement(IDWriteTextRenderer)]
struct Outline { factory: ID2D1Factory1, dc: ID2D1DeviceContext, brush: ID2D1SolidColorBrush, thick: f32 }

impl IDWritePixelSnapping_Impl for Outline_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> { Ok(BOOL(1)) }
    fn GetCurrentTransform(&self, _: *const c_void, m: *mut DWRITE_MATRIX) -> Result<()> { unsafe { *m = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } } Ok(()) }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> { Ok(1.0) }
}

impl IDWriteTextRenderer_Impl for Outline_Impl {
    fn DrawGlyphRun(&self, _: *const c_void, x: f32, y: f32, _: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Option<&windows::core::IUnknown>) -> Result<()> {
        unsafe {
            let run = &*run;
            let Some(face) = &*run.fontFace else { return Ok(()) };
            let (rough, clean) = (self.factory.CreatePathGeometry()?, self.factory.CreatePathGeometry()?);
            let sink = rough.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            face.GetGlyphRunOutline(run.fontEmSize, run.glyphIndices, Some(run.glyphAdvances), Some(run.glyphOffsets), run.glyphCount, run.isSideways, false, &sink)?;
            sink.Close()?;
            // The parts of a letter overlap. Only their common edge is drawn.
            let sink = clean.Open()?;
            rough.Outline(None, 0.05, &sink)?;
            sink.Close()?;
            let mut was = Matrix3x2::default();
            self.dc.GetTransform(&mut was);
            self.dc.SetTransform(&Matrix3x2 { M31: was.M11 * x + was.M31, M32: was.M22 * y + was.M32, ..was });
            self.dc.DrawGeometry(&clean, &self.brush, self.thick, None);
            self.dc.SetTransform(&was);
        }
        Ok(())
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Option<&windows::core::IUnknown>) -> Result<()> { Ok(()) }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Option<&windows::core::IUnknown>) -> Result<()> { Ok(()) }
    fn DrawInlineObject(&self, _: *const c_void, _: f32, _: f32, _: Option<&IDWriteInlineObject>, _: BOOL, _: BOOL, _: Option<&windows::core::IUnknown>) -> Result<()> { Ok(()) }
}

/// The fonts that come with Yugen, and the ones from files that can be read.
fn gather(letters: &IDWriteFactory6, loader: &IDWriteInMemoryFontFileLoader, files: Vec<std::path::PathBuf>) -> Result<(IDWriteFontCollection2, Vec<(String, std::path::PathBuf)>)> {
    unsafe {
        let new = || letters.cast::<IDWriteFactory5>()?.CreateFontSetBuilder();
        let whole = |set: &IDWriteFontSetBuilder1| letters.CreateFontCollectionFromFontSet(&set.CreateFontSet()?, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC);
        let (set, mut added) = (new()?, Vec::new());
        for font in FONTS {
            // Naming an owner keeps Windows from making its own copy of the whole font.
            set.AddFontFile(&loader.CreateInMemoryFontFileReference(letters, font.as_ptr() as *const c_void, font.len() as u32, loader)?)?;
        }
        for path in files {
            let read = || -> Result<Vec<String>> {
                let file = letters.CreateFontFileReference(pcw(&wide(&path.to_string_lossy())), None)?;
                let alone = new()?;
                alone.AddFontFile(&file)?;
                let names = families(&whole(&alone)?);
                if !names.is_empty() { set.AddFontFile(&file)? }
                Ok(names)
            };
            added.extend(read().unwrap_or_default().into_iter().map(|n| (n, path.clone())));
        }
        Ok((whole(&set)?, added))
    }
}

fn families(all: &IDWriteFontCollection2) -> Vec<String> {
    unsafe {
        (0..all.GetFontFamilyCount()).filter_map(|i| {
            let names = all.cast::<IDWriteFontCollection>().ok()?.GetFontFamily(i).ok()?.GetFamilyNames().ok()?;
            let (mut at, mut there) = (0, BOOL(0));
            let _ = names.FindLocaleName(w!("en-us"), &mut at, &mut there);
            let at = if there.as_bool() { at } else { 0 };
            let mut name = vec![0u16; names.GetStringLength(at).ok()? as usize + 1];
            names.GetString(at, &mut name).ok()?;
            Some(String::from_utf16_lossy(&name[..name.len() - 1]))
        }).collect()
    }
}

thread_local!(static CHANGED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) });

/// Something drawn once that Windows then moves around by itself.
pub struct Layer {
    pub visual: IDCompositionVisual2,
    surface: Option<IDCompositionSurface>,
    size: (u32, u32),
    kept: Option<Kept>,
    /// What Windows was told already. Telling it again would make it put the whole window together once more.
    told: Told,
}

#[derive(Default)]
struct Told { place: Cell<Option<(f32, f32)>>, clip: Cell<Option<Rect>>, scale: Cell<Option<[f32; 4]>>, fade: Cell<Option<f32>> }

/// Whether this is something new, and then it has to be shown.
fn news<T: PartialEq + Copy>(told: &Cell<Option<T>>, now: T) -> bool {
    let new = told.replace(Some(now)) != Some(now);
    if new { CHANGED.set(true) }
    new
}

impl Layer {
    pub fn new(gpu: &Gpu, parent: &IDCompositionVisual2) -> Result<Layer> {
        unsafe {
            let visual = gpu.desktop.CreateVisual()?;
            // The last one added lies on top.
            parent.AddVisual(&visual, false, None)?;
            CHANGED.set(true);
            Ok(Layer { visual, surface: None, size: (0, 0), kept: None, told: Told::default() })
        }
    }

    pub fn put(&self, x: f32, y: f32) {
        if !news(&self.told.place, (x, y)) { return }
        unsafe {
            let _ = self.visual.SetOffsetX2(x);
            let _ = self.visual.SetOffsetY2(y);
        }
    }

    /// Shows only what lies in this part of the layer, or all of it.
    pub fn clip(&self, to: Option<Rect>) {
        let r = to.unwrap_or(rect(-1e5, -1e5, 2e5, 2e5));
        if !news(&self.told.clip, r) { return }
        unsafe { let _ = self.visual.SetClip2(&D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }); }
    }

    /// Grows or shrinks around the point [cx], [cy] of the layer.
    pub fn scale(&self, sx: f32, sy: f32, cx: f32, cy: f32) {
        let m = Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: cx * (1.0 - sx), M32: cy * (1.0 - sy) };
        if !news(&self.told.scale, [m.M11, m.M22, m.M31, m.M32]) { return }
        unsafe {
            let _ = self.visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR);
            let _ = self.visual.SetTransform2(&m);
        }
    }

    /// Stretches and shrinks for ever around [middle], so many times a second and from an angle on. Windows does that by itself.
    pub fn sway(&self, gpu: &Gpu, how: Option<(f32, f32)>, middle: f32) {
        self.told.scale.set(None);
        CHANGED.set(true);
        let _ = || -> Result<()> { unsafe {
            let t = gpu.desktop.CreateScaleTransform()?;
            t.SetScaleX2(1.0)?;
            t.SetCenterY2(middle)?;
            match how {
                Some((often, angle)) => { let a = gpu.desktop.CreateAnimation()?; a.AddSinusoidal(0.0, 0.6, 0.38, often, angle)?; t.SetScaleY(&a)?; }
                None => t.SetScaleY2(0.25)?,
            }
            self.visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            self.visual.SetTransform(&t)
        } }();
    }

    pub fn fade(&self, gpu: &Gpu, alpha: f32) {
        let alpha = alpha.clamp(0.0, 1.0);
        if !news(&self.told.fade, alpha) { return }
        unsafe {
            if let Ok(v) = self.visual.cast::<IDCompositionVisual3>() { let _ = v.SetOpacity2(alpha); }
            else if let Ok(e) = gpu.desktop.CreateEffectGroup() {
                let _ = e.SetOpacity2(alpha);
                let _ = self.visual.SetEffect(&e);
            }
        }
    }

    /// Shows nothing until it is painted again.
    pub fn clear(&mut self) {
        if self.surface.is_none() { return }
        CHANGED.set(true);
        unsafe { let _ = self.visual.SetContent(None); }
        (self.surface, self.kept) = (None, None);
        self.size = (0, 0);
    }

    pub fn remove(&self, parent: &IDCompositionVisual2) { CHANGED.set(true); unsafe { let _ = parent.RemoveVisual(&self.visual); } }
}

/// Something was taken away that Windows still shows.
pub fn changed() { CHANGED.set(true) }

/// The bottom layer of a window.
pub fn root(gpu: &Gpu, window: HWND) -> Result<(IDCompositionTarget, IDCompositionVisual2)> {
    unsafe {
        let target = gpu.desktop.CreateTargetForHwnd(window, true)?;
        let visual = gpu.desktop.CreateVisual()?;
        target.SetRoot(&visual)?;
        CHANGED.set(true);
        Ok((target, visual))
    }
}

/// Draws in dp.
pub struct Painter<'a> {
    pub gpu: &'a Gpu,
    pub scene: &'a Scene,
    view: &'a ID3D11RenderTargetView,
    extent: (u32, u32),
    at: (f32, f32),
    scale: f32,
    x: f32,
    y: f32,
    zoom: f32,
    pub fade: f32,
    /// How much of the bright line around glass is drawn.
    pub line: f32,
    /// Other glass only touches the side of this one that looks away from here.
    pub upper: Option<(f32, f32)>,
    /// The neck to other glass is lit like the rest.
    pub bright: bool,
    pub wash: Option<Wash>,
    /// Another kind of glass than everywhere else.
    pub kind: Option<Glass>,
    /// What is drawn in white gets this colour.
    pub ink: Option<Color>,
    /// Nothing is drawn, because it could not be seen. Things to click are still found.
    pub mute: bool,
    clip: Option<Rect>,
    panes: Vec<Drawn>,
    /// Where something was drawn on the sheet, in pixels.
    marks: RefCell<Vec<Rect>>,
    /// The glass is part of the sheet itself.
    flat: bool,
}

impl Painter<'_> {
    fn place(&self) {
        let s = self.scale * self.zoom;
        unsafe { self.gpu.dc.SetTransform(&Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: self.x * self.scale, M32: self.y * self.scale }) }
    }

    /// From dp as drawn now to pixels of the layer.
    fn pixels(&self, r: Rect) -> Rect {
        let s = self.scale * self.zoom;
        rect(r.x * s + self.x * self.scale, r.y * s + self.y * self.scale, r.w * s, r.h * s)
    }

    /// Remembers that something was drawn here. More than it really covers does no harm.
    fn mark(&self, r: Rect) {
        let mut r = self.pixels(r).inset(-1.5);
        if let Some(c) = self.clip { r = meet(r, c) }
        r = meet(r, rect(0.0, 0.0, self.extent.0 as f32, self.extent.1 as f32));
        if r.w <= 0.0 || r.h <= 0.0 { return }
        let mut marks = self.marks.borrow_mut();
        if marks.len() < 96 { marks.push(r) } else { let last = marks.pop().unwrap(); marks.push(crate::drop::union(last, r)) }
    }

    /// Tells whoever reads along what is here, seen or not.
    pub fn says(&self, r: Rect, what: impl FnOnce() -> What) {
        if !crate::say::on() { return }
        let r = self.pixels(r);
        let (x, y) = r.middle();
        let seen = !self.mute && self.fade > 0.05 && self.clip.is_none_or(|c| c.has(x, y)) && rect(0.0, 0.0, self.extent.0 as f32, self.extent.1 as f32).has(x, y);
        crate::say::hear(r, seen, what());
    }

    /// The same for something whose name is known.
    pub fn names(&self, r: Rect, kind: crate::say::Kind, name: &str, on: Option<bool>) { self.says(r, || What::Is { kind, name: Some(name.into()), value: None, on, level: None }) }

    /// One of several things to choose from, and whether it is the one.
    pub fn picks(&self, r: Rect, on: bool) { self.says(r, || What::Is { kind: crate::say::Kind::Choice, name: None, value: None, on: Some(on), level: None }) }

    /// A slider, how far it is and what that means in words.
    pub fn slides(&self, r: Rect, name: &str, level: f32, text: &str) { self.says(r, || What::Is { kind: crate::say::Kind::Slider, name: Some(name.into()), value: Some(text.into()), on: None, level: Some(level.clamp(0.0, 1.0)) }) }

    /// Draws something smaller or larger, around its middle.
    pub fn zoomed(&mut self, around: Rect, by: f32, draw: impl FnOnce(&mut Self)) {
        let before = (self.x, self.y, self.zoom);
        let (cx, cy) = around.middle();
        self.x += cx * self.zoom * (1.0 - by);
        self.y += cy * self.zoom * (1.0 - by);
        self.zoom *= by;
        self.place();
        draw(self);
        (self.x, self.y, self.zoom) = before;
        self.place();
    }

    pub fn shifted(&mut self, x: f32, y: f32, draw: impl FnOnce(&mut Self)) {
        let before = (self.x, self.y);
        self.x += x * self.zoom;
        self.y += y * self.zoom;
        self.place();
        draw(self);
        (self.x, self.y) = before;
        self.place();
    }

    /// The same, and everything is [by] times as large.
    pub fn shrunk(&mut self, x: f32, y: f32, by: f32, draw: impl FnOnce(&mut Self)) {
        let before = self.zoom;
        self.shifted(x, y, |p| { p.zoom *= by; p.place(); draw(p); p.zoom = before });
    }

    /// The same for all that follows, until [back] gets what this gives.
    pub fn lean(&mut self, around: Rect, by: f32, (x, y): (f32, f32), fade: f32) -> (f32, f32, f32, f32) {
        let before = (self.x, self.y, self.zoom, self.fade);
        let (cx, cy) = around.middle();
        self.x += (cx * (1.0 - by) + x) * self.zoom;
        self.y += (cy * (1.0 - by) + y) * self.zoom;
        self.zoom *= by;
        self.fade *= fade;
        self.place();
        before
    }

    pub fn back(&mut self, to: (f32, f32, f32, f32)) {
        (self.x, self.y, self.zoom, self.fade) = to;
        self.place();
    }

    pub fn clipped(&mut self, r: Rect, draw: impl FnOnce(&mut Self)) {
        let before = self.clip.replace(self.pixels(r));
        unsafe { self.gpu.dc.PushAxisAlignedClip(&corners(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) }
        draw(self);
        unsafe { self.gpu.dc.PopAxisAlignedClip() }
        self.clip = before;
    }

    fn color(&self, c: Color) -> &ID2D1SolidColorBrush {
        let c = match self.ink { Some(ink) if c.r + c.g + c.b > 2.99 => alpha(ink, c.a), _ => c };
        unsafe { self.gpu.brush.SetColor(&alpha(c, c.a * self.fade)) }
        &self.gpu.brush
    }

    /// A pane of glass. A [tint] that can be seen makes it coloured.
    pub fn glass(&mut self, r: Rect, radius: f32, behind: Behind, tint: Color) { self.pane(Body { r, round: radius, soft: (behind == Behind::Frost) as i32 as f32, dark: 0.0 }, None, tint, behind == Behind::Frost) }

    /// Glass that reaches for [other] glass by so many dp.
    pub fn melted(&mut self, body: Body, other: Option<(Body, f32)>, tint: Color) { self.pane(body, other, tint, false) }

    /// [raised] is what lies on another pane.
    fn pane(&mut self, body: Body, other: Option<(Body, f32)>, tint: Color, raised: bool) {
        if self.mute { return }
        let (r, radius) = (body.r, body.round);
        let look = &self.scene.look;
        let kind = self.kind.unwrap_or(look.glass);
        // Frost can be real glass too. Then it bends light as the clear one does.
        let bends = kind == Glass::Liquid || kind == Glass::Frosted && look.real;
        let frost = if kind == Glass::Liquid && self.scene.clear.is_some() { 0.0 } else { 1.0 };
        let night = |d: f32| (d + (1.0 - d) * look.dark * 0.7).min(0.9);
        let tint = if tint.a < 0.01 && look.stain > 0.0 { alpha(self.scene.accent, look.stain * 0.6) } else { tint };
        let even = kind == Glass::Material;
        let tint = if even { material(self.scene.accent, raised, tint) } else { tint };
        let on = self.pixels(r);
        let (two, melt) = other.map_or((body, 0.0), |o| (o.0, o.1 * self.zoom * self.scale));
        let on2 = self.pixels(two.r);
        let least2 = on2.w.min(on2.h);
        let least = on.w.min(on.h);
        let dp = self.scale;
        let clear = kind == Glass::Liquid && self.scene.clear.is_some();
        if !clear && self.scene.frost.is_none() { return self.fill(r, radius, if tint.a > 0.0 { alpha(tint, 1.0) } else { rgb(0x1C2430, 1.0) }) }
        let numbers = Pane {
            at: [on.x + self.at.0, on.y + self.at.1],
            size: [on.w, on.h],
            shift: [self.at.0, self.at.1],
            origin: [self.scene.area.x, self.scene.area.y],
            screen: [self.scene.area.w, self.scene.area.h],
            corner: (radius * self.zoom * dp).min(least / 2.0),
            rim: (30.0 * dp).min(least * 0.42).max(1.0),
            amount: (144.0 * look.bend * dp).min(least * 0.95),
            thin: dp,
            vivid: if kind == Glass::Liquid { 1.25 } else { 1.0 } * (0.2 + 1.6 * look.vivid),
            split: 0.5 * look.rainbow,
            shine: if even { 0.0 } else { 2.0 * look.shine },
            white: if kind == Glass::Liquid { 0.05 } else if bends { 0.09 } else { 0.13 },
            dim: self.scene.dim,
            // Behind a solid colour there is nothing to bend.
            frosted: if even || kind == Glass::Plain { 2.0 } else if tint.a >= 1.0 { 1.0 } else if bends { 0.0 } else { 1.0 },
            tint: [tint.r, tint.g, tint.b, tint.a],
            fade: self.fade,
            edge: self.line,
            melt,
            corner2: (two.round * self.zoom * dp).min(least2 / 2.0),
            at2: [on2.x + self.at.0, on2.y + self.at.1],
            size2: [on2.w, on2.h],
            soft: [body.soft.max(frost), two.soft.max(frost)],
            dark: if raised && even || !even && tint.a >= 1.0 { [0.0; 2] } else { [night(body.dark), night(two.dark)] },
            rim2: (30.0 * dp).min(least2 * 0.42).max(1.0),
            amount2: (144.0 * look.bend * dp).min(least2 * 0.95),
            upper: self.upper.is_some() as i32 as f32,
            bright: self.bright as i32 as f32,
            washed: self.wash.as_ref().map_or([0.0; 2], |w| [if w.now.is_some() { w.how[0] } else { 0.0 }, if w.old.is_some() { w.how[1] } else { 0.0 }]),
            side: self.upper.map_or([0.0; 2], |u| [u.0, u.1]),
        };
        // Only the pane itself is worked out, and nothing outside of a list that scrolls.
        let mut cut = rect(on.x - 1.0, on.y - 1.0, on.w + 2.0, on.h + 2.0);
        if melt > 0.0 { cut = crate::drop::union(on, on2).inset(-melt / 2.0 - 1.0) }
        if let Some(k) = self.clip { cut = meet(cut, k) }
        let pane = Drawn {
            numbers, clear, wash: self.wash.clone(),
            cut: RECT { left: cut.x.max(0.0) as i32, top: cut.y.max(0.0) as i32, right: cut.right().ceil().min(self.extent.0 as f32) as i32, bottom: cut.bottom().ceil().min(self.extent.1 as f32) as i32 },
        };
        if pane.cut.right <= pane.cut.left || pane.cut.bottom <= pane.cut.top { return }
        let over = self.flat || self.marks.borrow().iter().any(|m| { let r = meet(*m, cut); r.w > 0.0 && r.h > 0.0 });
        if !over { return self.panes.push(pane) }
        // Something is drawn here already, and this pane has to lie on top of it.
        let g = self.gpu;
        if !self.flat && self.fade >= 0.999 && melt == 0.0 {
            unsafe {
                g.brush.SetColor(&NONE);
                g.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
                g.dc.FillRoundedRectangle(&rounded(r, radius), &g.brush);
                g.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            }
            return self.panes.push(pane);
        }
        let none = POINT::default();
        unsafe { let _ = g.dc.Flush(None, None); }
        if !self.flat && self.fade < 0.999 {
            // What lies below shows through it, so from here on glass and words have to be drawn in their order.
            g.ready(self.view, none, self.extent, &g.under);
            for d in self.panes.drain(..).rev() { g.lay_pane(&d, self.scene, none) }
            self.flat = true;
            *self.marks.borrow_mut() = vec![rect(0.0, 0.0, self.extent.0 as f32, self.extent.1 as f32)];
        }
        g.ready(self.view, none, self.extent, if self.flat { &g.blend } else { &g.cut });
        g.lay_pane(&pane, self.scene, none);
        unsafe { g.context.PSSetShaderResources(0, Some(&[None, None, None, None])) }
        if !self.flat { self.panes.push(pane) }
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        if self.mute || c.a <= 0.0 { return }
        self.mark(r);
        unsafe { self.gpu.dc.FillRoundedRectangle(&rounded(r, radius), self.color(c)) }
    }

    pub fn frame(&self, r: Rect, radius: f32, c: Color, thick: f32) {
        if self.mute { return }
        self.mark(r);
        unsafe { self.gpu.dc.DrawRoundedRectangle(&rounded(r.inset(thick / 2.0), radius - thick / 2.0), self.color(c), thick, None) }
    }

    fn gradient(&self, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) -> Result<ID2D1LinearGradientBrush> {
        let stops: Vec<_> = stops.iter().map(|s| D2D1_GRADIENT_STOP { position: s.0, color: alpha(s.1, s.1.a * self.fade) }).collect();
        unsafe {
            let all = self.gpu.dc.CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT)?;
            let point = |p: (f32, f32)| D2D_POINT_2F { x: p.0, y: p.1 };
            self.gpu.dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: point(from), endPoint: point(to) }, None, &all)
        }
    }

    /// Fills a rounded pane with colours that run into each other, on the way from one point to another.
    pub fn wash(&self, r: Rect, radius: f32, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) {
        if self.mute { return }
        self.mark(r);
        if let Ok(brush) = self.gradient(from, to, stops) { unsafe { self.gpu.dc.FillRoundedRectangle(&rounded(r, radius), &brush) } }
    }

    /// A line around a pane whose light changes from its top left to its bottom right.
    pub fn rim(&self, r: Rect, radius: f32, stops: &[(f32, Color)], thick: f32) {
        if self.mute { return }
        self.mark(r);
        if let Ok(brush) = self.gradient((r.x, r.y), (r.right(), r.bottom()), stops) { unsafe { self.gpu.dc.DrawRoundedRectangle(&rounded(r.inset(thick / 2.0), radius - thick / 2.0), &brush, thick, None) } }
    }

    /// What is drawn meanwhile only shows where [mask] is. Glass can't be drawn there.
    fn within(&mut self, mask: Result<ID2D1Geometry>, draw: impl FnOnce(&mut Self)) {
        let Ok(mask) = mask else { return };
        if self.mute { return draw(self) }
        let one = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
        let mut how = D2D1_LAYER_PARAMETERS1 {
            contentBounds: corners(rect(-1e5, -1e5, 2e5, 2e5)), geometricMask: std::mem::ManuallyDrop::new(Some(mask)), maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: one, opacity: 1.0, opacityBrush: std::mem::ManuallyDrop::new(None), layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe {
            self.gpu.dc.PushLayer(&how, None);
            draw(self);
            self.gpu.dc.PopLayer();
            std::mem::ManuallyDrop::drop(&mut how.geometricMask);
        }
    }

    /// Only inside of a rounded pane.
    pub fn inside(&mut self, r: Rect, radius: f32, draw: impl FnOnce(&mut Self)) {
        let mask = unsafe { self.gpu.shapes.CreateRoundedRectangleGeometry(&rounded(r, radius)) }.and_then(|g| g.cast());
        self.within(mask, draw)
    }

    /// Only inside of a shape.
    pub fn masked(&mut self, steps: impl IntoIterator<Item = Step>, draw: impl FnOnce(&mut Self)) {
        let mask = self.gpu.geometry(steps).and_then(|g| g.cast());
        self.within(mask, draw)
    }

    /// Everywhere but inside of a rounded pane.
    pub fn around(&mut self, r: Rect, radius: f32, draw: impl FnOnce(&mut Self)) {
        let mask = || -> Result<ID2D1Geometry> { unsafe {
            let all: ID2D1Geometry = self.gpu.shapes.CreateRectangleGeometry(&corners(r.inset(-4000.0)))?.cast()?;
            let hole: ID2D1Geometry = self.gpu.shapes.CreateRoundedRectangleGeometry(&rounded(r, radius))?.cast()?;
            self.gpu.shapes.CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &[Some(all), Some(hole)])?.cast()
        } };
        let mask = mask();
        self.within(mask, draw)
    }

    pub fn disc(&self, x: f32, y: f32, r: f32, c: Color) {
        if self.mute { return }
        self.mark(rect(x - r, y - r, 2.0 * r, 2.0 * r));
        unsafe { self.gpu.dc.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x, y }, radiusX: r, radiusY: r }, self.color(c)) }
    }

    pub fn ring(&self, x: f32, y: f32, r: f32, c: Color, thick: f32) {
        if self.mute { return }
        self.mark(rect(x - r, y - r, 2.0 * r, 2.0 * r));
        unsafe { self.gpu.dc.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x, y }, radiusX: r - thick / 2.0, radiusY: r - thick / 2.0 }, self.color(c), thick, None) }
    }

    /// Fills a shape, but only where it lies inside a rounded pane.
    pub fn shape(&self, steps: impl IntoIterator<Item = Step>, inside: Option<(Rect, f32)>, c: Color) {
        if self.mute { return }
        unsafe {
            let Ok(shape) = self.gpu.geometry(steps) else { return };
            let b = shape.GetBounds(None).unwrap_or_default();
            if b.right >= b.left { self.mark(rect(b.left, b.top, b.right - b.left, b.bottom - b.top)) }
            let Some((r, radius)) = inside else { return self.gpu.dc.FillGeometry(&shape, self.color(c), None) };
            let cut = || -> Result<ID2D1PathGeometry1> {
                let pane = self.gpu.shapes.CreateRoundedRectangleGeometry(&rounded(r, radius))?;
                let made = self.gpu.shapes.CreatePathGeometry()?;
                let sink = made.Open()?;
                shape.CombineWithGeometry(&pane, D2D1_COMBINE_MODE_INTERSECT, None, 0.1, &sink)?;
                sink.Close()?;
                Ok(made)
            };
            if let Ok(cut) = cut() { self.gpu.dc.FillGeometry(&cut, self.color(c), None) }
        }
    }

    /// A slice of a disc that ends at the top and is [part] of it.
    pub fn slice(&self, x: f32, y: f32, r: f32, part: f32, c: Color) {
        if part >= 0.9995 { return self.disc(x, y, r, c) }
        if part <= 0.0 { return }
        let turn = part * std::f32::consts::TAU;
        self.shape([Step::Move(x, y), Step::Line(x - r * turn.sin(), y - r * turn.cos()), Step::Arc(r, part > 0.5, true, x, y - r), Step::Close], None, c);
    }

    pub fn icon(&self, sign: &'static str, x: f32, y: f32, size: f32, c: Color) {
        self.says(rect(x, y, size, size), || What::Sign(sign));
        if self.mute { return }
        let key = sign.as_ptr() as usize;
        let found = self.gpu.icons.borrow().get(&key).cloned();
        let Some(shape) = found.or_else(|| {
            let made = self.gpu.geometry(path(sign)).ok()?;
            self.gpu.icons.borrow_mut().insert(key, made.clone());
            Some(made)
        }) else { return };
        self.mark(rect(x, y, size, size));
        let s = self.scale * self.zoom;
        let k = s * size / 24.0;
        unsafe {
            self.gpu.dc.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x * s + self.x * self.scale, M32: y * s + self.y * self.scale });
            self.gpu.dc.FillGeometry(&shape, self.color(c), None);
        }
        self.place();
    }

    pub fn image(&self, bitmap: &ID2D1Bitmap1, r: Rect) {
        if self.mute { return }
        self.mark(r);
        unsafe { self.gpu.dc.DrawBitmap(bitmap, Some(&corners(r)), self.fade, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) }
    }

    /// The glyph of an app, in the colour that was chosen for them.
    pub fn glyph(&self, bitmap: &ID2D1Bitmap1, r: Rect) {
        if self.mute { return }
        if self.scene.look.icons != Icons::Accent && (self.ink.is_none() || self.scene.look.icons == Icons::Colour) { return self.image(bitmap, r) }
        let c = if self.scene.look.icons == Icons::Accent { bright(self.scene.accent) } else { white(1.0) };
        self.mark(r);
        unsafe {
            let dc = &self.gpu.dc;
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            dc.FillOpacityMask(bitmap, self.color(c), Some(&corners(r)), None);
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    /// A picture that fills a rounded pane and is cut at its edges.
    pub fn photo(&self, bitmap: &ID2D1Bitmap1, r: Rect, radius: f32) {
        if self.mute { return }
        self.mark(r);
        unsafe {
            let size = bitmap.GetSize();
            let by = (r.w / size.width).max(r.h / size.height);
            let Ok(brush) = self.gpu.dc.CreateBitmapBrush(bitmap, None, Some(&D2D1_BRUSH_PROPERTIES {
                opacity: self.fade,
                transform: Matrix3x2 { M11: by, M12: 0.0, M21: 0.0, M22: by, M31: r.x + (r.w - size.width * by) / 2.0, M32: r.y + (r.h - size.height * by) / 2.0 },
            })) else { return };
            brush.SetInterpolationMode1(D2D1_INTERPOLATION_MODE_LINEAR);
            self.gpu.dc.FillRoundedRectangle(&rounded(r, radius), &brush);
        }
    }

    /// Only the outline of a line of text.
    #[allow(clippy::too_many_arguments)]
    pub fn outline(&self, text: &str, x: f32, y: f32, style: Style, c: Color, thick: f32) {
        let Ok(layout) = self.gpu.layout(text, style, 9999.0, 1) else { return };
        let to = Outline { factory: self.gpu.shapes.clone(), dc: self.gpu.dc.clone(), brush: self.color(c).clone(), thick };
        let to: IDWriteTextRenderer = to.into();
        let wide = self.gpu.measure(text, style, 9999.0, 1).0;
        self.mark(rect(x - style.0 / 2.0, y - style.0 / 2.0, wide + style.0, style.high() + style.0));
        unsafe { let _ = layout.Draw(None, &to, x, y); }
        self.place();
    }

    /// Words in a box that is [w] wide. Gives back the room they took.
    pub fn text(&self, text: &str, x: f32, y: f32, w: f32, style: Style, c: Color, side: Side, lines: u32) -> (f32, f32) { self.words(text, x, y, w, style, c, side, lines, false) }

    #[allow(clippy::too_many_arguments)]
    pub fn words(&self, text: &str, x: f32, y: f32, w: f32, style: Style, c: Color, side: Side, lines: u32, struck: bool) -> (f32, f32) {
        let Ok((layout, m)) = self.gpu.line(text, style, w, lines, side, struck) else { return (0.0, 0.0) };
        let cover = (matches!(side, Side::Middle) && !self.gpu.plain()).then(|| self.gpu.cover(text, style, w, lines));
        unsafe {
            // What is seen should be in the middle, not the room it asks for.
            let x = x + cover.map_or(0.0, |r| m.widthIncludingTrailingWhitespace / 2.0 - r.middle().0);
            self.says(rect(x + m.left, y + m.top, m.width, m.height), || What::Text(text.into()));
            if !self.mute && m.lineCount > 0 {
                // Letters may reach out of their line, in some fonts by a lot.
                let far = style.0 * if self.gpu.plain() { 0.3 } else { 0.8 };
                self.mark(rect(x + m.left - far, y + m.top - far, m.width + 2.0 * far, m.height + 2.0 * far));
            }
            if !self.mute { self.gpu.dc.DrawTextLayout(D2D_POINT_2F { x, y }, &layout, self.color(c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) }
        }
        (m.widthIncludingTrailingWhitespace.min(w), style.high() * m.lineCount.min(lines).max(1) as f32)
    }
}

/// Where two of them overlap.
fn meet(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    rect(x, y, (a.right().min(b.right()) - x).max(0.0), (a.bottom().min(b.bottom()) - y).max(0.0))
}

fn corners(r: Rect) -> D2D_RECT_F { D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() } }

fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    D2D1_ROUNDED_RECT { rect: corners(r), radiusX: radius, radiusY: radius }
}

pub fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }
pub fn pcw(text: &[u16]) -> PCWSTR { PCWSTR(text.as_ptr()) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grey_stays_grey_without_glass() {
        for c in [white(1.0), rgb(0x808080, 1.0), rgb(0xB9C7DC, 1.0), rgb(0x050507, 1.0)] {
            let t = tone(c, 0.5, 0.18);
            assert!((t.r - t.b).abs() < 0.03 && (t.r - t.g).abs() < 0.03, "{c:?} {t:?}");
        }
        let blue = tone(rgb(0x3A5CFF, 1.0), 0.5, 0.18);
        assert!(blue.b > blue.r + 0.05);
    }
}

#[cfg(test)]
mod dips {
    use super::*;

    /// Above a film, the one that mixes two wallpapers has to be see-through exactly where the film is to be seen.
    #[test]
    fn a_film_shines_through() -> Result<()> {
        let gpu = Gpu::new()?;
        let (dye, canvas) = (gpu.dye()?, gpu.canvas(160, 90)?);
        let none = [&None, &None, &None, &None];
        for style in 0..6 {
            for (part, mode, clear) in [(0.0, 1.0, false), (1.0, 1.0, true), (0.0, 2.0, true), (1.0, 2.0, false)] {
                let how = Dip { size: [160.0, 90.0], from: [80.0, 45.0], offset: [0.0; 2], unit: 90.0, far: 1.1, part, style: style as f32, mode, seed: 3.0, tone: [1.0, 0.5, 0.2, 1.0] };
                gpu.dip_on(&dye, &canvas, how, none);
                let alpha = unsafe {
                    let from = canvas.view.GetResource()?;
                    let mut copy = None;
                    gpu.device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                        Width: 160, Height: 90, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default()
                    }, None, Some(&mut copy))?;
                    let copy: ID3D11Texture2D = copy.unwrap();
                    gpu.context.CopyResource(&copy, &from);
                    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                    gpu.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                    let all: Vec<u8> = (0..90 * 160).map(|i| *(map.pData as *const u8).add(i / 160 * map.RowPitch as usize + i % 160 * 4 + 3)).collect();
                    gpu.context.Unmap(&copy, 0);
                    all
                };
                let right = if clear { 0 } else { 255 };
                assert!(alpha.iter().all(|a| *a == right), "style {style}, part {part}, mode {mode}: {} to {}", alpha.iter().min().unwrap(), alpha.iter().max().unwrap());
            }
        }
        Ok(())
    }
}
