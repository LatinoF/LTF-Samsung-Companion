//! Idle detection, following LGTV Companion's design: time since the last
//! input, fullscreen windows, a running screensaver, video wake locks read
//! from the system's power requests, and per-application exceptions. Unlike
//! it, every screen is decided on its own: activity on one screen keeps only
//! that screen on, so the TV can turn black while the other monitor plays.

use crate::settings::{ProcessException, ProtectionSettings};
use std::collections::HashMap;
use std::time::Duration;
use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows_sys::Win32::Foundation::{
    BOOL, CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM, RECT,
};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromWindow,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
    TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, WS_EX_TOPMOST, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_TOOLWINDOW,
};

#[link(name = "ntdll")]
unsafe extern "system" {
    /// What `powercfg /requests` reads. `CallNtPowerInformation` refuses this
    /// level with an invalid-parameter error, so the call goes to ntdll, as
    /// LGTV Companion does. Needs administrative rights.
    fn NtPowerInformation(
        level: i32,
        input: *const core::ffi::c_void,
        input_length: u32,
        output: *mut core::ffi::c_void,
        output_length: u32,
    ) -> i32;
}

const GET_POWER_REQUEST_LIST: i32 = 45;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023_u32 as i32;
const STATUS_ACCESS_DENIED: i32 = 0xC000_0022_u32 as i32;

/// One monitor. `id` stays the same when Windows renumbers its displays.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub id: String,
    /// Name Windows uses now, such as `\\.\DISPLAY1`.
    pub device: String,
    pub name: String,
    pub primary: bool,
    /// Left, top, right, bottom, in desktop pixels.
    pub area: [i32; 4],
}

impl Screen {
    pub fn width(&self) -> i32 {
        self.area[2] - self.area[0]
    }

    pub fn height(&self) -> i32 {
        self.area[3] - self.area[1]
    }
}

/// A visible top-level window of another app.
#[derive(Clone, Debug)]
pub struct AppWindow {
    /// Executable file name, in lower case.
    pub process: String,
    /// `Screen::device` of the screen it is on.
    pub screen: String,
    /// Covers its whole screen, as fullscreen video and games do.
    pub fullscreen: bool,
    /// Always on top, such as a picture-in-picture player.
    pub topmost: bool,
}

/// A process that keeps the display on.
#[derive(Clone, Debug)]
pub struct DisplayRequest {
    /// Executable file name, in lower case.
    pub process: String,
    /// The request is for video playback, not only for keeping the screen on.
    pub video: bool,
}

/// A one-time read of everything the idle policy needs.
pub struct Snapshot {
    pub idle: Duration,
    pub screens: Vec<Screen>,
    /// From the top of the stack of windows down.
    pub windows: Vec<AppWindow>,
    pub foreground: Option<AppWindow>,
    /// Windows reports a fullscreen game or presentation.
    pub presentation: bool,
    pub screensaver: bool,
    pub requests: Result<Vec<DisplayRequest>, String>,
    /// Executable file names of every process, in lower case.
    pub processes: Vec<String>,
}

pub fn snapshot() -> Snapshot {
    let screens = screens();
    let mut names = HashMap::new();
    let windows = app_windows(&mut names);
    let foreground = foreground_window(&mut names);
    let processes = running_process_names();
    Snapshot {
        idle: last_input_idle(),
        screensaver: processes.iter().any(|name| name.ends_with(".scr")),
        presentation: presentation_mode(),
        // A layout this code does not expect must not stop the app.
        requests: std::panic::catch_unwind(display_requests)
            .unwrap_or_else(|_| Err("Video check failed".into())),
        screens,
        windows,
        foreground,
        processes,
    }
}

/// Time elapsed since the last keyboard or mouse input, system-wide.
pub fn last_input_idle() -> Duration {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return Duration::ZERO;
    }
    let now = unsafe { GetTickCount() };
    Duration::from_millis(u64::from(now.wrapping_sub(info.dwTime)))
}

// ------------------------------------------------------------- Screens

fn wide(text: &[u16]) -> String {
    let len = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..len])
}

/// Monitor names and stable paths by their current device name.
fn display_names() -> HashMap<String, (String, String)> {
    let mut found = HashMap::new();
    unsafe {
        let (mut path_count, mut mode_count) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != 0 {
            return found;
        }
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![std::mem::zeroed(); path_count as usize];
        let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![std::mem::zeroed(); mode_count as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            std::ptr::null_mut(),
        ) != 0
        {
            return found;
        }
        for path in &paths[..path_count as usize] {
            let mut source: DISPLAYCONFIG_SOURCE_DEVICE_NAME = std::mem::zeroed();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            let mut target: DISPLAYCONFIG_TARGET_DEVICE_NAME = std::mem::zeroed();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut source.header) == 0
                && DisplayConfigGetDeviceInfo(&mut target.header) == 0
            {
                found.insert(
                    wide(&source.viewGdiDeviceName),
                    (
                        wide(&target.monitorDevicePath),
                        wide(&target.monitorFriendlyDeviceName),
                    ),
                );
            }
        }
    }
    found
}

/// Every active monitor, the main one first.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        unsafe {
            (*(data as *mut Vec<HMONITOR>)).push(monitor);
        }
        1
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            std::ptr::addr_of_mut!(monitors) as LPARAM,
        );
    }
    let names = display_names();
    let mut screens: Vec<Screen> = monitors
        .into_iter()
        .enumerate()
        .filter_map(|(index, monitor)| {
            let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if unsafe { GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()) } == 0 {
                return None;
            }
            let device = wide(&info.szDevice);
            let rect = info.monitorInfo.rcMonitor;
            let (id, name) = names
                .get(&device)
                .filter(|(path, _)| !path.is_empty())
                .cloned()
                .unwrap_or_else(|| (device.clone(), String::new()));
            Some(Screen {
                id,
                name: if name.is_empty() {
                    format!("Screen {}", index + 1)
                } else {
                    name
                },
                primary: info.monitorInfo.dwFlags & 1 != 0,
                area: [rect.left, rect.top, rect.right, rect.bottom],
                device,
            })
        })
        .collect();
    screens.sort_by_key(|screen| (!screen.primary, screen.area[0], screen.area[1]));
    screens
}

// ------------------------------------------------------------- Windows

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

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn process_name(pid: u32, names: &mut HashMap<u32, String>) -> String {
    names
        .entry(pid)
        .or_insert_with(|| {
            process_path(pid)
                .map(|path| file_name(&path).to_lowercase())
                .unwrap_or_default()
        })
        .clone()
}

/// Device name of the screen a window is on, and whether it covers it.
unsafe fn window_screen(hwnd: HWND) -> Option<(String, bool)> {
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return None;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>()) == 0 {
            return None;
        }
        let area = info.monitorInfo.rcMonitor;
        let fullscreen = rect.left == area.left
            && rect.top == area.top
            && rect.right == area.right
            && rect.bottom == area.bottom;
        Some((wide(&info.szDevice), fullscreen))
    }
}

/// Whether a window is one the user sees as an app: shown, not hidden by the
/// system (cloaked), and not part of the desktop or the taskbar.
unsafe fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        ) >= 0
            && cloaked != 0
        {
            return false;
        }
        if (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOOLWINDOW != 0 {
            return false;
        }
        let mut class = [0u16; 64];
        let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
        !matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
    }
}

unsafe fn describe(hwnd: HWND, names: &mut HashMap<u32, String>) -> Option<AppWindow> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        // This app's own windows include the black overlay.
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let (screen, fullscreen) = window_screen(hwnd)?;
        Some(AppWindow {
            process: process_name(pid, names),
            screen,
            fullscreen,
            topmost: (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST != 0,
        })
    }
}

fn app_windows(names: &mut HashMap<u32, String>) -> Vec<AppWindow> {
    struct Found<'a> {
        names: &'a mut HashMap<u32, String>,
        windows: Vec<AppWindow>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let found = &mut *(data as *mut Found);
            if is_app_window(hwnd)
                && let Some(window) = describe(hwnd, found.names)
            {
                found.windows.push(window);
            }
        }
        1
    }
    let mut found = Found {
        names,
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(each), std::ptr::addr_of_mut!(found) as LPARAM);
    }
    found.windows
}

fn foreground_window(names: &mut HashMap<u32, String>) -> Option<AppWindow> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        describe(hwnd, names)
    }
}

fn presentation_mode() -> bool {
    let mut state = 0;
    unsafe {
        SHQueryUserNotificationState(&mut state) >= 0
            && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
    }
}

/// Apps with a visible window, as file name and full path, sorted by name and
/// without this app. Offered as choices for an exception.
pub fn windowed_apps() -> Vec<(String, String)> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe {
            if is_app_window(hwnd) && GetWindowTextLengthW(hwnd) > 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                let pids = &mut *(data as *mut Vec<u32>);
                if pid != 0 && pid != std::process::id() && !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
            1
        }
    }
    let mut pids: Vec<u32> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), std::ptr::addr_of_mut!(pids) as LPARAM);
    }
    let mut apps: Vec<(String, String)> = Vec::new();
    for pid in pids {
        let Some(path) = process_path(pid) else {
            continue;
        };
        let name = file_name(&path).to_string();
        if !apps.iter().any(|(known, _)| known.eq_ignore_ascii_case(&name)) {
            apps.push((name, path));
        }
    }
    apps.sort_by_key(|(name, _)| name.to_lowercase());
    apps
}

/// Full path of a running process with this file name.
pub fn find_process_path(name: &str) -> Option<String> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if wide(&entry.szExeFile).eq_ignore_ascii_case(name)
                    && let Some(path) = process_path(entry.th32ProcessID)
                {
                    found = Some(path);
                    break;
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        found
    }
}

/// Executable file names of every running process, in lower case.
pub fn running_process_names() -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return names;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let name = wide(&entry.szExeFile);
                if !name.is_empty() {
                    names.push(name.to_lowercase());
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

// ------------------------------------------------------ Power requests

/// Reads a value at an offset, if the buffer has it.
fn read_usize(data: &[u8], at: usize) -> Option<usize> {
    Some(usize::from_ne_bytes(data.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn read_text(data: &[u8], at: usize) -> String {
    let mut text = Vec::new();
    let mut index = at;
    while let Some(pair) = index
        .checked_add(2)
        .and_then(|end| data.get(index..end))
    {
        let unit = u16::from_ne_bytes([pair[0], pair[1]]);
        if unit == 0 || text.len() > 1024 {
            break;
        }
        text.push(unit);
        index += 2;
    }
    String::from_utf16_lossy(&text)
}

/// One request of the list, if it keeps the display on for a process. Every
/// offset is checked, so an unexpected layout skips the entry.
fn read_request(data: &[u8], index: usize) -> Option<DisplayRequest> {
    const DIAGNOSTIC: usize = 32; // 4 + 6 * 4, aligned to 8
    const USER_PROCESS: u32 = 1;
    const SIMPLE_STRING: u32 = 1;
    let start = read_usize(data, index.checked_mul(8)?.checked_add(8)?)?;
    if read_u32(data, start.checked_add(4)?)? == 0 {
        return None; // not display-required
    }
    let diagnostic = start.checked_add(DIAGNOSTIC)?;
    if read_u32(data, diagnostic.checked_add(8)?)? != USER_PROCESS {
        return None;
    }
    let name = read_usize(data, diagnostic.checked_add(16)?)?;
    if name == 0 {
        return None;
    }
    let process = file_name(&read_text(data, diagnostic.checked_add(name)?)).to_lowercase();
    if process.is_empty() {
        return None;
    }
    let reason = (|| {
        let offset = read_usize(data, diagnostic.checked_add(32)?)?;
        if offset == 0 {
            return None;
        }
        let reason = diagnostic.checked_add(offset)?;
        let flags = read_u32(data, reason)?;
        let text = read_usize(data, reason.checked_add(8)?)?;
        if flags & SIMPLE_STRING == 0 {
            return None;
        }
        Some(read_text(data, reason.checked_add(text)?))
    })()
    .unwrap_or_default();
    // Browsers name their video requests; Firefox-based ones do not.
    let video = reason.eq_ignore_ascii_case("Video Wake Lock")
        || (matches!(process.as_str(), "firefox.exe" | "zen.exe")
            && reason.eq_ignore_ascii_case("display request"));
    Some(DisplayRequest { process, video })
}

/// Processes that keep the display on. Layout of the list, from phnt's
/// `ntpoapi.h` (Windows 10 version 1607 and later, 64-bit): a count and an
/// offset per request; each request has a mask, six counters of which the
/// first is display-required, then a diagnostic buffer with the process
/// image name and the reason, at offsets from the buffer's start.
pub fn display_requests() -> Result<Vec<DisplayRequest>, String> {
    let mut length = 16 * 1024;
    let data = loop {
        // u64 storage keeps the pointer-sized fields aligned.
        let mut buffer = vec![0u64; length / 8];
        let status = unsafe {
            NtPowerInformation(
                GET_POWER_REQUEST_LIST,
                std::ptr::null(),
                0,
                buffer.as_mut_ptr().cast(),
                length as u32,
            )
        };
        if status == STATUS_BUFFER_TOO_SMALL && length < 4 * 1024 * 1024 {
            length *= 2;
            continue;
        }
        if status == STATUS_ACCESS_DENIED {
            return Err("Video check needs administrator rights".into());
        }
        if status != 0 {
            return Err(format!("Video check failed (status 0x{:08X})", status as u32));
        }
        break buffer;
    };
    let data: &[u8] =
        unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 8) };
    let count = read_usize(data, 0).unwrap_or(0).min(4096);
    let mut requests = Vec::new();
    for index in 0..count {
        if let Some(request) = read_request(data, index) {
            requests.push(request);
        }
    }
    Ok(requests)
}

// ------------------------------------------------------------ Decision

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
    match_rec(pattern.trim().as_bytes(), name.as_bytes())
}

/// What happens to one screen.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenState {
    pub screen: Screen,
    /// The user chose to protect it.
    pub chosen: bool,
    /// Why it stays on even when the PC is idle.
    pub paused: Option<String>,
    /// It should be black now.
    pub cover: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decision {
    pub idle_for: Duration,
    pub timeout: Duration,
    pub screens: Vec<ScreenState>,
    /// Why the video check could not run.
    pub video_error: Option<String>,
}

impl Decision {
    /// Areas of the screens to turn black.
    pub fn covered(&self) -> Vec<[i32; 4]> {
        self.screens
            .iter()
            .filter(|state| state.cover)
            .map(|state| state.screen.area)
            .collect()
    }

}

/// The windows in front on each screen, whichever screen has the focus:
/// the highest normal window there, and the always-on-top ones above it.
pub fn front_windows(snapshot: &Snapshot) -> Vec<&AppWindow> {
    let mut done: Vec<&str> = Vec::new();
    let mut front = Vec::new();
    for window in &snapshot.windows {
        if done.contains(&window.screen.as_str()) {
            continue;
        }
        front.push(window);
        if !window.topmost {
            done.push(&window.screen);
        }
    }
    front
}

/// Whether an enabled exception is about this process: then only the
/// exception decides whether it keeps a screen on.
fn has_exception(settings: &ProtectionSettings, process: &str) -> bool {
    settings
        .exceptions
        .iter()
        .any(|exception| exception.enabled && matches_pattern(&exception.binary, process))
}

/// Where a reason to stay on applies: one screen, or all of them.
type Pause = (Option<String>, String);

fn screens_of<'a>(windows: impl Iterator<Item = &'a AppWindow>) -> Vec<String> {
    let mut screens: Vec<String> = Vec::new();
    for window in windows {
        if !screens.contains(&window.screen) {
            screens.push(window.screen.clone());
        }
    }
    screens
}

/// Where an exception keeps the screens on, if all its conditions hold.
fn exception_pauses(exception: &ProcessException, snapshot: &Snapshot) -> Vec<Pause> {
    let pattern = exception.binary.as_str();
    if !snapshot.processes.iter().any(|name| matches_pattern(pattern, name)) {
        return Vec::new();
    }
    let windows = || {
        snapshot
            .windows
            .iter()
            .filter(|window| matches_pattern(pattern, &window.process))
    };
    let front = screens_of(
        front_windows(snapshot)
            .into_iter()
            .filter(|window| matches_pattern(pattern, &window.process)),
    );
    let mut fullscreen = screens_of(windows().filter(|window| window.fullscreen));
    // In front and fullscreen: on the same screen.
    if exception.while_foreground {
        fullscreen.retain(|screen| front.contains(screen));
    }
    let playing = snapshot.requests.as_ref().is_ok_and(|requests| {
        requests
            .iter()
            .any(|request| matches_pattern(pattern, &request.process))
    });
    if (exception.while_foreground && front.is_empty())
        || (exception.while_fullscreen && fullscreen.is_empty())
        || (exception.while_display_lock && !playing)
    {
        return Vec::new();
    }
    let mut state = Vec::new();
    if exception.while_foreground {
        state.push("in front");
    }
    if exception.while_fullscreen {
        state.push("fullscreen");
    }
    if exception.while_display_lock {
        state.push("playing");
    }
    let reason = if state.is_empty() {
        format!("{} is running", exception.friendly_name)
    } else {
        format!("{} is {}", exception.friendly_name, state.join(" and "))
    };
    let screens = if exception.while_fullscreen {
        fullscreen
    } else if exception.while_foreground {
        front
    } else if exception.while_display_lock {
        screens_of(windows())
    } else {
        return vec![(None, reason)];
    };
    if screens.is_empty() {
        return vec![(None, reason)];
    }
    screens
        .into_iter()
        .map(|screen| (Some(screen), reason.clone()))
        .collect()
}

/// The idle check in words, with the current settings: the idle time,
/// each enabled exception whose app runs with its chosen conditions, the
/// general rules that are on, and what happens to each chosen screen.
pub fn explain(settings: &ProtectionSettings, snapshot: &Snapshot) -> String {
    let yes_no = |value: bool| if value { "yes" } else { "no" };
    let screen_name = |device: &str| {
        snapshot
            .screens
            .iter()
            .find(|screen| screen.device == device)
            .map_or_else(|| device.to_string(), |screen| screen.name.clone())
    };
    let mut parts = vec![format!(
        "No input for {}s of {}s",
        snapshot.idle.as_secs(),
        settings.idle_seconds()
    )];
    for exception in settings.exceptions.iter().filter(|exception| exception.enabled) {
        let pattern = exception.binary.as_str();
        if !snapshot.processes.iter().any(|name| matches_pattern(pattern, name)) {
            continue;
        }
        let mut conditions = Vec::new();
        if exception.while_foreground {
            let front = front_windows(snapshot).iter().any(|window| matches_pattern(pattern, &window.process));
            conditions.push(format!("in front {}", yes_no(front)));
        }
        if exception.while_fullscreen {
            let fullscreen = snapshot
                .windows
                .iter()
                .any(|window| window.fullscreen && matches_pattern(pattern, &window.process));
            conditions.push(format!("fullscreen {}", yes_no(fullscreen)));
        }
        if exception.while_display_lock {
            conditions.push(match &snapshot.requests {
                Ok(requests) => format!(
                    "video {}",
                    yes_no(requests.iter().any(|request| matches_pattern(pattern, &request.process)))
                ),
                Err(_) => "video unknown".to_string(),
            });
        }
        let kept: Vec<String> = exception_pauses(exception, snapshot)
            .into_iter()
            .map(|(place, _)| place.map_or_else(|| "every screen".to_string(), |device| screen_name(&device)))
            .collect();
        let effect = if kept.is_empty() { "keeps nothing on".to_string() } else { format!("keeps {} on", kept.join(", ")) };
        parts.push(if conditions.is_empty() {
            format!("{}: running, {effect}", exception.friendly_name)
        } else {
            format!("{}: {}, {effect}", exception.friendly_name, conditions.join(", "))
        });
    }
    if settings.ignore_fullscreen {
        let apps: Vec<String> = snapshot
            .windows
            .iter()
            .filter(|window| window.fullscreen && !has_exception(settings, &window.process))
            .map(|window| format!("{} on {}", window.process, screen_name(&window.screen)))
            .collect();
        parts.push(format!("Fullscreen apps: {}", if apps.is_empty() { "none".into() } else { apps.join(", ") }));
    }
    if settings.ignore_video_wake_lock {
        parts.push(match &snapshot.requests {
            Ok(requests) => {
                let apps: Vec<&str> = requests
                    .iter()
                    .filter(|request| request.video && !has_exception(settings, &request.process))
                    .map(|request| request.process.as_str())
                    .collect();
                format!("Playing video: {}", if apps.is_empty() { "none".into() } else { apps.join(", ") })
            }
            Err(error) => format!("Playing video: {error}"),
        });
    }
    if settings.ignore_manual_screensaver {
        parts.push(format!("Screensaver: {}", yes_no(snapshot.screensaver)));
    }
    for state in decide(settings, snapshot).screens.iter().filter(|state| state.chosen) {
        parts.push(match &state.paused {
            Some(reason) => format!("{} stays on: {reason}", state.screen.name),
            None => format!("{} turns black when idle", state.screen.name),
        });
    }
    parts.join(" · ")
}

/// When each screen was last kept on by an exception or a rule. While
/// something keeps a screen on, that screen is in use; when it stops, such
/// as a fullscreen video that ends, the idle time of the screen starts from
/// then, not from the last input.
#[derive(Debug, Default)]
pub struct Activity {
    last: std::collections::BTreeMap<String, std::time::Instant>,
}

impl Activity {
    /// `decide`, with the screens kept on until now counted as in use.
    pub fn decide(&mut self, settings: &ProtectionSettings, snapshot: &Snapshot) -> Decision {
        self.decide_at(settings, snapshot, std::time::Instant::now())
    }

    fn decide_at(&mut self, settings: &ProtectionSettings, snapshot: &Snapshot, now: std::time::Instant) -> Decision {
        let mut decision = decide(settings, snapshot);
        for state in &mut decision.screens {
            if state.paused.is_some() {
                self.last.insert(state.screen.device.clone(), now);
            }
            let since = self
                .last
                .get(&state.screen.device)
                .map_or(snapshot.idle, |at| now.saturating_duration_since(*at));
            let idle_for = snapshot.idle.min(since);
            state.cover = state.chosen && state.paused.is_none() && idle_for >= decision.timeout;
        }
        // The countdown follows the screen nearest to turning black.
        if let Some(nearest) = decision
            .screens
            .iter()
            .filter(|state| state.chosen && state.paused.is_none())
            .map(|state| {
                let since = self
                    .last
                    .get(&state.screen.device)
                    .map_or(snapshot.idle, |at| now.saturating_duration_since(*at));
                snapshot.idle.min(since)
            })
            .max()
        {
            decision.idle_for = nearest;
        }
        decision
    }
}

/// Decide, screen by screen, which ones turn black now. Does not look at
/// whether protection is on, so automation can use the same answer.
pub fn decide(settings: &ProtectionSettings, snapshot: &Snapshot) -> Decision {
    let mut pauses: Vec<Pause> = Vec::new();
    if settings.ignore_manual_screensaver && snapshot.screensaver {
        pauses.push((None, "A screensaver is running".into()));
    }
    if settings.ignore_fullscreen {
        for window in snapshot
            .windows
            .iter()
            .filter(|window| window.fullscreen && !has_exception(settings, &window.process))
        {
            pauses.push((
                Some(window.screen.clone()),
                format!("{} is fullscreen", window.process),
            ));
        }
        if snapshot.presentation
            && let Some(window) = &snapshot.foreground
        {
            pauses.push((
                Some(window.screen.clone()),
                format!("{} is presenting", window.process),
            ));
        }
    }
    if settings.ignore_video_wake_lock
        && let Ok(requests) = &snapshot.requests
    {
        for request in requests
            .iter()
            .filter(|request| request.video && !has_exception(settings, &request.process))
        {
            let windows = snapshot
                .windows
                .iter()
                .filter(|window| window.process == request.process);
            // A fullscreen player shows where the video is; otherwise every
            // screen with a window of the app could be the one.
            let fullscreen = screens_of(windows.clone().filter(|window| window.fullscreen));
            let screens = if fullscreen.is_empty() {
                screens_of(windows)
            } else {
                fullscreen
            };
            for screen in screens {
                pauses.push((Some(screen), format!("{} is playing video", request.process)));
            }
        }
    }
    for exception in settings.exceptions.iter().filter(|exception| exception.enabled) {
        pauses.extend(exception_pauses(exception, snapshot));
    }

    let timeout = Duration::from_secs(u64::from(settings.idle_seconds()));
    let idle = snapshot.idle >= timeout;
    let screens = snapshot
        .screens
        .iter()
        .map(|screen| {
            let chosen = settings.screens.is_empty() || settings.screens.contains(&screen.id);
            let paused = pauses
                .iter()
                .find(|(place, _)| place.as_ref().is_none_or(|place| *place == screen.device))
                .map(|(_, reason)| reason.clone());
            ScreenState {
                cover: chosen && idle && paused.is_none(),
                screen: screen.clone(),
                chosen,
                paused,
            }
        })
        .collect();
    Decision {
        idle_for: snapshot.idle,
        timeout,
        screens,
        video_error: snapshot.requests.as_ref().err().cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints what the idle check sees now, with the saved settings. Changes
    /// nothing. Run with `--ignored`.
    #[test]
    #[ignore]
    fn prints_the_real_decision() {
        let settings = crate::settings::load().expect("settings").protection;
        let snapshot = snapshot();
        for window in &snapshot.windows {
            println!("window {window:?}");
        }
        println!("front {:?}", front_windows(&snapshot));
        println!("requests {:?}", snapshot.requests);
        for state in decide(&settings, &snapshot).screens {
            println!("screen {} {} chosen={} paused={:?}", state.screen.device, state.screen.name, state.chosen, state.paused);
        }
    }

    #[test]
    fn wildcard_matching() {
        assert!(matches_pattern("vlc.exe", "VLC.EXE"));
        assert!(matches_pattern("*.scr", "ssstars.scr"));
        assert!(matches_pattern("chrome*", "chrome.exe"));
        assert!(matches_pattern("fire?ox.exe", "firefox.exe"));
        assert!(!matches_pattern("vlc.exe", "notepad.exe"));
    }

    fn screen(device: &str) -> Screen {
        Screen {
            id: device.into(),
            device: device.into(),
            name: device.into(),
            primary: false,
            area: [0, 0, 1, 1],
        }
    }

    fn sample() -> Snapshot {
        Snapshot {
            idle: Duration::from_secs(3600),
            screens: vec![screen("tv"), screen("monitor")],
            windows: vec![
                AppWindow {
                    process: "code.exe".into(),
                    screen: "monitor".into(),
                    fullscreen: false,
                    topmost: false,
                },
                AppWindow {
                    process: "firefox.exe".into(),
                    screen: "monitor".into(),
                    fullscreen: false,
                    topmost: false,
                },
            ],
            foreground: None,
            presentation: false,
            screensaver: false,
            requests: Ok(vec![DisplayRequest {
                process: "firefox.exe".into(),
                video: true,
            }]),
            processes: vec!["firefox.exe".into()],
        }
    }

    #[test]
    fn video_on_one_screen_keeps_only_that_screen_on() {
        let decision = decide(&ProtectionSettings::default(), &sample());
        assert!(decision.screens[0].cover);
        assert!(!decision.screens[1].cover);
        assert!(decision.screens[1].paused.is_some());
    }

    #[test]
    fn exception_conditions_must_all_hold() {
        let mut settings = ProtectionSettings {
            ignore_video_wake_lock: false,
            ..ProtectionSettings::default()
        };
        settings.exceptions.push(ProcessException {
            binary: "firefox.exe".into(),
            friendly_name: "Firefox".into(),
            while_foreground: true,
            while_display_lock: true,
            ..ProcessException::default()
        });
        // Playing but under another window: no pause.
        assert!(decide(&settings, &sample()).screens.iter().all(|state| state.cover));
        // On top of its screen, while the focus is on the other screen.
        let mut snapshot = sample();
        snapshot.windows.swap(0, 1);
        snapshot.windows.insert(
            0,
            AppWindow { process: "explorer.exe".into(), screen: "tv".into(), fullscreen: false, topmost: false },
        );
        snapshot.foreground = Some(snapshot.windows[0].clone());
        let decision = decide(&settings, &snapshot);
        assert!(decision.screens[0].cover);
        assert!(!decision.screens[1].cover);
    }

    #[test]
    fn an_exception_overrides_the_general_rules_for_its_app() {
        let mut settings = ProtectionSettings::default();
        assert!(settings.ignore_video_wake_lock);
        settings.exceptions.push(ProcessException {
            binary: "firefox.exe".into(),
            friendly_name: "Firefox".into(),
            while_fullscreen: true,
            while_display_lock: true,
            ..ProcessException::default()
        });
        // Playing a video in a window: the exception wants fullscreen too.
        assert!(decide(&settings, &sample()).screens.iter().all(|state| state.cover));
        let mut snapshot = sample();
        snapshot.windows[1].fullscreen = true;
        let decision = decide(&settings, &snapshot);
        assert!(decision.screens[0].cover);
        assert_eq!(decision.screens[1].paused.as_deref(), Some("Firefox is fullscreen and playing"));
    }

    #[test]
    fn explains_the_exceptions_with_their_conditions() {
        let mut settings = ProtectionSettings {
            ignore_fullscreen: false,
            ignore_video_wake_lock: false,
            ignore_manual_screensaver: false,
            idle_seconds: Some(60),
            ..ProtectionSettings::default()
        };
        settings.exceptions.push(ProcessException {
            binary: "firefox.exe".into(),
            friendly_name: "Firefox".into(),
            while_fullscreen: true,
            while_display_lock: true,
            ..ProcessException::default()
        });
        let text = explain(&settings, &sample());
        assert_eq!(
            text,
            "No input for 3600s of 60s · Firefox: fullscreen no, video yes, keeps nothing on · \
             tv turns black when idle · monitor turns black when idle"
        );
    }

    #[test]
    fn idle_time_starts_again_when_an_exception_stops_keeping_the_screen_on() {
        let mut settings = ProtectionSettings::default();
        settings.exceptions.push(ProcessException {
            binary: "firefox.exe".into(),
            friendly_name: "Firefox".into(),
            while_fullscreen: true,
            ..ProcessException::default()
        });
        let timeout = Duration::from_secs(u64::from(settings.idle_seconds()));
        let start = std::time::Instant::now();
        let mut activity = Activity::default();
        // A fullscreen video, an hour without input: the screen stays on.
        let mut playing = sample();
        playing.windows[1].fullscreen = true;
        assert!(activity.decide_at(&settings, &playing, start).screens[1].paused.is_some());
        // The video ends: the screen is not idle yet.
        let ended = sample();
        let soon = start + Duration::from_secs(5);
        assert!(!activity.decide_at(&settings, &ended, soon).screens[1].cover);
        // The idle time has passed since then: it turns black.
        let later = start + timeout + Duration::from_secs(1);
        assert!(activity.decide_at(&settings, &ended, later).screens[1].cover);
    }

    #[test]
    fn always_on_top_windows_do_not_hide_the_app_in_front() {
        let mut snapshot = sample();
        snapshot.windows.swap(0, 1);
        snapshot.windows.insert(
            0,
            AppWindow { process: "pip.exe".into(), screen: "monitor".into(), fullscreen: false, topmost: true },
        );
        let front: Vec<&str> = front_windows(&snapshot).iter().map(|window| window.process.as_str()).collect();
        assert_eq!(front, ["pip.exe", "firefox.exe"]);
    }
}