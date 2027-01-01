// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `keyring code NAME`: the code of the moment, made from an `otpauth://`
//! URL as RFC 6238 says, which is what sites show as a QR code.

use std::time::{SystemTime, UNIX_EPOCH};

use accounts::wipe;
use ring::hmac;

use super::items;
use crate::util::{Fail, fail};

/// What makes the codes.
pub struct Otp {
    key: Vec<u8>,
    algorithm: hmac::Algorithm,
    digits: u32,
    period: u64,
}

impl Drop for Otp {
    fn drop(&mut self) {
        wipe(&mut self.key);
    }
}

/// The bytes of base 32 (RFC 4648), in either case, with or without its
/// padding and the spaces sites group it by.
fn base32(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() * 5 / 8);
    let (mut bits, mut count) = (0u32, 0u32);
    for c in text.chars().filter(|&c| c != ' ' && c != '=') {
        let value = match c.to_ascii_uppercase() {
            letter @ 'A'..='Z' => u32::from(letter) - u32::from('A'),
            digit @ '2'..='7' => u32::from(digit) - u32::from('2') + 26,
            _ => return None,
        };
        bits = (bits << 5) | value;
        count += 5;
        if count >= 8 {
            count -= 8;
            // The low eight bits are the next byte.
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

impl Otp {
    /// Reads `url`.
    ///
    /// # Errors
    ///
    /// A sentence for the person, which names no part of the secret.
    pub fn parse(url: &[u8]) -> Result<Otp, &'static str> {
        const NOT: &str = "a one-time code's secret is the otpauth://totp/ address the site gives, \
                           with its secret";
        let url = std::str::from_utf8(url).map_err(|_| NOT)?.trim();
        let query = url.strip_prefix("otpauth://totp/").and_then(|rest| rest.split_once('?'));
        let (_, query) = query.ok_or(NOT)?;
        let mut otp = Otp {
            key: Vec::new(),
            algorithm: hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
            digits: 6,
            period: 30,
        };
        for pair in query.split('&') {
            let Some((name, value)) = pair.split_once('=') else { continue };
            match name {
                "secret" => {
                    wipe(&mut otp.key);
                    otp.key = base32(&value.replace("%3D", "")).ok_or(NOT)?;
                }
                "algorithm" => {
                    otp.algorithm = match value.to_ascii_uppercase().as_str() {
                        "SHA1" => hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
                        "SHA256" => hmac::HMAC_SHA256,
                        "SHA512" => hmac::HMAC_SHA512,
                        _ => return Err("the code's algorithm is not SHA1, SHA256 or SHA512"),
                    };
                }
                "digits" => {
                    otp.digits = value
                        .parse()
                        .ok()
                        .filter(|d| (6..=8).contains(d))
                        .ok_or("a code has 6 to 8 digits")?;
                }
                "period" => {
                    otp.period = value
                        .parse()
                        .ok()
                        .filter(|&p| p > 0)
                        .ok_or("the code's period is not a number of seconds")?;
                }
                _ => {}
            }
        }
        if otp.key.is_empty() { Err(NOT) } else { Ok(otp) }
    }

    /// The code at `seconds` since 1970.
    pub fn code(&self, seconds: u64) -> String {
        let key = hmac::Key::new(self.algorithm, &self.key);
        let tag = hmac::sign(&key, &(seconds / self.period).to_be_bytes());
        let tag = tag.as_ref();
        // RFC 4226 5.3: the last byte says where the four that count are;
        // every tag here is 20 bytes or more, and that place at most 15.
        let at = usize::from(tag[tag.len() - 1] & 0x0f);
        let word = u32::from_be_bytes([tag[at], tag[at + 1], tag[at + 2], tag[at + 3]]);
        let code = (word & 0x7fff_ffff) % 10u32.pow(self.digits);
        format!("{code:0width$}", width = self.digits as usize)
    }
}

/// `keyring code NAME`.
pub fn main(name: &str) -> Result<i32, Fail> {
    let (_, mut secret) = items::one(name)?;
    let otp = Otp::parse(&secret);
    wipe(&mut secret);
    let otp = otp.map_err(|why| fail(format!("{name}: {why}")))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_err(|_| fail("the clock is set before 1970: set it first".into()))?;
    println!("{}", otp.code(now.as_secs()));
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238, appendix B: the keys are the digits repeated to the
    /// hash's length, and the codes have 8 digits.
    #[test]
    fn the_codes_are_those_of_the_rfc() {
        let keys = [
            ("SHA1", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"),
            ("SHA256", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA===="),
            (
                "SHA512",
                "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ\
                 GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA=",
            ),
        ];
        let codes = [
            (59, ["94287082", "46119246", "90693936"]),
            (1_111_111_109, ["07081804", "68084774", "25091201"]),
            (1_234_567_890, ["89005924", "91819424", "93441116"]),
            (20_000_000_000, ["65353130", "77737706", "47863826"]),
        ];
        for (n, (algorithm, key)) in keys.iter().enumerate() {
            let url = format!("otpauth://totp/x?secret={key}&algorithm={algorithm}&digits=8");
            let otp = Otp::parse(url.as_bytes()).unwrap();
            for (time, expected) in &codes {
                assert_eq!(otp.code(*time), expected[n], "{algorithm} at {time}");
            }
        }
    }

    #[test]
    fn what_is_no_such_address_is_refused() {
        for wrong in [
            "",
            "GEZDGNBV",
            "otpauth://hotp/x?secret=GEZDGNBV",
            "otpauth://totp/x",
            "otpauth://totp/x?secret=",
            "otpauth://totp/x?secret=GEZ1",
            "otpauth://totp/x?secret=GEZDGNBV&digits=10",
            "otpauth://totp/x?secret=GEZDGNBV&period=0",
            "otpauth://totp/x?secret=GEZDGNBV&algorithm=MD5",
        ] {
            assert!(Otp::parse(wrong.as_bytes()).is_err(), "{wrong}");
        }
    }
}
