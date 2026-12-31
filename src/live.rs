//! A film as the wallpaper, or one of Afterglow. A thread of its own makes it on the graphics chip and shows it in a window behind
//! the widgets.
//! The thread that draws glass gets each picture too, so the glass moves along with it.

use crate::gpu::{pcw, wide};
use crate::glow::{self, Glow};
use crate::{send, wall, Mail};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::{Interface, Result, GUID, PROPVARIANT};
use windows::Win32::Foundation::{E_FAIL, HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_SRV_DIMENSION_TEXTURE2D, D3D_SRV_DIMENSION_TEXTURE2DARRAY};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::{Common::*, *};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// Glass follows at most so often. Its bending hides the pictures in between.
const EACH: Duration = Duration::from_millis(30);
/// Every so many pictures of the glass, the blurred copy is made anew.
const FROST: u32 = 3;
/// After so long without anybody seeing it, a film gives back what it needs to play. That is most of its memory.
const TIRED: Duration = Duration::from_secs(5);
/// So long it may look for the place where it stopped, which can lie far behind the last whole picture in the file.
const SEEK: Duration = Duration::from_millis(250);
/// It may go on from another place then. The picture that it stopped at fades into that one.
const FADE: f32 = 0.6;
/// This graphics chip can't show the pictures of its decoder directly. Then each one is copied.
static COPIES: AtomicBool = AtomicBool::new(false);

/// Where a film is shown.
#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub window: isize,
    pub all: RECT,
    pub screens: Vec<RECT>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Film {
    /// The path of a video, or the name of one of Afterglow behind [glow::MARK].
    pub file: String,
    /// The pointer stirs one of Afterglow.
    pub stirs: bool,
    pub place: Place,
    pub glass: Shows,
    pub haze: f32,
    pub blur: f32,
}

/// What glass takes from it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shows { Nothing, Frost, All }

pub enum Do { Show(Film), Rest(bool), Stop }

/// What comes back from the thread.
pub enum News {
    /// The two pictures that glass is made from in turn, as handles for another device.
    Ready([isize; 2]),
    /// The one with the newest picture, and now and then what frost is made from.
    Next(usize, Option<wall::Soft>),
    /// What went wrong, and with which film.
    Failed(String, String),
}

/// Glass has not used the last picture yet. Then it needs no newer one.
pub static BUSY: AtomicBool = AtomicBool::new(false);

pub fn order(what: Do) {
    static TO: std::sync::OnceLock<std::sync::Mutex<Sender<Do>>> = std::sync::OnceLock::new();
    let to = TO.get_or_init(|| {
        let (to, orders) = channel();
        crate::aside(move || run(orders));
        std::sync::Mutex::new(to)
    });
    let _ = to.lock().unwrap().send(what);
}

/// Waits before a film is tried again after the graphics chip was reset.
const AGAIN: Duration = Duration::from_secs(2);

fn run(orders: Receiver<Do>) {
    let mut show: Option<Show> = None;
    // What to try again, when, and how often that went wrong already.
    let mut again: Option<(Film, Instant, u32)> = None;
    // Since when it stands still.
    let mut resting: Option<Instant> = None;
    // Each time Windows puts its player away it forgets a few handles, so that only happens once there is no film any more.
    let mut player: Option<Player> = None;
    loop {
        // While nothing plays it only waits, and costs nothing.
        let due = match (&show, &again) { (Some(s), _) => match resting { None => Some(s.due), Some(since) if s.awake() => Some(since + TIRED), _ => None }, (None, Some(a)) => Some(a.1), _ => None };
        let order = match due {
            Some(due) => match orders.recv_timeout(due.saturating_duration_since(Instant::now())) { Ok(o) => Some(o), Err(RecvTimeoutError::Timeout) => None, Err(_) => return },
            None => match orders.recv() { Ok(o) => Some(o), Err(_) => return },
        };
        let (film, tries) = match order {
            Some(Do::Show(film)) => {
                again = None;
                // Another blur does not start the film anew.
                // And from one of Afterglow to the next only what draws it changes.
                let glows = |f: &Film| f.file.starts_with(glow::MARK);
                if let Some(s) = show.as_mut().filter(|s| s.film.place == film.place && (s.film.file == film.file || glows(&s.film) && glows(&film))) {
                    // It may have woken up for that.
                    if let Some(since) = &mut resting { *since = Instant::now() }
                    match s.tune(film.clone()) { Ok(()) => continue, Err(_) => {} }
                }
                (film, 0)
            }
            Some(Do::Rest(on)) => {
                if resting.is_some() && !on { if let Some(s) = &mut show { s.start = None } }
                resting = on.then(Instant::now);
                continue;
            }
            Some(Do::Stop) => { (show, again) = (None, None); player = None; continue }
            None => match show.as_mut() {
                Some(s) if resting.is_some() => { s.sleep(); continue }
                Some(s) => {
                    let Err(e) = s.next() else { continue };
                    let film = s.film.clone();
                    // A film that does not wake up may lie on a drive that is not ready yet after the PC slept as well.
                    let lost = s.lost() || matches!(s.from, From::Asleep);
                    show = None;
                    if lost { again = Some((film, Instant::now() + AGAIN, 1)) } else { send(Mail::Live(News::Failed(film.file, why(&e)))) }
                    continue;
                }
                None => { let Some((film, _, tries)) = again.take() else { continue }; (film, tries) }
            },
        };
        show = None;
        if film.file.starts_with(glow::MARK) { player = None } else if player.is_none() { player = Player::new().ok() }
        BUSY.store(false, Relaxed);
        // At least one picture is there, also when it has to rest at once.
        let make = || Show::new(film.clone()).and_then(|mut s| { send(Mail::Live(News::Ready(s.handles))); s.next()?; s.next()?; Ok(s) });
        let made = make().or_else(|e| {
            if film.file.starts_with(glow::MARK) || COPIES.swap(true, Relaxed) { return Err(e) }
            BUSY.store(false, Relaxed);
            // If that does not help either, it was the film.
            make().inspect_err(|_| COPIES.store(false, Relaxed))
        });
        if let Some(since) = &mut resting { *since = Instant::now() }
        match made {
            Ok(s) => show = Some(s),
            Err(_) if tries > 0 && tries < 5 => again = Some((film, Instant::now() + AGAIN, tries + 1)),
            Err(e) => send(Mail::Live(News::Failed(film.file, why(&e)))),
        }
    }
}

fn why(e: &windows::core::Error) -> String {
    let code = e.code();
    if [MF_E_UNSUPPORTED_BYTESTREAM_TYPE, MF_E_INVALIDMEDIATYPE, MF_E_TOPO_CODEC_NOT_FOUND, MF_E_UNSUPPORTED_FORMAT, MF_E_END_OF_STREAM].contains(&code) { "Windows can't play this kind of video. An mp4 with H.264 always works.".into() }
    else if code.0 as u32 == 0x8007_0002 || code.0 as u32 == 0x8007_0003 { "The video is not there any more.".into() }
    else { format!("The video could not be played ({:08X}).", code.0) }
}

#[repr(C)]
struct Numbers { mid: [f32; 2], across: [f32; 2], down: [f32; 2], size: [f32; 2], step: [f32; 2], way: [f32; 2], parts: [f32; 2], span: [f32; 2], rich: [f32; 2], last: [f32; 2] }

impl Default for Numbers {
    /// All of the source, just as it is.
    fn default() -> Self { Numbers { mid: [0.5; 2], across: [1.0, 0.0], down: [0.0, 1.0], size: [0.0; 2], step: [0.0; 2], way: [0.0; 2], parts: [0.0; 2], span: [0.0; 2], rich: [0.0; 2], last: [0.0; 2] } }
}

/// Waiting is exact to a millisecond while something plays, instead of up to 15 of them, so that it does not stumble.
struct Exact;
impl Exact { fn new() -> Exact { unsafe { timeBeginPeriod(1); } Exact } }
impl Drop for Exact { fn drop(&mut self) { unsafe { timeEndPeriod(1); } } }

/// Keeps the part of Windows that plays films ready. It has to outlive everything that comes from there.
struct Player;
impl Player { fn new() -> Result<Player> { unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE)? } Ok(Player) } }
impl Drop for Player { fn drop(&mut self) { unsafe { let _ = MFShutdown(); } } }

/// How the pictures of a film come.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Shape {
    size: (u32, u32),
    /// The part of them that is not only padding.
    seen: (u32, u32),
    /// By how many quarters they have to be turned to the right.
    turns: u32,
    /// Light and colours come apart, as they are stored. Then this is how to put them together: parts, span and rich.
    apart: Option<([f32; 2], [f32; 2], f32)>,
}

type Views = [Option<ID3D11ShaderResourceView>; 2];

/// The picture of the film in its own format, and how the shader sees it.
struct Now {
    texture: ID3D11Texture2D,
    views: Views,
    format: DXGI_FORMAT,
    /// It is one of those of the decoder, which must not use it again until the next one is there. With its size and the padding.
    lent: Option<(IMFSample, (u32, u32))>,
}

struct Pane { texture: ID3D11Texture2D, view: ID3D11ShaderResourceView, target: ID3D11RenderTargetView, w: u32, h: u32 }

struct Show {
    film: Film,
    context: ID3D11DeviceContext,
    device: ID3D11Device,
    whole: ID3D11VertexShader,
    lay: ID3D11PixelShader,
    lay_row: ID3D11PixelShader,
    small: ID3D11PixelShader,
    soft: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    chain: IDXGISwapChain1,
    /// Keep the picture in the window.
    _shown: (IDCompositionDevice, IDCompositionTarget, IDCompositionVisual),
    from: From,
    shape: Shape,
    /// The picture that is shown now, once there was one.
    now: Option<Now>,
    /// All pictures of the decoder, and how the shader sees each of them.
    row: Option<(ID3D11Texture2D, Vec<Option<Views>>)>,
    /// Half of the blur, only needed while glass is hazy.
    between: Option<Pane>,
    glass: [Pane; 2],
    handles: [isize; 2],
    turn: usize,
    tiny: Pane,
    read: ID3D11Texture2D,
    waiting: bool,
    count: u32,
    told: Instant,
    /// When the film began, seen from now.
    start: Option<Instant>,
    due: Instant,
    /// The picture that is shown once it is due.
    ahead: Option<IMFSample>,
    /// When that one comes in the film, and up to where pictures are passed over after a sleep.
    at: i64,
    skip: Option<(i64, Instant)>,
    /// The picture that it stopped at, and since when that one fades.
    old: Option<(ID3D11ShaderResourceView, Option<Instant>)>,
    mixes: ID3D11BlendState,
    /// What is drawn on before it is shown, and how it is read from there.
    back: Option<(ID3D11Texture2D, ID3D11RenderTargetView, ID3D11ShaderResourceView)>,
    _exact: Exact,
}

/// Where the pictures come from.
enum From {
    /// The player is the last to go.
    Film(IMFSourceReader, #[allow(dead_code)] IMFDXGIDeviceManager, #[allow(dead_code)] Player),
    /// With where it is drawn, or nothing if that is the window itself, and how many pictures of the screen each one stays.
    Glow(Box<Glow>, Option<ID3D11RenderTargetView>, u32),
    /// The film was closed because nobody sees it.
    Asleep,
}

impl Show {
    fn new(film: Film) -> Result<Show> {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let (from, shape, now) = if film.file.starts_with(glow::MARK) {
                begin(&device, &film)?
            } else {
                let (from, shape) = plays(&device, &film.file)?;
                (from, shape, None)
            };

            let (mut whole, mut lay, mut lay_row, mut small, mut soft, mut numbers) = (None, None, None, None, None, None);
            device.CreateVertexShader(include_bytes!(concat!(env!("OUT_DIR"), "/whole.cso")), None, Some(&mut whole))?;
            device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/lay.cso")), None, Some(&mut lay))?;
            device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/lay_row.cso")), None, Some(&mut lay_row))?;
            device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/small.cso")), None, Some(&mut small))?;
            device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/soft.cso")), None, Some(&mut soft))?;
            device.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size_of::<Numbers>() as u32, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut numbers))?;
            let mut mixes = None;
            let how = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: true.into(), SrcBlend: D3D11_BLEND_BLEND_FACTOR, DestBlend: D3D11_BLEND_INV_BLEND_FACTOR, BlendOp: D3D11_BLEND_OP_ADD, SrcBlendAlpha: D3D11_BLEND_ONE, DestBlendAlpha: D3D11_BLEND_ZERO, BlendOpAlpha: D3D11_BLEND_OP_ADD, RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 };
            device.CreateBlendState(&D3D11_BLEND_DESC { RenderTarget: [how; 8], ..Default::default() }, Some(&mut mixes))?;
            let mut even = None;
            device.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP, AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, ComparisonFunc: D3D11_COMPARISON_NEVER, ..Default::default() }, Some(&mut even))?;
            context.PSSetSamplers(0, Some(&[even]));
            context.VSSetShader(whole.as_ref(), None);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            let all = film.place.all;
            let (w, h) = ((all.right - all.left).max(1) as u32, (all.bottom - all.top).max(1) as u32);
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let chain = factory.CreateSwapChainForComposition(&device, &DXGI_SWAP_CHAIN_DESC1 {
                Width: w, Height: h, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT | DXGI_USAGE_SHADER_INPUT, BufferCount: 2, Scaling: DXGI_SCALING_STRETCH, SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, AlphaMode: DXGI_ALPHA_MODE_IGNORE, ..Default::default()
            }, None)?;
            let board: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = board.CreateTargetForHwnd(HWND(film.place.window as *mut _), true)?;
            let visual = board.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            board.Commit()?;

            let (between, glass, handles) = panes(&device, &film)?;
            let (sw, sh) = wall::small(w as usize, h as usize);
            let tiny = pane(&device, sw as u32, sh as u32, false)?;
            let mut read = None;
            device.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: tiny.w, Height: tiny.h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() }, None, Some(&mut read))?;
            Ok(Show {
                now, from,
                between, glass, handles,
                whole: whole.unwrap(), lay: lay.unwrap(), lay_row: lay_row.unwrap(), small: small.unwrap(), soft: soft.unwrap(), numbers: numbers.unwrap(), read: read.unwrap(),
                _shown: (board, target, visual), chain, shape, turn: 0, tiny, waiting: false, count: 0,
                told: Instant::now() - EACH, start: None, due: Instant::now(), ahead: None, at: 0, skip: None, old: None, mixes: mixes.unwrap(), row: None, back: None, film, context, device, _exact: Exact::new(),
            })
        }
    }

    fn lost(&self) -> bool { unsafe { self.device.GetDeviceRemovedReason().is_err() } }

    fn awake(&self) -> bool { matches!(self.from, From::Film(..)) }

    /// Closes the film and remembers where it was. The window and the glass keep the last picture.
    fn sleep(&mut self) {
        if !self.awake() { return }
        crate::trace(|| "the film sleeps".into());
        (self.ahead, self.now, self.row, self.old) = (None, None, None, None);
        // What the graphics chip was still busy with goes first, then the decoder.
        unsafe { self.context.Flush() }
        self.from = From::Asleep;
        unsafe { self.context.Flush() }
        if let Ok(d) = self.device.cast::<IDXGIDevice3>() { unsafe { d.Trim() } }
    }

    /// Opens it again where it was.
    fn wake(&mut self) -> Result<()> {
        if !matches!(self.from, From::Asleep) { return Ok(()) }
        crate::trace(|| "the film wakes up".into());
        let (from, shape) = plays(&self.device, &self.film.file)?;
        // The last pictures can lie behind the end that the file speaks of, and some films can't be wound at all. Those begin anew.
        let there = if let From::Film(reader, ..) = &from { unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(self.at)).is_ok() } } else { false };
        (self.from, self.shape, self.start, self.skip) = (from, shape, None, there.then(|| (self.at, Instant::now())));
        self.old = self.still().ok();
        Ok(())
    }

    /// A copy of the picture that is in the window.
    fn still(&self) -> Result<(ID3D11ShaderResourceView, Option<Instant>)> {
        unsafe {
            // The first one is drawn on next, so the other one is what can be seen.
            let shown: ID3D11Texture2D = self.chain.GetBuffer(1)?;
            let mut about = D3D11_TEXTURE2D_DESC::default();
            shown.GetDesc(&mut about);
            let copy = pane(&self.device, about.Width, about.Height, false)?;
            self.context.CopyResource(&copy.texture, &shown);
            Ok((copy.view, None))
        }
    }

    /// Glass is made differently now.
    fn tune(&mut self, film: Film) -> Result<()> {
        if film.file != self.film.file {
            let (from, shape, now) = begin(&self.device, &film)?;
            (self.from, self.shape, self.now) = (from, shape, now);
            // The one who asked forgot the pictures of the last one.
            send(Mail::Live(News::Ready(self.handles)));
            (self.film, self.count, self.told) = (film.clone(), 0, Instant::now() - EACH);
            self.next()?;
        }
        if part(&film) != part(&self.film) || film.haze > 0.01 && self.film.haze <= 0.01 {
            (self.between, self.glass, self.handles) = panes(&self.device, &film)?;
            // What is on its way was made from the old ones.
            self.turn = 0;
            send(Mail::Live(News::Ready(self.handles)));
        }
        self.film = film;
        self.count = 0;
        self.told = Instant::now() - EACH;
        // While it rests, the picture that is there is shown once more.
        if self.now.is_some() { return self.present() }
        // Asleep it has none, and drawn on the window it is not kept.
        self.next()?;
        if self.awake() { self.next()? }
        Ok(())
    }

    /// Shows the picture that is due, and finds out when the next one is.
    fn next(&mut self) -> Result<()> {
        self.wake()?;
        self.behind()?;
        if let From::Glow(glow, to, _) = &mut self.from {
            let began = Instant::now();
            let Some(to) = to.as_ref().or(self.back.as_ref().map(|b| &b.1)) else { return Ok(()) };
            unsafe { glow.draw(&self.context, to, &self.film.place.screens, self.film.stirs) }
            // Showing it waits for the screen, which keeps the time. This only holds it back if nothing makes it wait.
            self.due = began + Duration::from_millis(25);
            return self.present();
        }
        if let Some(sample) = self.ahead.take() { self.show(sample)? }
        let From::Film(reader, ..) = &self.from else { return Ok(()) };
        let mut again = 0;
        loop {
            let (mut flags, mut at, mut sample) = (0u32, 0i64, None);
            unsafe { reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))? }
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 { return Err(E_FAIL.into()) }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                // From the start again. A film without a single picture would do that forever.
                again += 1;
                if again > 2 { return Err(E_FAIL.into()) }
                unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(0i64))? }
                (self.start, self.skip) = (None, None);
                continue;
            }
            let Some(sample) = sample else { continue };
            let now = Instant::now();
            // Up to where it was before its sleep nothing is shown.
            if let Some((to, since)) = self.skip { if at < to && now - since < SEEK { let _ = self.done(&sample); continue } self.skip = None }
            self.at = at;
            let from = *self.start.get_or_insert_with(|| now.checked_sub(Duration::from_nanos(at.max(0) as u64 * 100)).unwrap_or(now));
            self.due = from + Duration::from_nanos(at.max(0) as u64 * 100);
            // After a hold-up it does not hurry to catch up.
            if now > self.due + Duration::from_millis(120) { self.start = None; self.due = now }
            self.ahead = Some(sample);
            return Ok(());
        }
    }

    /// Waits until the graphics chip has decoded a picture that is only passed over. Many of them would pile up there otherwise, and
    /// that memory is not given back while the film plays.
    fn done(&self, sample: &IMFSample) -> Result<()> {
        unsafe {
            let Ok(b) = sample.GetBufferByIndex(0)?.cast::<IMFDXGIBuffer>() else { return Ok(()) };
            let mut texture = std::ptr::null_mut();
            b.GetResource(&ID3D11Texture2D::IID, &mut texture)?;
            let texture = ID3D11Texture2D::from_raw(texture);
            let mut about = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut about);
            // Decoding has a queue of its own. Only what uses the picture has to wait for it, so a corner of it is copied.
            let (mut corner, mut asked, mut done): (Option<ID3D11Texture2D>, Option<ID3D11Query>, i32) = (None, None, 0);
            self.device.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: 2, Height: 2, MipLevels: 1, ArraySize: 1, Format: about.Format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() }, None, Some(&mut corner))?;
            self.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut asked))?;
            let (corner, asked) = (corner.unwrap(), asked.unwrap());
            self.context.CopySubresourceRegion(&corner, 0, 0, 0, 0, &texture, b.GetSubresourceIndex()?, Some(&D3D11_BOX { left: 0, top: 0, front: 0, right: 2, bottom: 2, back: 1 }));
            self.context.End(&asked);
            // That takes less than the shortest sleep.
            while self.context.GetData(&asked, Some(&mut done as *mut _ as *mut _), 4, 0).is_ok() && done == 0 { std::thread::yield_now() }
            Ok(())
        }
    }

    fn show(&mut self, sample: IMFSample) -> Result<()> {
        unsafe {
            let buffer = sample.GetBufferByIndex(0)?;
            let (w, h) = self.shape.size;
            match buffer.cast::<IMFDXGIBuffer>() {
                Ok(b) => {
                    let mut texture = std::ptr::null_mut();
                    b.GetResource(&ID3D11Texture2D::IID, &mut texture)?;
                    let texture = ID3D11Texture2D::from_raw(texture);
                    // Between different formats nothing would be copied, and nobody would say so.
                    let mut about = D3D11_TEXTURE2D_DESC::default();
                    texture.GetDesc(&mut about);
                    if self.now.is_none() { crate::trace(|| format!("the decoder has {} pictures of {}x{}, bound as {:x}", about.ArraySize, about.Width, about.Height, about.BindFlags)) }
                    let which = b.GetSubresourceIndex()? / about.MipLevels.max(1);
                    if self.shape.apart.is_some() && about.Format == DXGI_FORMAT_NV12 && about.BindFlags & D3D11_BIND_SHADER_RESOURCE.0 as u32 != 0 {
                        let views = self.lent(&texture, which, about.ArraySize)?;
                        // The last one goes back to the decoder with this.
                        self.now = Some(Now { texture, views, format: about.Format, lent: Some((sample, (about.Width, about.Height))) });
                        return self.present();
                    }
                    let to = self.room(about.Format)?;
                    let part = D3D11_BOX { left: 0, top: 0, front: 0, right: w.min(about.Width), bottom: h.min(about.Height), back: 1 };
                    self.context.CopySubresourceRegion(&to, 0, 0, 0, 0, &texture, b.GetSubresourceIndex()?, Some(&part));
                }
                Err(_) => {
                    // Decoded without the graphics chip.
                    let to = self.room(if self.shape.apart.is_some() { DXGI_FORMAT_NV12 } else { DXGI_FORMAT_B8G8R8X8_UNORM })?;
                    let (mut data, mut long) = (std::ptr::null_mut(), 0);
                    buffer.Lock(&mut data, None, Some(&mut long))?;
                    let line = if self.shape.apart.is_some() { long / 3 * 2 / h.max(1) } else { long / h.max(1) };
                    if line >= if self.shape.apart.is_some() { w } else { w * 4 } { self.context.UpdateSubresource(&to, 0, None, data as *const _, line, 0) }
                    buffer.Unlock()?;
                }
            }
        }
        // The decoder can use its picture again.
        drop(sample);
        self.present()
    }

    /// Shows the picture that is there on the desktop, and hands it to the glass when that is ready for another one.
    fn present(&mut self) -> Result<()> {
        unsafe {
            self.behind()?;
            if let Some((_, since)) = &mut self.old { if since.get_or_insert_with(Instant::now).elapsed().as_secs_f32() >= FADE { self.old = None } }
            let c = &self.context;
            let glass = self.told.elapsed() >= EACH && !BUSY.load(Relaxed) && (self.film.glass != Shows::Nothing || self.count < 3);
            let turn = self.turn ^ 1;
            let Some((back, view, seen)) = self.back.as_ref() else { return Ok(()) };
            // It is laid out once, and copied from there.
            let sharp = &self.glass[turn];
            if matches!(self.from, From::Glow(_, None, _)) {
                // It is on the window already.
                if glass && part(&self.film) == 1 { c.CopyResource(&sharp.texture, back) }
                else if glass {
                    let (all, k) = (self.film.place.all, part(&self.film) as f32);
                    self.pass_at(&self.lay, &[Some(seen.clone()), None], &sharp.target, [0.0, 0.0, (all.right - all.left) as f32 / k, (all.bottom - all.top) as f32 / k], Numbers::default());
                }
            } else if glass && part(&self.film) == 1 {
                self.lay_out(&sharp.target, 1);
                c.CopyResource(back, &sharp.texture);
            } else {
                self.lay_out(view, 1);
                if glass { self.lay_out(&sharp.target, part(&self.film)) }
            }
            self.chain.Present(if let From::Glow(_, _, lasts) = self.from { lasts } else { 0 }, DXGI_PRESENT(0)).ok()?;
            if !glass { return Ok(()) }

            // The blurred copy is read one round later, so nothing has to wait for the graphics chip.
            let mut soft = None;
            if self.waiting {
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                if c.Map(&self.read, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut map)).is_ok() {
                    let (w, h) = (self.tiny.w as usize, self.tiny.h as usize);
                    let mut pixels = Vec::with_capacity(w * h * 4);
                    for y in 0..h { pixels.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), w * 4)) }
                    c.Unmap(&self.read, 0);
                    self.waiting = false;
                    soft = Some(wall::soft(pixels, w, h, self.film.blur));
                }
            }
            if !self.waiting && (self.count % FROST == 0 || self.count < 2) {
                self.pass(&self.small, &sharp.view, &self.tiny.target, (self.tiny.w, self.tiny.h), Numbers { size: [1.0 / self.tiny.w as f32, 1.0 / self.tiny.h as f32], ..Default::default() });
                c.CopyResource(&self.read, &self.tiny.texture);
                self.waiting = true;
            }
            // Last, because frost is made from the sharp one.
            if let Some(between) = &self.between {
                let by = wall::reach(self.film.haze) / wall::coarse(self.film.haze) as f32 / 6.0;
                let step = [1.0 / between.w as f32, 1.0 / between.h as f32];
                // One round across and one down look like one soft lens.
                self.pass(&self.soft, &sharp.view, &between.target, (between.w, between.h), Numbers { step, way: [by, 0.0], ..Default::default() });
                self.pass(&self.soft, &between.view, &sharp.target, (sharp.w, sharp.h), Numbers { step, way: [0.0, by], ..Default::default() });
            }
            c.Flush();
            self.count = self.count.wrapping_add(1);
            self.turn = turn;
            self.told = Instant::now();
            BUSY.store(true, Relaxed);
            send(Mail::Live(News::Next(turn, soft)));
            Ok(())
        }
    }

    /// What is drawn on next. That is always the first one of the window, so it is only asked for once.
    fn behind(&mut self) -> Result<()> {
        if self.back.is_some() { return Ok(()) }
        unsafe {
            let (back, mut target, mut view): (ID3D11Texture2D, _, _) = (self.chain.GetBuffer(0)?, None, None);
            self.device.CreateRenderTargetView(&back, None, Some(&mut target))?;
            self.device.CreateShaderResourceView(&back, None, Some(&mut view))?;
            self.back = target.zip(view).map(|(t, v)| (back, t, v));
        }
        Ok(())
    }

    /// How the shader sees picture [which] of the decoder. Each one is only asked for once.
    fn lent(&mut self, all: &ID3D11Texture2D, which: u32, many: u32) -> Result<Views> {
        if self.row.as_ref().is_none_or(|r| r.0 != *all) { self.row = Some((all.clone(), vec![None; many as usize])) }
        let Some(place) = self.row.as_mut().and_then(|r| r.1.get_mut(which as usize)) else { return Err(E_FAIL.into()) };
        if let Some(v) = place { return Ok(v.clone()) }
        let view = |format| -> Result<Option<ID3D11ShaderResourceView>> {
            let mut view = None;
            let how = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: format, ViewDimension: D3D_SRV_DIMENSION_TEXTURE2DARRAY, Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2DArray: D3D11_TEX2D_ARRAY_SRV { MostDetailedMip: 0, MipLevels: 1, FirstArraySlice: which, ArraySize: 1 } } };
            unsafe { self.device.CreateShaderResourceView(all, Some(&how), Some(&mut view))? }
            Ok(view)
        };
        let views = [view(DXGI_FORMAT_R8_UNORM)?, view(DXGI_FORMAT_R8G8_UNORM)?];
        *place = Some(views.clone());
        Ok(views)
    }

    /// Where a copy of a picture of the film goes, in its own format.
    fn room(&mut self, format: DXGI_FORMAT) -> Result<ID3D11Texture2D> {
        if self.now.as_ref().is_none_or(|n| n.format != format || n.lent.is_some()) {
            let (w, h) = self.shape.size;
            let mut texture = None;
            let about = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
            unsafe { self.device.CreateTexture2D(&about, None, Some(&mut texture))? }
            let texture: ID3D11Texture2D = texture.unwrap();
            let view = |format| -> Result<Option<ID3D11ShaderResourceView>> {
                let mut view = None;
                let how = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: format, ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D, Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 } } };
                unsafe { self.device.CreateShaderResourceView(&texture, Some(&how), Some(&mut view))? }
                Ok(view)
            };
            let views = if format == DXGI_FORMAT_NV12 { [view(DXGI_FORMAT_R8_UNORM)?, view(DXGI_FORMAT_R8G8_UNORM)?] } else { [view(format)?, None] };
            self.now = Some(Now { texture, views, format, lent: None });
        }
        Ok(self.now.as_ref().unwrap().texture.clone())
    }

    /// Fills every screen with the film, cut at the longer side. The picture is [k] times smaller than the screens.
    unsafe fn lay_out(&self, to: &ID3D11RenderTargetView, k: u32) {
        let (all, Some(now)) = (self.film.place.all, &self.now) else { return };
        let k = k as f32;
        let Shape { size, seen, turns, apart } = self.shape;
        // The decoder rounds up the size of its pictures.
        let real = now.lent.as_ref().map_or(size, |l| l.1);
        let (tw, th) = (real.0 as f32, real.1 as f32);
        let (how, dot, last) = if now.lent.is_some() { (&self.lay_row, [1.0 / tw, 1.0 / th], [size.0.min(real.0) as f32 / tw, size.1.min(real.1) as f32 / th]) } else { (&self.lay, [0.0; 2], [0.0; 2]) };
        // Seen from the screen, a film that lies on its side is as wide as it was high.
        let (fw, fh) = if turns % 2 == 1 { (seen.1 as f32, seen.0 as f32) } else { (seen.0 as f32, seen.1 as f32) };
        let (c, s) = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][turns as usize % 4];
        let (parts, span, rich) = apart.unwrap_or(([0.0; 2], [0.0; 2], 0.0));
        for r in &self.film.place.screens {
            let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
            let by = (w / fw).max(h / fh);
            let (pw, ph) = (w / by, h / by);
            let n = Numbers { mid: [seen.0 as f32 / 2.0 / tw, seen.1 as f32 / 2.0 / th], across: [pw * c / tw, -pw * s / th], down: [ph * s / tw, ph * c / th], parts, span, rich: [rich, 0.0], size: dot, last, ..Default::default() };
            self.pass_at(how, &now.views, to, [(r.left - all.left) as f32 / k, (r.top - all.top) as f32 / k, w / k, h / k], n);
        }
        if let Some((old, Some(since))) = &self.old {
            let t = (since.elapsed().as_secs_f32() / FADE).min(1.0);
            self.context.OMSetBlendState(&self.mixes, Some(&[1.0 - t * t * (3.0 - 2.0 * t); 4]), u32::MAX);
            self.pass_at(&self.lay, &[Some(old.clone()), None], to, [0.0, 0.0, (all.right - all.left) as f32 / k, (all.bottom - all.top) as f32 / k], Numbers::default());
            self.context.OMSetBlendState(None, None, u32::MAX);
        }
    }

    unsafe fn pass(&self, how: &ID3D11PixelShader, from: &ID3D11ShaderResourceView, to: &ID3D11RenderTargetView, size: (u32, u32), numbers: Numbers) { self.pass_at(how, &[Some(from.clone()), None], to, [0.0, 0.0, size.0 as f32, size.1 as f32], numbers) }

    unsafe fn pass_at(&self, how: &ID3D11PixelShader, from: &[Option<ID3D11ShaderResourceView>; 2], to: &ID3D11RenderTargetView, at: [f32; 4], numbers: Numbers) {
        let c = &self.context;
        c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
        c.PSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
        c.UpdateSubresource(&self.numbers, 0, None, &numbers as *const _ as *const _, 0, 0);
        c.VSSetShader(&self.whole, None);
        c.PSSetShader(how, None);
        c.PSSetShaderResources(0, Some(from));
        c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: at[0], TopLeftY: at[1], Width: at[2], Height: at[3], MinDepth: 0.0, MaxDepth: 1.0 }]));
        c.Draw(3, 0);
        c.OMSetRenderTargets(None, None);
        // The decoder may write on it next, or another pass.
        c.PSSetShaderResources(0, Some(&[None, None]));
    }
}

impl Drop for Show {
    fn drop(&mut self) {
        unsafe {
            (self.ahead, self.now, self.row, self.back) = (None, None, None, None);
            let _ = self._shown.2.SetContent(None);
            let _ = self._shown.0.Commit();
            self.context.ClearState();
            self.context.Flush();
        }
    }
}

/// A film, ready to play.
fn plays(device: &ID3D11Device, file: &str) -> Result<(From, Shape)> {
    let player = Player::new()?;
    let (mut token, mut manager) = (0, None);
    unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager)? }
    let manager = manager.unwrap();
    unsafe { manager.ResetDevice(device, token)? }
    let (reader, shape) = open(file, &manager)?;
    Ok((From::Film(reader, manager, player), shape))
}

/// One of Afterglow, and where it is drawn.
fn begin(device: &ID3D11Device, film: &Film) -> Result<(From, Shape, Option<Now>)> {
    let glow = Glow::new(device, glow::of(&film.file).ok_or(windows::core::Error::from(E_FAIL))?, &film.place.screens)?;
    let size = glow.size;
    let shape = Shape { size, seen: size, turns: 0, apart: None };
    let lasts = (1.0 / glow::RATE / crate::beat()).round().clamp(1.0, 4.0) as u32;
    let all = film.place.all;
    // As large as the only screen, it needs no picture in between.
    if film.place.screens.len() == 1 && size == ((all.right - all.left).max(1) as u32, (all.bottom - all.top).max(1) as u32) { return Ok((From::Glow(Box::new(glow), None, lasts), shape, None)) }
    let p = pane(device, size.0, size.1, false)?;
    Ok((From::Glow(Box::new(glow), Some(p.target), lasts), shape, Some(Now { texture: p.texture, views: [Some(p.view), None], format: DXGI_FORMAT_B8G8R8A8_UNORM, lent: None })))
}

/// How much smaller than the screens the pictures for the glass are.
fn part(film: &Film) -> u32 { match film.glass { Shows::All if film.haze > 0.01 => wall::coarse(film.haze), Shows::All => 1, _ => 4 } }

/// The pictures for the glass: the two it gets in turn, their handles, and for hazy glass one more to blur them.
#[allow(clippy::type_complexity)]
fn panes(device: &ID3D11Device, film: &Film) -> Result<(Option<Pane>, [Pane; 2], [isize; 2])> {
    let all = film.place.all;
    let (w, h, k) = ((all.right - all.left).max(1) as u32, (all.bottom - all.top).max(1) as u32, part(film));
    let (w, h) = ((w / k).max(1), (h / k).max(1));
    let glass = [pane(device, w, h, true)?, pane(device, w, h, true)?];
    let mut handles = [0; 2];
    for (g, to) in glass.iter().zip(&mut handles) { *to = unsafe { g.texture.cast::<IDXGIResource>()?.GetSharedHandle()?.0 as isize } }
    let hazy = film.glass == Shows::All && film.haze > 0.01;
    Ok((if hazy { Some(pane(device, w, h, false)?) } else { None }, glass, handles))
}

fn pane(device: &ID3D11Device, w: u32, h: u32, shared: bool) -> Result<Pane> {
    unsafe {
        let (mut texture, mut view, mut target) = (None, None, None);
        device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
            Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32, MiscFlags: if shared { D3D11_RESOURCE_MISC_SHARED.0 as u32 } else { 0 }, ..Default::default()
        }, None, Some(&mut texture))?;
        let texture = texture.unwrap();
        device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
        device.CreateRenderTargetView(&texture, None, Some(&mut target))?;
        Ok(Pane { texture, view: view.unwrap(), target: target.unwrap(), w, h })
    }
}

/// Opens a film. Its pictures come as they are stored, which costs the least, or else as plain colours.
fn open(file: &str, manager: &IMFDXGIDeviceManager) -> Result<(IMFSourceReader, Shape)> { ask(file, manager, true).or_else(|_| ask(file, manager, false)) }

fn ask(file: &str, manager: &IMFDXGIDeviceManager, stored: bool) -> Result<(IMFSourceReader, Shape)> {
    unsafe {
        let mut with = None;
        MFCreateAttributes(&mut with, 6)?;
        let with = with.unwrap();
        with.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, manager)?;
        with.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        // Fewer pictures wait decoded in memory.
        with.SetUINT32(&MF_LOW_LATENCY, 1)?;
        // Without a word Windows makes them for encoding a film as well, and then they need twice the memory. Glass and the window can
        // read these directly.
        if stored && !COPIES.load(Relaxed) { with.SetUINT32(&MF_SOURCE_READER_D3D11_BIND_FLAGS, (D3D11_BIND_DECODER | D3D11_BIND_SHADER_RESOURCE).0 as u32)? }
        if !stored { with.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)? }
        let reader = MFCreateSourceReaderFromURL(pcw(&wide(file)), &with)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(VIDEO, true)?;
        let native = reader.GetNativeMediaType(VIDEO, 0)?;
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, if stored { &MFVideoFormat_NV12 } else { &MFVideoFormat_RGB32 })?;
        reader.SetCurrentMediaType(VIDEO, None, &kind)?;
        let now = reader.GetCurrentMediaType(VIDEO)?;
        let both = now.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let size = ((both >> 32) as u32, both as u32);
        if size.0 == 0 || size.1 == 0 || stored && (size.0 % 2 == 1 || size.1 % 2 == 1) { return Err(E_FAIL.into()) }
        let mut part = MFVideoArea::default();
        let bytes = std::slice::from_raw_parts_mut(&mut part as *mut _ as *mut u8, size_of::<MFVideoArea>());
        let seen = if now.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None).is_ok() && part.Area.cx > 0 && part.Area.cy > 0 { ((part.Area.cx as u32).min(size.0), (part.Area.cy as u32).min(size.1)) } else { size };
        let about = |what: &GUID| now.GetUINT32(what).or_else(|_| native.GetUINT32(what)).unwrap_or(0);
        // Plain colours were turned already.
        let turns = if stored { about(&MF_MT_VIDEO_ROTATION) / 90 % 4 } else { 0 };
        let apart = stored.then(|| {
            // 2 is BT.601, 4 and 5 are BT.2020. Small films without a word on it are made like television used to be.
            let parts = match about(&MF_MT_YUV_MATRIX) {
                2 => [0.299, 0.114],
                4 | 5 => [0.2627, 0.0593],
                0 if seen.0.max(seen.1) < 1000 => [0.299, 0.114],
                _ => [0.2126, 0.0722],
            };
            if about(&MF_MT_VIDEO_NOMINAL_RANGE) == MFNominalRange_0_255.0 as u32 { (parts, [0.0, 1.0], 1.0) } else { (parts, [16.0 / 255.0, 255.0 / 219.0], 255.0 / 224.0) }
        });
        crate::trace(|| format!("film {size:?} seen {seen:?} turns {turns} apart {apart:?}"));
        Ok((reader, Shape { size, seen, turns, apart }))
    }
}
