//! System tray icon: minimize/close-to-tray behavior and a right-click
//! Open/Exit menu, subclassing the application's own main window (found by
//! its title) rather than creating a second one.

use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, EnumWindows, GetCursorPos, GetWindowTextW,
    GetWindowThreadProcessId, LoadIconW, IDI_APPLICATION, MF_STRING, PostMessageW,
    RegisterWindowMessageW, SetForegroundWindow, ShowWindow, TrackPopupMenu, SIZE_MINIMIZED,
    SW_HIDE, SW_RESTORE, TPM_RETURNCMD, WM_APP, WM_CLOSE, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    WM_NCDESTROY, WM_RBUTTONUP, WM_SIZE,
};

static CLOSE: AtomicBool = AtomicBool::new(false);
static MINIMIZE: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);

const ID: usize = 0x4c5453_43; // arbitrary, unique to this app's subclass
const TRAY_MESSAGE: u32 = WM_APP + 0x391;
const HIDE_MESSAGE: u32 = WM_APP + 0x392;
const RESTORE_COMMAND: usize = 1;
const EXIT_COMMAND: usize = 2;

unsafe extern "system" fn find_window(hwnd: HWND, param: LPARAM) -> i32 {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != std::process::id() {
            return 1;
        }
        let mut title = [0u16; 128];
        let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
        if len > 0 && String::from_utf16_lossy(&title[..len as usize]) == crate::ui::WINDOW_TITLE {
            *(param as *mut HWND) = hwnd;
            return 0;
        }
        1
    }
}

pub fn window() -> HWND {
    let mut hwnd: HWND = std::ptr::null_mut();
    unsafe {
        EnumWindows(Some(find_window), std::ptr::addr_of_mut!(hwnd) as LPARAM);
    }
    hwnd
}

/// Minimizes and hides the window, for a "start minimized" preference; the
/// windowing layer has no option to suppress its initial appearance.
pub fn hide_minimized() {
    let hwnd = window();
    if !hwnd.is_null() && READY.load(Ordering::Relaxed) {
        unsafe {
            ShowWindow(hwnd, windows_sys::Win32::UI::WindowsAndMessaging::SW_MINIMIZE);
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

fn taskbar_created() -> u32 {
    static MESSAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MESSAGE.get_or_init(|| {
        let name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = TRAY_MESSAGE;
    data.hIcon = unsafe {
        // No custom icon is embedded yet; this falls back to the generic
        // application icon until one is added to build.rs.
        let module = GetModuleHandleW(std::ptr::null());
        let icon = LoadIconW(module, 1_usize as *const u16);
        if icon.is_null() {
            LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
        } else {
            icon
        }
    };
    for (dst, src) in data.szTip.iter_mut().zip(crate::ui::WINDOW_TITLE.encode_utf16()) {
        *dst = src;
    }
    data
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        let close_to_tray = READY.load(Ordering::Relaxed) && CLOSE.load(Ordering::Relaxed);
        let minimize_to_tray = READY.load(Ordering::Relaxed) && MINIMIZE.load(Ordering::Relaxed);
        if msg == WM_CLOSE && close_to_tray {
            ShowWindow(hwnd, SW_HIDE);
            return 0;
        }
        if msg == WM_SIZE && wparam == SIZE_MINIMIZED as usize && minimize_to_tray {
            PostMessageW(hwnd, HIDE_MESSAGE, 0, 0);
        }
        if msg == HIDE_MESSAGE {
            ShowWindow(hwnd, SW_HIDE);
            return 0;
        }
        if msg == TRAY_MESSAGE {
            match lparam as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }
                WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    if !menu.is_null() {
                        let open: Vec<u16> =
                            format!("Open {}\0", crate::ui::WINDOW_TITLE).encode_utf16().collect();
                        let exit: Vec<u16> = "Exit\0".encode_utf16().collect();
                        AppendMenuW(menu, MF_STRING, RESTORE_COMMAND, open.as_ptr());
                        AppendMenuW(menu, MF_STRING, EXIT_COMMAND, exit.as_ptr());
                        let mut point = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut point);
                        SetForegroundWindow(hwnd);
                        let choice = TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD,
                            point.x,
                            point.y,
                            0,
                            hwnd,
                            std::ptr::null(),
                        );
                        DestroyMenu(menu);
                        if choice == RESTORE_COMMAND as i32 {
                            ShowWindow(hwnd, SW_RESTORE);
                            SetForegroundWindow(hwnd);
                        } else if choice == EXIT_COMMAND as i32 {
                            CLOSE.store(false, Ordering::Relaxed);
                            PostMessageW(hwnd, WM_CLOSE, 0, 0);
                        }
                    }
                }
                _ => {}
            }
            return 0;
        }
        if msg == taskbar_created() && READY.load(Ordering::Relaxed) {
            Shell_NotifyIconW(NIM_ADD, &icon_data(hwnd));
        }
        if msg == WM_NCDESTROY {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
            RemoveWindowSubclass(hwnd, Some(subclass), ID);
            READY.store(false, Ordering::Relaxed);
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

/// Enables or disables close-to-tray/minimize-to-tray. Fails if the main
/// window does not exist yet; callers should retry shortly after.
pub fn configure(close: bool, minimize: bool) -> Result<(), String> {
    let hwnd = window();
    if hwnd.is_null() {
        return Err("Cannot find the application window for tray integration".into());
    }
    if close || minimize {
        if !READY.load(Ordering::Relaxed) {
            let data = icon_data(hwnd);
            if data.hIcon.is_null() || unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
                return Err("Cannot create the system tray icon".into());
            }
            if unsafe { SetWindowSubclass(hwnd, Some(subclass), ID, 0) } == 0 {
                unsafe {
                    Shell_NotifyIconW(NIM_DELETE, &data);
                }
                return Err("Cannot enable tray window handling".into());
            }
            READY.store(true, Ordering::Relaxed);
        }
    } else if READY.swap(false, Ordering::Relaxed) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
            RemoveWindowSubclass(hwnd, Some(subclass), ID);
        }
    }
    CLOSE.store(close, Ordering::Relaxed);
    MINIMIZE.store(minimize, Ordering::Relaxed);
    Ok(())
}
