//! Samsung "IP Control": JSON-RPC 2.0 over HTTPS on port 1516, enabled on
//! the TV under Settings > Connection > Network > Expert Settings > IP Remote.
//!
//! Pairing asks the TV for an access token (`createAccessToken`), which the
//! person approves on screen. Every other call carries that token. A call
//! without a value reads the setting; with a value it changes it. Verified on
//! a 2025 S90F (QE42S90FAEXZT): power on and off, panel brightness and input.

use serde_json::{Map, Value, json};
use std::time::Duration;

pub const PORT: u16 = 1516;
/// Long enough for a person to accept the prompt on the TV.
pub const PAIRING_TIMEOUT: Duration = Duration::from_secs(45);
const CALL_TIMEOUT: Duration = Duration::from_secs(8);
/// Panel brightness range ("Brightness" in the TV menu).
pub const BACKLIGHT_MAX: u8 = 50;
/// Inputs offered in the app. Selecting one without a device connected is
/// refused by the TV.
pub const INPUTS: [&str; 4] = ["HDMI1", "HDMI2", "HDMI3", "HDMI4"];

/// What the app shows for one TV, read in one go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TvState {
    pub power_on: Option<bool>,
    pub backlight: Option<u8>,
    pub input: Option<String>,
    /// The TV did not answer at all.
    pub offline: bool,
}

fn client(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    // The TV presents a self-signed certificate; this connection only goes
    // to the address the person entered, on their own network.
    reqwest::blocking::Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout.min(Duration::from_secs(5)))
        .danger_accept_invalid_certs(true)
        // The TV's server rejects lower-case header names with 400.
        .http1_title_case_headers()
        .build()
        .map_err(|error| error.to_string())
}

fn request(
    address: &str,
    method: &str,
    params: Option<Map<String, Value>>,
    timeout: Duration,
) -> Result<Value, String> {
    let mut body = json!({ "jsonrpc": "2.0", "id": 1, "method": method });
    if let Some(params) = params {
        body["params"] = Value::Object(params);
    }
    let response = client(timeout)?
        .post(format!("https://{address}:{PORT}/"))
        .header("Accept", "application/json")
        .json(&body)
        .send()
        .map_err(|error| {
            if error.is_connect() {
                "Cannot reach IP Control on the TV. Check that IP Remote is on and the TV is reachable".to_string()
            } else if error.is_timeout() {
                "The TV did not answer in time".to_string()
            } else {
                format!("Cannot talk to the TV: {error}")
            }
        })?;
    if !response.status().is_success() {
        return Err(format!("The TV answered with status {}", response.status()));
    }
    let reply: Value = response
        .json()
        .map_err(|_| "Unexpected answer from the TV".to_string())?;
    if let Some(result) = reply.get("result") {
        return Ok(result.clone());
    }
    let error = reply.get("error").unwrap_or(&reply);
    Err(describe_error(error.get("code").and_then(Value::as_i64)))
}

fn describe_error(code: Option<i64>) -> String {
    match code {
        Some(-32010 | -32700) => "The TV refused the pairing. Pair IP Control again".into(),
        Some(-32601) => "The TV does not offer this command right now".into(),
        Some(-32002) => "The TV refused this value in its current state".into(),
        Some(-32003) => "The TV cannot do this right now".into(),
        Some(-32001) => "This TV does not support this command".into(),
        Some(code) => format!("The TV reported error {code}"),
        None => "Unexpected answer from the TV".into(),
    }
}

fn call(address: &str, token: &str, method: &str, value: Option<(&str, Value)>) -> Result<Value, String> {
    call_within(address, token, method, value, CALL_TIMEOUT)
}

fn call_within(
    address: &str,
    token: &str,
    method: &str,
    value: Option<(&str, Value)>,
    timeout: Duration,
) -> Result<Value, String> {
    let mut params = Map::new();
    params.insert("AccessToken".into(), Value::String(token.into()));
    if let Some((key, value)) = value {
        params.insert(key.into(), value);
    }
    request(address, method, Some(params), timeout)
}

fn field(result: &Value, key: &str) -> Result<Value, String> {
    result
        .get(key)
        .cloned()
        .ok_or_else(|| "Unexpected answer from the TV".to_string())
}

/// Shows the Allow prompt on the TV and returns the token once accepted.
pub fn pair(address: &str) -> Result<String, String> {
    let result = request(address, "createAccessToken", None, PAIRING_TIMEOUT).map_err(|error| {
        if error.contains("in time") {
            "No answer on the TV. Accept the prompt within 45 seconds, with the TV on".to_string()
        } else {
            error
        }
    })?;
    result
        .get("AccessToken")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "The TV did not give an access token".to_string())
}

/// Presses a remote key by its IP Control name, such as `exit` or `menu`.
pub fn remote_key(address: &str, token: &str, key: &str) -> Result<(), String> {
    call(address, token, "remoteKeyControl", Some(("remoteKey", json!(key)))).map(|_| ())
}

/// Turns the TV on (from standby) or off (to standby).
pub fn set_power(address: &str, token: &str, on: bool) -> Result<(), String> {
    let value = if on { "powerOn" } else { "powerOff" };
    call(address, token, "powerControl", Some(("power", json!(value)))).map(|_| ())
}

pub fn power_on(address: &str, token: &str) -> Result<bool, String> {
    power_on_within(address, token, CALL_TIMEOUT)
}

/// Like `set_power`, giving up after `timeout`.
pub fn set_power_within(address: &str, token: &str, on: bool, timeout: Duration) -> Result<(), String> {
    let value = if on { "powerOn" } else { "powerOff" };
    call_within(address, token, "powerControl", Some(("power", json!(value))), timeout).map(|_| ())
}

/// Like `power_on`, giving up after `timeout`.
pub fn power_on_within(address: &str, token: &str, timeout: Duration) -> Result<bool, String> {
    let result = call_within(address, token, "powerControl", None, timeout)?;
    Ok(field(&result, "power")?.as_str() == Some("powerOn"))
}

pub fn backlight(address: &str, token: &str) -> Result<u8, String> {
    let result = call(address, token, "backlightControl", None)?;
    number(&field(&result, "backlight")?)
}

/// Sets the panel brightness and returns what the TV reports afterwards.
pub fn set_backlight(address: &str, token: &str, value: u8) -> Result<u8, String> {
    let value = value.min(BACKLIGHT_MAX);
    let result = call(address, token, "backlightControl", Some(("backlight", json!(value))))?;
    number(&field(&result, "backlight")?)
}

pub fn input(address: &str, token: &str) -> Result<String, String> {
    let result = call(address, token, "inputSourceControl", None)?;
    field(&result, "inputSource")?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "Unexpected answer from the TV".to_string())
}

pub fn set_input(address: &str, token: &str, input: &str) -> Result<(), String> {
    call(address, token, "inputSourceControl", Some(("inputSource", json!(input)))).map(|_| ())
}

/// Reads power, brightness and input. Brightness and input are left out
/// when the TV is in standby or does not answer them.
pub fn read_state(address: &str, token: &str) -> Result<TvState, String> {
    let power_on = power_on(address, token)?;
    let mut state = TvState {
        power_on: Some(power_on),
        ..TvState::default()
    };
    if power_on {
        state.backlight = backlight(address, token).ok();
        state.input = input(address, token).ok();
    }
    Ok(state)
}

// ------------------------------------------------------- Picture settings

/// How a picture setting is changed.
#[derive(Clone, Copy, Debug)]
pub enum PictureKind {
    /// One of these values (as the TV names them, label shown).
    Choice(&'static [(&'static str, &'static str)]),
    /// A whole number in this range.
    Level(i64, i64),
}

/// A picture setting the app offers, by its IP Control method and field.
#[derive(Clone, Copy, Debug)]
pub struct PictureSetting {
    pub method: &'static str,
    pub field: &'static str,
    pub label: &'static str,
    pub kind: PictureKind,
}

const fn choice(
    method: &'static str,
    field: &'static str,
    label: &'static str,
    values: &'static [(&'static str, &'static str)],
) -> PictureSetting {
    PictureSetting { method, field, label, kind: PictureKind::Choice(values) }
}

const fn level(method: &'static str, field: &'static str, label: &'static str, min: i64, max: i64) -> PictureSetting {
    PictureSetting { method, field, label, kind: PictureKind::Level(min, max) }
}

/// Picture mode. Its values depend on the input: an input the TV treats as
/// a PC offers other modes than a video input (measured on an S90F).
pub const PICTURE_MODE: PictureSetting = choice("pictureModeControl", "pictureMode", "Picture mode", &[]);

/// The modes offered for the mode the TV is in now.
pub fn picture_modes(current: &str) -> Vec<(String, String)> {
    let pc: &[(&str, &str)] = &[("Entertainment", "Entertainment"), ("StandardPC", "Standard (PC)")];
    let video: &[(&str, &str)] = &[
        ("Dynamic", "Dynamic"),
        ("Standard", "Standard"),
        ("Movie", "Movie"),
        ("FilmmakerMode", "Filmmaker Mode"),
        ("Eco", "Eco"),
    ];
    let list = if pc.iter().any(|(value, _)| *value == current) { pc } else { video };
    let mut modes: Vec<(String, String)> =
        list.iter().map(|(value, label)| ((*value).to_string(), (*label).to_string())).collect();
    // HDR variants and modes this list does not know still show.
    if !current.is_empty() && !modes.iter().any(|(value, _)| value == current) {
        modes.push((current.to_string(), mode_label(current)));
    }
    modes
}

fn mode_label(value: &str) -> String {
    let (base, suffix) = value
        .strip_suffix("HDR")
        .map_or((value, ""), |base| (base, " HDR"));
    let base = match base {
        "FilmmakerMode" => "Filmmaker Mode",
        "StandardPC" => "Standard (PC)",
        other => other,
    };
    format!("{base}{suffix}")
}

/// Settings next to the picture mode, with the values the S90F accepts.
pub const PICTURE_OPTIONS: [PictureSetting; 5] = [
    choice(
        "colorToneControl",
        "colorTone",
        "Color tone",
        &[("Cool", "Cool"), ("Standard", "Standard"), ("Warm1", "Warm 1"), ("Warm2", "Warm 2")],
    ),
    choice("gameModeControl", "gameMode", "Game mode", &[("Off", "Off"), ("On", "On"), ("Auto", "Auto")]),
    choice(
        "peakBrightnessControl",
        "peakBrightness",
        "Peak brightness",
        &[("Off", "Off"), ("Medium", "Medium"), ("High", "High")],
    ),
    choice(
        "contrastEnhancerControl",
        "contrastEnhancer",
        "Contrast enhancer",
        &[("Off", "Off"), ("Low", "Low"), ("High", "High")],
    ),
    choice(
        "energySavingSolutionControl",
        "energySavingSolution",
        "Energy saving",
        &[("Off", "Off"), ("On", "On")],
    ),
];

/// Picture adjustments, with the ranges the S90F accepts.
pub const PICTURE_LEVELS: [PictureSetting; 5] = [
    level("contrastControl", "contrast", "Contrast", 0, 50),
    level("brightnessControl", "brightness", "Shadow detail", -5, 5),
    level("sharpnessControl", "sharpness", "Sharpness", 0, 20),
    level("colorControl", "color", "Color", 0, 50),
    level("tintControl", "tint", "Tint (G/R)", -15, 15),
];

/// The picture setting with this field name.
pub fn picture_setting(field: &str) -> Option<PictureSetting> {
    std::iter::once(PICTURE_MODE)
        .chain(PICTURE_OPTIONS)
        .chain(PICTURE_LEVELS)
        .find(|setting| setting.field == field)
}

/// Picture values by field name, as the TV sent them.
pub type Picture = std::collections::BTreeMap<String, Value>;

/// Reads the picture mode, the options and the adjustments. A setting the
/// TV does not answer is left out.
pub fn read_picture(address: &str, token: &str) -> Result<Picture, String> {
    let mut picture = Picture::new();
    // One call for every adjustment.
    let levels = call(address, token, "getVideoStates", None)?;
    for setting in PICTURE_LEVELS {
        if let Some(value) = levels.get(setting.field) {
            picture.insert(setting.field.to_string(), value.clone());
        }
    }
    for setting in std::iter::once(PICTURE_MODE).chain(PICTURE_OPTIONS) {
        if let Ok(result) = call(address, token, setting.method, None)
            && let Some(value) = result.get(setting.field)
        {
            picture.insert(setting.field.to_string(), value.clone());
        }
    }
    Ok(picture)
}

/// Reads one picture setting.
pub fn picture_value(address: &str, token: &str, setting: &PictureSetting) -> Result<Value, String> {
    let result = call(address, token, setting.method, None)?;
    field(&result, setting.field)
}

/// Changes one picture setting; returns the value the TV confirmed.
pub fn set_picture(address: &str, token: &str, setting: &PictureSetting, value: Value) -> Result<Value, String> {
    let result = call(address, token, setting.method, Some((setting.field, value)))?;
    field(&result, setting.field)
}

/// A level as a number; some models send numeric strings.
pub fn level_value(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}
/// Values arrive as numbers or, on some models, as numeric strings.
fn number(value: &Value) -> Result<u8, String> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        .and_then(|value| u8::try_from(value).ok())
        .ok_or_else(|| "Unexpected answer from the TV".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_and_numeric_strings() {
        assert_eq!(number(&json!(20)), Ok(20));
        assert_eq!(number(&json!("15")), Ok(15));
        assert!(number(&json!("high")).is_err());
        assert!(number(&json!(300)).is_err());
    }

    #[test]
    fn offers_the_modes_of_the_current_input() {
        let pc = picture_modes("Entertainment");
        assert_eq!(pc.len(), 2);
        let video = picture_modes("StandardHDR");
        assert!(video.iter().any(|(value, label)| value == "StandardHDR" && label == "Standard HDR"));
        assert_eq!(level_value(&json!("-3")), Some(-3));
    }

    #[test]
    fn explains_refused_tokens() {
        assert!(describe_error(Some(-32010)).contains("Pair"));
        assert!(describe_error(Some(-32700)).contains("Pair"));
    }

    /// Reads a real TV; run with LTF_TV_ADDRESS and LTF_TV_TOKEN set and
    /// `--ignored`. Changes nothing on the TV.
    #[test]
    #[ignore]
    fn reads_a_real_tv() {
        let address = std::env::var("LTF_TV_ADDRESS").expect("LTF_TV_ADDRESS");
        let token = std::env::var("LTF_TV_TOKEN").expect("LTF_TV_TOKEN");
        let state = read_state(&address, &token).expect("read state");
        println!("{state:?}");
        assert!(state.power_on.is_some());
    }

    /// Reads the picture settings of the first paired TV with the app's own
    /// pairing and writes each one back unchanged (nothing visible
    /// changes). Run with `--ignored`.
    #[test]
    #[ignore]
    fn probes_picture_settings() {
        let settings = crate::settings::load().expect("settings");
        let credentials = crate::credentials::load().expect("credentials");
        let device = settings.devices.first().expect("a TV");
        let token = credentials.ip_tokens.get(&device.id).expect("paired");
        let address = &device.address;
        let fields = [
            ("pictureModeControl", "pictureMode"),
            ("colorToneControl", "colorTone"),
            ("energySavingSolutionControl", "energySavingSolution"),
            ("peakBrightnessControl", "peakBrightness"),
            ("contrastEnhancerControl", "contrastEnhancer"),
            ("gameModeControl", "gameMode"),
            ("contrastControl", "contrast"),
            ("brightnessControl", "brightness"),
            ("sharpnessControl", "sharpness"),
            ("colorControl", "color"),
            ("tintControl", "tint"),
        ];
        println!("getTVStates {:?}", call(address, token, "getTVStates", None));
        println!("getVideoStates {:?}", call(address, token, "getVideoStates", None));
        for (method, field) in fields {
            let read = call(address, token, method, None);
            print!("{method} read {read:?}");
            if let Ok(value) = &read
                && let Some(current) = value.get(field)
            {
                print!(" | echo {:?}", call(address, token, method, Some((field, current.clone()))));
            }
            println!();
        }
        if let Ok(values) = std::env::var("LTF_TRY") {
            // method:field:value1,value2 — then the original value is restored.
            let mut parts = values.splitn(3, ':');
            let (method, field, list) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
            let original = call(address, token, method, None).ok().and_then(|value| value.get(field).cloned());
            for value in list.split(',') {
                let value = value.parse::<i64>().map_or_else(|_| json!(value), |number| json!(number));
                println!("try {method} {value} -> {:?}", call(address, token, method, Some((field, value.clone()))));
                std::thread::sleep(Duration::from_millis(1500));
            }
            if let Some(original) = original {
                println!("restore {original} -> {:?}", call(address, token, method, Some((field, original.clone()))));
            }
        }
    }
}
