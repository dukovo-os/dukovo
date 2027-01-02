// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Answer To Reset (ISO 7816-3 section 8): what a card says of itself
//! when it is powered, as far as talking to it needs.

use crate::Error;

/// What a card says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Atr {
    /// The card sends its bits inverted and back to front (TS is 3F).
    pub inverse: bool,
    /// TA1: the clock and bit rate it can take, as its Fi and Di indices.
    pub ta1: u8,
    /// TA2, if the card is in specific mode and negotiates nothing.
    pub ta2: Option<u8>,
    /// TC1: extra guard time.
    pub guard: u8,
    /// TC2: the waiting time integer of T=0.
    pub wi: u8,
    /// A bit for each protocol it offers.
    pub offered: u16,
    /// The protocol it offers first, which holds if none is negotiated.
    pub first: u8,
    /// The most bytes of a block's information field that it takes (T=1).
    pub ifsc: u8,
    /// The block waiting time integer (T=1).
    pub bwi: u8,
    /// The character waiting time integer (T=1).
    pub cwi: u8,
    /// Its blocks end in a CRC instead of an LRC (T=1).
    pub crc: bool,
    /// The historical bytes.
    pub historical: Vec<u8>,
}

/// The most bytes of an ATR, TS included.
const ATR_MAX: usize = 33;

impl Atr {
    /// Reads an ATR.
    ///
    /// # Errors
    ///
    /// [`Error::Protocol`] for one that breaks the rules.
    pub fn parse(bytes: &[u8]) -> Result<Atr, Error> {
        if bytes.len() > ATR_MAX {
            return Err(Error::Protocol("an ATR that is too long"));
        }
        let mut rest = bytes.iter().copied();
        let mut next = || rest.next().ok_or(Error::Protocol("an ATR that is cut off"));
        let mut atr = Atr {
            inverse: false,
            ta1: 0x11,
            ta2: None,
            guard: 0,
            wi: 10,
            offered: 0,
            first: 0,
            ifsc: 32,
            bwi: 4,
            cwi: 13,
            crc: false,
            historical: Vec::new(),
        };
        atr.inverse = match next()? {
            0x3b => false,
            0x3f => true,
            _ => return Err(Error::Protocol("an ATR that starts wrongly")),
        };
        let format = next()?;
        let checked = atr.interface(format >> 4, &mut next)?;
        for _ in 0..format & 0x0f {
            atr.historical.push(next()?);
        }
        if checked {
            next()?;
        }
        if rest.next().is_some() {
            return Err(Error::Protocol("an ATR with bytes after its end"));
        }
        // TCK makes the XOR of everything after TS zero.
        if checked && bytes[1..].iter().fold(0, |sum, byte| sum ^ byte) != 0 {
            return Err(Error::Protocol("an ATR with a wrong check byte"));
        }
        if atr.offered == 0 {
            atr.offered = 1;
        }
        Ok(atr)
    }

    /// Reads the interface bytes, of which `present` says the first group,
    /// and says whether a check byte ends the ATR: it does unless T=0 is all
    /// that is named.
    fn interface(
        &mut self,
        mut present: u8,
        next: &mut impl FnMut() -> Result<u8, Error>,
    ) -> Result<bool, Error> {
        // The protocol that the TD before a group names.
        let mut protocol = None;
        let mut checked = false;
        let mut specific = false;
        for group in 1.. {
            // TS and T0 with the groups cannot pass the length that `parse`
            // checked, so `next` ends this loop.
            let a = (present & 1 != 0).then(&mut *next).transpose()?;
            let b = (present & 2 != 0).then(&mut *next).transpose()?;
            let c = (present & 4 != 0).then(&mut *next).transpose()?;
            let d = (present & 8 != 0).then(&mut *next).transpose()?;
            match (group, protocol) {
                (1, _) => {
                    self.ta1 = a.unwrap_or(self.ta1);
                    self.guard = c.unwrap_or(0);
                }
                (2, _) => {
                    self.ta2 = a;
                    self.wi = c.unwrap_or(self.wi);
                }
                // Only the first group for T=1 sets its values.
                (_, Some(1)) if !specific => {
                    specific = true;
                    self.block(a, b, c)?;
                }
                _ => {}
            }
            let Some(d) = d else { break };
            let named = d & 0x0f;
            checked |= named != 0;
            // T=15 marks bytes that hold for every protocol.
            if named != 15 {
                if self.offered == 0 {
                    self.first = named;
                }
                self.offered |= 1 << named;
            }
            protocol = Some(named);
            present = d >> 4;
        }
        Ok(checked)
    }

    fn block(&mut self, a: Option<u8>, b: Option<u8>, c: Option<u8>) -> Result<(), Error> {
        if let Some(ifsc) = a {
            if ifsc == 0 || ifsc == 0xff {
                return Err(Error::Protocol("an ATR with a block size there is none of"));
            }
            self.ifsc = ifsc;
        }
        if let Some(waiting) = b {
            self.bwi = waiting >> 4;
            self.cwi = waiting & 0x0f;
        }
        self.crc = c.is_some_and(|c| c & 1 != 0);
        Ok(())
    }

    /// Whether protocol T=`t` is offered.
    #[must_use]
    pub fn offers(&self, t: u8) -> bool {
        t < 16 && self.offered & (1 << t) != 0
    }

    /// Whether the card says in its historical bytes that it takes extended
    /// lengths (ISO 7816-4, card capabilities).
    #[must_use]
    pub fn extended_length(&self) -> bool {
        // Category 00 or 80 says that compact TLV objects follow.
        let Some((0x00 | 0x80, mut objects)) = self.historical.split_first() else {
            return false;
        };
        while let Some((&header, rest)) = objects.split_first() {
            let length = usize::from(header & 0x0f);
            let Some((value, rest)) = rest.split_at_checked(length) else {
                return false;
            };
            if header >> 4 == 7 && length == 3 {
                return value[2] & 0x40 != 0;
            }
            objects = rest;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // From the public ATR list of pcsc-tools (smartcard_list.txt).
    pub(crate) const YUBIKEY_5: &[u8] = b"\x3b\xfd\x13\x00\x00\x81\x31\xfe\x15\x80\x73\xc0\x21\xc0\x57\x59\x75\x62\x69\x4b\x65\x79\x40";
    const NITROKEY_3: &[u8] = b"\x3b\x8f\x01\x80\x5d\x4e\x69\x74\x72\x6f\x6b\x65\x79\0\0\0\0\0\x6a";
    // A Gemalto IDPrime PIV card, which speaks T=0.
    const IDPRIME_PIV: &[u8] = b"\x3b\x7d\x96\0\0\x80\x31\x80\x65\xb0\x83\x11\x17\xe5\x83\0\x90\0";

    #[test]
    fn real_cards_are_read() {
        let yubikey = Atr::parse(YUBIKEY_5).unwrap();
        assert_eq!((yubikey.first, yubikey.offered, yubikey.ta1), (1, 2, 0x13));
        assert_eq!((yubikey.ifsc, yubikey.bwi, yubikey.cwi, yubikey.crc), (0xfe, 1, 5, false));
        assert!(yubikey.extended_length());
        assert_eq!(&yubikey.historical[6..], b"YubiKey");

        let nitrokey = Atr::parse(NITROKEY_3).unwrap();
        assert_eq!((nitrokey.first, nitrokey.offered), (1, 2));
        assert!(!nitrokey.extended_length());

        let idprime = Atr::parse(IDPRIME_PIV).unwrap();
        assert_eq!((idprime.first, idprime.offered, idprime.ta1), (0, 1, 0x96));
        assert_eq!((idprime.ta2, idprime.wi, idprime.historical.len()), (None, 10, 13));
    }

    #[test]
    fn specific_mode_global_bytes_and_crc_are_read() {
        // TA2, then T=1 with a CRC, then T=15.
        let mut bytes = vec![0x3b, 0x90, 0x96, 0x91, 0x81, 0xc1, 0x01, 0x1f, 0x07];
        bytes.push(bytes[1..].iter().fold(0, |sum, byte| sum ^ byte));
        let atr = Atr::parse(&bytes).unwrap();
        assert_eq!((atr.ta2, atr.offered, atr.first), (Some(0x81), 2, 1));
        assert_eq!((atr.ifsc, atr.crc), (32, true));
    }

    #[test]
    fn a_broken_atr_is_an_error() {
        for length in 0..YUBIKEY_5.len() {
            assert!(Atr::parse(&YUBIKEY_5[..length]).is_err(), "{length} bytes");
        }
        let mut wrong = YUBIKEY_5.to_vec();
        wrong[10] ^= 1;
        assert!(Atr::parse(&wrong).is_err());
        assert!(Atr::parse(&[&[0x3a], &YUBIKEY_5[1..]].concat()).is_err());
        assert!(Atr::parse(&[YUBIKEY_5, &[0]].concat()).is_err());
        // TD bytes without end.
        assert!(Atr::parse(&[[0x3b].as_slice(), &[0x80; 32]].concat()).is_err());
        assert!(Atr::parse(&[0x3b, 0x80, 0x81, 0x11, 0x00, 0x10]).is_err());
    }
}
