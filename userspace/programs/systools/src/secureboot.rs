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
//! `enroll` ([`enrolling`]) puts the firmware's keys in place, in setup
//! mode: Dukovo's certificate, another authority's, or the owner's own
//! keys, which `keys create` ([`keys`]) makes and `sign` ([`sign`]) signs
//! the boot programs with. The commands here only read the system and the
//! command line; what each asks and checks is in those modules, which the
//! tests reach with the firmware and the disks in memory.
//!
//! Only root changes anything; anyone may run `status`. When a command
//! refuses, its message says why and that nothing was changed; `secureboot
//! status` then shows what the firmware holds.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use authenticode::auth2::Time;

use crate::args::{Arg, Args};
use crate::prompt;
use crate::sysupdate::esp_slot::{Disk, Partition};
use crate::sysupdate::{keep_boot, keep_rescue, place, stage};
use crate::util::{self, Fail};

mod carried;
mod dbx;
pub(crate) mod enroll;
mod enrolling;
#[cfg(test)]
mod fixtures;
pub(crate) mod keygen;
pub(crate) mod keys;
mod microsoft;
pub(crate) mod own;
#[cfg(test)]
mod owner_fixtures;
pub(crate) mod passphrase;
mod payload;
mod programs;
pub(crate) mod sign;
mod status;
pub(crate) mod vars;
pub mod words;

use carried::Carried;
use payload::Payload;
use vars::{Firmware, Key};

const USAGE: &str = "usage: secureboot status [--json]\n       \
                     secureboot add-microsoft-2023 [--yes]\n       \
                     secureboot update-dbx [--yes] [FILE]\n       \
                     secureboot enroll dukovo [--microsoft | --no-microsoft] [--yes]\n       \
                     secureboot enroll file CERT [--microsoft | --no-microsoft] [--yes]\n       \
                     secureboot enroll own [--keep-microsoft] [--keep-dukovo] [--yes] \
                     [--passphrase-file FILE]\n       \
                     secureboot keys create [--passphrase-file FILE]\n       \
                     secureboot sign [--passphrase-file FILE]";

/// The actions, as the usage errors name them.
const ACTIONS: &str = "status, add-microsoft-2023, update-dbx, enroll, keys or sign";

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
        return Err(util::usage(format!("say {ACTIONS}\n{USAGE}")));
    };
    match action.to_str().unwrap_or_default() {
        "status" => status(args),
        "add-microsoft-2023" => reseal(add_microsoft(args)),
        "update-dbx" => reseal(update_dbx(args)),
        "enroll" => reseal(enroll(args)),
        "keys" => keys(args),
        "sign" => sign(args),
        "--help" | "-h" => {
            println!("{USAGE}");
            Ok(0)
        }
        other => Err(util::usage(format!("no action {other}: say {ACTIONS}"))),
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
    let mut report = status::gather(&Firmware, &Places::system(), dukovo);
    // Who signed the copy the firmware starts, which carries the owner's
    // signature where `sign` added it: only root reads the partitions, and
    // the release's copy stands in for anyone else.
    if dukovo
        && util::own_user() == 0
        && let Some(bytes) = started_manager()
    {
        report.manager = status::manager_of(&bytes);
    }
    if json {
        let line = serde_json::to_string(&report).map_err(|err| util::fail(err.to_string()))?;
        println!("{line}");
    } else {
        print!("{}", report.text());
    }
    Ok(0)
}

/// The boot manager on the first EFI system partition that holds one:
/// they are kept the same, by the release and by `sign`.
fn started_manager() -> Option<Vec<u8>> {
    let names = programs::all_partitions().ok()?;
    names.iter().find_map(|name| {
        let disk = Disk::of(name);
        disk.read(keep_boot::MANAGER, programs::MOST + 1).ok().flatten()
    })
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
    newest_list(&carried)
        .map_err(util::fail)?
        .ok_or_else(|| util::fail(String::from("this system carries no revocation list")))
}

/// The newest revocation list Microsoft's updates carry, if there is one.
fn newest_list(carried: &Carried) -> Result<Option<Payload>, String> {
    Ok(carried.updates_of(Key::Dbx)?.into_iter().max_by(|a, b| a.date.cmp(&b.date)))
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

/// What the command line of the commands that change keys said.
#[derive(Default)]
struct Options {
    yes: bool,
    /// `--microsoft` is `Some(true)` and `--no-microsoft` `Some(false)`.
    microsoft: Option<bool>,
    keep_microsoft: bool,
    keep_dukovo: bool,
    passphrase_file: Option<PathBuf>,
    operands: Vec<OsString>,
}

/// The options of one command, of the long ones named in `allowed`.
fn options(args: &mut Args, allowed: &[&str]) -> Result<Options, Fail> {
    let mut found = Options::default();
    while let Some(arg) = args.next()? {
        let Arg::Long(name) = &arg else {
            match arg {
                Arg::Operand(operand) => found.operands.push(operand),
                other => return Err(args.unknown(&other)),
            }
            continue;
        };
        if !allowed.contains(&name.as_str()) {
            return Err(args.unknown(&arg));
        }
        let chose = |was: Option<bool>, now| {
            if was.is_some_and(|was| was != now) {
                Err(util::usage(String::from("--microsoft and --no-microsoft say opposite things")))
            } else {
                Ok(Some(now))
            }
        };
        match name.as_str() {
            "yes" => found.yes = true,
            "microsoft" => found.microsoft = chose(found.microsoft, true)?,
            "no-microsoft" => found.microsoft = chose(found.microsoft, false)?,
            "keep-microsoft" => found.keep_microsoft = true,
            "keep-dukovo" => found.keep_dukovo = true,
            "passphrase-file" => found.passphrase_file = Some(PathBuf::from(args.value()?)),
            _ => return Err(args.unknown(&arg)),
        }
    }
    Ok(found)
}

/// Fails for an operand a command does not take.
fn no_operands(args: &Args, options: &Options) -> Result<(), Fail> {
    match options.operands.first() {
        Some(extra) => Err(args.unknown(&Arg::Operand(extra.clone()))),
        None => Ok(()),
    }
}

/// The terminal, as `enrolling` talks to it.
struct Terminal;

impl enrolling::Talk for Terminal {
    fn say(&mut self, text: &str) {
        println!("{text}");
    }

    fn agree(&mut self, question: &str, default_yes: bool) -> bool {
        if default_yes { prompt::confirm_yes(question) } else { prompt::confirm(question) }
    }
}

/// The system clock as the firmware stamps a write.
fn now() -> Result<Time, Fail> {
    let seconds = i64::try_from(util::now_ns() / 1_000_000_000).ok();
    seconds.and_then(Time::from_unix).ok_or_else(|| {
        util::fail(String::from("the system clock is outside what a firmware holds"))
    })
}

/// The passphrase of the owner's keys: in the file the command was given,
/// which only root may own and use, or asked at the terminal, twice when
/// keys are about to be made.
fn passphrase(file: Option<&Path>, twice: bool) -> Result<passphrase::Passphrase, Fail> {
    match file {
        Some(path) => passphrase::Passphrase::from_file(path, 0),
        None => passphrase::Passphrase::ask(twice),
    }
    .map_err(util::fail)
}

/// Every EFI system partition of this machine.
fn disks() -> Result<Vec<Box<dyn Partition>>, Fail> {
    let names = programs::all_partitions().map_err(util::fail)?;
    Ok(names.iter().map(|name| Box::new(Disk::of(name)) as Box<dyn Partition>).collect())
}

/// `secureboot enroll`.
fn enroll(args: &mut Args) -> Result<i32, Fail> {
    let way = args.subcommand().unwrap_or_default();
    match way.to_str().unwrap_or_default() {
        "dukovo" => {
            let options = options(args, &["yes", "microsoft", "no-microsoft"])?;
            no_operands(args, &options)?;
            enroll_authority(&options, None)
        }
        "file" => {
            let options = options(args, &["yes", "microsoft", "no-microsoft"])?;
            let [file] = options.operands.as_slice() else {
                return Err(util::usage(String::from(
                    "say which certificate: secureboot enroll file CERT",
                )));
            };
            let file = PathBuf::from(file);
            enroll_authority(&options, Some(&file))
        }
        "own" => enroll_own(args),
        _ => Err(util::usage(format!("say dukovo, file or own\n{USAGE}"))),
    }
}

/// `enroll dukovo` and `enroll file`: Dukovo's certificate authority, or
/// the certificate in `file`.
fn enroll_authority(options: &Options, file: Option<&Path>) -> Result<i32, Fail> {
    require_root("enroll Secure Boot keys")?;
    let places = Places::system();
    let authority = match file {
        None => enrolling::dukovo_ca(&places.dukovo_ca)?,
        Some(path) => std::fs::read(path)
            .map_err(|err| util::failed(&path.display(), err))
            .and_then(|bytes| {
                enrolling::certificate_in(&bytes)
                    .map_err(|why| util::fail(format!("{}: {why}", path.display())))
            })?,
    };
    let carried = Carried::read(&places.carried).map_err(util::fail)?;
    let programs =
        disks().map_err(|why| why.message).and_then(|disks| enrolling::programs_of(&disks));
    let choices = enrolling::Choices {
        yes: options.yes,
        microsoft: match options.microsoft {
            None => enrolling::Microsoft::Ask,
            Some(true) => enrolling::Microsoft::Add,
            Some(false) => enrolling::Microsoft::Skip,
        },
    };
    let inputs = enrolling::Inputs { carried: carried.as_ref(), programs: &programs, now: now()? };
    enrolling::enroll_authority(&mut Terminal, &mut Firmware, &authority, choices, &inputs)
}

/// `secureboot enroll own`.
fn enroll_own(args: &mut Args) -> Result<i32, Fail> {
    let options = options(args, &["yes", "keep-microsoft", "keep-dukovo", "passphrase-file"])?;
    no_operands(args, &options)?;
    require_root("enroll Secure Boot keys")?;
    let places = Places::system();
    let dukovo =
        options.keep_dukovo.then(|| enrolling::dukovo_ca(&places.dukovo_ca)).transpose()?;
    let passphrase = passphrase(options.passphrase_file.as_deref(), false)?;
    let partitions = disks()?;
    let carried = Carried::read(&places.carried).map_err(util::fail)?;
    let programs = enrolling::programs_of(&partitions);
    let choices =
        enrolling::OwnChoices { yes: options.yes, keep_microsoft: options.keep_microsoft, dukovo };
    let inputs = enrolling::Inputs { carried: carried.as_ref(), programs: &programs, now: now()? };
    let owner = enrolling::Owner { state: Path::new(own::STATE), passphrase: &passphrase };
    enrolling::enroll_own(&mut Terminal, &mut Firmware, &owner, &partitions, &choices, &inputs)
}

/// `secureboot keys`.
fn keys(args: &mut Args) -> Result<i32, Fail> {
    match args.subcommand().unwrap_or_default().to_str().unwrap_or_default() {
        "create" => keys_create(args),
        _ => Err(util::usage(format!("say create: secureboot keys create\n{USAGE}"))),
    }
}

/// `secureboot keys create`.
fn keys_create(args: &mut Args) -> Result<i32, Fail> {
    let options = options(args, &["passphrase-file"])?;
    no_operands(args, &options)?;
    require_root("make Secure Boot keys")?;
    let state = Path::new(own::STATE);
    keys::refuse_if_held(state).map_err(util::fail)?;
    let passphrase = passphrase(options.passphrase_file.as_deref(), true)?;
    let files =
        keys::create(state, &util::hostname(), now()?, &passphrase, None).map_err(util::fail)?;
    println!("Your Secure Boot keys are made:");
    for file in files {
        println!("  {}", file.display());
    }
    println!(
        "The private keys are encrypted with your passphrase, which `secureboot sign` and \
         `secureboot enroll own` ask for."
    );
    Ok(0)
}

/// `secureboot sign`: adds the owner's signature to every boot program of
/// every EFI system partition, and finishes what waited for it
/// ([`crate::sysupdate::held`]), in the one order that works: a held
/// Rescue is written first, so that the signing covers it; the
/// partitions are signed in place, the held update's slot among them,
/// under the stage's lock, so that no stage or Rescue write changes them
/// meanwhile; a held boot manager is signed, then written; and last the
/// held update is offered, once everything it starts through is signed.
/// A failure stops there and keeps the notes of what did not finish, so
/// that running `sign` again completes it; except Rescue's, which may need
/// the update server and is said ([`rescue_said`]): the Rescue there, which
/// the owner signed, still starts, and nothing else waits for it.
fn sign(args: &mut Args) -> Result<i32, Fail> {
    let options = options(args, &["passphrase-file"])?;
    no_operands(args, &options)?;
    require_root("sign boot programs")?;
    let passphrase = passphrase(options.passphrase_file.as_deref(), false)?;
    let key = keys::unlock(Path::new(own::STATE), keys::Role::Db, &passphrase)
        .map_err(|why| util::fail(why.to_string()))?;
    let root = place::root()?;
    if let Some(said) = rescue_said(keep_rescue::write_held(&root)) {
        println!("{said}");
    }
    {
        let _lock = place::lock()?;
        let mut partitions = disks()?;
        sign::run(&mut partitions, &key, &mut |line| println!("{line}")).map_err(util::fail)?;
    }
    if keep_boot::put_signed(&root, &|image| sign::signed(image, &key)).map_err(util::fail)? {
        println!("The boot manager of this release, which waited for your signature, is written.");
    }
    if let Some(offered) = stage::offer_held(&root)? {
        println!(
            "{offered}, which waited for your signature, is offered: the next start tries it."
        );
    }
    Ok(0)
}

/// Has the TPM open an encrypted system's disk with the keys as they are
/// now, after an action that may have changed some of them, also one that
/// failed on its way.
fn reseal(done: Result<i32, Fail>) -> Result<i32, Fail> {
    if let Ok(root) = place::root()
        && let Some(why) = crate::encrypt::follow(&root)
    {
        eprintln!("secureboot: {why}");
    }
    done
}

/// What `sign` says of the Rescue that waited, from its write: written, or
/// not, and why. A Rescue that cannot be written (its signed metadata is
/// on the update server, which may not answer) leaves the note, so that
/// the next `sign` writes it, as the next start does for a machine that
/// does not wait for the owner.
fn rescue_said(written: Result<bool, Fail>) -> Option<String> {
    match written {
        Ok(false) => None,
        Ok(true) => Some(String::from(
            "Rescue of this release, which waited for your signature, is written.",
        )),
        Err(why) => Some(format!(
            "Rescue of this release, which waits for your signature, is not written ({}): the \
             Rescue there stays, and the next `secureboot sign` writes it.",
            why.message
        )),
    }
}

#[cfg(test)]
mod tests;
