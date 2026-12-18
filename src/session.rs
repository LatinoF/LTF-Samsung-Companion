//! Windows session/power lifecycle listener, for the Automation page's
//! turn-on/turn-off rules. A hidden, ordinary top-level window on its own
//! thread receives `WM_WTSSESSION_CHANGE` and `WM_POWERBROADCAST`; a
//! message-only (`HWND_MESSAGE`) window would not, since these are
//! broadcast only to top-level windows.
//!
//! The callback runs on the listener thread and Windows waits for it:
//! for sleep, hibernation, sign-out, restart and shutdown that is what lets
//! the TV be switched off before the PC goes down.

use crate::automation::{self, Ending};
use std::cell::Cell;
use std::sync::mpsc;
use std::time::Duration;
use std::sync::Once;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::System::Threading::SetProcessShutdownParameters;
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetWindowLongPtrW, PeekMessageW,
    PostMessageW, PostQuitMessage, RegisterClassW, SetWindowLongPtrW, TranslateMessage, CREATESTRUCTW,
    GWLP_USERDATA, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PM_NOREMOVE,
    ENDSESSION_LOGOFF, WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_NCCREATE, WM_NCDESTROY, WM_POWERBROADCAST, WM_QUERYENDSESSION,
    WM_WTSSESSION_CHANGE, WNDCLASSW, WS_OVERLAPPED, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

const CLASS_NAME: &str = "LTFSamsungCompanionSessionListener\0";

/// A Windows lifecycle event relevant to the Automation page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemEvent {
    /// The service started right after Windows booted.
    StartedUp,
    /// The same, after a restart.
    RestartedUp,
    /// A user signed in (seen by the service).
    SignIn,
    SessionLock,
    SessionUnlock,
    Sleep,
    Hibernate,
    WakeFromSleep,
    WakeFromHibernation,
    /// `WM_QUERYENDSESSION`: the user is signing out, or Windows is
    /// restarting or shutting down.
    SessionEnding(Ending),
}

struct ListenerState {
    callback: Box<dyn Fn(SystemEvent) + Send>,
    /// Set between going to sleep and waking, so each is handled once.
    suspended: Cell<bool>,
    /// Set once the session end was handled; cleared if it is cancelled.
    ending: Cell<bool>,
}

/// Owns the listener window and its thread. Dropping it unregisters and
/// tears both down.
pub struct SessionListener {
    hwnd: HWND,
    join: Option<JoinHandle<()>>,
}

unsafe impl Send for SessionListener {}

impl SessionListener {
    pub fn start(on_event: impl Fn(SystemEvent) + Send + 'static) -> Result<Self, String> {
        let (ready_tx, ready_rx) = mpsc::channel::<isize>();
        let callback: Box<dyn Fn(SystemEvent) + Send> = Box::new(on_event);
        let join = std::thread::Builder::new()
            .name("session-listener".into())
            .spawn(move || run(ready_tx, callback))
            .map_err(|error| error.to_string())?;
        let hwnd = ready_rx
            .recv()
            .map_err(|_| "Session listener did not start".to_string())? as HWND;
        if hwnd.is_null() {
            let _ = join.join();
            return Err("Session listener window could not be created".into());
        }
        Ok(Self {
            hwnd,
            join: Some(join),
        })
    }
}

impl Drop for SessionListener {
    fn drop(&mut self) {
        unsafe {
            PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn run(ready: mpsc::Sender<isize>, callback: Box<dyn Fn(SystemEvent) + Send>) {
    register_class();
    let class_name: Vec<u16> = CLASS_NAME.encode_utf16().collect();
    let state = Box::into_raw(Box::new(ListenerState {
        callback,
        suspended: Cell::new(false),
        ending: Cell::new(false),
    }));
    // Among the first applications Windows asks when the session ends, so
    // the TV is handled before other programs start closing.
    unsafe {
        SetProcessShutdownParameters(0x3FF, 0);
    }
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            GetModuleHandleW(std::ptr::null()),
            state.cast(),
        )
    };
    if hwnd.is_null() {
        unsafe {
            drop(Box::from_raw(state));
        }
        let _ = ready.send(0);
        return;
    }
    unsafe {
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let mut msg: MSG = std::mem::zeroed();
        // Forces the thread's message queue to exist before `hwnd` is used
        // from another thread via `PostMessageW`.
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
    }
    if ready.send(hwnd as isize).is_err() {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
        }
        return;
    }
    loop {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        let result = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let class_name: Vec<u16> = CLASS_NAME.encode_utf16().collect();
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(std::ptr::null()),
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&class);
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCREATE => {
                let create_struct = &*(lparam as *const CREATESTRUCTW);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, create_struct.lpCreateParams as isize);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_WTSSESSION_CHANGE => {
                if let Some(state) = state_from(hwnd) {
                    match wparam as u32 {
                        WTS_SESSION_LOCK => (state.callback)(SystemEvent::SessionLock),
                        WTS_SESSION_UNLOCK => (state.callback)(SystemEvent::SessionUnlock),
                        _ => {}
                    }
                }
                0
            }
            WM_POWERBROADCAST => {
                if let Some(state) = state_from(hwnd) {
                    match wparam as u32 {
                        PBT_APMSUSPEND if !state.suspended.replace(true) => {
                            (state.callback)(if automation::hibernating_now() {
                                SystemEvent::Hibernate
                            } else {
                                SystemEvent::Sleep
                            });
                        }
                        // Both arrive after a wake; the first one counts.
                        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND
                            if state.suspended.replace(false) =>
                        {
                            (state.callback)(if automation::woke_from_hibernation() {
                                SystemEvent::WakeFromHibernation
                            } else {
                                SystemEvent::WakeFromSleep
                            });
                        }
                        _ => {}
                    }
                }
                1 // BROADCAST_QUERY_DENY would be 0; always allow
            }
            WM_QUERYENDSESSION => {
                if let Some(state) = state_from(hwnd)
                    && !state.ending.replace(true)
                {
                    let ending = if (lparam as u32) & ENDSESSION_LOGOFF != 0 {
                        Ending::SignOut
                    } else {
                        automation::shutdown_kind(Duration::from_millis(800))
                    };
                    let reason: Vec<u16> = "Turning off the TV\0".encode_utf16().collect();
                    ShutdownBlockReasonCreate(hwnd, reason.as_ptr());
                    (state.callback)(SystemEvent::SessionEnding(ending));
                    ShutdownBlockReasonDestroy(hwnd);
                }
                1
            }
            WM_ENDSESSION => {
                // Cancelled by another program: the next attempt counts again.
                if wparam == 0
                    && let Some(state) = state_from(hwnd)
                {
                    state.ending.set(false);
                }
                0
            }
            WM_DESTROY => {
                WTSUnRegisterSessionNotification(hwnd);
                PostQuitMessage(0);
                0
            }
            WM_NCDESTROY => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ListenerState;
                if !ptr.is_null() {
                    drop(Box::from_raw(ptr));
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe fn state_from<'a>(hwnd: HWND) -> Option<&'a ListenerState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ListenerState;
        ptr.as_ref()
    }
}
