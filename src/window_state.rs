//! The window opens where it was closed, at the same size and maximized or
//! not, and closing it fades it out as Windows does for other windows.

use serde::{Deserialize, Serialize};

/// Normal rectangle of the window in screen pixels, and whether it was
/// maximized.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub maximized: bool,
}

fn path() -> Result<std::path::PathBuf, String> {
    let settings = crate::settings::config_path()?;
    Ok(settings
        .parent()
        .ok_or("Cannot locate application settings")?
        .join("window.json"))
}

/// Where the window was last time.
pub fn load() -> Option<Placement> {
    serde_json::from_slice(&std::fs::read(path().ok()?).ok()?).ok()
}

fn save(placement: Placement) {
    if load() == Some(placement) {
        return;
    }
    if let (Ok(path), Ok(data)) = (path(), serde_json::to_vec(&placement)) {
        let _ = atomicwrites::AtomicFile::new(path, atomicwrites::AllowOverwrite)
            .write(|file| std::io::Write::write_all(file, &data));
    }
}

#[cfg(windows)]
mod native {
    use super::{Placement, save};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                GetWindowPlacement, IsIconic, IsWindowVisible, KillTimer, PostMessageW, SW_HIDE,
                SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SetTimer, ShowWindow, WINDOWPLACEMENT,
                WM_CLOSE, WM_EXITSIZEMOVE, WM_NCDESTROY, WM_SIZE, WM_TIMER, WPF_RESTORETOMAXIMIZED,
            },
        },
    };

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(window: HWND, attribute: u32, value: *const i32, size: u32)
        -> i32;
    }

    const ID: usize = 0x4c5447;
    const FADE_TIMER: usize = 0x4c54;
    /// Time for the fade of Windows before the window really closes.
    const FADE_MS: u32 = 250;
    const TRANSITIONS_FORCE_DISABLED: u32 = 3;
    static WATCHING: AtomicBool = AtomicBool::new(false);
    /// The fade has played; the next close goes through.
    static CLOSING: AtomicBool = AtomicBool::new(false);

    fn placement(hwnd: HWND) -> Option<Placement> {
        let mut current: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        current.length = size_of::<WINDOWPLACEMENT>() as u32;
        if unsafe { GetWindowPlacement(hwnd, &mut current) } == 0 {
            return None;
        }
        let show = current.showCmd as i32;
        let maximized = show == SW_SHOWMAXIMIZED
            || (show == SW_SHOWMINIMIZED && current.flags & WPF_RESTORETOMAXIMIZED != 0);
        let rect = current.rcNormalPosition;
        Some(Placement {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
            maximized,
        })
    }

    /// Save where the window is, while it is on screen.
    fn remember(hwnd: HWND) {
        let shown = unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 };
        if shown && let Some(current) = placement(hwnd) {
            save(current);
        }
    }

    unsafe extern "system" fn subclass(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        match msg {
            WM_EXITSIZEMOVE | WM_SIZE => remember(hwnd),
            WM_CLOSE if !CLOSING.load(Ordering::Relaxed) => {
                remember(hwnd);
                let shown = unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 };
                if shown && !crate::tray::closes_to_tray() {
                    // Hiding plays the fade of Windows, which closing at once
                    // would cut short.
                    let enabled = 0i32;
                    unsafe {
                        DwmSetWindowAttribute(hwnd, TRANSITIONS_FORCE_DISABLED, &enabled, 4);
                        ShowWindow(hwnd, SW_HIDE);
                        SetTimer(hwnd, FADE_TIMER, FADE_MS, None);
                    }
                    return 0;
                }
            }
            WM_TIMER if wparam == FADE_TIMER => {
                unsafe {
                    KillTimer(hwnd, FADE_TIMER);
                }
                CLOSING.store(true, Ordering::Relaxed);
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                return 0;
            }
            WM_NCDESTROY => unsafe {
                RemoveWindowSubclass(hwnd, Some(subclass), ID);
            },
            _ => {}
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    /// Follow the main window from now on.
    pub fn watch() {
        if WATCHING.load(Ordering::Relaxed) {
            return;
        }
        let hwnd = crate::tray::main_window();
        if !hwnd.is_null() && unsafe { SetWindowSubclass(hwnd, Some(subclass), ID, 0) } != 0 {
            WATCHING.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(windows)]
pub use native::watch;
