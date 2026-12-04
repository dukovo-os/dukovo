// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! secureboot(8): Secure Boot's keys on this machine (ADR 0967).
//!
//! `status` says what the firmware's variables and the kernel's lockdown
//! file say ([`status`]); `add-microsoft-2023` ([`microsoft`]) and
//! `update-dbx` ([`dbx`]) append signed updates Microsoft or Dukovo
//! publishes, which the release carries ([`carried`]) and the firmware
//! checks. Every variable is read and written through [`vars`], which
//! reads each write back. The programs the firmware starts here are read
//! from the EFI system partitions by [`programs`], so that a revocation
//! list is applied only when it names none of them.
//!
//! Only root changes anything; anyone may run `status`. When a command
//! refuses, its message says why and that nothing was changed; `secureboot
//! status` then shows what the firmware holds.

use std::path::{Path, PathBuf};

use crate::args::{Arg, Args};
use crate::prompt;
use crate::sysupdate::esp_slot::Disk;
use crate::util::{self, Fail};

mod carried;
mod dbx;
pub(crate) mod enroll;
#[cfg(test)]
mod fixtures;
pub(crate) mod keygen;
mod microsoft;
pub(crate) mod own;
mod payload;
mod programs;
mod status;
pub(crate) mod vars;
// `enroll` prints its help, which the enrollment core adds.
#[allow(dead_code)]
pub mod words;

use carried::Carried;
use payload::Payload;
use vars::{Firmware, Key};

const USAGE: &str = "usage: secureboot status [--json]\n       \
                     secureboot add-microsoft-2023 [--yes]\n       \
                     secureboot update-dbx [--yes] [FILE]\n       \
                     secureboot enroll | keys | sign";

/// The files `secureboot` reads, which tests put in a folder of their own.
pub struct Places {
    /// What the release carries: `microsoft/` and `updates/` are in it.
    pub carried: PathBuf,
    /// Dukovo's certificate authority, which `enroll dukovo` writes to db.
    pub dukovo_ca: PathBuf,
    /// The owner's db certificate, which `keys create` writes.
    pub own_db: PathBuf,
    /// The kernel's lockdown file.
    pub lockdown: PathBuf,
    /// The running release's boot manager.
    pub manager: PathBuf,
}

impl Places {
    /// Where the running system keeps them.
    #[must_use]
    pub fn system() -> Places {
        let carried = PathBuf::from("/system/boot/secure-boot");
        Places {
            dukovo_ca: carried.join("dukovo-ca.der"),
            carried,
            own_db: PathBuf::from("/system/state/secureboot/db.pem"),
            lockdown: PathBuf::from("/kernel/security/lockdown"),
            manager: PathBuf::from("/system/boot/dukovo/boot.efi"),
        }
    }
}

/// secureboot(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let Some(action) = args.subcommand() else {
        return Err(util::usage(format!("say status, add-microsoft-2023 or update-dbx\n{USAGE}")));
    };
    match action.to_str().unwrap_or_default() {
        "status" => status(args),
        "add-microsoft-2023" => add_microsoft(args),
        "update-dbx" => update_dbx(args),
        "--help" | "-h" => {
            println!("{USAGE}");
            Ok(0)
        }
        other => Err(util::usage(format!(
            "no action {other}: say status, add-microsoft-2023 or update-dbx"
        ))),
    }
}

/// Fails unless this is root, who alone may write the firmware's keys.
fn require_root(doing: &str) -> Result<(), Fail> {
    if util::own_user() == 0 {
        return Ok(());
    }
    Err(util::fail(format!(
        "only root may {doing}: run it with elevate, as `elevate secureboot ...`"
    )))
}

/// The options of the two commands that write: `--yes` and no other.
fn confirmed(args: &mut Args) -> Result<(bool, Vec<std::ffi::OsString>), Fail> {
    let mut yes = false;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "yes" => yes = true,
            Arg::Operand(operand) => operands.push(operand),
            other => return Err(args.unknown(&other)),
        }
    }
    Ok((yes, operands))
}

/// Asks before a write, unless `--yes` came with the command. A refusal
/// or an input that ends is no.
fn agreed(yes: bool, question: &str) -> bool {
    yes || prompt::confirm(question)
}

/// `secureboot status`.
fn status(args: &mut Args) -> Result<i32, Fail> {
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let dukovo = util::kernel_word("loader=").as_deref() == Some("dukovo");
    let report = status::gather(&Firmware, &Places::system(), dukovo);
    if json {
        let line = serde_json::to_string(&report).map_err(|err| util::fail(err.to_string()))?;
        println!("{line}");
    } else {
        print!("{}", report.text());
    }
    Ok(0)
}

/// The carried files of `places`, or why there are none to apply.
fn carried_of(places: &Places) -> Result<Carried, Fail> {
    match Carried::read(&places.carried) {
        Ok(Some(carried)) => Ok(carried),
        Ok(None) => Err(util::fail(format!(
            "this system carries no Microsoft updates: {}/microsoft/manifest.json is not there",
            places.carried.display()
        ))),
        Err(why) => Err(util::fail(why)),
    }
}

/// `secureboot add-microsoft-2023`.
fn add_microsoft(args: &mut Args) -> Result<i32, Fail> {
    let (yes, operands) = confirmed(args)?;
    if let Some(extra) = operands.first() {
        return Err(args.unknown(&Arg::Operand(extra.clone())));
    }
    require_root("add certificates to db")?;
    let carried = carried_of(&Places::system())?;
    let mut store = Firmware;
    let plan = microsoft::plan(&store, &carried).map_err(util::fail)?;
    if plan.steps.is_empty() {
        println!("db holds Microsoft's 2023 certificates already; nothing to add.");
        return Ok(0);
    }
    println!("{}", plan.describe());
    if !agreed(yes, "Add them to db?") {
        println!("Nothing was changed.");
        return Ok(1);
    }
    microsoft::apply(&mut store, &plan, &mut |line| println!("{line}")).map_err(util::fail)?;
    Ok(0)
}

/// The revocation list to apply: the file the command names, or the
/// newest Microsoft carries.
fn list_to_apply(operands: &[std::ffi::OsString], places: &Places) -> Result<Payload, Fail> {
    if let Some(file) = operands.first() {
        let path = Path::new(file);
        let name = path
            .file_name()
            .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
        let bytes = std::fs::read(path).map_err(|err| util::failed(&path.display(), err))?;
        return Payload::parse(&name, bytes, None).map_err(util::fail);
    }
    let carried = carried_of(places)?;
    let lists = carried.updates_of(Key::Dbx).map_err(util::fail)?;
    lists
        .into_iter()
        .max_by(|a, b| a.date.cmp(&b.date))
        .ok_or_else(|| util::fail(String::from("this system carries no revocation list")))
}

/// Every program the firmware starts from this machine's EFI system
/// partitions.
fn boot_programs() -> Result<Vec<programs::Program>, Fail> {
    let mut found = Vec::new();
    for name in programs::all_partitions().map_err(util::fail)? {
        found.extend(programs::on_partition(&Disk::of(&name)).map_err(util::fail)?);
    }
    Ok(found)
}

/// `secureboot update-dbx`.
fn update_dbx(args: &mut Args) -> Result<i32, Fail> {
    let (yes, operands) = confirmed(args)?;
    if operands.len() > 1 {
        return Err(args.unknown(&Arg::Operand(operands[1].clone())));
    }
    require_root("update dbx")?;
    let payload = list_to_apply(&operands, &Places::system())?;
    let found = boot_programs().map_err(|why| {
        util::fail(format!(
            "the boot programs cannot be checked, so nothing was changed: {}",
            why.message
        ))
    })?;
    let mut store = Firmware;
    let plan = dbx::plan(&store, &payload, &found).map_err(util::fail)?;
    if plan.nothing_to_add() {
        println!("dbx holds everything in {} already; nothing to add.", payload.name);
        return Ok(0);
    }
    println!("{}", plan.describe());
    if !agreed(yes, "Add them to dbx?") {
        println!("Nothing was changed.");
        return Ok(1);
    }
    dbx::apply(&mut store, &plan).map_err(util::fail)?;
    println!("dbx now holds everything in {}.", payload.name);
    Ok(0)
}
