//! The Windows service ("--service"): runs the power automations for
//! Windows events even while the app is closed, and is asked before programs
//! close when Windows shuts down or restarts (pre-shutdown), including forced
//! shutdowns that never ask the app. Idle and activity stay in the app,
//! which alone sees the desktop.
//!
//! The app publishes the automation settings and pairings for it in
//! `%ProgramData%\LTF\LTF Samsung Companion`, a folder only SYSTEM and
//! administrators can read; the service writes what it did to a log there,
//! which the app shows under Diagnostics.

use crate::automation::{self, Ending};
use crate::session::SystemEvent;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_NOT_ACTIVE, GetLastError, NO_ERROR,
};
use windows_sys::Win32::System::RemoteDesktop::WTSSESSION_NOTIFICATION;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, WTS_SESSION_LOCK,
    WTS_SESSION_LOGOFF, WTS_SESSION_LOGON, WTS_SESSION_UNLOCK,
};

pub const NAME: &str = "LTFSamsungCompanion";
const DISPLAY_NAME: &str = "LTF Samsung Companion";
const DESCRIPTION: &str = "Turns the TVs set up in LTF Samsung Companion on and off when \
     Windows starts, shuts down, restarts, sleeps or hibernates, the session locks or a user \
     signs in or out.";
/// How long Windows waits for the service before shutting down.
const PRESHUTDOWN_MS: u32 = 15_000;

const SC_MANAGER_CONNECT: u32 = 0x0001;
const SERVICE_QUERY_CONFIG: u32 = 0x0001;
const SERVICE_QUERY_STATUS: u32 = 0x0004;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error(action: &str) -> String {
    let code = unsafe { GetLastError() };
    match code {
        5 => format!("{action}: access denied"),
        _ => format!("{action} (error {code})"),
    }
}

// ------------------------------------------------------------ Its files

/// `%ProgramData%\LTF\LTF Samsung Companion`.
pub fn folder() -> PathBuf {
    std::env::var_os("ProgramData")
        .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from)
        .join("LTF")
        .join("LTF Samsung Companion")
}

pub fn log_path() -> PathBuf {
    folder().join("service.log")
}

pub fn config_path() -> PathBuf {
    folder().join("service.dat")
}

/// Creates the folder readable only by SYSTEM and administrators: it holds
/// the pairing tokens.
pub fn prepare_folder() -> Result<(), String> {
    let folder = folder();
    let fresh = !folder.exists();
    std::fs::create_dir_all(&folder).map_err(|_| "Cannot create the service folder".to_string())?;
    if fresh || !folder.join(".secured").exists() {
        use std::os::windows::process::CommandExt;
        let status = std::process::Command::new("icacls")
            .arg(&folder)
            .args([
                "/inheritance:r",
                "/grant:r",
                "*S-1-5-18:(OI)(CI)F",
                "/grant:r",
                "*S-1-5-32-544:(OI)(CI)F",
            ])
            .creation_flags(0x0800_0000) // no console window
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        if !status.success() {
            return Err("Cannot protect the service folder".into());
        }
        let _ = std::fs::write(folder.join(".secured"), b"");
    }
    Ok(())
}

/// Local date and time, for the log.
fn timestamp() -> String {
    let mut time: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond
    )
}

/// Appends one line to the service log, keeping it small.
pub fn log(text: &str) {
    use std::io::Write;
    let path = log_path();
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 256 * 1024)
        && let Ok(old) = std::fs::read_to_string(&path)
    {
        let keep = old.len() / 2;
        let start = old[keep..].find('\n').map_or(old.len(), |at| keep + at + 1);
        let _ = std::fs::write(&path, &old[start..]);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{} — Service: {text}", timestamp());
    }
}

// ------------------------------------------------- Control from the app

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    NotInstalled,
    Stopped,
    Starting,
    Stopping,
    Running,
    Unknown,
}

static RUNNING: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// Whether the service was running at the last `state()` call. The app
/// leaves the events it handles to it.
pub fn running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}

fn manager(access: u32) -> Result<Handle, String> {
    let handle = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), access) };
    if handle.is_null() {
        Err(last_error("Cannot open the Windows service list"))
    } else {
        Ok(Handle(handle))
    }
}

/// The service, or `None` when it is not installed.
fn open(manager: &Handle, access: u32) -> Result<Option<Handle>, String> {
    let name = wide(NAME);
    let handle = unsafe { OpenServiceW(manager.0, name.as_ptr(), access) };
    if !handle.is_null() {
        return Ok(Some(Handle(handle)));
    }
    if unsafe { GetLastError() } == ERROR_SERVICE_DOES_NOT_EXIST {
        Ok(None)
    } else {
        Err(last_error("Cannot open the service"))
    }
}

fn status(service: &Handle) -> Option<u32> {
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    (unsafe { QueryServiceStatus(service.0, &mut status) } != 0).then_some(status.dwCurrentState)
}

/// The service's state; also updates `running()` and `installed()`.
pub fn state() -> State {
    let state = (|| {
        let manager = manager(SC_MANAGER_CONNECT).ok()?;
        let Some(service) = open(&manager, SERVICE_QUERY_STATUS).ok()? else {
            return Some(State::NotInstalled);
        };
        Some(match status(&service)? {
            SERVICE_STOPPED => State::Stopped,
            SERVICE_START_PENDING => State::Starting,
            SERVICE_STOP_PENDING => State::Stopping,
            SERVICE_RUNNING => State::Running,
            _ => State::Unknown,
        })
    })()
    .unwrap_or(State::Unknown);
    RUNNING.store(state == State::Running, Ordering::Relaxed);
    INSTALLED.store(!matches!(state, State::NotInstalled | State::Unknown), Ordering::Relaxed);
    state
}

fn wait_for(service: &Handle, wanted: u32, seconds: u64) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(seconds) {
        if status(service) == Some(wanted) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

fn start(service: &Handle) -> Result<(), String> {
    if unsafe { StartServiceW(service.0, 0, std::ptr::null()) } == 0
        && unsafe { GetLastError() } != ERROR_SERVICE_ALREADY_RUNNING
    {
        return Err(last_error("Cannot start the service"));
    }
    if wait_for(service, SERVICE_RUNNING, 15) {
        Ok(())
    } else {
        Err("The service did not start".into())
    }
}

fn stop(service: &Handle) -> Result<(), String> {
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } == 0
        && unsafe { GetLastError() } != ERROR_SERVICE_NOT_ACTIVE
    {
        return Err(last_error("Cannot stop the service"));
    }
    if wait_for(service, SERVICE_STOPPED, 20) {
        Ok(())
    } else {
        Err("The service did not stop".into())
    }
}

fn command_line() -> Result<String, String> {
    #[cfg(test)]
    let exe = std::env::current_exe()
        .map_err(|error| error.to_string())?
        .parent()
        .and_then(std::path::Path::parent)
        .map(|folder| folder.join("LTF-Samsung-Companion.exe"))
        .ok_or("No app next to the tests")?;
    #[cfg(not(test))]
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(format!("\"{}\" --service", exe.display()))
}

/// The command line the service is installed with.
fn installed_command(service: &Handle) -> Option<String> {
    let mut needed = 0u32;
    unsafe {
        QueryServiceConfigW(service.0, std::ptr::null_mut(), 0, &mut needed);
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8).max(1)];
        let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        if QueryServiceConfigW(service.0, config, (buffer.len() * 8) as u32, &mut needed) == 0 {
            return None;
        }
        let text = (*config).lpBinaryPathName;
        if text.is_null() {
            return None;
        }
        let length = (0..).take_while(|&index| *text.add(index) != 0).count();
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(text, length)))
    }
}

/// Sets what Windows needs to know: command, start at boot, description,
/// time to finish at shutdown, restart after a failure.
fn configure(manager: &Handle) -> Result<Handle, String> {
    let command = wide(&command_line()?);
    let display = wide(DISPLAY_NAME);
    let service = match open(manager, SERVICE_ALL_ACCESS)? {
        Some(service) => {
            let done = unsafe {
                ChangeServiceConfigW(
                    service.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    command.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    display.as_ptr(),
                )
            };
            if done == 0 {
                return Err(last_error("Cannot update the service"));
            }
            service
        }
        None => {
            let name = wide(NAME);
            let handle = unsafe {
                CreateServiceW(
                    manager.0,
                    name.as_ptr(),
                    display.as_ptr(),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    command.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(), // LocalSystem
                    std::ptr::null(),
                )
            };
            if handle.is_null() {
                return Err(last_error("Cannot install the service"));
            }
            Handle(handle)
        }
    };
    let mut description = wide(DESCRIPTION);
    let mut actions = [
        SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5_000 },
        SC_ACTION { Type: SC_ACTION_RESTART, Delay: 30_000 },
    ];
    unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_DESCRIPTION,
            (&SERVICE_DESCRIPTIONW { lpDescription: description.as_mut_ptr() } as *const SERVICE_DESCRIPTIONW).cast(),
        );
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_PRESHUTDOWN_INFO,
            (&SERVICE_PRESHUTDOWN_INFO { dwPreshutdownTimeout: PRESHUTDOWN_MS } as *const SERVICE_PRESHUTDOWN_INFO).cast(),
        );
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            (&SERVICE_FAILURE_ACTIONSW {
                dwResetPeriod: 86_400,
                lpRebootMsg: std::ptr::null_mut(),
                lpCommand: std::ptr::null_mut(),
                cActions: actions.len() as u32,
                lpsaActions: actions.as_mut_ptr(),
            } as *const SERVICE_FAILURE_ACTIONSW)
                .cast(),
        );
    }
    Ok(service)
}

/// Installs (or updates) and starts the service.
pub fn install() -> Result<(), String> {
    prepare_folder()?;
    automation::publish()?;
    let manager = manager(SC_MANAGER_ALL_ACCESS)?;
    let service = configure(&manager)?;
    let result = start(&service);
    state();
    result
}

/// Stops and removes the service and its copy of the pairings.
pub fn uninstall() -> Result<(), String> {
    let manager = manager(SC_MANAGER_ALL_ACCESS)?;
    if let Some(service) = open(&manager, SERVICE_ALL_ACCESS)? {
        stop(&service)?;
        if unsafe { DeleteService(service.0) } == 0 {
            return Err(last_error("Cannot remove the service"));
        }
    }
    let _ = std::fs::remove_file(config_path());
    state();
    Ok(())
}

/// At app start: points an installed service at this copy of the app and
/// restarts it after an update, so it runs the same version; starts it if
/// it stopped. Returns what it did, if anything.
pub fn sync(after_update: bool) -> Option<Result<String, String>> {
    if state() == State::NotInstalled {
        return None;
    }
    let result = (|| {
        let manager = manager(SC_MANAGER_ALL_ACCESS)?;
        let Some(service) = open(&manager, SERVICE_ALL_ACCESS | SERVICE_QUERY_CONFIG)? else {
            return Ok(None);
        };
        let moved = installed_command(&service).is_none_or(|command| command != command_line().unwrap_or_default());
        if moved || after_update {
            stop(&service)?;
            drop(configure(&manager)?);
            start(&service)?;
            return Ok(Some(if moved {
                "Service now runs this copy of the app".to_string()
            } else {
                "Service restarted on the new version".to_string()
            }));
        }
        if status(&service) == Some(SERVICE_STOPPED) {
            start(&service)?;
            return Ok(Some("Service started".to_string()));
        }
        Ok(None)
    })();
    state();
    result.transpose()
}

// ------------------------------------------------------ As the service

static STATUS_HANDLE: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
static STOP: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
static SUSPENDED: AtomicBool = AtomicBool::new(false);
/// The session end (shutdown or restart) was handled already.
static ENDED: AtomicBool = AtomicBool::new(false);

const ACCEPTED: u32 = SERVICE_ACCEPT_STOP
    | SERVICE_ACCEPT_PRESHUTDOWN
    | SERVICE_ACCEPT_POWEREVENT
    | SERVICE_ACCEPT_SESSIONCHANGE;

fn report(state: u32, accepted: u32, wait_hint: u32) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: accepted,
        dwWin32ExitCode: NO_ERROR,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: wait_hint,
    };
    unsafe {
        SetServiceStatus(STATUS_HANDLE.load(Ordering::Relaxed), &status);
    }
}

fn request_stop() {
    if let Ok(mut stop) = STOP.0.lock() {
        *stop = true;
        STOP.1.notify_all();
    }
}

/// Runs as the service; returns when Windows stops it. False when this
/// process was not started by Windows as a service.
pub fn run() -> bool {
    std::panic::set_hook(Box::new(|info| log(&format!("Error: {info}"))));
    let mut name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: std::ptr::null_mut(), lpServiceProc: None },
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) != 0 }
}

unsafe extern "system" fn service_main(_: u32, _: *mut windows_sys::core::PWSTR) {
    let name = wide(NAME);
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(handler), std::ptr::null()) };
    if handle.is_null() {
        return;
    }
    STATUS_HANDLE.store(handle, Ordering::Relaxed);
    report(SERVICE_RUNNING, ACCEPTED, 0);
    log(&format!("started (version {})", env!("CARGO_PKG_VERSION")));
    std::thread::spawn(boot_events);
    let helper = std::thread::spawn(keep_overlay_helper);
    let mut stop = STOP.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    while !*stop {
        stop = STOP.1.wait(stop).unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    drop(stop);
    let _ = helper.join();
    log("stopped");
    report(SERVICE_STOPPED, 0, 0);
}

/// "Windows starts" or "Windows starts after a restart", once per boot,
/// when the service starts right after booting.
fn boot_events() {
    let new_boot = automation::remember_boot(&folder().join("last_boot.txt"));
    if !new_boot || automation::uptime() > Duration::from_secs(15 * 60) {
        return;
    }
    let event = if automation::booted_after_restart() {
        SystemEvent::RestartedUp
    } else {
        SystemEvent::StartedUp
    };
    act(event);
}

/// Runs the automation for one event with the latest published settings,
/// and logs it.
fn act(event: SystemEvent) {
    let plan = automation::plan(event);
    if let Err(error) = automation::load_published() {
        log(&error);
        return;
    }
    if let Some(fired) = automation::run(&[plan.key], plan.on, plan.reason, plan.budget) {
        log(&format!("Automation: {}", fired.reason));
        for report in fired.reports {
            let text = match report.outcome {
                Ok(text) | Err(text) => text,
            };
            log(&format!("{}: {} — {text}", automation::device_name(&report.device_id), report.label));
        }
    }
}

/// `act` now when Windows waits for it, otherwise on its own thread.
fn dispatch(event: SystemEvent) {
    if automation::plan(event).wait {
        act(event);
    } else {
        std::thread::spawn(move || act(event));
    }
}

unsafe extern "system" fn handler(
    control: u32,
    event_type: u32,
    data: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP => {
            report(SERVICE_STOP_PENDING, 0, 5_000);
            request_stop();
        }
        SERVICE_CONTROL_PRESHUTDOWN => {
            report(SERVICE_STOP_PENDING, 0, PRESHUTDOWN_MS);
            if !ENDED.swap(true, Ordering::SeqCst) {
                dispatch(SystemEvent::SessionEnding(automation::shutdown_kind(Duration::from_millis(800))));
            }
            request_stop();
        }
        SERVICE_CONTROL_POWEREVENT => match event_type {
            PBT_APMSUSPEND if !SUSPENDED.swap(true, Ordering::SeqCst) => {
                dispatch(if automation::hibernating_now() {
                    SystemEvent::Hibernate
                } else {
                    SystemEvent::Sleep
                });
            }
            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND if SUSPENDED.swap(false, Ordering::SeqCst) => {
                dispatch(if automation::woke_from_hibernation() {
                    SystemEvent::WakeFromHibernation
                } else {
                    SystemEvent::WakeFromSleep
                });
            }
            _ => {}
        },
        SERVICE_CONTROL_SESSIONCHANGE => {
            let session = if data.is_null() {
                0
            } else {
                unsafe { (*data.cast::<WTSSESSION_NOTIFICATION>()).dwSessionId }
            };
            if session != 0 {
                match event_type {
                    WTS_SESSION_LOCK => dispatch(SystemEvent::SessionLock),
                    WTS_SESSION_UNLOCK => dispatch(SystemEvent::SessionUnlock),
                    WTS_SESSION_LOGON => dispatch(SystemEvent::SignIn),
                    // Signing out is also the first step of a shutdown or
                    // restart: then that is what runs, once.
                    WTS_SESSION_LOGOFF => match automation::ending_in_progress() {
                        Some(ending) => {
                            if !ENDED.swap(true, Ordering::SeqCst) {
                                dispatch(SystemEvent::SessionEnding(ending));
                            }
                        }
                        None => dispatch(SystemEvent::SessionEnding(Ending::SignOut)),
                    },
                    _ => {}
                }
            }
        }
        SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED,
    }
    NO_ERROR
}
// --------------------------------------- Protection on the secure desktop

/// The lock and sign-in screens are on Windows' secure desktop, where the
/// app's overlay cannot draw. While protection is on, the service keeps a
/// helper (this exe, "--secure-overlay") running there, in the console
/// session under the SYSTEM account, as screen readers do.
fn keep_overlay_helper() {
    struct Helper {
        process: windows_sys::Win32::Foundation::HANDLE,
        session: u32,
    }
    let stop = |helper: &mut Option<Helper>| {
        if let Some(helper) = helper.take() {
            unsafe {
                windows_sys::Win32::System::Threading::TerminateProcess(helper.process, 0);
                windows_sys::Win32::Foundation::CloseHandle(helper.process);
            }
        }
    };
    let mut helper: Option<Helper> = None;
    let mut last_error = String::new();
    loop {
        let wanted = automation::published_protection().is_some();
        let session = unsafe { windows_sys::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId() };
        let exited = helper.as_ref().is_some_and(|helper| unsafe {
            windows_sys::Win32::System::Threading::WaitForSingleObject(helper.process, 0) == 0
        });
        if exited || !wanted || helper.as_ref().is_some_and(|helper| helper.session != session) {
            stop(&mut helper);
        }
        if helper.is_none() && wanted && session != u32::MAX {
            match launch_on_secure_desktop(session) {
                Ok(process) => {
                    helper = Some(Helper { process, session });
                    last_error.clear();
                }
                Err(error) => {
                    if error != last_error {
                        log(&format!("cannot start the lock screen protection: {error}"));
                    }
                    last_error = error;
                }
            }
        }
        let stopped = STOP.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (stopped, _) = STOP
            .1
            .wait_timeout(stopped, Duration::from_secs(2))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *stopped {
            drop(stopped);
            stop(&mut helper);
            return;
        }
    }
}

/// Starts "--secure-overlay" in `session`, on its secure desktop, with this
/// service's SYSTEM token.
fn launch_on_secure_desktop(session: u32) -> Result<windows_sys::Win32::Foundation::HANDLE, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        DuplicateTokenEx, SecurityImpersonation, SetTokenInformation, TokenPrimary, TokenSessionId,
        TOKEN_ALL_ACCESS,
    };
    use windows_sys::Win32::System::Threading::{
        CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken, CREATE_NO_WINDOW,
        PROCESS_INFORMATION, STARTUPINFOW,
    };
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut command = wide(&format!("\"{}\" --secure-overlay", exe.display()));
    let mut desktop = wide("winsta0\\Winlogon");
    unsafe {
        let mut own: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own) == 0 {
            return Err(last_error("cannot read the service's token"));
        }
        let mut token: HANDLE = std::ptr::null_mut();
        let duplicated = DuplicateTokenEx(
            own,
            TOKEN_ALL_ACCESS,
            std::ptr::null(),
            SecurityImpersonation,
            TokenPrimary,
            &mut token,
        );
        CloseHandle(own);
        if duplicated == 0 {
            return Err(last_error("cannot copy the service's token"));
        }
        let result = (|| {
            if SetTokenInformation(
                token,
                TokenSessionId,
                (&session as *const u32).cast(),
                size_of::<u32>() as u32,
            ) == 0
            {
                return Err(last_error("cannot move the token to the session"));
            }
            let mut startup: STARTUPINFOW = std::mem::zeroed();
            startup.cb = size_of::<STARTUPINFOW>() as u32;
            startup.lpDesktop = desktop.as_mut_ptr();
            let mut process: PROCESS_INFORMATION = std::mem::zeroed();
            if CreateProcessAsUserW(
                token,
                std::ptr::null(),
                command.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                CREATE_NO_WINDOW,
                std::ptr::null(),
                std::ptr::null(),
                &startup,
                &mut process,
            ) == 0
            {
                return Err(last_error("cannot start the helper"));
            }
            CloseHandle(process.hThread);
            Ok(process.hProcess)
        })();
        CloseHandle(token);
        result
    }
}

/// The helper on the secure desktop: the same black overlay as the app,
/// after the same idle time, on the chosen screens. Input removes it.
pub fn run_secure_overlay() {
    std::panic::set_hook(Box::new(|info| log(&format!("lock screen protection error: {info}"))));
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let overlay = match crate::overlay::Overlay::start() {
        Ok(overlay) => overlay,
        Err(error) => {
            log(&format!("lock screen protection cannot start: {error}"));
            return;
        }
    };
    let picture = crate::picture_off::PictureOff::new();
    let mut protection = automation::published_protection();
    let mut covering = false;
    let mut tick = 0u64;
    loop {
        tick += 1;
        if tick.is_multiple_of(5) {
            protection = automation::published_protection();
        }
        for event in picture.take_events() {
            log(&format!("lock screen: {event}"));
        }
        if overlay.take_dismissed() | picture.take_dismissed() {
            overlay.hide();
            picture.release();
        }
        // The helper's desktop is drawn only while the lock or sign-in
        // screen shows; the TV picture is left to the app otherwise.
        let shown = crate::picture_off::input_desktop()
            .is_some_and(|name| name.eq_ignore_ascii_case("Winlogon"));
        let cover = protection.as_ref().filter(|protection| {
            shown && crate::idle::last_input_idle() >= Duration::from_secs(u64::from(protection.idle_seconds))
        });
        match cover {
            Some(protection) => {
                let (tvs, others): (Vec<crate::idle::Screen>, Vec<crate::idle::Screen>) = crate::idle::screens()
                    .into_iter()
                    .filter(|screen| protection.screens.is_empty() || protection.screens.contains(&screen.id))
                    .partition(|screen| {
                        !protection.picture_off.is_empty() && crate::picture_off::is_samsung_screen(&screen.id)
                    });
                if !tvs.is_empty() {
                    picture.engage(protection.picture_off.clone());
                }
                let mut areas: Vec<[i32; 4]> = others.iter().map(|screen| screen.area).collect();
                if picture.failed() {
                    areas.extend(tvs.iter().map(|screen| screen.area));
                }
                if areas.is_empty() {
                    overlay.hide();
                } else {
                    overlay.cover(areas);
                }
                if !covering {
                    covering = true;
                    log("lock screen covered: PC idle");
                }
            }
            None => {
                overlay.hide();
                picture.release();
                covering = false;
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Installs the service from the test build, checks that it runs and
    /// logs, then removes it. Needs administrator rights; run with
    /// `--ignored`.
    #[test]
    #[ignore]
    fn installs_runs_and_removes_the_service() {
        install().expect("install");
        assert_eq!(state(), State::Running);
        std::thread::sleep(Duration::from_secs(2));
        let log = std::fs::read_to_string(log_path()).unwrap_or_default();
        println!("log tail:\n{}", log.lines().rev().take(3).collect::<Vec<_>>().join("\n"));
        uninstall().expect("uninstall");
        assert_eq!(state(), State::NotInstalled);
        let log = std::fs::read_to_string(log_path()).unwrap_or_default();
        assert!(log.lines().last().unwrap_or_default().ends_with("Service: stopped"));
        println!("config removed: {}", !config_path().exists());
    }
}
