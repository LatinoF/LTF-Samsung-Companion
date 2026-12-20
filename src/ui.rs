use crate::{
    automation, service,
    backup, credentials, fonts, hotkeys, idle, presets, ipcontrol, layout, overlay, picture_off, samsung, session,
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
            Page::Automation => "Automations",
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
            Condition::Foreground => "A window of the app is on top of its screen, even with the focus on another screen.",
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

/// An action on one TV, run in the background.
#[derive(Clone, Debug)]
pub(crate) enum DeviceAction {
    /// Asks the TV for an IP Control token; the TV shows an Allow prompt.
    PairIpControl,
    /// Reads power, brightness and input.
    ReadState,
    /// Turns the TV off when it is on, on otherwise, with Wake-on-LAN as
    /// the fallback when it does not answer.
    TogglePower,
    SetInput(String),
}

impl DeviceAction {
    fn label(&self) -> String {
        match self {
            DeviceAction::PairIpControl => "Pair".into(),
            DeviceAction::ReadState => "Read state".into(),
            DeviceAction::TogglePower => "Power".into(),
            DeviceAction::SetInput(input) => format!("Switch to {input}"),
        }
    }
}

/// Something a delete button removes, waiting for the user to confirm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Removal {
    Exception(usize),
    Preset(usize),
    Log,
}

#[derive(Clone)]
pub enum Message {
    Nothing,
    NavSelection(Option<String>),
    Navigate(&'static str),
    PaneChanged(bool),
    WindowResized(WindowSize),
    ColorScheme(bool),

    /// Opens the TV dialog, to add one or to change the one with this id.
    OpenDeviceDialog(Option<String>),
    DeviceDialogClosed(ContentDialogResult),
    DeviceNameChanged(String),
    DeviceAddressChanged(String),
    DeviceMacChanged(String),
    ScanForTvs,
    TvsFound(Vec<samsung::FoundTv>),
    FoundTvChosen(Option<usize>),
    /// Asks the TV at the typed address for its name, model and MAC.
    DetectTv,
    TvDetected(String, Result<samsung::FoundTv, String>),
    AskRemoveDevice(String),
    RemoveDialogClosed(ContentDialogResult),
    /// Asks before something is deleted; the answer comes as `RemoveItemClosed`.
    AskRemove(Removal),
    RemoveItemClosed(ContentDialogResult),
    TestDevice(String, DeviceAction),
    /// Result of an automation action: device id, label, outcome and a new
    /// remote-control token.
    /// An automation ran, or nothing was enabled for its event.
    AutomationFired(Option<automation::Fired>),
    /// Install or remove the Windows service.
    ToggleService(bool),
    PictureRead(String, Result<ipcontrol::Picture, String>),
    /// A value picked in a picture list, by field.
    PictureChosen(String, &'static str, Option<usize>),
    /// A picture slider moved, by field.
    PictureLevelChanged(String, &'static str, f64),
    /// The TV's answer to a picture change: field, value sent, result.
    PictureSet(String, &'static str, serde_json::Value, Result<serde_json::Value, String>),
    /// What a service change did, if anything, and its state now.
    ServiceChanged(Option<Result<String, String>>, service::State),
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
    OpenScreensDialog,
    ScreensDialogClosed,
    /// "overlay" or "picture_off".
    ProtectionDarkenChanged(&'static str),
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

    OpenPresetDialog(Option<usize>),
    PresetDialogClosed(ContentDialogResult),
    AutomationTabSelected(&'static str),
    PresetNameChanged(String),
    PresetDeviceChosen(Option<usize>),
    DashboardDeviceChosen(Option<usize>),
    /// The window went to the tray (false) or is about to show again (true).
    WindowVisible(bool),
    PresetToggleChosen(Option<usize>),
    PresetTicked(&'static str, bool),
    PresetValueChosen(&'static str, serde_json::Value),
    PresetLevelChanged(&'static str, f64),
    /// Fills every setting of the editor with what the TV has now.
    PresetReadTv,
    /// TV id, whether ticked settings take the values too, and what was read.
    PresetTvRead(String, bool, ipcontrol::TvState, Option<ipcontrol::Picture>),
    RecordShortcut,
    ShortcutRecorded(Option<settings::Hotkey>),
    ClearShortcut,
    PresetEnabled(usize, bool),
    RemovePreset(usize),
    RunPreset(String),
    PresetDone(Box<presets::Outcome>),
    HotkeyEvent(Option<hotkeys::Event>),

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
    /// New remote-control token, when a key was sent.
    key_token: Option<String>,
    state: Option<ipcontrol::TvState>,
    /// Background refresh: nothing is logged.
    quiet: bool,
}

pub struct SamsungCompanion {
    page: Page,
    pane_open: bool,
    window_width: f64,
    window_height: f64,
    is_dark: bool,

    settings: AppSettings,
    settings_writable: bool,
    credentials: credentials::Credentials,
    status: String,

    device_dialog_open: bool,
    editing_device: Option<String>,
    device_name_input: String,
    device_address_input: String,
    device_mac_input: String,
    /// Model reported by the TV at the typed address.
    device_model_input: String,
    device_validation_message: String,
    device_busy: BTreeSet<String>,
    device_status: BTreeMap<String, String>,
    /// TVs found on the network for the add dialog.
    found_tvs: Vec<samsung::FoundTv>,
    scanning: bool,
    detecting: bool,
    /// TV waiting for confirmation of its removal.
    remove_device: Option<String>,
    remove_item: Option<Removal>,
    /// The TV the Dashboard shows; the first one until another is chosen.
    dashboard_device: Option<String>,
    /// In the tray: the page is not drawn and the TVs are not polled for it.
    window_hidden: bool,
    /// When each screen was last kept on, so an activity ending is not idle time.
    activity: idle::Activity,
    /// TVs with a background state read on its way.
    reading: BTreeSet<String>,
    /// Ticks since the TV states were last read.
    device_ticks: u32,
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
    screens_dialog_open: bool,
    /// The exception being written in the dialog.
    exception_form: settings::ProcessException,
    /// Apps with a window, offered in the dialog, as name and path.
    running_apps: Vec<(String, String)>,

    /// Open while set; holds the index of the preset being changed.
    preset_dialog: Option<Option<usize>>,
    preset_form: settings::Preset,
    /// The value of every setting in the editor; only ticked ones are saved.
    preset_values: BTreeMap<String, serde_json::Value>,
    preset_ticked: BTreeSet<String>,
    /// Listening for the keys of a new shortcut.
    recording: bool,
    hotkeys: Option<hotkeys::Hotkeys>,
    /// Presets whose keys another program already uses.
    hotkeys_refused: Vec<String>,
    /// Panels a toggle turned off.
    pub(crate) panels: Arc<picture_off::Panels>,
    /// Presets running now.
    preset_busy: BTreeSet<String>,
    /// Tab open on the Automations page.
    automation_tab: &'static str,

    /// Session-only; not written to disk.
    log: Vec<String>,

    overlay: Option<overlay::Overlay>,
    /// Turns the TV picture off instead of covering its screen.
    picture_off: picture_off::PictureOff,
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
    /// Automations run by the session listener, to log.
    automation_fired: Arc<Mutex<Vec<automation::Fired>>>,
    pub(crate) service_state: service::State,
    /// Picture settings read from each TV.
    pub(crate) picture: BTreeMap<String, ipcontrol::Picture>,
    picture_reading: BTreeSet<String>,
    /// Slider values not yet confirmed by the TV.
    pub(crate) level_target: BTreeMap<(String, &'static str), i64>,
    level_sending: BTreeSet<(String, &'static str)>,
    pub(crate) service_busy: bool,
    /// How much of the service log is already shown.
    service_log_seen: u64,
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


/// Debug builds can open on another page, for previews of the UI.
fn start_page() -> Page {
    #[cfg(debug_assertions)]
    if let Ok(page) = std::env::var("LTF_START_PAGE") {
        match page.as_str() {
            "devices" => return Page::Devices,
            "protection" => return Page::Protection,
            "presets" | "toggles" => return Page::Automation,
            "automation" => return Page::Automation,
            "diagnostics" => return Page::Diagnostics,
            _ => {}
        }
    }
    Page::Dashboard
}

fn now_label() -> String {
    let mut time: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time) };
    format!("{:02}:{:02}:{:02}", time.wHour, time.wMinute, time.wSecond)
}

/// The size of the service log and its last lines, shown at start so what
/// it did at the last shutdown or boot is visible.
fn service_log_tail() -> (u64, Vec<String>) {
    let Ok(text) = std::fs::read_to_string(service::log_path()) else {
        return (0, Vec::new());
    };
    let lines: Vec<String> = text.lines().filter(|line| !line.trim().is_empty()).map(str::to_string).collect();
    let start = lines.len().saturating_sub(15);
    (text.len() as u64, lines[start..].to_vec())
}

impl SamsungCompanion {
    fn save_settings(&mut self) {
        automation::configure(&self.settings, &self.credentials);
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
        automation::configure(&self.settings, &self.credentials);
        if let Err(error) = credentials::save(&self.credentials) {
            self.status = error;
        }
    }

    /// Adds a line that already has its time.
    fn push_raw_log(&mut self, line: String) {
        self.log.push(line);
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }

    /// TVs that can turn their picture off now: paired and not
    /// known to be in standby.
    fn picture_off_targets(&self) -> Vec<picture_off::Target> {
        picture_off_targets(&self.settings, &self.credentials)
            .into_iter()
            .filter(|target| !self.panels.is_off(&target.address))
            .filter(|target| {
                self.settings.devices.iter().all(|device| {
                    device.address != target.address
                        || self.tv_state.get(&device.id).and_then(|state| state.power_on) != Some(false)
                })
            })
            .collect()
    }

    /// Darkens these screens: with "Turn off the TV picture", the picture of
    /// the TVs for Samsung screens, and the overlay for the others and for
    /// TVs that could not do it.
    fn darken(&self, screens: Vec<idle::Screen>) {
        // On the lock and sign-in screens the service's helper does it.
        let here = picture_off::input_desktop().as_deref() == Some("Default")
            || self.service_state != service::State::Running;
        let targets = if self.settings.protection.darken == settings::DARKEN_PICTURE_OFF && here {
            self.picture_off_targets()
        } else {
            Vec::new()
        };
        let (tvs, others): (Vec<idle::Screen>, Vec<idle::Screen>) = screens
            .into_iter()
            .partition(|screen| !targets.is_empty() && picture_off::is_samsung_screen(&screen.id));
        if !tvs.is_empty() {
            self.picture_off.engage(targets);
        }
        let mut areas: Vec<[i32; 4]> = others.iter().map(|screen| screen.area).collect();
        if self.picture_off.failed() {
            areas.extend(tvs.iter().map(|screen| screen.area));
        }
        if let Some(overlay) = &self.overlay {
            if areas.is_empty() {
                overlay.hide();
            } else {
                overlay.cover(areas);
            }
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
        // Shown only on Diagnostics.
        if self.page == Page::Diagnostics && !self.window_hidden {
            self.idle_details = idle::explain(&self.settings.protection, &snapshot);
        }
        // Input removed the overlay by itself; the state follows it.
        for event in self.picture_off.take_events() {
            self.push_log(event);
        }
        for (address, token) in self.picture_off.take_tokens() {
            if let Some(id) = self.settings.devices.iter().find(|device| device.address == address).map(|device| device.id.clone()) {
                self.credentials.tokens.insert(id, token);
                self.save_credentials();
            }
        }
        let by_overlay = self.overlay.as_ref().is_some_and(overlay::Overlay::take_dismissed);
        if by_overlay | self.picture_off.take_dismissed() {
            // Input on one ends the whole period.
            if let Some(overlay) = &self.overlay {
                overlay.hide();
            }
            self.picture_off.release();
            if std::mem::take(&mut self.previewing) {
                self.push_log("Protection preview ended by user input".into());
            }
            if std::mem::take(&mut self.protecting) {
                self.push_log("Protection ended: keyboard or mouse input".into());
            }
        }
        let decision = self.activity.decide(&self.settings.protection, &snapshot);
        let idle_now = !decision.covered().is_empty();
        self.protection_state = decision;

        if idle_now && !self.user_idle {
            self.user_idle = true;
            self.fire_automation(false, "idle", "the PC became idle", context);
        } else if !idle_now && self.user_idle {
            self.user_idle = false;
            self.fire_automation(true, "activity", "the PC became active again", context);
        }

        if !self.previewing {
            if self.settings.protection.enabled && idle_now {
                // Also follows screens that start or stop playing meanwhile.
                let screens = self
                    .protection_state
                    .screens
                    .iter()
                    .filter(|state| state.cover)
                    .map(|state| state.screen.clone())
                    .collect();
                self.darken(screens);
                if !self.protecting {
                    self.protecting = true;
                    self.push_log("Protection engaged: PC idle".into());
                }
            } else if self.protecting {
                if let Some(overlay) = &self.overlay {
                    overlay.hide();
                }
                self.picture_off.release();
                self.protecting = false;
                self.push_log("Protection disengaged".into());
            }
        }

        let fired = self
            .automation_fired
            .lock()
            .map(|mut fired| std::mem::take(&mut *fired))
            .unwrap_or_default();
        for fired in fired {
            self.automation_done(fired, context);
        }
    }

    /// Shows what the service wrote since the last look.
    fn read_service_log(&mut self) {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut file) = std::fs::File::open(service::log_path()) else {
            return;
        };
        let length = file.metadata().map_or(0, |meta| meta.len());
        if length < self.service_log_seen {
            self.service_log_seen = 0; // trimmed
        }
        if length == self.service_log_seen || file.seek(SeekFrom::Start(self.service_log_seen)).is_err() {
            return;
        }
        let mut text = String::new();
        if file.read_to_string(&mut text).is_ok() {
            self.service_log_seen = length;
            for line in text.lines().filter(|line| !line.trim().is_empty()) {
                self.push_raw_log(line.to_string());
            }
        }
    }

    /// Logs what an automation did and refreshes the TVs it touched.
    fn automation_done(&mut self, fired: automation::Fired, context: &ComponentContext<Self>) {
        self.push_log(format!("Automation: {}", fired.reason));
        for report in fired.reports {
            self.device_result(report.device_id, report.label.into(), report.outcome, report.key_token);
        }
        self.refresh_devices(context);
    }

    /// Records the result of an action on one TV.
    fn device_result(
        &mut self,
        id: String,
        label: String,
        outcome: Result<String, String>,
        new_token: Option<String>,
    ) {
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

    /// Idle and activity automations, from the idle check.
    fn fire_automation(
        &mut self,
        on: bool,
        key: &'static str,
        reason: &'static str,
        context: &ComponentContext<Self>,
    ) {
        context.spawn_background(move |_| {
            let budget = Duration::from_secs(if on { 45 } else { 10 });
            Message::AutomationFired(automation::run(&[key], on, reason, budget))
        });
    }

    /// Runs an action on one TV in the background. `quiet` actions are
    /// background refreshes: they neither block the card nor log.
    fn start_device_action(
        &mut self,
        device: &settings::Device,
        action: DeviceAction,
        quiet: bool,
        context: &ComponentContext<Self>,
    ) {
        if quiet {
            if self.device_busy.contains(&device.id) || !self.reading.insert(device.id.clone()) {
                return;
            }
        } else {
            self.device_busy.insert(device.id.clone());
        }
        let ip_token = self.credentials.ip_tokens.get(&device.id).cloned();
        let key_token = self.credentials.tokens.get(&device.id).cloned();
        let device = device.clone();
        let label = action.label();
        context.spawn_background(move |_| {
            let mut done = IpDone {
                id: device.id.clone(),
                label,
                outcome: Ok(String::new()),
                token: None,
                key_token: None,
                state: None,
                quiet,
            };
            let address = &device.address;
            done.outcome = match action {
                DeviceAction::PairIpControl => ipcontrol::pair(address).map(|token| {
                    done.state = Some(read_tv(&device, Some(&token)));
                    done.token = Some(token);
                    "Paired".to_string()
                }),
                DeviceAction::ReadState => {
                    let state = read_tv(&device, ip_token.as_deref());
                    let text = describe_state(&state);
                    done.state = Some(state);
                    Ok(text)
                }
                DeviceAction::TogglePower => {
                    let (outcome, state) = toggle_power(
                        &device,
                        ip_token.as_deref(),
                        key_token.as_deref(),
                        &mut done.key_token,
                    );
                    done.state = Some(state);
                    outcome
                }
                DeviceAction::SetInput(input) => match ip_token.as_deref() {
                    Some(token) => ipcontrol::set_input(address, token, &input).map(|()| {
                        done.state = Some(read_tv(&device, Some(token)));
                        format!("Switched to {input}")
                    }),
                    None => Err("Pair the TV to change its input".into()),
                },
            };
            Message::IpControlDone(Box::new(done))
        });
    }

    /// Reads every TV's state in the background.
    fn refresh_devices(&mut self, context: &ComponentContext<Self>) {
        self.device_ticks = 0;
        for device in self.settings.devices.clone() {
            self.start_device_action(&device, DeviceAction::ReadState, true, context);
            let on = self.tv_state.get(&device.id).is_some_and(|state| state.power_on == Some(true));
            if on && self.level_sending.iter().all(|(id, _)| *id != device.id) {
                self.read_picture(&device.id, context);
            }
        }
    }

    fn start_scan(&mut self, context: &ComponentContext<Self>) {
        if std::mem::replace(&mut self.scanning, true) {
            return;
        }
        context.spawn_background(|_| Message::TvsFound(samsung::discover(Duration::from_secs(3))));
    }

    /// Fills the TV dialog from what the TV reported, keeping a typed name.
    fn fill_device_form(&mut self, tv: &samsung::FoundTv) {
        self.device_address_input = tv.address.clone();
        if self.device_name_input.trim().is_empty() && !tv.name.is_empty() {
            self.device_name_input = tv.name.clone();
        }
        if !tv.mac.is_empty() {
            self.device_mac_input = tv.mac.clone();
        }
        self.device_model_input = tv.model.clone();
        self.device_validation_message.clear();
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

    /// Reads a TV's picture settings in the background.
    fn read_picture(&mut self, id: &str, context: &ComponentContext<Self>) {
        let (Some(device), Some(token)) = (
            self.device_by_id(id).cloned(),
            self.credentials.ip_tokens.get(id).cloned(),
        ) else {
            return;
        };
        if !self.picture_reading.insert(id.to_string()) {
            return;
        }
        let id = id.to_string();
        context.spawn_background(move |_| {
            Message::PictureRead(id, ipcontrol::read_picture(&device.address, &token))
        });
    }

    fn send_picture(
        &mut self,
        id: &str,
        field: &'static str,
        value: serde_json::Value,
        context: &ComponentContext<Self>,
    ) {
        let (Some(device), Some(token), Some(setting)) = (
            self.device_by_id(id).cloned(),
            self.credentials.ip_tokens.get(id).cloned(),
            ipcontrol::picture_setting(field),
        ) else {
            return;
        };
        let id = id.to_string();
        context.spawn_background(move |_| {
            let result = ipcontrol::set_picture(&device.address, &token, &setting, value.clone());
            Message::PictureSet(id, field, value, result)
        });
    }

    /// Registers the shortcuts of the presets that are on.
    fn sync_hotkeys(&mut self) {
        if let Some(hotkeys) = &self.hotkeys {
            hotkeys.set(
                self.settings
                    .presets
                    .iter()
                    .filter(|preset| preset.enabled)
                    .filter_map(|preset| Some((preset.id.clone(), preset.hotkey?)))
                    .collect(),
            );
        }
    }

    /// Waits in the background for the next shortcut event.
    fn wait_for_hotkey(&self, context: &ComponentContext<Self>) {
        if let Some(hotkeys) = &self.hotkeys {
            let events = hotkeys.events();
            context.spawn_background(move |_| Message::HotkeyEvent(hotkeys::next(&events)));
        }
    }

    /// Runs a preset or a toggle in the background.
    fn run_preset(&mut self, id: String, context: &ComponentContext<Self>) {
        let Some(preset) = self.settings.presets.iter().find(|preset| preset.id == id).cloned() else {
            return;
        };
        let Some(device) = self.device_by_id(&preset.device).cloned() else {
            self.push_log(format!("{}: its TV was removed. Choose another one.", preset.name));
            return;
        };
        if !self.preset_busy.insert(id) {
            return;
        }
        let job = presets::Job {
            preset,
            ip_token: self.credentials.ip_tokens.get(&device.id).cloned(),
            key_token: self.credentials.tokens.get(&device.id).cloned(),
            device,
            panels: Arc::clone(&self.panels),
        };
        context.spawn_background(move |_| Message::PresetDone(Box::new(job.run())));
    }

    /// Opens the editor; `kind` starts a new one of that kind.
    fn open_preset_dialog(&mut self, index: Option<usize>, kind: Option<&'static str>) {
        let preset = index
            .and_then(|index| self.settings.presets.get(index))
            .cloned()
            .unwrap_or_else(|| settings::Preset {
                kind: kind.unwrap_or(settings::PRESET).into(),
                device: self.settings.devices.first().map(|device| device.id.clone()).unwrap_or_default(),
                ..settings::Preset::default()
            });
        self.preset_ticked = preset.values.keys().cloned().collect();
        self.preset_values = preset.values.clone();
        self.preset_form = preset;
        self.recording = false;
        self.fill_preset_values(false);
        self.preset_dialog = Some(index);
    }

    /// Fills the editor's settings with the TV's values, or with the first
    /// value when unknown. Ticked settings keep theirs unless `all`.
    fn fill_preset_values(&mut self, all: bool) {
        let id = self.preset_form.device.clone();
        let state = self.tv_state.get(&id);
        let picture = self.picture.get(&id);
        for key in presets::preset_keys() {
            let ticked = self.preset_ticked.contains(key);
            let known = presets::current(key, state, picture);
            let value = match known {
                Some(value) if all || !ticked => value,
                _ if self.preset_values.contains_key(key) => continue,
                _ => match key {
                    presets::POWER => serde_json::json!("on"),
                    presets::INPUT => serde_json::json!(ipcontrol::INPUTS[0]),
                    presets::BACKLIGHT => serde_json::json!(20),
                    _ => match ipcontrol::picture_setting(key).map(|setting| setting.kind) {
                        Some(ipcontrol::PictureKind::Level(min, max)) => serde_json::json!((min + max) / 2),
                        Some(ipcontrol::PictureKind::Choice([(first, _), ..])) => serde_json::json!(first),
                        _ => serde_json::json!("StandardPC"),
                    },
                },
            };
            self.preset_values.insert(key.to_string(), value);
        }
    }

    /// Reads the editor's TV in the background.
    fn read_preset_tv(&mut self, all: bool, context: &ComponentContext<Self>) {
        let Some(device) = self.device_by_id(&self.preset_form.device).cloned() else {
            return;
        };
        let token = self.credentials.ip_tokens.get(&device.id).cloned();
        context.spawn_background(move |_| {
            let state = read_tv(&device, token.as_deref());
            let picture = match (&token, state.power_on) {
                (Some(token), Some(true)) => ipcontrol::read_picture(&device.address, token).ok(),
                _ => None,
            };
            Message::PresetTvRead(device.id.clone(), all, state, picture)
        });
    }

    /// Why the preset in the editor cannot be saved yet.
    pub(crate) fn preset_problem(&self) -> Option<&'static str> {
        let form = &self.preset_form;
        if form.name.trim().is_empty() {
            return Some("Enter a name.");
        }
        if self.device_by_id(&form.device).is_none() {
            return Some("Choose a TV.");
        }
        if form.kind == settings::PRESET && self.preset_ticked.is_empty() {
            return Some("Tick at least one setting.");
        }
        let editing = self.preset_dialog.flatten();
        if form.hotkey.is_some()
            && self
                .settings
                .presets
                .iter()
                .enumerate()
                .any(|(index, preset)| Some(index) != editing && preset.hotkey == form.hotkey)
        {
            return Some("Another preset already uses this shortcut.");
        }
        None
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
            model: self.device_model_input.trim().to_string(),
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
        let automation_fired = Arc::new(Mutex::new(Vec::new()));
        let service_state = service::state();
        let (service_log_seen, service_lines) = service_log_tail();
        automation::configure(&settings, &credentials);
        let sink = Arc::clone(&automation_fired);
        let session_listener =
            session::SessionListener::start(move |event| on_system_event(event, &sink)).ok();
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
        // Debug previews use a data folder of their own and leave the
        // shortcuts of the installed app alone.
        let hotkeys = if cfg!(debug_assertions) && std::env::var_os("LTF_DATA_DIR").is_some() {
            None
        } else {
            hotkeys::Hotkeys::start()
        };
        let idle_seconds_input = settings.protection.idle_seconds().to_string();
        let protection_state = idle::decide(&settings.protection, &idle::snapshot());
        let mut app = Self {
            page: start_page(),
            pane_open: false,
            window_width: 960.0,
            window_height: 600.0,
            is_dark: true,
            settings,
            settings_writable,
            credentials,
            status: settings_error
                .or(font_error)
                .or(accent_error)
                .unwrap_or_default(),
            device_dialog_open: false,
            editing_device: None,
            device_name_input: String::new(),
            device_address_input: String::new(),
            device_mac_input: String::new(),
            device_model_input: String::new(),
            device_validation_message: String::new(),
            device_busy: BTreeSet::new(),
            device_status: BTreeMap::new(),
            found_tvs: Vec::new(),
            scanning: false,
            detecting: false,
            remove_device: None,
            // Debug previews can ask to remove the first preset at start.
            dashboard_device: None,
            window_hidden: false,
            activity: idle::Activity::default(),
            remove_item: (cfg!(debug_assertions)
                && std::env::var("LTF_OPEN_DIALOG").is_ok_and(|value| value == "remove"))
            .then_some(Removal::Preset(0)),
            reading: BTreeSet::new(),
            device_ticks: 0,
            tv_state: BTreeMap::new(),
            backlight_target: BTreeMap::new(),
            backlight_sending: BTreeSet::new(),
            idle_seconds_input,
            app_icons: BTreeMap::new(),
            exception_dialog: None,
            exception_form: settings::ProcessException::default(),
            running_apps: Vec::new(),
            preset_dialog: None,
            preset_form: settings::Preset::default(),
            preset_values: BTreeMap::new(),
            preset_ticked: BTreeSet::new(),
            recording: false,
            hotkeys,
            hotkeys_refused: Vec::new(),
            panels: Arc::default(),
            preset_busy: BTreeSet::new(),
            // Debug previews can open a tab at start.
            automation_tab: match std::env::var("LTF_START_PAGE").as_deref() {
                Ok("presets") if cfg!(debug_assertions) => "Presets",
                Ok("automation") if cfg!(debug_assertions) => "Windows Events",
                _ => "Toggles",
            },
            log: service_lines,
            overlay,
            picture_off: picture_off::PictureOff::new(),
            protecting: false,
            // Debug previews can open it at start.
            screens_dialog_open: cfg!(debug_assertions)
                && std::env::var("LTF_OPEN_DIALOG").is_ok_and(|value| value == "screens"),
            previewing: false,
            user_idle: false,
            tick_pending: true,
            protection_state,
            idle_details: String::new(),
            _session_listener: session_listener,
            automation_fired,
        service_state,
        picture: BTreeMap::new(),
        picture_reading: BTreeSet::new(),
        level_target: BTreeMap::new(),
        level_sending: BTreeSet::new(),
        service_busy: false,
        service_log_seen,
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
        };
        app.sync_hotkeys();
        app.wait_for_hotkey(context);
        // Debug previews can open the editor of the first preset at start.
        if cfg!(debug_assertions)
            && let Ok(value) = std::env::var("LTF_OPEN_DIALOG")
            && let Some(index) = value.strip_prefix("preset")
        {
            app.open_preset_dialog(Some(index.parse().unwrap_or(0)), None);
        }
        app
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        match message {
            Message::Nothing => {}
            Message::NavSelection(tag) => {
                if let Some(page) = tag.as_deref().and_then(Page::from_tag) {
                    self.page = page;
                    if matches!(page, Page::Devices | Page::Dashboard) {
                        self.refresh_devices(context);
                    }
                }
            }
            Message::Navigate(tag) => {
                if let Some(page) = Page::from_tag(tag) {
                    self.page = page;
                }
            }
            Message::PaneChanged(open) => self.pane_open = open,
            Message::WindowResized(size) => {
                self.window_width = size.width;
                self.window_height = size.height;
            }
            Message::ColorScheme(dark) => self.is_dark = dark,

            Message::OpenDeviceDialog(id) => {
                self.device_dialog_open = true;
                self.device_validation_message.clear();
                let found = id.as_deref().and_then(|id| self.device_by_id(id)).cloned();
                match found {
                    Some(device) => {
                        self.editing_device = Some(device.id.clone());
                        self.device_name_input = device.name.clone();
                        self.device_address_input = device.address.clone();
                        self.device_mac_input = device.mac.clone();
                        self.device_model_input = device.model.clone();
                    }
                    None => {
                        self.editing_device = None;
                        self.device_name_input.clear();
                        self.device_address_input.clear();
                        self.device_mac_input.clear();
                        self.device_model_input.clear();
                        self.found_tvs.clear();
                        self.start_scan(context);
                    }
                }
            }
            Message::DeviceDialogClosed(result) => {
                // Reported once per way of closing; only the first counts.
                if !std::mem::take(&mut self.device_dialog_open) {
                    return;
                }
                if result != ContentDialogResult::Primary {
                    return;
                }
                let Ok(device) = self.validate_device_form() else {
                    return;
                };
                let id = device.id.clone();
                match self.editing_device.clone() {
                    Some(editing) => {
                        if let Some(existing) =
                            self.settings.devices.iter_mut().find(|d| d.id == editing)
                        {
                            *existing = device.clone();
                        }
                    }
                    None => self.settings.devices.push(device.clone()),
                }
                self.save_settings();
                if self.credentials.ip_tokens.contains_key(&id) {
                    self.start_device_action(&device, DeviceAction::ReadState, true, context);
                } else {
                    self.device_status
                        .insert(id, "Accept the prompt on the TV to pair it".into());
                    self.start_device_action(&device, DeviceAction::PairIpControl, false, context);
                }
            }
            Message::DeviceNameChanged(value) => self.device_name_input = value,
            Message::DeviceAddressChanged(value) => {
                if value.trim() != self.device_address_input.trim() {
                    self.device_model_input.clear();
                }
                self.device_address_input = value;
                self.device_validation_message.clear();
            }
            Message::DeviceMacChanged(value) => self.device_mac_input = value,
            Message::ScanForTvs => self.start_scan(context),
            Message::TvsFound(found) => {
                self.scanning = false;
                let known: BTreeSet<String> = self
                    .settings
                    .devices
                    .iter()
                    .map(|device| device.address.clone())
                    .collect();
                self.found_tvs = found
                    .into_iter()
                    .filter(|tv| !known.contains(&tv.address))
                    .collect();
                if self.device_dialog_open
                    && self.editing_device.is_none()
                    && self.device_address_input.trim().is_empty()
                    && let [only] = self.found_tvs.as_slice()
                {
                    let only = only.clone();
                    self.fill_device_form(&only);
                }
            }
            Message::FoundTvChosen(index) => {
                if let Some(tv) = index.and_then(|index| self.found_tvs.get(index)).cloned() {
                    self.fill_device_form(&tv);
                }
            }
            Message::DetectTv => {
                let address = self.device_address_input.trim().to_string();
                if self.detecting || address.parse::<std::net::Ipv4Addr>().is_err() {
                    return;
                }
                self.detecting = true;
                self.device_validation_message.clear();
                context.spawn_background(move |_| {
                    let result = samsung::identify(&address);
                    Message::TvDetected(address, result)
                });
            }
            Message::TvDetected(address, result) => {
                self.detecting = false;
                if address != self.device_address_input.trim() {
                    return;
                }
                match result {
                    Ok(tv) => self.fill_device_form(&tv),
                    Err(error) => self.device_validation_message = error,
                }
            }
            Message::AskRemoveDevice(id) => {
                // Asked from the Edit TV dialog: that one closes, the question
                // follows it.
                self.device_dialog_open = false;
                self.remove_device = Some(id);
            }
            Message::RemoveDialogClosed(result) => {
                let Some(id) = self.remove_device.take() else {
                    return;
                };
                if result != ContentDialogResult::Primary {
                    return;
                }
                self.settings.devices.retain(|device| device.id != id);
                self.device_status.remove(&id);
                self.credentials.tokens.remove(&id);
                self.credentials.ip_tokens.remove(&id);
                self.tv_state.remove(&id);
                self.backlight_target.remove(&id);
                self.save_settings();
                self.save_credentials();
            }
            Message::TestDevice(id, action) => {
                if let Some(device) = self.device_by_id(&id).cloned() {
                    self.start_device_action(&device, action, false, context);
                }
            }
            Message::PictureRead(id, result) => {
                self.picture_reading.remove(&id);
                match result {
                    Ok(picture) => {
                        self.picture.insert(id, picture);
                    }
                    Err(error) => {
                        self.device_status.insert(id, error);
                    }
                }
            }
            Message::PictureChosen(id, field, index) => {
                let Some(setting) = ipcontrol::picture_setting(field) else {
                    return;
                };
                let current = self
                    .picture
                    .get(&id)
                    .and_then(|picture| picture.get(field))
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string();
                let values: Vec<String> = match setting.kind {
                    ipcontrol::PictureKind::Choice([]) => ipcontrol::picture_modes(&current)
                        .into_iter()
                        .map(|(value, _)| value)
                        .collect(),
                    ipcontrol::PictureKind::Choice(values) => {
                        values.iter().map(|(value, _)| (*value).to_string()).collect()
                    }
                    ipcontrol::PictureKind::Level(..) => return,
                };
                let Some(value) = index.and_then(|index| values.get(index)) else {
                    return;
                };
                // The list also reports what it was drawn with.
                if *value == current {
                    return;
                }
                self.send_picture(&id, field, serde_json::Value::String(value.clone()), context);
            }
            Message::PictureLevelChanged(id, field, value) => {
                let Some(ipcontrol::PictureSetting { kind: ipcontrol::PictureKind::Level(min, max), .. }) =
                    ipcontrol::picture_setting(field)
                else {
                    return;
                };
                let value = (value.round() as i64).clamp(min, max);
                let key = (id.clone(), field);
                let shown = self.level_target.get(&key).copied().or_else(|| {
                    self.picture
                        .get(&id)
                        .and_then(|picture| picture.get(field))
                        .and_then(ipcontrol::level_value)
                });
                if shown == Some(value) {
                    return;
                }
                self.level_target.insert(key.clone(), value);
                if !self.level_sending.contains(&key) {
                    self.level_sending.insert(key);
                    self.send_picture(&id, field, serde_json::json!(value), context);
                }
            }
            Message::PictureSet(id, field, sent, result) => {
                let key = (id.clone(), field);
                let is_level = self.level_sending.remove(&key);
                match result {
                    Ok(value) => {
                        self.picture.entry(id.clone()).or_default().insert(field.to_string(), value);
                        if is_level {
                            match self.level_target.get(&key).copied() {
                                Some(target) if Some(target) != ipcontrol::level_value(&sent) => {
                                    self.level_sending.insert(key);
                                    self.send_picture(&id, field, serde_json::json!(target), context);
                                }
                                _ => {
                                    self.level_target.remove(&key);
                                }
                            }
                        }
                        // Another mode brings its own options and levels.
                        if field == ipcontrol::PICTURE_MODE.field {
                            self.read_picture(&id, context);
                        }
                    }
                    Err(error) => {
                        self.level_target.remove(&key);
                        let name = self
                            .device_by_id(&id)
                            .map_or_else(|| "TV".to_string(), |device| device.name.clone());
                        let label = ipcontrol::picture_setting(field).map_or(field, |setting| setting.label);
                        self.device_status.insert(id.clone(), format!("{label}: {error}"));
                        self.push_log(format!("{name}: {label} — {error}"));
                        // Show what the TV really has.
                        self.read_picture(&id, context);
                    }
                }
            }
            Message::ToggleService(install) => {
                if self.service_busy {
                    return;
                }
                self.service_busy = true;
                context.spawn_background(move |_| {
                    let result = if install {
                        service::install().map(|()| "Service installed and running".to_string())
                    } else {
                        service::uninstall().map(|()| "Service removed".to_string())
                    };
                    Message::ServiceChanged(Some(result), service::state())
                });
            }
            Message::ServiceChanged(result, state) => {
                self.service_busy = false;
                self.service_state = state;
                match result {
                    Some(Ok(text)) => {
                        self.status.clear();
                        self.push_log(text);
                    }
                    Some(Err(error)) => {
                        self.push_log(format!("Service: {error}"));
                        self.status = error;
                    }
                    None => {}
                }
            }
            Message::AutomationFired(fired) => {
                if let Some(fired) = fired {
                    self.automation_done(fired, context);
                }
            }
            Message::IpControlDone(done) => {
                let IpDone { id, label, outcome, token, key_token, state, quiet } = *done;
                self.reading.remove(&id);
                if !quiet {
                    self.device_busy.remove(&id);
                }
                if let Some(token) = token {
                    self.credentials.ip_tokens.insert(id.clone(), token);
                    self.save_credentials();
                }
                if let Some(token) = key_token {
                    self.credentials.tokens.insert(id.clone(), token);
                    self.save_credentials();
                }
                if let Some(state) = state {
                    let on = state.power_on == Some(true);
                    self.tv_state.insert(id.clone(), state);
                    if on && !self.picture.contains_key(&id) {
                        self.read_picture(&id, context);
                    }
                }
                if quiet {
                    return;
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
                    let action = DeviceAction::SetInput((*input).to_string());
                    self.start_device_action(&device, action, false, context);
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
            Message::OpenScreensDialog => self.screens_dialog_open = true,
            Message::ScreensDialogClosed => self.screens_dialog_open = false,
            Message::ProtectionDarkenChanged(value) => {
                self.settings.protection.darken = value.to_string();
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
            Message::AskRemove(item) => self.remove_item = Some(item),
            Message::RemoveItemClosed(result) => {
                let Some(item) = self.remove_item.take() else {
                    return;
                };
                if result != ContentDialogResult::Primary {
                    return;
                }
                let message = match item {
                    Removal::Exception(index) => Message::RemoveException(index),
                    Removal::Preset(index) => Message::RemovePreset(index),
                    Removal::Log => Message::ClearLog,
                };
                self.update(message, context);
            }
            Message::RemoveException(index) => {
                if index < self.settings.protection.exceptions.len() {
                    self.settings.protection.exceptions.remove(index);
                    self.save_settings();
                }
            }

            Message::OpenPresetDialog(index) => {
                // A new one is of the kind of the open tab.
                let kind = if self.automation_tab == "Toggles" { settings::TOGGLE } else { settings::PRESET };
                self.open_preset_dialog(index, Some(kind));
                self.read_preset_tv(false, context);
            }
            Message::PresetDialogClosed(result) => {
                // Reported once per way of closing; only the first counts.
                let Some(index) = self.preset_dialog.take() else {
                    return;
                };
                if result != ContentDialogResult::Primary || self.preset_problem().is_some() {
                    return;
                }
                let mut preset = std::mem::take(&mut self.preset_form);
                preset.name = preset.name.trim().to_string();
                if preset.id.is_empty() {
                    preset.id = settings::new_device_id();
                }
                preset.values = if preset.kind == settings::PRESET {
                    std::mem::take(&mut self.preset_values)
                        .into_iter()
                        .filter(|(key, _)| self.preset_ticked.contains(key))
                        .collect()
                } else {
                    BTreeMap::new()
                };
                let list = &mut self.settings.presets;
                match index.filter(|index| *index < list.len()) {
                    Some(index) => list[index] = preset,
                    None => list.push(preset),
                }
                self.save_settings();
                self.sync_hotkeys();
            }
            Message::AutomationTabSelected(tab) => self.automation_tab = tab,
            Message::PresetNameChanged(value) => {
                if value != self.preset_form.name {
                    self.preset_form.name = value;
                }
            }
            Message::WindowVisible(shown) => {
                self.window_hidden = !shown;
                if shown {
                    // Up to date at once, not at the next poll.
                    if matches!(self.page, Page::Devices | Page::Dashboard) {
                        self.refresh_devices(context);
                    }
                } else {
                    // Once the page is gone, give its memory back to Windows.
                    context.spawn_background(|_| {
                        std::thread::sleep(Duration::from_secs(2));
                        release_memory();
                        Message::Nothing
                    });
                }
            }
            Message::DashboardDeviceChosen(index) => {
                if let Some(device) = index.and_then(|index| self.settings.devices.get(index)) {
                    self.dashboard_device = Some(device.id.clone());
                }
            }
            Message::PresetDeviceChosen(index) => {
                if let Some(device) = index.and_then(|index| self.settings.devices.get(index))
                    && device.id != self.preset_form.device
                {
                    self.preset_form.device = device.id.clone();
                    self.fill_preset_values(false);
                    self.read_preset_tv(false, context);
                }
            }
            Message::PresetToggleChosen(index) => {
                if let Some((key, _)) = index.and_then(|index| presets::TOGGLES.get(index)) {
                    self.preset_form.toggle = (*key).to_string();
                }
            }
            Message::PresetTicked(key, on) => {
                if on {
                    self.preset_ticked.insert(key.to_string());
                } else {
                    self.preset_ticked.remove(key);
                }
            }
            Message::PresetValueChosen(key, value) => {
                self.preset_values.insert(key.to_string(), value);
                self.preset_ticked.insert(key.to_string());
            }
            Message::PresetLevelChanged(key, value) => {
                let value = value.round() as i64;
                // The slider also reports the value it was given when drawn.
                if self.preset_values.get(key).and_then(ipcontrol::level_value) == Some(value) {
                    return;
                }
                self.preset_values.insert(key.to_string(), serde_json::json!(value));
                self.preset_ticked.insert(key.to_string());
            }
            Message::PresetReadTv => self.read_preset_tv(true, context),
            Message::PresetTvRead(id, all, state, picture) => {
                self.tv_state.insert(id.clone(), state);
                if let Some(picture) = picture {
                    self.picture.insert(id.clone(), picture);
                }
                if self.preset_dialog.is_some() && self.preset_form.device == id {
                    self.fill_preset_values(all);
                }
            }
            Message::RecordShortcut => {
                if std::mem::replace(&mut self.recording, true) {
                    return;
                }
                context.spawn_background(|_| {
                    Message::ShortcutRecorded(hotkeys::record(Duration::from_secs(10)))
                });
            }
            Message::ShortcutRecorded(hotkey) => {
                self.recording = false;
                if hotkey.is_some() {
                    self.preset_form.hotkey = hotkey;
                }
            }
            Message::ClearShortcut => self.preset_form.hotkey = None,
            Message::PresetEnabled(index, value) => {
                if let Some(preset) = self.settings.presets.get_mut(index) {
                    preset.enabled = value;
                    self.save_settings();
                    self.sync_hotkeys();
                }
            }
            Message::RemovePreset(index) => {
                if index < self.settings.presets.len() {
                    self.settings.presets.remove(index);
                    self.save_settings();
                    self.sync_hotkeys();
                }
            }
            Message::RunPreset(id) => self.run_preset(id, context),
            Message::PresetDone(outcome) => {
                let presets::Outcome { preset, device, text, key_token, state } = *outcome;
                self.preset_busy.remove(&preset);
                if let Some(token) = key_token {
                    self.credentials.tokens.insert(device.clone(), token);
                    self.save_credentials();
                }
                if let Some(state) = state {
                    let on = state.power_on == Some(true);
                    self.tv_state.insert(device.clone(), state);
                    if on {
                        self.read_picture(&device, context);
                    }
                }
                let name = self
                    .settings
                    .presets
                    .iter()
                    .find(|known| known.id == preset)
                    .map_or_else(|| "Preset".to_string(), |known| known.name.clone());
                let text = match text {
                    Ok(text) | Err(text) => text,
                };
                self.push_log(format!("{name}: {text}"));
            }
            Message::HotkeyEvent(event) => {
                match event {
                    Some(hotkeys::Event::Pressed(id)) => self.run_preset(id, context),
                    Some(hotkeys::Event::Registered) => {
                        let refused = self.hotkeys.as_ref().map(hotkeys::Hotkeys::refused).unwrap_or_default();
                        let lines: Vec<String> = refused
                            .iter()
                            .filter(|id| !self.hotkeys_refused.contains(id))
                            .filter_map(|id| self.settings.presets.iter().find(|preset| preset.id == *id))
                            .filter_map(|preset| {
                                Some(format!(
                                    "{}: {} is already used by another program",
                                    preset.name,
                                    hotkeys::text(preset.hotkey.as_ref()?)
                                ))
                            })
                            .collect();
                        for line in lines {
                            self.push_log(line);
                        }
                        self.hotkeys_refused = refused;
                    }
                    None => return,
                }
                self.wait_for_hotkey(context);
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
                self.read_service_log();
                self.device_ticks += 1;
                if self.device_ticks.is_multiple_of(5) && !self.service_busy {
                    self.service_state = service::state();
                }
                // Every 10 seconds while a page with the TVs is open.
                if !self.window_hidden && matches!(self.page, Page::Devices | Page::Dashboard) && self.device_ticks >= 5 {
                    self.refresh_devices(context);
                }
                self.schedule_tick(context);
            }
            Message::AppStarted => {
                self.refresh_devices(context);
                context.spawn_background(|_| {
                    let after_update = std::env::args().any(|arg| arg == "--after-update");
                    Message::ServiceChanged(service::sync(after_update), service::state())
                });
                context.spawn_background(|_| {
                    // The service handles signing in and Windows starting.
                    let keys = if service::state() == service::State::Running {
                        Vec::new()
                    } else {
                        automation::start_events()
                    };
                    let reason = if keys.contains(&"restarted") {
                        "Windows started after a restart"
                    } else if keys.contains(&"startup") {
                        "Windows started"
                    } else {
                        "the user signed in"
                    };
                    Message::AutomationFired(if keys.is_empty() {
                        None
                    } else {
                        automation::run(&keys, true, reason, Duration::from_secs(60))
                    })
                });
            }
            Message::InitializeTray => {
                let sender = context.sender();
                tray::on_visibility(move |shown| {
                    sender.send(Message::WindowVisible(shown));
                });
                #[cfg(debug_assertions)]
                if std::env::var_os("LTF_TEST_TRAY").is_some() {
                    tray::configure_for_test();
                    if std::mem::take(&mut self.hide_at_start) {
                        tray::hide_minimized();
                    }
                    return;
                }
                window_state::watch();
                tray::set_window_icon();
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
                if self.overlay.is_none() {
                    self.status = "The protection overlay could not start".into();
                }
                if start {
                    let mut screens: Vec<idle::Screen> = self
                        .protection_state
                        .screens
                        .iter()
                        .filter(|state| state.chosen)
                        .map(|state| state.screen.clone())
                        .collect();
                    if screens.is_empty() {
                        screens = idle::screens();
                    }
                    self.darken(screens);
                    self.push_log("Protection preview started".into());
                } else if !self.protecting {
                    if let Some(overlay) = &self.overlay {
                        overlay.hide();
                    }
                    self.picture_off.release();
                    self.push_log("Protection preview stopped".into());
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

        let content: View = if self.window_hidden {
            // In the tray: nothing to draw, so the page's controls are freed.
            Border::new().into()
        } else {
            ScrollViewer::new()
            .automation_id(format!("scroll-{}", self.page.tag()))
            .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .content(
                // Transparent instead of empty, so clicks on free space register.
                Border::new()
                    .background(Color::transparent())
                    .padding(layout::CONTENT_PADDING)
                    .content(self.page_view(context)),
            )
            .into()
        };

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

/// Hands the memory the process is not using back to Windows: its working
/// set shrinks to what it touches next.
fn release_memory() {
    use windows_sys::Win32::System::{
        Memory::{GetProcessHeaps, HeapCompact},
        Threading::{GetCurrentProcess, SetProcessWorkingSetSize},
    };
    unsafe {
        // Free blocks at the end of each heap go back first.
        let mut heaps = [std::ptr::null_mut(); 64];
        let count = GetProcessHeaps(heaps.len() as u32, heaps.as_mut_ptr()) as usize;
        for heap in heaps.iter().take(count.min(heaps.len())) {
            HeapCompact(*heap, 0);
        }
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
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

/// Turns one TV on or off: IP Control first, then Wake-on-LAN to turn it
/// on, or `KEY_POWER` (a toggle) only when the TV reports the opposite state.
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
    let state = samsung::fetch_info(&device.address, Duration::from_secs(4))
        .ok()
        .and_then(|info| info.power_state().map(str::to_string));
    match (on, state.as_deref()) {
        (true, Some("on")) => return Ok("Already on".into()),
        (false, Some("standby") | None) => return Ok("Already off".into()),
        // Not answering at all: only Wake-on-LAN can reach it.
        (true, None) => {
            return if has_mac {
                wol::wake(&device.mac).map(|()| "Woke it with Wake-on-LAN".to_string())
            } else {
                Err("The TV is not reachable and has no MAC address for Wake-on-LAN".into())
            };
        }
        _ => {}
    }
    match samsung::send_key(&device.address, key_token, "KEY_POWER", APP_NAME, Duration::from_secs(8)) {
        Ok(result) => {
            *new_key_token = result.new_token;
            Ok("Sent KEY_POWER".into())
        }
        Err(_) if on && has_mac => {
            wol::wake(&device.mac).map(|()| "Woke it with Wake-on-LAN".to_string())
        }
        Err(error) => Err(error),
    }
}

/// Runs the automation for a Windows event, on the session listener's
/// thread, unless the service runs and handles it. Events that take the PC
/// down are handled before returning, so Windows waits for them; the others
/// run on their own thread.
fn on_system_event(event: session::SystemEvent, sink: &Arc<Mutex<Vec<automation::Fired>>>) {
    if service::running() {
        return;
    }
    let plan = automation::plan(event);
    let sink = Arc::clone(sink);
    let job = move || {
        if let Some(fired) = automation::run(&[plan.key], plan.on, plan.reason, plan.budget)
            && let Ok(mut list) = sink.lock()
        {
            list.push(fired);
        }
    };
    if plan.wait {
        job();
    } else {
        std::thread::spawn(job);
    }
}

/// Power, brightness and input, over IP Control when paired, otherwise the
/// power state from the TV's status page.
pub(crate) fn read_tv(device: &settings::Device, ip_token: Option<&str>) -> ipcontrol::TvState {
    if let Some(token) = ip_token
        && let Ok(state) = ipcontrol::read_state(&device.address, token)
    {
        return state;
    }
    match samsung::fetch_info(&device.address, Duration::from_secs(3)) {
        Ok(info) => ipcontrol::TvState {
            power_on: info.power_state().map(|state| state == "on"),
            ..ipcontrol::TvState::default()
        },
        Err(_) => ipcontrol::TvState {
            offline: true,
            ..ipcontrol::TvState::default()
        },
    }
}

/// Turns the TV off when it is on and on otherwise, then waits until it
/// reports the new state.
fn toggle_power(
    device: &settings::Device,
    ip_token: Option<&str>,
    key_token: Option<&str>,
    new_key_token: &mut Option<String>,
) -> (Result<String, String>, ipcontrol::TvState) {
    let before = read_tv(device, ip_token);
    let on = before.power_on != Some(true);
    power_from(device, ip_token, key_token, on, new_key_token, before)
}

/// Turns the TV on or off, then waits until it reports the new state.
pub(crate) fn power_to(
    device: &settings::Device,
    ip_token: Option<&str>,
    key_token: Option<&str>,
    on: bool,
    new_key_token: &mut Option<String>,
) -> (Result<String, String>, ipcontrol::TvState) {
    let before = read_tv(device, ip_token);
    if before.power_on == Some(on) {
        return (Ok(if on { "Already on" } else { "Already off" }.into()), before);
    }
    power_from(device, ip_token, key_token, on, new_key_token, before)
}

fn power_from(
    device: &settings::Device,
    ip_token: Option<&str>,
    key_token: Option<&str>,
    on: bool,
    new_key_token: &mut Option<String>,
    before: ipcontrol::TvState,
) -> (Result<String, String>, ipcontrol::TvState) {
    let outcome = automation_power(device, ip_token, key_token, on, new_key_token);
    if outcome.is_err() {
        return (outcome, before);
    }
    // Waking from deep standby over Wake-on-LAN takes longer.
    let patience = if before.offline { 30 } else { 12 };
    let started = std::time::Instant::now();
    let mut state = before;
    let mut nudged = false;
    while started.elapsed() < Duration::from_secs(patience) {
        std::thread::sleep(Duration::from_millis(1500));
        state = read_tv(device, ip_token);
        if state.power_on == Some(on) {
            break;
        }
        // After Wake-on-LAN the TV can come up in standby: ask once more.
        if on
            && !nudged
            && state.power_on == Some(false)
            && let Some(token) = ip_token
        {
            nudged = ipcontrol::set_power(&device.address, token, true).is_ok();
        }
    }
    (outcome, state)
}
/// Every TV paired over IP Control, as a target for turning its picture off.
pub fn picture_off_targets(
    settings: &AppSettings,
    credentials: &credentials::Credentials,
) -> Vec<picture_off::Target> {
    settings
        .devices
        .iter()
        .filter_map(|device| {
            Some(picture_off::Target {
                name: device.name.clone(),
                address: device.address.clone(),
                ip_token: credentials.ip_tokens.get(&device.id)?.clone(),
                key_token: credentials.tokens.get(&device.id).cloned(),
            })
        })
        .collect()
}
