// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Gives the machines of a test their addresses by DHCP, on a network that
//! has nothing else of the host on it.
//!
//! QEMU's user network gives addresses too, but two machines cannot talk
//! over TCP while it is on their network: it takes every segment that it
//! sees for one to itself, and resets the connection in the other machine's
//! name (libslirp's `tcp_input`, also with `restrict=on`). This is the far
//! end of a netdev ([`super::ADDRESSES`]) that joins the network instead. It
//! answers DHCP, with an address for each card and neither a router nor a
//! name server, and is silent otherwise.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

/// The server's address and its card's, which no machine has.
const SERVER: [u8; 4] = [10, 0, 2, 2];
const SERVER_MAC: [u8; 6] = [0x52, 0x55, 10, 0, 2, 2];
/// The last byte of the first card's address; the next card gets the next.
const FIRST: u8 = 15;
/// How long an address is given for, in seconds: longer than any test.
const LEASE: u32 = 86_400;
/// How long QEMU may take until it listens.
const STARTS: Duration = Duration::from_secs(10);
/// The longest frame that QEMU sends, by its own limit.
const FRAME_MAX: usize = 68 * 1024;

/// Where the DHCP message starts in a frame without IP options: after the
/// headers of Ethernet, IPv4 and UDP. In the message, the options come after
/// its fixed fields and the cookie.
const ETHERNET: usize = 14;
const MESSAGE: usize = ETHERNET + 20 + 8;
const COOKIE: [u8; 4] = [0x63, 0x82, 0x53, 0x63];
const COOKIE_AT: usize = 236;
/// The length of every reply, which is as long as the oldest clients want.
const REPLY: usize = 300;

/// The options of a message that are read or written here.
const OPTION_MASK: u8 = 1;
const OPTION_LEASE: u8 = 51;
const OPTION_KIND: u8 = 53;
const OPTION_SERVER: u8 = 54;
const OPTION_END: u8 = 255;

/// The kinds of message.
const DISCOVER: u8 = 1;
const OFFER: u8 = 2;
const REQUEST: u8 = 3;
const ACK: u8 = 5;

/// Joins the network whose netdev listens on `socket`, as soon as QEMU does,
/// and gives addresses on it until QEMU ends.
///
/// # Errors
///
/// If QEMU does not listen.
pub fn give(socket: &Path) -> Result<(), String> {
    let until = Instant::now() + STARTS;
    let mut stream = loop {
        match UnixStream::connect(socket) {
            Ok(stream) => break stream,
            Err(err) if Instant::now() >= until => {
                return Err(format!("{}: {err}", socket.display()));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    std::thread::spawn(move || {
        let mut cards = Vec::new();
        while let Ok(frame) = read_frame(&mut stream) {
            let Some(reply) = answer(&frame, &mut cards) else { continue };
            if write_frame(&mut stream, &reply).is_err() {
                return;
            }
        }
    });
    Ok(())
}

/// The next frame of QEMU's stream, which has each after its length.
fn read_frame(stream: &mut UnixStream) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length > FRAME_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut frame = vec![0; length];
    stream.read_exact(&mut frame)?;
    Ok(frame)
}

fn write_frame(stream: &mut UnixStream, frame: &[u8]) -> io::Result<()> {
    let mut bytes = (frame.len() as u32).to_be_bytes().to_vec();
    bytes.extend_from_slice(frame);
    stream.write_all(&bytes)
}

/// The DHCP message of a client in `frame`, if it holds one.
fn message(frame: &[u8]) -> Option<&[u8]> {
    let (ethernet, packet) = frame.split_at_checked(ETHERNET)?;
    let header = usize::from(packet.first()? & 0x0f) * 4;
    let udp = packet.get(header..)?;
    let to_server = ethernet[12..] == [8, 0] && packet.get(9) == Some(&17);
    let message = udp.get(8..).filter(|_| to_server && udp[2..4] == 67u16.to_be_bytes())?;
    (*message.first()? == 1 && message.get(COOKIE_AT..COOKIE_AT + 4)? == COOKIE).then_some(message)
}

/// The data of the option `wanted` among `options`.
fn option(mut options: &[u8], wanted: u8) -> Option<&[u8]> {
    loop {
        match *options {
            [0, ref rest @ ..] => options = rest,
            [OPTION_END, ..] | [] | [_] => return None,
            [kind, length, ref rest @ ..] => {
                let (data, rest) = rest.split_at_checked(usize::from(length))?;
                if kind == wanted {
                    return Some(data);
                }
                options = rest;
            }
        }
    }
}

/// What a client that sent `frame` is answered, if it asks for an address.
/// `cards` are those that asked before, in the order of their addresses.
fn answer(frame: &[u8], cards: &mut Vec<[u8; 6]>) -> Option<Vec<u8>> {
    let asked = message(frame)?;
    let kind = match option(&asked[COOKIE_AT + 4..], OPTION_KIND)? {
        [DISCOVER] => OFFER,
        [REQUEST] => ACK,
        _ => return None,
    };
    let card: [u8; 6] = asked[28..34].try_into().ok()?;
    let place = cards.iter().position(|known| *known == card).unwrap_or_else(|| {
        cards.push(card);
        cards.len() - 1
    });
    let last = FIRST.checked_add(u8::try_from(place).ok()?)?;

    let mut reply = vec![0; REPLY];
    // A reply to Ethernet's six-byte addresses, with the client's number.
    reply[..3].copy_from_slice(&[2, 1, 6]);
    reply[4..8].copy_from_slice(&asked[4..8]);
    reply[16..20].copy_from_slice(&[SERVER[0], SERVER[1], SERVER[2], last]);
    reply[28..34].copy_from_slice(&card);
    let mut options = COOKIE.to_vec();
    options.extend([OPTION_KIND, 1, kind, OPTION_SERVER, 4]);
    options.extend(SERVER);
    options.extend([OPTION_LEASE, 4]);
    options.extend(LEASE.to_be_bytes());
    options.extend([OPTION_MASK, 4, 255, 255, 255, 0, OPTION_END]);
    reply[COOKIE_AT..COOKIE_AT + options.len()].copy_from_slice(&options);
    Some(framed(&reply))
}

/// `message` from the server to every client on the network.
fn framed(message: &[u8]) -> Vec<u8> {
    let udp = (message.len() + 8) as u16;
    let mut header = vec![0x45, 0];
    header.extend((udp + 20).to_be_bytes());
    // No fragments, 64 hops, UDP, and the sum, which is made below.
    header.extend([0, 0, 0x40, 0, 64, 17, 0, 0]);
    header.extend(SERVER);
    header.extend([255; 4]);
    let sum = checksum(&header);
    header[10..12].copy_from_slice(&sum.to_be_bytes());

    let mut frame = vec![255; 6];
    frame.extend(SERVER_MAC);
    frame.extend([8, 0]);
    frame.extend(header);
    frame.extend(67u16.to_be_bytes());
    frame.extend(68u16.to_be_bytes());
    frame.extend(udp.to_be_bytes());
    // UDP needs no sum over IPv4.
    frame.extend([0, 0]);
    debug_assert_eq!(frame.len(), MESSAGE);
    frame.extend(message);
    frame
}

/// The Internet checksum of `header`, an even number of bytes.
fn checksum(header: &[u8]) -> u16 {
    let sum: u32 =
        header.as_chunks::<2>().0.iter().map(|&word| u32::from(u16::from_be_bytes(word))).sum();
    !((sum & 0xffff) + (sum >> 16)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the card `card` broadcasts to ask with a message of `kind`.
    fn asks(card: [u8; 6], kind: u8) -> Vec<u8> {
        let mut message = vec![0; COOKIE_AT];
        message[..3].copy_from_slice(&[1, 1, 6]);
        message[4..8].copy_from_slice(&[1, 2, 3, 4]);
        message[28..34].copy_from_slice(&card);
        message.extend(COOKIE);
        // Padding, another option, and then the kind.
        message.extend([0, 12, 2, b'd', b'k', OPTION_KIND, 1, kind, OPTION_END]);
        let mut frame = framed(&message);
        let ports = [0, 68, 0, 67];
        frame[MESSAGE - 8..MESSAGE - 4].copy_from_slice(&ports);
        frame
    }

    /// The kind and the address in the reply `frame`.
    fn given(frame: &[u8]) -> (u8, [u8; 4]) {
        let reply = &frame[MESSAGE..];
        assert_eq!((reply[0], &reply[4..8]), (2, &[1, 2, 3, 4][..]));
        let options = &reply[COOKIE_AT + 4..];
        assert_eq!(option(options, OPTION_SERVER), Some(&SERVER[..]));
        assert_eq!(option(options, OPTION_MASK), Some(&[255, 255, 255, 0][..]));
        assert_eq!(option(options, 3), None);
        let kind = option(options, OPTION_KIND).unwrap()[0];
        (kind, reply[16..20].try_into().unwrap())
    }

    #[test]
    fn each_card_is_offered_and_given_an_address_of_its_own() {
        let (one, two) = ([0x52, 0x54, 0, 0, 0, 1], [0x52, 0x54, 0, 0, 0, 2]);
        let mut cards = Vec::new();
        let mut ask = |card, kind| answer(&asks(card, kind), &mut cards).map(|it| given(&it));
        assert_eq!(ask(one, DISCOVER), Some((OFFER, [10, 0, 2, 15])));
        assert_eq!(ask(two, DISCOVER), Some((OFFER, [10, 0, 2, 16])));
        assert_eq!(ask(one, REQUEST), Some((ACK, [10, 0, 2, 15])));
        // A start later, the same one again.
        assert_eq!(ask(two, REQUEST), Some((ACK, [10, 0, 2, 16])));
        // A release, and the server's own kinds, are not answered.
        assert_eq!(ask(one, 7), None);
        assert_eq!(ask(one, ACK), None);
    }

    #[test]
    fn everything_else_on_the_network_is_left_alone() {
        let mut cards = Vec::new();
        let asked = asks([2; 6], DISCOVER);
        // Cut short anywhere before its kind.
        for length in 0..asked.len() - 1 {
            assert_eq!(answer(&asked[..length], &mut cards), None, "{length}");
        }
        for (at, other) in [(12, 0x86), (ETHERNET + 9, 6), (MESSAGE - 5, 53), (MESSAGE, 2)] {
            let mut frame = asked.clone();
            frame[at] = other;
            assert_eq!(answer(&frame, &mut cards), None, "{at}");
        }
        assert!(cards.is_empty());
    }

    #[test]
    fn a_replys_header_has_the_right_checksum() {
        let reply = answer(&asks([2; 6], DISCOVER), &mut Vec::new()).unwrap();
        assert_eq!(reply.len(), MESSAGE + REPLY);
        assert_eq!(checksum(&reply[ETHERNET..ETHERNET + 20]), 0);
    }
}
