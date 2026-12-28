//! How busy the computer is.

use crate::motion::MOVES;
use std::sync::Mutex;
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

/// All in percent, but what comes in and goes out through the network is in bytes a second.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Pulse { pub cpu: u8, pub gpu: u8, pub memory: u8, pub disk: u8, pub down: u64, pub up: u64 }

/// What the last look saw: how long the processor rested and how long it was there, and what went through the network until when.
#[derive(Default)]
pub struct Before { times: (u64, u64), net: Option<(u64, u64, Instant)> }

impl Before { pub fn first(&self) -> bool { self.times.1 == 0 } }

/// Looks once. The processor and the network are measured from the last look to this one. [gpu] is known already, as asking for it takes long.
pub fn look(before: &mut Before, gpu: u8, net: bool) -> Pulse {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let (mut free, mut all) = (0u64, 0u64);
    unsafe {
        let _ = GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user));
        let _ = GlobalMemoryStatusEx(&mut memory);
        let _ = GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut all), Some(&mut free));
    }
    // The time of the kernel includes the time spent idle.
    let now = (ticks(idle), ticks(kernel) + ticks(user));
    let (rest, passed) = (now.0.saturating_sub(before.times.0), now.1.saturating_sub(before.times.1));
    let cpu = if before.first() || passed == 0 { 0 } else { (100 - (rest * 100 / passed).min(100)) as u8 };
    before.times = now;
    let flowed = if net { flowed().map(|(d, u)| (d, u, Instant::now())) } else { None };
    let (down, up) = match (before.net, flowed) {
        (Some(was), Some(now)) => { let t = (now.2 - was.2).as_secs_f64().max(0.1); ((now.0.saturating_sub(was.0) as f64 / t) as u64, (now.1.saturating_sub(was.1) as f64 / t) as u64) }
        _ => (0, 0),
    };
    before.net = flowed;
    Pulse { cpu, gpu, memory: memory.dwMemoryLoad.min(100) as u8, disk: if all == 0 { 0 } else { (100 - free * 100 / all) as u8 }, down, up }
}

/// All bytes that came in and went out through real network cards since they were turned on.
fn flowed() -> Option<(u64, u64)> {
    unsafe {
        let mut table = std::ptr::null_mut();
        if GetIfTable2(&mut table).is_err() || table.is_null() { return None }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // The first bit marks hardware, the second one a filter that counts the same bytes again.
        let sum = rows.iter().filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 3 == 1).fold((0, 0), |s, r| (s.0 + r.InOctets, s.1 + r.OutOctets));
        FreeMibTable(table as *const _);
        Some(sum)
    }
}

/// How busy the graphics card is. The first time only starts the measuring. Takes a while, so not for the thread that draws.
pub fn graphics() -> u8 {
    static METER: Mutex<Option<(isize, isize)>> = Mutex::new(None);
    let mut meter = METER.lock().unwrap();
    unsafe {
        if meter.is_none() {
            let (mut query, mut counter) = (0, 0);
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 { return 0 }
            if PdhAddEnglishCounterW(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut counter) != 0 { PdhCloseQuery(query); return 0 }
            *meter = Some((query, counter));
        }
        let Some((query, counter)) = *meter else { return 0 };
        if PdhCollectQueryData(query) != 0 { return 0 }
        let (mut size, mut many) = (0, 0);
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut many, None);
        if size == 0 { return 0 }
        // Of eight bytes each, so that what is written into it lies right.
        let mut room = vec![0u64; size as usize / 8 + 1];
        let items = room.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut many, Some(items)) != 0 { return 0 }
        busiest(std::slice::from_raw_parts(items, many as usize).iter().filter(|i| i.FmtValue.CStatus <= 1).map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue)))
    }
}

/// Every program has its own number for each part of the card. The busiest part counts, as in the task manager.
fn busiest(all: impl Iterator<Item = (String, f64)>) -> u8 {
    let mut parts = std::collections::HashMap::<String, f64>::new();
    for (name, much) in all { if let Some((_, part)) = name.split_once("_luid_") { *parts.entry(part.into()).or_default() += much } }
    parts.into_values().fold(0.0, f64::max).round().clamp(0.0, 100.0) as u8
}

/// Bytes a second as a number and its unit.
pub fn speed(bytes: f32) -> (String, &'static str) {
    let kb = bytes / 1000.0;
    if kb < 999.5 { (format!("{kb:.0}"), "KB/s") } else if kb < 99_950.0 { (format!("{:.1}", kb / 1000.0), "MB/s") } else { (format!("{:.0}", kb / 1000.0), "MB/s") }
}

/// How full the ring of a speed is. Every tenfold is as long as the one before, from 1 KB up to 100 MB a second.
pub fn full(bytes: f32) -> f32 { ((bytes.max(1000.0) / 1000.0).log10() / 5.0).clamp(0.0, 1.0) }

/// The same numbers while they flow from one look to the next: processor, graphics, memory, disk, and the rings and the bytes of the network.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Shown { pub cpu: f32, pub gpu: f32, pub memory: f32, pub disk: f32, pub down: f32, pub up: f32 }

impl Shown {
    fn of(p: Pulse) -> Shown { Shown { cpu: p.cpu as f32, gpu: p.gpu as f32, memory: p.memory as f32, disk: p.disk as f32, down: p.down as f32, up: p.up as f32 } }
    pub fn all(self) -> [f32; 6] { [self.cpu, self.gpu, self.memory, self.disk, self.down, self.up] }
}

/// They start slowly, hurry in the middle and come to rest softly.
#[derive(Default)]
pub struct Ease { from: Shown, pub to: Shown, /** New numbers came. */ pub fresh: bool, pub now: Shown, passed: f32, drawn: [f32; 6], /** When it was last looked at. */ seen: Option<Instant> }

/// What an arc has to grow by until that can be seen: less than a pixel on the larger rings.
const SEEN: f32 = 0.0035;

const LONG: f32 = 0.8;

impl Ease {
    /// A step too small to be seen moving is taken at once.
    pub fn go(&mut self, to: Pulse) {
        let to = Shown::of(to);
        self.fresh = true;
        let (a, b) = (self.now.all(), to.all());
        let small = |i: usize| if i < 4 { (a[i] - b[i]).abs() <= 1.0 } else { (full(a[i]) - full(b[i])).abs() <= 0.01 };
        let [cpu, gpu, memory, disk, down, up] = std::array::from_fn(|i| if small(i) { b[i] } else { a[i] });
        (self.from, self.to, self.passed, self.seen) = (Shown { cpu, gpu, memory, disk, down, up }, to, 0.0, None);
        if self.from == to { self.passed = LONG }
    }

    /// Which of the numbers have to be drawn again. Most pictures of a small change would look like the one before.
    pub fn news(&mut self) -> [bool; 6] {
        let (now, done) = (self.now.all(), self.now == self.to);
        std::array::from_fn(|i| {
            let far = if i < 4 { (now[i] - self.drawn[i]).abs() / 100.0 } else { (full(now[i]) - full(self.drawn[i])).abs() };
            let new = far >= SEEN || done && now[i] != self.drawn[i];
            if new { self.drawn[i] = now[i] }
            new
        })
    }

    /// Nobody sees it, so it is there at once.
    pub fn hurry(&mut self) { self.passed = LONG }

    /// When an arc has moved on far enough for the next picture, in seconds, or nothing at rest. In between there is nothing to do.
    pub fn next(&self) -> Option<f32> {
        if self.now == self.to { return None }
        let (a, b, t) = (self.from.all(), self.to.all(), self.passed / LONG);
        let far = (0..6).map(|i| if i < 4 { (a[i] - b[i]).abs() / 100.0 } else { (full(a[i]) - full(b[i])).abs() }).fold(0.0, f32::max);
        let speed = far / LONG * if t < 0.5 { 12.0 * t * t } else { 3.0 * (2.0 - 2.0 * t).powi(2) };
        Some((SEEN / speed.max(1e-4)).clamp(0.0, 0.1).min((LONG - self.passed).max(0.0)))
    }

    /// Goes on to this moment. Tells whether anything changed.
    pub fn on(&mut self) -> bool {
        let now = Instant::now();
        let passed = self.seen.replace(now).map_or(0.0, |s| now.duration_since(s).as_secs_f32());
        self.step(passed.min(0.12))
    }

    /// Goes on by so many seconds. Tells whether it still flows.
    pub fn step(&mut self, seconds: f32) -> bool {
        if self.now == self.to { return false }
        self.passed = if MOVES.get() { self.passed + seconds } else { LONG };
        if self.passed >= LONG { self.now = self.to; return true }
        let t = self.passed / LONG;
        let by = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 };
        let (a, b) = (self.from.all(), self.to.all());
        let [cpu, gpu, memory, disk, down, up] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * by);
        self.now = Shown { cpu, gpu, memory, disk, down, up };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_part_counts() {
        let one = |n: &str, m| (n.to_string(), m);
        let all = [one("pid_4_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 20.0), one("pid_9_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 15.4), one("pid_9_luid_0x0_0x1_phys_0_eng_1_engtype_Copy", 30.0), one("odd", 99.0)];
        assert_eq!((busiest(all.into_iter()), busiest(std::iter::empty())), (35, 0));
    }

    #[test]
    fn speeds_are_short() {
        let said = |b| { let (n, u) = speed(b); format!("{n} {u}") };
        assert_eq!([said(0.0), said(840_000.0), said(1_240_000.0), said(125_000_000.0)], ["0 KB/s", "840 KB/s", "1.2 MB/s", "125 MB/s"]);
        assert_eq!((full(0.0), full(1e8), full(1e12)), (0.0, 1.0, 1.0));
    }

    #[test]
    fn numbers_flow_and_arrive() {
        let mut e = Ease::default();
        e.go(Pulse { cpu: 80, ..Default::default() });
        assert!(e.step(0.1) && e.now.cpu < 2.0);
        e.step(0.3);
        assert!((e.now.cpu - 40.0).abs() < 1.0);
        assert!(e.step(0.5) && e.now.cpu == 80.0 && !e.step(0.1));
        // It is looked at more often the quicker it goes, and not at all once it has arrived.
        assert!(e.next().is_none());
        e.go(Pulse { cpu: 20, ..Default::default() });
        let start = e.next().unwrap();
        e.step(LONG / 2.0);
        assert!(start > 0.09 && e.next().unwrap() < 0.004);
        e.hurry();
        assert!(e.step(0.0) && e.next().is_none());
        e.go(Pulse { cpu: 80, ..Default::default() });
        e.hurry(); e.step(0.0);
        // One percent more is not worth a movement, and neither is what nobody sees.
        e.go(Pulse { cpu: 81, ..Default::default() });
        assert!(e.step(0.01) && e.now.cpu == 81.0 && !e.step(0.01));
        e.go(Pulse { cpu: 10, ..Default::default() });
        e.hurry();
        assert!(e.step(0.01) && e.now.cpu == 10.0);
        // Drawn as often as it can be seen, and at the end with the right number.
        assert!(e.news()[0] && !e.news()[0]);
        e.go(Pulse { cpu: 14, ..Default::default() });
        let mut drawn = 0;
        while e.step(1.0 / 60.0) { drawn += e.news()[0] as u32 }
        assert!((8..=12).contains(&drawn) && e.drawn[0] == 14.0, "{drawn}");
    }

    #[test]
    fn the_network_can_be_read() { assert!(flowed().is_some()) }
}
