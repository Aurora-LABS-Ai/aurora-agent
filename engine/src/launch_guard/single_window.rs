//! Bringing an already running Aurora forward instead of starting another.
//!
//! Its window is found as any visible, unowned top-level window of a process
//! running this same `aurora.exe` (the agent window, the editor, or its
//! window it is still building). Owned windows (menus, the
//! browser dock's pages) and hidden ones are skipped.

use std::time::Duration;

/// Bring the running Aurora's window to the front, restoring it if it was
/// minimized. Looks for up to `wait`, because a just-started Aurora may not
/// have shown a window yet. `false` when no window was found.
#[cfg(windows)]
pub(super) fn bring_running_aurora_forward(wait: Duration) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};

    let Some(own_exe) = std::env::current_exe().ok().map(|p| p.to_string_lossy().to_ascii_lowercase()) else {
        return false;
    };
    let deadline = std::time::Instant::now() + wait;
    loop {
        if let Some(hwnd) = find_window(&own_exe) {
            // SAFETY: plain Win32 calls on a window handle just returned by
            // EnumWindows; a window that closed in between makes them fail
            // harmlessly.
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                // A process the shell just started for a click may take the
                // foreground, so this succeeds for an icon launch.
                SetForegroundWindow(hwnd);
            }
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(not(windows))]
pub(super) fn bring_running_aurora_forward(_wait: Duration) -> bool {
    false
}

#[cfg(windows)]
fn find_window(own_exe: &str) -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };

    struct Search<'a> {
        own_exe: &'a str,
        own_pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `Search` below, alive for the whole EnumWindows call.
        let search = unsafe { &mut *(lparam as *mut Search) };
        // SAFETY: Win32 queries on a handle EnumWindows passed in.
        unsafe {
            if IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == search.own_pid {
                return 1;
            }
            if image_path(pid).is_some_and(|path| path == search.own_exe) {
                search.found = Some(hwnd);
                return 0; // stop
            }
        }
        1
    }

    let mut search = Search { own_exe, own_pid: std::process::id(), found: None };
    // SAFETY: the callback only reads `search` through the pointer passed here.
    unsafe {
        EnumWindows(Some(each), &mut search as *mut Search as LPARAM);
    }
    search.found
}

/// The full path of a process's program, lowercased; `None` if it cannot be read.
#[cfg(windows)]
fn image_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: the handle is checked, used for one query and closed.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase())
    }
}
