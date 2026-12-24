// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! shutdown(8), reboot(8), poweroff(8) and halt(8): requests to Spark
//! over its control socket, `/system/live/spark/control` (spark(8)),
//! whose `request` the other clients use too; service(8) is in
//! `service`.
//!
//! Spark stops the services in order and then turns the machine off,
//! restarts it or halts it; with `--force` it skips the services. The
//! options are systemd's and sysvinit's.
//!
//! `--into` on `reboot` and on `shutdown -r` restarts once into the
//! firmware's settings, Windows, the previous version or Rescue
//! (reboot(8)). The firmware's settings are asked of the firmware itself,
//! by bit 0 of `OsIndications`; the others are written into
//! `boot/grub/once` on every EFI system partition, which the boot manager
//! reads at the next start. Either is written just before the request to
//! Spark and taken back if Spark refuses it or `shutdown -c` cancels it,
//! so that a restart that does not happen leaves no choice behind.
//!
//! `shutdown --show` says the shutdown that is set for later, if one is,
//! from Spark's read socket, which answers anyone; with `--json` as one
//! object, which the web console reads (`power.status`).

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;

use radix_abi::Status;
use radix_abi::errors::Kernel;
use serde::Serialize;
use slots::once::{self, Choice, Once};
use spark_api::show;

use crate::args::{Arg, Args};
use crate::efiboot::{self, Firmware, Variables};
use crate::sysupdate::place;
use crate::util::{self, Fail, fail, usage};

/// Spark's control socket.
pub const CONTROL: &str = "/system/live/spark/control";

/// Spark's read socket, which answers `status` and `show` to anyone.
pub const READ: &str = "/system/live/spark/read";

/// Sends Spark `request` on its control socket and returns its answer.
pub fn request(request: &str) -> Result<String, Fail> {
    request_at(CONTROL, request)
}

/// Sends Spark `request`, `status` or `show`, which only reads, on its
/// read socket, and returns its answer. A Spark that has no read socket,
/// one of an earlier release still running until the machine restarts,
/// is asked on its control socket, which answers root.
pub fn read(request: &str) -> Result<String, Fail> {
    match UnixStream::connect(READ) {
        Ok(stream) => exchange(stream, request),
        Err(err) if err.kind() == io::ErrorKind::NotFound => request_at(CONTROL, request),
        Err(err) => Err(util::failed(&READ, err)),
    }
}

/// Sends `request` to Spark's socket `socket`, the control socket or
/// certd's (spark(8)), and returns its answer. Only root may write to the
/// control socket, which connecting takes.
pub fn request_at(socket: &str, request: &str) -> Result<String, Fail> {
    let stream = UnixStream::connect(socket).map_err(|err| match err.kind() {
        io::ErrorKind::PermissionDenied => util::fail_with(
            4,
            format!("only root may ask this of Spark ({socket}): run the command with elevate"),
        ),
        _ => util::failed(&socket, err),
    })?;
    exchange(stream, request)
}

/// Sends `request` on `stream`, a connection to one of Spark's sockets,
/// and returns its answer.
fn exchange(mut stream: UnixStream, request: &str) -> Result<String, Fail> {
    stream.write_all(format!("{request}\n").as_bytes())?;
    let _ = stream.shutdown(Shutdown::Write);
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}

/// Sends `request`, and fails with what Spark said if it refused.
pub(crate) fn ask(request: &str) -> Result<String, Fail> {
    let answer = self::request(request)?;
    match answer.strip_prefix("error: ") {
        Some(why) => Err(fail(why.trim_end().to_string())),
        None => Ok(answer),
    }
}

/// The kernel's command line, which says what started the system.
const CMDLINE: &str = "/kernel/cmdline";

/// The word of the kernel's command line that Dukovo's boot manager gives
/// (dukovo-boot(7)).
const LOADER: &str = "loader=dukovo";

/// The firmware's variable that asks it for its settings at the next start,
/// and the one that says what it offers (UEFI 2.10, section 8.5.4).
const OS_INDICATIONS: &str = "OsIndications";
const OS_INDICATIONS_SUPPORTED: &str = "OsIndicationsSupported";

/// Bit 0 of both: start in the firmware's user interface.
const BOOT_TO_FIRMWARE_UI: u64 = 1;

/// Where `--into` restarts into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// The firmware's settings.
    Firmware,
    /// One of the boot manager's choices for a single start.
    Boot(Choice),
}

impl Next {
    /// The place `word` names.
    fn named(word: &str) -> Option<Next> {
        if word == "firmware" {
            return Some(Next::Firmware);
        }
        Choice::named(word).map(Next::Boot)
    }

    /// The word `--into` takes for it.
    fn word(self) -> &'static str {
        match self {
            Next::Firmware => "firmware",
            Next::Boot(choice) => choice.word(),
        }
    }
}

/// The value of `--into`, which `args` has just read the name of.
fn into_value(args: &mut Args) -> Result<Next, Fail> {
    let word = args.text()?;
    Next::named(&word)
        .ok_or_else(|| usage(format!("--into takes firmware, {}, not '{word}'", once::words())))
}

/// Fails if the system cannot restart into `next` once: it is asked by
/// someone other than root; or, for a choice of the boot manager, the boot
/// manager did not start it (a BIOS starts GRUB, and so may UEFI before
/// the move to the boot manager); or, for `previous`, the slot state keeps
/// no previous version, which `previous_kept` says when it is needed.
/// Nothing has been written when it fails.
fn check(
    next: Next,
    user: u32,
    cmdline: &str,
    previous_kept: impl FnOnce() -> Result<bool, Fail>,
) -> Result<(), Fail> {
    if user != 0 {
        return Err(util::fail_with(
            4,
            format!("only root may restart into {}: run the command with elevate", next.word()),
        ));
    }
    let Next::Boot(choice) = next else { return Ok(()) };
    let started_by_boot_manager =
        cmdline.split_ascii_whitespace().take_while(|&word| word != "--").any(|w| w == LOADER);
    if !started_by_boot_manager {
        return Err(fail(format!(
            "--into {choice} works once this computer starts through Dukovo's boot manager: see \
             `boot-setup status`"
        )));
    }
    if choice == Choice::Previous && !previous_kept()? {
        return Err(fail(
            "there is no previous version to start: one is kept once an update has been applied \
             (sysupdate(8))"
                .into(),
        ));
    }
    Ok(())
}

/// Whether the slot state of the running system keeps a previous version.
fn previous_kept() -> Result<bool, Fail> {
    let root = place::root()?;
    let (_, state) = place::state(&root)?;
    Ok(state.previous.is_some())
}

/// Writes the choice for the next start, as `check` allows: the firmware's
/// variable, or the block of the boot manager on every EFI system
/// partition.
fn arm(next: Next) -> Result<(), Fail> {
    let cmdline = std::fs::read_to_string(CMDLINE).unwrap_or_default();
    check(next, util::own_user(), &cmdline, previous_kept)?;
    match next {
        Next::Firmware => ask_firmware(&mut Firmware),
        Next::Boot(choice) => put_once(choice),
    }
}

/// Takes back what `arm` wrote for `next`, because Spark refused the
/// restart; says so if it cannot.
fn disarm(next: Next) {
    report(match next {
        Next::Firmware => clear_firmware(&mut Firmware),
        Next::Boot(_) => take_back_once(),
    });
}

/// Says that a choice for the next start could not be taken back.
fn report(taken: Result<(), Fail>) {
    if let Err(why) = taken {
        eprintln!("The choice for the next start is still set: {}", why.message);
    }
}

/// Sends `request`, after the choice `next` for the start after it is
/// written, and takes the choice back if Spark refuses.
fn ask_into(request: &str, next: Option<Next>) -> Result<String, Fail> {
    if let Some(next) = next {
        arm(next)?;
    }
    ask(request).inspect_err(|_| {
        if let Some(next) = next {
            disarm(next);
        }
    })
}

/// The 64-bit value of the variable `name`, if the firmware has it.
fn indications(variables: &dyn Variables, name: &str) -> Result<Option<u64>, Status> {
    Ok(variables.get(name)?.map(|bytes| {
        let mut word = [0; 8];
        let length = bytes.len().min(word.len());
        word[..length].copy_from_slice(&bytes[..length]);
        u64::from_le_bytes(word)
    }))
}

/// Sets bit 0 of `OsIndications`, leaving the others as they are, so that
/// the firmware starts in its settings at the next restart. Fails, with
/// nothing written, if `OsIndicationsSupported` lacks the bit.
fn ask_firmware(variables: &mut dyn Variables) -> Result<(), Fail> {
    let offered = match indications(variables, OS_INDICATIONS_SUPPORTED) {
        Ok(bits) => bits.is_some_and(|bits| bits & BOOT_TO_FIRMWARE_UI != 0),
        // A BIOS has no variables at all.
        Err(status) if Kernel::from_status(status) == Some(Kernel::NotSupported) => false,
        Err(status) => return Err(efiboot::refused(status)),
    };
    if !offered {
        return Err(fail(
            "this computer's firmware does not offer to start in its settings".into(),
        ));
    }
    let asked = indications(variables, OS_INDICATIONS).map_err(efiboot::refused)?.unwrap_or(0);
    variables
        .set(OS_INDICATIONS, &(asked | BOOT_TO_FIRMWARE_UI).to_le_bytes())
        .map_err(efiboot::refused)
}

/// Clears bit 0 of `OsIndications` if it is set, and no other.
fn clear_firmware(variables: &mut dyn Variables) -> Result<(), Fail> {
    let asked = match indications(variables, OS_INDICATIONS) {
        Ok(Some(bits)) if bits & BOOT_TO_FIRMWARE_UI != 0 => bits,
        Ok(_) => return Ok(()),
        Err(status) if Kernel::from_status(status) == Some(Kernel::NotSupported) => return Ok(()),
        Err(status) => return Err(efiboot::refused(status)),
    };
    variables
        .set(OS_INDICATIONS, &(asked & !BOOT_TO_FIRMWARE_UI).to_le_bytes())
        .map_err(efiboot::refused)
}

/// The block that follows `current`, the file's bytes if it is there, with
/// `choice` in it: its serial one more than the block's, so that the
/// boot manager's log tells it from the one before.
fn next_block(current: Option<&[u8]>, choice: Option<Choice>) -> [u8; slots::envblock::BLOCK] {
    let serial = current.and_then(once::decode).map_or(0, |once| once.serial);
    once::encode(Once { choice, serial: serial.saturating_add(1) })
}

/// The empty block that takes back the choice in `current`, if it holds one.
fn emptied(current: Option<&[u8]>) -> Option<[u8; slots::envblock::BLOCK]> {
    let held = current.and_then(once::decode)?;
    held.choice.map(|_| next_block(current, None))
}

/// The file `boot/grub/once` of the EFI system partition `name`, if it has
/// one.
fn read_once(name: &str) -> Result<Option<Vec<u8>>, Fail> {
    disk::esp::read_file(place::device(name, false)?, once::FILE, slots::envblock::BLOCK)
        .map_err(|why| fail(format!("/devices/{name}: {why}")))
}

/// Writes each block of `blocks` over the file `boot/grub/once` of its
/// partition, in place. As the slot state is written, a partition that
/// cannot be written is said, and fails only if none could be.
fn write_once(blocks: &[(String, [u8; slots::envblock::BLOCK])]) -> Result<(), Fail> {
    let mut written = 0;
    let mut problems = Vec::new();
    for (name, block) in blocks {
        let done = place::device(name, true).and_then(|device| {
            disk::esp::overwrite_file(device, once::FILE, block)
                .map_err(|why| fail(format!("/devices/{name}: {}: {why}", once::FILE)))
        });
        match done {
            Ok(()) => written += 1,
            Err(err) => problems.push(err.message),
        }
    }
    match (written, problems.is_empty()) {
        (_, true) => Ok(()),
        (0, false) => Err(fail(problems.join("; "))),
        (_, false) => {
            eprintln!("{}", problems.join("; "));
            Ok(())
        }
    }
}

/// The root's EFI system partitions, where the slot state is kept.
fn partitions() -> Result<Vec<String>, Fail> {
    let found = place::partitions(&place::root()?)?;
    if found.is_empty() {
        return Err(fail("the disks of the root have no EFI system partition".into()));
    }
    Ok(found)
}

/// Makes `choice` the next start's, on every EFI system partition, under
/// the lock on the slot state. Every block is read before any is written.
fn put_once(choice: Choice) -> Result<(), Fail> {
    let partitions = partitions()?;
    let _lock = place::lock()?;
    let mut blocks = Vec::new();
    for name in partitions {
        let block = next_block(read_once(&name)?.as_deref(), Some(choice));
        blocks.push((name, block));
    }
    write_once(&blocks)
}

/// The blocks that take back a choice, with the partitions that hold one.
fn choices_held(
    partitions: &[String],
) -> Result<Vec<(String, [u8; slots::envblock::BLOCK])>, Fail> {
    let mut blocks = Vec::new();
    for name in partitions {
        if let Some(block) = emptied(read_once(name)?.as_deref()) {
            blocks.push((name.clone(), block));
        }
    }
    Ok(blocks)
}

/// Writes the choice for the next start back empty where one is held. A
/// system with no slots on a disk, as the live system, has none to take
/// back.
fn take_back_once() -> Result<(), Fail> {
    let Ok(partitions) = partitions() else { return Ok(()) };
    // Looked at before the lock is taken, so that a cancel with no choice
    // set waits for nobody.
    if choices_held(&partitions)?.is_empty() {
        return Ok(());
    }
    let _lock = place::lock()?;
    write_once(&choices_held(&partitions)?)
}

/// Takes back both kinds of choice, as a cancelled shutdown does.
fn take_back_all() {
    report(clear_firmware(&mut Firmware));
    report(take_back_once());
}

/// Spark's words when it is asked to cancel and nothing is set.
const NOTHING_SET: &str = "no shutdown is pending";

/// How the machine ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    PowerOff,
    Reboot,
    Halt,
}

impl End {
    fn verb(self) -> &'static str {
        match self {
            End::PowerOff => "poweroff",
            End::Reboot => "reboot",
            End::Halt => "halt",
        }
    }
}

/// The seconds from `now` (seconds since the epoch, with `local_hm` its
/// local hour and minute) until `time`: `now`, `+MINUTES` or `HH:MM`, the
/// next time the clock says so.
fn delay(time: &str, local_hm: (u32, u32)) -> Option<u64> {
    if time == "now" {
        return Some(0);
    }
    if let Some(minutes) = time.strip_prefix('+') {
        return minutes.parse::<u64>().ok().map(|m| m.saturating_mul(60));
    }
    let (h, m) = time.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if h > 23 || m > 59 {
        return None;
    }
    let (now_h, now_m) = local_hm;
    let (at, now) = (h * 60 + m, now_h * 60 + now_m);
    let minutes = if at > now { at - now } else { at + 24 * 60 - now };
    Some(u64::from(minutes) * 60)
}

/// The local hour and minute now.
fn local_hm() -> (u32, u32) {
    let now = (util::now_ns() / 1_000_000_000) as i64;
    let hm = util::local_time(now, "%H %M");
    let mut parts = hm.split(' ').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// A shutdown that is set for later, as `shutdown --show --json` prints
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Pending {
    /// What it ends in: `reboot`, `poweroff` or `halt`, the words of its
    /// command.
    pub end: &'static str,
    /// How long until it begins, as Spark said it.
    pub in_seconds: u64,
    /// When it begins, in milliseconds since 1970: the time of the read
    /// and [`Pending::in_seconds`], so to the second. Spark's own times are
    /// since the machine started, which a page cannot show as a time of
    /// day.
    pub at_ms: u64,
}

/// The shutdown that Spark's `show` document `document`, read at `now_ms`
/// (milliseconds since 1970), says is set, if one is. An end that this
/// program does not know the words of is told as Spark said it would
/// never be: a halt.
pub fn pending(document: &show::Show, now_ms: u64) -> Option<Pending> {
    let shutdown = document.shutdown.as_ref()?;
    let end = match shutdown.end.as_str() {
        "restart" => End::Reboot,
        "power off" => End::PowerOff,
        _ => End::Halt,
    };
    Some(Pending {
        end: end.verb(),
        in_seconds: shutdown.in_seconds,
        at_ms: now_ms.saturating_add(shutdown.in_seconds.saturating_mul(1000)),
    })
}

/// What `shutdown --show --json` prints.
#[derive(Serialize)]
struct Shown {
    format: u32,
    shutdown: Option<Pending>,
}

/// `shutdown --show [--json]`: the shutdown that is set, from Spark's read
/// socket.
fn show(json: bool) -> Result<i32, Fail> {
    let document = show::parse(&read("show")?).map_err(fail)?;
    let pending = pending(&document, util::now_ns() / 1_000_000);
    if json {
        let shown = Shown { format: 1, shutdown: pending };
        println!("{}", serde_json::to_string(&shown).map_err(|err| fail(err.to_string()))?);
        return Ok(0);
    }
    match pending {
        None => println!("No shutdown is set."),
        Some(pending) => {
            let at = i64::try_from(pending.at_ms / 1000).unwrap_or(i64::MAX);
            let when = util::local_time(at, "%a %Y-%m-%d %H:%M:%S %Z");
            println!(
                "The system {} is set for {when}, in {} seconds; `shutdown -c` cancels it.",
                pending.end, pending.in_seconds
            );
        }
    }
    Ok(0)
}

/// shutdown(8): `shutdown [-H|-P|-r|-h] [-k] [--no-wall] [TIME] [MESSAGE...]`,
/// `shutdown -c`, or `shutdown --show [--json]`.
pub fn shutdown(args: &mut Args) -> Result<i32, Fail> {
    let mut end = End::PowerOff;
    let (mut cancel, mut warn_only, mut wall) = (false, false, true);
    let (mut showing, mut json) = (false, false);
    let mut into = None;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('H') => end = End::Halt,
            Arg::Long(l) if l == "halt" => end = End::Halt,
            Arg::Short('P' | 'h') => end = End::PowerOff,
            Arg::Long(l) if l == "poweroff" => end = End::PowerOff,
            Arg::Short('r') => end = End::Reboot,
            Arg::Long(l) if l == "reboot" => end = End::Reboot,
            Arg::Short('k') => warn_only = true,
            Arg::Long(l) if l == "no-wall" => wall = false,
            Arg::Short('c') => cancel = true,
            Arg::Long(l) if l == "show" => showing = true,
            Arg::Long(l) if l == "json" => json = true,
            Arg::Long(l) if l == "into" => into = Some(into_value(args)?),
            Arg::Long(l) if l == "help" => {
                println!(
                    "shutdown [OPTIONS...] [TIME] [WALL...]\n\n\
                     Shut down the system.\n\n\
                     \x20 -H --halt      Halt the machine\n\
                     \x20 -P --poweroff  Power off the machine (the default)\n\
                     \x20 -r --reboot    Reboot the machine\n\
                     \x20    --into WHAT Reboot into firmware, previous, rescue or windows, once\n\
                     \x20 -h             Equivalent to --poweroff\n\
                     \x20 -k             Don't halt/power off/reboot, just send warnings\n\
                     \x20    --no-wall   Don't send a wall message\n\
                     \x20 -c             Cancel a pending shutdown\n\
                     \x20    --show      Show the pending shutdown (--json as an object)\n\n\
                     TIME is `now', `+MINUTES' or `HH:MM'; the default is +1."
                );
                return Ok(0);
            }
            Arg::Operand(value) => operands.push(value.to_string_lossy().into_owned()),
            other => return Err(args.unknown(&other)),
        }
    }
    if json && !showing {
        return Err(usage("--json goes with --show".into()));
    }
    if into.is_some() && (end != End::Reboot || cancel || showing) {
        return Err(usage("--into goes with -r, and with no other request".into()));
    }
    if showing {
        if cancel || !operands.is_empty() {
            return Err(usage("--show takes no time and goes with no other request".into()));
        }
        return show(json);
    }
    if cancel {
        // As systemd's: with nothing set there is nothing to cancel, and
        // that is no failure, so a script or a play can cancel twice.
        match self::request("cancel")?.strip_prefix("error: ") {
            Some(why) if why.trim_end() == NOTHING_SET => {
                if wall {
                    eprintln!("No shutdown was set.");
                }
            }
            Some(why) => return Err(fail(why.trim_end().to_string())),
            None if wall => eprintln!("The system shutdown has been cancelled."),
            None => {}
        }
        take_back_all();
        return Ok(0);
    }
    let time = operands.first().cloned().unwrap_or_else(|| "+1".into());
    let Some(seconds) = delay(&time, local_hm()) else {
        return Err(usage(format!("Failed to parse time specification: {time}")));
    };
    let message = operands.get(1..).map_or_default(|words| words.join(" "));
    let what = match end {
        End::PowerOff => "power-off",
        End::Reboot => "reboot",
        End::Halt => "halt",
    };
    if wall && !message.is_empty() {
        eprintln!("{message}");
    }
    if warn_only {
        eprintln!("The system will not {}: -k only warns.", end.verb());
        return Ok(0);
    }
    ask_into(&format!("{} {seconds}", end.verb()), into)?;
    if seconds > 0 {
        let now = (util::now_ns() / 1_000_000_000) as i64;
        let at = now.saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX));
        let when = util::local_time(at, "%a %Y-%m-%d %H:%M:%S %Z");
        eprintln!("The system {what} is scheduled for {when}, use 'shutdown -c' to cancel.");
    }
    Ok(0)
}

/// reboot(8), poweroff(8) and halt(8): `NAME [-f] [-p] [--reboot|--poweroff|--halt]`.
fn end_now(args: &mut Args, mut end: End) -> Result<i32, Fail> {
    let (mut force, mut into) = (false, None);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('f') => force = true,
            Arg::Long(l) if l == "into" => into = Some(into_value(args)?),
            Arg::Long(l) if l == "force" => force = true,
            Arg::Short('p') if end == End::Halt => end = End::PowerOff,
            Arg::Long(l) if l == "poweroff" => end = End::PowerOff,
            Arg::Long(l) if l == "reboot" => end = End::Reboot,
            Arg::Long(l) if l == "halt" => end = End::Halt,
            // Kept for scripts: there is no wtmp to write, and the kernel
            // syncs the disks whatever is asked.
            Arg::Short('w' | 'd' | 'n') => {}
            Arg::Long(l)
                if ["wtmp-only", "no-wtmp", "no-sync", "no-wall"].contains(&l.as_str()) => {}
            Arg::Long(l) if l == "help" => {
                println!(
                    "{} [OPTIONS...]\n\n{} the system.\n\n\
                     \x20    --halt      Halt the machine\n\
                     \x20 -p --poweroff  Switch off the machine\n\
                     \x20    --reboot    Reboot the machine\n\
                     \x20    --into WHAT With --reboot: start in firmware, previous, rescue or \
                     windows, once\n\
                     \x20 -f --force     Force immediate {}, without stopping the services",
                    args.tool,
                    match end {
                        End::PowerOff => "Power off",
                        End::Reboot => "Reboot",
                        End::Halt => "Halt",
                    },
                    end.verb()
                );
                return Ok(0);
            }
            other => return Err(args.unknown(&other)),
        }
    }
    if into.is_some() && end != End::Reboot {
        return Err(usage("--into goes with a reboot".into()));
    }
    let request = if force { format!("{} --force", end.verb()) } else { end.verb().to_string() };
    ask_into(&request, into)?;
    Ok(0)
}

/// reboot(8).
pub fn reboot(args: &mut Args) -> Result<i32, Fail> {
    end_now(args, End::Reboot)
}

/// poweroff(8).
pub fn poweroff(args: &mut Args) -> Result<i32, Fail> {
    end_now(args, End::PowerOff)
}

/// halt(8).
pub fn halt(args: &mut Args) -> Result<i32, Fail> {
    end_now(args, End::Halt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(delay("now", (10, 0)), Some(0));
        assert_eq!(delay("+5", (10, 0)), Some(300));
        // 584 years does not wrap round to 26 seconds.
        assert_eq!(delay("+307445735", (10, 0)), Some(18_446_744_100));
        assert_eq!(delay("+18446744073709551615", (10, 0)), Some(u64::MAX));
        assert_eq!(delay("10:30", (10, 0)), Some(1800));
        // A time that has passed today is tomorrow's.
        assert_eq!(delay("09:00", (10, 0)), Some(23 * 3600));
        assert_eq!(delay("24:00", (10, 0)), None);
        assert_eq!(delay("soon", (10, 0)), None);
    }

    /// Spark's `show` document with `shutdown`, written an hour after the
    /// machine started.
    fn document(shutdown: Option<(&str, u64)>) -> show::Show {
        show::Show {
            show_version: show::VERSION,
            now_ms: 3_600_000,
            shutdown: shutdown
                .map(|(end, in_seconds)| show::Shutdown { end: end.into(), in_seconds }),
            ..show::Show::default()
        }
    }

    #[test]
    fn the_pending_shutdown_is_told_in_the_command_s_words_with_its_time() {
        assert_eq!(pending(&document(None), 5_000), None);
        // The time is the read's, by the clock of days, and not Spark's,
        // which counts from the start.
        let restart = pending(&document(Some(("restart", 60))), 5_000).unwrap();
        assert_eq!(restart, Pending { end: "reboot", in_seconds: 60, at_ms: 65_000 });
        assert_eq!(pending(&document(Some(("power off", 1))), 0).unwrap().end, "poweroff");
        assert_eq!(pending(&document(Some(("halt", 1))), 0).unwrap().end, "halt");
        let shown = Shown { format: 1, shutdown: Some(restart) };
        assert_eq!(
            serde_json::to_string(&shown).unwrap(),
            r#"{"format":1,"shutdown":{"end":"reboot","in_seconds":60,"at_ms":65000}}"#
        );
        let none = Shown { format: 1, shutdown: None };
        assert_eq!(serde_json::to_string(&none).unwrap(), r#"{"format":1,"shutdown":null}"#);
    }

    const GRUB_START: &str = "root=UUID=0f1e2d3c slot=a panic=10 quiet";
    const BOOT_MANAGER_START: &str =
        "root=UUID=0f1e2d3c slot=a loader=dukovo image=1.2.0 panic=10 quiet";

    fn refused(next: Next, user: u32, cmdline: &str, previous: bool) -> Option<String> {
        check(next, user, cmdline, || Ok(previous)).err().map(|why| why.message)
    }

    #[test]
    fn only_root_restarts_into_anywhere() {
        for word in ["firmware", "previous", "rescue", "windows"] {
            let next = Next::named(word).unwrap();
            let why = refused(next, 1000, BOOT_MANAGER_START, true).unwrap();
            assert_eq!(
                why,
                format!("only root may restart into {word}: run the command with elevate")
            );
            assert_eq!(refused(next, 0, BOOT_MANAGER_START, true), None);
        }
    }

    #[test]
    fn a_start_by_grub_or_a_bios_refuses_the_boot_managers_choices() {
        for choice in Choice::ALL {
            let why = refused(Next::Boot(choice), 0, GRUB_START, true).unwrap();
            assert_eq!(
                why,
                format!(
                    "--into {choice} works once this computer starts through Dukovo's boot \
                     manager: see `boot-setup status`"
                )
            );
        }
        // The word counts among the kernel's, not the first program's.
        let after = "slot=a -- loader=dukovo";
        assert!(refused(Next::Boot(Choice::Rescue), 0, after, true).is_some());
        assert!(refused(Next::Boot(Choice::Rescue), 0, "", true).is_some());
        assert_eq!(refused(Next::Boot(Choice::Rescue), 0, BOOT_MANAGER_START, true), None);
        // The firmware's settings need no boot manager.
        assert_eq!(refused(Next::Firmware, 0, GRUB_START, false), None);
    }

    #[test]
    fn previous_needs_a_previous_version_and_nothing_else_looks_for_one() {
        let why = refused(Next::Boot(Choice::Previous), 0, BOOT_MANAGER_START, false).unwrap();
        assert!(why.starts_with("there is no previous version to start"), "{why}");
        assert_eq!(refused(Next::Boot(Choice::Previous), 0, BOOT_MANAGER_START, true), None);
        let unread =
            |next| check(next, 0, BOOT_MANAGER_START, || panic!("the slot state was read"));
        assert!(unread(Next::Boot(Choice::Rescue)).is_ok());
        assert!(unread(Next::Boot(Choice::Windows)).is_ok());
        assert!(unread(Next::Firmware).is_ok());
        // A slot state that cannot be read is its own failure.
        let failed = check(Next::Boot(Choice::Previous), 0, BOOT_MANAGER_START, || {
            Err(fail("no root".into()))
        });
        assert_eq!(failed.unwrap_err().message, "no root");
    }

    #[test]
    fn the_words_of_into_name_the_firmware_and_each_choice() {
        assert_eq!(Next::named("firmware"), Some(Next::Firmware));
        assert_eq!(Next::named("windows"), Some(Next::Boot(Choice::Windows)));
        assert_eq!(Next::named("Windows"), None);
        assert_eq!(Next::named(""), None);
        for word in ["firmware", "previous", "rescue", "windows"] {
            assert_eq!(Next::named(word).unwrap().word(), word);
        }
    }

    #[test]
    fn the_block_written_holds_the_choice_and_a_serial_one_more_than_the_blocks() {
        let old = once::encode(Once { choice: None, serial: 7 });
        let block = next_block(Some(&old), Some(Choice::Rescue));
        assert_eq!(once::decode(&block), Some(Once { choice: Some(Choice::Rescue), serial: 8 }));
        let again = next_block(Some(&block), Some(Choice::Windows));
        assert_eq!(once::decode(&again), Some(Once { choice: Some(Choice::Windows), serial: 9 }));
        // A partition with no block, or one that is not GRUB's, starts at 1.
        for current in [None, Some(&b"not a block"[..])] {
            let first = next_block(current, Some(Choice::Previous));
            assert_eq!(
                once::decode(&first),
                Some(Once { choice: Some(Choice::Previous), serial: 1 })
            );
        }
        let last = once::encode(Once { choice: None, serial: u32::MAX });
        assert_eq!(once::decode(&next_block(Some(&last), None)).unwrap().serial, u32::MAX);
        assert_eq!(block.len(), slots::envblock::BLOCK);
    }

    #[test]
    fn a_choice_taken_back_leaves_an_empty_block_and_a_block_without_one_alone() {
        let held = once::encode(Once { choice: Some(Choice::Windows), serial: 4 });
        let after = emptied(Some(&held)).unwrap();
        assert_eq!(once::decode(&after), Some(Once { choice: None, serial: 5 }));
        assert_eq!(emptied(Some(&after)), None);
        assert_eq!(emptied(Some(&once::cleared(0))), None);
        assert_eq!(emptied(None), None);
        assert_eq!(emptied(Some(b"not a block")), None);
    }

    /// The firmware's variables of a test.
    #[derive(Default)]
    struct FakeVariables(std::collections::BTreeMap<String, Vec<u8>>);

    impl Variables for FakeVariables {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Status> {
            Ok(self.0.get(name).cloned())
        }

        fn set(&mut self, name: &str, data: &[u8]) -> Result<(), Status> {
            self.0.insert(name.to_string(), data.to_vec());
            Ok(())
        }

        fn delete(&mut self, name: &str) -> Result<(), Status> {
            self.0.remove(name);
            Ok(())
        }

        fn names(&self) -> Result<Vec<String>, Status> {
            Ok(self.0.keys().cloned().collect())
        }
    }

    fn firmware_offering(supported: u64, asked: Option<u64>) -> FakeVariables {
        let mut variables = FakeVariables::default();
        variables.set(OS_INDICATIONS_SUPPORTED, &supported.to_le_bytes()).unwrap();
        if let Some(asked) = asked {
            variables.set(OS_INDICATIONS, &asked.to_le_bytes()).unwrap();
        }
        variables
    }

    #[test]
    fn the_firmwares_settings_are_asked_for_by_bit_0_alone() {
        // Bit 2 is capsule delivery, which a restart must keep asking for.
        let mut variables = firmware_offering(0b101, Some(0b100));
        ask_firmware(&mut variables).unwrap();
        assert_eq!(variables.0[OS_INDICATIONS], 0b101u64.to_le_bytes());
        let mut fresh = firmware_offering(0b1, None);
        ask_firmware(&mut fresh).unwrap();
        assert_eq!(fresh.0[OS_INDICATIONS], 1u64.to_le_bytes());
    }

    #[test]
    fn a_firmware_that_does_not_offer_its_settings_is_asked_for_nothing() {
        let words = "this computer's firmware does not offer to start in its settings";
        for mut variables in [
            firmware_offering(0b100, Some(0)),
            firmware_offering(0, None),
            FakeVariables::default(),
        ] {
            let before = variables.0.clone();
            assert_eq!(ask_firmware(&mut variables).unwrap_err().message, words);
            assert_eq!(variables.0, before);
        }
    }

    #[test]
    fn a_cancelled_ask_clears_bit_0_and_leaves_the_others() {
        let mut variables = firmware_offering(0b101, Some(0b101));
        clear_firmware(&mut variables).unwrap();
        assert_eq!(variables.0[OS_INDICATIONS], 0b100u64.to_le_bytes());
        // Nothing asked, or nothing there, writes nothing.
        let mut quiet = firmware_offering(0b101, Some(0b100));
        clear_firmware(&mut quiet).unwrap();
        assert_eq!(quiet.0[OS_INDICATIONS], 0b100u64.to_le_bytes());
        let mut none = FakeVariables::default();
        clear_firmware(&mut none).unwrap();
        assert!(none.0.is_empty());
    }

    #[test]
    fn a_time_at_the_end_of_the_clock_does_not_wrap() {
        let far = pending(&document(Some(("restart", u64::MAX))), u64::MAX - 5).unwrap();
        assert_eq!(far.at_ms, u64::MAX);
    }
}
