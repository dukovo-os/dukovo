// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A USB security key and smart card in software, which the tests plug in:
//! CTAP2 and PIV behind CCID, as bytes in and out.
//!
//! It is one USB device of two interfaces: a FIDO authenticator over HID
//! (CTAP 2.1) and a CCID reader with a PIV card (SP 800-73-4) that never
//! leaves it. Whoever plugs it in hands it what the host sends, a setup
//! packet, a HID report or a bulk transfer, and takes what it answers. It
//! does no I/O, starts no thread and reads no clock: [`VirtualKey::tick`]
//! tells it that time passed, and [`VirtualKey::touch`] that a finger
//! touched it.
//!
//! It refuses what the specifications refuse, so that what works with it
//! works with a real key. It is for tests alone: its secrets live in memory
//! and its certificates are signed by their own keys.

#![forbid(unsafe_code)]

mod apdu;
mod cbor;
mod ccid;
mod crypto;
mod ctap;
mod der;
mod hid;
mod piv;
mod t1;
#[cfg(test)]
mod tests;
mod usb;

use ctap::Authenticator;
use hid::Hid;

/// What a reader exchanges with its card: CCID 1.1's levels, but for the
/// character level, which no reader of today has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Whole APDUs of at most 255 bytes of data.
    ShortApdu,
    /// Whole APDUs of either length. Its messages are no longer than they
    /// must be, 271 bytes, so that a longer APDU or response goes in parts.
    ExtendedApdu,
    /// The protocol data units of T=0.
    TpduT0,
    /// The blocks of T=1.
    TpduT1,
}

/// What kind of key to plug in.
#[derive(Clone, Copy)]
pub struct Options {
    /// Whether it has the FIDO interface.
    pub fido: bool,
    /// Whether it has the smart card interface.
    pub card: bool,
    /// The security key's PIN, of at least 4 characters. `None` is a key
    /// without one.
    pub pin: Option<&'static str>,
    /// The card's PIN, of 6 to 8 bytes.
    pub card_pin: &'static str,
    /// Whether the card also has a key in slot 9C, which wants the PIN before
    /// each signature.
    pub signature_key: bool,
    /// What the reader exchanges with the card.
    pub level: Level,
    /// The PIN/UV auth protocols the security key speaks, the one it likes
    /// best first.
    pub protocols: &'static [u8],
    /// Whether the security key hides each credential from whoever did not
    /// give the PIN, as Linux has keys do for disks (`credProtect`).
    pub hides: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            fido: true,
            card: true,
            pin: None,
            card_pin: "123456",
            signature_key: false,
            level: Level::ShortApdu,
            protocols: &[2, 1],
            hides: false,
        }
    }
}

/// The key, plugged in.
pub struct VirtualKey {
    fido: bool,
    card: bool,
    level: Level,
    /// The configuration the host chose, 0 before it did.
    configuration: u8,
    authenticator: Authenticator,
    hid: Hid,
    reader: ccid::Reader,
}

impl VirtualKey {
    /// A key fresh from its maker, with new secrets and certificates.
    ///
    /// # Panics
    ///
    /// If the system gives no random bytes.
    #[must_use]
    pub fn new(options: Options) -> VirtualKey {
        let mut reader = ccid::Reader::new(options.level, options.card_pin);
        if options.signature_key {
            reader.add_signature_key();
        }
        VirtualKey {
            fido: options.fido,
            card: options.card,
            level: options.level,
            configuration: 0,
            authenticator: Authenticator::new(options.pin, options.protocols, options.hides),
            hid: Hid::default(),
            reader,
        }
    }

    /// The USB device descriptor.
    #[must_use]
    pub fn device_descriptor(&self) -> Vec<u8> {
        usb::device_descriptor()
    }

    /// The configuration descriptor, with all that follows it.
    #[must_use]
    pub fn configuration_descriptor(&self) -> Vec<u8> {
        usb::configuration_descriptor(self.fido, self.card.then_some(self.level))
    }

    /// Answers a transfer on the control pipe: `setup` is its setup packet,
    /// `data` what the host sent with it. Returns what goes back, empty for
    /// a request that takes no data, or `None`, which is a stall.
    pub fn control(&mut self, setup: [u8; 8], data: &[u8]) -> Option<Vec<u8>> {
        usb::control(self, setup, data)
    }

    /// Takes a report the host wrote to the interrupt OUT pipe. One that is
    /// not 64 bytes is dropped.
    pub fn report_from_host(&mut self, report: &[u8]) {
        if let (true, Ok(report)) = (self.fido, report.try_into()) {
            self.hid.report(report, &mut self.authenticator);
        }
    }

    /// The next report for the interrupt IN pipe.
    pub fn report_to_host(&mut self) -> Option<[u8; 64]> {
        self.hid.next()
    }

    /// Takes a CCID message the host wrote to the bulk OUT pipe.
    pub fn card_from_host(&mut self, message: &[u8]) {
        if self.card {
            self.reader.message(message);
        }
    }

    /// The next CCID message for the bulk IN pipe.
    pub fn card_to_host(&mut self) -> Option<Vec<u8>> {
        self.reader.next()
    }

    /// The next message for the reader's interrupt IN pipe: that a card is
    /// in it, once after each plugging in.
    pub fn card_event(&mut self) -> Option<Vec<u8>> {
        self.card.then(|| self.reader.event()).flatten()
    }

    /// A finger touches the key. It counts for the request that waits for
    /// one, and for nothing when none does.
    pub fn touch(&mut self) {
        self.hid.touch(&mut self.authenticator);
    }

    /// Whether the key blinks for a touch.
    #[must_use]
    pub fn wants_touch(&self) -> bool {
        self.hid.wants_touch()
    }

    /// `ms` milliseconds passed since the last call. A key that waits for a
    /// touch says so each 100 ms and gives up after 30 s.
    pub fn tick(&mut self, ms: u64) {
        self.authenticator.tick(ms);
        self.hid.tick(ms);
    }

    /// Pulls the key out and plugs it in again. What it stores stays: PINs,
    /// their tries, keys and the signature counter. What it held in memory is
    /// gone: PIN tokens, channels, the card's security state.
    ///
    /// # Panics
    ///
    /// If the system gives no random bytes.
    pub fn replug(&mut self) {
        self.configuration = 0;
        self.authenticator.power_lost();
        self.hid = Hid::default();
        self.reader.power_lost();
    }
}
