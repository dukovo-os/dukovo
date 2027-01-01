// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! encrypt(8) on the disks the running system is on: what opens them at the
//! start. On a mirror each command does the same to every disk, so that
//! one answer opens all of them (ADR 0978).

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::Path;

use luks::Secret;
use root_encryption::machine::Tpm as Asked;
use root_encryption::members::Member;
use root_encryption::recovery::RecoveryKey;
use root_encryption::seal::{self, Found};
use root_encryption::tokens::Token;
use serde::Serialize;
use zeroize::Zeroizing;

use super::disks::{self, Disks};
use super::keeper::{self, Progress};
use super::key_servers::{self, Server};
use super::security_keys::{self, Listed};
use super::{Options, asked, in_place, new_kdf, new_passphrase, passphrase};
use crate::reports::qr;
use crate::sysupdate::place::{self, Root};
use crate::util::{self, Fail, fail, usage};
use crate::{json, prompt, unlock};

/// What the commands call the system's disk in place of a device's name.
pub(super) const SYSTEM: &str = "system";

/// The fewest characters of a PIN: the TPM takes few wrong ones, as
/// Windows's does, whose least this is.
const SHORTEST_PIN: usize = 6;

/// The system's disks, to change what opens them.
fn disks() -> Result<(Root, Disks), Fail> {
    let root = place::root()?;
    if !disks::is_encrypted(&root) {
        return Err(fail("the system's disk is not encrypted".into()));
    }
    let disks = Disks::of(&root).map_err(fail)?;
    Ok((root, disks))
}

fn problem(err: &dyn std::fmt::Display) -> Fail {
    fail(format!("the system's disk: {err}"))
}

/// As [`disks`], all of them opened: by the machine's key, or else by the
/// passphrase, which is asked for.
pub(super) fn open_disks(options: &Options) -> Result<(Root, Disks), Fail> {
    let (root, mut disks) = disks()?;
    if !disks.is_open() {
        let file = options.passphrase_file.as_deref();
        let typed = passphrase(file, "Passphrase or recovery key of the system's disk: ")?;
        opened_by(&mut disks.members, typed.bytes())?;
    }
    Ok((root, disks))
}

/// Opens every one of `members` with `typed`, a passphrase or the recovery
/// key, and gives the keyslot of each that it opened.
fn opened_by(members: &mut [Member], typed: &[u8]) -> Result<Vec<u32>, Fail> {
    let key = std::str::from_utf8(typed).ok().and_then(|text| RecoveryKey::parse(text).ok());
    let text = key.map(|key| key.text());
    let secret = match &text {
        Some(text) => Secret::Random(text.as_bytes()),
        None => Secret::Passphrase(typed),
    };
    let memory = unlock::memory_kib();
    let open = |member: &mut Member| {
        member.open(secret, memory).map_err(|err| fail(format!("{}: {err}", member.name)))
    };
    members.iter_mut().map(open).collect()
}

/// `encrypt passphrase add|change|remove system`. The new passphrase is on
/// every disk before the old one goes from any, so that a power cut leaves
/// one that opens all.
pub(super) fn change_passphrase(what: &str, options: &Options) -> Result<i32, Fail> {
    if options.slot.is_some() {
        return Err(usage(
            "--slot names a keyslot of one disk, and the system may have two".into(),
        ));
    }
    let (_, mut disks) = disks()?;
    let question = match what {
        "remove" => "Passphrase of the system's disk to remove: ",
        _ => "Passphrase that opens the system's disk: ",
    };
    let typed = passphrase(options.passphrase_file.as_deref(), question)?;
    let old = opened_by(&mut disks.members, typed.bytes())?;
    let a_persons = |member: &Member, slot: u32| member.passphrases().contains(&slot);
    if what != "add" && disks.members.iter().zip(&old).any(|(m, &slot)| !a_persons(m, slot)) {
        return Err(fail(
            "that is the recovery key, not a passphrase: encrypt recovery-key makes a new one"
                .into(),
        ));
    }
    if what == "remove" && disks.members.iter().any(is_last) {
        return Err(fail(
            "that is the last passphrase, and there is no recovery key: nothing a person knows \
             would open the system's disk"
                .into(),
        ));
    }
    if what != "remove" {
        let new = new_passphrase(options.new_passphrase_file.as_deref(), "the system's disk")?;
        let kdf = new_kdf();
        for member in &mut disks.members {
            member.add_passphrase(new.bytes(), &kdf).map_err(|err| problem(&err))?;
        }
    }
    if what != "add" {
        for (member, slot) in disks.members.iter_mut().zip(old) {
            let Member { volume, store, .. } = member;
            volume.remove_slot(store, slot).map_err(|err| problem(&err))?;
        }
    }
    let done = match what {
        "add" => "has one more passphrase",
        "change" => "has the new passphrase",
        _ => "has that passphrase no more",
    };
    writeln!(io::stdout(), "The system's disk {done}.")?;
    Ok(0)
}

/// Whether nothing a person can type would open `member` without one of its
/// passphrases.
fn is_last(member: &Member) -> bool {
    member.passphrases().len() == 1 && !has_recovery(member)
}

fn has_recovery(member: &Member) -> bool {
    member.tokens().iter().any(|(_, token)| matches!(token, Token::Recovery(_)))
}

/// `encrypt recovery-key`: a new one in place of the old.
pub(super) fn recovery_key(options: &Options) -> Result<i32, Fail> {
    let (_, mut disks) = open_disks(options)?;
    let key = RecoveryKey::new().map_err(|err| problem(&err))?;
    hand_out(&key, options)?;
    for member in &mut disks.members {
        let old: Vec<Token> = (member.tokens().into_iter())
            .map(|(_, token)| token)
            .filter(|token| matches!(token, Token::Recovery(_)))
            .collect();
        member.add(key.text().as_bytes(), Token::Recovery).map_err(|err| problem(&err))?;
        member.remove(|token| old.contains(token)).map_err(|err| problem(&err))?;
    }
    if !options.json {
        writeln!(io::stdout(), "The new recovery key opens the system's disk, and no older one.")?;
    }
    Ok(0)
}

/// What is printed of a recovery key for a program.
#[derive(Serialize)]
struct Handed<'a> {
    recovery_key: &'a str,
}

/// Shows `key`, and has its last group typed back, so that a person who
/// goes on has looked at it.
pub(super) fn hand_out(key: &RecoveryKey, options: &Options) -> Result<(), Fail> {
    let text = key.text();
    let mut out = io::stdout().lock();
    if options.json {
        writeln!(out, "{}", json::line(&Handed { recovery_key: &text })?)?;
        return Ok(out.flush()?);
    }
    writeln!(
        out,
        "The recovery key opens the system's disk if the passphrase is forgotten or the TPM does \
         not open it. Write it down or take a picture of the code, and keep it away from this \
         computer. It is shown only now:\n\n    {}\n",
        *text
    )?;
    let (columns, rows) = util::terminal_size(&out).unwrap_or_default();
    let code = qr::encode(&text);
    for line in code.and_then(|code| qr::lines(&code, columns, rows)).into_iter().flatten() {
        writeln!(out, "{line}")?;
    }
    drop(out);
    if options.yes {
        return Ok(());
    }
    let last = text.rsplit('-').next().unwrap_or_default();
    loop {
        let typed = match prompt::ask("Type its last six digits to go on: ", true)? {
            prompt::Answer::Line(line) => Zeroizing::new(line),
            prompt::Answer::Stopped => return Err(fail("nothing was changed".into())),
        };
        if typed.trim_ascii() == last.as_bytes() {
            return Ok(());
        }
        eprintln!("encrypt: those are not its last six digits");
    }
}

/// `encrypt tpm on|off`.
pub(super) fn tpm(on: bool, options: &Options) -> Result<i32, Fail> {
    if !on {
        let (_, mut disks) = disks()?;
        disks.files.keep_tpm(None).map_err(|err| problem(&err))?;
        seal::forget(&mut disks.members).map_err(|err| problem(&err))?;
        writeln!(io::stdout(), "The start asks for the disk's passphrase from now on.")?;
        return Ok(0);
    }
    let (root, disks) = disks()?;
    let pin = new_pin(options)?;
    let how = Asked::with_pin(&pin).map_err(|err| problem(&err))?;
    let before = disks.files.tpm().ok().flatten();
    disks.files.keep_tpm(Some(&how)).map_err(|err| problem(&err))?;
    let files = disks.files.clone();
    // `follow` takes them itself.
    drop(disks);
    if let Err(why) = disks::follow(&root) {
        files.keep_tpm(before.as_ref()).map_err(|err| problem(&err))?;
        return Err(fail(format!("the TPM cannot open the system's disk: {why}")));
    }
    let asks = if how.pin.is_some() { "asks for the PIN" } else { "asks for nothing" };
    writeln!(
        io::stdout(),
        "The TPM opens the system's disk from the next start on, which {asks}. If somebody \
         changes what starts this computer, it asks for the passphrase or the recovery key."
    )?;
    Ok(0)
}

/// The PIN that the options ask for; empty for none.
fn new_pin(options: &Options) -> Result<Zeroizing<String>, Fail> {
    let typed = match &options.pin_file {
        Some(path) => passphrase(Some(path), "")?.bytes().to_vec(),
        None if options.pin => {
            let (first, second) = (asked("New PIN: ")?, Zeroizing::new(asked("The same again: ")?));
            if first != *second {
                return Err(fail("the two are not the same".into()));
            }
            first
        }
        None => return Ok(Zeroizing::default()),
    };
    let pin = String::from_utf8(typed).map_err(|_| fail("the PIN is not text".into()))?;
    let pin = Zeroizing::new(pin);
    if pin.chars().count() < SHORTEST_PIN {
        return Err(fail(format!("a PIN has at least {SHORTEST_PIN} characters")));
    }
    Ok(pin)
}

/// What `encrypt status system --json` prints.
#[derive(Default, Serialize)]
struct Report {
    /// The partitions the system is on.
    disks: Vec<String>,
    /// `plain`, `prepared` until the next start, `encrypting` or
    /// `encrypted`.
    state: &'static str,
    /// Why it cannot be encrypted, if it is plain and cannot.
    refusal: Option<String>,
    /// How far it is, while it is `encrypting`.
    progress: Option<Progress>,
    passphrases: usize,
    recovery_key: bool,
    /// Whether the TPM is to open it, and with a PIN.
    tpm: bool,
    pin: bool,
    /// Why the TPM will not open it at the next start, if it is to.
    tpm_problem: Option<String>,
    /// The key servers that open it at the start.
    key_servers: Vec<Server>,
    /// The security keys that open it at the start.
    security_keys: Vec<Listed>,
}

fn report(root: &Root) -> Report {
    let disks = root.partitions.iter().map(|name| disks::partition(name).to_owned()).collect();
    let mut report = Report { disks, state: "plain", ..Report::default() };
    if !disks::is_encrypted(root) {
        let told = |name: &String| in_place::prepared(name).is_some_and(|v| in_place::is_told(&v));
        if root.partitions.iter().any(told) {
            report.state = "prepared";
        } else {
            report.refusal = in_place::refusal(root);
        }
        return report;
    }
    report.state = "encrypted";
    let disks = match Disks::of(root) {
        Ok(disks) => disks,
        Err(why) => {
            report.tpm_problem = Some(why);
            return report;
        }
    };
    if disks.members.iter().any(|member| member.volume.is_converting()) {
        report.state = "encrypting";
        report.progress = keeper::progress();
    }
    // What opens only one disk of a mirror does not open the system.
    let passphrases = disks.members.iter().map(|member| member.passphrases().len());
    report.passphrases = passphrases.min().unwrap_or(0);
    report.recovery_key = disks.members.iter().all(has_recovery);
    report.key_servers = key_servers::servers(&disks.members);
    let volumes = disks.members.iter().map(|member| &member.volume);
    report.security_keys = security_keys::listed(volumes);
    match disks.files.tpm() {
        Ok(Some(how)) => {
            (report.tpm, report.pin) = (true, how.pin.is_some());
            report.tpm_problem = tpm_problem(root, &disks);
        }
        Ok(None) => {}
        Err(err) => report.tpm_problem = Some(format!("how the TPM is asked: {err}")),
    }
    report
}

/// Why the TPM will not open `disks` at the next start: none of its secrets
/// is for one of the ways that may come.
fn tpm_problem(root: &Root, disks: &Disks) -> Option<String> {
    let wanted = tpm2::Tpm::open()
        .map_err(|err| err.to_string())
        .and_then(|mut tpm| disks::wanted(root, &mut tpm));
    let wanted = match wanted {
        Ok(wanted) => wanted,
        Err(why) => return Some(why),
    };
    let sealed = |wanted: &seal::Wanted| {
        matches!(seal::find(&disks.members, &wanted.values), Found::Secrets(_))
    };
    let mine = wanted.iter().filter(|wanted| wanted.slot == root.running);
    let missing = mine.filter(|wanted| !sealed(wanted)).count();
    (missing > 0).then(|| "it has no secret yet for the way the computer starts now".into())
}

/// `encrypt status system`.
pub(super) fn status(as_json: bool) -> Result<i32, Fail> {
    let report = report(&place::root()?);
    let text = if as_json { format!("{}\n", json::line(&report)?) } else { text(&report) };
    io::stdout().write_all(text.as_bytes())?;
    Ok(0)
}

fn text(report: &Report) -> String {
    let state = match report.state {
        "prepared" => "encrypted from the next start on",
        "encrypting" => "being encrypted while it is used",
        "encrypted" => "encrypted",
        _ => "not encrypted",
    };
    let mut out = format!("The system's disk ({}): {state}\n", report.disks.join(" and "));
    // Writing to a String does not fail.
    if let Some(why) = &report.refusal {
        let _ = writeln!(out, "  It stays so: {why}");
    }
    if let Some(progress) = &report.progress {
        let done = progress.all.saturating_sub(progress.left);
        let percent = (done * 100).checked_div(progress.all).unwrap_or(100);
        let _ =
            write!(out, "  Done:         {percent}%, {} left", util::human(progress.left, false));
        if let Some(seconds) = progress.seconds_left {
            let _ = write!(out, ", about {}", util::elapsed(seconds));
        }
        out.push('\n');
        if let Some(why) = &progress.stopped {
            let _ = writeln!(out, "  It stopped until the next start: {why}");
        }
    }
    if !matches!(report.state, "encrypting" | "encrypted") {
        return out;
    }
    let _ = writeln!(out, "  Passphrases:  {}", report.passphrases);
    let recovery = if report.recovery_key { "yes" } else { "none: encrypt recovery-key makes one" };
    let _ = writeln!(out, "  Recovery key: {recovery}");
    let tpm = match (report.tpm, report.pin) {
        (false, _) => "does not open it",
        (true, false) => "opens it at each start",
        (true, true) => "opens it at each start, with a PIN",
    };
    let _ = writeln!(out, "  TPM:          {tpm}");
    if let Some(why) = &report.tpm_problem {
        let _ = writeln!(out, "  The next start asks for the passphrase: {why}");
    }
    for server in &report.key_servers {
        let last = server.answered_seconds_ago.map_or_else(
            || "not asked yet".to_owned(),
            |ago| format!("last answered {} ago", util::elapsed(ago)),
        );
        let _ = writeln!(out, "  Key server:   {}, {last}", server.url);
        if server.silent {
            let _ = writeln!(
                out,
                "  It has not answered for a week: look at `key-server status` on that computer"
            );
        }
    }
    for key in &report.security_keys {
        let _ = writeln!(out, "  Security key: {}", security_keys::line(key));
    }
    out
}

/// Whether `device` is one of the disks the running system is on, which the
/// commands for one disk leave alone.
pub(super) fn is_the_systems(device: &str) -> bool {
    let name = Path::new(device).file_name().and_then(|name| name.to_str());
    place::root().is_ok_and(|root| {
        disks::is_encrypted(&root)
            && root.partitions.iter().any(|on| Some(disks::partition(on)) == name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Report {
        Report {
            disks: vec!["sda3".into(), "sdb3".into()],
            state: "encrypting",
            progress: Some(Progress {
                left: 300 << 30,
                all: 400 << 30,
                seconds_left: Some(7260),
                stopped: None,
            }),
            passphrases: 1,
            recovery_key: true,
            tpm: true,
            pin: true,
            key_servers: vec![Server {
                url: "http://10.0.0.2:7500".into(),
                answered_seconds_ago: Some(8 * 24 * 60 * 60),
                silent: true,
            }],
            security_keys: vec![
                Listed { number: 1, added: Some(1_798_804_800), check: Some("pin") },
                Listed { number: 2, added: None, check: None },
            ],
            ..Report::default()
        }
    }

    #[test]
    fn the_status_says_how_far_it_is_and_what_opens_the_disk() {
        let said = text(&sample());
        assert!(said.starts_with("The system's disk (sda3 and sdb3): being encrypted"), "{said}");
        assert!(said.contains("  Done:         25%, 300G left, about "), "{said}");
        assert!(said.contains("  TPM:          opens it at each start, with a PIN\n"), "{said}");
        assert!(said.contains("  Key server:   http://10.0.0.2:7500, last answered "), "{said}");
        assert!(said.contains("not answered for a week"), "{said}");
        assert!(said.contains("  Security key: number 1, added 2027-01-0"), "{said}");
        assert!(said.contains(", opens it with its PIN\n"), "{said}");
        assert!(said.contains("  Security key: number 2, added by Linux, not used"), "{said}");
        json::assert_golden(
            &json::line(&sample()).unwrap(),
            include_str!("../../tests/json/encrypt-status-system.json"),
        );
    }

    #[test]
    fn a_plain_disk_is_said_with_the_reason_it_stays_so() {
        let plain = Report {
            disks: vec!["sda3".into()],
            state: "plain",
            refusal: Some("no UEFI".into()),
            ..Report::default()
        };
        let said = text(&plain);
        assert_eq!(said, "The system's disk (sda3): not encrypted\n  It stays so: no UEFI\n");
    }
}
