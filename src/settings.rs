//! Persisted, non-secret configuration: devices, protection, automation
//! rules, and application preferences. Pairing tokens live in
//! `credentials.rs` instead, protected for the current Windows account.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Accent colors ordered by hue, same set as LTF MediaBox.
pub const ACCENT_PRESETS: [(&str, &str); 12] = [
    ("Red", "#EF4444"),
    ("Orange", "#F97316"),
    ("Amber", "#F59E0B"),
    ("Lime", "#84CC16"),
    ("Green", "#22C55E"),
    ("Emerald", "#10B981"),
    ("Teal", "#14B8A6"),
    ("Cyan", "#06B6D4"),
    ("Blue", "#3B82F6"),
    ("Indigo", "#6366F1"),
    ("Violet", "#8B5CF6"),
    ("Pink", "#EC4899"),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub address: String,
    pub mac: String,
    /// Model name reported by the TV, shown on its card.
    pub model: String,
}

/// One user-added exception to idle protection, matched against running
/// processes. `binary` may use `*` and `?` wildcards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessException {
    /// Off keeps the exception without applying it.
    pub enabled: bool,
    pub binary: String,
    pub friendly_name: String,
    /// Full path chosen with the picker, shown for reference only: matching
    /// uses `binary`.
    pub path: String,
    /// Kept for files of earlier versions: an exception always needs its
    /// app to run, and the conditions below must all hold as well.
    pub while_running: bool,
    pub while_foreground: bool,
    pub while_fullscreen: bool,
    pub while_display_lock: bool,
}

impl Default for ProcessException {
    fn default() -> Self {
        Self {
            enabled: true,
            binary: String::new(),
            friendly_name: String::new(),
            path: String::new(),
            while_running: true,
            while_foreground: false,
            while_fullscreen: false,
            while_display_lock: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtectionSettings {
    pub enabled: bool,
    /// From earlier versions, used until `idle_seconds` is set.
    pub idle_minutes: u32,
    pub idle_seconds: Option<u32>,
    /// Suppress idle protection while any app is fullscreen/presenting.
    pub ignore_fullscreen: bool,
    /// Suppress idle protection while a `*.scr` screensaver process is running.
    pub ignore_manual_screensaver: bool,
    /// Suppress idle protection while a process holds a display-required
    /// power request (for example a browser playing video).
    pub ignore_video_wake_lock: bool,
    pub exceptions: Vec<ProcessException>,
    /// `idle::Screen::id` of the screens to protect; empty means all.
    pub screens: Vec<String>,
    /// How a protected screen turns dark: `DARKEN_OVERLAY` or
    /// `DARKEN_PICTURE_OFF`.
    pub darken: String,
}

/// A black window over the screen.
pub const DARKEN_OVERLAY: &str = "overlay";
/// The TV's own Picture Off, for Samsung screens.
pub const DARKEN_PICTURE_OFF: &str = "picture_off";

/// Shortest and longest idle time, in seconds.
pub const IDLE_SECONDS: std::ops::RangeInclusive<u32> = 5..=28_800;

impl ProtectionSettings {
    /// Seconds without input before the screens turn black.
    pub fn idle_seconds(&self) -> u32 {
        self.idle_seconds
            .unwrap_or(self.idle_minutes.saturating_mul(60))
            .clamp(*IDLE_SECONDS.start(), *IDLE_SECONDS.end())
    }
}

impl Default for ProtectionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            idle_minutes: 15,
            idle_seconds: None,
            ignore_fullscreen: true,
            ignore_manual_screensaver: true,
            ignore_video_wake_lock: true,
            exceptions: Vec::new(),
            screens: Vec::new(),
            darken: DARKEN_OVERLAY.into(),
        }
    }
}

/// A Windows lifecycle or session event that can trigger the TV to turn on
/// or off. Stored by key, so new events can be added without breaking saved
/// settings.
/// An automation event: settings key and label.
pub type AutomationEvent = (&'static str, &'static str);

/// Automation events in pairs: each turn-on event next to its opposite.
pub const AUTOMATION_EVENTS: [(AutomationEvent, AutomationEvent); 7] = [
    (("startup", "Windows starts"), ("shutdown", "Windows shuts down")),
    (("restarted", "Windows starts after a restart"), ("reboot", "Windows restarts")),
    (("login", "User signs in"), ("logoff", "User signs out")),
    (("unlock", "Session unlocks"), ("lock", "Session locks")),
    (("resume", "PC wakes from sleep"), ("sleep", "PC goes to sleep")),
    (("hibernate_resume", "PC wakes from hibernation"), ("hibernate", "PC hibernates")),
    (("activity", "User becomes active after idle"), ("idle", "User becomes idle")),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationSettings {
    /// Turn-on keys of `AUTOMATION_EVENTS` that are enabled. Starts empty: automation is
    /// opt-in rather than assumed safe for an unverified device.
    pub turn_on: std::collections::BTreeSet<String>,
    /// Turn-off keys of `AUTOMATION_EVENTS` that are enabled.
    pub turn_off: std::collections::BTreeSet<String>,
}

/// A key combination for a shortcut that works anywhere in Windows: the
/// `MOD_*` flags of `RegisterHotKey` and a virtual-key code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
}

/// Sets several TV settings in one go.
pub const PRESET: &str = "preset";
/// Turns one setting on when it is off, and off when it is on.
pub const TOGGLE: &str = "toggle";

/// A preset or a toggle, run from its card or its shortcut.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    /// `PRESET` or `TOGGLE`.
    pub kind: String,
    /// Off keeps the preset without its shortcut.
    pub enabled: bool,
    /// `Device::id` of the TV it changes.
    pub device: String,
    pub hotkey: Option<Hotkey>,
    /// A preset's settings, by key (see `presets`), with their values.
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
    /// The setting a toggle switches, see `presets::TOGGLES`.
    pub toggle: String,
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: PRESET.into(),
            enabled: true,
            device: String::new(),
            hotkey: None,
            values: std::collections::BTreeMap::new(),
            toggle: "gameMode".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub devices: Vec<Device>,
    pub protection: ProtectionSettings,
    pub automation: AutomationSettings,
    pub presets: Vec<Preset>,
    pub start_with_windows: bool,
    pub start_minimized: bool,
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub theme: String,
    pub accent_color: String,
    /// Icon in the notification area, see `tray_icons`.
    pub tray_icon: String,
    /// Icon library.
    pub icon_pack: String,
    /// "filled" or "outline".
    pub icon_type: String,
    pub font: String,
    /// Looks for a new version on startup; never installs without asking
    /// unless `auto_update` is also on.
    pub check_updates: bool,
    /// Installs a found update at start without asking.
    pub auto_update: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            devices: Vec::new(),
            protection: ProtectionSettings::default(),
            automation: AutomationSettings::default(),
            presets: Vec::new(),
            start_with_windows: false,
            start_minimized: false,
            minimize_to_tray: false,
            close_to_tray: false,
            theme: "dark".into(),
            accent_color: "#9AAEFF".into(),
            tray_icon: crate::tray_icons::TRAY_ICONS[0].id.into(),
            icon_pack: "tabler".into(),
            icon_type: "filled".into(),
            font: crate::fonts::DEFAULT.into(),
            check_updates: true,
            auto_update: false,
        }
    }
}

impl AppSettings {
    pub fn parse_accent(value: &str) -> Option<(u8, u8, u8)> {
        let value = value.strip_prefix('#')?;
        if value.len() != 6 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        Some((
            u8::from_str_radix(&value[0..2], 16).ok()?,
            u8::from_str_radix(&value[2..4], 16).ok()?,
            u8::from_str_radix(&value[4..6], 16).ok()?,
        ))
    }
    pub fn is_valid_theme(theme: &str) -> bool {
        matches!(theme, "system" | "light" | "dark")
    }
}

/// Settings and credentials are kept in AppData\Roaming\LTF\LTF Samsung Companion.
pub fn config_path() -> Result<PathBuf, String> {
    // Debug builds only: a separate data folder, for previews of the UI.
    #[cfg(debug_assertions)]
    if let Some(folder) = std::env::var_os("LTF_DATA_DIR") {
        return Ok(PathBuf::from(folder).join("settings.json"));
    }
    directories::ProjectDirs::from("", "LTF", "LTF Samsung Companion")
        .and_then(|folders| {
            folders
                .config_dir()
                .parent()
                .map(|folder| folder.join("settings.json"))
        })
        .ok_or_else(|| "Cannot locate application settings".into())
}

pub fn load() -> Result<AppSettings, String> {
    load_from(&config_path()?)
}

pub fn load_from(path: &std::path::Path) -> Result<AppSettings, String> {
    if !path.exists() {
        return Ok(AppSettings::default());
    }
    let contents = std::fs::read_to_string(path).map_err(|_| "Cannot read settings")?;
    serde_json::from_str(&contents).map_err(|_| "Invalid settings file".into())
}

pub fn save(settings: &AppSettings) -> Result<(), String> {
    save_to(&config_path()?, settings)
}

pub fn save_to(path: &std::path::Path, settings: &AppSettings) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().ok_or("Invalid settings path")?)
        .map_err(|_| "Cannot create settings directory")?;
    let data = serde_json::to_vec_pretty(settings).map_err(|_| "Cannot serialize settings")?;
    atomicwrites::AtomicFile::new(path, atomicwrites::AllowOverwrite)
        .write(|file| std::io::Write::write_all(file, &data))
        .map_err(|_| "Cannot save settings".into())
}

/// A short, URL-safe, unique id for a newly added device.
pub fn new_device_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
