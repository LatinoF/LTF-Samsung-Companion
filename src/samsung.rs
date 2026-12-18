//! Samsung Tizen TV local network client.
//!
//! Only the commands documented for the local `samsung.remote.control`
//! WebSocket channel and its REST status endpoint are used here. Picture
//! settings such as brightness, game mode, pixel shift, or logo brightness
//! have no documented equivalent in this API and are not implemented as a
//! command; see the project's findings document.

use serde::Deserialize;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub const REST_PORT: u16 = 8001;
pub const WS_PORT: u16 = 8002;

/// Raw device info from the REST status endpoint. Kept as a JSON value
/// instead of a rigid struct, since the exact schema is not an officially
/// published contract.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub raw: serde_json::Value,
}

impl DeviceInfo {
    pub fn name(&self) -> Option<&str> {
        self.raw
            .pointer("/device/name")
            .or_else(|| self.raw.get("name"))
            .and_then(|value| value.as_str())
    }
    pub fn model(&self) -> Option<&str> {
        self.raw
            .pointer("/device/modelName")
            .and_then(|value| value.as_str())
    }
    pub fn tizen_version(&self) -> Option<&str> {
        self.raw
            .pointer("/device/TizenVersion")
            .or_else(|| self.raw.pointer("/device/tizenVersion"))
            .and_then(|value| value.as_str())
    }
    pub fn wifi_mac(&self) -> Option<&str> {
        self.raw
            .pointer("/device/wifiMac")
            .and_then(|value| value.as_str())
    }
    /// "on" or "standby"; missing on some models.
    pub fn power_state(&self) -> Option<&str> {
        self.raw
            .pointer("/device/PowerState")
            .and_then(|value| value.as_str())
    }
    pub fn token_auth_support(&self) -> bool {
        self.raw
            .pointer("/device/TokenAuthSupport")
            .or_else(|| self.raw.pointer("/device/tokenAuthSupport"))
            .and_then(|value| value.as_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("true"))
    }
}

/// Reads device identity and current status over REST. Works whether the TV
/// is awake or in network-standby, on supported models.
pub fn fetch_info(address: &str, timeout: Duration) -> Result<DeviceInfo, String> {
    let url = format!("http://{address}:{REST_PORT}/api/v2/");
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(&url)
        .send()
        .map_err(|error| format!("Cannot reach the TV: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("The TV responded with status {}", response.status()));
    }
    let raw: serde_json::Value = response
        .json()
        .map_err(|error| format!("Unexpected response from the TV: {error}"))?;
    Ok(DeviceInfo { raw })
}

/// Outcome of sending a key: whether a new pairing token was issued.
pub struct KeySendResult {
    /// Present only the first time a TV approves pairing.
    pub new_token: Option<String>,
}

#[derive(Deserialize)]
struct ChannelEvent {
    event: String,
    data: Option<ChannelEventData>,
}

#[derive(Deserialize)]
struct ChannelEventData {
    token: Option<String>,
}

/// Connects to the TV's remote-control channel, pairs if needed (the TV
/// shows an on-screen Allow/Deny prompt the first time; `pairing_timeout`
/// must be long enough for a person to react to it), and sends one key.
///
/// `key` is a `KEY_*` name as documented for this channel, for example
/// `KEY_POWER` or `KEY_PANNEL_POWER`.
pub fn send_key(
    address: &str,
    token: Option<&str>,
    key: &str,
    app_name: &str,
    pairing_timeout: Duration,
) -> Result<KeySendResult, String> {
    use base64::Engine;
    let encoded_name = base64::engine::general_purpose::STANDARD.encode(app_name);
    let mut url = format!(
        "wss://{address}:{WS_PORT}/api/v2/channels/samsung.remote.control?name={encoded_name}"
    );
    if let Some(token) = token {
        url.push_str("&token=");
        url.push_str(token);
    }

    let host_port = format!("{address}:{WS_PORT}");
    let socket_addr = host_port
        .to_socket_addrs()
        .map_err(|error| format!("Cannot resolve the TV address: {error}"))?
        .next()
        .ok_or("Cannot resolve the TV address")?;
    let stream = TcpStream::connect_timeout(&socket_addr, pairing_timeout.min(Duration::from_secs(10)))
        .map_err(|error| format!("Cannot connect to the TV: {error}"))?;
    stream
        .set_read_timeout(Some(pairing_timeout))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(pairing_timeout))
        .map_err(|error| error.to_string())?;

    let request = tungstenite::client::IntoClientRequest::into_client_request(url.as_str())
        .map_err(|error| error.to_string())?;
    let (mut socket, _response) = tungstenite::client_tls(request, stream)
        .map_err(|error| format!("Cannot open the TV's control channel: {error}"))?;

    let mut new_token = None;
    // The first message is the channel's own connect/unauthorized event, not
    // a reply to our command; the TV only sends it once per connection.
    match read_json_message(&mut socket) {
        Ok(Some(event)) if event.event == "ms.channel.connect" => {
            new_token = event.data.and_then(|data| data.token);
        }
        Ok(Some(event)) if event.event.contains("unauthorized") => {
            return Err("Pairing was denied on the TV".into());
        }
        Ok(_) => {}
        Err(error) => return Err(error),
    }

    let command = serde_json::json!({
        "method": "ms.remote.control",
        "params": {
            "Cmd": "Click",
            "DataOfCmd": key,
            "Option": "false",
            "TypeOfRemote": "SendRemoteKey",
        }
    });
    socket
        .send(tungstenite::Message::Text(command.to_string().into()))
        .map_err(|error| format!("Cannot send the key to the TV: {error}"))?;
    let _ = socket.close(None);
    Ok(KeySendResult { new_token })
}

fn read_json_message(
    socket: &mut tungstenite::WebSocket<impl Read + Write>,
) -> Result<Option<ChannelEvent>, String> {
    match socket.read() {
        Ok(tungstenite::Message::Text(text)) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| format!("Unexpected message from the TV: {error}")),
        Ok(_) => Ok(None),
        Err(error) => Err(format!("Cannot read from the TV: {error}")),
    }
}
