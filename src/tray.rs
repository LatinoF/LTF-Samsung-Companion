//! Notification area icon: close and minimize to tray, an Open/Exit menu, and
//! the chosen icon in the color that suits the taskbar. It subclasses the
//! app's own main window, found by its title, as LTF MediaBox does.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, DestroyMenu, EnumWindows, GetCursorPos, GetWindowTextW,
            GetWindowThreadProcessId, IDI_APPLICATION, LoadIconW, MF_STRING, PostMessageW,
            RegisterWindowMessageW, SIZE_MINIMIZED, SW_HIDE, SW_RESTORE, SetForegroundWindow,
            ShowWindow, TPM_RETURNCMD, TrackPopupMenu, WM_APP, WM_CLOSE, WM_LBUTTONDBLCLK,
            WM_LBUTTONUP, WM_NCDESTROY, WM_RBUTTONUP, WM_SIZE,
        },
    },
};

static CLOSE: AtomicBool = AtomicBool::new(false);
static MINIMIZE: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static ICON: Mutex<Icon> = Mutex::new(Icon {
    id: "",
    on_light: false,
    handle: 0,
});

/// Icon on screen.
struct Icon {
    id: &'static str,
    on_light: bool,
    handle: isize,
}

const ID: usize = 0x4c54_5343;
const TRAY_MESSAGE: u32 = WM_APP + 0x391;
const HIDE_MESSAGE: u32 = WM_APP + 0x392;
const RESTORE_COMMAND: usize = 1;
const EXIT_COMMAND: usize = 2;

unsafe extern "system" fn find_window(hwnd: HWND, param: LPARAM) -> i32 {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid != std::process::id() {
        return 1;
    }
    let mut title = [0u16; 128];
    let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
    if len > 0 && crate::ui::is_window_title(&String::from_utf16_lossy(&title[..len as usize])) {
        unsafe {
            *(param as *mut HWND) = hwnd;
        }
        return 0;
    }
    1
}

thread_local! {
    /// Told when the window goes to the tray and comes back, on the UI thread.
    static VISIBILITY: std::cell::RefCell<Option<Box<dyn Fn(bool)>>> = const { std::cell::RefCell::new(None) };
}

/// Calls `changed` with false when the window hides in the tray and with
/// true just before it shows again. Call it on the UI thread.
pub fn on_visibility(changed: impl Fn(bool) + 'static) {
    VISIBILITY.with(|callback| *callback.borrow_mut() = Some(Box::new(changed)));
}

fn notify(shown: bool) {
    VISIBILITY.with(|callback| {
        if let Some(changed) = &*callback.borrow() {
            changed(shown);
        }
    });
}

/// Whether closing the window only hides it in the tray.
pub fn closes_to_tray() -> bool {
    READY.load(Ordering::Relaxed) && CLOSE.load(Ordering::Relaxed)
}

/// The main window, null before it exists.
pub fn main_window() -> HWND {
    let mut hwnd: HWND = std::ptr::null_mut();
    unsafe {
        EnumWindows(Some(find_window), (&mut hwnd as *mut HWND) as LPARAM);
    }
    hwnd
}

/// Whether the taskbar is light, which has its own setting in Windows.
fn light_taskbar() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_value::<u32, _>("SystemUsesLightTheme"))
        .is_ok_and(|value| value != 0)
}

/// Picture in one color that stands out from the taskbar.
fn create_icon(hwnd: HWND, id: &str, on_light: bool) -> isize {
    use windows_sys::Win32::{
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
        },
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::{CreateIconIndirect, ICONINFO, SM_CXSMICON},
        },
    };
    unsafe {
        let wanted = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd).max(96));
        let (size, mask) = crate::tray_icons::find(id).mask(usize::try_from(wanted).unwrap_or(16));
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of_val(&info.bmiHeader) as u32;
        info.bmiHeader.biWidth = size as i32;
        // Negative for rows from top to bottom.
        info.bmiHeader.biHeight = -(size as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut pixels = std::ptr::null_mut();
        let color = CreateDIBSection(
            std::ptr::null_mut(),
            &info,
            DIB_RGB_COLORS,
            &mut pixels,
            std::ptr::null_mut(),
            0,
        );
        if color.is_null() || pixels.is_null() {
            return 0;
        }
        let shade = if on_light { 26 } else { 255 };
        let pixels = std::slice::from_raw_parts_mut(pixels.cast::<u32>(), mask.len());
        for (pixel, opacity) in pixels.iter_mut().zip(mask) {
            *pixel = u32::from_be_bytes([*opacity, shade, shade, shade]);
        }
        let empty = CreateBitmap(size as i32, size as i32, 1, 1, std::ptr::null());
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: empty,
            hbmColor: color,
        });
        DeleteObject(color);
        DeleteObject(empty);
        icon as isize
    }
}

/// Show this icon, in the color that suits the taskbar now.
pub fn set_icon(id: &str) {
    let hwnd = main_window();
    let id = crate::tray_icons::find(id).id;
    let on_light = light_taskbar();
    let old = {
        let Ok(mut icon) = ICON.lock() else { return };
        if hwnd.is_null() || (icon.id == id && icon.on_light == on_light && icon.handle != 0) {
            return;
        }
        let handle = create_icon(hwnd, id, on_light);
        if handle == 0 {
            return;
        }
        std::mem::replace(
            &mut *icon,
            Icon {
                id,
                on_light,
                handle,
            },
        )
    };
    unsafe {
        if READY.load(Ordering::Relaxed) {
            Shell_NotifyIconW(NIM_MODIFY, &icon_data(hwnd));
        }
        if old.handle != 0 {
            windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(old.handle as _);
        }
    }
}

/// Take the minimized window off the taskbar, after a minimized start.
pub fn hide_minimized() {
    let hwnd = main_window();
    if !hwnd.is_null()
        && READY.load(Ordering::Relaxed)
        && unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsIconic(hwnd) } != 0
    {
        unsafe { ShowWindow(hwnd, SW_HIDE) };
        notify(false);
    }
}

/// Message sent when the taskbar was created again.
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
    data.hIcon = ICON
        .lock()
        .map_or(std::ptr::null_mut(), |icon| icon.handle as _);
    if data.hIcon.is_null() {
        data.hIcon = unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let icon = LoadIconW(module, std::ptr::without_provenance(1));
            if icon.is_null() {
                LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
            } else {
                icon
            }
        };
    }
    for (dst, src) in data.szTip.iter_mut().zip(crate::ui::APP_NAME.encode_utf16()) {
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
    let ready = READY.load(Ordering::Relaxed);
    if msg == WM_CLOSE && ready && CLOSE.load(Ordering::Relaxed) {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
        notify(false);
        return 0;
    }
    if msg == WM_SIZE
        && wparam == SIZE_MINIMIZED as usize
        && ready
        && MINIMIZE.load(Ordering::Relaxed)
    {
        unsafe {
            PostMessageW(hwnd, HIDE_MESSAGE, 0, 0);
        }
    }
    if msg == HIDE_MESSAGE {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
        notify(false);
        return 0;
    }
    if msg == TRAY_MESSAGE {
        match lparam as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => unsafe {
                notify(true);
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            },
            WM_RBUTTONUP => unsafe {
                let menu = CreatePopupMenu();
                if !menu.is_null() {
                    let open: Vec<u16> = format!("Open {}\0", crate::ui::APP_NAME)
                        .encode_utf16()
                        .collect();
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
                        notify(true);
                        ShowWindow(hwnd, SW_RESTORE);
                        SetForegroundWindow(hwnd);
                    } else if choice == EXIT_COMMAND as i32 {
                        CLOSE.store(false, Ordering::Relaxed);
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    }
                }
            },
            _ => {}
        }
        return 0;
    }
    if msg == taskbar_created() && ready {
        unsafe { Shell_NotifyIconW(NIM_ADD, &icon_data(hwnd)) };
    }
    if msg == WM_NCDESTROY {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
            RemoveWindowSubclass(hwnd, Some(subclass), ID);
        }
        READY.store(false, Ordering::Relaxed);
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Enables or disables close and minimize to tray. Fails while the main
/// window does not exist yet; callers retry shortly after.
pub fn configure(close: bool, minimize: bool) -> Result<(), String> {
    let hwnd = main_window();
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

/// Debug tests on a hidden desktop, which has no notification area: the
/// window handling without the icon.
#[cfg(debug_assertions)]
pub fn configure_for_test() {
    let hwnd = main_window();
    if !hwnd.is_null() && unsafe { SetWindowSubclass(hwnd, Some(subclass), ID, 0) } != 0 {
        READY.store(true, Ordering::Relaxed);
        CLOSE.store(true, Ordering::Relaxed);
        MINIMIZE.store(true, Ordering::Relaxed);
    }
}

/// The app's icon (resource 1 of the exe) in the title bar and taskbar.
pub fn set_window_icon() {
    let hwnd = main_window();
    if hwnd.is_null() {
        return;
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
        SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON,
    };
    static SET: AtomicBool = AtomicBool::new(false);
    if SET.swap(true, Ordering::Relaxed) {
        return;
    }
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let size = GetSystemMetrics(metric);
            let icon = LoadImageW(module, 1 as _, IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
            if !icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, kind as WPARAM, icon as LPARAM);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_tray_icon_becomes_a_picture() {
        for icon in &crate::tray_icons::TRAY_ICONS {
            for on_light in [false, true] {
                let handle = super::create_icon(std::ptr::null_mut(), icon.id, on_light);
                assert_ne!(handle, 0, "{}", icon.id);
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(handle as _);
                }
            }
        }
    }
}