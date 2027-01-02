// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::parts::sha256;

const SHA1: u16 = 0x0004;

/// A header event for the algorithms `(id, size)`.
fn header(algorithms: &[(u16, u16)]) -> Vec<u8> {
    let mut data = SPEC_ID.to_vec();
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&[0, 2, 0, 2]);
    data.extend_from_slice(&u32::try_from(algorithms.len()).unwrap().to_le_bytes());
    for (id, size) in algorithms {
        data.extend_from_slice(&id.to_le_bytes());
        data.extend_from_slice(&size.to_le_bytes());
    }
    data.push(0);
    let mut log = Vec::new();
    log.extend_from_slice(&0u32.to_le_bytes());
    log.extend_from_slice(&EV_NO_ACTION.to_le_bytes());
    log.extend_from_slice(&[0; 20]);
    log.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    log.extend_from_slice(&data);
    log
}

/// An event with a SHA-1 digest of 0xAA bytes and the SHA-256 digest of
/// `measured`.
fn event(pcr: u32, kind: u32, measured: &[u8], data: &[u8]) -> Vec<u8> {
    let mut event = Vec::new();
    event.extend_from_slice(&pcr.to_le_bytes());
    event.extend_from_slice(&kind.to_le_bytes());
    event.extend_from_slice(&2u32.to_le_bytes());
    event.extend_from_slice(&SHA1.to_le_bytes());
    event.extend_from_slice(&[0xAA; 20]);
    event.extend_from_slice(&ALG_SHA256.to_le_bytes());
    event.extend_from_slice(&sha256(measured));
    event.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    event.extend_from_slice(data);
    event
}

fn two_banks() -> Vec<u8> {
    header(&[(SHA1, 20), (ALG_SHA256, 32)])
}

fn sample() -> Vec<u8> {
    [
        two_banks(),
        event(0, 8, b"firmware", b"version"),
        event(11, 0xD, b"one", b".about\0"),
        event(11, 0xD, b"two", b"words\0"),
        event(11, EV_NO_ACTION, b"not extended", b""),
    ]
    .concat()
}

fn no_substitute(_: &[u8; 32]) -> Option<[u8; 32]> {
    None
}

#[test]
fn events_are_read() {
    let bytes = sample();
    let log = Log::parse(&bytes).unwrap();
    let events: Vec<&Event<'_>> = log.events().collect();
    assert_eq!(events.len(), 4);
    assert_eq!((events[1].pcr, events[1].kind, events[1].data), (11, 0xD, &b".about\0"[..]));
    assert_eq!(events[1].digests, [(Algorithm::Sha256, &sha256(b"one")[..])]);
}

#[test]
fn replay_extends_in_order_and_substitutes() {
    let bytes = sample();
    let log = Log::parse(&bytes).unwrap();
    let value = extend(&extend(&[0; 32], &sha256(b"one")), &sha256(b"two"));
    assert_eq!(log.replay(11, Algorithm::Sha256, &no_substitute), value);
    assert_eq!(log.replay(7, Algorithm::Sha256, &no_substitute), [0; 32]);

    let swap = |digest: &[u8; 32]| (*digest == sha256(b"one")).then(|| sha256(b"new"));
    let value = extend(&extend(&[0; 32], &sha256(b"new")), &sha256(b"two"));
    assert_eq!(log.replay(11, Algorithm::Sha256, &swap), value);
}

#[test]
fn startup_locality_sets_the_first_value_of_pcr_0() {
    for (locality, first) in [(3, 3), (4, 4), (0, 0)] {
        let mut data = STARTUP_LOCALITY.to_vec();
        data.push(locality);
        let bytes =
            [two_banks(), event(0, EV_NO_ACTION, b"", &data), event(0, 8, b"crtm", b"")].concat();
        let log = Log::parse(&bytes).unwrap();
        let mut start = [0; 32];
        start[31] = first;
        assert_eq!(
            log.replay(0, Algorithm::Sha256, &no_substitute),
            extend(&start, &sha256(b"crtm"))
        );
    }
}

/// The log of the PC Client Platform Firmware Profile's tables written out
/// field by field: a SHA-256 bank alone, and `EV_SEPARATOR` on PCR 7.
#[test]
fn bytes_of_the_profile() {
    #[rustfmt::skip]
    let mut bytes = vec![
        // TCG_PCR_EVENT: pcrIndex, eventType, digest, eventSize.
        0, 0, 0, 0,  3, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        33, 0, 0, 0,
        // TCG_EfiSpecIdEvent: signature, platformClass, version, uintnSize.
        b'S', b'p', b'e', b'c', b' ', b'I', b'D', b' ', b'E', b'v', b'e', b'n', b't', b'0', b'3', 0,
        0, 0, 0, 0,  0, 2, 0, 2,
        // numberOfAlgorithms, {sha256, 32}, vendorInfoSize.
        1, 0, 0, 0,  0x0B, 0, 32, 0,  0,
        // TCG_PCR_EVENT2: pcrIndex, eventType, count, hashAlg.
        7, 0, 0, 0,  4, 0, 0, 0,  1, 0, 0, 0,  0x0B, 0,
    ];
    // The SHA-256 of the separator's four zero bytes.
    let digest = sha256(&[0; 4]);
    assert_eq!(digest[..4], [0xdf, 0x3f, 0x61, 0x98]);
    bytes.extend_from_slice(&digest);
    bytes.extend_from_slice(&[4, 0, 0, 0, 0, 0, 0, 0]);
    let log = Log::parse(&bytes).unwrap();
    let event = log.events().next().unwrap();
    assert_eq!((event.pcr, event.kind, event.data), (7, 4, &[0; 4][..]));
    assert_eq!(log.replay(7, Algorithm::Sha256, &no_substitute), extend(&[0; 32], &digest));
}

#[test]
fn a_log_cut_anywhere_is_refused_or_shorter() {
    let bytes = sample();
    let whole = Log::parse(&bytes).unwrap().events().count();
    let mut read = 0;
    for length in 0..bytes.len() {
        match Log::parse(&bytes[..length]) {
            Ok(log) => {
                assert!(log.events().count() < whole);
                read += 1;
            }
            Err(Error::NotALog | Error::CutShort(_)) => {}
            Err(error) => panic!("cut at {length}: {error}"),
        }
    }
    // One cut after the header and after each event but the last.
    assert_eq!(read, whole);
}

#[test]
fn damage_is_refused() {
    assert_eq!(Log::parse(&[0; 64]), Err(Error::NotALog));
    assert_eq!(Log::parse(&header(&[])), Err(Error::NotALog));
    assert_eq!(Log::parse(&header(&[(ALG_SHA256, 20)])), Err(Error::NotALog));
    let at = header(&[(ALG_SHA256, 32)]).len();
    // Two digests where the header names one algorithm.
    let bytes = [header(&[(ALG_SHA256, 32)]), event(1, 1, b"", b"")].concat();
    assert_eq!(Log::parse(&bytes), Err(Error::Damaged(at)));
    // Every byte changed in turn, which must not panic.
    let bytes = sample();
    for index in 0..bytes.len() {
        let mut changed = bytes.clone();
        changed[index] ^= 0xFF;
        if let Ok(log) = Log::parse(&changed) {
            log.replay(11, Algorithm::Sha256, &no_substitute);
        }
    }
}

#[test]
fn final_events_after_the_copy_are_appended() {
    let bytes = two_banks();
    let (sizes, _) = Sizes::of(&bytes).unwrap();
    let table = [event(5, 1, b"a", b"1"), event(5, 1, b"b", b"22"), event(5, 1, b"c", b"333")];
    // The table's events one after the other, as the firmware keeps them.
    let stream = table.concat();
    let mut at = 0;
    let entries: Vec<&[u8]> = (0..table.len())
        .map(|_| {
            let rest = &stream[at..];
            let length = sizes.event_len(|n| &rest[..n.min(rest.len())]).unwrap();
            at += length;
            &rest[..length]
        })
        .collect();

    let mut room = vec![0; bytes.len() + 512];
    room[..bytes.len()].copy_from_slice(&bytes);
    let filled = after(&mut room, bytes.len(), entries.iter().copied(), 1);
    let log = Log::parse(&room[..filled]).unwrap();
    let data: Vec<&[u8]> = log.events().map(|event| event.data).collect();
    assert_eq!(data, [&b"22"[..], b"333"]);

    // No room for the last: the log stays whole.
    let mut room = vec![0; bytes.len() + entries[1].len() + 1];
    room[..bytes.len()].copy_from_slice(&bytes);
    let filled = after(&mut room, bytes.len(), entries.iter().copied(), 1);
    assert_eq!(Log::parse(&room[..filled]).unwrap().events().count(), 1);
}

#[test]
fn an_event_is_measured_without_reading_past_it() {
    let (sizes, _) = Sizes::of(&two_banks()).unwrap();
    let one = event(5, 1, b"a", b"data");
    let length = sizes
        .event_len(|n| {
            assert!(n <= one.len(), "asked for {n} of {}", one.len());
            &one[..n]
        })
        .unwrap();
    assert_eq!(length, one.len());
}
