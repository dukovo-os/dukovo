// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a sealed secret asks for before the TPM gives it back: registers
//! with certain values, and a PIN. The values can be those of a start that
//! has not happened yet, so the policy's digest is worked out here.

use sha2::{Digest as _, Sha256};

use crate::Digest;
use crate::tpm::{command, selection};
use crate::wire::Writer;

/// What a secret asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    /// The registers of the SHA-256 bank it asks for, and the value each
    /// must have.
    pub registers: Vec<(u32, Digest)>,
    /// Whether it asks for a PIN too.
    pub pin: bool,
}

impl Policy {
    /// The numbers of its registers.
    pub fn numbers(&self) -> Vec<u32> {
        let mut numbers: Vec<u32> = self.registers.iter().map(|(number, _)| *number).collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
    }

    /// Its digest, as the TPM computes it in a session in which the same
    /// was shown (part 3, `TPM2_PolicyPCR` and `TPM2_PolicyAuthValue`).
    pub(crate) fn digest(&self) -> Digest {
        let mut values = Sha256::new();
        for number in self.numbers() {
            let value = self.registers.iter().find(|(other, _)| *other == number);
            values.update(value.map_or([0; 32], |(_, value)| *value));
        }
        let mut text = Writer::new();
        text.bytes(&[0; 32]).u32(command::POLICY_PCR);
        selection(&mut text, &self.numbers());
        text.bytes(&values.finalize());
        let mut digest: Digest = Sha256::digest(text.done()).into();
        if self.pin {
            let mut text = Writer::new();
            text.bytes(&digest).u32(command::POLICY_AUTH_VALUE);
            digest = Sha256::digest(text.done()).into();
        }
        digest
    }
}
