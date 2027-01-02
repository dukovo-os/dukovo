// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `TPM2` table, which says where a TPM 2.0 is and how a command is
//! started on it, and the `TCPA` table of a TPM 1.2 (TCG ACPI
//! Specification 1.3, sections 7 and 8).

use crate::{Error, Sdt, u32_at, u64_at};

/// What a `TPM2` table says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tpm2 {
    /// The physical address of the CRB control area; 0 for the FIFO
    /// interface, which has none.
    pub control_area: u64,
    /// How a command is started: 2 the ACPI method, 6 the FIFO interface,
    /// 7 the command response buffer (CRB), 8 CRB and the ACPI method.
    pub start_method: u32,
    /// The firmware's event log, as (length, address), where the table is
    /// long enough to give one and gives one.
    pub log: Option<(u64, u32)>,
}

impl Tpm2 {
    /// Parses a `TPM2` table.
    pub fn parse(sdt: &Sdt<'_>) -> Result<Tpm2, Error> {
        if &sdt.signature != b"TPM2" {
            return Err(Error::BadSignature);
        }
        let body = sdt.body();
        // Platform class and a reserved word, then the control area at 4 and
        // the start method at 12. The method's 12 bytes of parameters are
        // before the log's minimum length at 28 and its address at 32.
        let control_area = u64_at(body, 4).ok_or(Error::TooShort)?;
        let start_method = u32_at(body, 12).ok_or(Error::TooShort)?;
        let log = u64_at(body, 32)
            .zip(u32_at(body, 28))
            .filter(|&(address, length)| address != 0 && length != 0);
        Ok(Tpm2 { control_area, start_method, log })
    }
}

/// Whether `sdt` is the `TCPA` table by which firmware describes a TPM 1.2.
pub fn is_tpm12(sdt: &Sdt<'_>) -> bool {
    &sdt.signature == b"TCPA"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::table;

    fn body(control_area: u64, start_method: u32) -> Vec<u8> {
        let mut body = vec![0; 4];
        body.extend_from_slice(&control_area.to_le_bytes());
        body.extend_from_slice(&start_method.to_le_bytes());
        body
    }

    fn parse(signature: [u8; 4], body: &[u8]) -> Result<Tpm2, Error> {
        let bytes = table(signature, 4, body);
        Tpm2::parse(&Sdt::parse(0, &bytes).unwrap())
    }

    #[test]
    fn reads_the_control_area_and_the_start_method() {
        let read = parse(*b"TPM2", &body(0xfed4_0040, 7)).unwrap();
        assert_eq!(read, Tpm2 { control_area: 0xfed4_0040, start_method: 7, log: None });
    }

    #[test]
    fn reads_the_log_of_a_long_table() {
        let mut long = body(0, 6);
        long.extend_from_slice(&[0; 12]);
        long.extend_from_slice(&0x1_0000u32.to_le_bytes());
        long.extend_from_slice(&0x7f00_0000u64.to_le_bytes());
        assert_eq!(parse(*b"TPM2", &long).unwrap().log, Some((0x7f00_0000, 0x1_0000)));
        // One byte short of the address.
        assert_eq!(parse(*b"TPM2", &long[..long.len() - 1]).unwrap().log, None);
        long[32..].fill(0);
        assert_eq!(parse(*b"TPM2", &long).unwrap().log, None);
    }

    #[test]
    fn refuses_the_wrong_table_and_a_short_one() {
        assert_eq!(parse(*b"TCPA", &body(0, 6)), Err(Error::BadSignature));
        assert_eq!(parse(*b"TPM2", &body(0, 6)[..15]), Err(Error::TooShort));
    }

    #[test]
    fn a_tcpa_table_says_tpm_1_2() {
        let bytes = table(*b"TCPA", 2, &[0; 14]);
        assert!(is_tpm12(&Sdt::parse(0, &bytes).unwrap()));
        let bytes = table(*b"TPM2", 4, &body(0, 6));
        assert!(!is_tpm12(&Sdt::parse(0, &bytes).unwrap()));
    }
}
