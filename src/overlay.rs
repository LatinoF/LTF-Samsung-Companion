//! Per-monitor, exact-black, borderless overlay windows: the OLED-protection
//! fallback used until native panel-off is verified against real hardware.
//! Runs its own message loop on a dedicated thread, independent from
//! windows-reactor's own window management, and is only ever shown after
//! the configured idle timeout while protection is enabled, or when the
//! user explicitly asks to preview it.

use std::sync::mpsc;
use std::sync::Once;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, EnumDisplayMonitors, HDC, HMONITOR};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, PeekMessageW,
    PostThreadMessageW, RegisterClassW, SetWindowPos, ShowWindow, TranslateMessage, HWND_TOPMOST,
    MSG, PM_NOREMOVE, SWP_NOACTIVATE, SWP_NOSIZE, SW_SHOWNOACTIVATE, WM_APP, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

const CLASS_NAME: &str = "LTFSamsungCompanionOverlay\0";
const WM_OVERLAY_SHOW: u32 = WM_APP + 1;
const WM_OVERLAY_HIDE: u32 = WM_APP + 2;
const WM_OVERLAY_QUIT: u32 = WM_APP + 3;

/// Controls the overlay windows from any thread. Dropping it tears them
/// down and stops the background thread.
pub struct Overlay {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl Overlay {
    pub fn start() -> Result<Self, String> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name("overlay".into())
            .spawn(move || run(ready_tx))
            .map_err(|error| error.to_string())?;
        let thread_id = ready_rx
            .recv()
            .map_err(|_| "Overlay thread did not start".to_string())?;
        Ok(Self {
            thread_id,
            join: Some(join),
        })
    }

    pub fn show(&self) {
        unsafe {
            PostThreadMessageW(self.thread_id, WM_OVERLAY_SHOW, 0, 0);
        }
    }

    pub fn hide(&self) {
        unsafe {
            PostThreadMessageW(self.thread_id, WM_OVERLAY_HIDE, 0, 0);
        }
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

fn run(ready: mpsc::Sender<u32>) {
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

    let mut windows: Vec<HWND> = Vec::new();
    loop {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        let result = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        if msg.hwnd.is_null() {
            match msg.message {
                WM_OVERLAY_SHOW => show_windows(&mut windows),
                WM_OVERLAY_HIDE => hide_windows(&mut windows),
                WM_OVERLAY_QUIT => break,
                _ => {}
            }
        } else {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    hide_windows(&mut windows);
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let class_name: Vec<u16> = CLASS_NAME.encode_utf16().collect();
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(DefWindowProcW),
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

fn show_windows(windows: &mut Vec<HWND>) {
    if !windows.is_empty() {
        return; // already shown
    }
    for rect in monitor_rects() {
        if let Some(hwnd) = create_window(rect) {
            windows.push(hwnd);
        }
    }
}

fn hide_windows(windows: &mut Vec<HWND>) {
    for hwnd in windows.drain(..) {
        unsafe {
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
