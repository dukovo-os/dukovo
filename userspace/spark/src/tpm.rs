// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Spark measures into the TPM (ADR 0973): that the system starts.
//!
//! What is sealed to the startup stub's measurements is given out until the
//! register they are in changes. So Spark extends it before it mounts any
//! disk: whatever a disk holds, even one put in to take the system's place,
//! runs with what was sealed out of its reach. `tpm log` names the event,
//! which is not in the firmware's log.

use alloc::vec::Vec;

use libradix::abi::capability::Rights;
use libradix::abi::directory::OpenFlags;
use libradix::abi::errors::File as FileError;
use radix_rt::fs::{Dir, File};
use radix_rt::println;

/// The register of the startup image, and the event's text: `PCR_IMAGE` and
/// `PHASES` of the boot programs' `measured` crate, and dukovo-start(5).
const PCR: u32 = 11;
const EVENT: &[u8] = b"dukovo:root-open";

/// The parts of `TPM2_PCR_Event` (TPM 2.0 Library, part 3, 22.4): the tag of
/// a command with an authorization, the command's code, and the empty
/// password by which anyone may extend a register: its handle
/// (`TPM_RS_PW`), no nonce, no attributes, no password.
const TAG_SESSIONS: u16 = 0x8002;
const CODE: u32 = 0x13c;
const NO_PASSWORD: [u8; 9] = [0x40, 0, 0, 0x09, 0, 0, 0, 0, 0];

/// How often a chip that asks for the command again gets it.
const TRIES: u32 = 5;

/// Extends the register with the event, on a computer with a TPM. A failure
/// is said and stops nothing.
pub fn close_seals(root: &Dir) {
    let rw = Rights::READ.union(Rights::WRITE);
    let tpm = match root.open("devices/tpm0", OpenFlags::NONE, rw) {
        Ok(tpm) => tpm,
        Err(err) if err.is(FileError::NotFound) => return,
        Err(err) => {
            println!("spark: cannot open the TPM, so what is sealed in it stays open: {err}");
            return;
        }
    };
    let mut code = 0;
    for _ in 0..TRIES {
        match send(&tpm, &command()) {
            Ok(0) => return,
            Ok(refused) => code = refused,
            Err(err) => {
                println!("spark: the TPM took no measurement, so what is sealed stays open: {err}");
                return;
            }
        }
    }
    println!("spark: the TPM refused a measurement ({code:#x}), so what is sealed stays open");
}

/// The whole command.
fn command() -> Vec<u8> {
    let mut parts = Vec::new();
    parts.extend_from_slice(&PCR.to_be_bytes());
    parts.extend_from_slice(&(NO_PASSWORD.len() as u32).to_be_bytes());
    parts.extend_from_slice(&NO_PASSWORD);
    parts.extend_from_slice(&(EVENT.len() as u16).to_be_bytes());
    parts.extend_from_slice(EVENT);

    let size = 2 + 4 + 4 + parts.len();
    let mut command = Vec::with_capacity(size);
    command.extend_from_slice(&TAG_SESSIONS.to_be_bytes());
    command.extend_from_slice(&(size as u32).to_be_bytes());
    command.extend_from_slice(&CODE.to_be_bytes());
    command.extend_from_slice(&parts);
    command
}

/// Sends `command` and returns the answer's response code: 0 when the chip
/// did it. An answer too short to have one is a refusal.
fn send(tpm: &File, command: &[u8]) -> radix_rt::fs::Result<u32> {
    tpm.write_all_at(0, command)?;
    let mut answer = [0; 512];
    let got = tpm.read_at(0, &mut answer)?;
    let code = answer[..got].get(6..10).and_then(|code| code.try_into().ok());
    Ok(code.map_or(u32::MAX, u32::from_be_bytes))
}
