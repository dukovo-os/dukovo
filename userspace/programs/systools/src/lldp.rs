// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LLDP's messages (IEEE 802.1AB): what the machine at the other end of a
//! cable says of itself, and what this one says.
//!
//! The kernel keeps the frames each card heard, which the card's `lldp`
//! file in `/kernel/class/net` gives, and sends this machine's own, which
//! netd(8) writes with [`unit`] (ADR 0678). network(8)'s `ports` shows
//! what [`read`] makes of the file.
//!
//! The frames come from whatever the cable goes to, so every length in
//! them is checked and every text cleaned before anyone sees it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::Serialize;

/// The type of LLDP's frames.
const ETHERTYPE: [u8; 2] = [0x88, 0xcc];

/// The bytes of an Ethernet header.
const HEADER: usize = 14;

/// The most bytes of a text that are kept: the longest the standard lets a
/// name or a description be.
const TEXT_MAX: usize = 255;

/// The seconds the machine's own message holds for, four of the kernel's
/// half minutes between frames, as the standard has it.
const TTL: u16 = 120;

/// The types of the fields of a message, IEEE 802.1AB table 8-1.
const END: u8 = 0;
const CHASSIS: u8 = 1;
const PORT: u8 = 2;
const TIME_TO_LIVE: u8 = 3;
const PORT_DESCRIPTION: u8 = 4;
const SYSTEM_NAME: u8 = 5;
const SYSTEM_DESCRIPTION: u8 = 6;
const CAPABILITIES: u8 = 7;
const MANAGEMENT: u8 = 8;
const ORGANIZATION: u8 = 127;

/// The subtypes of a chassis's and a port's names that are not text.
const CHASSIS_MAC: u8 = 4;
const CHASSIS_ADDRESS: u8 = 5;
const PORT_MAC: u8 = 3;
const PORT_ADDRESS: u8 = 4;
/// A port named by its interface's name, which the machine's own is.
const PORT_NAME: u8 = 5;

/// IEEE 802.1's organization code with its subtype for the port's VLAN.
const PORT_VLAN: [u8; 4] = [0x00, 0x80, 0xc2, 1];

/// The bits of the capabilities that say a bridge, which a switch is, and
/// an end station.
const BRIDGE: u16 = 1 << 2;
const STATION: u16 = 1 << 7;

/// What the other end of a cable says of itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Neighbor {
    /// The machine, by its MAC address or a text of its own.
    pub chassis: String,
    /// The port the cable is in, as the machine names it.
    pub port: String,
    /// What the port is for, if someone said.
    pub port_description: Option<String>,
    /// The machine's name.
    pub name: Option<String>,
    /// Whether it says that it works as a switch.
    pub is_switch: bool,
    /// What the machine is and runs.
    pub system: Option<String>,
    /// An address it is managed at.
    pub address: Option<IpAddr>,
    /// The VLAN of the port's untagged frames.
    pub vlan: Option<u16>,
    /// The seconds the message holds for.
    pub ttl: u16,
    /// The seconds since it came.
    pub age: u64,
}

/// Reads a whole frame, its Ethernet header first: None for one that is
/// not LLDP's, or that does not say which machine and port it is from and
/// how long that holds.
pub fn parse(frame: &[u8]) -> Option<Neighbor> {
    if frame.get(12..HEADER)? != ETHERTYPE {
        return None;
    }
    let mut rest = &frame[HEADER..];
    let (mut chassis, mut port, mut ttl) = (None, None, None);
    let (mut port_description, mut name, mut system) = (None, None, None);
    let (mut address, mut vlan, mut is_switch) = (None, None, false);
    while let Some((head, after)) = rest.split_first_chunk::<2>() {
        let head = u16::from_be_bytes(*head);
        let kind = (head >> 9) as u8;
        // A field longer than what is left ends the message.
        let Some((value, after)) = after.split_at_checked(usize::from(head & 0x1ff)) else {
            break;
        };
        rest = after;
        match kind {
            END => break,
            CHASSIS => chassis = chassis.or_else(|| named(value, CHASSIS_MAC, CHASSIS_ADDRESS)),
            PORT => port = port.or_else(|| named(value, PORT_MAC, PORT_ADDRESS)),
            TIME_TO_LIVE => {
                ttl = ttl.or_else(|| value.first_chunk().map(|&bytes| u16::from_be_bytes(bytes)));
            }
            PORT_DESCRIPTION => port_description = port_description.or_else(|| text(value)),
            SYSTEM_NAME => name = name.or_else(|| text(value)),
            SYSTEM_DESCRIPTION => system = system.or_else(|| text(value)),
            CAPABILITIES => {
                // What it can do, then what of that is turned on.
                if let Some(&[_, _, high, low]) = value.first_chunk() {
                    is_switch |= u16::from_be_bytes([high, low]) & BRIDGE != 0;
                }
            }
            MANAGEMENT => address = address.or_else(|| management(value)),
            ORGANIZATION => {
                if let Some(&[high, low]) = value.strip_prefix(&PORT_VLAN) {
                    // 0 says the port has none.
                    vlan = vlan.or(Some(u16::from_be_bytes([high, low])).filter(|&id| id != 0));
                }
            }
            _ => {}
        }
    }
    Some(Neighbor {
        chassis: chassis?,
        port: port?,
        port_description,
        name,
        is_switch,
        system,
        address,
        vlan,
        ttl: ttl?,
        age: 0,
    })
}

/// Reads a card's `lldp` file, a line for each neighbor: how many seconds
/// ago its newest frame came, and the frame in hexadecimal. The newest
/// first, and none whose message no longer holds, or that said it is
/// going (a time to live of 0).
pub fn read(text: &str) -> Vec<Neighbor> {
    let mut neighbors: Vec<Neighbor> = text
        .lines()
        .filter_map(|line| {
            let (age, frame) = line.split_once(' ')?;
            let age = age.parse().ok()?;
            let neighbor = parse(&unhex(frame)?)?;
            let holds = neighbor.ttl != 0 && age <= u64::from(neighbor.ttl);
            holds.then_some(Neighbor { age, ..neighbor })
        })
        .collect();
    neighbors.sort_by_key(|neighbor| neighbor.age);
    neighbors
}

/// The message this machine sends out of the card with the MAC address
/// `mac` and the name `interface`, without the Ethernet header, which the
/// kernel writes.
pub fn unit(mac: [u8; 6], interface: &str, host: &str) -> Vec<u8> {
    let mut unit = Vec::new();
    field(&mut unit, CHASSIS, &[&[CHASSIS_MAC], &mac]);
    field(&mut unit, PORT, &[&[PORT_NAME], cut(interface)]);
    field(&mut unit, TIME_TO_LIVE, &[&TTL.to_be_bytes()]);
    field(&mut unit, SYSTEM_NAME, &[cut(host)]);
    field(&mut unit, SYSTEM_DESCRIPTION, &[b"Dukovo"]);
    // What it can do, then what of that is turned on.
    field(&mut unit, CAPABILITIES, &[&STATION.to_be_bytes(), &STATION.to_be_bytes()]);
    field(&mut unit, END, &[]);
    unit
}

/// `text`'s first bytes, at most [`TEXT_MAX`].
fn cut(text: &str) -> &[u8] {
    &text.as_bytes()[..text.len().min(TEXT_MAX)]
}

/// Adds a field of `parts`, which are at most 511 bytes together.
fn field(unit: &mut Vec<u8>, kind: u8, parts: &[&[u8]]) {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let head = u16::from(kind) << 9 | length as u16;
    unit.extend(head.to_be_bytes());
    parts.iter().for_each(|part| unit.extend(*part));
}

/// The name of a chassis or a port: a subtype, then a MAC address, a
/// network address with its family first, or text.
fn named(value: &[u8], mac: u8, network: u8) -> Option<String> {
    let (&subtype, id) = value.split_first()?;
    if subtype == mac
        && let Ok(mac) = <[u8; 6]>::try_from(id)
    {
        let [a, b, c, d, e, f] = mac;
        return Some(format!("{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}"));
    }
    if subtype == network
        && let Some(ip) = ip_address(id)
    {
        return Some(ip.to_string());
    }
    text(id)
}

/// An address after its family, IANA's numbers: 1 for IPv4, 2 for IPv6.
fn ip_address(bytes: &[u8]) -> Option<IpAddr> {
    match bytes.split_first()? {
        (1, ip) => Some(IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(ip).ok()?))),
        (2, ip) => Some(IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(ip).ok()?))),
        _ => None,
    }
}

/// The address of a management address field: the length of the address
/// with its family, then those, then what it is an address of.
fn management(value: &[u8]) -> Option<IpAddr> {
    let (&length, rest) = value.split_first()?;
    ip_address(rest.get(..usize::from(length))?)
}

/// A text of the other end's, made safe to show: at most [`TEXT_MAX`]
/// bytes of it, with what is not UTF-8 and what would steer a terminal
/// replaced. None if nothing is left.
fn text(bytes: &[u8]) -> Option<String> {
    let bytes = &bytes[..bytes.len().min(TEXT_MAX)];
    let shown: String = String::from_utf8_lossy(bytes)
        // Some switches send the NUL that ends a C string.
        .trim_end_matches('\0')
        .chars()
        .map(|c| match c {
            '\t' | '\n' | '\r' => ' ',
            // Controls, and the marks that reorder what follows them.
            c if c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                char::REPLACEMENT_CHARACTER
            }
            c => c,
        })
        .collect();
    let shown = shown.trim();
    (!shown.is_empty()).then(|| shown.to_string())
}

/// The bytes that `hex` writes, two digits each.
fn unhex(hex: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let (pairs, []) = hex.trim_end().as_bytes().as_chunks::<2>() else {
        return None;
    };
    pairs.iter().map(|&[high, low]| Some((digit(high)? << 4 | digit(low)?) as u8)).collect()
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    /// A frame that holds `unit`.
    fn frame(unit: &[u8]) -> Vec<u8> {
        let mut frame = vec![0x01, 0x80, 0xc2, 0, 0, 0x0e, 2, 0, 0, 0, 0, 9];
        frame.extend(ETHERTYPE);
        frame.extend(unit);
        frame
    }

    /// A message of these fields.
    fn message(fields: &[(u8, &[u8])]) -> Vec<u8> {
        let mut unit = Vec::new();
        for &(kind, value) in fields {
            field(&mut unit, kind, &[value]);
        }
        frame(&unit)
    }

    /// A switch's message.
    fn switch(ttl: u16) -> Vec<u8> {
        message(&[
            (CHASSIS, &[4, 0x00, 0x1e, 0xc9, 0xb4, 0x00, 0x01]),
            (PORT, b"\x05Te1/0/12"),
            (TIME_TO_LIVE, &ttl.to_be_bytes()),
            (PORT_DESCRIPTION, b"rack 4"),
            (SYSTEM_NAME, b"core-b4\0"),
            (SYSTEM_DESCRIPTION, b"Switch OS\nVersion 2"),
            // It can route too, which is not turned on.
            (CAPABILITIES, &[0, 0x14, 0, 0x04]),
            (MANAGEMENT, &[5, 1, 10, 0, 0, 2, 2, 0, 0, 0, 1, 0]),
            (ORGANIZATION, &[0x00, 0x80, 0xc2, 1, 0, 20]),
            (ORGANIZATION, &[0x00, 0x12, 0x0f, 1, 0, 0]),
            (END, &[]),
        ])
    }

    fn line(age: u64, frame: &[u8]) -> String {
        let mut line = format!("{age} ");
        for byte in frame {
            let _ = write!(line, "{byte:02x}");
        }
        line + "\n"
    }

    #[test]
    fn a_switchs_message_names_the_switch_and_the_port() {
        let neighbor = parse(&switch(120)).unwrap();
        assert_eq!(neighbor.chassis, "00:1e:c9:b4:00:01");
        assert_eq!(neighbor.port, "Te1/0/12");
        assert_eq!(neighbor.port_description.as_deref(), Some("rack 4"));
        assert_eq!(neighbor.name.as_deref(), Some("core-b4"));
        assert_eq!(neighbor.system.as_deref(), Some("Switch OS Version 2"));
        assert_eq!(neighbor.address, Some(IpAddr::from([10, 0, 0, 2])));
        assert!(neighbor.is_switch);
        assert_eq!((neighbor.vlan, neighbor.ttl, neighbor.age), (Some(20), 120, 0));
    }

    #[test]
    fn names_may_be_addresses_and_texts_are_made_safe() {
        let neighbor = parse(&message(&[
            (CHASSIS, &[5, 1, 192, 0, 2, 7]),
            (PORT, &[3, 2, 0, 0, 0, 0, 1]),
            (TIME_TO_LIVE, &[0, 120]),
            (SYSTEM_NAME, b"a\x1b[31mb\xff\xe2\x80\xae"),
            (SYSTEM_DESCRIPTION, &[b'x'; 400]),
            (PORT_DESCRIPTION, b"   "),
        ]))
        .unwrap();
        assert_eq!(neighbor.chassis, "192.0.2.7");
        assert_eq!(neighbor.port, "02:00:00:00:00:01");
        assert_eq!(neighbor.name.as_deref(), Some("a\u{fffd}[31mb\u{fffd}\u{fffd}"));
        assert_eq!(neighbor.system.map(|system| system.len()), Some(255));
        assert_eq!(
            (neighbor.port_description, neighbor.vlan, neighbor.address),
            (None, None, None)
        );
    }

    #[test]
    fn what_does_not_say_who_and_how_long_is_nothing() {
        let good = switch(120);
        let mut other = good.clone();
        other[12] = 0x08;
        assert_eq!(parse(&other), None);
        assert_eq!(parse(&message(&[(CHASSIS, b"\x07a"), (PORT, b"\x07b")])), None);
        assert_eq!(parse(&message(&[(PORT, b"\x07b"), (TIME_TO_LIVE, &[0, 1])])), None);
        assert_eq!(parse(&[]), None);
        // Cut anywhere, it says what it got to, or nothing.
        for end in 0..good.len() {
            let _ = parse(&good[..end]);
        }
    }

    #[test]
    fn the_file_gives_the_neighbors_that_hold_newest_first() {
        let text = [
            line(50, &switch(120)),
            line(5, &switch(60)),
            line(61, &switch(60)),
            line(1, &switch(0)),
            "7 0188c".to_string(),
            "soon 00".to_string(),
        ]
        .concat();
        let ages: Vec<u64> = read(&text).iter().map(|neighbor| neighbor.age).collect();
        assert_eq!(ages, [5, 50]);
        assert_eq!(read(""), []);
    }

    #[test]
    fn what_the_machine_says_reads_back() {
        let neighbor =
            parse(&frame(&unit([0x52, 0x54, 0, 0x12, 0x34, 0x56], "net0", "nas"))).unwrap();
        assert_eq!(neighbor.chassis, "52:54:00:12:34:56");
        assert_eq!(neighbor.port, "net0");
        assert_eq!(neighbor.name.as_deref(), Some("nas"));
        assert_eq!((neighbor.system.as_deref(), neighbor.ttl), (Some("Dukovo"), 120));
        assert!(!neighbor.is_switch);
        // A name longer than a field takes is cut.
        let long = "x".repeat(600);
        let cut = parse(&frame(&unit([2; 6], "net0", &long))).unwrap();
        assert_eq!(cut.name.map(|name| name.len()), Some(255));
    }

    #[test]
    fn no_bytes_at_all_make_it_panic() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let good = switch(120);
        for _ in 0..20_000 {
            let mut bytes = good.clone();
            for _ in 0..=next() % 6 {
                let at = next() as usize % bytes.len();
                bytes[at] = next() as u8;
            }
            bytes.truncate(next() as usize % (bytes.len() + 1));
            let _ = parse(&bytes);
            let _ = read(&String::from_utf8_lossy(&bytes));
            let _ = read(&line(next() % 200, &bytes));
        }
    }
}
