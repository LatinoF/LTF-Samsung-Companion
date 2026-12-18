//! Idle detection, following LGTVCompanion's design: last-input idle time,
//! a fullscreen check, a manual-screensaver check, a system-wide
//! display-required power-request check, and a per-application exception
//! list. Only the idle-timer and exception logic is taken from that
//! reference; it has no bearing on the Samsung protocol, which is unrelated.

use crate::settings::ProtectionSettings;
use std::mem::size_of;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM, NTSTATUS, STATUS_BUFFER_TOO_SMALL, STATUS_SUCCESS};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Power::CallNtPowerInformation;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowRect, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

/// `GetPowerRequestList`, undocumented as a struct layout but a documented
/// `POWER_INFORMATION_LEVEL` value for `CallNtPowerInformation` (admin-only).
/// Layout: `ULONG_PTR Count` then `Count` x `ULONG_PTR` offsets, each
/// pointing to a `POWER_REQUEST` whose first 28 bytes (on Windows 10 RS1+)
/// are `ULONG SupportedRequestMask` followed by 6 `ULONG` active counts, one
/// per `POWER_REQUEST_TYPE_INTERNAL`; index 0 is display-required. Only that
/// fixed prefix is read; the trailing, less certain diagnostic fields
/// (reporting process id/name) are intentionally left unparsed.
const GET_POWER_REQUEST_LIST: i32 = 45;
const DISPLAY_REQUIRED_INDEX_OFFSET: usize = 4; // past SupportedRequestMask, to PowerRequestCount[0]

/// A one-time read of everything the idle policy needs.
pub struct IdleSnapshot {
    pub idle: Duration,
    pub fullscreen: bool,
    pub manual_screensaver: bool,
    /// Whether any process currently holds a system-wide display-required
    /// power request (for example, a video player). `Err` when the check
    /// could not run (needs administrative rights); treated as inactive.
    pub display_wake_lock: Result<bool, String>,
    pub foreground_process: Option<String>,
    pub running_processes: Vec<String>,
}

pub fn snapshot() -> IdleSnapshot {
    IdleSnapshot {
        idle: last_input_idle(),
        fullscreen: is_fullscreen_active(),
        manual_screensaver: is_manual_screensaver_active(),
        display_wake_lock: display_wake_lock_active(),
        foreground_process: foreground_process_name(),
        running_processes: running_process_names(),
    }
}

/// Time elapsed since the last keyboard or mouse input, system-wide.
pub fn last_input_idle() -> Duration {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        if GetLastInputInfo(&mut info) == 0 {
            return Duration::ZERO;
        }
    }
    let now = unsafe { GetTickCount() };
    Duration::from_millis(now.wrapping_sub(info.dwTime) as u64)
}

/// True while the system reports fullscreen/presentation mode, or a visible
/// top-level window exactly covers one monitor.
pub fn is_fullscreen_active() -> bool {
    let mut state = 0;
    unsafe {
        if SHQueryUserNotificationState(&mut state) >= 0
            && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
        {
            return true;
        }
    }
    let mut found = false;
    unsafe {
        EnumWindows(Some(fullscreen_enum_proc), std::ptr::addr_of_mut!(found) as isize);
    }
    found
}

unsafe extern "system" fn fullscreen_enum_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
    unsafe {
        if window_is_fullscreen(hwnd) {
            *(lparam as *mut bool) = true;
            return 0; // stop enumeration
        }
        1 // continue
    }
}

unsafe fn window_is_fullscreen(hwnd: HWND) -> bool {
    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return false;
        }
        if (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOOLWINDOW != 0 {
            return false;
        }
        let mut window_rect = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut window_rect) == 0 {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() {
            return false;
        }
        let mut monitor_info: MONITORINFO = std::mem::zeroed();
        monitor_info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut monitor_info) == 0 {
            return false;
        }
        let monitor_rect = monitor_info.rcMonitor;
        window_rect.left == monitor_rect.left
            && window_rect.top == monitor_rect.top
            && window_rect.right == monitor_rect.right
            && window_rect.bottom == monitor_rect.bottom
    }
}

/// True while any running process is a `.scr` screensaver.
pub fn is_manual_screensaver_active() -> bool {
    running_process_names()
        .iter()
        .any(|name| name.to_ascii_lowercase().ends_with(".scr"))
}

/// Queries `CallNtPowerInformation(GetPowerRequestList, ...)`. Requires
/// administrative rights; this application's manifest requests them.
pub fn display_wake_lock_active() -> Result<bool, String> {
    const MIN_BUFFER: usize = 16 * 1024;
    const MAX_BUFFER: usize = 4 * 1024 * 1024;
    let mut buffer_len = MIN_BUFFER;
    loop {
        let mut buffer = vec![0u8; buffer_len];
        let status: NTSTATUS = unsafe {
            CallNtPowerInformation(
                GET_POWER_REQUEST_LIST,
                std::ptr::null(),
                0,
                buffer.as_mut_ptr().cast(),
                buffer_len as u32,
            )
        };
        if status == STATUS_BUFFER_TOO_SMALL && buffer_len < MAX_BUFFER {
            buffer_len *= 2;
            continue;
        }
        if status != STATUS_SUCCESS {
            return Err(format!(
                "CallNtPowerInformation(GetPowerRequestList) failed with status 0x{status:08X}"
            ));
        }
        return Ok(any_display_request(&buffer));
    }
}

fn any_display_request(buffer: &[u8]) -> bool {
    const HEADER: usize = size_of::<usize>();
    if buffer.len() < HEADER {
        return false;
    }
    let count = usize::from_ne_bytes(buffer[0..HEADER].try_into().unwrap());
    for index in 0..count {
        let offset_slot = HEADER + index * size_of::<usize>();
        if offset_slot + size_of::<usize>() > buffer.len() {
            break;
        }
        let entry_offset =
            usize::from_ne_bytes(buffer[offset_slot..offset_slot + size_of::<usize>()].try_into().unwrap());
        let display_count_pos = entry_offset + DISPLAY_REQUIRED_INDEX_OFFSET;
        if display_count_pos + 4 > buffer.len() {
            continue;
        }
        let display_count =
            u32::from_ne_bytes(buffer[display_count_pos..display_count_pos + 4].try_into().unwrap());
        if display_count != 0 {
            return true;
        }
    }
    false
}

/// Executable file name (with extension, no path) of the foreground window's
/// owning process.
pub fn foreground_process_name() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 260];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buffer[..size as usize]);
        path.rsplit(['\\', '/']).next().map(str::to_string)
    }
}

/// Apps with a visible window, as file name and full path, sorted by name and
/// without this app. Offered as choices for an exception.
pub fn windowed_apps() -> Vec<(String, String)> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(hwnd) != 0
                && (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOOLWINDOW == 0
                && GetWindowTextLengthW(hwnd) > 0
            {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                let pids = &mut *(lparam as *mut Vec<u32>);
                if pid != 0 && pid != std::process::id() && !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
            1
        }
    }
    let mut pids: Vec<u32> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), std::ptr::addr_of_mut!(pids) as isize);
    }
    let mut apps: Vec<(String, String)> = Vec::new();
    for pid in pids {
        let Some(path) = process_path(pid) else {
            continue;
        };
        let name = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
        if !apps.iter().any(|(known, _)| known.eq_ignore_ascii_case(&name)) {
            apps.push((name, path));
        }
    }
    apps.sort_by_key(|(name, _)| name.to_lowercase());
    apps
}

fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut size);
        CloseHandle(process);
        (ok != 0).then(|| String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

/// Executable file names (with extension, no path) of every running process.
pub fn running_process_names() -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return names;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if let Some(name) = exe_name_from(&entry.szExeFile) {
                    names.push(name);
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    names
}

fn exe_name_from(raw: &[u16; 260]) -> Option<String> {
    let len = raw.iter().position(|&value| value == 0).unwrap_or(raw.len());
    (len > 0).then(|| String::from_utf16_lossy(&raw[..len]))
}

/// Wildcard match (`*`, `?`), case-insensitive, for exception process names.
pub fn matches_pattern(pattern: &str, name: &str) -> bool {
    fn match_rec(pattern: &[u8], text: &[u8]) -> bool {
        match (pattern.first(), text.first()) {
            (None, None) => true,
            (Some(b'*'), _) => {
                match_rec(&pattern[1..], text) || (!text.is_empty() && match_rec(pattern, &text[1..]))
            }
            (Some(b'?'), Some(_)) => match_rec(&pattern[1..], &text[1..]),
            (Some(p), Some(t)) if p.eq_ignore_ascii_case(t) => match_rec(&pattern[1..], &text[1..]),
            _ => false,
        }
    }
    match_rec(pattern.as_bytes(), name.as_bytes())
}

/// True when idle protection must be suppressed right now, regardless of how
/// long the system has been idle.
pub fn is_suppressed(settings: &ProtectionSettings, snapshot: &IdleSnapshot) -> bool {
    if settings.ignore_fullscreen && snapshot.fullscreen {
        return true;
    }
    if settings.ignore_manual_screensaver && snapshot.manual_screensaver {
        return true;
    }
    let display_wake_lock = *snapshot.display_wake_lock.as_ref().unwrap_or(&false);
    if settings.ignore_video_wake_lock && display_wake_lock {
        return true;
    }
    for exception in settings.exceptions.iter().filter(|exception| exception.enabled) {
        let is_running = snapshot
            .running_processes
            .iter()
            .any(|name| matches_pattern(&exception.binary, name));
        if !is_running {
            continue;
        }
        if exception.while_running {
            return true;
        }
        let is_foreground = snapshot
            .foreground_process
            .as_deref()
            .is_some_and(|name| matches_pattern(&exception.binary, name));
        if exception.while_foreground && is_foreground {
            return true;
        }
        if exception.while_fullscreen && snapshot.fullscreen {
            return true;
        }
        // Evaluated system-wide, like `ignore_video_wake_lock`: this process
        // being the one holding the request is not verified.
        if exception.while_display_lock && display_wake_lock {
            return true;
        }
    }
    false
}

/// True when the PC has been idle for the configured timeout and nothing
/// currently suppresses protection.
pub fn is_idle(settings: &ProtectionSettings, snapshot: &IdleSnapshot) -> bool {
    snapshot.idle >= Duration::from_secs(u64::from(settings.idle_minutes) * 60)
        && !is_suppressed(settings, snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matching() {
        assert!(matches_pattern("vlc.exe", "VLC.EXE"));
        assert!(matches_pattern("*.scr", "ssstars.scr"));
        assert!(matches_pattern("chrome*", "chrome.exe"));
        assert!(matches_pattern("fire?ox.exe", "firefox.exe"));
        assert!(!matches_pattern("vlc.exe", "notepad.exe"));
    }
}
