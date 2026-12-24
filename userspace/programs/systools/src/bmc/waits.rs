// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two things bmc(8) waits for: the BMC to answer again after its
//! reset, and a new address of the BMC to answer a ping from this machine.
//! Each says what it is doing while it waits (`World::say`), since either
//! can take a minute or two. A change of the BMC's address is undone when
//! it fails, is stopped by a signal or leaves an address that does not
//! answer, so that the server is not cut off from whoever manages it
//! (ADR 0666).

use std::net::Ipv4Addr;
use std::thread;
use std::time::Instant;

use super::World;
use super::views::{LanChangeView, LanView};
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

/// Refuses an `address` that answers a ping before the BMC has it: another
/// machine has it, and would answer the check of the new address for the
/// BMC.
///
/// # Errors
///
/// If `address` answers and is not the one the BMC has already.
pub(super) fn refuse_taken(address: Ipv4Addr, old: &Lan, world: &mut World) -> ipmi::Result<()> {
    if old.address != Some(address) && (world.ping)(address) {
        return Err(ipmi::Error::Refused(format!(
            "{address} already answers a ping, so another machine has it; nothing was changed"
        )));
    }
    Ok(())
}

/// Makes `change` to the BMC's network settings, which were `old`, and,
/// when `check` has a value, keeps it only if the new address answers;
/// `Some(None)` is a DHCP address, which the BMC has to be asked for.
///
/// # Errors
///
/// If the change fails or a signal stops it: the old settings are back,
/// or the error says what the BMC has now.
pub(super) fn change_lan(
    link: &mut dyn Transport,
    old: &Lan,
    check: Option<Option<Ipv4Addr>>,
    change: impl FnOnce(&mut dyn Transport) -> ipmi::Result<()>,
    world: &mut World,
) -> ipmi::Result<LanChangeView> {
    let changed = match change(link) {
        // Refused before anything was written: another change is in
        // progress.
        Err(error @ ipmi::Error::Refused(_)) => return Err(error),
        changed => changed,
    };
    // The settings to show when the new ones are kept.
    let tried = changed.and_then(|()| {
        unless_stopped(world)?;
        if let Some(address) = check
            && let Some(silent) = unanswered(link, old.channel, address, world)?
        {
            return Ok(Err(silent));
        }
        let lan = ipmi::read_lan(link, old.channel)?;
        unless_stopped(world)?;
        Ok(Ok(lan))
    });
    match tried {
        Ok(Ok(lan)) => {
            Ok(LanChangeView { lan: LanView::new(&lan), checked: check.map(|_| true), kept: true })
        }
        Ok(Err(silent)) => {
            put_back(link, old, world).map_err(|back| {
                ipmi::Error::Refused(format!("{silent} did not answer, and {back}"))
            })?;
            let lan = LanView::new(&ipmi::read_lan(link, old.channel)?);
            Ok(LanChangeView { lan, checked: Some(false), kept: false })
        }
        Err(error) => Err(ipmi::Error::Refused(match put_back(link, old, world) {
            Ok(()) => format!("{error}; the old settings are back"),
            Err(back) => format!("{error}; {back}"),
        })),
    }
}

fn unless_stopped(world: &World) -> ipmi::Result<()> {
    if (world.stopped)() {
        return Err(ipmi::Error::Refused("stopped".into()));
    }
    Ok(())
}

/// Puts the settings `old` back, and tries once more when that fails.
///
/// # Errors
///
/// If both tries fail: the words say what the BMC has now.
fn put_back(link: &mut dyn Transport, old: &Lan, world: &mut World) -> ipmi::Result<()> {
    world.say("Putting the old settings back.");
    let mut restored = ipmi::restore_lan(link, old.channel, old);
    if restored.is_err() {
        // A change that broke off can leave "set in progress", which
        // would refuse the next one. A BMC that does not take this write
        // either fails the next try, which says so.
        let _ = ipmi::end_lan_change(link, old.channel);
        restored = ipmi::restore_lan(link, old.channel, old);
    }
    let Err(error) = restored else {
        world.say("The old settings are back.");
        return Ok(());
    };
    let now = match ipmi::read_lan(link, old.channel) {
        // What the BMC would not take was never changed.
        Ok(now) if now == *old => {
            world.say("The old settings are back.");
            return Ok(());
        }
        Ok(now) => format!("the BMC now has {}", settings_words(&now)),
        Err(_) => format!(
            "the BMC does not answer, so what it has now is not known; before the change it had {}",
            settings_words(old)
        ),
    };
    Err(ipmi::Error::Refused(format!("the old settings could not be put back ({error}): {now}")))
}

/// The settings in a line, as `a static address 10.0.0.5, netmask
/// 255.255.255.0, gateway 10.0.0.1`.
fn settings_words(lan: &Lan) -> String {
    let word = |value: Option<Ipv4Addr>| {
        value.map_or_else(|| "unknown".to_string(), |value| value.to_string())
    };
    format!(
        "a {} address {}, netmask {}, gateway {}",
        lan.source.name(),
        word(lan.address),
        word(lan.mask),
        word(lan.gateway)
    )
}

/// Pings the BMC's new address from this machine until it answers or
/// `World::check_wait` has passed. A DHCP address (`address` is `None`)
/// is read from the BMC as it gets one. `None` when the new address
/// answered, else what to call the address that did not.
///
/// # Errors
///
/// If the BMC cannot be asked, or a signal stops the wait.
fn unanswered(
    link: &mut dyn Transport,
    channel: u8,
    address: Option<Ipv4Addr>,
    world: &mut World,
) -> ipmi::Result<Option<String>> {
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
        unless_stopped(world)?;
        let target = match address {
            Some(address) => Some(address),
            None => ipmi::read_lan(link, channel)?.address.filter(|found| !found.is_unspecified()),
        };
        if let Some(target) = target {
            last = Some(target);
            if (world.ping)(target) {
                world.say(&format!("{target} answers."));
                return Ok(None);
            }
        }
        if started.elapsed() >= world.check_wait {
            break;
        }
        thread::sleep(world.pause);
    }
    let name = last.map_or_else(|| "the BMC".to_string(), |address| address.to_string());
    world.say(&format!("No answer from {name} in {wait} seconds."));
    Ok(Some(name))
}
