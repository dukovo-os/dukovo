// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secrets that the TPM gives back only to a system slot that starts as it
//! is known to (ADR 0979). Each has a keyslot of its own in each member,
//! and a token with the slot and the registers' values it was sealed to,
//! so that a start finds its own without trying.

use luks::Store;
use slots::Slot;
use tpm2::Tpm;
use tpm2::policy::Policy;
use zeroize::Zeroizing;

use crate::members::Member;
use crate::tokens::{self, REGISTERS, Token, Values};
use crate::{Error, machine, random};

/// A slot and what the registers will hold when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// The slot.
    pub slot: Slot,
    /// What they will hold.
    pub values: Values,
}

/// What of the start is not as the secrets in the header ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Differs {
    /// Secure Boot is set otherwise, or has other keys.
    SecureBoot,
    /// The boot manager or the startup image is another, or the start was
    /// asked for with other words.
    Startup,
}

/// What the headers have for this start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// No secret of the TPM at all.
    None,
    /// None for a start like this one.
    Differs(Differs),
    /// These, one for each member or the same for all.
    Secrets(Vec<tokens::Secret>),
}

/// What the registers hold now.
///
/// # Errors
///
/// As [`Tpm::register`].
pub fn held(tpm: &mut Tpm) -> Result<Values, Error> {
    let mut values = Values([[0; 32]; REGISTERS.len()]);
    for (number, value) in REGISTERS.iter().zip(&mut values.0) {
        *value = tpm.register(*number)?;
    }
    Ok(values)
}

/// Finds the secrets in `members` that a start which left `held` in the
/// registers is given.
#[must_use]
pub fn find<S: Store>(members: &[Member<S>], held: &Values) -> Found {
    let (mut all, mut same_keys) = (Vec::new(), false);
    let mut mine: Vec<tokens::Secret> = Vec::new();
    for secret in members.iter().flat_map(secrets) {
        same_keys |= secret.values.0[1] == held.0[1];
        if secret.values == *held && !mine.iter().any(|other| other.sealed == secret.sealed) {
            mine.push(secret.clone());
        }
        all.push(secret);
    }
    if !mine.is_empty() {
        return Found::Secrets(mine);
    }
    if all.is_empty() {
        return Found::None;
    }
    Found::Differs(if same_keys { Differs::Startup } else { Differs::SecureBoot })
}

/// Whether any of `members` has a secret of the TPM's, for whatever start.
#[must_use]
pub fn is_any<S: Store>(members: &[Member<S>]) -> bool {
    members.iter().any(|member| !secrets(member).is_empty())
}

fn secrets<S: Store>(member: &Member<S>) -> Vec<tokens::Secret> {
    let tokens = member.tokens().into_iter();
    tokens
        .filter_map(|(_, token)| match token {
            Token::Tpm(secret) => Some(*secret),
            _ => None,
        })
        .collect()
}

/// Asks the TPM for `secret`, with `pin` as it was typed if it has one.
///
/// # Errors
///
/// As [`tpm2::seal::unseal`].
pub fn unseal(
    tpm: &mut Tpm,
    secret: &tokens::Secret,
    pin: &str,
) -> Result<Zeroizing<Vec<u8>>, tpm2::Error> {
    let proof = secret.pin_salt.map(|salt| machine::pin_proof(pin, &salt));
    let proof = proof.as_ref().map(|proof| &proof[..]);
    tpm2::seal::unseal(tpm, &secret.sealed, &REGISTERS, proof)
}

/// Seals a secret for each of `wanted` that a member has none for, asked as
/// `how` says, and leaves what else there is.
///
/// # Errors
///
/// If a member was not opened, the TPM does not seal, or a header has no
/// room or cannot be written.
pub fn add<S: Store>(
    tpm: &mut Tpm,
    members: &mut [Member<S>],
    wanted: &[Wanted],
    how: &machine::Tpm,
) -> Result<(), Error> {
    let storage = tpm2::seal::storage_name(tpm)?;
    for wanted in wanted {
        let has = |member: &Member<S>| {
            secrets(member).iter().any(|secret| serves(secret, wanted, how, &storage))
        };
        if members.iter().all(has) {
            continue;
        }
        let secret = random::<32>()?;
        let policy = Policy {
            registers: REGISTERS.into_iter().zip(wanted.values.0).collect(),
            pin: how.pin.is_some(),
        };
        let sealed = tpm2::seal::seal(tpm, &secret[..], &policy, how.proof())?;
        for member in members.iter_mut().filter(|member| !has(member)) {
            member.add(&secret[..], |keyslot| {
                Token::Tpm(Box::new(tokens::Secret {
                    keyslot,
                    slot: wanted.slot,
                    values: wanted.values,
                    sealed: sealed.clone(),
                    pin_salt: how.pin.as_ref().map(|(salt, _)| *salt),
                }))
            })?;
        }
    }
    Ok(())
}

/// [`add`]s what is missing, and then removes every other secret, so that
/// a cut in between leaves more than is needed and never less.
///
/// # Errors
///
/// As [`add`].
pub fn reseal<S: Store>(
    tpm: &mut Tpm,
    members: &mut [Member<S>],
    wanted: &[Wanted],
    how: &machine::Tpm,
) -> Result<(), Error> {
    add(tpm, members, wanted, how)?;
    let storage = tpm2::seal::storage_name(tpm)?;
    for member in members {
        member.remove(|token| match token {
            Token::Tpm(secret) => {
                !wanted.iter().any(|wanted| serves(secret, wanted, how, &storage))
            }
            _ => false,
        })?;
    }
    Ok(())
}

/// Removes every secret of the TPM from `members`.
///
/// # Errors
///
/// If a header cannot be written, or nothing else opens it.
pub fn forget<S: Store>(members: &mut [Member<S>]) -> Result<(), Error> {
    for member in members {
        member.remove(|token| matches!(token, Token::Tpm(_)))?;
    }
    Ok(())
}

/// Whether `secret` is what `wanted` asks for, asked for as `how` says and
/// sealed by the TPM as it is now.
fn serves(secret: &tokens::Secret, wanted: &Wanted, how: &machine::Tpm, storage: &[u8]) -> bool {
    secret.slot == wanted.slot
        && secret.values == wanted.values
        && secret.pin_salt == how.pin.as_ref().map(|(salt, _)| *salt)
        && secret.sealed.storage == storage
}

#[cfg(test)]
mod tests;
