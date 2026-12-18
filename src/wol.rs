//! Wake-on-LAN magic packet sender. Layer 2 only: the TV must be on the same
//! subnet as this PC, same limitation as the LGTVCompanion reference app.

/// Parses "AA:BB:CC:DD:EE:FF" or "AA-BB-CC-DD-EE-FF".
pub fn parse_mac(value: &str) -> Result<[u8; 6], String> {
    let parts: Vec<&str> = value.split(['-', ':']).collect();
    if parts.len() != 6 {
        return Err("A MAC address must have 6 groups, separated by : or -".into());
    }
    let mut bytes = [0u8; 6];
    for (index, part) in parts.iter().enumerate() {
        bytes[index] =
            u8::from_str_radix(part, 16).map_err(|_| "Invalid MAC address".to_string())?;
    }
    Ok(bytes)
}

/// Broadcasts a Wake-on-LAN magic packet for the given MAC address.
pub fn wake(mac: &str) -> Result<(), String> {
    let mac = parse_mac(mac)?;
    let mut packet = vec![0xFFu8; 6];
    for _ in 0..16 {
        packet.extend_from_slice(&mac);
    }
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|error| error.to_string())?;
    socket
        .set_broadcast(true)
        .map_err(|error| error.to_string())?;
    socket
        .send_to(&packet, "255.255.255.255:9")
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_separators() {
        assert_eq!(
            parse_mac("AA:BB:CC:DD:EE:FF").unwrap(),
            [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]
        );
        assert_eq!(
            parse_mac("AA-BB-CC-DD-EE-FF").unwrap(),
            [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]
        );
    }

    #[test]
    fn rejects_malformed_input() {
        assert!(parse_mac("not-a-mac").is_err());
        assert!(parse_mac("AA:BB:CC:DD:EE").is_err());
    }
}
