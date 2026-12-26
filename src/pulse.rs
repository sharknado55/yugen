//! How busy the computer is.

use windows::core::w;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

/// All in percent.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Pulse { pub cpu: u8, pub memory: u8, pub disk: u8 }

/// Looks once. The processor is measured from the last look to this one, which is kept in [before].
pub fn look(before: &mut (u64, u64)) -> Pulse {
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
    let (rest, passed) = (now.0.saturating_sub(before.0), now.1.saturating_sub(before.1));
    let cpu = if before.1 == 0 || passed == 0 { 0 } else { (100 - (rest * 100 / passed).min(100)) as u8 };
    *before = now;
    Pulse { cpu, memory: memory.dwMemoryLoad.min(100) as u8, disk: if all == 0 { 0 } else { (100 - free * 100 / all) as u8 } }
}
