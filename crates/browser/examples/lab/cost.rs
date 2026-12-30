//! Processor time of this program and every process it started.
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

pub(super) fn family() -> Vec<u32> {
    let mut all = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all; };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut pairs = Vec::new();
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            pairs.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        all.push(std::process::id());
        let mut at = 0;
        while at < all.len() {
            let parent = all[at];
            all.extend(pairs.iter().filter(|(id, of)| *of == parent && *id != parent).map(|(id, _)| *id));
            at += 1;
        }
    }
    all
}

fn seconds(time: FILETIME) -> f64 {
    ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) as f64 / 1e7
}

/// Seconds of processor used so far by the whole family.
pub fn processor_seconds() -> f64 {
    let mut total = 0.;
    for id in family() {
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else { continue; };
            let (mut born, mut ended, mut kernel, mut user) = Default::default();
            if GetProcessTimes(process, &mut born, &mut ended, &mut kernel, &mut user).is_ok() {
                total += seconds(kernel) + seconds(user);
            }
            let _ = CloseHandle(process);
        }
    }
    total
}
