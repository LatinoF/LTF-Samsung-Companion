//! Presets and toggles: what they change, how they are described on their
//! cards, and running them on a TV. Running blocks; the app runs it in the
//! background.

use crate::{ipcontrol, picture_off, settings};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Power: `on`, `off`, or `panel_off` (the panel off, the TV on).
pub const POWER: &str = "power";
pub const INPUT: &str = "input";
/// The panel brightness ("Brightness" on the TV).
pub const BACKLIGHT: &str = "backlight";
/// A toggle of the panel: off, then back on.
pub const PANEL: &str = "panel";

pub const POWER_VALUES: [(&str, &str); 3] = [("on", "On"), ("off", "Off"), ("panel_off", "Panel off")];

/// Settings a toggle switches: each is either on or off.
pub const TOGGLES: [(&str, &str); 4] = [
    (POWER, "Power"),
    (PANEL, "Panel"),
    ("gameMode", "Game mode"),
    ("energySavingSolution", "Energy saving"),
];

pub fn toggle_label(key: &str) -> &'static str {
    TOGGLES
        .iter()
        .find(|(known, _)| *known == key)
        .map_or("Setting", |(_, label)| label)
}

/// Every setting a preset can change, in the order they are shown and set:
/// power and input first, since the TV must be on and the picture mode
/// depends on the input; the mode before the values that belong to it.
pub fn preset_keys() -> Vec<&'static str> {
    let mut keys = vec![POWER, INPUT, ipcontrol::PICTURE_MODE.field];
    let [tone, enhancements @ ..] = ipcontrol::PICTURE_OPTIONS;
    keys.push(tone.field);
    keys.push(BACKLIGHT);
    keys.extend(ipcontrol::PICTURE_LEVELS.iter().map(|setting| setting.field));
    keys.extend(enhancements.iter().map(|setting| setting.field));
    keys
}

/// Name of a setting as shown.
pub fn label(key: &str) -> &'static str {
    match key {
        POWER => "Power",
        INPUT => "Input",
        BACKLIGHT => "Brightness",
        PANEL => "Panel",
        _ => ipcontrol::picture_setting(key).map_or("Setting", |setting| setting.label),
    }
}

/// "HDMI1" as the TV names an input, "HDMI 1" as shown.
pub fn input_name(input: &str) -> String {
    match input.strip_prefix("HDMI") {
        Some(number) => format!("HDMI {number}"),
        None => input.to_string(),
    }
}

/// A value as shown, such as "Warm 2" or "5".
pub fn value_text(key: &str, value: &Value) -> String {
    if let Some(number) = ipcontrol::level_value(value) {
        return number.to_string();
    }
    let text = value.as_str().unwrap_or_default();
    match key {
        POWER => POWER_VALUES
            .iter()
            .find(|(known, _)| *known == text)
            .map_or(text.to_string(), |(_, label)| (*label).to_string()),
        INPUT => input_name(text),
        _ => match ipcontrol::picture_setting(key).map(|setting| setting.kind) {
            Some(ipcontrol::PictureKind::Choice([])) => ipcontrol::picture_modes(text)
                .into_iter()
                .find(|(known, _)| known == text)
                .map_or(text.to_string(), |(_, label)| label),
            Some(ipcontrol::PictureKind::Choice(values)) => values
                .iter()
                .find(|(known, _)| *known == text)
                .map_or(text.to_string(), |(_, label)| (*label).to_string()),
            _ => text.to_string(),
        },
    }
}

/// One change of a preset in words, for its card: "Brightness 5".
pub fn describe(key: &str, value: &Value) -> String {
    match (key, value.as_str()) {
        (POWER, Some("on")) => "Turn on".into(),
        (POWER, Some("off")) => "Turn off".into(),
        (POWER, Some("panel_off")) => "Panel off".into(),
        _ => format!("{} {}", label(key), value_text(key, value)),
    }
}

/// The current value of a setting, from what the app last read.
pub fn current(key: &str, state: Option<&ipcontrol::TvState>, picture: Option<&ipcontrol::Picture>) -> Option<Value> {
    match key {
        POWER => state.and_then(|state| state.power_on).map(|on| json!(if on { "on" } else { "off" })),
        INPUT => state.and_then(|state| state.input.clone()).map(Value::String),
        BACKLIGHT => state.and_then(|state| state.backlight).map(|value| json!(value)),
        _ => picture.and_then(|picture| picture.get(key)).cloned(),
    }
}

/// Whether a toggle's setting is on now; nothing when not known.
pub fn toggle_is_on(
    key: &str,
    state: Option<&ipcontrol::TvState>,
    picture: Option<&ipcontrol::Picture>,
    panel_off: bool,
) -> Option<bool> {
    match key {
        POWER => state.and_then(|state| state.power_on),
        PANEL => match state.and_then(|state| state.power_on) {
            Some(true) => Some(!panel_off),
            _ => None,
        },
        _ => current(key, state, picture)
            .and_then(|value| value.as_str().map(|text| text != "Off")),
    }
}

/// What a TV needs to run a preset, copied for the background.
pub struct Job {
    pub preset: settings::Preset,
    pub device: settings::Device,
    pub ip_token: Option<String>,
    pub key_token: Option<String>,
    pub panels: Arc<picture_off::Panels>,
}

/// What running a preset did.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub preset: String,
    pub device: String,
    pub text: Result<String, String>,
    /// New remote-control token, when a key was sent.
    pub key_token: Option<String>,
    pub state: Option<ipcontrol::TvState>,
}

impl Job {
    fn target(&self, token: &str) -> picture_off::Target {
        picture_off::Target {
            name: self.device.name.clone(),
            address: self.device.address.clone(),
            ip_token: token.to_string(),
            key_token: self.key_token.clone(),
        }
    }

    pub fn run(self) -> Outcome {
        let mut outcome = Outcome {
            preset: self.preset.id.clone(),
            device: self.device.id.clone(),
            text: Ok(String::new()),
            key_token: None,
            state: None,
        };
        let Some(token) = self.ip_token.clone() else {
            outcome.text = Err("Pair the TV first".into());
            return outcome;
        };
        outcome.text = if self.preset.kind == settings::TOGGLE {
            self.toggle(&token, &mut outcome)
        } else {
            self.apply(&token, &mut outcome)
        };
        if outcome.state.is_none() {
            outcome.state = Some(crate::ui::read_tv(&self.device, Some(&token)));
        }
        outcome
    }

    fn power(&self, token: &str, on: bool, outcome: &mut Outcome) -> Result<(), String> {
        let (result, state) =
            crate::ui::power_to(&self.device, Some(token), self.key_token.as_deref(), on, &mut outcome.key_token);
        let reached = state.power_on == Some(on);
        outcome.state = Some(state);
        result?;
        if reached {
            Ok(())
        } else if on {
            Err("The TV did not turn on".into())
        } else {
            Err("The TV did not turn off".into())
        }
    }

    fn toggle(&self, token: &str, outcome: &mut Outcome) -> Result<String, String> {
        let address = &self.device.address;
        let key = self.preset.toggle.as_str();
        match key {
            POWER => {
                let on = crate::ui::read_tv(&self.device, Some(token)).power_on != Some(true);
                self.power(token, on, outcome)?;
                Ok(if on { "Turned on" } else { "Turned off" }.into())
            }
            PANEL => {
                let target = self.target(token);
                if self.panels.is_off(address) {
                    self.panels.turn_on(&target)?;
                    Ok("Panel back on".into())
                } else {
                    self.panels.turn_off(&target)?;
                    Ok("Panel off".into())
                }
            }
            _ => {
                let setting = ipcontrol::picture_setting(key).ok_or("Unknown setting")?;
                if !ipcontrol::power_on(address, token)? {
                    return Err("The TV is in standby".into());
                }
                let now = ipcontrol::picture_value(address, token, &setting)?;
                let next = if now.as_str() == Some("Off") { "On" } else { "Off" };
                ipcontrol::set_picture(address, token, &setting, json!(next))?;
                Ok(format!("{} {}", setting.label, next.to_lowercase()))
            }
        }
    }

    fn apply(&self, token: &str, outcome: &mut Outcome) -> Result<String, String> {
        let address = &self.device.address;
        let values = &self.preset.values;
        let power = values.get(POWER).and_then(Value::as_str);
        let is_on = crate::ui::read_tv(&self.device, Some(token)).power_on == Some(true);
        let changes_picture = values.keys().any(|key| key != POWER);
        if power == Some("off") && !is_on {
            return Ok("Already off".into());
        }
        if !is_on {
            self.power(token, true, outcome)?;
            if changes_picture {
                // Right after turning on the TV refuses picture changes.
                std::thread::sleep(Duration::from_secs(3));
            }
        }
        // Turning on brings back a panel a toggle turned off.
        if power == Some("on") && self.panels.is_off(address) {
            let _ = self.panels.turn_on(&self.target(token));
        }
        let mut failed = Vec::new();
        for key in preset_keys() {
            let Some(value) = values.get(key) else {
                continue;
            };
            let result = match key {
                POWER => continue,
                INPUT => value
                    .as_str()
                    .ok_or_else(|| "invalid value".to_string())
                    .and_then(|input| ipcontrol::set_input(address, token, input))
                    .map(|()| {
                        // The picture mode and its values follow the input.
                        std::thread::sleep(Duration::from_millis(1500));
                    }),
                BACKLIGHT => ipcontrol::level_value(value)
                    .ok_or_else(|| "invalid value".to_string())
                    .and_then(|level| ipcontrol::set_backlight(address, token, level.clamp(0, 50) as u8))
                    .map(|_| ()),
                _ => match ipcontrol::picture_setting(key) {
                    Some(setting) => ipcontrol::set_picture(address, token, &setting, value.clone()).map(|_| ()),
                    None => continue,
                },
            };
            if let Err(error) = result {
                failed.push(format!("{}: {error}", label(key)));
            }
        }
        match power {
            Some("off") => self.power(token, false, outcome)?,
            Some("panel_off") => self.panels.turn_off(&self.target(token))?,
            _ => {}
        }
        if failed.is_empty() {
            Ok(format!("{} applied", self.preset.name))
        } else {
            Err(format!("{} applied in part. {}", self.preset.name, failed.join("; ")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_changes() {
        assert_eq!(describe(BACKLIGHT, &json!(5)), "Brightness 5");
        assert_eq!(describe("colorTone", &json!("Warm2")), "Color tone Warm 2");
        assert_eq!(describe(INPUT, &json!("HDMI2")), "Input HDMI 2");
        assert_eq!(describe(POWER, &json!("panel_off")), "Panel off");
        assert_eq!(describe("pictureMode", &json!("StandardPC")), "Picture mode Standard (PC)");
    }

    #[test]
    fn power_and_input_come_first() {
        let keys = preset_keys();
        assert_eq!(&keys[..3], &[POWER, INPUT, "pictureMode"]);
        assert_eq!(keys.len(), 14);
    }

    /// Applies a preset made of the first TV's current color tone and
    /// brightness: everything goes through, nothing visible changes. Needs
    /// the TV on. Run with `--ignored`.
    #[test]
    #[ignore]
    fn applies_current_values_to_a_real_tv() {
        let settings = crate::settings::load().expect("settings");
        let credentials = crate::credentials::load().expect("credentials");
        let device = settings.devices.first().expect("a TV").clone();
        let token = credentials.ip_tokens.get(&device.id).expect("paired").clone();
        let tone = ipcontrol::picture_value(&device.address, &token, &ipcontrol::PICTURE_OPTIONS[0]).expect("tone");
        let backlight = ipcontrol::backlight(&device.address, &token).expect("brightness");
        let mut preset = settings::Preset { id: "test".into(), name: "Test".into(), ..Default::default() };
        preset.values.insert("colorTone".into(), tone.clone());
        preset.values.insert(BACKLIGHT.into(), json!(backlight));
        let job = Job {
            preset,
            device: device.clone(),
            ip_token: Some(token.clone()),
            key_token: credentials.tokens.get(&device.id).cloned(),
            panels: Arc::default(),
        };
        let outcome = job.run();
        println!("{:?}", outcome.text);
        assert_eq!(outcome.text, Ok("Test applied".into()));
        assert_eq!(ipcontrol::backlight(&device.address, &token), Ok(backlight));
    }

    #[test]
    fn toggles_read_their_state() {
        let mut picture = ipcontrol::Picture::new();
        picture.insert("gameMode".into(), json!("Auto"));
        assert_eq!(toggle_is_on("gameMode", None, Some(&picture), false), Some(true));
        let state = ipcontrol::TvState { power_on: Some(true), ..Default::default() };
        assert_eq!(toggle_is_on(PANEL, Some(&state), None, true), Some(false));
        assert_eq!(toggle_is_on(PANEL, None, None, false), None);
    }
}