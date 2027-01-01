// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the device says of itself on the control pipe (USB 2.0 chapter 9,
//! HID 1.11, CCID 1.1): a high-speed composite device of a FIDO HID
//! interface and a CCID interface, in this order.

use crate::{Level, VirtualKey};

/// The vendor and product numbers: pid.codes' test pair, which no real
/// device has.
const VENDOR: u16 = 0x1209;
const PRODUCT: u16 = 0x0001;

/// The string descriptors from number 1: maker, product, serial number.
const STRINGS: [&str; 3] = ["Dukovo", "Virtual key", "1"];

/// The report descriptor of a FIDO authenticator (CTAP 2.1, 11.2.8): usage
/// page 0xF1D0, reports of 64 bytes each way.
const REPORT_DESCRIPTOR: [u8; 34] = [
    0x06, 0xd0, 0xf1, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x20, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08,
    0x95, 0x40, 0x81, 0x02, 0x09, 0x21, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08, 0x95, 0x40, 0x91,
    0x02, 0xc0,
];

/// The HID descriptor: version 1.11, one report descriptor.
const HID_DESCRIPTOR: [u8; 9] = [9, 0x21, 0x11, 0x01, 0, 1, 0x22, REPORT_DESCRIPTOR.len() as u8, 0];

pub fn device_descriptor() -> Vec<u8> {
    let mut descriptor = vec![18, 1, 0x00, 0x02, 0, 0, 0, 64];
    for word in [VENDOR, PRODUCT, 0x0100] {
        descriptor.extend(word.to_le_bytes());
    }
    descriptor.extend([1, 2, 3, 1]);
    descriptor
}

/// `card` is the reader's exchange level, when the device has a reader.
pub fn configuration_descriptor(fido: bool, card: Option<Level>) -> Vec<u8> {
    let mut interfaces = Vec::new();
    let mut count = 0;
    if fido {
        interfaces.extend([9, 4, count, 0, 2, 0x03, 0, 0, 0]);
        interfaces.extend(HID_DESCRIPTOR);
        // Interrupt, 64 bytes, every 2^(4-1) microframes: 1 ms.
        interfaces.extend([7, 5, 0x81, 3, 64, 0, 4]);
        interfaces.extend([7, 5, 0x01, 3, 64, 0, 4]);
        count += 1;
    }
    if let Some(level) = card {
        interfaces.extend([9, 4, count, 0, 3, 0x0b, 0, 0, 0]);
        interfaces.extend(ccid_descriptor(level));
        // Bulk of 512 bytes, then the interrupt pipe of slot changes.
        interfaces.extend([7, 5, 0x02, 2, 0, 2, 0]);
        interfaces.extend([7, 5, 0x82, 2, 0, 2, 0]);
        interfaces.extend([7, 5, 0x83, 3, 8, 0, 8]);
        count += 1;
    }
    let total = u16::try_from(9 + interfaces.len()).unwrap_or(u16::MAX);
    let mut descriptor = vec![9, 2];
    descriptor.extend(total.to_le_bytes());
    // Configuration 1, bus powered, 100 mA.
    descriptor.extend([count, 1, 0, 0x80, 50]);
    descriptor.extend(interfaces);
    descriptor
}

/// The CCID class descriptor (CCID 1.1, table 5.1-1), 54 bytes.
fn ccid_descriptor(level: Level) -> Vec<u8> {
    // The reader sets voltage, clock, rate and parameters from the ATR by
    // itself; the exchange level is in the third byte.
    let automatic = 0x0000_007e;
    let (protocols, features) = match level {
        Level::ShortApdu => (2, 0x0002_0000),
        Level::ExtendedApdu => (2, 0x0004_0000),
        Level::TpduT0 => (1, 0x0001_0000),
        Level::TpduT1 => (2, 0x0001_0000),
    };
    // One slot; 5, 3 and 1.8 volts.
    let mut descriptor = vec![54, 0x21, 0x10, 0x01, 0, 0x07];
    let words: [u32; 3] = [protocols, 4000, 4000];
    descriptor.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    descriptor.push(0);
    let words: [u32; 2] = [10_752, 344_086];
    descriptor.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    descriptor.push(0);
    // IFSD, no synchronous protocols, no mechanics.
    let words: [u32; 5] = [254, 0, 0, automatic | features, crate::ccid::MESSAGE_MAX as u32];
    descriptor.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    // The class bytes of GET RESPONSE and ENVELOPE are the command's; no
    // display, no PIN pad, one slot busy at a time.
    descriptor.extend([0xff, 0xff, 0, 0, 0, 1]);
    descriptor
}

/// A string descriptor; number 0 lists the languages, English alone.
fn string_descriptor(number: u8) -> Option<Vec<u8>> {
    let text: Vec<u16> = match number {
        0 => vec![0x0409],
        _ => STRINGS.get(usize::from(number) - 1)?.encode_utf16().collect(),
    };
    let mut descriptor = vec![u8::try_from(2 + 2 * text.len()).ok()?, 3];
    descriptor.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
    Some(descriptor)
}

pub fn control(key: &mut VirtualKey, setup: [u8; 8], data: &[u8]) -> Option<Vec<u8>> {
    let [kind, request, value_low, value_high, index_low, index_high, ..] = setup;
    let length = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
    let interface = u16::from_le_bytes([index_low, index_high]);
    let interfaces = u16::from(key.fido) + u16::from(key.card);
    let is_hid = key.fido && interface == 0;
    let is_ccid = key.card && interface == u16::from(key.fido);
    // None of the requests here takes data from the host.
    if !data.is_empty() {
        return None;
    }
    let mut answer = match (kind, request) {
        // GET_DESCRIPTOR of the device. It runs at high speed alone, so it
        // has no device qualifier.
        (0x80, 6) => match value_high {
            1 => device_descriptor(),
            2 if value_low == 0 => key.configuration_descriptor(),
            3 => string_descriptor(value_low)?,
            _ => return None,
        },
        // GET_DESCRIPTOR of an interface.
        (0x81, 6) => match value_high {
            0x21 if is_hid => HID_DESCRIPTOR.to_vec(),
            0x22 if is_hid => REPORT_DESCRIPTOR.to_vec(),
            0x21 if is_ccid => ccid_descriptor(key.level),
            _ => return None,
        },
        (0x80..=0x82, 0) => vec![0, 0],
        (0x80, 8) => vec![key.configuration],
        (0x00, 9) if value_low <= 1 => {
            key.configuration = value_low;
            Vec::new()
        }
        (0x81, 10) if interface < interfaces => vec![0],
        // SET_ADDRESS, SET_INTERFACE to the only setting, and clearing an
        // endpoint's halt.
        (0x00, 5) | (0x02, 1) => Vec::new(),
        (0x01, 11) if value_low == 0 && interface < interfaces => Vec::new(),
        // HID's SET_IDLE.
        (0x21, 0x0a) if is_hid => Vec::new(),
        // CCID's ABORT, which its bulk message of the same name follows.
        (0x21, 0x01) if is_ccid && value_low == 0 => Vec::new(),
        _ => return None,
    };
    answer.truncate(length);
    Some(answer)
}
