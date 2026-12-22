// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lineages (radix-file(2)'s `keep_lineage` and `socket_lineage`, ADR
//! 1097): what a listener learns of the processes that connect to it, for
//! each way a process can come to be and to run a program.
//!
//! Each check has a child connect, by a chain of forks or by programs
//! started with `lineage` and what is left to do as arguments, and
//! compares the lineage of its connection with what is known here.

use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::{CommandExt, parent_id};
use std::path::Path;
use std::process::{self, Command};

use radix_abi::capability::{self, Rights};
use radix_abi::directory::{self, OpenFlags};
use radix_abi::file::{LINEAGE_MAX, LINEAGE_PATH_MAX};
use radix_abi::{Status, startup};
use sysapi::kernel::{SYS, io_error, new_descriptor, slot_of};
use sysapi::lineage::{self, FileId, Lineage};
use sysapi::process::{Fork, exit_now, fork, set_process_group, wait};
use sysapi::terminal;

use crate::{EXE, Outcome, failed};

/// The folder the checks work in, and the socket the children connect to.
const DIR: &str = "/tmp/std-test-lineage";
const SOCKET: &str = "/tmp/std-test-lineage/socket";

/// What a program started with `lineage` does: the first of `steps`, and
/// has the rest done by the program it starts.
pub fn child(steps: &[String]) -> ! {
    let connected = match steps.first().map(String::as_str) {
        // Connects, and ends.
        Some("connect") => UnixStream::connect(SOCKET).is_ok(),
        // Runs a child for the rest, and waits for it.
        Some("spawn") => started(EXE, &steps[1..]).status().is_ok_and(|status| status.success()),
        // Becomes the program that does the rest.
        Some("exec") => {
            eprintln!("exec: {}", started(EXE, &steps[1..]).exec());
            false
        }
        _ => false,
    };
    process::exit(i32::from(!connected))
}

/// The command that has the program at `path` do `steps`.
fn started<S: AsRef<str>>(path: &str, steps: &[S]) -> Command {
    let mut command = Command::new(path);
    command.args(["child", "lineage"]).args(steps.iter().map(AsRef::as_ref));
    command
}

/// The lineage of the connection that waits longest at `listener`.
fn accepted(listener: &UnixListener) -> io::Result<Lineage> {
    lineage::of(&listener.accept()?.0)
}

/// Forks a child that does `work` and ends, 1 if it fails, which it says
/// why; its number.
fn forked(work: impl FnOnce() -> io::Result<()>) -> io::Result<sysapi::Pid> {
    match fork()? {
        Fork::Child => {
            let done = work().inspect_err(|err| eprintln!("std-test: lineages: a child: {err}"));
            exit_now(i32::from(done.is_err()))
        }
        Fork::Parent(child) => Ok(child),
    }
}

/// Connects, for a forked child.
fn connect() -> io::Result<()> {
    UnixStream::connect(SOCKET).map(drop)
}

/// The numbers of a lineage's processes.
fn numbers(lineage: &Lineage) -> Vec<u64> {
    lineage.processes.iter().map(|process| process.number).collect()
}

/// Every check.
pub fn checks() -> Outcome {
    let _ = fs::remove_dir_all(DIR);
    fs::create_dir(DIR)?;
    let listener = UnixListener::bind(SOCKET)?;
    asking(&listener)?;
    programs(&listener)?;
    behind_a_view(&listener)?;
    forks(&listener)?;
    terminals(&listener)?;
    who_pays(&listener)?;
    fs::remove_dir_all(DIR)?;
    Ok(())
}

/// A listener has lineages of the connections made after it asked, and no
/// other socket has any.
fn asking(listener: &UnixListener) -> Outcome {
    let none = |stream: &UnixStream| {
        lineage::of(stream).is_err_and(|err| err.kind() == ErrorKind::InvalidInput)
    };
    let before = UnixStream::connect(SOCKET)?;
    lineage::keep(listener)?;
    check!(none(&listener.accept()?.0));
    drop(before);

    let ours = UnixStream::connect(SOCKET)?;
    let theirs = listener.accept()?.0;
    let me = lineage::of(&theirs)?;
    check!(none(&ours));
    let (one, other) = UnixStream::pair()?;
    check!(none(&one) && none(&other));
    drop((ours, theirs));

    let first = me.processes.first().ok_or("an empty lineage")?;
    check!(first.number == u64::from(process::id()));
    check!(first.user == sysapi::process::euid());
    check!(first.file == Some(FileId::of(&fs::metadata(EXE)?)));
    check!(Path::new(&first.path) == Path::new(EXE) && !first.path_cut);
    check!(!me.cut);
    Ok(())
}

/// What is said of a program: which one it is, whoever names it what, and
/// how many a process has run.
fn programs(listener: &UnixListener) -> Outcome {
    let me = u64::from(process::id());
    let exe = FileId::of(&fs::metadata(EXE)?);
    // A chain of three, each of which ran one program.
    let mut chain = started(EXE, &["spawn", "connect"]).spawn()?;
    let lineage = accepted(listener)?;
    check!(numbers(&lineage)[1..3] == [u64::from(chain.id()), me]);
    check!(lineage.processes[..2].iter().all(|p| p.programs == 1 && p.file == Some(exe)));
    check!(chain.wait()?.success());

    // One process that ran three.
    let status = started(EXE, &["exec", "exec", "connect"]).status()?;
    let lineage = accepted(listener)?;
    check!(status.success() && lineage.processes[0].programs == 3);
    // It has ended, its parent has waited for it, and the report stands.
    check!(numbers(&lineage).get(1) == Some(&me));

    // The same bytes under another name are another file.
    let copy = format!("{DIR}/copy");
    fs::copy(EXE, &copy)?;
    check!(started(&copy, &["connect"]).status()?.success());
    let ran = accepted(listener)?.processes.swap_remove(0);
    check!(ran.file == Some(FileId::of(&fs::metadata(&copy)?)) && ran.file != Some(exe));
    check!(Path::new(&ran.path) == Path::new(&copy));

    // A script's process runs its interpreter.
    let script = format!("{DIR}/script");
    fs::write(&script, format!("#!{EXE} lineage-script\n"))?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    check!(Command::new(&script).arg("connect").status()?.success());
    let ran = accepted(listener)?.processes.swap_remove(0);
    check!(ran.file == Some(exe) && ran.programs == 1);
    check!(Path::new(&ran.path) == Path::new(EXE));

    // A program that does not start leaves the process what it was.
    let broken = format!("{DIR}/broken");
    fs::write(&broken, "#!/no/such/interpreter\n")?;
    fs::set_permissions(&broken, fs::Permissions::from_mode(0o755))?;
    let child = forked(|| {
        let _ = Command::new(&broken).exec();
        connect()
    })?;
    let ran = accepted(listener)?.processes.swap_remove(0);
    check!(wait(child)?.success() && ran.programs == 0 && ran.file == Some(exe));
    Ok(())
}

/// A program is told by its own file, whatever name the root it was
/// started in gives that file: whoever makes a program's view chooses the
/// names in it.
fn behind_a_view(listener: &UnixListener) -> Outcome {
    const SHOWN: &str = "/system/commands/actions";
    let child = forked(|| {
        // The program runs, so nobody can open it to write.
        let places = [(EXE, SHOWN, READ_ONLY), ("/tmp", "/tmp", GIVEN)];
        let view = view(&places).map_err(io_error)?;
        capability::delete(&SYS, startup::SLOT_ROOT).map_err(io_error)?;
        capability::derive(&SYS, slot_of(&view), startup::SLOT_ROOT, GIVEN, 0).map_err(io_error)?;
        Err(started(SHOWN, &["connect"]).exec())
    })?;
    // It ends without being accepted, so one that never connected is not
    // waited for.
    if !wait(child)?.success() {
        return Err("a program behind a view did not connect".into());
    }
    let ran = accepted(listener)?.processes.swap_remove(0);
    check!(ran.number == u64::from(child.unsigned_abs()));
    check!(Path::new(&ran.path) == Path::new(SHOWN));
    check!(ran.file == Some(FileId::of(&fs::metadata(EXE)?)));
    Ok(())
}

/// What a program behind a view may do with what the view holds, as in a
/// session's.
const GIVEN: Rights = Rights(
    Rights::READ.bits() | Rights::WRITE.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits(),
);

/// The same, but for changing it.
const READ_ONLY: Rights =
    Rights(Rights::READ.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits());

/// A view that holds each of `places`, a path of this process's root, by
/// the other path beside it, with the rights beside both.
fn view(places: &[(&str, &str, Rights)]) -> Result<OwnedFd, Status> {
    // Root passes every file's mode, and a view made for that takes only
    // places that are open for it too. This one is not.
    let own = startup::SLOT_ROOT;
    let narrowed = new_descriptor(|to| capability::derive(&SYS, own, to, GIVEN, 0))?;
    let root = slot_of(&narrowed);
    let view = new_descriptor(|to| directory::make_view(&SYS, root, to))?;
    for &(path, name, rights) in places {
        let [path, name] = [path, name].map(|path| path.trim_start_matches('/').as_bytes());
        let place = new_descriptor(|to| {
            directory::open(&SYS, root, path, OpenFlags::NONE, rights, to, 0).map(drop)
        })?;
        directory::attach(&SYS, slot_of(&view), name, slot_of(&place), false)?;
    }
    Ok(view)
}

/// Children that run their parent's program, orphans, and long lines.
fn forks(listener: &UnixListener) -> Outcome {
    let me = u64::from(process::id());
    let child = forked(connect)?;
    let lineage = accepted(listener)?;
    check!(wait(child)?.success());
    check!(numbers(&lineage)[..2] == [u64::from(child.unsigned_abs()), me]);
    check!(lineage.processes[0].programs == 0);
    check!(lineage.processes[0].file == lineage.processes[1].file);

    // An orphan's line does not lead to whoever made its parent.
    let middle = forked(|| {
        let parent = process::id();
        forked(|| {
            while parent_id() == parent {
                std::thread::yield_now();
            }
            connect()
        })
        .map(drop)
    })?;
    check!(wait(middle)?.success());
    let lineage = accepted(listener)?;
    let line = numbers(&lineage);
    check!(!line.contains(&u64::from(middle.unsigned_abs())) && !line.contains(&me));

    // As long as a lineage gets, and one more.
    let above = accepted_from_me(listener)?.processes.len();
    let most = LINEAGE_MAX as usize;
    for (depth, cut) in [(most - above, false), (most - above + 1, true)] {
        let first = forked(|| deep(depth - 1))?;
        let lineage = accepted(listener)?;
        check!(wait(first)?.success());
        check!(lineage.processes.len() == most && lineage.cut == cut);
    }
    Ok(())
}

/// Connects from `more` generations below this process.
fn deep(more: usize) -> io::Result<()> {
    if more == 0 {
        return connect();
    }
    let child = forked(|| deep(more - 1))?;
    if wait(child)?.success() { Ok(()) } else { Err(ErrorKind::Other.into()) }
}

/// This process's own lineage.
fn accepted_from_me(listener: &UnixListener) -> io::Result<Lineage> {
    let _ours = UnixStream::connect(SOCKET)?;
    accepted(listener)
}

/// The terminal a process is on, and whether it is in the foreground there.
fn terminals(listener: &UnixListener) -> Outcome {
    let pty = terminal::open_pty(None)?;
    let number = fs::metadata(&pty.path)?.ino();
    let side = pty.terminal.try_clone()?;
    let leader = forked(|| {
        sysapi::process::login_terminal(side)?;
        // In the foreground, then in a group of its own, which is not.
        connect()?;
        let background = forked(|| {
            set_process_group(0, 0)?;
            connect()
        })?;
        wait(background)?;
        // A session of its own has no terminal.
        let apart = forked(|| {
            sysapi::process::new_session()?;
            connect()
        })?;
        wait(apart).map(drop)
    })?;
    let on = |lineage: &Lineage| (lineage.processes[0].terminal, lineage.processes[0].foreground);
    check!(on(&accepted(listener)?) == (Some(number), true));
    let background = accepted(listener)?;
    check!(on(&background) == (Some(number), false));
    check!(background.processes[1].foreground);
    check!(on(&accepted(listener)?) == (None, false));
    check!(wait(leader)?.success());
    Ok(())
}

/// Whoever asked last pays for the lineages of the connections made from
/// then on, with the paths they hold, for as long as those are open: a
/// service pays for its own clients at a socket that whoever started it
/// made.
fn who_pays(listener: &UnixListener) -> Outcome {
    const MANY: u64 = 16;
    // Less than one lineage's entries take.
    const EACH: u64 = LINEAGE_MAX * 40;
    let (ours, theirs) = UnixStream::pair()?;
    let service = forked(|| {
        lineage::keep(listener)?;
        (&theirs).write_all(b"k")?;
        // Until this side ends its own.
        (&theirs).read(&mut [0]).map(drop)
    })?;
    (&ours).read_exact(&mut [0])?;
    let number = u64::from(service.unsigned_abs());
    let before = memory_of(number)?;

    let connected = || Ok((UnixStream::connect(SOCKET)?, listener.accept()?.0));
    let many = || (0..MANY).map(|_| connected()).collect::<io::Result<Vec<_>>>();
    let open = many()?;
    check!(memory_of(number)? >= before + MANY * EACH);
    // What the connections cost their maker, whoever pays for lineages.
    let here = memory_of(u64::from(process::id()))?;
    drop(open);
    check!(memory_of(number)? < before + EACH);

    // Ten processes more in a lineage are ten paths more.
    let near = connected()?;
    let one = memory_of(number)?;
    drop(near);
    let first = forked(|| deep(9))?;
    let far = listener.accept()?;
    check!(wait(first)?.success());
    check!(memory_of(number)? >= one + 10 * LINEAGE_PATH_MAX);
    drop(far);

    // This process asks again, and pays from then on.
    lineage::keep(listener)?;
    let _open = many()?;
    check!(memory_of(number)? < before + EACH);
    check!(memory_of(u64::from(process::id()))? >= here + MANY * EACH);
    ours.shutdown(Shutdown::Write)?;
    check!(wait(service)?.success());
    Ok(())
}

/// The bytes of kernel memory process `number` pays for.
fn memory_of(number: u64) -> Result<u64, Box<dyn std::error::Error>> {
    let status = fs::read_to_string(format!("/processes/{number}/status"))?;
    let line = status.lines().find_map(|line| line.strip_prefix("kernel_memory: "));
    let bytes = line.and_then(|line| line.strip_suffix(" bytes")).ok_or("no kernel_memory line")?;
    Ok(bytes.parse()?)
}
