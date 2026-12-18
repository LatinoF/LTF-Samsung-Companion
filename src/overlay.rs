//! Per-monitor, exact-black, borderless overlay windows: the OLED-protection
//! fallback used until native panel-off is verified against real hardware.
//! Runs its own message loop on a dedicated thread, independent from
//! windows-reactor's own window management, and is only ever shown after
//! the configured idle timeout while protection is enabled, or when the
//! user explicitly asks to preview it.
//!
//! Like a screensaver, any keyboard or mouse input removes it at once. The
//! overlay covers every monitor, the app's own window included, so it must
//! never depend on a button the user cannot reach.

use std::sync::Arc;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, EnumDisplayMonitors, HDC, HMONITOR};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_TOPMOST,
    KillTimer, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, RegisterClassW, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOSIZE, SetCursor, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
    WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SETCURSOR,
    WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_VISIBLE,
};

const CLASS_NAME: &str = "LTFSamsungCompanionOverlay\0";
const WM_OVERLAY_SHOW: u32 = WM_APP + 1;
const WM_OVERLAY_HIDE: u32 = WM_APP + 2;
const WM_OVERLAY_QUIT: u32 = WM_APP + 3;
/// Posted by the window procedure when the overlay itself was clicked.
const WM_OVERLAY_INPUT: u32 = WM_APP + 4;

/// How often the overlay looks for new input while it is shown.
const INPUT_POLL_MS: u32 = 100;
/// Input right after showing belongs to the action that showed it, such as
/// releasing the preview button, so it does not count.
const GRACE_MS: u32 = 700;

/// Controls the overlay windows from any thread. Dropping it tears them
/// down and stops the background thread.
pub struct Overlay {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
    /// Set when user input removed the overlay, until the app reads it.
    dismissed: Arc<AtomicBool>,
}

impl Overlay {
    pub fn start() -> Result<Self, String> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let dismissed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dismissed);
        let join = std::thread::Builder::new()
            .name("overlay".into())
            .spawn(move || run(ready_tx, flag))
            .map_err(|error| error.to_string())?;
        let thread_id = ready_rx
            .recv()
            .map_err(|_| "Overlay thread did not start".to_string())?;
        Ok(Self {
            thread_id,
            join: Some(join),
            dismissed,
        })
    }

    pub fn show(&self) {
        self.dismissed.store(false, Ordering::Relaxed);
        unsafe {
            PostThreadMessageW(self.thread_id, WM_OVERLAY_SHOW, 0, 0);
        }
    }

    pub fn hide(&self) {
        unsafe {
            PostThreadMessageW(self.thread_id, WM_OVERLAY_HIDE, 0, 0);
        }
    }

    /// Whether user input removed the overlay since the last call.
    pub fn take_dismissed(&self) -> bool {
        self.dismissed.swap(false, Ordering::Relaxed)
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            PostThreadMessageW(self.thread_id, WM_OVERLAY_QUIT, 0, 0);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Tick count of the last keyboard or mouse input in the session.
fn last_input() -> Option<u32> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    (unsafe { GetLastInputInfo(&mut info) } != 0).then_some(info.dwTime)
}

/// What the overlay thread tracks while the windows are shown.
struct Shown {
    windows: Vec<HWND>,
    timer: usize,
    since: u32,
    baseline: Option<u32>,
}

fn run(ready: mpsc::Sender<u32>, dismissed: Arc<AtomicBool>) {
    let thread_id = unsafe { GetCurrentThreadId() };
    // A thread's message queue is created lazily on its first User32 call;
    // force it to exist before publishing `thread_id` to other threads.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
    }
    if ready.send(thread_id).is_err() {
        return;
    }
    register_class();

    let mut shown: Option<Shown> = None;
    let dismiss = |shown: &mut Option<Shown>| {
        if shown.is_some() {
            hide_windows(shown);
            dismissed.store(true, Ordering::Relaxed);
        }
    };
    loop {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        let result = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        match msg.message {
            WM_OVERLAY_SHOW if msg.hwnd.is_null() => show_windows(&mut shown),
            WM_OVERLAY_HIDE if msg.hwnd.is_null() => hide_windows(&mut shown),
            WM_OVERLAY_QUIT if msg.hwnd.is_null() => break,
            WM_OVERLAY_INPUT => dismiss(&mut shown),
            WM_TIMER if msg.hwnd.is_null() => {
                let Some(state) = shown.as_mut() else {
                    continue;
                };
                let now = unsafe { GetTickCount() };
                let input = last_input();
                if now.wrapping_sub(state.since) < GRACE_MS {
                    state.baseline = input;
                } else if input.is_some() && input != state.baseline {
                    dismiss(&mut shown);
                }
            }
            _ => unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
    }
    hide_windows(&mut shown);
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        // No pointer over the black area: it would be the only lit pixels.
        WM_SETCURSOR => {
            unsafe { SetCursor(std::ptr::null_mut()) };
            1
        }
        // Covered by the input check too; this answers at once.
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_KEYDOWN | WM_SYSKEYDOWN => {
            unsafe {
                PostThreadMessageW(GetCurrentThreadId(), WM_OVERLAY_INPUT, 0, 0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let class_name: Vec<u16> = CLASS_NAME.encode_utf16().collect();
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(std::ptr::null()),
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: CreateSolidBrush(0), // 0x000000: exact black
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&class);
    });
}

fn show_windows(shown: &mut Option<Shown>) {
    if shown.is_some() {
        return; // already shown
    }
    let windows: Vec<HWND> = monitor_rects().into_iter().filter_map(create_window).collect();
    if windows.is_empty() {
        return;
    }
    let timer = unsafe { SetTimer(std::ptr::null_mut(), 0, INPUT_POLL_MS, None) };
    *shown = Some(Shown {
        windows,
        timer,
        since: unsafe { GetTickCount() },
        baseline: last_input(),
    });
}

fn hide_windows(shown: &mut Option<Shown>) {
    let Some(state) = shown.take() else {
        return;
    };
    unsafe {
        if state.timer != 0 {
            KillTimer(std::ptr::null_mut(), state.timer);
        }
        for hwnd in state.windows {
            DestroyWindow(hwnd);
        }
    }
}

fn create_window(rect: RECT) -> Option<HWND> {
    let class_name: Vec<u16> = CLASS_NAME.encode_utf16().collect();
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return None;
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        Some(hwnd)
    }
}

fn monitor_rects() -> Vec<RECT> {
    let mut rects: Vec<RECT> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect_monitor_rect),
            std::ptr::addr_of_mut!(rects) as LPARAM,
        );
    }
    rects
}

unsafe extern "system" fn collect_monitor_rect(
    _monitor: HMONITOR,
    _dc: HDC,
    rect: *mut RECT,
    data: LPARAM,
) -> i32 {
    unsafe {
        let rects = &mut *(data as *mut Vec<RECT>);
        rects.push(*rect);
        1 // continue enumeration
    }
}