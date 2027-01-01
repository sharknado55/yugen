//! The forecast from Open-Meteo, which needs no account. City names come from GeoNames.

use crate::signs;
use crate::store::{Place, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use windows::core::{w, Result, HRESULT, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Hour { pub time: String, pub temp: f32, pub code: u32, pub day: bool, pub rain: u32 }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Day { pub date: String, pub code: u32, pub high: f32, pub low: f32, pub rain: u32 }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Forecast {
    pub place: Place,
    /// When it was asked for, in milliseconds since 1970.
    pub asked: i64,
    pub now: Hour,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
}

/// Asks a server over https. Waits for the answer, so not for the thread that draws.
pub fn get(host: &str, path: &str) -> Result<String> { ask(host, path, "desktop-widgets", 1 << 20, |_| {}).map(|all| String::from_utf8_lossy(&all).into_owned()) }

/// The same for anything that is not larger than [most], under a name that says who asks. [came] hears how much is there already.
pub fn ask(host: &str, path: &str, name: &str, most: usize, mut came: impl FnMut(usize)) -> Result<Vec<u8>> {
    const FAILED: HRESULT = HRESULT(0x80004005u32 as i32);
    struct Handle(*mut std::ffi::c_void);
    impl Drop for Handle { fn drop(&mut self) { if !self.0.is_null() { unsafe { let _ = WinHttpCloseHandle(self.0); } } } }
    let made = |h: *mut std::ffi::c_void| if h.is_null() { Err(windows::core::Error::from_win32()) } else { Ok(Handle(h)) };
    let (host, path, name) = (crate::gpu::wide(host), crate::gpu::wide(path), crate::gpu::wide(name));
    unsafe {
        let session = made(WinHttpOpen(PCWSTR(name.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 10_000)?;
        let link = made(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let ask = made(WinHttpOpenRequest(link.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(ask.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(ask.0, std::ptr::null_mut())?;
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(ask.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut u32 as *mut _), &mut size, std::ptr::null_mut())?;
        if status != 200 { return Err(FAILED.into()) }
        let mut all = Vec::new();
        let mut part = [0u8; 8192];
        loop {
            let mut read = 0;
            WinHttpReadData(ask.0, part.as_mut_ptr() as *mut _, part.len() as u32, &mut read)?;
            if read == 0 { break }
            all.extend_from_slice(&part[..read as usize]);
            if all.len() > most { return Err(FAILED.into()) }
            came(all.len());
        }
        Ok(all)
    }
}

/// Text as a part of a web address.
pub fn encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn forecast(place: &Place) -> Option<Forecast> {
    // Two decimals are about a kilometre, which is enough for the weather.
    let path = format!(
        "/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,weather_code,is_day&hourly=temperature_2m,weather_code,is_day,precipitation_probability\
        &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&timezone=auto&forecast_days=7",
        place.lat, place.lon
    );
    parse(place, &get("api.open-meteo.com", &path).ok()?, crate::day::now())
}

fn parse(place: &Place, text: &str, asked: i64) -> Option<Forecast> {
    let all: Value = serde_json::from_str(text).ok()?;
    let number = |v: &Value, i: usize| v[i].as_f64().unwrap_or(0.0) as f32;
    let (now, hourly, daily) = (&all["current"], &all["hourly"], &all["daily"]);
    let hours = hourly["time"].as_array()?.iter().enumerate().map(|(i, t)| Hour {
        time: t.as_str().unwrap_or("").into(),
        temp: number(&hourly["temperature_2m"], i),
        code: number(&hourly["weather_code"], i) as u32,
        day: number(&hourly["is_day"], i) > 0.0,
        rain: number(&hourly["precipitation_probability"], i) as u32,
    }).collect();
    let days = daily["time"].as_array()?.iter().enumerate().map(|(i, t)| Day {
        date: t.as_str().unwrap_or("").into(),
        code: number(&daily["weather_code"], i) as u32,
        high: number(&daily["temperature_2m_max"], i),
        low: number(&daily["temperature_2m_min"], i),
        rain: number(&daily["precipitation_probability_max"], i) as u32,
    }).collect();
    let now = Hour { time: now["time"].as_str()?.into(), temp: now["temperature_2m"].as_f64()? as f32, code: now["weather_code"].as_u64()? as u32, day: now["is_day"].as_u64() != Some(0), rain: 0 };
    Some(Forecast { place: place.clone(), asked, now, hours, days })
}

pub fn places(name: &str) -> Option<Vec<Place>> {
    let all: Value = serde_json::from_str(&get("geocoding-api.open-meteo.com", &format!("/v1/search?name={}&count=5&language=en&format=json", encode(name))).ok()?).ok()?;
    Some(all["results"].as_array().map(|found| found.iter().filter_map(|p| {
        let mut parts = vec![p["name"].as_str()?];
        for more in ["admin1", "country"] { if let Some(t) = p[more].as_str() { if !parts.contains(&t) { parts.push(t) } } }
        Some(Place { name: parts.join(", "), lat: p["latitude"].as_f64()?, lon: p["longitude"].as_f64()? })
    }).collect()).unwrap_or_default())
}

impl Forecast {
    /// From this hour on, at [now] in milliseconds since 1970.
    pub fn next(&self, now: i64) -> &[Hour] {
        // The answer names its own hour. The time since then says which one it is now.
        let first = self.hours.iter().position(|h| h.time.get(..13) == self.now.time.get(..13)).unwrap_or(0);
        let minutes: i64 = self.now.time.get(14..16).and_then(|m| m.parse().ok()).unwrap_or(0);
        &self.hours[(first + ((minutes * 60_000 + (now - self.asked).max(0)) / 3_600_000) as usize).min(self.hours.len())..]
    }

    /// From today on.
    pub fn week(&self, now: i64) -> &[Day] {
        let today = self.next(now).first().map_or("", |h| h.time.get(..10).unwrap_or(""));
        &self.days[self.days.iter().position(|d| d.date == today).unwrap_or(0)..]
    }

    pub fn load() -> Vec<Forecast> { fs::read_to_string(State::folder().join("weather.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }

    pub fn save(all: &[Forecast]) {
        if let Ok(text) = serde_json::to_string(all) { let _ = fs::write(State::folder().join("weather.json"), text); }
    }
}

pub fn sign(code: u32, day: bool) -> &'static str {
    match code {
        0 | 1 => if day { signs::SUN } else { signs::MOON },
        2 => if day { signs::WEATHER } else { signs::CLOUD },
        3 => signs::CLOUD,
        45 | 48 => signs::FOG,
        71..=77 | 85 | 86 => signs::SNOW,
        95..=99 => signs::STORM,
        51..=82 => signs::RAIN,
        _ => signs::CLOUD,
    }
}

pub fn says(code: u32, day: bool) -> &'static str {
    match code {
        0 => if day { "Sunny" } else { "Clear" },
        1 => if day { "Mostly sunny" } else { "Mostly clear" },
        2 => "Partly cloudy",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 | 66 | 67 => "Freezing rain",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        71 => "Light snow",
        73 | 77 => "Snow",
        75 => "Heavy snow",
        80..=82 => "Showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 97 | 99 => "Storm with hail",
        _ => "Cloudy",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"current":{"time":"2026-12-25T10:15","temperature_2m":9.4,"weather_code":3,"is_day":1},
        "hourly":{"time":["2026-12-25T09:00","2026-12-25T10:00","2026-12-25T11:00","2026-12-25T12:00"],"temperature_2m":[8,9,10,null],"weather_code":[3,3,61,61],"is_day":[1,1,1,1],"precipitation_probability":[0,5,60,70]},
        "daily":{"time":["2026-12-25","2026-12-26"],"weather_code":[61,3],"temperature_2m_max":[11,8],"temperature_2m_min":[5,2],"precipitation_probability_max":[70,10]}}"#;

    #[test]
    fn reads_an_answer_and_moves_on_with_time() {
        let place = Place { name: "London".into(), lat: 51.5, lon: -0.1 };
        let f = parse(&place, ANSWER, 1_000).unwrap();
        assert_eq!((f.next(1_000)[0].time.as_str(), f.week(1_000)[0].high), ("2026-12-25T10:00", 11.0));
        assert_eq!(f.next(1_000 + 3_600_000)[0].rain, 60);
        assert!(f.next(1_000 + 90 * 3_600_000).is_empty());
        assert!(parse(&place, "{}", 0).is_none());
    }

    #[test]
    fn web_addresses_are_safe() { assert_eq!(encode("a b&ü"), "a%20b%26%C3%BC") }
}
