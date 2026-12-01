// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two things bmc(8) waits for: the BMC to answer again after its
//! reset, and a new address of the BMC to answer a ping from this machine.
//! Each says what it is doing while it waits (`World::say`), since either
//! can take a minute or two.

use std::net::Ipv4Addr;
use std::thread;
use std::time::Instant;

use super::World;
use crate::ipmi::{self, Lan, Reset, Transport};

/// Sends the BMC a Cold Reset and waits for it to answer Get Device ID
/// again. The seconds from the reset to its answer, or `None` when it did
/// not answer in the time given.
///
/// A BMC answers for a moment after the command, until its reset takes
/// hold, and that answer is not the one waited for: the first look comes
/// after `World::settle`.
pub(super) fn reset_and_wait(
    link: &mut dyn Transport,
    world: &mut World,
) -> ipmi::Result<Option<u64>> {
    let sent = Instant::now();
    let outcome = ipmi::cold_reset(link)?;
    let first = match outcome {
        Reset::Answered => "The BMC is resetting",
        Reset::NoAnswer => "The BMC reset before it answered",
    };
    world.say(&format!(
        "{first}. Waiting up to {} seconds for it to answer again.",
        world.reset_wait.as_secs()
    ));
    thread::sleep(world.settle);
    loop {
        if ipmi::device_id(link).is_ok() {
            return Ok(Some(sent.elapsed().as_secs()));
        }
        if sent.elapsed() >= world.reset_wait {
            return Ok(None);
        }
        thread::sleep(world.pause);
    }
}

/// Pings the BMC's new address from this machine until it answers or
/// `World::check_wait` has passed, and puts the settings `old` back when
/// it did not. A DHCP address (`address` is `None`) is read from the BMC
/// as it gets one. Whether the new address answered.
///
/// # Errors
///
/// If the BMC cannot be asked, or the old settings cannot be put back.
pub(super) fn check_address(
    link: &mut dyn Transport,
    channel: u8,
    old: &Lan,
    address: Option<Ipv4Addr>,
    world: &mut World,
) -> ipmi::Result<bool> {
    let started = Instant::now();
    let wait = world.check_wait.as_secs();
    match address {
        Some(address) => world.say(&format!(
            "Checking that {address} answers a ping from this machine, for up to {wait} seconds."
        )),
        None => world.say(&format!(
            "Waiting up to {wait} seconds for the BMC to get an address by DHCP that answers a \
             ping from this machine."
        )),
    }
    let mut last = address;
    loop {
        let target = match address {
            Some(address) => Some(address),
            None => ipmi::read_lan(link, channel)?.address.filter(|found| !found.is_unspecified()),
        };
        if let Some(target) = target {
            last = Some(target);
            if (world.ping)(target) {
                world.say(&format!("{target} answers."));
                return Ok(true);
            }
        }
        if started.elapsed() >= world.check_wait {
            break;
        }
        thread::sleep(world.pause);
    }
    let name = last.map_or_else(|| "the BMC".to_string(), |address| address.to_string());
    world.say(&format!("No answer from {name} in {wait} seconds. Putting the old settings back."));
    ipmi::restore_lan(link, channel, old).map_err(|error| {
        ipmi::Error::Refused(format!(
            "{name} did not answer, and the old settings could not be put back: {error}"
        ))
    })?;
    world.say("The old settings are back.");
    Ok(false)
}
