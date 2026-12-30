//! Finding today's Aurora by its windows, for when its presence name cannot
//! say: the native window holds that name itself.

/// The program name of today's Aurora (installed or a dev build). The console
/// `aurora` beside the native window has the same name and no window.
const PROGRAM: &str = "aurora.exe";

/// Whether `path`, a process's program, is today's Aurora by name.
fn is_aurora(path: &str) -> bool {
    path.rsplit(['\\', '/']).next().is_some_and(|name| name.eq_ignore_ascii_case(PROGRAM))
}

/// Whether a window class is a terminal's. Windows says a console window
/// belongs to the program running in it, so `aurora events` in a terminal would
/// otherwise look like today's window.
fn is_console(class: &str) -> bool {
    matches!(class, "ConsoleWindowClass" | "PseudoConsoleWindow")
}

/// Whether another process of today's Aurora has a window, shown or not (its
/// window is hidden while it loads). "Cannot tell" counts as yes.
#[cfg(windows)]
pub fn other_aurora_window() -> bool {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId};

    struct Search {
        own: u32,
        found: bool,
    }

    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `Search` below, alive for the whole call.
        let search = unsafe { &mut *(lparam as *mut Search) };
        // SAFETY: queries on a handle EnumWindows passed in; the process
        // handle is checked, used for one query and closed.
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == search.own {
                return 1;
            }
            let mut class = [0u16; 64];
            let length = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            if is_console(&String::from_utf16_lossy(&class[..length.max(0) as usize])) {
                return 1;
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return 1;
            }
            let mut path = [0u16; 1024];
            let mut length = path.len() as u32;
            let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut length);
            CloseHandle(process);
            if read != 0 && is_aurora(&String::from_utf16_lossy(&path[..length as usize])) {
                search.found = true;
                return 0;
            }
        }
        1
    }

    let mut search = Search { own: std::process::id(), found: false };
    // SAFETY: the callback only touches `search` through the pointer.
    let finished = unsafe { EnumWindows(Some(each), &mut search as *mut Search as LPARAM) };
    // A list cut short without a find says nothing: count it as running.
    search.found || finished == 0
}

/// Today's Aurora is a Windows program on this product's machines.
#[cfg(not(windows))]
pub fn other_aurora_window() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_program_named_aurora_counts_and_no_terminal_window() {
        assert!(is_aurora(r"C:\Program Files\Aurora\aurora.exe"));
        assert!(is_aurora(r"E:\build\release-fast\Aurora.EXE"));
        assert!(!is_aurora(r"C:\Aurora\AuroraNative.exe"));
        assert!(!is_aurora(r"C:\aurora.exe.old\other.exe"));
        assert!(is_console("ConsoleWindowClass") && !is_console("Tauri Window"));
    }
}
