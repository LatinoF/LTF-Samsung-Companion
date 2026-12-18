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
}

/// A Samsung TV found on the network or at an address the person typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoundTv {
    pub address: String,
    pub name: String,
    pub model: String,
    /// Wi-Fi MAC as the TV reports it, for Wake-on-LAN.
    pub mac: String,
}

impl FoundTv {
    /// "Name — model (address)", for lists.
    pub fn label(&self) -> String {
        let name = if self.name.is_empty() { "Samsung TV" } else { &self.name };
        if self.model.is_empty() {
            format!("{name} ({})", self.address)
        } else {
            format!("{name} — {} ({})", self.model, self.address)
        }
    }
}

/// Asks the TV at `address` who it is. Fails when no Samsung TV answers.
pub fn identify(address: &str) -> Result<FoundTv, String> {
    let info = fetch_info(address, Duration::from_secs(4))
        .map_err(|_| "No Samsung TV answered at this address".to_string())?;
    let kind = info
        .raw
        .pointer("/device/type")
        .or_else(|| info.raw.get("type"))
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if !kind.to_ascii_lowercase().contains("tv") {
        return Err("The device at this address is not a Samsung TV".into());
    }
    Ok(FoundTv {
        address: address.to_string(),
        name: info.name().unwrap_or_default().to_string(),
        model: info.model().unwrap_or_default().to_string(),
        mac: info.wifi_mac().unwrap_or_default().to_ascii_uppercase(),
    })
}

/// IPv4 addresses of this PC, without loopback. A search sent from each one
/// reaches every network, since Windows would otherwise send it on a single
/// interface, often a virtual one.
fn local_addresses() -> Vec<std::net::Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetIpAddrTable, MIB_IPADDRTABLE};
    let mut size = 0u32;
    // SAFETY: the first call only reports the size needed; the second fills
    // a buffer of that size, which is read only within the count it reports.
    unsafe {
        GetIpAddrTable(std::ptr::null_mut(), &mut size, 0);
        if size == 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let table = buffer.as_mut_ptr().cast::<MIB_IPADDRTABLE>();
        if GetIpAddrTable(table, &mut size, 0) != 0 {
            return Vec::new();
        }
        let count = (*table).dwNumEntries as usize;
        std::slice::from_raw_parts((*table).table.as_ptr(), count)
            .iter()
            .map(|row| std::net::Ipv4Addr::from(u32::from_be(row.dwAddr)))
            .filter(|address| !address.is_loopback() && !address.is_unspecified())
            .collect()
    }
}

/// Samsung TVs on the local network: asked with SSDP from every interface,
/// then confirmed one by one over REST. Takes about `wait` plus a few
/// seconds.
pub fn discover(wait: Duration) -> Vec<FoundTv> {
    use std::collections::BTreeSet;
    use std::net::UdpSocket;
    const TARGETS: [&str; 3] = [
        "urn:samsung.com:device:IPControlServer:1",
        "urn:samsung.com:device:RemoteControlReceiver:1",
        "urn:dial-multiscreen-org:service:dial:1",
    ];
    let sockets: Vec<UdpSocket> = local_addresses()
        .into_iter()
        .filter_map(|local| {
            let socket = UdpSocket::bind((local, 0)).ok()?;
            socket.set_nonblocking(true).ok()?;
            for _ in 0..2 {
                for target in TARGETS {
                    let search = format!(
                        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {target}\r\n\r\n"
                    );
                    let _ = socket.send_to(search.as_bytes(), "239.255.255.250:1900");
                }
            }
            Some(socket)
        })
        .collect();
    let mut addresses = BTreeSet::new();
    let deadline = std::time::Instant::now() + wait;
    let mut buffer = [0u8; 2048];
    while std::time::Instant::now() < deadline {
        for socket in &sockets {
            while let Ok((_, from)) = socket.recv_from(&mut buffer) {
                if let std::net::IpAddr::V4(address) = from.ip() {
                    addresses.insert(address.to_string());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let lookups: Vec<_> = addresses
        .into_iter()
        .map(|address| std::thread::spawn(move || identify(&address).ok()))
        .collect();
    let mut found: Vec<FoundTv> = lookups
        .into_iter()
        .filter_map(|lookup| lookup.join().ok().flatten())
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name).then(a.address.cmp(&b.address)));
    found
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

#[cfg(test)]
mod tests {
    /// Looks for TVs on this network; run with `--ignored`. Changes nothing.
    #[test]
    #[ignore]
    fn finds_tvs_on_the_network() {
        let found = super::discover(std::time::Duration::from_secs(3));
        println!("{found:?}");
        assert!(!found.is_empty());
    }
}
