// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands the kernel sends itself (TPM 2.0 Library Specification,
//! part 3): Startup, Shutdown, GetRandom and GetCapability. Each is a fixed
//! string of bytes, and each answer is read with its lengths checked.
//! Everything else the TPM does, programs ask of it through
//! `/devices/tpm0`.

use crate::{Error, HEADER_SIZE, Transport};

/// TPM_ST_NO_SESSIONS, the tag of a command without authorization.
const NO_SESSIONS: u16 = 0x8001;
/// TPM_ST_SESSIONS.
const SESSIONS: u16 = 0x8002;
/// TPM_TAG_RSP_COMMAND, the tag a TPM 1.2 answers with: 2.0 took its value
/// for TPM_ST_RSP_COMMAND, which answers a command with a tag like 1.2's.
const VERSION_12: u16 = 0x00c4;
/// TPM_RC_INITIALIZE: no Startup since the TPM's reset.
pub const RC_INITIALIZE: u32 = 0x100;
/// The warnings that ask for the same command again a little later: the
/// command was put off, the chip is testing itself, it writes its memory too
/// often, or it cannot take a command yet (TPM_RC_YIELDED, _TESTING,
/// _NV_RATE and _RETRY).
const LATER: [u32; 4] = [0x908, 0x90a, 0x920, 0x922];

/// TPM2_Startup(TPM_SU_CLEAR).
pub const STARTUP_CLEAR: [u8; 12] = [0x80, 0x01, 0, 0, 0, 12, 0, 0, 0x01, 0x44, 0, 0];
/// TPM2_Shutdown(TPM_SU_CLEAR).
pub const SHUTDOWN_CLEAR: [u8; 12] = [0x80, 0x01, 0, 0, 0, 12, 0, 0, 0x01, 0x45, 0, 0];
/// TPM2_GetRandom of 32 bytes.
pub const GET_RANDOM_32: [u8; 12] = [0x80, 0x01, 0, 0, 0, 12, 0, 0, 0x01, 0x7b, 0, 32];
/// TPM2_GetCapability of TPM_CAP_TPM_PROPERTIES (6): 8 properties from
/// TPM_PT_MANUFACTURER (0x105), which end with the firmware's version.
pub const GET_PROPERTIES: [u8; 22] =
    [0x80, 0x01, 0, 0, 0, 22, 0, 0, 0x01, 0x7a, 0, 0, 0, 6, 0, 0, 0x01, 0x05, 0, 0, 0, 8];

const PT_MANUFACTURER: u32 = 0x105;
const PT_FIRMWARE_VERSION_1: u32 = 0x10b;
const PT_FIRMWARE_VERSION_2: u32 = 0x10c;

/// What the TPM says of itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Properties {
    /// Its maker's four characters, as `INTC`, padded with zeros.
    pub manufacturer: [u8; 4],
    /// Its firmware's version, the four numbers of its two version words.
    pub firmware: [u16; 4],
}

/// Sends `command` and returns what follows the answer's header.
///
/// # Errors
///
/// [`Error::Refused`] for a response code other than success,
/// [`Error::Version12`] for a TPM 1.2's answer, [`Error::BadAnswer`] for a
/// header that does not fit the answer, and the transport's errors.
pub fn send<'a>(
    tpm: &mut impl Transport,
    buffer: &'a mut [u8],
    command: &[u8],
) -> Result<&'a [u8], Error> {
    buffer.get_mut(..command.len()).ok_or(Error::BadCommand)?.copy_from_slice(command);
    let len = tpm.transmit(buffer, command.len())?;
    body(buffer.get(..len).ok_or(Error::BadAnswer)?)
}

/// Whether `error` is the chip asking for the same command a little later.
pub fn asks_again(error: &Error) -> bool {
    matches!(error, Error::Refused(code) if LATER.contains(code))
}

/// What follows the header of `answer`, if it is a success.
fn body(answer: &[u8]) -> Result<&[u8], Error> {
    let (header, body) = answer.split_at_checked(HEADER_SIZE).ok_or(Error::BadAnswer)?;
    let tag = u16::from_be_bytes([header[0], header[1]]);
    if tag == VERSION_12 {
        return Err(Error::Version12);
    }
    if !(tag == NO_SESSIONS || tag == SESSIONS) || u32_at(header, 2) != Some(answer.len() as u32) {
        return Err(Error::BadAnswer);
    }
    match u32_at(header, 6) {
        Some(0) => Ok(body),
        Some(code) => Err(Error::Refused(code)),
        None => Err(Error::BadAnswer),
    }
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Fills `random` from the TPM's generator and returns how many bytes it
/// gave, at most 32. A TPM the firmware did not start is started first.
///
/// # Errors
///
/// Those of [`send`].
pub fn random(
    tpm: &mut impl Transport,
    buffer: &mut [u8],
    random: &mut [u8; 32],
) -> Result<usize, Error> {
    match send(tpm, buffer, &GET_RANDOM_32) {
        Ok(body) => return read_random(body, random),
        Err(Error::Refused(RC_INITIALIZE)) => {
            send(tpm, buffer, &STARTUP_CLEAR)?;
        }
        Err(err) => return Err(err),
    }
    read_random(send(tpm, buffer, &GET_RANDOM_32)?, random)
}

/// Copies the bytes of GetRandom's answer into `random`.
fn read_random(body: &[u8], random: &mut [u8; 32]) -> Result<usize, Error> {
    let (len, bytes) = body.split_first_chunk::<2>().ok_or(Error::BadAnswer)?;
    let len = usize::from(u16::from_be_bytes(*len));
    let bytes = bytes.get(..len).ok_or(Error::BadAnswer)?;
    random.get_mut(..len).ok_or(Error::BadAnswer)?.copy_from_slice(bytes);
    Ok(len)
}

/// Asks the TPM who made it and what firmware it runs.
///
/// # Errors
///
/// Those of [`send`].
pub fn properties(tpm: &mut impl Transport, buffer: &mut [u8]) -> Result<Properties, Error> {
    let body = send(tpm, buffer, &GET_PROPERTIES)?;
    // moreData (a byte), the capability, the count, then pairs of a
    // property and its value.
    let count = u32_at(body, 5).ok_or(Error::BadAnswer)? as usize;
    let pairs = body.get(9..).ok_or(Error::BadAnswer)?.as_chunks::<8>().0;
    let mut properties = Properties::default();
    for pair in pairs.iter().take(count) {
        let (property, value) = (u32_at(pair, 0), u32_at(pair, 4));
        let (Some(property), Some(value)) = (property, value) else { break };
        let (high, low) = ((value >> 16) as u16, value as u16);
        match property {
            PT_MANUFACTURER => properties.manufacturer = value.to_be_bytes(),
            PT_FIRMWARE_VERSION_1 => properties.firmware[..2].copy_from_slice(&[high, low]),
            PT_FIRMWARE_VERSION_2 => properties.firmware[2..].copy_from_slice(&[high, low]),
            _ => {}
        }
    }
    Ok(properties)
}
