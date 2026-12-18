use crate::{
    backup, credentials, fonts, idle, ipcontrol, layout, overlay, samsung, session,
    settings::{self, AppSettings},
    startup, tray, update, window_state, wol,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_reactor::*;

// Generated: every library has the same icons, not all of them in use.
#[allow(dead_code)]
mod icon_data;
mod icons;
mod picker;
mod views;
mod widgets;

use icons::Icon;

/// Name of the app, also shown to the TV when pairing.
pub const APP_NAME: &str = "LTF Samsung Companion";
/// Title of the main window, including the version.
pub const WINDOW_TITLE: &str = concat!("LTF Samsung Companion (", env!("CARGO_PKG_VERSION"), ")");

/// Recognizes the main window of any version, whose title may differ.
pub fn is_window_title(title: &str) -> bool {
    title == APP_NAME || title.starts_with("LTF Samsung Companion (")
}

/// How often the idle-protection policy re-checks system state.
const IDLE_TICK_INTERVAL: Duration = Duration::from_secs(2);

/// The accent used until a saved preference exists; same family as the
/// discarded WPF build's periwinkle accent.
const DEFAULT_ACCENT: (u8, u8, u8) = (0x9A, 0xAE, 0xFF);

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

    /// Symbol in the chosen icon library.
    fn icon(self) -> Icon {
        match self {
            Page::Dashboard => Icon::List,
            Page::Devices => Icon::Tv,
            Page::Protection => Icon::Shield,
            Page::Automation => Icon::Tune,
            Page::Diagnostics => Icon::Test,
            Page::Settings => Icon::Settings,
        }
    }
}

/// One condition of an application exception.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Condition {
    Foreground,
    Fullscreen,
    Video,
}

impl Condition {
    pub(crate) const ALL: [Condition; 3] = [
        Condition::Foreground,
        Condition::Fullscreen,
        Condition::Video,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Condition::Foreground => "In front",
            Condition::Fullscreen => "Fullscreen",
            Condition::Video => "Video",
        }
    }

    pub(crate) fn icon(self) -> Icon {
        match self {
            Condition::Foreground => Icon::Window,
            Condition::Fullscreen => Icon::Fullscreen,
            Condition::Video => Icon::Film,
        }
    }

    pub(crate) fn description(self) -> &'static str {
        match self {
            Condition::Foreground => "The app is the active window.",
            Condition::Fullscreen => "A window of the app covers its whole screen.",
            Condition::Video => "The app keeps the display on, as players do.",
        }
    }

    pub(crate) fn get(self, exception: &settings::ProcessException) -> bool {
        match self {
            Condition::Foreground => exception.while_foreground,
            Condition::Fullscreen => exception.while_fullscreen,
            Condition::Video => exception.while_display_lock,
        }
    }

    pub(crate) fn set(self, exception: &mut settings::ProcessException, value: bool) {
        match self {
            Condition::Foreground => exception.while_foreground = value,
            Condition::Fullscreen => exception.while_fullscreen = value,
            Condition::Video => exception.while_display_lock = value,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Direction {
    TurnOn,
    TurnOff,
}

/// A manual capability probe sent to one TV. `SendKey` covers both the
/// candidate commands offered as buttons (KEY_POWER, KEY_PANNEL_POWER) and
/// anything typed into the custom-key field, since none of this is a
/// verified capability yet.
#[derive(Clone, Debug)]
pub(crate) enum DeviceAction {
    FetchInfo,
    WakeOnLan,
    SendKey(String),
    /// Asks the TV for an IP Control token; the TV shows an Allow prompt.
    PairIpControl,
    /// Reads power, brightness and input over IP Control.
    ReadState,
    /// Turns the TV on or off over IP Control.
    Power(bool),
    SetInput(String),
}

impl DeviceAction {
    fn label(&self) -> String {
        match self {
            DeviceAction::FetchInfo => "Fetch info".into(),
            DeviceAction::WakeOnLan => "Wake (WoL)".into(),
            DeviceAction::SendKey(key) => format!("Send {key}"),
            DeviceAction::PairIpControl => "Pair IP Control".into(),
            DeviceAction::ReadState => "Read state".into(),
            DeviceAction::Power(true) => "Turn on".into(),
            DeviceAction::Power(false) => "Turn off".into(),
            DeviceAction::SetInput(input) => format!("Switch to {input}"),
        }
    }
}

#[derive(Clone)]
pub enum Message {
    Nothing,
    NavSelection(Option<String>),
    Navigate(&'static str),
    PaneChanged(bool),
    WindowResized(WindowSize),
    ColorScheme(bool),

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
    /// Result of an IP Control action.
    IpControlDone(Box<IpDone>),
    /// Brightness slider moved, by device id.
    BacklightChanged(String, f64),
    /// The TV answered a brightness change: device id, value sent, result.
    BacklightSet(String, u8, Result<u8, String>),
    InputChosen(String, Option<usize>),

    ProtectionEnabledChanged(bool),
    IdleSecondsChanged(String),
    StepIdleSeconds(i64),
    AppIconsLoaded(Vec<(String, Option<Arc<[u8]>>)>),
    IgnoreFullscreenChanged(bool),
    IgnoreManualScreensaverChanged(bool),
    IgnoreVideoWakeLockChanged(bool),
    /// Protect a screen, by `idle::Screen::id`, or not.
    ProtectScreen(String, bool),
    /// Opens the exception dialog, to add one or to change the one at an index.
    OpenExceptionDialog(Option<usize>),
    ExceptionDialogClosed(ContentDialogResult),
    RunningAppsLoaded(Vec<(String, String)>),
    RunningAppChosen(Option<usize>),
    BrowseExceptionExe,
    ExceptionExePicked(Option<PathBuf>),
    ExceptionBinaryChanged(String),
    ExceptionNameChanged(String),
    ExceptionConditionChanged(Condition, bool),
    ExceptionEnabled(usize, bool),
    ExceptionCondition(usize, Condition, bool),
    RemoveException(usize),

    ToggleTurnOn(&'static str, bool),
    ToggleTurnOff(&'static str, bool),

    SettingsTabSelected(&'static str),
    SetStartWithWindows(bool),
    SetStartMinimized(bool),
    SetCloseToTray(bool),
    SetMinimizeToTray(bool),
    SetCheckUpdates(bool),
    SetAutoUpdate(bool),
    CheckUpdates,
    UpdateChecked(bool, Result<Option<update::Release>, String>),
    InstallUpdate,
    UpdateReady(Result<PathBuf, String>),

    SetTheme(&'static str),
    SetFont(&'static str),
    SetIconLibrary(&'static str),
    SetIconType(&'static str),
    SetAccent(Color),
    OpenColorPicker,
    ColorPicked(Option<Color>),
    SetTrayIcon(&'static str),
    /// Saves a changed accent, follows the taskbar and high contrast.
    AppearanceTick(Option<Color>),

    OpenDataFolder,
    ResetPreferences,
    ResetDialogClosed(ContentDialogResult),
    ExportData,
    DataPassword(String),
    DataPasswordConfirm(String),
    ExportDialogClosed(ContentDialogResult),
    ExportDone(Result<Option<PathBuf>, String>),
    ImportData,
    ImportPicked(Option<PathBuf>),
    ImportDialogClosed(ContentDialogResult),
    ImportOpened(Result<Arc<backup::Bundle>, String>),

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

/// Outcome of an IP Control action, for one TV.
#[derive(Clone)]
pub struct IpDone {
    id: String,
    label: String,
    outcome: Result<String, String>,
    /// New IP Control token, after pairing.
    token: Option<String>,
    state: Option<ipcontrol::TvState>,
}

pub struct SamsungCompanion {
    page: Page,
    pane_open: bool,
    window_width: f64,
    is_dark: bool,

    settings: AppSettings,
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
    /// Last state read over IP Control, by device id.
    tv_state: BTreeMap<String, ipcontrol::TvState>,
    /// Brightness wanted by the slider and not yet confirmed by the TV.
    backlight_target: BTreeMap<String, u8>,
    /// TVs with a brightness change on its way.
    backlight_sending: BTreeSet<String>,

    idle_seconds_input: String,
    /// Icons of the exceptions' apps, by `icon_key`; nothing when not found.
    app_icons: BTreeMap<String, Option<Arc<[u8]>>>,
    /// Open while set; holds the index of the exception being changed.
    exception_dialog: Option<Option<usize>>,
    /// The exception being written in the dialog.
    exception_form: settings::ProcessException,
    /// Apps with a window, offered in the dialog, as name and path.
    running_apps: Vec<(String, String)>,

    /// Session-only; not written to disk.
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
    /// Latest decision of idle protection, screen by screen.
    protection_state: idle::Decision,
    /// What the latest check saw, for Diagnostics.
    idle_details: String,

    _session_listener: Option<session::SessionListener>,
    pending_system_events: Arc<Mutex<Vec<session::SystemEvent>>>,
    /// True until the first successful tray setup has applied the
    /// "start minimized" preference.
    hide_at_start: bool,

    settings_tab: &'static str,
    high_contrast_color: Option<Color>,
    /// The accent was changed and is saved with the next appearance check.
    accent_changed: bool,
    /// Color the picker starts with; open while there is one.
    color_pick: Option<(u8, u8, u8)>,
    confirm_reset_preferences: bool,
    export_dialog: bool,
    import_file: Option<PathBuf>,
    data_password: String,
    data_password_confirm: String,
    update: Option<update::Release>,
    update_busy: bool,
    update_note: String,
}

fn configured_accent(settings: &AppSettings) -> Color {
    let (r, g, b) = AppSettings::parse_accent(&settings.accent_color).unwrap_or(DEFAULT_ACCENT);
    Color::rgb(r, g, b)
}

fn apply_font(id: &str) -> Result<(), String> {
    let font = fonts::find(id);
    crate::accent::set_font(font.source()?.as_deref())?;
    layout::set_text_scale(font.width);
    Ok(())
}

/// Where an exception's icon is kept: its file, or its name when the file
/// is not known.
pub(crate) fn icon_key(exception: &settings::ProcessException) -> String {
    if exception.path.is_empty() {
        exception.binary.trim().to_lowercase()
    } else {
        exception.path.to_lowercase()
    }
}

/// Icons of exceptions that are not loaded yet, as key and file or name.
fn icon_requests(
    settings: &AppSettings,
    known: &BTreeMap<String, Option<Arc<[u8]>>>,
) -> Vec<(String, String)> {
    let mut wanted: Vec<(String, String)> = Vec::new();
    for exception in &settings.protection.exceptions {
        let key = icon_key(exception);
        if !known.contains_key(&key) && !wanted.iter().any(|(known, _)| *known == key) {
            let source = if exception.path.is_empty() {
                exception.binary.trim().to_string()
            } else {
                exception.path.clone()
            };
            wanted.push((key, source));
        }
    }
    wanted
}

/// Read icons from their files; a bare name is looked up among running apps.
fn load_icons(wanted: Vec<(String, String)>) -> Vec<(String, Option<Arc<[u8]>>)> {
    wanted
        .into_iter()
        .map(|(key, source)| {
            let path = if source.contains(['\\', '/']) {
                Some(source)
            } else if source.contains(['*', '?']) {
                None
            } else {
                idle::find_process_path(&source)
            };
            let icon = path
                .and_then(|path| crate::app_icon::png(&path, 48))
                .map(Arc::from);
            (key, icon)
        })
        .collect()
}

/// One line per kind of thing the idle check looks at.
fn idle_details(snapshot: &idle::Snapshot) -> String {
    let fullscreen: Vec<String> = snapshot
        .windows
        .iter()
        .filter(|window| window.fullscreen)
        .map(|window| format!("{} on {}", window.process, window.screen))
        .collect();
    let requests = match &snapshot.requests {
        Ok(requests) if requests.is_empty() => "none".to_string(),
        Ok(requests) => requests
            .iter()
            .map(|request| {
                format!(
                    "{}{}",
                    request.process,
                    if request.video { " (video)" } else { "" }
                )
            })
            .collect::<Vec<_>>()
            .join(", "),
        Err(error) => error.clone(),
    };
    format!(
        "No input for {}s · In front: {} · Fullscreen: {} · Keeping the display on: {} · Screensaver: {}",
        snapshot.idle.as_secs(),
        snapshot
            .foreground
            .as_ref()
            .map_or("none".to_string(), |window| format!("{} on {}", window.process, window.screen)),
        if fullscreen.is_empty() {
            "none".to_string()
        } else {
            fullscreen.join(", ")
        },
        requests,
        yes_no(snapshot.screensaver),
    )
}

/// Readable name of an executable: its file name without the extension.
fn friendly_name(binary: &str) -> String {
    let name = binary.rsplit(['\\', '/']).next().unwrap_or(binary);
    let stem = name
        .strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".EXE"))
        .unwrap_or(name);
    let mut chars = stem.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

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

impl SamsungCompanion {
    fn save_settings(&mut self) {
        if !self.settings_writable {
            self.status =
                "Settings could not be loaded; the existing file was not overwritten.".into();
            return;
        }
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

    fn apply_tray(&mut self) {
        match tray::configure(self.settings.close_to_tray, self.settings.minimize_to_tray) {
            Ok(()) => self.save_settings(),
            Err(error) => self.status = error,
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
        self.idle_details = idle_details(&snapshot);
        // Input removed the overlay by itself; the state follows it.
        if self.overlay.as_ref().is_some_and(overlay::Overlay::take_dismissed) {
            if std::mem::take(&mut self.previewing) {
                self.push_log("Protection preview ended by user input".into());
            }
            if std::mem::take(&mut self.protecting) {
                self.push_log("Protection ended by user activity".into());
            }
        }
        let decision = idle::decide(&self.settings.protection, &snapshot);
        let covered = decision.covered();
        self.protection_state = decision;

        let idle_now = !covered.is_empty();
        if idle_now && !self.user_idle {
            self.user_idle = true;
            self.fire_automation(Direction::TurnOff, "idle", "the PC became idle", context);
        } else if !idle_now && self.user_idle {
            self.user_idle = false;
            self.fire_automation(Direction::TurnOn, "activity", "the PC became active again", context);
        }

        if !self.previewing
            && let Some(overlay) = &self.overlay
        {
            if self.settings.protection.enabled && idle_now {
                // Also follows screens that start or stop playing meanwhile.
                overlay.cover(covered);
                if !self.protecting {
                    self.protecting = true;
                    self.push_log("Protection engaged: PC idle".into());
                }
            } else if self.protecting {
                overlay.hide();
                self.protecting = false;
                self.push_log("Protection disengaged".into());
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
    ///
    /// With IP Control paired, the TV gets an explicit power on or off.
    /// Without it, turning on uses Wake-on-LAN and turning off sends
    /// `KEY_POWER`, a toggle, only when the TV reports that it is on.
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
            let ip_token = self.credentials.ip_tokens.get(&device.id).cloned();
            let key_token = self.credentials.tokens.get(&device.id).cloned();
            let on = matches!(direction, Direction::TurnOn);
            if ip_token.is_none() && on && device.mac.trim().is_empty() {
                continue;
            }
            context.spawn_background(move |_| {
                let label = if on { "Automation: turn on" } else { "Automation: turn off" };
                let mut new_key_token = None;
                let outcome = automation_power(&device, ip_token.as_deref(), key_token.as_deref(), on, &mut new_key_token);
                Message::TestDeviceResult(device_id, label.into(), outcome, new_key_token)
            });
        }
    }

    /// Starts an IP Control action in the background. Returns false for
    /// actions that do not use IP Control, or when the TV is not paired.
    fn start_ip_action(
        &mut self,
        device: &settings::Device,
        action: &DeviceAction,
        context: &ComponentContext<Self>,
    ) -> bool {
        let pairing = matches!(action, DeviceAction::PairIpControl);
        let uses_ip = pairing
            || matches!(
                action,
                DeviceAction::ReadState | DeviceAction::Power(_) | DeviceAction::SetInput(_)
            );
        let token = self.credentials.ip_tokens.get(&device.id).cloned();
        if !uses_ip || (token.is_none() && !pairing) {
            return false;
        }
        let token = token.unwrap_or_default();
        self.device_busy.insert(device.id.clone());
        let address = device.address.clone();
        let id = device.id.clone();
        let label = action.label();
        let action = action.clone();
        context.spawn_background(move |_| {
            let mut done = IpDone {
                id,
                label,
                outcome: Ok(String::new()),
                token: None,
                state: None,
            };
            let read = |token: &str| ipcontrol::read_state(&address, token).ok();
            done.outcome = match action {
                DeviceAction::PairIpControl => ipcontrol::pair(&address).map(|token| {
                    done.state = read(&token);
                    done.token = Some(token);
                    "Paired".to_string()
                }),
                DeviceAction::ReadState => ipcontrol::read_state(&address, &token).map(|state| {
                    let text = describe_state(&state);
                    done.state = Some(state);
                    text
                }),
                DeviceAction::Power(on) => ipcontrol::set_power(&address, &token, on).map(|()| {
                    // The TV takes a moment to report the new state.
                    std::thread::sleep(Duration::from_secs(3));
                    done.state = read(&token);
                    if on { "Turned on" } else { "Turned off" }.to_string()
                }),
                DeviceAction::SetInput(input) => ipcontrol::set_input(&address, &token, &input).map(|()| {
                    done.state = read(&token);
                    format!("Switched to {input}")
                }),
                _ => Err("Not an IP Control action".into()),
            };
            Message::IpControlDone(Box::new(done))
        });
        true
    }

    fn send_backlight(&mut self, id: &str, value: u8, context: &ComponentContext<Self>) {
        let (Some(device), Some(token)) = (
            self.device_by_id(id).cloned(),
            self.credentials.ip_tokens.get(id).cloned(),
        ) else {
            return;
        };
        self.backlight_sending.insert(id.to_string());
        let id = id.to_string();
        context.spawn_background(move |_| {
            let result = ipcontrol::set_backlight(&device.address, &token, value);
            Message::BacklightSet(id, value, result)
        });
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
        let loaded = settings::load();
        let settings_writable = loaded.is_ok();
        let settings_error = loaded.as_ref().err().cloned();
        let mut settings = loaded.unwrap_or_default();
        settings.start_with_windows = startup::is_enabled();
        let font_error = apply_font(&settings.font).err();
        set_font_previews(fonts::previews());
        icons::select(&settings.icon_pack, &settings.icon_type);
        let high_contrast_color = crate::accent::high_contrast_color();
        let accent_error = crate::accent::set_accent(
            high_contrast_color.unwrap_or_else(|| configured_accent(&settings)),
        )
        .err();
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
        let wanted = icon_requests(&settings, &BTreeMap::new());
        context.spawn_background(move |_| Message::AppIconsLoaded(load_icons(wanted)));
        context.spawn_background(|_| {
            std::thread::sleep(Duration::from_secs(3));
            Message::AppearanceTick(crate::accent::high_contrast_color())
        });
        let minimized = settings.start_minimized;
        if minimized {
            start_minimized();
        }
        context.spawn_background(move |_| {
            std::thread::sleep(if minimized {
                Duration::from_millis(300)
            } else {
                Duration::from_millis(1500)
            });
            Message::InitializeTray
        });
        if settings.check_updates {
            // After the start, so it never slows it down.
            context.spawn_background(|_| {
                std::thread::sleep(Duration::from_secs(5));
                Message::UpdateChecked(false, update::check())
            });
        }
        let idle_seconds_input = settings.protection.idle_seconds().to_string();
        let protection_state = idle::decide(&settings.protection, &idle::snapshot());
        Self {
            page: Page::Dashboard,
            pane_open: false,
            window_width: 960.0,
            is_dark: true,
            settings,
            settings_writable,
            credentials,
            status: settings_error
                .or(font_error)
                .or(accent_error)
                .unwrap_or_default(),
            device_form_open: false,
            editing_device: None,
            device_name_input: String::new(),
            device_address_input: String::new(),
            device_mac_input: String::new(),
            device_validation_message: String::new(),
            device_busy: BTreeSet::new(),
            device_status: BTreeMap::new(),
            custom_key_inputs: BTreeMap::new(),
            tv_state: BTreeMap::new(),
            backlight_target: BTreeMap::new(),
            backlight_sending: BTreeSet::new(),
            idle_seconds_input,
            app_icons: BTreeMap::new(),
            exception_dialog: None,
            exception_form: settings::ProcessException::default(),
            running_apps: Vec::new(),
            log: Vec::new(),
            overlay,
            protecting: false,
            previewing: false,
            user_idle: false,
            tick_pending: true,
            protection_state,
            idle_details: String::new(),
            _session_listener: session_listener,
            pending_system_events,
            hide_at_start: minimized,
            settings_tab: "General",
            high_contrast_color,
            accent_changed: false,
            color_pick: None,
            confirm_reset_preferences: false,
            export_dialog: false,
            import_file: None,
            data_password: String::new(),
            data_password_confirm: String::new(),
            update: None,
            update_busy: false,
            update_note: String::new(),
        }
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        match message {
            Message::Nothing => {}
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
            Message::WindowResized(size) => self.window_width = size.width,
            Message::ColorScheme(dark) => self.is_dark = dark,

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
                self.credentials.ip_tokens.remove(&id);
                self.tv_state.remove(&id);
                self.backlight_target.remove(&id);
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
                if self.start_ip_action(&device, &action, context) {
                    return;
                }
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
                                            if info.token_auth_support() {
                                                "supported"
                                            } else {
                                                "not supported"
                                            }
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
                            _ => (Err("Handled over IP Control".into()), None),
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

            Message::IpControlDone(done) => {
                let IpDone { id, label, outcome, token, state } = *done;
                self.device_busy.remove(&id);
                if let Some(token) = token {
                    self.credentials.ip_tokens.insert(id.clone(), token);
                    self.save_credentials();
                }
                if let Some(state) = state {
                    self.tv_state.insert(id.clone(), state);
                }
                let device_name = self
                    .device_by_id(&id)
                    .map_or_else(|| "TV".to_string(), |device| device.name.clone());
                let text = match outcome {
                    Ok(text) | Err(text) => text,
                };
                self.device_status.insert(id, text.clone());
                self.push_log(format!("{device_name}: {label} — {text}"));
            }
            Message::BacklightChanged(id, value) => {
                let value = value.round().clamp(0.0, f64::from(ipcontrol::BACKLIGHT_MAX)) as u8;
                let shown = self
                    .backlight_target
                    .get(&id)
                    .copied()
                    .or_else(|| self.tv_state.get(&id).and_then(|state| state.backlight));
                // The slider also reports the value it was given when drawn.
                if shown == Some(value) {
                    return;
                }
                self.backlight_target.insert(id.clone(), value);
                if !self.backlight_sending.contains(&id) {
                    self.send_backlight(&id, value, context);
                }
            }
            Message::BacklightSet(id, sent, result) => {
                self.backlight_sending.remove(&id);
                match result {
                    Ok(value) => {
                        self.tv_state.entry(id.clone()).or_default().backlight = Some(value);
                        match self.backlight_target.get(&id).copied() {
                            Some(target) if target != sent => self.send_backlight(&id, target, context),
                            _ => {
                                self.backlight_target.remove(&id);
                            }
                        }
                    }
                    Err(error) => {
                        self.backlight_target.remove(&id);
                        let name = self
                            .device_by_id(&id)
                            .map_or_else(|| "TV".to_string(), |device| device.name.clone());
                        self.device_status.insert(id, error.clone());
                        self.push_log(format!("{name}: brightness — {error}"));
                    }
                }
            }
            Message::InputChosen(id, index) => {
                let Some(input) = index.and_then(|index| ipcontrol::INPUTS.get(index)) else {
                    return;
                };
                let current = self.tv_state.get(&id).and_then(|state| state.input.clone());
                if current.as_deref() == Some(*input) {
                    return;
                }
                if let Some(device) = self.device_by_id(&id).cloned() {
                    self.start_ip_action(&device, &DeviceAction::SetInput((*input).to_string()), context);
                }
            }

            Message::ProtectionEnabledChanged(value) => {
                self.settings.protection.enabled = value;
                self.save_settings();
            }
            Message::IdleSecondsChanged(value) => {
                if let Ok(seconds) = value.trim().parse::<u32>()
                    && settings::IDLE_SECONDS.contains(&seconds)
                    && self.settings.protection.idle_seconds != Some(seconds)
                {
                    self.settings.protection.idle_seconds = Some(seconds);
                    self.save_settings();
                }
                self.idle_seconds_input = value;
            }
            Message::StepIdleSeconds(step) => {
                let current = self
                    .idle_seconds_input
                    .trim()
                    .parse::<i64>()
                    .unwrap_or(i64::from(self.settings.protection.idle_seconds()));
                let seconds = current.saturating_add(step).clamp(
                    i64::from(*settings::IDLE_SECONDS.start()),
                    i64::from(*settings::IDLE_SECONDS.end()),
                ) as u32;
                self.idle_seconds_input = seconds.to_string();
                self.settings.protection.idle_seconds = Some(seconds);
                self.save_settings();
            }
            Message::AppIconsLoaded(icons) => self.app_icons.extend(icons),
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
            Message::OpenExceptionDialog(index) => {
                self.exception_form = index
                    .and_then(|index| self.settings.protection.exceptions.get(index))
                    .cloned()
                    .unwrap_or_default();
                self.exception_dialog = Some(index);
                context.spawn_background(|_| Message::RunningAppsLoaded(idle::windowed_apps()));
            }
            Message::ExceptionDialogClosed(result) => {
                // Reported once per way of closing; only the first counts.
                let Some(index) = self.exception_dialog.take() else {
                    return;
                };
                let mut exception = std::mem::take(&mut self.exception_form);
                exception.binary = exception.binary.trim().to_string();
                exception.friendly_name = exception.friendly_name.trim().to_string();
                if result != ContentDialogResult::Primary || exception.binary.is_empty() {
                    return;
                }
                if exception.friendly_name.is_empty() {
                    exception.friendly_name = friendly_name(&exception.binary);
                }
                exception.while_running = true;
                let exceptions = &mut self.settings.protection.exceptions;
                match index.filter(|index| *index < exceptions.len()) {
                    Some(index) => exceptions[index] = exception,
                    None => exceptions.push(exception),
                }
                self.save_settings();
                let wanted = icon_requests(&self.settings, &self.app_icons);
                if !wanted.is_empty() {
                    context.spawn_background(move |_| Message::AppIconsLoaded(load_icons(wanted)));
                }
            }
            Message::RunningAppsLoaded(apps) => self.running_apps = apps,
            Message::RunningAppChosen(index) => {
                if let Some((name, path)) = index.and_then(|index| self.running_apps.get(index)) {
                    self.exception_form.binary.clone_from(name);
                    self.exception_form.path.clone_from(path);
                    self.exception_form.friendly_name = friendly_name(name);
                }
            }
            Message::BrowseExceptionExe => {
                context.spawn_background(|_| {
                    Message::ExceptionExePicked(
                        rfd::FileDialog::new()
                            .set_title("Choose an application")
                            .add_filter("Applications", &["exe"])
                            .pick_file(),
                    )
                });
            }
            Message::ExceptionExePicked(file) => {
                if let Some(file) = file
                    && let Some(name) = file.file_name()
                {
                    let name = name.to_string_lossy().into_owned();
                    self.exception_form.friendly_name = friendly_name(&name);
                    self.exception_form.binary = name;
                    self.exception_form.path = file.display().to_string();
                }
            }
            Message::ProtectScreen(id, value) => {
                let chosen = &mut self.settings.protection.screens;
                // Empty means all: list them before taking one out.
                if chosen.is_empty() {
                    chosen.extend(
                        self.protection_state
                            .screens
                            .iter()
                            .map(|state| state.screen.id.clone()),
                    );
                }
                chosen.retain(|known| *known != id);
                if value {
                    chosen.push(id);
                }
                if self
                    .protection_state
                    .screens
                    .iter()
                    .all(|state| chosen.contains(&state.screen.id))
                {
                    chosen.clear();
                }
                self.save_settings();
                self.protection_state =
                    idle::decide(&self.settings.protection, &idle::snapshot());
            }
            Message::ExceptionBinaryChanged(value) => {
                if value != self.exception_form.binary {
                    // A typed name no longer belongs to the chosen file.
                    self.exception_form.path.clear();
                    self.exception_form.binary = value;
                }
            }
            Message::ExceptionNameChanged(value) => self.exception_form.friendly_name = value,
            Message::ExceptionConditionChanged(condition, value) => {
                condition.set(&mut self.exception_form, value);
            }
            Message::ExceptionEnabled(index, value) => {
                if let Some(exception) = self.settings.protection.exceptions.get_mut(index)
                    && exception.enabled != value
                {
                    exception.enabled = value;
                    self.save_settings();
                }
            }
            Message::ExceptionCondition(index, condition, value) => {
                if let Some(exception) = self.settings.protection.exceptions.get_mut(index) {
                    condition.set(exception, value);
                    self.save_settings();
                }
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

            Message::SettingsTabSelected(tab) => {
                if self.settings_tab != tab {
                    self.settings_tab = tab;
                    self.status.clear();
                }
            }
            Message::SetStartWithWindows(value) => {
                if self.settings.start_with_windows != value {
                    match startup::set_enabled(value) {
                        Ok(()) => {
                            self.settings.start_with_windows = value;
                            self.save_settings();
                        }
                        Err(error) => self.status = error,
                    }
                }
            }
            Message::SetStartMinimized(value) => {
                if self.settings.start_minimized != value {
                    self.settings.start_minimized = value;
                    self.save_settings();
                }
            }
            Message::SetCloseToTray(value) => {
                if self.settings.close_to_tray != value {
                    self.settings.close_to_tray = value;
                    self.apply_tray();
                }
            }
            Message::SetMinimizeToTray(value) => {
                if self.settings.minimize_to_tray != value {
                    self.settings.minimize_to_tray = value;
                    self.apply_tray();
                }
            }
            Message::SetCheckUpdates(value) => {
                if self.settings.check_updates != value {
                    self.settings.check_updates = value;
                    self.save_settings();
                }
            }
            Message::SetAutoUpdate(value) => {
                if self.settings.auto_update != value {
                    self.settings.auto_update = value;
                    self.save_settings();
                }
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
                                "{APP_NAME} {version} is available: install it in Settings, General"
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

            Message::SetTheme(theme) => {
                if AppSettings::is_valid_theme(theme) && self.settings.theme != theme {
                    self.settings.theme = theme.into();
                    self.save_settings();
                }
            }
            Message::SetFont(font) => {
                if self.settings.font != font {
                    match apply_font(font) {
                        Ok(()) => {
                            self.settings.font = font.into();
                            self.save_settings();
                        }
                        Err(error) => self.status = error,
                    }
                }
            }
            Message::SetIconLibrary(library) => {
                if self.settings.icon_pack != library {
                    self.settings.icon_pack = library.into();
                    icons::select(library, &self.settings.icon_type);
                    self.save_settings();
                }
            }
            Message::SetIconType(kind) => {
                if self.settings.icon_type != kind && icons::has_both_types(&self.settings.icon_pack)
                {
                    self.settings.icon_type = kind.into();
                    icons::select(&self.settings.icon_pack, kind);
                    self.save_settings();
                }
            }
            Message::SetAccent(color) => {
                let value = format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b);
                if self.settings.accent_color != value {
                    self.settings.accent_color = value;
                    self.accent_changed = true;
                    if let Err(error) = crate::accent::set_accent(
                        self.high_contrast_color
                            .unwrap_or(Color::rgb(color.r, color.g, color.b)),
                    ) {
                        self.status = error;
                    }
                }
            }
            Message::OpenColorPicker => {
                self.color_pick = Some(
                    AppSettings::parse_accent(&self.settings.accent_color).unwrap_or(DEFAULT_ACCENT),
                );
            }
            Message::ColorPicked(color) => {
                self.color_pick = None;
                if let Some(color) = color {
                    self.update(Message::SetAccent(color), context);
                }
            }
            Message::SetTrayIcon(icon) => {
                if self.settings.tray_icon != icon {
                    self.settings.tray_icon = icon.into();
                    tray::set_icon(icon);
                    self.save_settings();
                }
            }
            Message::AppearanceTick(high_contrast) => {
                if std::mem::take(&mut self.accent_changed) {
                    self.save_settings();
                }
                // The taskbar may have changed between light and dark.
                tray::set_icon(&self.settings.tray_icon);
                if high_contrast != self.high_contrast_color {
                    self.high_contrast_color = high_contrast;
                    if let Err(error) = crate::accent::set_accent(
                        high_contrast.unwrap_or_else(|| configured_accent(&self.settings)),
                    ) {
                        self.status = error;
                    }
                }
                context.spawn_background(|_| {
                    std::thread::sleep(Duration::from_secs(3));
                    Message::AppearanceTick(crate::accent::high_contrast_color())
                });
            }

            Message::OpenDataFolder => {
                self.status = match data_folder().and_then(|path| {
                    std::fs::create_dir_all(&path)
                        .map_err(|_| "Cannot create settings folder".to_owned())?;
                    open::that(path).map_err(|_| "Cannot open settings folder".to_owned())
                }) {
                    Ok(()) => "Settings folder opened".into(),
                    Err(error) => error,
                };
            }
            Message::ResetPreferences => self.confirm_reset_preferences = true,
            Message::ResetDialogClosed(result) => {
                self.confirm_reset_preferences = false;
                if result != ContentDialogResult::Primary {
                    return;
                }
                // The TVs are data rather than preferences, like their tokens.
                let devices = std::mem::take(&mut self.settings.devices);
                self.settings = AppSettings {
                    devices,
                    ..AppSettings::default()
                };
                icons::select(&self.settings.icon_pack, &self.settings.icon_type);
                if let Err(error) = apply_font(&self.settings.font) {
                    self.status = error;
                    return;
                }
                if let Err(error) = crate::accent::set_accent(
                    self.high_contrast_color
                        .unwrap_or_else(|| configured_accent(&self.settings)),
                ) {
                    self.status = error;
                    return;
                }
                tray::set_icon(&self.settings.tray_icon);
                if let Err(error) = startup::set_enabled(false) {
                    self.status = error;
                    return;
                }
                if let Err(error) = tray::configure(false, false) {
                    self.status = error;
                    return;
                }
                self.status = match settings::save(&self.settings) {
                    Ok(()) => {
                        self.settings_writable = true;
                        "Preferences restored to defaults".into()
                    }
                    Err(error) => error,
                };
            }
            Message::ExportData => {
                self.data_password.clear();
                self.data_password_confirm.clear();
                self.export_dialog = true;
            }
            Message::DataPassword(value) => self.data_password = value,
            Message::DataPasswordConfirm(value) => self.data_password_confirm = value,
            Message::ExportDialogClosed(result) => {
                self.export_dialog = false;
                let password = std::mem::take(&mut self.data_password);
                self.data_password_confirm.clear();
                if result != ContentDialogResult::Primary || password.is_empty() {
                    return;
                }
                self.status = "Exporting user data…".into();
                context.spawn_background(move |_| Message::ExportDone(export_user_data(&password)));
            }
            Message::ExportDone(result) => {
                self.status = match result {
                    Ok(Some(path)) => format!("User data exported to {}", path.display()),
                    Ok(None) => String::new(),
                    Err(error) => error,
                };
            }
            Message::ImportData => {
                context.spawn_background(|_| {
                    Message::ImportPicked(
                        rfd::FileDialog::new()
                            .set_title("Import user data")
                            .add_filter("LTF Samsung Companion export", &[backup::EXTENSION])
                            .pick_file(),
                    )
                });
            }
            Message::ImportPicked(file) => {
                if file.is_some() {
                    self.data_password.clear();
                    self.import_file = file;
                }
            }
            Message::ImportDialogClosed(result) => {
                let file = self.import_file.take();
                let password = std::mem::take(&mut self.data_password);
                let Some(file) = file.filter(|_| result == ContentDialogResult::Primary) else {
                    return;
                };
                self.status = "Opening the export…".into();
                context.spawn_background(move |_| {
                    Message::ImportOpened(
                        std::fs::read(&file)
                            .map_err(|_| "Cannot read the file".to_owned())
                            .and_then(|data| backup::open(&data, &password))
                            .map(Arc::new),
                    )
                });
            }
            Message::ImportOpened(result) => {
                if let Err(error) = result.and_then(|bundle| finish_import(&bundle)) {
                    self.status = error;
                }
            }

            Message::ClearLog => self.log.clear(),

            Message::Tick => {
                self.tick_pending = false;
                self.run_idle_check(context);
                self.schedule_tick(context);
            }
            Message::AppStarted => {
                for device in self.settings.devices.clone() {
                    self.start_ip_action(&device, &DeviceAction::ReadState, context);
                }
                self.fire_automation(Direction::TurnOn, "startup", "Windows started", context);
                self.fire_automation(Direction::TurnOn, "login", "the user logged in", context);
            }
            Message::InitializeTray => {
                window_state::watch();
                tray::set_icon(&self.settings.tray_icon);
                if !self.settings.close_to_tray && !self.settings.minimize_to_tray {
                    return;
                }
                match tray::configure(self.settings.close_to_tray, self.settings.minimize_to_tray)
                {
                    Ok(()) => {
                        // An earlier attempt may have failed.
                        if self.status.contains("tray") {
                            self.status.clear();
                        }
                        if std::mem::take(&mut self.hide_at_start) {
                            tray::hide_minimized();
                        }
                    }
                    Err(error) => {
                        self.status = error;
                        // The taskbar may not be ready yet right after signing in.
                        context.spawn_background(|_| {
                            std::thread::sleep(Duration::from_secs(5));
                            Message::InitializeTray
                        });
                    }
                }
            }
            Message::PreviewProtection(start) => {
                self.previewing = start;
                if let Some(overlay) = &self.overlay {
                    if start {
                        let mut areas = self.protection_state.chosen();
                        if areas.is_empty() {
                            areas = idle::screens().into_iter().map(|screen| screen.area).collect();
                        }
                        overlay.cover(areas);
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
        context.on_window_size(context.callback(Message::WindowResized));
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
        context.on_color_scheme(
            context.callback(|scheme| Message::ColorScheme(scheme == ColorScheme::Dark)),
        );

        let items = Page::MENU.into_iter().map(|page| {
            KeyedView::new(
                page.tag(),
                NavigationViewItem::new()
                    .tag(page.tag())
                    .is_selected(self.page == page)
                    .slots([
                        SlotView::new(NavigationViewItemSlot::Content, page.tag()),
                        SlotView::new(NavigationViewItemSlot::Icon, page.icon().view()),
                    ]),
            )
        });

        let content = ScrollViewer::new()
            .automation_id(format!("scroll-{}", self.page.tag()))
            .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .content(
                // Transparent instead of empty, so clicks on free space register.
                Border::new()
                    .background(Color::transparent())
                    .padding(Thickness::new(
                        layout::CONTENT_PADDING,
                        24.0,
                        layout::CONTENT_PADDING,
                        28.0,
                    ))
                    .content(self.page_view(context)),
            );

        let settings_active = self.page == Page::Settings;
        let footer = Button::new()
            .style(ButtonStyle::Subtle)
            .automation_name(Page::Settings.tag())
            .width(if self.pane_open {
                layout::OPEN_NAVIGATION_WIDTH - 8.0
            } else {
                layout::CLOSED_NAVIGATION_WIDTH - 8.0
            })
            .height(36.0)
            .margin(Thickness::new(4.0, 2.0, 4.0, 4.0))
            .horizontal_alignment(HorizontalAlignment::Left)
            .horizontal_content_alignment(HorizontalAlignment::Left)
            .on_click(context.message(Message::Navigate(Page::Settings.tag())))
            .content(widgets::padded(
                0.0,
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
                        .content(widgets::small_icon(Icon::Settings)),
                    widgets::middle(if self.pane_open { "Settings" } else { "" }),
                )),
            ));

        let navigation = NavigationView::new()
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .open_pane_length(layout::OPEN_NAVIGATION_WIDTH)
            .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
            .is_settings_visible(false)
            .always_show_header(false)
            .is_pane_open(self.pane_open)
            .on_is_pane_open_changed(context.callback(Message::PaneChanged))
            .on_selected_tag_changed(context.callback(Message::NavSelection))
            .slots([
                SlotView::collection(NavigationViewSlot::MenuItems, items),
                SlotView::new(NavigationViewSlot::PaneFooter, footer),
                SlotView::new(NavigationViewSlot::Content, content),
            ]);
        let mut layers = vec![navigation];
        layers.extend(self.dialogs(context));
        Grid::new().keyed_children(
            layers
                .into_iter()
                .enumerate()
                // Keyed by font, which applies to new controls only.
                .map(|(index, layer)| {
                    KeyedView::new(format!("{index}-{}", self.settings.font), layer)
                }),
        )
    }
}

/// Folder with the settings, the TVs, and the pairing tokens.
fn data_folder() -> Result<PathBuf, String> {
    settings::config_path().and_then(|path| {
        path.parent()
            .map(std::path::Path::to_path_buf)
            .ok_or_else(|| "Cannot locate the app data folder".into())
    })
}

/// Ask where to save, then write everything the app keeps, encrypted.
fn export_user_data(password: &str) -> Result<Option<PathBuf>, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("Export user data")
        .add_filter("LTF Samsung Companion export", &[backup::EXTENSION])
        .set_file_name(format!("LTF Samsung Companion user data.{}", backup::EXTENSION))
        .save_file()
    else {
        return Ok(None);
    };
    let keys = credentials::path()
        .and_then(|path| credentials::load_from(&path))?
        .unwrap_or_default();
    let data = backup::seal(&backup::collect(&data_folder()?, keys)?, password)?;
    std::fs::write(&path, data).map_err(|_| "Cannot write the export file")?;
    Ok(Some(path))
}

/// Put the downloaded version in place and start it; this one ends. The app
/// runs elevated, so the new copy starts elevated too, without a prompt.
fn restart_into_update(downloaded: &std::path::Path) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, ShowWindow};
    let app = std::env::current_exe().map_err(|_| "Cannot locate the app to update it")?;
    update::install(downloaded, &app)?;
    let window = tray::main_window();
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

/// Replace the app data with an import and start the app again, so nothing
/// of this session writes over it.
fn finish_import(bundle: &backup::Bundle) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, ShowWindow};
    let folder = data_folder()?;
    let app = std::env::current_exe().map_err(|_| "Cannot locate the app to restart it")?;
    let window = tray::main_window();
    // Hidden first: the window would otherwise save its own placement.
    unsafe { ShowWindow(window, SW_HIDE) };
    if let Err(error) = backup::restore(bundle, &folder) {
        unsafe { ShowWindow(window, SW_SHOW) };
        return Err(format!("Import incomplete: {error}"));
    }
    let started = std::process::Command::new(app)
        .arg("--after-import")
        .arg(std::process::id().to_string())
        .spawn();
    if started.is_err() {
        unsafe { ShowWindow(window, SW_SHOW) };
        return Err("User data imported. Close and start the app again to use it.".into());
    }
    let _ = tray::configure(false, false);
    std::process::exit(0);
}
/// One line for the device card and the log.
fn describe_state(state: &ipcontrol::TvState) -> String {
    match state.power_on {
        Some(false) => "Standby".into(),
        None => "Unknown".into(),
        Some(true) => {
            let mut parts = vec!["On".to_string()];
            if let Some(input) = &state.input {
                parts.push(input.clone());
            }
            if let Some(value) = state.backlight {
                parts.push(format!("brightness {value}"));
            }
            parts.join(" · ")
        }
    }
}

/// Turns one TV on or off for an automation trigger; see `fire_automation`.
fn automation_power(
    device: &settings::Device,
    ip_token: Option<&str>,
    key_token: Option<&str>,
    on: bool,
    new_key_token: &mut Option<String>,
) -> Result<String, String> {
    let has_mac = !device.mac.trim().is_empty();
    if let Some(token) = ip_token {
        match ipcontrol::set_power(&device.address, token, on) {
            Ok(()) => return Ok(if on { "Turned on" } else { "Turned off" }.into()),
            Err(error) if !on || !has_mac => return Err(error),
            // Deep standby can stop the TV answering; try Wake-on-LAN.
            Err(_) => {}
        }
    }
    if on {
        return wol::wake(&device.mac).map(|()| "Magic packet sent".to_string());
    }
    let info = samsung::fetch_info(&device.address, Duration::from_secs(4))?;
    if info.power_state() != Some("on") {
        return Ok("Already off".into());
    }
    let result = samsung::send_key(&device.address, key_token, "KEY_POWER", APP_NAME, Duration::from_secs(5))?;
    *new_key_token = result.new_token;
    Ok("Sent KEY_POWER".into())
}
