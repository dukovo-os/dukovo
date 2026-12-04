// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secureboot enroll dukovo`, `enroll file` and `enroll own`: what each
//! asks, says and checks before [`enroll`] writes the firmware's keys
//! (ADR 0967; design 1.2 step 1b, 5.2 and 5.3).
//!
//! The commands share one course. They first look that the firmware is in
//! setup mode, so that nothing is asked of a machine that refuses; then
//! settle which of Microsoft's certificates to add (a firmware whose keys
//! were all deleted cannot start graphics cards' option ROMs or Windows
//! without them) and whether to add the revocation list (never when it
//! names a program on this machine); then say each write, in order, and
//! ask. Every refusal and every "no" says that nothing was changed. The
//! asking and the saying go through [`Talk`], so that tests give the
//! answers and read what was said; the terminal, the firmware and the
//! disks are the thin wrappers in `secureboot.rs`.
//!
//! When an enrollment stops after some writes, `secureboot status` shows
//! what the firmware holds, and enrolling again completes it.

use std::path::Path;

use authenticode::Signer;
use authenticode::auth2::Time;
use authenticode::cert::Certificate;
use authenticode::esl::CERT_X509;
use authenticode::key::KeyFile;

use super::carried::{Carried, Kind};
use super::enroll::{self, Cert, Refusal, Signers, Step, Wanted};
use super::keys::{self, Role};
use super::own::{self, Enrolled};
use super::passphrase::Passphrase;
use super::payload::certificate_name;
use super::programs::{self, Program};
use super::vars::{self, Key, Store};
use super::{dbx, keygen, newest_list, sign, words};
use crate::cert::inspect;
use crate::sysupdate::esp_slot::Partition;
use crate::util::{self, Fail};

/// Where the terminal's questions and answers go, and the tests'.
pub(crate) trait Talk {
    /// Says a paragraph or a line.
    fn say(&mut self, text: &str);
    /// Asks `question`, to which an empty answer is yes when `default_yes`.
    fn agree(&mut self, question: &str, default_yes: bool) -> bool;
}

/// Whether to add Microsoft's certificates to a firmware that lacks them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Microsoft {
    /// Ask, with yes as the answer an empty line gives.
    Ask,
    /// Add them (`--microsoft`).
    Add,
    /// Leave them out (`--no-microsoft`).
    Skip,
}

/// What the command line of `enroll dukovo` and `enroll file` chose.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Choices {
    /// Whether `--yes` took every question's default.
    pub yes: bool,
    /// What to do about Microsoft's certificates.
    pub microsoft: Microsoft,
}

/// What an enrollment reads from the system, read once by the caller.
pub(crate) struct Inputs<'a> {
    /// What the release carries, if it carries any.
    pub carried: Option<&'a Carried>,
    /// The programs of the EFI system partitions, or why they cannot be
    /// read.
    pub programs: &'a Result<Vec<Program>, String>,
    /// The time its writes are stamped.
    pub now: Time,
}

/// The programs on `partitions`.
///
/// # Errors
///
/// The reason, when a partition cannot be read.
pub(crate) fn programs_of(partitions: &[Box<dyn Partition>]) -> Result<Vec<Program>, String> {
    let mut found = Vec::new();
    for partition in partitions {
        found.extend(programs::on_partition(partition.as_ref())?);
    }
    Ok(found)
}

/// The certificate in `bytes`, a DER file or a PEM one, which `enroll
/// file` reads.
///
/// # Errors
///
/// The reason, when it is neither or PEM holds no certificate.
pub(crate) fn certificate_in(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let der = match std::str::from_utf8(bytes) {
        Ok(text) if text.contains("-----BEGIN") => inspect::pem_blocks(text)?
            .into_iter()
            .find(|block| block.label == "CERTIFICATE")
            .map(|block| block.der)
            .ok_or_else(|| String::from("it holds no -----BEGIN CERTIFICATE----- block"))?,
        _ => bytes.to_vec(),
    };
    Certificate::parse(&der).map_err(|err| format!("it is not a certificate: {err}"))?;
    Ok(der)
}

/// Dukovo's certificate authority as the release carries it at `path`.
///
/// # Errors
///
/// A failure saying the build carries none, or why the file is unreadable.
pub(crate) fn dukovo_ca(path: &Path) -> Result<Vec<u8>, Fail> {
    std::fs::read(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            util::fail(format!(
                "this build carries no Dukovo certificate to enroll ({}). Nothing was changed.",
                path.display()
            ))
        } else {
            util::failed(&path.display(), err)
        }
    })
}

/// The refusal as a failure: what it says, how to put the firmware in
/// setup mode where that is the cause, and that nothing was changed.
fn refused(why: &Refusal) -> Fail {
    let help = if *why == Refusal::NotSetupMode {
        format!("\n{}", words::setup_mode_help())
    } else {
        String::from("\n")
    };
    util::fail(format!("{why}.{help}Nothing was changed."))
}

/// Fails with the refusal unless the firmware takes an enrollment now.
fn ready(store: &dyn Store) -> Result<(), Fail> {
    // A plan of nothing reads only the firmware's mode.
    enroll::plan(store, &Wanted::default()).map(|_| ()).map_err(|why| refused(&why))
}

/// Microsoft's certificates the release carries, for db and for KEK.
fn microsoft_certificates(carried: &Carried) -> Result<(Vec<Cert>, Vec<Cert>), String> {
    let (mut db, mut kek) = (Vec::new(), Vec::new());
    for file in carried.manifest.files.iter().filter(|file| file.kind == Kind::Certificate) {
        match file.variable.as_str() {
            "db" => db.push(Cert::microsoft(carried.bytes(file)?)),
            "kek" => kek.push(Cert::microsoft(carried.bytes(file)?)),
            _ => {}
        }
    }
    Ok((db, kek))
}

/// Microsoft's certificates to add to db and to KEK.
type Added = (Vec<Cert>, Vec<Cert>);

/// Says that db lacks what starts `lacking`, and settles by `choice`
/// whether to add the release's Microsoft certificates.
fn offer_microsoft(
    talk: &mut dyn Talk,
    store: &dyn Store,
    carried: Option<&Carried>,
    choice: Microsoft,
    yes: bool,
) -> Result<Added, Fail> {
    let lacking = enroll::lacks_microsoft(store).map_err(|why| refused(&why))?;
    if lacking.is_empty() && choice != Microsoft::Add {
        return Ok((Vec::new(), Vec::new()));
    }
    if !lacking.is_empty() {
        talk.say(&format!(
            "The firmware's db holds no Microsoft certificate that starts {}. Without them, \
             graphics cards' option ROMs and Windows may not start.",
            lacking.join(", or ")
        ));
    }
    let Some(carried) = carried else {
        talk.say(
            "This system carries no Microsoft certificates, so none are added; the firmware's \
             own menu can add them.",
        );
        return Ok((Vec::new(), Vec::new()));
    };
    let wanted = match choice {
        Microsoft::Add => true,
        Microsoft::Skip => false,
        Microsoft::Ask => yes || talk.agree("Add Microsoft's certificates too?", true),
    };
    if !wanted {
        return Ok((Vec::new(), Vec::new()));
    }
    microsoft_certificates(carried)
        .map_err(|why| util::fail(format!("{why}. Nothing was changed.")))
}

/// The revocation list lists to write to dbx, when the release carries one
/// and it stops no program of this machine; otherwise says why dbx is
/// left out.
fn revocation(
    talk: &mut dyn Talk,
    carried: Option<&Carried>,
    programs: &Result<Vec<Program>, String>,
) -> Option<Vec<u8>> {
    let later = "`secureboot update-dbx` applies it later";
    let list = match newest_list(carried?) {
        Ok(Some(list)) => list,
        Ok(None) => return None,
        Err(why) => {
            talk.say(&format!(
                "dbx is left out: the revocation list cannot be read ({why}); {later}."
            ));
            return None;
        }
    };
    let found = match programs {
        Ok(found) => found,
        Err(why) => {
            talk.say(&format!(
                "dbx is left out: the boot programs cannot be checked against {} ({why}); {later}.",
                list.name
            ));
            return None;
        }
    };
    if let Some(why) = dbx::unchecked(&list) {
        talk.say(&format!("dbx is left out: {why} {later}."));
        return None;
    }
    match dbx::stopped(&list, found) {
        Ok(stops) if stops.is_empty() => Some(list.lists().to_vec()),
        Ok(stops) => {
            talk.say(&format!(
                "dbx is left out: {} would stop the firmware from starting:\n{}\n`secureboot \
                 update-dbx` applies it once those files are replaced.",
                list.name,
                stops.join("\n")
            ));
            None
        }
        Err(why) => {
            talk.say(&format!("dbx is left out: {why}; {later}."));
            None
        }
    }
}

/// The keys an enrollment's writes are signed by.
enum Signing<'a> {
    /// PK is a key made now and dropped, and the other writes are
    /// unsigned.
    Machine,
    /// The owner's keys sign.
    Owner { pk: &'a KeyFile, kek: &'a KeyFile },
}

/// What `step` writes, in words.
fn describe(step: &Step) -> String {
    // `plan` made the lists, so they read.
    let names: Vec<String> = vars::entries(&step.lists)
        .into_iter()
        .flatten()
        .filter(|entry| entry.kind == CERT_X509)
        .map(|entry| certificate_name(&entry.data))
        .collect();
    let what = if step.key == Key::Dbx {
        format!("{} entries of the revocation list", step.entries)
    } else {
        names.join(", ")
    };
    let how = if step.append { "add" } else { "write, in place of what it holds," };
    format!("  {}: {how} {what}", step.key.name())
}

/// Plans, says and asks, then writes. Whether it wrote: `false` for an
/// answer of no.
fn write_keys(
    talk: &mut dyn Talk,
    store: &mut dyn Store,
    wanted: &Wanted,
    signing: &Signing<'_>,
    yes: bool,
    now: Time,
) -> Result<bool, Fail> {
    let steps = enroll::plan(store, wanted).map_err(|why| refused(&why))?;
    let pk = match signing {
        Signing::Machine => {
            String::from("a new key made on this machine, which nobody keeps; it ends setup mode")
        }
        Signing::Owner { pk, .. } => {
            format!("your own key, {}; it ends setup mode", certificate_name(pk.certificate()))
        }
    };
    let mut lines: Vec<String> = steps.iter().map(describe).collect();
    lines.push(format!("  PK: {pk}"));
    talk.say(&format!("This writes, in this order:\n{}", lines.join("\n")));
    if !yes && !talk.agree("Write them?", false) {
        talk.say("Nothing was changed.");
        return Ok(false);
    }
    let result = match signing {
        Signing::Machine => {
            let machine = keygen::machine_key(now).map_err(util::fail)?;
            enroll::apply(store, &steps, &machine, None, now)
        }
        Signing::Owner { pk, kek } => {
            enroll::apply(store, &steps, *pk, Some(&Signers { kek: *kek, pk: *pk }), now)
        }
    };
    result.map_err(|stopped| util::fail(stopped.to_string()))?;
    Ok(true)
}

/// `secureboot enroll dukovo` for the certificate authority `ca` (DER),
/// which is Dukovo's, or another's that `enroll file` was given.
///
/// # Errors
///
/// The refusal or the failure, which says what was and was not changed.
pub(crate) fn enroll_authority(
    talk: &mut dyn Talk,
    store: &mut dyn Store,
    ca: &[u8],
    choices: Choices,
    inputs: &Inputs<'_>,
) -> Result<i32, Fail> {
    ready(store)?;
    let (db, kek) = offer_microsoft(talk, store, inputs.carried, choices.microsoft, choices.yes)?;
    let wanted = Wanted {
        db: [vec![Cert::dukovo(ca.to_vec())], db].concat(),
        kek: [vec![Cert::dukovo(ca.to_vec())], kek].concat(),
        dbx: revocation(talk, inputs.carried, inputs.programs),
        replace: false,
    };
    if !write_keys(talk, store, &wanted, &Signing::Machine, choices.yes, inputs.now)? {
        return Ok(1);
    }
    talk.say("Restart, and turn Secure Boot on in the firmware's menu if it is off.");
    Ok(0)
}

/// What the command line of `enroll own` chose.
pub(crate) struct OwnChoices {
    /// Whether `--yes` took the question's default.
    pub yes: bool,
    /// `--keep-microsoft`.
    pub keep_microsoft: bool,
    /// Dukovo's certificate authority (DER) when it stays in db
    /// (`--keep-dukovo`).
    pub dukovo: Option<Vec<u8>>,
}

/// The owner's keys: where they are, and what opens them.
pub(crate) struct Owner<'a> {
    /// The folder `keys create` made.
    pub state: &'a Path,
    /// The passphrase of the private keys.
    pub passphrase: &'a Passphrase,
}

/// Fails, naming the first program of `partitions` that the owner's db
/// certificate `db` does not vouch for, which the firmware would refuse
/// once db holds nothing else.
fn require_signed(partitions: &[Box<dyn Partition>], db: &[u8]) -> Result<(), Fail> {
    let lacking = sign::unsigned(partitions, db)
        .map_err(|why| util::fail(format!("{why}. Nothing was changed.")))?;
    let Some(first) = lacking.first() else { return Ok(()) };
    let more = match lacking.len() - 1 {
        0 => String::new(),
        others => format!(" (and {others} more)"),
    };
    Err(util::fail(format!(
        "run `secureboot sign` first: {first} is not signed by your db key{more}. Nothing was \
         changed."
    )))
}

/// What the owner's enrollment writes: their own certificates, with
/// Dukovo's and Microsoft's as asked, in place of what the firmware holds
/// unless Microsoft's stay.
fn owner_wanted(
    talk: &mut dyn Talk,
    owner: &Owner<'_>,
    choices: &OwnChoices,
    inputs: &Inputs<'_>,
) -> Result<Wanted, Fail> {
    let nothing_changed = |why: String| util::fail(format!("{why}. Nothing was changed."));
    let own =
        |role| keys::certificate(owner.state, role).map(Cert::dukovo).map_err(nothing_changed);
    let (mut db, mut kek) = (vec![own(Role::Db)?], vec![own(Role::Kek)?]);
    db.extend(choices.dukovo.clone().map(Cert::dukovo));
    if choices.keep_microsoft {
        match inputs.carried {
            Some(carried) => {
                let (ms_db, ms_kek) = microsoft_certificates(carried).map_err(nothing_changed)?;
                db.extend(ms_db);
                kek.extend(ms_kek);
            }
            None => talk.say(
                "This system carries no Microsoft certificates to add; those the firmware holds \
                 stay.",
            ),
        }
    }
    Ok(Wanted {
        db,
        kek,
        dbx: revocation(talk, inputs.carried, inputs.programs),
        replace: !choices.keep_microsoft,
    })
}

/// `secureboot enroll own`: the owner's keys are the firmware's PK, KEK
/// and db, once every program of `partitions` is signed by the owner's db
/// key.
///
/// # Errors
///
/// The refusal or the failure, which says what was and was not changed.
pub(crate) fn enroll_own(
    talk: &mut dyn Talk,
    store: &mut dyn Store,
    owner: &Owner<'_>,
    partitions: &[Box<dyn Partition>],
    choices: &OwnChoices,
    inputs: &Inputs<'_>,
) -> Result<i32, Fail> {
    ready(store)?;
    let unlock = |role| {
        keys::unlock(owner.state, role, owner.passphrase)
            .map_err(|why| util::fail(format!("{why}. Nothing was changed.")))
    };
    let (pk, kek) = (unlock(Role::Pk)?, unlock(Role::Kek)?);
    let db = keys::certificate(owner.state, Role::Db)
        .map_err(|why| util::fail(format!("{why}. Nothing was changed.")))?;
    require_signed(partitions, &db)?;
    say_what_is_given_up(talk, choices.dukovo.is_some(), choices.keep_microsoft);
    let wanted = owner_wanted(talk, owner, choices, inputs)?;
    let signing = Signing::Owner { pk: &pk, kek: &kek };
    if !write_keys(talk, store, &wanted, &signing, choices.yes, inputs.now)? {
        return Ok(1);
    }
    let enrolled = if choices.dukovo.is_some() { Enrolled::KeepDukovo } else { Enrolled::Alone };
    own::note(owner.state, enrolled).map_err(|err| {
        util::fail(format!(
            "your keys are enrolled, but their note in {} could not be written ({err}): updates \
             are offered before they are signed until it is",
            owner.state.display()
        ))
    })?;
    talk.say("Restart, and turn Secure Boot on in the firmware's menu if it is off.");
    Ok(0)
}

/// What the owner gives up by not keeping Dukovo's or Microsoft's.
fn say_what_is_given_up(talk: &mut dyn Talk, keep_dukovo: bool, keep_microsoft: bool) {
    if !keep_dukovo {
        talk.say(
            "Without --keep-dukovo, a system update starts only once `secureboot sign` has signed \
             it: updates wait for you. --keep-dukovo keeps Dukovo's certificate in db, so updates \
             need nothing more, and is recommended for automatic updates.",
        );
    }
    if !keep_microsoft {
        talk.say(
            "Without --keep-microsoft, the certificates the firmware came with are taken out, and \
             graphics cards' option ROMs and Windows will not start.",
        );
    }
}

#[cfg(test)]
mod tests;
