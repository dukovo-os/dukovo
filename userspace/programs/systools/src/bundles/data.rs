// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle data`: one command of the person's that finds an app's data at
//! `~/app-data/NAME`, once they allowed that command on a card (ADR 1099).
//!
//! What keeps another program of the person's from taking the folder on its
//! way is that it goes no way they have a part in. Whoever makes a process
//! keeps every right to it, also after it ran another program: they read
//! its memory and take what it holds. So the process that types `bundle
//! data`, and the `actions` it starts, belong to whoever ran them, and
//! neither is ever given the folder, or believed about what runs. The
//! command has a runner that authd(8) starts, as an app has
//! (`bundles::started`), and:
//!
//! - the runner itself says to bundled(8) what it is about to run, on the
//!   connection that authd opened for this run, and runs those words and no
//!   others ([`run`]);
//! - who asked hears a number, which `actions data` takes to actionsd(8)
//!   ([`Asking`]). The card shows what the runner said, and the yes goes
//!   from there to bundled, by none of the person's programs;
//! - bundled gives the folder to the runner, on that same connection. For a
//!   command that was allowed to read, the descriptor is without the right
//!   to write, which nobody who holds it can add;
//! - and the runner attaches it in a view that this one command starts in
//!   ([`start`]). The command and what it starts are below the runner, so no
//!   other program of the person's has a right to them.
//!
//! What the command does with what it reads is what the person allowed: it
//! may copy it anywhere they may write. The words are what the card shows,
//! not what is in the files they name: a script that they name may be
//! changed until it runs by whoever may write it.

use std::ffi::{OsStr, OsString};
use std::io::BufReader;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use radix_abi::capability::{self, ObjectKind, Rights};
use radix_abi::directory::{self, AttachOverFlags, OpenFlags};
use radix_abi::{Status, process, startup};

use super::USAGE;
use super::app_data;
use super::data_ask::{self, DataAsk, Reach, is_snapshot_name};
use super::protocol::Find;
use super::run::{self, Target};
use super::started::{self, Order, Run, Said};
use crate::args::{Arg, Args};
use crate::bundled::APP_DATA;
use crate::elevate;
use crate::signin::{self, Spares};
use crate::sys::{self, SYS};
use crate::util::{self, Fail, fail, fail_with, usage};

/// The program that takes a run's number to the service that asks the
/// person.
const ACTIONS: &str = "/system/commands/actions";

/// The most bytes kept of what [`ACTIONS`] says: a sentence or two.
const SAID_MAX: usize = 4096;

/// `bundle data APP [--change] [--snapshot NAME] -- COMMAND [ARGUMENT...]`.
pub(super) fn main(args: &mut Args) -> Result<i32, Fail> {
    let Some(Asked { app, reach, command }) = asked(args)? else {
        println!("{USAGE}");
        return Ok(0);
    };
    super::protocol::check_bundle_word(&app).map_err(usage)?;
    let uid = sysapi::process::uid();
    if !run::started_by_authd(uid) {
        return Err(fail(format!(
            "only a person's apps have data that is asked for: an administrator's command finds \
             it in {}/NUMBER, by the number of the account",
            accounts::APP_DATA
        )));
    }
    match run::locate(&Find::Id(app.clone()))? {
        Target::Bundle(found, _) => {
            started::lend(&found, reach, command, &run::caller_environment())
        }
        Target::AddOn(_) => Err(fail(format!("{app} is an add-on's command, which has no data"))),
    }
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    app: String,
    reach: Reach,
    command: Vec<OsString>,
}

/// Reads the command line; `None` when it asks for help.
fn asked(args: &mut Args) -> Result<Option<Asked>, Fail> {
    let (mut change, mut snapshot, mut operands) = (false, None, Vec::new());
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "change" => change = true,
            Arg::Long(l) if l == "snapshot" && snapshot.is_none() => snapshot = Some(args.text()?),
            Arg::Long(l) if l == "help" => return Ok(None),
            Arg::Operand(operand) => operands.push(operand),
            _ => return Err(usage(USAGE.into())),
        }
    }
    let reach = match snapshot {
        Some(_) if change => {
            return Err(usage("a snapshot is only read: leave out --change".into()));
        }
        Some(name) if !is_snapshot_name(&name) => {
            return Err(usage(format!("{name:?} is no snapshot's name")));
        }
        Some(name) => Reach::Snapshot(name),
        None if change => Reach::Change,
        None => Reach::Read,
    };
    if operands.len() < 2 {
        return Err(usage(USAGE.into()));
    }
    let command = operands.split_off(1);
    let app = operands.remove(0).to_string_lossy().into_owned();
    Ok(Some(Asked { app, reach, command }))
}

/// The person is asked what a run waits for: `actions data NUMBER`, which
/// ends when they answered. It ends too when this is dropped or its
/// process ends, and the card goes with it.
#[derive(Debug)]
pub(super) struct Asking {
    child: Child,
    /// What it said why not.
    said: Vec<u8>,
}

impl Asking {
    /// Has the person asked what the run waits for that bundled knows by
    /// `number`.
    ///
    /// # Errors
    ///
    /// When `actions` does not start.
    pub(super) fn begin(number: u64) -> Result<Asking, Fail> {
        Asking::by(Command::new(ACTIONS).arg("data").arg(number.to_string()))
    }

    pub(super) fn by(command: &mut Command) -> Result<Asking, Fail> {
        // Its standard input is held here and says nothing: its end tells
        // the program that nobody waits for the answer.
        let child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let child = child.spawn().map_err(|e| util::failed(&ACTIONS, e))?;
        Ok(Asking { child, said: Vec::new() })
    }

    /// What has something to read when it is answered.
    pub(super) fn says(&self) -> BorrowedFd<'_> {
        self.child.stderr.as_ref().map_or_else(|| elevate::standard()[2], AsFd::as_fd)
    }

    /// Reads what it said once [`Asking::says`] has something: whether that
    /// was the end of it.
    pub(super) fn is_over(&mut self) -> bool {
        let mut bytes = [0; 512];
        let read = elevate::read_some(self.says(), &mut bytes);
        let room = SAID_MAX.saturating_sub(self.said.len());
        self.said.extend(&bytes[..read.min(room)]);
        read == 0
    }

    /// Whether the person allowed it, once it [is over](Asking::is_over).
    ///
    /// # Errors
    ///
    /// Why not, as `actions` says it: their no, or that no card can show.
    pub(super) fn allowed(mut self) -> Result<(), Fail> {
        let status = self.child.wait().map_err(|e| util::failed(&ACTIONS, e))?;
        if status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&self.said);
        let said = said.trim().trim_start_matches("actions: ");
        if let Some(signal) = status.signal() {
            return Err(fail_with(128 + signal, "you were not asked: that was stopped".into()));
        }
        Err(fail(if said.is_empty() { "you were not asked".into() } else { said.into() }))
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        // One that ended already is not there to end or to wait for.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Runs the command `order` holds, for `run`, once the person allowed it:
/// its exit status.
pub(super) fn run(order: Order, run: &Run) -> Result<i32, Fail> {
    let Order { reach, folder, env, args, .. } = order;
    let reach =
        reach.ok_or_else(|| fail("what the command does with the data did not come".into()))?;
    let (name, rest) = args.split_first().ok_or_else(|| fail("no command came".into()))?;
    // The card says which folder it runs in, so it runs in no other.
    std::env::set_current_dir(&folder).map_err(|e| util::failed(&folder.display(), e))?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = find(name, &folder, &path)
        .ok_or_else(|| fail_with(127, format!("{}: command not found", name.to_string_lossy())))?;
    let ask = DataAsk::new(reach.clone(), folder.as_os_str(), shown(name, &program), rest)
        .map_err(fail)?;
    let proof = run.proof().try_clone().map_err(|e| util::failed(&"bundled's connection", e))?;
    let mut input = BufReader::new(proof);
    let asks = |number| run.say(&Said::Asks(number));
    data_ask::allowed(run.proof(), &mut input, &ask, asks).map_err(fail)?;
    let (app, data) = app_data::lent(&mut input).map_err(fail)?;
    let home = std::env::var("HOME").map_err(|_| fail("the runner has no home".into()))?;
    let at = format!("{}/{APP_DATA}/{app}", home.trim_end_matches('/'));
    let number = {
        let change = reach == Reach::Change;
        let lent = Lent { data: &data, at: &at, change };
        let started = Started { program: &program, folder: &folder, args: &args, env: &env };
        start(&lent, &started, run).map_err(|why| fail_with(126, why))?
    };
    // The command alone holds the folder from here on.
    drop(data);
    let status = i32::try_from(number).map_err(|_| fail("the command's number".into()))?;
    let status = sysapi::process::wait(status);
    run.waited();
    let status = status.map_err(|e| util::failed(&"waiting for the command", e))?;
    Ok(status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1))
}

/// The program that `name` runs in the folder `folder`: the file it is the
/// path of, or the first that may run of that name in the folders of
/// `path`.
fn find(name: &OsStr, folder: &Path, path: &OsStr) -> Option<PathBuf> {
    let runs = |path: &PathBuf| {
        path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    };
    if name.is_empty() {
        return None;
    }
    if name.as_bytes().contains(&b'/') {
        return Some(folder.join(name)).filter(runs);
    }
    std::env::split_paths(path).map(|dir| dir.join(name)).find(runs)
}

/// How the card names the `program` that `name` runs: as it was typed when
/// that is its path, or one of the system's commands, and else by its path,
/// so that a program of another folder does not pass for a command.
fn shown<'a>(name: &'a OsStr, program: &'a Path) -> &'a OsStr {
    let systems = program.parent() == Some(Path::new("/system/commands"));
    if systems || name.as_bytes().contains(&b'/') { name } else { program.as_os_str() }
}

/// The folder lent to a command.
struct Lent<'a> {
    data: &'a OwnedFd,
    /// Where the command finds it.
    at: &'a str,
    change: bool,
}

/// What a command starts with.
struct Started<'a> {
    program: &'a Path,
    folder: &'a Path,
    /// Its arguments, its name first.
    args: &'a [OsString],
    /// What of the asker's environment it has besides the runner's own.
    env: &'a [(String, String)],
}

/// To read and change, and to copy and pass on, as `fork` and `exec` need;
/// never the bypass right, and never control.
const GIVEN: Rights = Rights(
    Rights::READ.bits() | Rights::WRITE.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits(),
);
/// To read, and to copy and pass on.
const READ_ONLY: Rights =
    Rights(Rights::READ.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits());

fn failed(what: &str) -> impl Fn(Status) -> String {
    move |status| format!("{what}: {}", sys::status_name(status.0))
}

/// Starts the command `started` in a view of its own, which is the runner's
/// with `lent` at its place: its process number, of a child of the
/// runner's. It has the runner's descriptors 0 to 2, its network and what
/// else a session's program holds, and none of its others.
fn start(lent: &Lent<'_>, started: &Started<'_>, run: &Run) -> Result<u64, String> {
    // Read before the spare slots are taken: an empty spare is a free
    // descriptor to the C library, which reading a folder would take.
    let places = places()?;
    let env = environment(started.env);
    let spares = Spares::new(5).map_err(|e| format!("no slots: {e}"))?;
    let [base, view, given, scratch, child] = [0, 1, 2, 3, 4].map(|slot| spares.slot(slot));
    let rights = capability::info(&SYS, startup::SLOT_ROOT).map_err(failed("the root"))?.rights;
    let narrowed = Rights(rights.bits() & GIVEN.bits());
    capability::derive(&SYS, startup::SLOT_ROOT, base, narrowed, 0)
        .map_err(failed("narrowing the root"))?;
    directory::make_view(&SYS, base, view).map_err(failed("making its view"))?;
    for place in &places {
        place.attach(base, view, scratch)?;
    }
    let rights = if lent.change { GIVEN } else { READ_ONLY };
    capability::derive(&SYS, sysapi::kernel::slot_of(lent.data), scratch, rights, 0)
        .map_err(failed(lent.at))?;
    // Over whatever the home has there, which stays as it is under it.
    let at = lent.at.trim_start_matches('/').as_bytes();
    let attached = directory::attach_over(&SYS, view, at, scratch, AttachOverFlags::LOCKED);
    let _ = capability::delete(&SYS, scratch);
    attached.map_err(failed(lent.at))?;
    // Without control: nothing more is attached to it.
    capability::derive(&SYS, view, given, GIVEN, 0).map_err(failed("narrowing its view"))?;
    process::create(&SYS, startup::SLOT_PROCESS, ObjectKind::Process, signin::SLOTS, child)
        .map_err(failed("making its process"))?;
    share(child, given)?;
    let path = started.program.as_os_str().as_bytes();
    let opened = path.strip_prefix(b"/").unwrap_or(path);
    directory::open(&SYS, view, opened, OpenFlags::NONE, Rights::READ, scratch, 0)
        .map_err(failed(&started.program.to_string_lossy()))?;
    let argv: Vec<&[u8]> = started.args.iter().map(|arg| arg.as_bytes()).collect();
    let block = signin::exec_block_in(started.folder.as_os_str().as_bytes(), path, &argv, &env);
    let number = process::info(&SYS, child).map_err(failed("its number"))?.number;
    let starting = run.follows(number)?;
    process::exec(&SYS, child, scratch, &block)
        .map_err(failed(&started.program.to_string_lossy()))?;
    drop(starting);
    Ok(number)
}

/// Gives the process in slot `child` the view in slot `root`, and what the
/// runner has as every program of a session's does.
fn share(child: u32, root: u32) -> Result<(), String> {
    let network = startup::SLOT_NETWORK..startup::SLOT_NETWORK + startup::NETWORK_SLOTS;
    let standard = startup::SLOT_FD_BASE..startup::SLOT_FD_BASE + 3;
    let same = [startup::SLOT_RANDOM, startup::SLOT_LOG, startup::SLOT_JIT, startup::SLOT_DOMAIN]
        .into_iter()
        .chain(network)
        .chain(standard)
        .filter(|&slot| capability::info(&SYS, slot).is_ok())
        .map(|slot| (slot, slot));
    for (from, to) in same.chain([(root, startup::SLOT_ROOT)]) {
        process::share(&SYS, child, from, to, Rights::ALL, 0)
            .map_err(failed("giving it its capabilities"))?;
    }
    Ok(())
}

/// A name of the root's, for the command's view.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// A folder.
    Folder(String),
    /// A file.
    File(String),
    /// A link, and where it leads.
    Link(String, PathBuf),
}

impl Place {
    /// Attaches it at its name in the view in slot `view`, opened through
    /// the root in slot `base` into the empty slot `scratch`.
    fn attach(&self, base: u32, view: u32, scratch: u32) -> Result<(), String> {
        let (name, flags, rights) = match self {
            Place::Folder(name) => (name, OpenFlags::DIRECTORY, GIVEN),
            // The root's files are the system's, such as its `.hidden`, and
            // the runner, which acts for the person, may only read them.
            Place::File(name) => (name, OpenFlags::NONE, READ_ONLY),
            Place::Link(name, target) => {
                let target = target.as_os_str().as_bytes();
                return directory::attach_link(&SYS, view, name.as_bytes(), target)
                    .map_err(failed(&format!("attaching /{name}")));
            }
        };
        directory::open(&SYS, base, name.as_bytes(), flags, rights, scratch, 0)
            .map_err(failed(&format!("opening /{name}")))?;
        let attached = directory::attach(&SYS, view, name.as_bytes(), scratch, false);
        let _ = capability::delete(&SYS, scratch);
        attached.map_err(failed(&format!("attaching /{name}")))
    }
}

/// The names of the runner's root, which is the person's view of the tree
/// as authd builds it for each of their sessions (`signin::build_view`).
fn places() -> Result<Vec<Place>, String> {
    let entries = std::fs::read_dir("/").map_err(|e| format!("listing /: {e}"))?;
    let mut places = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("listing /: {e}"))?;
        // A name that is not UTF-8 is none the view has.
        let Ok(name) = entry.file_name().into_string() else { continue };
        let kind = entry.file_type().map_err(|e| format!("/{name}: {e}"))?;
        if kind.is_symlink() {
            let target = std::fs::read_link(entry.path()).map_err(|e| format!("/{name}: {e}"))?;
            places.push(Place::Link(name, target));
        } else if kind.is_dir() {
            places.push(Place::Folder(name));
        } else if kind.is_file() {
            places.push(Place::File(name));
        }
    }
    Ok(places)
}

/// The command's environment: the runner's, which is a session's as authd
/// makes it, with `asker`, what an app's has of the asker's own: its
/// terminal's type, its language and its time zone. The rest is not taken,
/// as the card does not show it and it may change what a program does.
fn environment(asker: &[(String, String)]) -> Vec<String> {
    let mut env: Vec<String> = run::caller_environment()
        .into_iter()
        .filter(|(name, _)| asker.iter().all(|(theirs, _)| theirs != name))
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    env.extend(asker.iter().filter(|setting| run::passes_on(setting)).map(|(name, value)| {
        let value = if name == "TERM" { signin::terminal_type(value) } else { value };
        format!("{name}={value}")
    }));
    env
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn asks(words: &[&str]) -> Result<Option<Asked>, String> {
        let words = words.iter().map(OsString::from).collect();
        asked(&mut Args::new("bundle", words)).map_err(|why| why.message)
    }

    #[test]
    fn the_command_line_names_the_app_and_then_the_command() {
        let command = |reach, words: &[&str]| {
            let command = words.iter().map(OsString::from).collect();
            Ok(Some(Asked { app: "mail".into(), reach, command }))
        };
        let reads = command(Reach::Read, &["ls", "-l", "--change"]);
        assert_eq!(
            asks(&["mail", "--", "ls", "-l", "--change"]),
            reads,
            "the command's own option"
        );
        assert_eq!(
            asks(&["mail", "--change", "--", "rm", "a"]),
            command(Reach::Change, &["rm", "a"])
        );
        let daily = Reach::Snapshot("daily 2".into());
        assert_eq!(asks(&["mail", "--snapshot", "daily 2", "--", "ls"]), command(daily, &["ls"]));
        assert_eq!(asks(&["--help"]), Ok(None));
    }

    #[test]
    fn a_command_line_that_asks_for_nothing_or_too_much_is_refused() {
        for bad in [
            &["mail"][..],
            &["mail", "--"],
            &["--", "mail"],
            &["mail", "--purge", "--", "ls"],
            &["mail", "--snapshot", "../..", "--", "ls"],
            &["mail", "--snapshot", "a", "--snapshot", "b", "--", "ls"],
        ] {
            assert!(asks(bad).is_err(), "{bad:?}");
        }
        let both = asks(&["mail", "--snapshot", "daily", "--change", "--", "ls"]).unwrap_err();
        assert!(both.contains("only read"), "{both}");
    }

    #[test]
    fn a_program_is_found_as_a_shell_finds_it_and_named_by_where_it_is() {
        let top = std::env::temp_dir().join(format!("bundle-data-{}", std::process::id()));
        std::fs::create_dir_all(top.join("commands")).unwrap();
        for (name, mode) in [("commands/ls", 0o755), ("commands/notes.txt", 0o644), ("tool", 0o755)]
        {
            std::fs::write(top.join(name), "").unwrap();
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(top.join(name), mode).unwrap();
        }
        let path = std::env::join_paths([top.join("none"), top.join("commands")]).unwrap();
        let finds = |name: &str| find(name.as_ref(), &top, &path);
        let ls = top.join("commands/ls");
        assert_eq!(finds("ls"), Some(ls.clone()));
        assert_eq!(finds("./tool"), Some(top.join("./tool")));
        assert_eq!(finds(ls.to_str().unwrap()), Some(ls.clone()));
        for none in ["tool", "notes.txt", "./ls", "", "commands"] {
            assert_eq!(finds(none), None, "{none:?}");
        }
        // One that is no command of the system's says where it is.
        assert_eq!(shown("ls".as_ref(), &ls), ls.as_os_str());
        assert_eq!(shown("ls".as_ref(), Path::new("/system/commands/ls")), "ls");
        assert_eq!(shown("./tool".as_ref(), &top.join("./tool")), "./tool");
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_command_has_nothing_of_the_asker_s_environment_that_the_card_hides() {
        let asker = [("TERM", "xterm\n"), ("TZ", "Europe/Oslo"), ("LD_PRELOAD", "/tmp/x.so")];
        let env = environment(&asker.map(|(name, value)| (name.into(), value.into())));
        assert!(env.contains(&"TERM=dumb".to_string()));
        assert!(env.contains(&"TZ=Europe/Oslo".to_string()));
        assert!(!env.iter().any(|setting| setting.starts_with("LD_PRELOAD=")));
        let own = std::env::var("PATH").unwrap();
        assert!(env.contains(&format!("PATH={own}")), "the runner's");
    }

    #[test]
    fn who_asked_hears_why_not_and_nothing_for_a_yes() {
        let answers = |script: &str| {
            let mut asking = Asking::by(Command::new("sh").args(["-c", script])).unwrap();
            while !asking.is_over() {}
            asking.allowed().map_err(|why| (why.code, why.message))
        };
        assert_eq!(answers("echo asked >&2"), Ok(()));
        let no = "echo 'actions: You said no.' >&2; exit 1";
        assert_eq!(answers(no), Err((1, "You said no.".into())));
        assert_eq!(answers("exit 1"), Err((1, "you were not asked".into())));
        assert_eq!(answers("kill -TERM $$").unwrap_err().0, 143);
        let long = answers("yes | head -c 9999 >&2; exit 1").unwrap_err().1;
        assert!(long.len() <= SAID_MAX);
    }

    #[test]
    fn a_question_nobody_waits_for_ends() {
        let mut command = Command::new("sh");
        let mut asking = Asking::by(command.args(["-c", "cat; echo over >&2"])).unwrap();
        // The program's standard input ends as this process does.
        drop(asking.child.stdin.take());
        let mut said = String::new();
        asking.child.stderr.as_mut().unwrap().read_to_string(&mut said).unwrap();
        assert_eq!(said, "over\n");
        let asking = Asking::by(Command::new("sleep").arg("60")).unwrap();
        let process = i32::try_from(asking.child.id()).unwrap();
        drop(asking);
        assert!(sysapi::process::kill(process, 0).is_err(), "it was ended and waited for");
    }

    #[test]
    fn the_command_s_view_has_every_name_of_the_runner_s_root() {
        let names: Vec<String> = places()
            .unwrap()
            .into_iter()
            .map(|place| match place {
                Place::Folder(name) | Place::File(name) | Place::Link(name, _) => name,
            })
            .collect();
        for name in ["dev", "proc", "tmp"] {
            assert!(names.iter().any(|has| has == name), "{name}");
        }
    }
}
