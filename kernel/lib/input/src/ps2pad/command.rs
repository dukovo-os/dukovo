// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands a probe sends a touchpad, each waited for in turn.
//!
//! Every byte goes through `crate::ps2::Command`, with its waits for the
//! acknowledgment and the reply, RESEND and ERROR, as the mouse's do. What
//! is here is the order each pad's documents give the bytes: a Synaptics
//! *special command*, which carries a byte as four resolutions; a Status
//! Request's three bytes, which both pads answer their questions with;
//! and Elantech's queries and register writes, each byte led by 0xF8.

use super::Port;
use crate::ps2::{Command, Failure, Reply, SET_RATE, SET_RESOLUTION, Step};

/// Sets scaling 1:1. Three in a row are Elantech's knock, and one ends any
/// special command that came before.
pub const SET_SCALING_1_1: u8 = 0xe6;
/// Asks for three bytes: the status, or the answer to a question.
pub const STATUS_REQUEST: u8 = 0xe9;
/// Stops reporting.
pub const DISABLE: u8 = 0xf5;
/// Puts every setting back to its default.
pub const SET_DEFAULTS: u8 = 0xf6;
/// Leads each byte of an Elantech query or register write
/// (`elantech.rst`: ETP_PS2_CUSTOM_COMMAND).
pub const ELANTECH_CUSTOM: u8 = 0xf8;
/// After [`ELANTECH_CUSTOM`]: a register is read or written.
const ELANTECH_REGISTER: u8 = 0x00;

/// Sends `command` on `port` and waits for what it waits for.
///
/// # Errors
///
/// What the command failed with. A byte the controller does not take is
/// one the device never acknowledged: [`Failure::Silent`].
pub fn run(port: &mut dyn Port, mut command: Command) -> Result<Reply, Failure> {
    let mut step = command.start(port.now_ns());
    loop {
        step = match step {
            Step::Send(byte) if port.send(byte) => Step::Wait,
            Step::Send(_) => return Err(Failure::Silent),
            Step::Wait => match port.receive(command.deadline_ns()) {
                Some((at_ns, byte)) => command.feed(byte, at_ns),
                None => command.expire(port.now_ns()),
            },
            Step::Done(reply) => return Ok(reply),
            Step::Failed(failure) => return Err(failure),
        };
    }
}

/// Sends each of `bytes` in turn, which the device only acknowledges.
///
/// # Errors
///
/// What the first that failed failed with.
pub fn send(port: &mut dyn Port, bytes: &[u8]) -> Result<(), Failure> {
    bytes.iter().try_for_each(|&byte| run(port, Command::send(byte)).map(drop))
}

/// Asks for the device's three status bytes: one number, the first byte
/// highest, as both pads' documents count them.
///
/// # Errors
///
/// What the request failed with.
pub fn status(port: &mut dyn Port) -> Result<u32, Failure> {
    let reply = run(port, Command::ask(STATUS_REQUEST, 3))?;
    Ok(reply.bytes().iter().fold(0, |value, &byte| (value << 8) | u32::from(byte)))
}

/// Carries `byte` to a Synaptics pad as the guide's special command: Set
/// Scaling 1:1, then four Set Resolutions, each with two of the byte's
/// bits, highest first. What follows says what it is for: a Status
/// Request asks a question, Set Sample Rate sets something.
///
/// # Errors
///
/// What the first byte that failed failed with.
pub fn special(port: &mut dyn Port, byte: u8) -> Result<(), Failure> {
    send(port, &[SET_SCALING_1_1])?;
    for shift in [6, 4, 2, 0] {
        send(port, &[SET_RESOLUTION, (byte >> shift) & 0x03])?;
    }
    Ok(())
}

/// Asks a Synaptics pad `query` (its *information query*): the answer's
/// three bytes as one number.
///
/// # Errors
///
/// What the first byte that failed failed with.
pub fn synaptics_query(port: &mut dyn Port, query: u8) -> Result<u32, Failure> {
    special(port, query)?;
    status(port)
}

/// Sends a Synaptics pad `byte` as a special command that Set Sample Rate
/// `rate` completes: how its mode byte, its gesture mode and the bytes
/// for its pass-through port travel.
///
/// # Errors
///
/// What the first byte that failed failed with.
pub fn synaptics_set(port: &mut dyn Port, byte: u8, rate: u8) -> Result<(), Failure> {
    special(port, byte)?;
    send(port, &[SET_RATE, rate])
}

/// Asks a version 3 or 4 Elantech pad `query`: the answer's three bytes
/// as one number.
///
/// # Errors
///
/// What the first byte that failed failed with.
pub fn elantech_query(port: &mut dyn Port, query: u8) -> Result<u32, Failure> {
    send(port, &[ELANTECH_CUSTOM, query])?;
    status(port)
}

/// Writes `value` to a version 3 or 4 Elantech pad's register
/// `register`. Version 4 takes the register access byte once more before
/// the value.
///
/// # Errors
///
/// What the first byte that failed failed with.
pub fn elantech_write(
    port: &mut dyn Port,
    version_4: bool,
    register: u8,
    value: u8,
) -> Result<(), Failure> {
    send(port, &[ELANTECH_CUSTOM, ELANTECH_REGISTER, ELANTECH_CUSTOM, register])?;
    if version_4 {
        send(port, &[ELANTECH_CUSTOM, ELANTECH_REGISTER])?;
    }
    send(port, &[ELANTECH_CUSTOM, value, SET_SCALING_1_1])
}
