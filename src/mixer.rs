//! How loud each program is, through which speakers everything plays, and what was plugged in. One thread asks Windows.

use crate::{send, Mail};
use std::sync::{mpsc, Mutex};
use windows::core::{implement, interface, IUnknown, IUnknown_Vtbl, Interface, Result, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPROPKEY, DEVPROPTYPE};
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND};
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

/// A program that plays something. All its windows count as one.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    /// Its program. Empty for the sounds of Windows itself.
    pub exe: String,
    pub name: String,
    pub loud: f32,
    pub muted: bool,
}

/// Speakers, headphones, a screen with sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Outlet {
    pub id: String,
    pub name: String,
    pub used: bool,
    /// Headphones, not speakers.
    pub worn: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mix {
    pub voices: Vec<Voice>,
    pub outlets: Vec<Outlet>,
}

pub enum Ask {
    /// Only so that it hears about what is plugged in.
    Listen,
    Look,
    Loud(String, f32),
    Mute(String, bool),
    /// Everything plays there from now on.
    Out(String),
    Came(String),
}

static ASK: Mutex<Option<mpsc::Sender<Ask>>> = Mutex::new(None);

pub fn ask(what: Ask) {
    if !crate::pretended().is_empty() { return pretend(what) }
    let mut line = ASK.lock().unwrap();
    if line.is_none() {
        let (sender, questions) = mpsc::channel();
        *line = Some(sender);
        crate::aside(move || { let _ = work(questions); });
    }
    let _ = line.as_ref().unwrap().send(what);
}

/// What a program calls itself, or the name of its file.
pub fn title(exe: &str) -> String {
    if exe.is_empty() { return "Windows".into() }
    let told = || unsafe {
        let file = crate::gpu::wide(exe);
        let mut data = vec![0u8; GetFileVersionInfoSizeW(PCWSTR(file.as_ptr()), None) as usize];
        if data.is_empty() { return None }
        GetFileVersionInfoW(PCWSTR(file.as_ptr()), 0, data.len() as u32, data.as_mut_ptr() as *mut _).ok()?;
        let ask = |what: &str| {
            let what = crate::gpu::wide(what);
            let (mut at, mut n) = (std::ptr::null_mut(), 0u32);
            (VerQueryValueW(data.as_ptr() as *const _, PCWSTR(what.as_ptr()), &mut at, &mut n).as_bool() && n > 0 && !at.is_null()).then_some((at, n as usize))
        };
        let tongue = ask("\\VarFileInfo\\Translation").filter(|t| t.1 >= 4)?.0 as *const u16;
        let (text, n) = ask(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", *tongue, *tongue.add(1)))?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(text as *const u16, n));
        Some(text.trim_end_matches('\0').trim().to_string()).filter(|t| !t.is_empty() && t.chars().count() < 40)
    };
    told().unwrap_or_else(|| {
        let name = exe.rsplit('\\').next().unwrap_or(exe);
        let name = name.rsplit_once('.').map_or(name, |n| n.0);
        name.chars().take(1).flat_map(char::to_uppercase).chain(name.chars().skip(1)).collect()
    })
}

/// While trying things out nobody's sound changes.
fn pretend(what: Ask) {
    static NOW: Mutex<Option<Mix>> = Mutex::new(None);
    let mut now = NOW.lock().unwrap();
    let mix = now.get_or_insert_with(|| Mix {
        voices: [("C:\\s\\Spotify.exe", 0.62), ("C:\\b\\brave.exe", 0.4), ("C:\\d\\Discord.exe", 1.0), ("", 0.8)].map(|(e, l)| Voice { exe: e.into(), name: title(e), loud: l, muted: false }).to_vec(),
        outlets: [("Speakers", true), ("WH-1000XM4", false)].map(|(n, u)| Outlet { id: n.into(), name: n.into(), used: u, worn: !u }).to_vec(),
    });
    match what {
        Ask::Loud(exe, to) => for v in &mut mix.voices { if v.exe == exe { (v.loud, v.muted) = (to, false) } },
        Ask::Mute(exe, on) => for v in &mut mix.voices { if v.exe == exe { v.muted = on } },
        Ask::Out(id) => for o in &mut mix.outlets { o.used = o.id == id },
        Ask::Listen => {
            if let Ok(name) = std::env::var("SERENITY_EARS") { crate::aside(move || { std::thread::sleep(std::time::Duration::from_secs(4)); send(Mail::Ears(name, Some(80), true)) }) }
            return;
        }
        Ask::Look | Ask::Came(_) => {}
    }
    send(Mail::Mix(mix.clone()));
}

/// The only way to choose the speakers from a program. Windows has no official one, so every program that can do it uses this.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn a(&self) -> HRESULT;
    fn b(&self) -> HRESULT;
    fn c(&self) -> HRESULT;
    fn d(&self) -> HRESULT;
    fn e(&self) -> HRESULT;
    fn f(&self) -> HRESULT;
    fn g(&self) -> HRESULT;
    fn h(&self) -> HRESULT;
    fn i(&self) -> HRESULT;
    fn j(&self) -> HRESULT;
    fn choose(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[implement(IMMNotificationClient)]
struct Plugged;

impl IMMNotificationClient_Impl for Plugged_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> Result<()> {
        if state == DEVICE_STATE_ACTIVE { if let Ok(id) = unsafe { id.to_string() } { ask(Ask::Came(id)) } } else { ask(Ask::Look) }
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        // The sound that Yugen shows is that of the new one.
        if flow == eRender && role == eMultimedia { crate::status::ask(crate::status::Ask::Look); ask(Ask::Look) }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> { Ok(()) }
}

unsafe fn own(raw: PWSTR) -> String {
    let text = raw.to_string().unwrap_or_default();
    CoTaskMemFree(Some(raw.0 as *const _));
    text
}

unsafe fn sessions(all: &IMMDeviceEnumerator) -> Result<Vec<(String, ISimpleAudioVolume)>> {
    let manager: IAudioSessionManager2 = all.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)?;
    let list = manager.GetSessionEnumerator()?;
    let mut found = Vec::new();
    for i in 0..list.GetCount()? {
        let Ok(one) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
        if one.GetState().is_ok_and(|s| s == AudioSessionStateExpired) { continue }
        let mut exe = String::new();
        if one.IsSystemSoundsSession().0 != 0 {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, one.GetProcessId().unwrap_or(0)) else { continue };
            let mut text = [0u16; 512];
            let mut n = text.len() as u32;
            if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut n).is_ok() { exe = String::from_utf16_lossy(&text[..n as usize]) }
            let _ = CloseHandle(process);
            if exe.is_empty() { continue }
        }
        if let Ok(v) = one.cast() { found.push((exe, v)) }
    }
    Ok(found)
}

const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 };
const FULL: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc), pid: 6 };
const FORM: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };
const BOX: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c), pid: 2 };

/// The name of a device: that of the thing itself, or of the plug when that says nothing.
unsafe fn name(device: &IMMDevice) -> String {
    let Ok(store) = device.OpenPropertyStore(STGM_READ) else { return String::new() };
    let read = |key| store.GetValue(key).ok().map(|v| v.to_string()).unwrap_or_default();
    let (plug, thing) = (read(&NAME), read(&FULL));
    let dull = thing.is_empty() || ["realtek", "high definition", "usb audio", "conexant", "intel", "nvidia", "amd "].iter().any(|d| thing.to_lowercase().contains(d));
    if dull { plug } else { thing }
}

unsafe fn outlets(all: &IMMDeviceEnumerator) -> Result<Vec<Outlet>> {
    let used = all.GetDefaultAudioEndpoint(eRender, eMultimedia).and_then(|d| d.GetId()).map(|i| own(i)).unwrap_or_default();
    let list = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
    Ok((0..list.GetCount()?).filter_map(|i| { let d = list.Item(i).ok()?; let id = own(d.GetId().ok()?); let name = name(&d); Some(Outlet { used: id == used, worn: shape(&d, &name).0, name, id }) }).collect())
}

/// Whether it is worn, and whether it is a screen or a digital plug: those come and go with the screen.
unsafe fn shape(device: &IMMDevice, name: &str) -> (bool, bool) {
    let what = device.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(&FORM)).map(|v| v.to_string()).unwrap_or_default();
    (matches!(what.as_str(), "3" | "5") || worn(name), matches!(what.as_str(), "8" | "9"))
}

/// What the name of a thing says, because some headphones call themselves speakers.
fn worn(name: &str) -> bool { let n = name.to_lowercase(); ["headphone", "headset", "earbud", "earphone", "buds", "pods", "wh-", "wf-"].iter().any(|w| n.contains(w)) }

/// How full the battery of a device is, when it tells Windows. All parts of one thing are in the same "container".
unsafe fn battery(device: &IMMDevice) -> Option<u8> {
    let value = device.OpenPropertyStore(STGM_READ).ok()?.GetValue(&BOX).ok()?;
    let raw = value.as_raw();
    // 72 is a GUID.
    if raw.Anonymous.Anonymous.vt != 72 { return None }
    let thing = *(raw.Anonymous.Anonymous.Anonymous.puuid as *const GUID).as_ref()?;
    // Parts of the computer itself have none.
    if thing == GUID::from_u128(0x00000000_0000_0000_ffff_ffffffffffff) { return None }
    let list = SetupDiGetClassDevsW(None, None, HWND::default(), DIGCF_ALLCLASSES | DIGCF_PRESENT).ok()?;
    let within = DEVPROPKEY { fmtid: BOX.fmtid, pid: 2 };
    let full = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
    let mut found = None;
    for i in 0.. {
        let mut one = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if SetupDiEnumDeviceInfo(list, i, &mut one).is_err() { break }
        let mut kind = DEVPROPTYPE::default();
        let (mut id, mut level) = ([0u8; 16], [0u8; 1]);
        if SetupDiGetDevicePropertyW(list, &one, &within, &mut kind, Some(&mut id), None, 0).is_err() || std::mem::transmute::<[u8; 16], GUID>(id) != thing { continue }
        if SetupDiGetDevicePropertyW(list, &one, &full, &mut kind, Some(&mut level), None, 0).is_ok() && level[0] <= 100 { found = Some(level[0]); break }
    }
    let _ = SetupDiDestroyDeviceInfoList(list);
    found
}

fn work(questions: mpsc::Receiver<Ask>) -> Result<()> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let plugged: IMMNotificationClient = Plugged.into();
        all.RegisterEndpointNotificationCallback(&plugged)?;
        while let Ok(first) = questions.recv() {
            let mut asks = vec![first];
            // A slider sends more than Windows can follow, so only the newest counts.
            while let Ok(next) = questions.try_recv() { if let (Some(Ask::Loud(a, _)), Ask::Loud(b, _)) = (asks.last(), &next) { if a == b { asks.pop(); } } asks.push(next) }
            for ask in asks {
                match ask {
                    Ask::Listen => {}
                    Ask::Look => {
                        let mut voices: Vec<Voice> = Vec::new();
                        for (exe, v) in sessions(&all).unwrap_or_default() {
                            if voices.iter().any(|o| o.exe.eq_ignore_ascii_case(&exe)) { continue }
                            voices.push(Voice { name: title(&exe), exe, loud: v.GetMasterVolume().unwrap_or(1.0), muted: v.GetMute().is_ok_and(|m| m.as_bool()) });
                        }
                        voices.sort_by_key(|v| (v.exe.is_empty(), v.name.to_lowercase()));
                        send(Mail::Mix(Mix { voices, outlets: outlets(&all).unwrap_or_default() }));
                    }
                    Ask::Loud(exe, to) => for (_, v) in sessions(&all).unwrap_or_default().iter().filter(|s| s.0.eq_ignore_ascii_case(&exe)) {
                        let _ = v.SetMasterVolume(to.clamp(0.0, 1.0), std::ptr::null());
                        if to > 0.0 { let _ = v.SetMute(false, std::ptr::null()); }
                    },
                    Ask::Mute(exe, on) => for (_, v) in sessions(&all).unwrap_or_default().iter().filter(|s| s.0.eq_ignore_ascii_case(&exe)) { let _ = v.SetMute(BOOL::from(on), std::ptr::null()); },
                    Ask::Out(id) => {
                        let id = crate::gpu::wide(&id);
                        if let Ok(policy) = CoCreateInstance::<_, IPolicyConfig>(&POLICY, None, CLSCTX_ALL) { for role in [eConsole, eMultimedia, eCommunications] { let _ = policy.choose(PCWSTR(id.as_ptr()), role); } }
                    }
                    Ask::Came(id) => {
                        // The battery is only known a little later.
                        std::thread::sleep(std::time::Duration::from_millis(1200));
                        let wide = crate::gpu::wide(&id);
                        let Ok(device) = all.GetDevice(PCWSTR(wide.as_ptr())) else { continue };
                        if device.cast::<IMMEndpoint>().and_then(|e| e.GetDataFlow()).is_ok_and(|f| f == eRender) {
                            let name = name(&device);
                            let (worn, screen) = shape(&device, &name);
                            if !screen && !name.is_empty() { send(Mail::Ears(name, battery(&device), worn)) }
                        }
                        self::ask(Ask::Look);
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only reads what plays now and through what.
    #[test]
    #[ignore]
    fn the_real_mix_can_be_read() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            for (exe, v) in sessions(&all).unwrap() { println!("{} {:?}", exe.rsplit('\\').next().unwrap(), v.GetMasterVolume()) }
            for o in outlets(&all).unwrap() { println!("{} used {} worn {}", o.name, o.used, o.worn) }
            println!("battery {:?}", battery(&all.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap()));
            println!("speakers can be chosen: {}", CoCreateInstance::<_, IPolicyConfig>(&POLICY, None, CLSCTX_ALL).is_ok());
        }
    }
}
