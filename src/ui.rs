use crate::{credentials, idle, overlay, samsung, session, settings, startup, tray, update, wol};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_reactor::*;

mod widgets;
use widgets::*;

/// Title of the main window.
pub const WINDOW_TITLE: &str = "LTF Samsung Companion";
/// Shown to the TV when pairing, so the on-screen prompt names this app.
const APP_NAME: &str = "LTF Samsung Companion";

/// How often the idle-protection policy re-checks system state.
const IDLE_TICK_INTERVAL: Duration = Duration::from_secs(2);

/// Matches the navigation pane widths used by LTF MediaBox, for the same feel.
const OPEN_NAVIGATION_WIDTH: f64 = 240.0;
const CLOSED_NAVIGATION_WIDTH: f64 = 48.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    Dashboard,
    Devices,
    Protection,
    Automation,
    Diagnostics,
    Settings,
}

impl Page {
    /// All pages except Settings, which is a pinned pane-footer button instead
    /// of a menu item (same placement as LTF MediaBox).
    const MENU: [Page; 5] = [
        Page::Dashboard,
        Page::Devices,
        Page::Protection,
        Page::Automation,
        Page::Diagnostics,
    ];
    const ALL: [Page; 6] = [
        Page::Dashboard,
        Page::Devices,
        Page::Protection,
        Page::Automation,
        Page::Diagnostics,
        Page::Settings,
    ];

    fn tag(self) -> &'static str {
        match self {
            Page::Dashboard => "Dashboard",
            Page::Devices => "Devices",
            Page::Protection => "Protection",
            Page::Automation => "Automation",
            Page::Diagnostics => "Diagnostics",
            Page::Settings => "Settings",
        }
    }

    fn from_tag(tag: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.tag() == tag)
    }

    /// Filled WinUI path-geometry data in a 24 by 24 grid. The Devices,
    /// Dashboard, Automation, and Diagnostics glyphs are the Windows Fluent
    /// icons already used by LTF MediaBox (Tv, List, Tune, and Test); icons.rs
    /// in that project has the full source set. Protection has no match there,
    /// so it is a plain shield silhouette in the same grid.
    fn icon_path(self) -> String {
        let raw = match self {
            Page::Dashboard => {
                "M8.75 13C9.99 13 11 14 11 15.25V18.75C11 19.99 10 21 8.75 21H5.25C4.01 21 3 20 3 18.75V15.25C3 14.01 4 13 5.25 13H8.75ZM18.75 13C19.99 13 21 14 21 15.25V18.75C21 19.99 20 21 18.75 21H15.25C14.01 21 13 20 13 18.75V15.25C13 14.01 14 13 15.25 13H18.75ZM8.75 3C9.99 3 11 4 11 5.25V8.75C11 9.99 10 11 8.75 11H5.25C4.01 11 3 10 3 8.75V5.25C3 4.01 4 3 5.25 3H8.75ZM18.75 3C19.99 3 21 4 21 5.25V8.75C21 9.99 20 11 18.75 11H15.25C14.01 11 13 10 13 8.75V5.25C13 4.01 14 3 15.25 3H18.75Z"
            }
            Page::Devices => {
                "M4.75 4C3.231 4 2 5.231 2 6.75V15.25C2 16.769 3.231 18 4.75 18H19.25C20.769 18 22 16.769 22 15.25V6.75C22 5.231 20.769 4 19.25 4H4.75ZM5 20.25C5 19.84 5.34 19.5 5.75 19.5H18.25C18.664 19.5 19 19.836 19 20.25C19 20.664 18.664 21 18.25 21H5.75C5.336 21 5 20.664 5 20.25"
            }
            Page::Protection => "M12 2L19 5V11C19 16.5 16 20.5 12 22C8 20.5 5 16.5 5 11V5Z",
            Page::Automation => {
                "M8.75 14.5C10.255 14.501 11.563 15.535 11.91 17H21.25C21.664 16.972 22.022 17.286 22.05 17.7C22.078 18.114 21.764 18.472 21.35 18.5H11.91C11.559 19.961 10.252 20.99 8.75 20.99C7.248 20.99 5.941 19.961 5.59 18.5H2.75C2.336 18.528 1.978 18.214 1.95 17.8C1.922 17.386 2.236 17.028 2.65 17H5.59C5.937 15.535 7.245 14.501 8.75 14.5M15.25 3C16.755 3.001 18.063 4.035 18.41 5.5H21.25C21.664 5.472 22.022 5.786 22.05 6.2C22.078 6.614 21.764 6.972 21.35 7L18.41 7C18.059 8.461 16.752 9.49 15.25 9.49C13.748 9.49 12.441 8.461 12.09 7L2.75 7C2.336 7.028 1.978 6.714 1.95 6.3C1.922 5.886 2.236 5.528 2.65 5.5H12.09C12.437 4.035 13.745 3.001 15.25 3"
            }
            Page::Diagnostics => {
                "M9 4.5V10.74Q9 11.31 8.73 11.81L7.53 14H16.46L15.27 11.81Q15 11.31 15 10.74V4.5H16C16.414 4.5 16.75 4.164 16.75 3.75C16.75 3.336 16.414 3 16 3H8C7.586 3 7.25 3.336 7.25 3.75C7.25 4.164 7.586 4.5 8 4.5H9ZM17.27 15.5H6.73L5.14 18.41C4.843 18.953 4.855 19.612 5.171 20.144C5.487 20.676 6.061 21.002 6.68 21H17.32C17.939 21.002 18.513 20.676 18.829 20.144C19.145 19.612 19.157 18.953 18.86 18.41L17.27 15.5Z"
            }
            Page::Settings => {
                "M12.01 2.25Q13.12 2.26 14.19 2.5C14.51 2.57 14.74 2.83 14.78 3.15L14.95 4.68C14.999 5.114 15.252 5.5 15.63 5.719C16.009 5.937 16.469 5.964 16.87 5.79L18.27 5.18C18.57 5.05 18.91 5.12 19.12 5.35C20.126 6.438 20.877 7.736 21.32 9.15C21.42 9.45 21.32 9.78 21.06 9.97L19.81 10.89C19.458 11.15 19.25 11.562 19.25 12C19.25 12.438 19.458 12.85 19.81 13.11L21.06 14.03C21.32 14.22 21.42 14.55 21.33 14.85C20.887 16.264 20.136 17.562 19.13 18.65C18.911 18.881 18.571 18.949 18.28 18.82L16.88 18.2C16.476 18.022 16.012 18.047 15.63 18.269C15.248 18.49 14.996 18.881 14.95 19.32L14.78 20.84C14.745 21.158 14.512 21.419 14.2 21.49C12.754 21.834 11.246 21.834 9.8 21.49C9.492 21.416 9.263 21.155 9.23 20.84L9.06 19.32C9.012 18.883 8.758 18.495 8.376 18.276C7.995 18.056 7.532 18.032 7.13 18.21L5.73 18.83C5.437 18.957 5.096 18.885 4.88 18.65C3.874 17.562 3.123 16.264 2.68 14.85C2.58 14.55 2.68 14.22 2.94 14.03L4.19 13.11C4.542 12.85 4.75 12.438 4.75 12C4.75 11.562 4.542 11.15 4.19 10.89L2.95 9.97C2.692 9.784 2.58 9.455 2.67 9.15C3.113 7.736 3.864 6.438 4.87 5.35C5.1 5.12 5.44 5.05 5.73 5.18L7.13 5.8C7.53 5.97 7.99 5.95 8.38 5.72C8.76 5.5 9.01 5.12 9.06 4.68L9.23 3.15C9.265 2.832 9.498 2.571 9.81 2.5Q10.89 2.26 12.01 2.25M12 9C10.343 9 9 10.343 9 12C9 13.657 10.343 15 12 15C13.657 15 15 13.657 15 12C15 10.343 13.657 9 12 9"
            }
        };
        // Pads the bounding box to a fixed 24 by 24 grid, so every icon is
        // scaled and centred the same way regardless of its own extent.
        format!("F1 M0 0L0 0Z M24 24L24 24Z {raw}")
    }
}

/// A manual capability probe sent to one TV. `SendKey` covers both the
/// candidate commands offered as buttons (KEY_POWER, KEY_PANNEL_POWER) and
/// anything typed into the custom-key field, since none of this is a
/// verified capability yet.
#[derive(Clone, Copy, Debug)]
enum Direction {
    TurnOn,
    TurnOff,
}

#[derive(Clone, Debug)]
pub(crate) enum DeviceAction {
    FetchInfo,
    WakeOnLan,
    SendKey(String),
}

impl DeviceAction {
    fn label(&self) -> String {
        match self {
            DeviceAction::FetchInfo => "Fetch info".into(),
            DeviceAction::WakeOnLan => "Wake (WoL)".into(),
            DeviceAction::SendKey(key) => format!("Send {key}"),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    NavSelection(Option<String>),
    Navigate(&'static str),
    PaneChanged(bool),

    OpenDeviceForm(Option<String>),
    CloseDeviceForm,
    DeviceNameChanged(String),
    DeviceAddressChanged(String),
    DeviceMacChanged(String),
    SaveDevice,
    RemoveDevice(String),
    TestDevice(String, DeviceAction),
    TestDeviceResult(String, String, Result<String, String>, Option<String>),
    CustomKeyChanged(String, String),

    ProtectionEnabledChanged(bool),
    IdleMinutesChanged(String),
    IgnoreFullscreenChanged(bool),
    IgnoreManualScreensaverChanged(bool),
    IgnoreVideoWakeLockChanged(bool),
    ExceptionBinaryChanged(String),
    ExceptionNameChanged(String),
    ExceptionWhileRunningChanged(bool),
    ExceptionWhileForegroundChanged(bool),
    ExceptionWhileFullscreenChanged(bool),
    ExceptionWhileDisplayLockChanged(bool),
    AddException,
    RemoveException(usize),

    ToggleTurnOn(&'static str, bool),
    ToggleTurnOff(&'static str, bool),

    StartWithWindowsChanged(bool),
    StartMinimizedChanged(bool),
    MinimizeToTrayChanged(bool),
    CloseToTrayChanged(bool),
    CheckUpdatesChanged(bool),
    AutoUpdateChanged(bool),

    SettingsTabChanged(&'static str),
    SetTheme(&'static str),
    SetAccent(Color),
    OpenDataFolder,
    ResetSettings,

    CheckUpdates,
    UpdateChecked(bool, Result<Option<update::Release>, String>),
    InstallUpdate,
    UpdateReady(Result<std::path::PathBuf, String>),

    ClearLog,

    /// Periodic idle-protection check; always reschedules itself.
    Tick,
    /// User-triggered preview of the protection overlay, independent from
    /// the idle timer.
    PreviewProtection(bool),
    /// Fired once, shortly after the component starts.
    AppStarted,
    /// Applies the tray icon configuration; retries itself on failure,
    /// since the native window may not exist yet right after startup.
    InitializeTray,
}

pub struct SamsungCompanion {
    page: Page,
    pane_open: bool,

    settings: settings::AppSettings,
    settings_writable: bool,
    credentials: credentials::Credentials,
    status: String,

    device_form_open: bool,
    editing_device: Option<String>,
    device_name_input: String,
    device_address_input: String,
    device_mac_input: String,
    device_validation_message: String,
    device_busy: BTreeSet<String>,
    device_status: BTreeMap<String, String>,
    custom_key_inputs: BTreeMap<String, String>,

    exception_binary_input: String,
    exception_name_input: String,
    exception_while_running: bool,
    exception_while_foreground: bool,
    exception_while_fullscreen: bool,
    exception_while_display_lock: bool,

    /// Session-only; not written to disk yet.
    log: Vec<String>,

    overlay: Option<overlay::Overlay>,
    /// True while the idle timer has engaged protection.
    protecting: bool,
    /// True while the user is previewing protection manually.
    previewing: bool,
    /// True while the PC is considered idle, independent from `protecting`,
    /// so the "idle"/"activity" automation events keep working even with
    /// screen protection itself turned off.
    user_idle: bool,
    tick_pending: bool,
    idle_status: String,

    _session_listener: Option<session::SessionListener>,
    pending_system_events: Arc<Mutex<Vec<session::SystemEvent>>>,
    /// True until the first successful tray setup has applied the
    /// "start minimized" preference.
    hide_at_start: bool,

    settings_tab: &'static str,
    update: Option<update::Release>,
    update_busy: bool,
    update_note: String,
}

/// The accent used until a saved preference exists; same family as the
/// discarded WPF build's periwinkle accent.
const DEFAULT_ACCENT: Color = Color::rgb(0x9A, 0xAE, 0xFF);

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn now_label() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let seconds_of_day = now.as_secs() % 86400;
    format!(
        "{:02}:{:02}:{:02}",
        seconds_of_day / 3600,
        (seconds_of_day / 60) % 60,
        seconds_of_day % 60
    )
}

/// Offsets WinUI's fixed built-in button padding so content sits exactly
/// where placed, matching LTF MediaBox's `widgets::padded`.
fn unpadded(content: impl Into<View>) -> View {
    Border::new()
        .margin(Thickness::new(-11.0, -5.0, -11.0, -6.0))
        .content(content)
}

impl SamsungCompanion {
    fn save_settings(&mut self) {
        if let Err(error) = settings::save(&self.settings) {
            self.status = error;
        }
    }

    fn save_credentials(&mut self) {
        if let Err(error) = credentials::save(&self.credentials) {
            self.status = error;
        }
    }

    fn push_log(&mut self, text: String) {
        self.log.push(format!("{} — {text}", now_label()));
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }

    /// Applies the current close/minimize-to-tray preferences to the real
    /// tray icon, retrying shortly if the native window does not exist yet.
    fn apply_tray_configuration(&mut self, context: &ComponentContext<Self>) {
        match tray::configure(self.settings.close_to_tray, self.settings.minimize_to_tray) {
            Ok(()) => {
                if std::mem::take(&mut self.hide_at_start) {
                    tray::hide_minimized();
                }
            }
            Err(_) => {
                context.spawn_background(|_| {
                    std::thread::sleep(Duration::from_secs(2));
                    Message::InitializeTray
                });
            }
        }
    }

    fn schedule_tick(&mut self, context: &ComponentContext<Self>) {
        if self.tick_pending {
            return;
        }
        self.tick_pending = true;
        context.spawn_background(|_| {
            std::thread::sleep(IDLE_TICK_INTERVAL);
            Message::Tick
        });
    }

    /// Re-evaluates idle protection and drains Windows lifecycle events,
    /// from a fresh system snapshot taken once per tick.
    fn run_idle_check(&mut self, context: &ComponentContext<Self>) {
        let snapshot = idle::snapshot();
        self.idle_status = format!(
            "Idle {}s — fullscreen {}, screensaver {}, display wake lock {}",
            snapshot.idle.as_secs(),
            yes_no(snapshot.fullscreen),
            yes_no(snapshot.manual_screensaver),
            match &snapshot.display_wake_lock {
                Ok(value) => yes_no(*value),
                Err(error) => error.as_str(),
            }
        );

        let idle_now = idle::is_idle(&self.settings.protection, &snapshot);
        if idle_now && !self.user_idle {
            self.user_idle = true;
            self.fire_automation(Direction::TurnOff, "idle", "the PC became idle", context);
        } else if !idle_now && self.user_idle {
            self.user_idle = false;
            self.fire_automation(Direction::TurnOn, "activity", "the PC became active again", context);
        }

        if !self.previewing {
            if let Some(overlay) = &self.overlay {
                let should_protect = self.settings.protection.enabled && idle_now;
                if should_protect && !self.protecting {
                    overlay.show();
                    self.protecting = true;
                    self.push_log("Protection engaged: PC idle".into());
                } else if !should_protect && self.protecting {
                    overlay.hide();
                    self.protecting = false;
                    self.push_log("Protection disengaged".into());
                }
            }
        }

        let events = self
            .pending_system_events
            .lock()
            .map(|mut events| std::mem::take(&mut *events))
            .unwrap_or_default();
        for event in events {
            self.handle_system_event(event, context);
        }
    }

    fn handle_system_event(&mut self, event: session::SystemEvent, context: &ComponentContext<Self>) {
        match event {
            session::SystemEvent::SessionLock => {
                self.fire_automation(Direction::TurnOff, "lock", "the session locked", context);
            }
            session::SystemEvent::SessionUnlock => {
                self.fire_automation(Direction::TurnOn, "unlock", "the session unlocked", context);
            }
            session::SystemEvent::Suspend => {
                self.fire_automation(Direction::TurnOff, "sleep", "the PC went to sleep", context);
            }
            session::SystemEvent::Resume => {
                self.fire_automation(Direction::TurnOn, "resume", "the PC resumed from sleep", context);
            }
            session::SystemEvent::SessionClosing => {
                self.fire_automation(
                    Direction::TurnOff,
                    "shutdown",
                    "Windows is closing the session",
                    context,
                );
                self.fire_automation(
                    Direction::TurnOff,
                    "reboot",
                    "Windows is closing the session",
                    context,
                );
            }
        }
    }

    /// Sends the device-level action for one automation trigger, if the
    /// user enabled that trigger (opt-in, default off) and devices exist.
    /// `TurnOn` only uses Wake-on-LAN, since `KEY_POWER` toggles rather than
    /// reliably turning the TV on; `TurnOff` sends `KEY_POWER`, the only
    /// locally available power-off command, best-effort.
    fn fire_automation(
        &mut self,
        direction: Direction,
        key: &'static str,
        reason: &str,
        context: &ComponentContext<Self>,
    ) {
        let enabled = match direction {
            Direction::TurnOn => self.settings.automation.turn_on.contains(key),
            Direction::TurnOff => self.settings.automation.turn_off.contains(key),
        };
        if !enabled || self.settings.devices.is_empty() {
            return;
        }
        self.push_log(format!("Automation: {reason}"));
        for device in self.settings.devices.clone() {
            let device_id = device.id.clone();
            match direction {
                Direction::TurnOn => {
                    if device.mac.trim().is_empty() {
                        continue;
                    }
                    context.spawn_background(move |_| {
                        Message::TestDeviceResult(
                            device_id,
                            "Automation: wake (WoL)".into(),
                            wol::wake(&device.mac).map(|()| "Magic packet sent".to_string()),
                            None,
                        )
                    });
                }
                Direction::TurnOff => {
                    let token = self.credentials.tokens.get(&device.id).cloned();
                    context.spawn_background(move |_| {
                        match samsung::send_key(
                            &device.address,
                            token.as_deref(),
                            "KEY_POWER",
                            APP_NAME,
                            Duration::from_secs(5),
                        ) {
                            Ok(result) => Message::TestDeviceResult(
                                device_id,
                                "Automation: KEY_POWER".into(),
                                Ok("Sent KEY_POWER".into()),
                                result.new_token,
                            ),
                            Err(error) => Message::TestDeviceResult(
                                device_id,
                                "Automation: KEY_POWER".into(),
                                Err(error),
                                None,
                            ),
                        }
                    });
                }
            }
        }
    }

    fn device_by_id(&self, id: &str) -> Option<&settings::Device> {
        self.settings.devices.iter().find(|device| device.id == id)
    }

    fn validate_device_form(&self) -> Result<settings::Device, String> {
        let name = self.device_name_input.trim();
        if name.is_empty() {
            return Err("Enter a name for the TV".into());
        }
        let address = self.device_address_input.trim();
        if address.parse::<std::net::Ipv4Addr>().is_err() {
            return Err("Enter a valid IPv4 address".into());
        }
        let mac = self.device_mac_input.trim();
        if !mac.is_empty() {
            wol::parse_mac(mac)?;
        }
        Ok(settings::Device {
            id: self
                .editing_device
                .clone()
                .unwrap_or_else(settings::new_device_id),
            name: name.to_string(),
            address: address.to_string(),
            mac: mac.to_string(),
        })
    }
}

impl Component for SamsungCompanion {
    type Input = ();
    type Message = Message;

    fn create(_input: &(), context: &ComponentContext<Self>) -> Self {
        let high_contrast = crate::accent::high_contrast_color();
        let loaded = settings::load();
        let settings_writable = loaded.is_ok();
        let mut settings = loaded.unwrap_or_default();
        settings.start_with_windows = startup::is_enabled();
        let start_minimized = settings.start_minimized;
        let configured_accent = settings::AppSettings::parse_accent(&settings.accent_color)
            .map(|(r, g, b)| Color::rgb(r, g, b));
        let _ = crate::accent::set_accent(
            high_contrast.or(configured_accent).unwrap_or(DEFAULT_ACCENT),
        );
        let credentials = credentials::load().unwrap_or_default();
        let overlay = overlay::Overlay::start().ok();
        let pending_system_events = Arc::new(Mutex::new(Vec::new()));
        let events_for_listener = Arc::clone(&pending_system_events);
        let session_listener = session::SessionListener::start(move |event| {
            if let Ok(mut events) = events_for_listener.lock() {
                events.push(event);
            }
        })
        .ok();
        context.spawn_background(|_| {
            std::thread::sleep(IDLE_TICK_INTERVAL);
            Message::Tick
        });
        context.spawn_background(|_| Message::AppStarted);
        if settings.check_updates {
            // After the start, so it never slows it down.
            context.spawn_background(|_| {
                std::thread::sleep(Duration::from_secs(5));
                Message::UpdateChecked(false, update::check())
            });
        }
        context.spawn_background(move |_| {
            std::thread::sleep(if start_minimized {
                Duration::from_millis(300)
            } else {
                Duration::from_millis(1500)
            });
            Message::InitializeTray
        });
        Self {
            page: Page::Dashboard,
            pane_open: false,
            settings,
            settings_writable,
            credentials,
            status: String::new(),
            device_form_open: false,
            editing_device: None,
            device_name_input: String::new(),
            device_address_input: String::new(),
            device_mac_input: String::new(),
            device_validation_message: String::new(),
            device_busy: BTreeSet::new(),
            device_status: BTreeMap::new(),
            custom_key_inputs: BTreeMap::new(),
            exception_binary_input: String::new(),
            exception_name_input: String::new(),
            exception_while_running: true,
            exception_while_foreground: false,
            exception_while_fullscreen: false,
            exception_while_display_lock: false,
            log: Vec::new(),
            overlay,
            protecting: false,
            previewing: false,
            user_idle: false,
            tick_pending: true,
            idle_status: String::new(),
            _session_listener: session_listener,
            pending_system_events,
            hide_at_start: start_minimized,
            settings_tab: "General",
            update: None,
            update_busy: false,
            update_note: String::new(),
        }
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        match message {
            Message::NavSelection(tag) => {
                if let Some(page) = tag.as_deref().and_then(Page::from_tag) {
                    self.page = page;
                }
            }
            Message::Navigate(tag) => {
                if let Some(page) = Page::from_tag(tag) {
                    self.page = page;
                }
            }
            Message::PaneChanged(open) => self.pane_open = open,

            Message::OpenDeviceForm(id) => {
                self.device_form_open = true;
                self.device_validation_message.clear();
                let found = id.as_deref().and_then(|id| self.device_by_id(id)).cloned();
                match found {
                    Some(device) => {
                        self.editing_device = Some(device.id.clone());
                        self.device_name_input = device.name.clone();
                        self.device_address_input = device.address.clone();
                        self.device_mac_input = device.mac.clone();
                    }
                    None => {
                        self.editing_device = None;
                        self.device_name_input.clear();
                        self.device_address_input.clear();
                        self.device_mac_input.clear();
                    }
                }
            }
            Message::CloseDeviceForm => self.device_form_open = false,
            Message::DeviceNameChanged(value) => self.device_name_input = value,
            Message::DeviceAddressChanged(value) => self.device_address_input = value,
            Message::DeviceMacChanged(value) => self.device_mac_input = value,
            Message::SaveDevice => match self.validate_device_form() {
                Ok(device) => {
                    match self.editing_device.clone() {
                        Some(id) => {
                            if let Some(existing) =
                                self.settings.devices.iter_mut().find(|d| d.id == id)
                            {
                                *existing = device;
                            }
                        }
                        None => self.settings.devices.push(device),
                    }
                    self.device_form_open = false;
                    self.save_settings();
                }
                Err(error) => self.device_validation_message = error,
            },
            Message::RemoveDevice(id) => {
                self.settings.devices.retain(|device| device.id != id);
                self.device_status.remove(&id);
                self.custom_key_inputs.remove(&id);
                self.credentials.tokens.remove(&id);
                self.save_settings();
                self.save_credentials();
            }
            Message::CustomKeyChanged(id, value) => {
                self.custom_key_inputs.insert(id, value);
            }
            Message::TestDevice(id, action) => {
                let Some(device) = self.device_by_id(&id).cloned() else {
                    return;
                };
                self.device_busy.insert(id.clone());
                let token = self.credentials.tokens.get(&id).cloned();
                let label = action.label();
                let device_id = id.clone();
                context.spawn_background(move |_| {
                    let (outcome, new_token): (Result<String, String>, Option<String>) =
                        match &action {
                            DeviceAction::FetchInfo => (
                                samsung::fetch_info(&device.address, Duration::from_secs(5)).map(
                                    |info| {
                                        format!(
                                            "{} — {} (Tizen {}, Wi-Fi MAC {}, token auth {})",
                                            info.name().unwrap_or("unknown"),
                                            info.model().unwrap_or("unknown"),
                                            info.tizen_version().unwrap_or("unknown"),
                                            info.wifi_mac().unwrap_or("unknown"),
                                            if info.token_auth_support() { "supported" } else { "not supported" }
                                        )
                                    },
                                ),
                                None,
                            ),
                            DeviceAction::WakeOnLan => (
                                if device.mac.trim().is_empty() {
                                    Err("No MAC address configured for this TV".into())
                                } else {
                                    wol::wake(&device.mac).map(|()| "Magic packet sent".to_string())
                                },
                                None,
                            ),
                            DeviceAction::SendKey(key) => match samsung::send_key(
                                &device.address,
                                token.as_deref(),
                                key,
                                APP_NAME,
                                Duration::from_secs(20),
                            ) {
                                Ok(result) => (Ok(format!("Sent {key}")), result.new_token),
                                Err(error) => (Err(error), None),
                            },
                        };
                    Message::TestDeviceResult(device_id, label, outcome, new_token)
                });
            }
            Message::TestDeviceResult(id, label, outcome, new_token) => {
                self.device_busy.remove(&id);
                let device_name = self
                    .device_by_id(&id)
                    .map_or_else(|| "TV".to_string(), |device| device.name.clone());
                if let Some(token) = new_token {
                    self.credentials.tokens.insert(id.clone(), token);
                    self.save_credentials();
                }
                let text = match &outcome {
                    Ok(text) => text.clone(),
                    Err(error) => error.clone(),
                };
                self.device_status.insert(id, text.clone());
                self.push_log(format!("{device_name}: {label} — {text}"));
            }

            Message::ProtectionEnabledChanged(value) => {
                self.settings.protection.enabled = value;
                self.save_settings();
            }
            Message::IdleMinutesChanged(value) => {
                if let Ok(minutes) = value.trim().parse::<u32>() {
                    self.settings.protection.idle_minutes = minutes.clamp(1, 480);
                    self.save_settings();
                }
            }
            Message::IgnoreFullscreenChanged(value) => {
                self.settings.protection.ignore_fullscreen = value;
                self.save_settings();
            }
            Message::IgnoreManualScreensaverChanged(value) => {
                self.settings.protection.ignore_manual_screensaver = value;
                self.save_settings();
            }
            Message::IgnoreVideoWakeLockChanged(value) => {
                self.settings.protection.ignore_video_wake_lock = value;
                self.save_settings();
            }
            Message::ExceptionBinaryChanged(value) => self.exception_binary_input = value,
            Message::ExceptionNameChanged(value) => self.exception_name_input = value,
            Message::ExceptionWhileRunningChanged(value) => self.exception_while_running = value,
            Message::ExceptionWhileForegroundChanged(value) => {
                self.exception_while_foreground = value;
            }
            Message::ExceptionWhileFullscreenChanged(value) => {
                self.exception_while_fullscreen = value;
            }
            Message::ExceptionWhileDisplayLockChanged(value) => {
                self.exception_while_display_lock = value;
            }
            Message::AddException => {
                let binary = self.exception_binary_input.trim();
                if binary.is_empty() {
                    self.status = "Enter an executable name, such as vlc.exe".into();
                    return;
                }
                let friendly_name = if self.exception_name_input.trim().is_empty() {
                    binary.to_string()
                } else {
                    self.exception_name_input.trim().to_string()
                };
                self.settings.protection.exceptions.push(settings::ProcessException {
                    binary: binary.to_string(),
                    friendly_name,
                    while_running: self.exception_while_running,
                    while_foreground: self.exception_while_foreground,
                    while_fullscreen: self.exception_while_fullscreen,
                    while_display_lock: self.exception_while_display_lock,
                });
                self.exception_binary_input.clear();
                self.exception_name_input.clear();
                self.exception_while_running = true;
                self.exception_while_foreground = false;
                self.exception_while_fullscreen = false;
                self.exception_while_display_lock = false;
                self.save_settings();
            }
            Message::RemoveException(index) => {
                if index < self.settings.protection.exceptions.len() {
                    self.settings.protection.exceptions.remove(index);
                    self.save_settings();
                }
            }

            Message::ToggleTurnOn(key, value) => {
                if value {
                    self.settings.automation.turn_on.insert(key.to_string());
                } else {
                    self.settings.automation.turn_on.remove(key);
                }
                self.save_settings();
            }
            Message::ToggleTurnOff(key, value) => {
                if value {
                    self.settings.automation.turn_off.insert(key.to_string());
                } else {
                    self.settings.automation.turn_off.remove(key);
                }
                self.save_settings();
            }

            Message::StartWithWindowsChanged(value) => match startup::set_enabled(value) {
                Ok(()) => {
                    self.settings.start_with_windows = value;
                    self.save_settings();
                }
                Err(error) => self.status = error,
            },
            Message::StartMinimizedChanged(value) => {
                self.settings.start_minimized = value;
                self.save_settings();
            }
            Message::MinimizeToTrayChanged(value) => {
                self.settings.minimize_to_tray = value;
                self.save_settings();
                self.apply_tray_configuration(context);
            }
            Message::CloseToTrayChanged(value) => {
                self.settings.close_to_tray = value;
                self.save_settings();
                self.apply_tray_configuration(context);
            }
            Message::CheckUpdatesChanged(value) => {
                self.settings.check_updates = value;
                self.save_settings();
            }
            Message::AutoUpdateChanged(value) => {
                self.settings.auto_update = value;
                self.save_settings();
            }

            Message::SettingsTabChanged(tab) => self.settings_tab = tab,
            Message::SetTheme(theme) => {
                if settings::AppSettings::is_valid_theme(theme) {
                    self.settings.theme = theme.into();
                    self.save_settings();
                }
            }
            Message::SetAccent(color) => {
                let value = format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b);
                if self.settings.accent_color != value {
                    self.settings.accent_color = value;
                    self.save_settings();
                }
                let _ = crate::accent::set_accent(color);
            }
            Message::OpenDataFolder => {
                if let Ok(path) = settings::config_path()
                    && let Some(folder) = path.parent()
                {
                    let _ = std::process::Command::new("explorer").arg(folder).spawn();
                }
            }
            Message::ResetSettings => {
                let devices = self.settings.devices.clone();
                let _ = startup::set_enabled(false);
                self.settings = settings::AppSettings {
                    devices,
                    ..settings::AppSettings::default()
                };
                self.save_settings();
                let _ = crate::accent::set_accent(DEFAULT_ACCENT);
                self.apply_tray_configuration(context);
                self.status = "Settings reset to defaults".into();
            }

            Message::CheckUpdates => {
                if self.update_busy {
                    return;
                }
                self.update_busy = true;
                self.update_note = "Checking for updates…".into();
                context.spawn_background(|_| Message::UpdateChecked(true, update::check()));
            }
            Message::UpdateChecked(asked, result) => {
                self.update_busy = false;
                match result {
                    Ok(Some(release)) => {
                        self.update_note = format!("Version {} is available", release.version);
                        let version = release.version.clone();
                        self.update = Some(release);
                        if !asked && self.settings.auto_update {
                            self.update(Message::InstallUpdate, context);
                        } else if !asked {
                            self.status = format!(
                                "LTF Samsung Companion {version} is available: install it in Settings, General"
                            );
                        }
                    }
                    Ok(None) => {
                        self.update = None;
                        self.update_note = "You have the latest version".into();
                    }
                    Err(error) => {
                        if asked {
                            self.status.clone_from(&error);
                        }
                        self.update_note = error;
                    }
                }
            }
            Message::InstallUpdate => {
                let Some(release) = self.update.clone() else {
                    return;
                };
                if self.update_busy {
                    return;
                }
                let executable = match std::env::current_exe() {
                    Ok(path) => path,
                    Err(_) => {
                        self.update_note = "Cannot locate the app to update it".into();
                        return;
                    }
                };
                self.update_busy = true;
                self.update_note = format!("Downloading version {}…", release.version);
                self.status.clone_from(&self.update_note);
                context.spawn_background(move |_| {
                    Message::UpdateReady(update::download(&release, &executable))
                });
            }
            Message::UpdateReady(result) => {
                self.update_busy = false;
                if let Err(error) = result.and_then(|file| restart_into_update(&file)) {
                    self.status.clone_from(&error);
                    self.update_note = error;
                }
            }

            Message::ClearLog => self.log.clear(),

            Message::Tick => {
                self.tick_pending = false;
                self.run_idle_check(context);
                self.schedule_tick(context);
            }
            Message::AppStarted => {
                self.fire_automation(Direction::TurnOn, "startup", "Windows started", context);
                self.fire_automation(Direction::TurnOn, "login", "the user logged in", context);
            }
            Message::InitializeTray => self.apply_tray_configuration(context),
            Message::PreviewProtection(start) => {
                self.previewing = start;
                if let Some(overlay) = &self.overlay {
                    if start {
                        overlay.show();
                        self.push_log("Protection preview started".into());
                    } else if !self.protecting {
                        overlay.hide();
                        self.push_log("Protection preview stopped".into());
                    }
                } else {
                    self.status = "The protection overlay could not start".into();
                }
            }
        }
    }

    fn view(&self, _input: &(), context: &mut ViewContext<Self>) -> View {
        context.window_title(WINDOW_TITLE);
        context.window_visuals(
            WindowVisuals::new()
                .client_size(960.0, 600.0)
                .constraints(WindowConstraints {
                    min_width: Some(760.0),
                    min_height: Some(480.0),
                    ..Default::default()
                })
                .theme(match self.settings.theme.as_str() {
                    "light" => WindowTheme::Light,
                    "system" => WindowTheme::System,
                    _ => WindowTheme::Dark,
                })
                .backdrop(WindowBackdrop::Mica),
        );

        let items = Page::MENU.into_iter().map(|page| {
            KeyedView::new(
                page.tag(),
                NavigationViewItem::new()
                    .tag(page.tag())
                    .is_selected(self.page == page)
                    .slots([
                        SlotView::new(NavigationViewItemSlot::Content, page.tag()),
                        SlotView::new(
                            NavigationViewItemSlot::Icon,
                            PathIcon::new().data(page.icon_path()),
                        ),
                    ]),
            )
        });

        let page_content = match self.page {
            Page::Dashboard => self.dashboard_page(),
            Page::Devices => self.devices_page(context),
            Page::Protection => self.protection_page(context),
            Page::Automation => self.automation_page(context),
            Page::Diagnostics => self.diagnostics_page(context),
            Page::Settings => self.settings_page(context),
        };
        let content = ScrollViewer::new()
            .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .content(
                Border::new()
                    .padding(Thickness::new(32.0, 24.0, 32.0, 24.0))
                    .content(page_content),
            );

        let settings_active = self.page == Page::Settings;
        let footer = Button::new()
            .style(ButtonStyle::Subtle)
            .automation_name(Page::Settings.tag())
            .width(if self.pane_open {
                OPEN_NAVIGATION_WIDTH - 8.0
            } else {
                CLOSED_NAVIGATION_WIDTH - 8.0
            })
            .height(36.0)
            .margin(Thickness::new(4.0, 2.0, 4.0, 4.0))
            .horizontal_alignment(HorizontalAlignment::Left)
            .horizontal_content_alignment(HorizontalAlignment::Left)
            .on_click(context.message(Message::Navigate(Page::Settings.tag())))
            .content(unpadded(
                StackPanel::new().orientation(Orientation::Horizontal).children((
                    Border::new()
                        .width(3.0)
                        .height(16.0)
                        .corner_radius(2.0)
                        .background(if settings_active {
                            Brush::Theme(ThemeBrush::Accent)
                        } else {
                            Brush::Solid(Color::transparent())
                        })
                        .content(View::empty()),
                    Border::new()
                        .margin(Thickness::new(
                            8.0,
                            0.0,
                            if self.pane_open { 16.0 } else { 0.0 },
                            0.0,
                        ))
                        .content(icon(Page::Settings.icon_path(), 16.0)),
                    middle(if self.pane_open { "Settings" } else { "" }),
                )),
            ));

        NavigationView::new()
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .open_pane_length(OPEN_NAVIGATION_WIDTH)
            .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
            .is_settings_visible(false)
            .is_pane_open(self.pane_open)
            .on_is_pane_open_changed(context.callback(Message::PaneChanged))
            .on_selected_tag_changed(context.callback(Message::NavSelection))
            .slots([
                SlotView::collection(NavigationViewSlot::MenuItems, items),
                SlotView::new(NavigationViewSlot::PaneFooter, footer),
                SlotView::new(NavigationViewSlot::Content, content),
            ])
    }
}

impl SamsungCompanion {
    fn dashboard_page(&self) -> View {
        let device_count = self.settings.devices.len();
        let paired_count = self
            .settings
            .devices
            .iter()
            .filter(|device| self.credentials.tokens.contains_key(&device.id))
            .count();
        let mut items = vec![
            page_header("Dashboard", &self.status),
            card(stack(vec![
                section("Managed TVs").into(),
                dim(format!(
                    "{device_count} configured, {paired_count} paired."
                )),
            ])),
            card(stack(vec![
                section("Protection").into(),
                dim(if self.settings.protection.enabled {
                    format!(
                        "Enabled. Idle timeout: {} minutes. Currently {}.",
                        self.settings.protection.idle_minutes,
                        if self.protecting { "engaged" } else { "not engaged" }
                    )
                } else {
                    "Disabled. The TV is not protected from an idle PC.".into()
                }),
            ])),
            card(stack(vec![
                section("Automation").into(),
                dim(format!(
                    "{} turn-on rule(s) and {} turn-off rule(s) enabled.",
                    self.settings.automation.turn_on.len(),
                    self.settings.automation.turn_off.len()
                )),
            ])),
        ];
        if !self.settings_writable {
            items.push(card(stack(vec![
                strong("Settings are not writable").into(),
                dim("Changes made in this session will not be saved to disk."),
            ])));
        }
        stack(items)
    }

    fn devices_page(&self, context: &mut ViewContext<Self>) -> View {
        let mut items = vec![page_header("Devices", &self.status)];
        items.push(card(split_row(
            strong("TV status").into(),
            Button::new()
                .automation_name("Add TV")
                .on_click(context.message(Message::OpenDeviceForm(None)))
                .content("Add TV")
                .into(),
        )));
        if self.settings.devices.is_empty() {
            items.push(card(dim("No TVs added yet.")));
        }
        for device in &self.settings.devices {
            items.push(self.device_card(context, device));
        }
        if self.device_form_open {
            items.push(self.device_form_card(context));
        }
        stack(items)
    }

    fn device_card(&self, context: &mut ViewContext<Self>, device: &settings::Device) -> View {
        let paired = self.credentials.tokens.contains_key(&device.id);
        let busy = self.device_busy.contains(&device.id);
        let header = split_row(
            stack_spaced(
                2.0,
                vec![
                    strong(device.name.clone()).into(),
                    dim(format!(
                        "{}{}",
                        device.address,
                        if device.mac.is_empty() {
                            String::new()
                        } else {
                            format!("  •  {}", device.mac)
                        }
                    )),
                ],
            ),
            horizontal(
                8.0,
                vec![
                    middle_dim(if paired { "Paired" } else { "Not paired" }).into(),
                    Button::new()
                        .automation_name(format!("Edit {}", device.name))
                        .on_click(context.message(Message::OpenDeviceForm(Some(device.id.clone()))))
                        .content("Edit")
                        .into(),
                    Button::new()
                        .automation_name(format!("Remove {}", device.name))
                        .on_click(context.message(Message::RemoveDevice(device.id.clone())))
                        .content("Remove")
                        .into(),
                ],
            ),
        );
        let test_button = |label: &str, action: DeviceAction| {
            Button::new()
                .automation_name(format!("{label} on {}", device.name))
                .is_enabled(!busy)
                .on_click(context.message(Message::TestDevice(device.id.clone(), action)))
                .content(label)
                .into()
        };
        let buttons = horizontal(
            8.0,
            vec![
                test_button("Fetch info", DeviceAction::FetchInfo),
                test_button("Wake (WoL)", DeviceAction::WakeOnLan),
                test_button(
                    "Send KEY_POWER",
                    DeviceAction::SendKey("KEY_POWER".into()),
                ),
                test_button(
                    "Send KEY_PANNEL_POWER",
                    DeviceAction::SendKey("KEY_PANNEL_POWER".into()),
                ),
            ],
        );
        let custom_key_value = self
            .custom_key_inputs
            .get(&device.id)
            .cloned()
            .unwrap_or_default();
        let custom_row = {
            let id_for_text = device.id.clone();
            let id_for_send = device.id.clone();
            let key_to_send = custom_key_value.clone();
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(8.0)
                .children((
                    text_field(
                        "Custom key, for example KEY_GAME or KEY_AMBIENT",
                        "Custom KEY_* to try",
                        &custom_key_value,
                        context.callback(move |value| {
                            Message::CustomKeyChanged(id_for_text.clone(), value)
                        }),
                    ),
                    cell(
                        1,
                        Button::new()
                            .automation_name(format!("Send custom key to {}", device.name))
                            .is_enabled(!busy && !key_to_send.trim().is_empty())
                            .on_click(context.message(Message::TestDevice(
                                id_for_send,
                                DeviceAction::SendKey(key_to_send.trim().to_string()),
                            )))
                            .content("Send"),
                    ),
                ))
        };
        let mut rows = vec![header, buttons, custom_row];
        if let Some(status) = self.device_status.get(&device.id) {
            rows.push(dim(status.clone()));
        }
        card(stack(rows))
    }

    fn device_form_card(&self, context: &mut ViewContext<Self>) -> View {
        let title = if self.editing_device.is_some() {
            "Edit TV"
        } else {
            "Add TV"
        };
        let mut items: Vec<View> = vec![strong(title).into()];
        items.push(
            Grid::new()
                .columns([GridLength::STAR, GridLength::STAR, GridLength::STAR])
                .column_spacing(12.0)
                .children((
                    cell(
                        0,
                        stack_spaced(
                            4.0,
                            vec![
                                middle_dim("Name").into(),
                                text_field(
                                    "TV name",
                                    "Living room TV",
                                    &self.device_name_input,
                                    context.callback(Message::DeviceNameChanged),
                                ),
                            ],
                        ),
                    ),
                    cell(
                        1,
                        stack_spaced(
                            4.0,
                            vec![
                                middle_dim("IP address").into(),
                                text_field(
                                    "TV IP address",
                                    "192.168.1.100",
                                    &self.device_address_input,
                                    context.callback(Message::DeviceAddressChanged),
                                ),
                            ],
                        ),
                    ),
                    cell(
                        2,
                        stack_spaced(
                            4.0,
                            vec![
                                middle_dim("MAC address (optional, for Wake-on-LAN)").into(),
                                text_field(
                                    "TV MAC address",
                                    "AA-BB-CC-DD-EE-FF",
                                    &self.device_mac_input,
                                    context.callback(Message::DeviceMacChanged),
                                ),
                            ],
                        ),
                    ),
                )),
        );
        if !self.device_validation_message.is_empty() {
            items.push(
                TextBlock::new()
                    .text(self.device_validation_message.clone())
                    .foreground(Brush::Theme(ThemeBrush::SystemCritical))
                    .text_wrapping(TextWrapping::Wrap)
                    .into(),
            );
        }
        items.push(horizontal(
            8.0,
            vec![
                Button::new()
                    .automation_name("Save TV")
                    .style(ButtonStyle::Accent)
                    .on_click(context.message(Message::SaveDevice))
                    .content("Save TV")
                    .into(),
                Button::new()
                    .automation_name("Cancel")
                    .on_click(context.message(Message::CloseDeviceForm))
                    .content("Cancel")
                    .into(),
            ],
        ));
        card(stack(items))
    }

    fn protection_page(&self, context: &mut ViewContext<Self>) -> View {
        let mut items = vec![page_header("Protection", &self.status)];
        items.push(card(split_row(
            stack_spaced(
                2.0,
                vec![
                    strong(if self.protecting {
                        "Protection is currently engaged"
                    } else if self.previewing {
                        "Previewing protection"
                    } else {
                        "Protection is not currently engaged"
                    })
                    .into(),
                    dim(self.idle_status.clone()),
                ],
            ),
            Button::new()
                .automation_name("Preview protection now")
                .on_click(context.message(Message::PreviewProtection(!self.previewing)))
                .content(if self.previewing {
                    "Stop preview"
                } else {
                    "Preview protection now"
                }),
        )));
        items.push(setting(
            "Protect the TV when the PC is idle",
            "Uses native panel-off when verified, otherwise an exact-black fullscreen overlay.",
            switch(
                "Protect the TV when the PC is idle",
                self.settings.protection.enabled,
                context.callback(Message::ProtectionEnabledChanged),
            ),
        ));
        items.push(setting(
            "Idle timeout, in minutes",
            "Independent from the Windows screensaver.",
            text_field(
                "Idle timeout in minutes",
                "15",
                &self.settings.protection.idle_minutes.to_string(),
                context.callback(Message::IdleMinutesChanged),
            ),
        ));
        items.push(setting(
            "Ignore full-screen applications",
            "Suppress idle protection while any app is fullscreen or presenting.",
            switch(
                "Ignore full-screen applications",
                self.settings.protection.ignore_fullscreen,
                context.callback(Message::IgnoreFullscreenChanged),
            ),
        ));
        items.push(setting(
            "Ignore a manually started screensaver",
            "Suppress idle protection while a Windows .scr screensaver is running.",
            switch(
                "Ignore a manually started screensaver",
                self.settings.protection.ignore_manual_screensaver,
                context.callback(Message::IgnoreManualScreensaverChanged),
            ),
        ));
        items.push(setting(
            "Ignore video playback",
            "Suppress idle protection while an app holds a display-required power request.",
            switch(
                "Ignore video playback",
                self.settings.protection.ignore_video_wake_lock,
                context.callback(Message::IgnoreVideoWakeLockChanged),
            ),
        ));

        let mut exception_items: Vec<View> = vec![section("Application exceptions").into()];
        if self.settings.protection.exceptions.is_empty() {
            exception_items.push(dim("No application exceptions."));
        }
        for (index, exception) in self.settings.protection.exceptions.iter().enumerate() {
            let mut conditions = Vec::new();
            if exception.while_foreground {
                conditions.push("foreground");
            }
            if exception.while_fullscreen {
                conditions.push("fullscreen");
            }
            if exception.while_display_lock {
                conditions.push("requesting display lock");
            }
            let condition_text = if conditions.is_empty() {
                "always while running".to_string()
            } else {
                conditions.join(", ")
            };
            exception_items.push(split_row(
                stack_spaced(
                    2.0,
                    vec![
                        strong(exception.friendly_name.clone()).into(),
                        dim(format!("{} — {condition_text}", exception.binary)),
                    ],
                ),
                Button::new()
                    .automation_name(format!("Remove {}", exception.friendly_name))
                    .on_click(context.message(Message::RemoveException(index)))
                    .content("Remove")
                    .into(),
            ));
        }
        exception_items.push(
            Grid::new()
                .columns([GridLength::STAR, GridLength::STAR])
                .column_spacing(12.0)
                .children((
                    cell(
                        0,
                        text_field(
                            "Executable name",
                            "vlc.exe",
                            &self.exception_binary_input,
                            context.callback(Message::ExceptionBinaryChanged),
                        ),
                    ),
                    cell(
                        1,
                        text_field(
                            "Friendly name",
                            "Friendly name (optional)",
                            &self.exception_name_input,
                            context.callback(Message::ExceptionNameChanged),
                        ),
                    ),
                )),
        );
        exception_items.push(horizontal(
            16.0,
            vec![
                CheckBox::new()
                    .is_checked(self.exception_while_running)
                    .on_is_checked_changed(context.callback(Message::ExceptionWhileRunningChanged))
                    .content("While running"),
                CheckBox::new()
                    .is_checked(self.exception_while_foreground)
                    .on_is_checked_changed(context.callback(Message::ExceptionWhileForegroundChanged))
                    .content("Foreground only")
                    .into(),
                CheckBox::new()
                    .is_checked(self.exception_while_fullscreen)
                    .on_is_checked_changed(context.callback(Message::ExceptionWhileFullscreenChanged))
                    .content("Fullscreen only")
                    .into(),
                CheckBox::new()
                    .is_checked(self.exception_while_display_lock)
                    .on_is_checked_changed(context.callback(Message::ExceptionWhileDisplayLockChanged))
                    .content("Display-lock only")
                    .into(),
            ],
        ));
        exception_items.push(
            Button::new()
                .automation_name("Add exception")
                .on_click(context.message(Message::AddException))
                .content("Add exception")
                .into(),
        );
        items.push(card(stack(exception_items)));
        stack(items)
    }

    fn automation_page(&self, context: &mut ViewContext<Self>) -> View {
        let event_toggle = |key: &'static str, label: &str, enabled: bool, on_off: bool| {
            setting_row(
                TextBlock::new().text(label).into(),
                switch(
                    label,
                    enabled,
                    context.callback(move |value| {
                        if on_off {
                            Message::ToggleTurnOff(key, value)
                        } else {
                            Message::ToggleTurnOn(key, value)
                        }
                    }),
                ),
            )
        };
        let turn_on: Vec<View> = settings::TURN_ON_EVENTS
            .iter()
            .map(|(key, label)| {
                event_toggle(key, label, self.settings.automation.turn_on.contains(*key), false)
            })
            .collect();
        let turn_off: Vec<View> = settings::TURN_OFF_EVENTS
            .iter()
            .map(|(key, label)| {
                event_toggle(key, label, self.settings.automation.turn_off.contains(*key), true)
            })
            .collect();
        stack(vec![
            page_header("Automation", &self.status),
            dim(
                "Turn ON sends a Wake-on-LAN packet to every TV with a MAC address \
                 set. Turn OFF sends KEY_POWER to every TV; on most models this \
                 toggles power, so verify it actually turns the TV off rather than \
                 on before relying on it.",
            ),
            Grid::new()
                .columns([GridLength::STAR, GridLength::STAR])
                .column_spacing(16.0)
                .children((
                    cell(0, stack(std::iter::once(section("Turn ON").into()).chain(turn_on).collect())),
                    cell(
                        1,
                        stack(std::iter::once(section("Turn OFF").into()).chain(turn_off).collect()),
                    ),
                )),
        ])
    }

    fn diagnostics_page(&self, context: &mut ViewContext<Self>) -> View {
        let mut items = vec![page_header("Diagnostics", &self.status)];
        items.push(split_row(
            dim("Session log only; nothing here is written to disk yet."),
            Button::new()
                .automation_name("Clear log")
                .on_click(context.message(Message::ClearLog))
                .content("Clear")
                .into(),
        ));
        if self.log.is_empty() {
            items.push(card(dim("No events yet.")));
        } else {
            let lines: Vec<View> = self
                .log
                .iter()
                .rev()
                .map(|line| TextBlock::new().text(line.clone()).text_wrapping(TextWrapping::Wrap).into())
                .collect();
            items.push(card(stack_spaced(6.0, lines)));
        }
        stack(items)
    }

    /// Row of equal-width buttons, one per choice; the selected one uses the
    /// accent style. Used for the Settings tabs and the appearance mode.
    fn tab_choice(
        &self,
        context: &mut ViewContext<Self>,
        tabs: &[(&'static str, &'static str)],
        selected: &str,
        make: fn(&'static str) -> Message,
    ) -> View {
        let count = tabs.len();
        let cells = tabs.iter().enumerate().map(|(index, (id, label))| {
            let id = *id;
            let label = *label;
            let active = id == selected;
            let button = Button::new()
                .style(if active {
                    ButtonStyle::Accent
                } else {
                    ButtonStyle::Subtle
                })
                .automation_name(if active {
                    format!("{label}, selected")
                } else {
                    label.to_string()
                })
                .min_width(0.0)
                .height(32.0)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .horizontal_content_alignment(HorizontalAlignment::Stretch)
                .on_click(context.message(make(id)))
                .content(middle(label));
            KeyedView::new(index as u64, Border::new().grid_column(index as i32).content(button))
        });
        Border::new()
            .background(ThemeBrush::CardBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(1.0)
            .corner_radius(7.0)
            .padding(3.0)
            .content(
                Grid::new()
                    .columns(vec![GridLength::STAR; count])
                    .column_spacing(3.0)
                    .keyed_children(cells),
            )
    }

    /// The accent presets, in a card with the currently configured one
    /// outlined; same preset set as LTF MediaBox.
    fn accent_swatches(&self, context: &mut ViewContext<Self>) -> View {
        let current = settings::AppSettings::parse_accent(&self.settings.accent_color);
        let count = settings::ACCENT_PRESETS.len();
        let swatches = settings::ACCENT_PRESETS.iter().enumerate().map(|(index, (name, hex))| {
            let (r, g, b) = settings::AppSettings::parse_accent(hex).unwrap_or_default();
            let active = current == Some((r, g, b));
            let color = Color::rgb(r, g, b);
            let button = Button::new()
                .style(ButtonStyle::Subtle)
                .automation_name(if active {
                    format!("{name}, selected")
                } else {
                    (*name).to_string()
                })
                .min_width(0.0)
                .height(32.0)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .horizontal_content_alignment(HorizontalAlignment::Stretch)
                .on_click(context.message(Message::SetAccent(color)))
                .content(
                    Border::new()
                        .margin(Thickness::new(-12.0, -6.0, -12.0, -7.0))
                        .corner_radius(6.0)
                        .background(color)
                        .border_brush(ThemeBrush::PrimaryText)
                        .border_thickness(if active { 2.0 } else { 0.0 })
                        .content(View::empty()),
                )
                .tooltip(*name);
            KeyedView::new(index as u64, Border::new().grid_column(index as i32).content(button))
        });
        card(stack(vec![
            section("Accent color").into(),
            Grid::new()
                .columns(vec![GridLength::STAR; count])
                .column_spacing(8.0)
                .keyed_children(swatches)
                .into(),
        ]))
    }

    fn update_setting(&self, context: &mut ViewContext<Self>) -> View {
        let note = if self.update_note.is_empty() {
            format!("Version {}", env!("CARGO_PKG_VERSION"))
        } else {
            format!("Version {} · {}", env!("CARGO_PKG_VERSION"), self.update_note)
        };
        let action = match &self.update {
            Some(release) => Button::new()
                .style(ButtonStyle::Accent)
                .automation_name(format!("Install version {}", release.version))
                .is_enabled(!self.update_busy)
                .on_click(context.message(Message::InstallUpdate))
                .content(format!("Install {}", release.version)),
            None => Button::new()
                .automation_name("Check for updates now")
                .is_enabled(!self.update_busy)
                .on_click(context.message(Message::CheckUpdates))
                .content("Check now"),
        };
        setting("Updates", &note, action)
    }

    fn general_settings(&self, context: &mut ViewContext<Self>) -> View {
        stack(vec![
            card(stack(vec![
                section("Application").into(),
                setting(
                    "Start with Windows",
                    "Uses a scheduled task that runs at logon with administrator rights, \
                     since this application always requires them and a plain startup entry \
                     would be silently skipped.",
                    switch(
                        "Start with Windows",
                        self.settings.start_with_windows,
                        context.callback(Message::StartWithWindowsChanged),
                    ),
                ),
                setting(
                    "Start minimized",
                    "Requires minimize to tray or close to tray, otherwise the window \
                     would have no way back.",
                    switch(
                        "Start minimized",
                        self.settings.start_minimized,
                        context.callback(Message::StartMinimizedChanged),
                    ),
                ),
                setting(
                    "Minimize to tray",
                    "",
                    switch(
                        "Minimize to tray",
                        self.settings.minimize_to_tray,
                        context.callback(Message::MinimizeToTrayChanged),
                    ),
                ),
                setting(
                    "Close to tray",
                    "",
                    switch(
                        "Close to tray",
                        self.settings.close_to_tray,
                        context.callback(Message::CloseToTrayChanged),
                    ),
                ),
            ])),
            card(stack(vec![
                section("Updates").into(),
                setting(
                    "Check for updates",
                    "Look for a new version when the app starts.",
                    switch(
                        "Check for updates",
                        self.settings.check_updates,
                        context.callback(Message::CheckUpdatesChanged),
                    ),
                ),
                setting(
                    "Install updates automatically",
                    "Without asking, as soon as a new version is downloaded; this restarts \
                     the app and may show the administrator-rights prompt again.",
                    switch(
                        "Install updates automatically",
                        self.settings.auto_update,
                        context.callback(Message::AutoUpdateChanged),
                    ),
                ),
                self.update_setting(context),
            ])),
        ])
    }

    fn customization_settings(&self, context: &mut ViewContext<Self>) -> View {
        let modes = self.tab_choice(
            context,
            &[("light", "Light"), ("system", "System"), ("dark", "Dark")],
            &self.settings.theme,
            Message::SetTheme,
        );
        stack(vec![
            card(stack(vec![
                section("Appearance").into(),
                Border::new().width(260.0).content(modes),
            ])),
            self.accent_swatches(context),
        ])
    }

    fn data_settings(&self, context: &mut ViewContext<Self>) -> View {
        stack(vec![
            setting(
                "App data folder",
                "Settings, protection rules, and automation rules. Pairing tokens are kept \
                 separately, encrypted for this Windows account.",
                Button::new()
                    .automation_name("Open data folder")
                    .on_click(context.message(Message::OpenDataFolder))
                    .content("Open folder"),
            ),
            setting(
                "Reset settings",
                "Restores every preference to its default. Added TVs and their pairing are kept.",
                Button::new()
                    .automation_name("Reset settings")
                    .on_click(context.message(Message::ResetSettings))
                    .content("Reset"),
            ),
        ])
    }

    fn settings_page(&self, context: &mut ViewContext<Self>) -> View {
        let tabs = self.tab_choice(
            context,
            &[("General", "General"), ("Customization", "Customization"), ("Data", "Data")],
            self.settings_tab,
            Message::SettingsTabChanged,
        );
        let body = match self.settings_tab {
            "Customization" => self.customization_settings(context),
            "Data" => self.data_settings(context),
            _ => self.general_settings(context),
        };
        stack(vec![
            page_header("Settings", &self.status),
            Border::new().width(340.0).content(tabs),
            body,
        ])
    }
}

/// Put the downloaded version in place and start it; this one ends.
fn restart_into_update(downloaded: &std::path::Path) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, ShowWindow};
    let app = std::env::current_exe().map_err(|_| "Cannot locate the app to update it")?;
    update::install(downloaded, &app)?;
    let window = tray::window();
    unsafe { ShowWindow(window, SW_HIDE) };
    let started = std::process::Command::new(&app)
        .arg("--after-update")
        .arg(std::process::id().to_string())
        .spawn();
    if started.is_err() {
        unsafe { ShowWindow(window, SW_SHOW) };
        return Err("The update is installed. Close and start the app again to use it.".into());
    }
    let _ = tray::configure(false, false);
    std::process::exit(0);
}
