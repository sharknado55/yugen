//! Sound, network, battery and brightness. One thread asks Windows for them and changes them.

use crate::{send, Mail};
use std::sync::{mpsc, Mutex};
use windows::core::{implement, w, Interface, Result, VARIANT};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA};
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Magnification::{MagInitialize, MagSetFullscreenColorEffect, MagUninitialize, MAGCOLOREFFECT};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Net {
    #[default]
    None,
    Cable,
    /// The name of the network, and how well it is received from 0 to 3.
    Wifi(String, u8),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub net: Net,
    /// Percent, and whether it is plugged in. Computers without one have nothing here.
    pub battery: Option<(u8, bool)>,
    /// Percent, where Windows can change it.
    pub light: Option<u8>,
}

pub enum Ask {
    Look,
    /// From 0 to 1.
    Volume(f32),
    Mute(bool),
    Light(u8),
    /// Darker than the screen itself can get, in percent.
    Dim(u8),
}

/// The most that can be taken away, so that everything can still be read.
pub const DARKEST: u8 = 80;

static ASK: Mutex<Option<mpsc::Sender<Ask>>> = Mutex::new(None);

pub fn ask(what: Ask) {
    let mut line = ASK.lock().unwrap();
    if line.is_none() {
        let (sender, questions) = mpsc::channel();
        *line = Some(sender);
        crate::aside(move || work(questions));
    }
    let _ = line.as_ref().unwrap().send(what);
}

#[implement(IAudioEndpointVolumeCallback)]
struct Heard;

impl IAudioEndpointVolumeCallback_Impl for Heard_Impl {
    fn OnNotify(&self, now: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if let Some(now) = unsafe { now.as_ref() } { send(Mail::Sound(now.fMasterVolume, now.bMuted.as_bool())) }
        Ok(())
    }
}

struct Sound {
    id: String,
    volume: IAudioEndpointVolume,
    heard: IAudioEndpointVolumeCallback,
}

/// The speakers in use, unless they are still the ones from before.
fn speakers(before: Option<Sound>) -> Option<Sound> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = all.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        let raw = device.GetId().ok()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const _));
        if let Some(b) = before {
            if b.id == id { return Some(b) }
            let _ = b.volume.UnregisterControlChangeNotify(&b.heard);
        }
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        let heard: IAudioEndpointVolumeCallback = Heard.into();
        let _ = volume.RegisterControlChangeNotify(&heard);
        Some(Sound { id, volume, heard })
    }
}

fn work(questions: mpsc::Receiver<Ask>) {
    let mut sound = None;
    let mut wifi = HANDLE::default();
    unsafe {
        let mut version = 0;
        if WlanOpenHandle(2, None, &mut version, &mut wifi) == 0 { WlanRegisterNotification(wifi, WLAN_NOTIFICATION_SOURCE_ACM, true, Some(changed), None, None, None); }
    }
    let screen = brightness().ok();
    let mut dimmed = false;
    let mut light = screen.as_ref().and_then(|s| s.0.is_some().then(|| read_light(s)).flatten());
    while let Ok(ask) = questions.recv() {
        // A slider sends more than Windows can follow, so only the newest counts.
        let mut asks = vec![ask];
        while let Ok(next) = questions.try_recv() { if std::mem::discriminant(asks.last().unwrap()) == std::mem::discriminant(&next) { asks.pop(); } asks.push(next) }
        for ask in asks {
            unsafe {
                match ask {
                    Ask::Look => {
                        sound = speakers(sound);
                        if let Some(s) = &sound { send(Mail::Sound(s.volume.GetMasterVolumeLevelScalar().unwrap_or(0.0), s.volume.GetMute().is_ok_and(|m| m.as_bool()))) }
                        if let Some(s) = &screen { light = read_light(s) }
                        send(Mail::Status(Status { net: net(wifi), battery: battery(), light }));
                    }
                    // While trying things out nobody's sound or screen changes.
                    Ask::Volume(_) | Ask::Mute(_) | Ask::Light(_) | Ask::Dim(_) if !crate::pretended().is_empty() => {}
                    Ask::Volume(to) => if let Some(s) = &sound {
                        let _ = s.volume.SetMasterVolumeLevelScalar(to.clamp(0.0, 1.0), std::ptr::null());
                        if to > 0.0 { let _ = s.volume.SetMute(false, std::ptr::null()); }
                    },
                    Ask::Mute(on) => if let Some(s) = &sound { let _ = s.volume.SetMute(on, std::ptr::null()); },
                    Ask::Dim(by) => dim(by, &mut dimmed),
                    Ask::Light(to) => if let Some(s) = &screen { set_light(s, to); light = Some(to) },
                }
            }
        }
    }
}

unsafe extern "system" fn changed(what: *mut L2_NOTIFICATION_DATA, _: *mut core::ffi::c_void) {
    // Connected, disconnected.
    if what.as_ref().is_some_and(|w| matches!(w.NotificationCode, 10 | 21)) { ask(Ask::Look) }
}

fn battery() -> Option<(u8, bool)> {
    // For trying out how it looks.
    if let Some(t) = std::env::var("SERENITY_BATTERY").ok().filter(|_| !crate::pretended().is_empty()) { let (left, plugged) = t.split_once('|')?; return Some((left.parse().ok()?, plugged == "1")) }
    let mut now = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut now).ok()? }
    // 128 means there is none, 255 that nobody knows.
    if now.BatteryFlag & 128 != 0 || now.BatteryLifePercent > 100 { return None }
    Some((now.BatteryLifePercent, now.ACLineStatus == 1))
}

fn net(wifi: HANDLE) -> Net {
    unsafe {
        let mut list = std::ptr::null_mut();
        if !wifi.is_invalid() && WlanEnumInterfaces(wifi, None, &mut list) == 0 && !list.is_null() {
            let count = (*list).dwNumberOfItems as usize;
            let all = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), count).to_vec();
            WlanFreeMemory(list as *const _);
            for one in all.iter().filter(|i| i.isState == wlan_interface_state_connected) {
                let (mut size, mut data) = (0, std::ptr::null_mut());
                if WlanQueryInterface(wifi, &one.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) != 0 { continue }
                let now = &(*(data as *const WLAN_CONNECTION_ATTRIBUTES)).wlanAssociationAttributes;
                let name = String::from_utf8_lossy(&now.dot11Ssid.ucSSID[..(now.dot11Ssid.uSSIDLength as usize).min(32)]).to_string();
                let bars = match now.wlanSignalQuality { 0..=30 => 1, 31..=60 => 2, _ => 3 };
                WlanFreeMemory(data);
                return Net::Wifi(name, bars);
            }
        }
        // Without Wi-Fi, Windows still knows whether there is a way out.
        let online = || -> Result<bool> {
            let kind = CLSIDFromString(w!("{DCB00C01-570F-4A9B-8D69-199FDBA5723B}"))?;
            let all: IDispatch = CoCreateInstance(&kind, None, CLSCTX_ALL)?;
            bool::try_from(&crate::index::invoke(&all, "IsConnected", DISPATCH_PROPERTYGET, vec![])?)
        };
        if online().unwrap_or(false) { Net::Cable } else { Net::None }
    }
}

/// The screen of a laptop, as WMI knows it.
type Light = (Option<IDispatch>, IDispatch);

unsafe fn first(service: &IDispatch, class: &str) -> Result<IDispatch> {
    let all = crate::index::object(&crate::index::invoke(service, "InstancesOf", DISPATCH_METHOD, vec![VARIANT::from(class)])?)?;
    crate::index::object(&crate::index::invoke(&all, "ItemIndex", DISPATCH_METHOD, vec![VARIANT::from(0)])?)
}

fn brightness() -> Result<Light> {
    unsafe {
        let service: IDispatch = CoGetObject::<_, windows::core::IUnknown>(w!("winmgmts:\\\\.\\root\\wmi"), None)?.cast()?;
        Ok((first(&service, "WmiMonitorBrightnessMethods").ok(), service))
    }
}

fn read_light(s: &Light) -> Option<u8> {
    s.0.as_ref()?;
    unsafe {
        let now = first(&s.1, "WmiMonitorBrightness").ok()?;
        let v = crate::index::invoke(&now, "CurrentBrightness", DISPATCH_PROPERTYGET, vec![]).ok()?;
        i32::try_from(&v).ok().or_else(|| v.to_string().parse().ok()).map(|n| n.clamp(0, 100) as u8)
    }
}

fn set_light(s: &Light, to: u8) {
    if let Some(m) = &s.0 { unsafe { let _ = crate::index::invoke(m, "WmiSetBrightness", DISPATCH_METHOD, vec![VARIANT::from(0), VARIANT::from(to as i32)]); } }
}

/// Every colour on the screen gets darker, in the way the magnifier of Windows does it. It ends with this program.
fn dim(by: u8, on: &mut bool) {
    unsafe {
        if by == 0 && !*on { return }
        if !*on { *on = MagInitialize().as_bool() }
        let how = shade(by);
        let _ = MagSetFullscreenColorEffect(&how);
        if by == 0 { let _ = MagUninitialize(); *on = false }
    }
}

fn shade(by: u8) -> MAGCOLOREFFECT {
    let left = 1.0 - by.min(DARKEST) as f32 / 100.0;
    let mut all = MAGCOLOREFFECT::default();
    for i in 0..5 { all.transform[i * 6] = if i < 3 { left } else { 1.0 } }
    all
}

/// The slider for brightness: below a quarter the screen is at its lowest and gets darker than that. A screen that Windows cannot change only gets darker.
pub fn to_slider(light: Option<u8>, dim: u8) -> f32 {
    let below = 1.0 - dim as f32 / DARKEST as f32;
    match light { None => below, Some(_) if dim > 0 => 0.25 * below, Some(l) => 0.25 + 0.75 * l as f32 / 100.0 }
}

pub fn from_slider(has: bool, at: f32) -> (Option<u8>, u8) {
    let dark = |left: f32| ((1.0 - left) * DARKEST as f32).round() as u8;
    if !has { (None, dark(at)) } else if at < 0.25 { (Some(0), dark(at / 0.25)) } else { (Some(((at - 0.25) / 0.75 * 100.0).round() as u8), 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slider_goes_below_the_lowest_light() {
        for light in [0, 1, 40, 100] { assert_eq!(from_slider(true, to_slider(Some(light), 0)), (Some(light), 0)) }
        for dim in [1, 40, DARKEST] {
            assert_eq!(from_slider(true, to_slider(Some(0), dim)), (Some(0), dim));
            assert_eq!(from_slider(false, to_slider(None, dim)), (None, dim));
        }
        assert_eq!(from_slider(false, 1.0), (None, 0));
    }

    #[test]
    fn the_darkest_can_still_be_read() {
        let m = shade(255).transform;
        assert!((m[0] - 0.2).abs() < 1e-6 && m[0] == m[6] && m[0] == m[12] && m[18] == 1.0 && m[24] == 1.0 && m[1] == 0.0);
    }

    /// Needs speakers. Sets the sound to what it already is.
    #[test]
    #[ignore]
    fn sound_can_be_set() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let sound = speakers(None).unwrap();
            let now = sound.volume.GetMasterVolumeLevelScalar().unwrap();
            sound.volume.SetMasterVolumeLevelScalar(now, std::ptr::null()).unwrap();
            sound.volume.SetMute(sound.volume.GetMute().unwrap(), std::ptr::null()).unwrap();
            // The same speakers are not opened twice.
            assert!(speakers(Some(sound)).is_some());
        }
    }
}
