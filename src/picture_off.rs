//! Turns a Samsung TV's picture off while the TV stays on (the TV's own
//! "Picture Off"), as the alternative to the black overlay.
//!
//! Measured on the S90F (QE42S90F): `KEY_PICTURE_OFF` on the remote channel
//! turns the panel off; Exit over IP Control brings the picture back. Input
//! on the PC does not, so a watcher sends Exit at the first keyboard or mouse
//! input. A key on the TV's own remote also brings it back (Samsung manual).
//!
//! Whether a second `KEY_PICTURE_OFF` turns the picture on again is not
//! known, so the key is sent once per period: the app and the lock screen
//! helper share a system-wide marker that exists while one of them has turned
//! the picture off, and the other then leaves the TV alone.

use crate::{ipcontrol, samsung};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP_NAME: &str = "LTF Samsung Companion";
const MARKER: &str = "Global\\LTFSamsungCompanionPictureOff";
/// How often the watcher looks for input.
const POLL: Duration = Duration::from_millis(100);
/// Input right after the period starts belongs to what started it, such as
/// releasing the preview button.
const GRACE: Duration = Duration::from_millis(700);
/// The TV ignores Exit while it is still switching its picture off: input
/// that soon after the key brings the picture back once this has passed.
const SETTLE: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(5);

/// A TV that can turn its picture off: paired over IP Control, for the power
/// check and Exit. The key goes over the remote channel, which a TV that
/// already knows the app accepts without a token.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    pub address: String,
    pub ip_token: String,
    #[serde(default)]
    pub key_token: Option<String>,
}

/// Whether a screen is a Samsung display, by the maker code in its device
/// path (`\\?\DISPLAY#SAM7916#…`).
pub fn is_samsung_screen(id: &str) -> bool {
    id.to_ascii_uppercase().contains("#SAM")
}

/// Whether the desktop that receives input now is the normal one, not the
/// lock or sign-in screen. A desktop this process cannot open is not.
pub fn input_desktop() -> Option<String> {
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
    };
    unsafe {
        let desktop = OpenInputDesktop(0, 0, 0);
        if desktop.is_null() {
            return None;
        }
        let mut name = [0u16; 64];
        let mut needed = 0u32;
        let ok = GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            (name.len() * 2) as u32,
            &mut needed,
        );
        CloseDesktop(desktop);
        if ok == 0 {
            return None;
        }
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        Some(String::from_utf16_lossy(&name[..len]))
    }
}

/// Holds the system-wide marker while this process has a picture off.
struct Marker(windows_sys::Win32::Foundation::HANDLE);

// The handle is only closed, from whichever thread drops it.
unsafe impl Send for Marker {}

impl Marker {
    fn wide() -> Vec<u16> {
        MARKER.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Whether another process has a TV picture off now.
    fn taken() -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError};
        use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
        use windows_sys::Win32::System::Threading::OpenEventW;
        unsafe {
            let handle = OpenEventW(SYNCHRONIZE, 0, Self::wide().as_ptr());
            if handle.is_null() {
                return GetLastError() == ERROR_ACCESS_DENIED;
            }
            CloseHandle(handle);
            true
        }
    }

    /// Creates the marker; `None` when another process has it. Without the
    /// right to create global objects the picture still turns off, unmarked.
    fn take() -> Option<Option<Self>> {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateEventW;
        if Self::taken() {
            return None;
        }
        unsafe {
            let handle = CreateEventW(std::ptr::null(), 1, 0, Self::wide().as_ptr());
            if handle.is_null() {
                return Some(None);
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return None;
            }
            Some(Some(Self(handle)))
        }
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[derive(Default)]
struct State {
    engaged: bool,
    /// Counts periods, so a finished one's thread knows it is stale.
    period: u64,
    /// TVs whose picture this process turned off.
    off: Vec<Target>,
    marker: Option<Marker>,
    /// No TV turned its picture off in this period.
    failed: bool,
}

/// Turns the picture of TVs off and back on. Network work runs on its own
/// threads; the methods return at once.
pub struct PictureOff {
    state: Arc<Mutex<State>>,
    /// Set when input brought the picture back, until read.
    dismissed: Arc<AtomicBool>,
    /// What happened, for the log, until read.
    events: Arc<Mutex<Vec<String>>>,
    /// Remote-control tokens the TVs gave, by address, until read.
    tokens: Arc<Mutex<Vec<(String, String)>>>,
}

impl Default for PictureOff {
    fn default() -> Self {
        Self::new()
    }
}

impl PictureOff {
    pub fn new() -> Self {
        Self {
            state: Arc::default(),
            dismissed: Arc::default(),
            events: Arc::default(),
            tokens: Arc::default(),
        }
    }

    /// No TV turned its picture off in this period, so the overlay should
    /// cover their screens instead.
    pub fn failed(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.engaged && state.failed)
    }

    /// Whether input brought the picture back since the last call.
    pub fn take_dismissed(&self) -> bool {
        self.dismissed.swap(false, Ordering::Relaxed)
    }

    /// Tokens the TVs gave since the last call, by address: once saved,
    /// the TV stops asking to allow the app.
    pub fn take_tokens(&self) -> Vec<(String, String)> {
        self.tokens
            .lock()
            .map(|mut tokens| std::mem::take(&mut *tokens))
            .unwrap_or_default()
    }

    /// Lines for the log since the last call.
    pub fn take_events(&self) -> Vec<String> {
        self.events
            .lock()
            .map(|mut events| std::mem::take(&mut *events))
            .unwrap_or_default()
    }

    /// Starts a period: turns the picture of these TVs off, then brings it
    /// back at the first input. Nothing happens while one is running.
    pub fn engage(&self, targets: Vec<Target>) {
        let period = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if state.engaged {
                return;
            }
            state.engaged = true;
            state.failed = false;
            state.period += 1;
            state.period
        };
        let shared = Arc::clone(&self.state);
        let dismissed = Arc::clone(&self.dismissed);
        let events = Arc::clone(&self.events);
        let tokens = Arc::clone(&self.tokens);
        let note = move |text: String| {
            if let Ok(mut events) = events.lock() {
                events.push(text);
            }
        };
        let _ = std::thread::Builder::new()
            .name("picture-off".into())
            .spawn(move || {
                let started = Instant::now();
                let mut baseline = last_input();
                let marker = match Marker::take() {
                    Some(marker) => marker,
                    None => {
                        // The other side (app or lock screen) has it; it
                        // also brings it back.
                        note("TV picture already off".into());
                        return;
                    }
                };
                let mut off = Vec::new();
                for target in targets {
                    match turn_off(&target) {
                        Ok(token) => {
                            if let Some(token) = token
                                && let Ok(mut tokens) = tokens.lock()
                            {
                                tokens.push((target.address.clone(), token));
                            }
                            note(format!("{}: Picture Off key sent", target.name));
                            off.push(target);
                        }
                        Err(error) => note(format!("{}: picture not turned off: {error}", target.name)),
                    }
                }
                {
                    let Ok(mut state) = shared.lock() else {
                        return;
                    };
                    if state.period != period || !state.engaged {
                        // Ended while the keys were on their way.
                        drop(state);
                        restore_all(off, &note);
                        drop(marker);
                        return;
                    }
                    if off.is_empty() {
                        state.failed = true;
                        return;
                    }
                    state.off = off;
                    state.marker = marker;
                }
                let sent = Instant::now();
                loop {
                    std::thread::sleep(POLL);
                    let input = last_input();
                    if started.elapsed() < GRACE {
                        baseline = input;
                        continue;
                    }
                    if input == baseline {
                        if shared.lock().is_ok_and(|state| state.period == period && state.engaged) {
                            continue;
                        }
                        return;
                    }
                    let (off, marker) = {
                        let Ok(mut state) = shared.lock() else {
                            return;
                        };
                        if state.period != period || !state.engaged {
                            return;
                        }
                        state.engaged = false;
                        (std::mem::take(&mut state.off), state.marker.take())
                    };
                    dismissed.store(true, Ordering::Relaxed);
                    // Only when the input came while the TV was switching.
                    std::thread::sleep(SETTLE.saturating_sub(sent.elapsed()));
                    restore_all(off, &note);
                    drop(marker);
                    return;
                }
            });
    }

    /// Ends the period: brings the picture back, in the background.
    pub fn release(&self) {
        let (off, marker) = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if !state.engaged {
                return;
            }
            state.engaged = false;
            state.failed = false;
            (std::mem::take(&mut state.off), state.marker.take())
        };
        if off.is_empty() {
            return;
        }
        let events = Arc::clone(&self.events);
        let _ = std::thread::Builder::new().name("picture-on".into()).spawn(move || {
            restore_all(off, &|text| {
                if let Ok(mut events) = events.lock() {
                    events.push(text);
                }
            });
            drop(marker);
        });
    }
}

impl Drop for PictureOff {
    /// Closing the app must not leave a TV without its picture.
    fn drop(&mut self) {
        let off = self
            .state
            .lock()
            .map(|mut state| {
                state.engaged = false;
                std::mem::take(&mut state.off)
            })
            .unwrap_or_default();
        restore_all(off, &|_| {});
    }
}

/// Panels turned off by a toggle. Unlike protection, input on the PC does
/// not bring them back: only the toggle does. While one is off this process
/// holds the system-wide marker, so the lock screen helper leaves the TV
/// alone.
#[derive(Default)]
pub struct Panels {
    off: Mutex<(std::collections::BTreeSet<String>, Option<Marker>)>,
}

impl Panels {
    /// Whether a toggle turned this TV's panel off.
    pub fn is_off(&self, address: &str) -> bool {
        self.off.lock().is_ok_and(|off| off.0.contains(address))
    }

    /// Turns the panel off, and returns the token the TV gave, if any.
    /// Blocks; run it in the background.
    pub fn turn_off(&self, target: &Target) -> Result<Option<String>, String> {
        let held = self.off.lock().is_ok_and(|off| !off.0.is_empty());
        let mut marker = None;
        if !held {
            // Protection may be bringing its picture back right now, after
            // the key press that ran this toggle: let it finish first.
            let started = Instant::now();
            marker = loop {
                match Marker::take() {
                    Some(marker) => break marker,
                    None if started.elapsed() < Duration::from_secs(3) => {
                        std::thread::sleep(Duration::from_millis(150));
                    }
                    None => break None,
                }
            };
        }
        let token = turn_off(target)?;
        if let Ok(mut off) = self.off.lock() {
            off.0.insert(target.address.clone());
            if off.1.is_none() {
                off.1 = marker;
            }
        }
        Ok(token)
    }

    /// Brings the panel back. Blocks; run it in the background.
    pub fn turn_on(&self, target: &Target) -> Result<(), String> {
        if let Ok(mut off) = self.off.lock() {
            off.0.remove(&target.address);
            if off.0.is_empty() {
                off.1 = None;
            }
        }
        ipcontrol::remote_key(&target.address, &target.ip_token, "exit").or_else(|_| {
            std::thread::sleep(Duration::from_millis(500));
            ipcontrol::remote_key(&target.address, &target.ip_token, "exit")
        })
    }
}

/// Sends the key; the TV's new remote-control token, if it gave one.
fn turn_off(target: &Target) -> Result<Option<String>, String> {
    // A TV in standby has no picture to turn off, and its remote channel
    // must not get a key it might take as a wake-up.
    if !ipcontrol::power_on_within(&target.address, &target.ip_token, TIMEOUT)? {
        return Err("the TV is in standby".into());
    }
    samsung::send_key(
        &target.address,
        target.key_token.as_deref(),
        "KEY_PICTURE_OFF",
        APP_NAME,
        TIMEOUT,
    )
    .map(|result| result.new_token)
}

fn restore_all(off: Vec<Target>, note: &dyn Fn(String)) {
    for target in off {
        // A second try covers a TV that was busy for a moment.
        let result = ipcontrol::remote_key(&target.address, &target.ip_token, "exit")
            .or_else(|_| {
                std::thread::sleep(Duration::from_millis(500));
                ipcontrol::remote_key(&target.address, &target.ip_token, "exit")
            });
        match result {
            Ok(()) => note(format!("{}: Exit sent to bring the picture back", target.name)),
            Err(error) => note(format!("{}: Exit not sent, the picture may still be off: {error}", target.name)),
        }
    }
}

/// Tick count of the last keyboard or mouse input in the session.
fn last_input() -> u32 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        GetLastInputInfo(&mut info);
    }
    info.dwTime
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samsung_screens_by_maker_code() {
        assert!(is_samsung_screen(
            r"\\?\DISPLAY#SAM7916#7&17d7711b&0&UID264#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
        ));
        assert!(!is_samsung_screen(r"\\?\DISPLAY#DEL4321#7&1&0&UID1#{x}"));
        assert!(!is_samsung_screen(r"\\.\DISPLAY1"));
    }
}