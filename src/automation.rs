//! Turns the TVs on or off when Windows events happen (Automation page).
//!
//! The work runs outside the UI thread. Events that take the PC down
//! (sign-out, restart, shutdown, sleep, hibernation) are handled while
//! Windows still waits for this process, so the TV is switched off before
//! the network or the app goes away. Every action first reads the TV's
//! power state and leaves a TV that is already in the wanted state alone,
//! so a power toggle (`KEY_POWER`) can never switch it the wrong way.

use crate::credentials::Credentials;
use crate::session::SystemEvent;
use crate::settings::{AppSettings, Device};
use serde::{Deserialize, Serialize};
use crate::{ipcontrol, samsung, wol};
use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// What the automation needs, copied from the settings whenever they change.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Config {
    turn_on: BTreeSet<String>,
    turn_off: BTreeSet<String>,
    targets: Vec<Target>,
    /// For the lock and sign-in screens; `None` when protection is off.
    #[serde(default)]
    protection: Option<LockProtection>,
}

/// What the overlay on the lock and sign-in screens needs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LockProtection {
    pub idle_seconds: u32,
    /// `idle::Screen::id` of the screens to cover; empty means all.
    pub screens: Vec<String>,
    /// TVs whose picture turns off instead of being covered, for Samsung
    /// screens; empty for the overlay.
    #[serde(default)]
    pub picture_off: Vec<crate::picture_off::Target>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Target {
    device: Device,
    ip_token: Option<String>,
    key_token: Option<String>,
}

fn config() -> &'static Mutex<Config> {
    static CONFIG: OnceLock<Mutex<Config>> = OnceLock::new();
    CONFIG.get_or_init(Mutex::default)
}

/// Keeps the automation in step with the settings and the pairings.
pub fn configure(settings: &AppSettings, credentials: &Credentials) {
    let automation = &settings.automation;
    let protection = &settings.protection;
    let targets = settings
        .devices
        .iter()
        .map(|device| Target {
            device: device.clone(),
            ip_token: credentials.ip_tokens.get(&device.id).cloned(),
            key_token: credentials.tokens.get(&device.id).cloned(),
        })
        .collect();
    if let Ok(mut config) = config().lock() {
        *config = Config {
            turn_on: automation.turn_on.clone(),
            turn_off: automation.turn_off.clone(),
            targets,
            protection: protection.enabled.then(|| LockProtection {
                idle_seconds: protection.idle_seconds(),
                screens: protection.screens.clone(),
                picture_off: if protection.darken == crate::settings::DARKEN_PICTURE_OFF {
                    crate::ui::picture_off_targets(settings, credentials)
                } else {
                    Vec::new()
                },
            }),
        };
    }
    // A debug preview with its own data folder must not touch the service.
    let preview = cfg!(debug_assertions) && std::env::var_os("LTF_DATA_DIR").is_some();
    if crate::service::installed() && !preview {
        let _ = publish();
    }
}

/// Hands the current automation settings and pairings to the service,
/// encrypted for this PC, in its folder that only SYSTEM and administrators
/// can read. Written only when they changed.
pub fn publish() -> Result<(), String> {
    let config = config().lock().map_err(|_| "Automation settings are unavailable")?.clone();
    let data = serde_json::to_vec(&config).map_err(|error| error.to_string())?;
    let path = crate::service::config_path();
    if std::fs::read(&path)
        .ok()
        .and_then(|old| crate::credentials::protect_for_machine(&old, false).ok())
        .is_some_and(|old| old == data)
    {
        return Ok(());
    }
    crate::service::prepare_folder()?;
    let data = crate::credentials::protect_for_machine(&data, true)?;
    std::fs::write(&path, data).map_err(|_| "Cannot hand the settings to the service".to_string())
}

/// In the service: the lock screen protection the app published, if on.
pub fn published_protection() -> Option<LockProtection> {
    let data = std::fs::read(crate::service::config_path()).ok()?;
    let data = crate::credentials::protect_for_machine(&data, false).ok()?;
    serde_json::from_slice::<Config>(&data).ok()?.protection
}

/// In the service: loads what the app published.
pub fn load_published() -> Result<(), String> {
    let data = std::fs::read(crate::service::config_path())
        .map_err(|_| "No settings from the app yet: open the app once".to_string())?;
    let data = crate::credentials::protect_for_machine(&data, false)?;
    let loaded: Config =
        serde_json::from_slice(&data).map_err(|_| "The settings from the app are damaged".to_string())?;
    if let Ok(mut config) = config().lock() {
        *config = loaded;
    }
    Ok(())
}

/// A TV's name, for the log.
pub fn device_name(id: &str) -> String {
    config()
        .lock()
        .ok()
        .and_then(|config| {
            config
                .targets
                .iter()
                .find(|target| target.device.id == id)
                .map(|target| target.device.name.clone())
        })
        .unwrap_or_else(|| "TV".into())
}

/// What to do for a Windows event.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub key: &'static str,
    pub on: bool,
    pub reason: &'static str,
    pub budget: Duration,
    /// Windows waits for it: run it before returning.
    pub wait: bool,
}

pub fn plan(event: SystemEvent) -> Plan {
    let (key, on, reason, seconds, wait) = match event {
        SystemEvent::StartedUp => ("startup", true, "Windows started", 180, false),
        SystemEvent::RestartedUp => ("restarted", true, "Windows started after a restart", 180, false),
        SystemEvent::SignIn => ("login", true, "the user signed in", 60, false),
        SystemEvent::SessionLock => ("lock", false, "the session locked", 10, false),
        SystemEvent::SessionUnlock => ("unlock", true, "the session unlocked", 45, false),
        // Windows gives about two seconds before it suspends.
        SystemEvent::Sleep => ("sleep", false, "the PC is going to sleep", 3, true),
        SystemEvent::Hibernate => ("hibernate", false, "the PC is hibernating", 3, true),
        SystemEvent::WakeFromSleep => ("resume", true, "the PC woke from sleep", 60, false),
        SystemEvent::WakeFromHibernation => {
            ("hibernate_resume", true, "the PC woke from hibernation", 60, false)
        }
        SystemEvent::SessionEnding(Ending::SignOut) => {
            ("logoff", false, "the user is signing out", 8, true)
        }
        SystemEvent::SessionEnding(Ending::Restart) => ("reboot", false, "Windows is restarting", 8, true),
        SystemEvent::SessionEnding(Ending::Shutdown) => {
            ("shutdown", false, "Windows is shutting down", 8, true)
        }
    };
    Plan {
        key,
        on,
        reason,
        budget: Duration::from_secs(seconds),
        wait,
    }
}

/// The result on one TV.
#[derive(Clone, Debug)]
pub struct Report {
    pub device_id: String,
    pub label: &'static str,
    pub outcome: Result<String, String>,
    /// A remote-key token the TV handed out while sending `KEY_POWER`.
    pub key_token: Option<String>,
}

/// One automation that ran.
#[derive(Clone, Debug)]
pub struct Fired {
    pub reason: String,
    pub reports: Vec<Report>,
}

/// Runs the automation for an event when one of `keys` is enabled, on every
/// TV at once, within `budget`. `None` when nothing is enabled or there are
/// no TVs.
pub fn run(keys: &[&str], on: bool, reason: &str, budget: Duration) -> Option<Fired> {
    let config = config().lock().ok()?.clone();
    let enabled = if on { &config.turn_on } else { &config.turn_off };
    if config.targets.is_empty() || !keys.iter().any(|key| enabled.contains(*key)) {
        return None;
    }
    let deadline = Instant::now() + budget;
    // One automation at a time: two overlapping ones (a lock right before
    // sleep) could both send the KEY_POWER toggle and undo each other.
    static RUNNING: Mutex<()> = Mutex::new(());
    let _running = RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let label = if on { "Automation: turn on" } else { "Automation: turn off" };
    let reports = std::thread::scope(|scope| {
        let jobs: Vec<_> = config
            .targets
            .iter()
            .map(|target| {
                scope.spawn(move || {
                    let (outcome, key_token) = if on {
                        turn_on(target, deadline)
                    } else {
                        turn_off(target, deadline)
                    };
                    Report {
                        device_id: target.device.id.clone(),
                        label,
                        outcome,
                        key_token,
                    }
                })
            })
            .collect();
        jobs.into_iter().filter_map(|job| job.join().ok()).collect()
    });
    Some(Fired {
        reason: reason.to_string(),
        reports,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Power {
    On,
    Standby,
    /// It answers but does not say.
    Unknown,
    /// No answer at all: off, in deep standby, or the network is not up.
    Unreachable,
}

fn remaining(deadline: Instant, most: Duration) -> Duration {
    deadline
        .saturating_duration_since(Instant::now())
        .clamp(Duration::from_millis(400), most)
}

fn power_state(target: &Target, timeout: Duration) -> Power {
    let address = &target.device.address;
    if let Some(token) = &target.ip_token
        && let Ok(on) = ipcontrol::power_on_within(address, token, timeout)
    {
        return if on { Power::On } else { Power::Standby };
    }
    match samsung::fetch_info(address, timeout) {
        Ok(info) => match info.power_state() {
            Some("on") => Power::On,
            Some("standby") => Power::Standby,
            _ => Power::Unknown,
        },
        Err(_) => Power::Unreachable,
    }
}

fn send_power_key(target: &Target, timeout: Duration) -> Result<Option<String>, String> {
    samsung::send_key(
        &target.device.address,
        target.key_token.as_deref(),
        "KEY_POWER",
        crate::ui::APP_NAME,
        timeout,
    )
    .map(|result| result.new_token)
}

/// Switches a TV off unless it already is. `KEY_POWER` is a toggle, so it is
/// only sent when the TV reports that it is on.
fn turn_off(target: &Target, deadline: Instant) -> (Result<String, String>, Option<String>) {
    let address = &target.device.address;
    match power_state(target, remaining(deadline, Duration::from_secs(3))) {
        Power::Standby => (Ok("Already off".into()), None),
        Power::Unreachable => (Ok("Already off (not answering)".into()), None),
        Power::Unknown => (
            Err("The TV did not say whether it is on, so it was left alone".into()),
            None,
        ),
        Power::On => {
            if let Some(token) = &target.ip_token
                && ipcontrol::set_power_within(address, token, false, remaining(deadline, Duration::from_secs(5)))
                    .is_ok()
            {
                return (Ok("Turned off".into()), None);
            }
            match send_power_key(target, remaining(deadline, Duration::from_secs(5))) {
                Ok(token) => (Ok("Turned off with KEY_POWER".into()), token),
                Err(error) => (Err(error), None),
            }
        }
    }
}

/// Switches a TV on unless it already is, then waits until it says so.
/// Retries until `deadline`: right after a wake from sleep the network may
/// not be up yet, and after Wake-on-LAN the TV can come up in standby.
fn turn_on(target: &Target, deadline: Instant) -> (Result<String, String>, Option<String>) {
    let device = &target.device;
    let has_mac = !device.mac.trim().is_empty();
    let mut acted: Option<&str> = None;
    let mut key_token = None;
    let mut key_sent = false;
    let mut last_power_on: Option<Instant> = None;
    let mut last_error: Option<String> = None;
    loop {
        match power_state(target, remaining(deadline, Duration::from_secs(3))) {
            Power::On => {
                return (Ok(acted.unwrap_or("Already on").to_string()), key_token);
            }
            Power::Standby | Power::Unknown if target.ip_token.is_some() => {
                if last_power_on.is_none_or(|at| at.elapsed() >= Duration::from_secs(6)) {
                    last_power_on = Some(Instant::now());
                    let token = target.ip_token.as_deref().unwrap_or_default();
                    match ipcontrol::set_power_within(&device.address, token, true, remaining(deadline, Duration::from_secs(5))) {
                        Ok(()) => acted = acted.or(Some("Turned on")),
                        Err(error) => last_error = Some(error),
                    }
                }
            }
            // Reported in standby: the toggle can only turn it on. Sent once.
            Power::Standby if !key_sent => {
                key_sent = true;
                match send_power_key(target, remaining(deadline, Duration::from_secs(5))) {
                    Ok(token) => {
                        key_token = token;
                        acted = acted.or(Some("Turned on with KEY_POWER"));
                    }
                    Err(error) => last_error = Some(error),
                }
            }
            Power::Standby => {}
            Power::Unknown | Power::Unreachable => {
                if has_mac {
                    match wol::wake(&device.mac) {
                        Ok(()) => acted = acted.or(Some("Woke it with Wake-on-LAN")),
                        Err(error) => last_error = Some(error),
                    }
                } else {
                    last_error = Some(
                        "The TV is not reachable and has no MAC address for Wake-on-LAN".into(),
                    );
                }
            }
        }
        if Instant::now() + Duration::from_secs(2) >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    match acted {
        Some(text) => (
            Ok(format!("{text}, but it has not confirmed that it is on")),
            key_token,
        ),
        None => (
            Err(last_error.unwrap_or_else(|| "The TV did not turn on".into())),
            key_token,
        ),
    }
}

// ------------------------------------------------- What Windows is doing

/// Why the session is ending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    SignOut,
    Restart,
    Shutdown,
}

/// Restart or shutdown, from the event Windows logs when either starts
/// (System log, event 1074). It can lag a moment behind the request, so
/// this waits up to `patience` for it. Without it, a shutdown is assumed.
pub fn shutdown_kind(patience: Duration) -> Ending {
    let started = Instant::now();
    loop {
        let events = system_events(
            "*[System[(EventID=1074) and TimeCreated[timediff(@SystemTime) <= 120000]]]",
            1,
        );
        if let Some(xml) = events.first() {
            return ending_from(xml);
        }
        if started.elapsed() >= patience {
            return Ending::Shutdown;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// A shutdown or restart Windows started in the last minute, if any.
pub fn ending_in_progress() -> Option<Ending> {
    system_events(
        "*[System[(EventID=1074) and TimeCreated[timediff(@SystemTime) <= 60000]]]",
        1,
    )
    .first()
    .map(|xml| ending_from(xml))
}

fn ending_from(xml: &str) -> Ending {
    let kind = event_data(xml, "param5").unwrap_or_default().to_lowercase();
    if kind.contains("restart") || kind.contains("reboot") {
        Ending::Restart
    } else {
        Ending::Shutdown
    }
}

/// Whether the PC is going into hibernation rather than sleep, from the
/// request Windows logs when a program asks for it (Kernel-Power 187). Sleep
/// that Windows starts by itself after an idle timeout logs nothing, so the
/// answer then is sleep.
pub fn hibernating_now() -> bool {
    system_events(
        "*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=187) and TimeCreated[timediff(@SystemTime) <= 20000]]]",
        1,
    )
    .first()
    .and_then(|xml| event_data(xml, "SystemAction"))
    .is_some_and(|action| action.trim() == "3")
}

/// Whether the PC just woke from hibernation rather than sleep, from the
/// state it entered (Kernel-Power 42; 5 is hibernation).
pub fn woke_from_hibernation() -> bool {
    system_events(
        "*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=42)]]",
        1,
    )
    .first()
    .and_then(|xml| event_data(xml, "TargetState"))
    .is_some_and(|state| state.trim() == "5")
}

/// Turn-on events for this start of the app: none unless it started as part
/// of signing in, then "signed in" and, the first time since Windows
/// booted, "Windows starts" or "Windows starts after a restart".
pub fn start_events() -> Vec<&'static str> {
    let reopened = std::env::args().any(|arg| arg == "--after-update" || arg == "--after-import");
    let Some(marker) = crate::settings::config_path()
        .ok()
        .and_then(|path| path.parent().map(|folder| folder.join("last_boot.txt")))
    else {
        return Vec::new();
    };
    let new_boot = remember_boot(&marker);
    if reopened || !signed_in_within(Duration::from_secs(300)) {
        return Vec::new();
    }
    let mut keys = vec!["login"];
    if new_boot {
        keys.push(if booted_after_restart() { "restarted" } else { "startup" });
    }
    keys
}

pub fn uptime() -> Duration {
    Duration::from_millis(unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() })
}

/// Records in `file` when Windows booted; true if that differs from the
/// last record.
pub fn remember_boot(file: &std::path::Path) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let boot = now.saturating_sub(uptime()).as_secs();
    let previous = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok());
    // The computed time drifts by a second or two between runs.
    let same = previous.is_some_and(|previous| previous.abs_diff(boot) <= 60);
    if !same {
        let _ = std::fs::write(file, boot.to_string());
    }
    !same
}

/// Whether the current user signed in less than `within` ago.
fn signed_in_within(within: Duration) -> bool {
    use windows_sys::Win32::System::RemoteDesktop::{
        WTSFreeMemory, WTSINFOW, WTSQuerySessionInformationW, WTSSessionInfo,
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION,
    };
    unsafe {
        let mut buffer: windows_sys::core::PWSTR = std::ptr::null_mut();
        let mut size = 0u32;
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfo,
            &mut buffer,
            &mut size,
        ) == 0
            || buffer.is_null()
        {
            return false;
        }
        let info = std::ptr::read_unaligned(buffer.cast::<WTSINFOW>());
        WTSFreeMemory(buffer.cast());
        // Both in 100 ns units.
        let age = info.CurrentTime.saturating_sub(info.LogonTime);
        info.LogonTime > 0 && age >= 0 && (age as u128) < within.as_nanos() / 100
    }
}

/// Whether the last shutdown before this boot was a restart: a 1074 event
/// in the ten minutes before Windows started.
pub fn booted_after_restart() -> bool {
    let since_boot = uptime().as_millis();
    let query = format!(
        "*[System[(EventID=1074) and TimeCreated[timediff(@SystemTime) >= {since_boot} and timediff(@SystemTime) <= {}]]]",
        since_boot + 600_000
    );
    system_events(&query, 1)
        .first()
        .is_some_and(|xml| ending_from(xml) == Ending::Restart)
}

/// The newest events of the System log that match `query`, as XML.
fn system_events(query: &str, most: usize) -> Vec<String> {
    use windows_sys::Win32::System::EventLog::{
        EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender,
        EvtRenderEventXml,
    };
    let channel: Vec<u16> = "System\0".encode_utf16().collect();
    let query: Vec<u16> = query.encode_utf16().chain(std::iter::once(0)).collect();
    let mut found = Vec::new();
    unsafe {
        let results = EvtQuery(
            0,
            channel.as_ptr(),
            query.as_ptr(),
            EvtQueryChannelPath | EvtQueryReverseDirection,
        );
        if results == 0 {
            return found;
        }
        while found.len() < most {
            let mut event: isize = 0;
            let mut returned = 0u32;
            if EvtNext(results, 1, &mut event, 1000, 0, &mut returned) == 0 || returned == 0 {
                break;
            }
            let mut used = 0u32;
            let mut properties = 0u32;
            EvtRender(0, event, EvtRenderEventXml, 0, std::ptr::null_mut(), &mut used, &mut properties);
            let mut buffer = vec![0u16; (used as usize).div_ceil(2) + 1];
            if EvtRender(
                0,
                event,
                EvtRenderEventXml,
                (buffer.len() * 2) as u32,
                buffer.as_mut_ptr().cast(),
                &mut used,
                &mut properties,
            ) != 0
            {
                let text = String::from_utf16_lossy(&buffer[..(used as usize / 2).min(buffer.len())]);
                found.push(text.trim_end_matches('\0').to_string());
            }
            EvtClose(event);
        }
        EvtClose(results);
    }
    found
}

/// The value of `<Data Name='name'>` in an event's XML.
fn event_data(xml: &str, name: &str) -> Option<String> {
    [format!("<Data Name='{name}'>"), format!("<Data Name=\"{name}\">")]
        .iter()
        .find_map(|tag| {
            let start = xml.find(tag.as_str())? + tag.len();
            let end = xml[start..].find('<')? + start;
            Some(xml[start..end].to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_event_data() {
        let xml = "<Event><EventData><Data Name='param4'>0x500ff</Data><Data Name='param5'>restart</Data></EventData></Event>";
        assert_eq!(event_data(xml, "param5").as_deref(), Some("restart"));
        assert_eq!(ending_from(xml), Ending::Restart);
        let xml = "<Data Name='param5'>power off</Data>";
        assert_eq!(ending_from(xml), Ending::Shutdown);
        assert_eq!(event_data(xml, "param6"), None);
    }

    /// Reads the real System log: the newest shutdown, sleep request and
    /// sleep state. Changes nothing.
    #[test]
    fn reads_the_system_log() {
        let shutdowns = system_events("*[System[(EventID=1074)]]", 2);
        assert!(!shutdowns.is_empty(), "no 1074 event found");
        for xml in &shutdowns {
            println!("1074 param5 = {:?}", event_data(xml, "param5"));
        }
        println!("woke from hibernation: {}", woke_from_hibernation());
        println!("hibernating now: {}", hibernating_now());
        println!("signed in within 5 min: {}", signed_in_within(Duration::from_secs(300)));
        println!("booted after restart: {}", booted_after_restart());
        println!("uptime: {:?}", uptime());
    }
}