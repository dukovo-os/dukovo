// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull`'s commands (ADR 0635), as runc carries them out where Podman
//! and conmon read the result: what each prints, its exit status and the
//! words of its failures.
//!
//! `create` plans the container from the bundle, lays out its view,
//! builds it ([`assemble::build`]) and leaves process 1 made and not run,
//! with the keeper holding it; `start` asks the keeper to exec the
//! program in it, and `exec` to start another process in the container
//! ([`exec`] waits for it). `state`, `list`, `kill`, `delete` and
//! `update` read `state.json` and ask the kernel whether a process lives
//! (`process_file`), or ask the keeper. `run` is `create`, `start`, a
//! wait for process 1 and `delete`, as runc's `run` without `--detach`.
//! `pause`, `resume` and `ps` ask the keeper to freeze and thaw the
//! domain and to list its processes ([`top`]); `state` and `list` ask it
//! whether the domain is frozen, which they show as `paused`.
//! `checkpoint` makes and opens the image and work folders and asks the
//! keeper to write the container there, then deletes it unless asked to
//! leave it running; `restore` builds a container as `create` does and
//! asks its keeper to make the processes again from the image
//! ([`checkpoint`](super::checkpoint)).
//!
//! Besides `state.json` and `lock`, the state folder holds the copy of
//! `config.json` that `start`, `exec` and `delete` read again, the
//! program `start` runs (`process.json`), linuxd's mount list (`mounts`),
//! and the keeper's socket and log (`keeper`, `keeper.log`). When the
//! container misbehaves after `start`, `keeper.log` says what the keeper
//! did and what linuxd said.
//!
//! With `--log`, a failure is written there too, as a JSON object with
//! `--log-format json` (`level`, `msg`, `time`), as libpod reads runc's
//! log; the notes of what was taken and ignored go there, or to the
//! standard error without one.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::SystemTime;

use socket2::{Domain, Socket, Type};
use sysapi::dir::Dir;

use super::assemble::layout::{self, Entry, Kind, Look, Source};
use super::assemble::{self, Held, Input, Kernel};
use super::checkpoint::image;
use super::cli::{self, Command, Global, LayerCommand, ListFormat, LogFormat, PsFormat};
use super::config::{BlockIo, Cpu, Memory, Pids, Resources};
use super::cpuset::Machine;
use super::keeper::{self, CheckpointRequest, ExecRequest, Request, RestoreRequest};
use super::plan::{self, DeviceKind, Ids, Plan, ProcessPlan, clean};
use super::state::{
    self, Container, Lock, NOT_EXIST, NOT_PAUSED, NOT_RUNNING, PAUSED, Shown, State, Status,
};
use super::{ending, exec, features, flaws, hooks, network, seccomp, spec, stats, top, unix};
use crate::args::Args;
use crate::proc;
use crate::util::{self, Fail, fail, strip_os_error};

/// The copy of `config.json` in the state folder.
pub(super) const CONFIG: &str = "config.json";
/// linuxd's list of the container's mounts.
const MOUNTS: &str = "mounts";
/// The keeper's standard output and error.
const KEEPER_LOG: &str = "keeper.log";
/// The kernel's FUSE connections: each open is a new one.
const FUSE: &str = "/devices/fuse";
/// What the keeper's and linuxd's standard input is.
pub(super) const NULL: &str = "/devices/null";
/// The signals `run` and `exec` pass on to the process they wait for.
pub(super) const PASSED_ON: [i32; 8] = [
    libc::SIGHUP,
    libc::SIGINT,
    libc::SIGQUIT,
    libc::SIGTERM,
    libc::SIGUSR1,
    libc::SIGUSR2,
    libc::SIGWINCH,
    libc::SIGALRM,
];

/// `hull`: runs the command line's command.
///
/// # Errors
///
/// The command's failure, which is also written to `--log`.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let invocation = cli::parse(args)?;
    let log = Log::open(&invocation.global);
    let result =
        Context::new(&invocation.global, log).and_then(|context| context.run(&invocation.command));
    if let Err(failure) = &result
        && !failure.message.is_empty()
        && !failure.usage
    {
        Log::open(&invocation.global).error(&failure.message);
    }
    result
}

/// `--log`: where failures and notes go.
struct Log {
    file: Option<File>,
    format: LogFormat,
}

impl Log {
    fn open(global: &Global) -> Log {
        // A log that cannot be opened leaves the standard error, which
        // carries the failure as well.
        let file = global
            .log
            .as_ref()
            .and_then(|path| OpenOptions::new().create(true).append(true).open(path).ok());
        Log { file, format: global.log_format }
    }

    /// One line at `level`, as logrus writes runc's.
    fn line(&self, level: &str, message: &str) -> Option<()> {
        let mut file = self.file.as_ref()?;
        let time = state::stamp(SystemTime::now()).unwrap_or_default();
        let line = log_line(self.format, level, message, &time);
        file.write_all(line.as_bytes()).ok()
    }

    fn error(&self, message: &str) {
        let _ = self.line("error", message);
    }

    /// A note, to the log or else to the standard error.
    fn warn(&self, message: &str) {
        if self.line("warning", message).is_none() {
            eprintln!("hull: {message}");
        }
    }
}

/// A line of runc's log in `format`.
fn log_line(format: LogFormat, level: &str, message: &str, time: &str) -> String {
    match format {
        LogFormat::Json => {
            let object = serde_json::json!({ "level": level, "msg": message, "time": time });
            format!("{object}\n")
        }
        LogFormat::Text => format!("time=\"{time}\" level={level} msg={message:?}\n"),
    }
}

/// What every command works with.
struct Context {
    root: PathBuf,
    /// Whether `--root` was given, so that a missing one is an error.
    root_given: bool,
    log: Log,
    systemd_cgroup: bool,
}

impl Context {
    fn new(global: &Global, log: Log) -> Result<Context, Fail> {
        let root = match &global.root {
            Some(root) => {
                let cwd = std::env::current_dir()
                    .map_err(|error| fail(format!(".: {}", strip_os_error(&error))))?;
                state::revise_root(Path::new(root), &cwd)?
            }
            None => state::default_root(sysapi::process::uid()),
        };
        Ok(Context {
            root,
            root_given: global.root.is_some(),
            log,
            systemd_cgroup: global.systemd_cgroup,
        })
    }

    /// The folders of containers' states, which no container may be given,
    /// at the ends of their links: `--root`, and the one used without it.
    fn states(&self) -> Vec<String> {
        let mut states = [&self.root, &state::default_root(sysapi::process::uid())]
            .map(|root| real(root))
            .to_vec();
        states.dedup();
        states.iter().map(|state| state.to_string_lossy().into_owned()).collect()
    }

    fn run(&self, command: &Command) -> Result<i32, Fail> {
        match command {
            Command::Help => {
                println!("{}", cli::USAGE);
                Ok(0)
            }
            Command::Version => {
                print!("{}", features::version_text());
                Ok(0)
            }
            Command::Create(options) => self.create(options, true).map(|_| 0),
            Command::Run(options) => self.run_container(options),
            Command::Start { id } => self.start(id).map(|()| 0),
            Command::State { id } => self.state(id).map(|()| 0),
            Command::Kill { all, id, signal } => self.kill(id, *all, *signal).map(|()| 0),
            Command::Delete { force, id } => self.delete(id, *force).map(|()| 0),
            Command::Exec(options) => self.exec(options),
            Command::Pause { id } => self.pause(id).map(|()| 0),
            Command::Resume { id } => self.resume(id).map(|()| 0),
            Command::Ps { format, id } => self.ps(id, *format).map(|()| 0),
            Command::Features => {
                print!("{}", features::json(&features::features())?);
                Ok(0)
            }
            Command::Stats { id, interval } => self.stats(id, interval.as_deref()).map(|()| 0),
            Command::Update(options) => self.update(options).map(|()| 0),
            Command::List { format, quiet } => self.list(*format, *quiet).map(|()| 0),
            Command::Spec { bundle, rootless } => {
                spec::write(bundle.as_deref().map(Path::new), rootless.then(own_ids))?;
                Ok(0)
            }
            Command::ImageUnpack { layout, directory } => image_unpack(layout, directory),
            Command::Layer(command) => layer(command),
            Command::ImageFlaws(options) => flaws::run(options),
            Command::Network(command) => network::run(&self.root, command),
            Command::Keeper { linuxd, mounts, id } => {
                let container = Container::new(&self.root, id)?;
                keeper::run(container.dir(), *linuxd, mounts)
            }
            Command::Checkpoint(options) => self.checkpoint(options).map(|()| 0),
            Command::Restore(options) => self.restore(options),
            Command::Refused { command, reason } => Err(fail(format!("{command}: {reason}"))),
        }
    }

    /// `create`, and `run`'s first half: process 1's machine number.
    /// `detached` is `create`'s, which returns before the container ends.
    fn create(&self, options: &cli::Create, detached: bool) -> Result<u64, Fail> {
        let building = Building {
            id: &options.id,
            bundle: options.bundle.as_deref(),
            pid_file: options.pid_file.as_deref(),
            console_socket: options.console_socket.as_deref(),
            detached,
        };
        self.make(&building, Birth::Made { preserve_fds: options.preserve_fds })
    }

    /// Builds the container `building` names, its process 1 as `birth`
    /// says, and removes what was made if that fails: process 1's machine
    /// number.
    fn make(&self, building: &Building<'_>, birth: Birth<'_>) -> Result<u64, Fail> {
        let container = Container::new(&self.root, building.id)?;
        container.create()?;
        let lock = container.lock()?;
        match self.build(building, birth, &container, &lock) {
            Ok(pid) => Ok(pid),
            Err(failure) => {
                // What was made goes with the keeper, if it was started.
                // Where something lives on, the folder stays for `delete`.
                match Context::end(&container) {
                    Ok(()) => drop(container.remove(lock)),
                    Err(left) => self.log.warn(&left.message),
                }
                Err(failure)
            }
        }
    }

    /// Ends `container` and waits until nothing of it lives
    /// ([`ending::end`]).
    fn end(container: &Container) -> Result<(), Fail> {
        let stopped = keeper::ask(container.dir(), &Request::Stop);
        match (container.read(), stopped) {
            (Ok(state), stopped) => {
                ending::end(&state, &stopped, &ending::Machine, ending::END).map_err(fail)
            }
            // Before a create writes its state it has made nothing.
            (Err(_), Err(Some(why))) => Err(fail(why)),
            (Err(_), _) => Ok(()),
        }
    }

    fn build(
        &self,
        options: &Building<'_>,
        birth: Birth<'_>,
        container: &Container,
        lock: &Lock,
    ) -> Result<u64, Fail> {
        let dir = container.dir();
        let detached = options.detached;
        let bundle = bundle_path(options.bundle)?;
        let text = fs::read(Path::new(&bundle).join(CONFIG))
            .map_err(|error| fail(format!("{bundle}/{CONFIG}: {}", strip_os_error(&error))))?;
        let plan = plan::from_json(&text, own_ids()).map_err(|error| fail(error.to_string()))?;
        assemble::check_namespaces(plan.namespaces).map_err(fail)?;
        check_sets(&plan.limits)?;
        // The segment's prefixes come from the network's file, so that a
        // network that was never made is refused before anything is.
        let prefixes = match &plan.network {
            plan::Network::Space { segment: Some(segment), .. } => {
                network::load(&self.root, segment)?.prefixes().map_err(fail)?
            }
            plan::Network::Space { segment: None, .. }
            | plan::Network::Host
            | plan::Network::Join(_) => network::Prefixes::default(),
        };
        check_console(plan.process.terminal, options.console_socket, detached)?;
        if plan.process.terminal && !detached {
            return Err(fail(match birth {
                Birth::Made { .. } => "hull run cannot give process 1 a terminal: create the \
                                       container with --console-socket and start it"
                    .into(),
                Birth::Restored { .. } => "hull restore cannot give process 1 a terminal \
                                           without --detach: restore with --detach and \
                                           --console-socket"
                    .into(),
            }));
        }
        let rootfs = rootfs_path(&plan.root, &bundle);
        let checked = layout::checked_binds(&plan).unwrap_or_default();
        let checked = checked.lines().map(String::from).collect();
        let disk = Disk { rootfs: PathBuf::from(&rootfs), checked };
        check_root_binds(&plan, &disk)?;
        let layout = layout::layout(&plan, &bundle, &self.states(), &disk).map_err(fail)?;
        let linuxd_root = layout::linuxd_root(&disk).map_err(fail)?;
        // The keeper compiles it again for process 1; a filter that does
        // not compile is refused before anything is made.
        seccomp::filter(plan.seccomp.as_ref(), plan.process.no_new_privileges).map_err(fail)?;
        let mut state = State {
            oci_version: plan.oci_version.clone(),
            id: options.id.to_string(),
            pid: 0,
            pid_started: 0,
            status: Status::Creating,
            bundle: bundle.clone(),
            rootfs: rootfs.clone(),
            created: state::stamp(SystemTime::now())?,
            annotations: plan.annotations.clone(),
            owner: util::user_name(sysapi::process::uid()),
            keeper: 0,
            keeper_started: 0,
            domain: domain_path(&self.root.to_string_lossy(), options.id),
            domain_id: String::new(),
            config_digest: state::config_digest(&text),
        };
        container.write(lock, &state)?;
        let mounts = dir.join(MOUNTS);
        write_file(&mounts, &crate::linux::view::mounts_text(&layout.mounts))?;
        write_file(&dir.join(CONFIG), &String::from_utf8_lossy(&text))?;
        let program = assemble::program_of(&plan.process);
        let program_text = serde_json::to_string(&program).map_err(|e| fail(e.to_string()))?;
        write_file(&dir.join(keeper::PROGRAM), &program_text)?;
        // Process 1's descriptors first, before anything opened here can
        // take a free number among them.
        let preserved = match birth {
            Birth::Made { preserve_fds } => exec::preserved(preserve_fds),
            Birth::Restored { .. } => Vec::new(),
        };
        let terminal = if plan.process.terminal {
            Some(sysapi::terminal::open_pty(None).map_err(|e| failed("a terminal", &e))?)
        } else {
            None
        };
        let opened = Opened::open(dir)?;
        let held = Held {
            connection: slot_of_fd(&opened.fuse),
            hull: slot_of_fd(&opened.hull),
            linuxd: slot_of_fd(&opened.linuxd),
            daemon_stdio: [
                slot_of_fd(&opened.null),
                slot_of_fd(&opened.log),
                slot_of_fd(&opened.log),
            ],
        };
        let root = self.root.to_string_lossy();
        let mounts_text = mounts.to_string_lossy();
        let input = Input {
            id: options.id,
            plan: &plan,
            layout: &layout,
            linuxd_root: &linuxd_root,
            look: &disk,
            rootfs: &rootfs,
            machine_name: &util::hostname(),
            root: &root,
            mounts_file: &mounts_text,
            prefixes: &prefixes,
            held: &held,
        };
        let built = assemble::build(&mut Kernel::new(), &input).map_err(fail)?;
        // Written before anything else can fail, so that what ends the
        // container knows its keeper and its domain.
        state.keeper =
            u32::try_from(built.keeper).map_err(|_| fail("the keeper's number".into()))?;
        let read = |what: &str, number| proc::process(number).map_err(|error| failed(what, &error));
        state.keeper_started = read("the keeper", built.keeper)?.started_ns;
        state.domain_id = read("linuxd", built.linuxd)?.domain_id;
        container.write(lock, &state)?;
        // The keeper makes process 1, as a process ends with the one that
        // made it, and this one ends before `start`.
        let (fds, numbers) =
            exec::descriptors(terminal.as_ref().map(|pty| &pty.terminal), &preserved);
        let alive = || Kernel::alive(built.keeper);
        let pid = match birth {
            Birth::Made { .. } => keeper::first(dir, &numbers, &fds, &alive)
                .map_err(|why| fail(format!("making process 1: {why}")))?,
            Birth::Restored { options: asked, chain, work } => {
                let (image, parents) =
                    chain.split_first().ok_or_else(|| fail("no image".into()))?;
                let mut sent = vec![image.as_fd(), work.as_fd()];
                sent.extend(fds.iter().copied());
                sent.extend(parents.iter().map(AsFd::as_fd));
                let request = RestoreRequest {
                    frozen: asked.frozen,
                    tcp_established: asked.image.tcp_established,
                    file_locks: asked.image.file_locks,
                    parents: parents.len(),
                };
                keeper::restore(dir, request, &sent, &alive)
                    .map_err(|why| fail(format!("restoring the container: {why}")))?
            }
        };
        drop(fds);
        drop(preserved);
        if let (Some(pty), Some(socket)) = (&terminal, options.console_socket) {
            send_console(socket, &pty.master, &pty.path)?;
        }
        state.pid = u32::try_from(pid).map_err(|_| fail("process 1's number".into()))?;
        // A restored one runs, and may have ended.
        state.pid_started = proc::process(pid).map_or(0, |first| first.started_ns);
        // The hooks of `create` run once the container is made, steps 3
        // to 5 of runtime-spec's lifecycle, after step 2 has made it
        // `created`; runc gives them `creating`. A restored container
        // runs: runc runs `prestart` and `createRuntime` alone for it, as
        // CRIU sets up its namespaces.
        let hooks = match birth {
            Birth::Made { .. } => {
                state.status = Status::Created;
                vec![
                    ("prestart", &plan.hooks.prestart),
                    ("createRuntime", &plan.hooks.create_runtime),
                    ("createContainer", &plan.hooks.create_container),
                ]
            }
            Birth::Restored { .. } => {
                state.status = Status::Running;
                vec![
                    ("prestart", &plan.hooks.prestart),
                    ("createRuntime", &plan.hooks.create_runtime),
                ]
            }
        };
        let shown = state::state_json(&state.shown(true))?;
        for (kind, list) in hooks {
            hooks::run(kind, list, &shown).map_err(fail)?;
        }
        container.write(lock, &state)?;
        write_pid_file(options.pid_file, pid)?;
        if self.systemd_cgroup {
            self.log.warn("--systemd-cgroup is ignored: a resource domain has no systemd slice");
        }
        for note in plan.notes.iter().chain(&layout.notes) {
            self.log.warn(note);
        }
        Ok(pid)
    }

    fn start(&self, id: &str) -> Result<(), Fail> {
        let container = Container::new(&self.root, id)?;
        let lock = container.lock()?;
        let mut state = container.read()?;
        match state.shown(running(&state)).status {
            Status::Created => {}
            Status::Stopped => {
                return Err(fail("cannot start a container that has stopped".into()));
            }
            Status::Running | Status::Paused => {
                return Err(fail("cannot start an already running container".into()));
            }
            Status::Creating => {
                return Err(fail("cannot start a container in the creating state".into()));
            }
        }
        let plan = read_plan(&container)?;
        let shown = state::state_json(&state.shown(true))?;
        hooks::run("startContainer", &plan.hooks.start_container, &shown).map_err(fail)?;
        keeper::ask(container.dir(), &Request::Start).map_err(|why| {
            fail(why.unwrap_or_else(|| "cannot start a container that has stopped".into()))
        })?;
        state.status = Status::Running;
        container.write(&lock, &state)?;
        let shown = state::state_json(&state.shown(true))?;
        for warning in hooks::run_warning("poststart", &plan.hooks.poststart, &shown) {
            self.log.warn(&warning);
        }
        Ok(())
    }

    fn state(&self, id: &str) -> Result<(), Fail> {
        let container = Container::new(&self.root, id)?;
        let state = container.read()?;
        let mut shown = self.shown(&state);
        // A container that runs has a keeper that knows where its space is.
        if matches!(shown.status, Status::Created | Status::Running | Status::Paused) {
            shown.network = network::place_of(container.dir());
        }
        print!("{}", state::state_json(&shown)?);
        Ok(())
    }

    fn kill(&self, id: &str, all: bool, signal: i32) -> Result<(), Fail> {
        let container = Container::new(&self.root, id)?;
        let state = container.read()?;
        let asked = match state.shown(running(&state)).status {
            // An ended container has no process left for --all to signal,
            // which runc takes as done: libpod's cleanup sends KILL to every
            // process of a container that has ended.
            Status::Stopped if all => return Ok(()),
            Status::Stopped | Status::Creating => return Err(fail(NOT_RUNNING.into())),
            // Process 1 is the keeper's child, in a session and domain of
            // its own, which only the keeper may signal. One that has not
            // run takes no signal, and the keeper ends the container, as
            // runc's init would at the signal.
            Status::Created | Status::Running | Status::Paused if all => Request::Kill(signal),
            Status::Created | Status::Running | Status::Paused => Request::Signal(signal),
        };
        match keeper::ask(container.dir(), &asked) {
            Ok(()) => Ok(()),
            Err(Some(why)) => Err(fail(why)),
            // Without its keeper the container is ending, whatever the
            // signal; it has not ended while something of it lives.
            Err(None) => {
                Context::end(&container)?;
                if all || signal == libc::SIGKILL { Ok(()) } else { Err(fail(NOT_RUNNING.into())) }
            }
        }
    }

    fn delete(&self, id: &str, force: bool) -> Result<(), Fail> {
        let container = Container::new(&self.root, id)?;
        let gone = || if force { Ok(()) } else { Err(fail(NOT_EXIST.into())) };
        if !container.dir().exists() {
            return gone();
        }
        let lock = match container.lock() {
            Err(failure) if failure.message == NOT_EXIST => return gone(),
            locked => locked?,
        };
        let Ok(state) = container.read() else {
            // A create that failed before its state was written.
            Context::end(&container)?;
            container.remove(lock)?;
            return gone();
        };
        // runtime-spec asks an error of a delete of a container that has
        // not stopped, a created one too, which runc ends instead.
        let status = state.shown(running(&state)).status;
        if matches!(status, Status::Created | Status::Running) && !force {
            let id = container.id();
            return Err(fail(format!(
                "cannot delete container {id} that is not stopped: {status}"
            )));
        }
        Context::end(&container)?;
        if let Ok(plan) = read_plan(&container) {
            let shown = state::state_json(&state.shown(false))?;
            for warning in hooks::run_warning("poststop", &plan.hooks.poststop, &shown) {
                self.log.warn(&warning);
            }
        }
        container.remove(lock)
    }

    /// `exec`: the keeper starts the process in the container, and this
    /// waits for it (`exec.rs`) or leaves a stand-in to with `--detach`.
    fn exec(&self, options: &cli::Exec) -> Result<i32, Fail> {
        let preserved = exec::preserved(options.preserve_fds);
        let container = Container::new(&self.root, &options.id)?;
        let state = container.read()?;
        match self.shown(&state).status {
            Status::Running => {}
            Status::Paused => return Err(fail(PAUSED.into())),
            Status::Stopped => return Err(fail("cannot exec in a stopped container".into())),
            Status::Created | Status::Creating => return Err(fail(NOT_RUNNING.into())),
        }
        let plan = read_plan(&container)?;
        let mut process = exec_process_plan(&plan.process, options)?;
        let hangs_up = exec::take_mark(&mut process.env);
        check_console(process.terminal, options.console_socket.as_deref(), options.detach)?;
        let terminal = if process.terminal {
            // A terminal this one copies to starts at this one's size; the
            // console socket's holder sizes a detached one.
            let size =
                if options.detach { None } else { sysapi::terminal::window_size(io::stdin()).ok() };
            Some(sysapi::terminal::open_pty(size).map_err(|e| failed("a terminal", &e))?)
        } else {
            None
        };
        let (fds, numbers) =
            exec::descriptors(terminal.as_ref().map(|pty| &pty.terminal), &preserved);
        let request = ExecRequest { process: process.process(), descriptors: numbers, hangs_up };
        // Blocked before the process starts, so that none is lost before
        // the wait passes them on.
        sysapi::signal::block(&PASSED_ON).map_err(|e| failed("its signals", &e))?;
        let session = keeper::exec(container.dir(), &request, &fds)
            .map_err(|why| fail(why.unwrap_or_else(|| NOT_RUNNING.into())))?;
        drop(fds);
        drop(preserved);
        let leader = terminal.map(|pty| {
            drop(pty.terminal);
            (pty.master, pty.path)
        });
        if let (Some((master, path)), Some(socket)) = (&leader, &options.console_socket) {
            send_console(socket, master, path)?;
        }
        if options.detach {
            drop(leader);
            let pid = exec::stand_in(&session)?;
            if let Err(failure) = write_pid_file(options.pid_file.as_deref(), pid) {
                // No one could find the stand-in, which ends the process
                // with it.
                let _ = sysapi::process::kill(pid, libc::SIGKILL);
                return Err(failure);
            }
            return Ok(0);
        }
        write_pid_file(options.pid_file.as_deref(), session.machine)?;
        match leader {
            Some((master, _)) => exec::relay(&session, &master),
            None => exec::wait_for(&session),
        }
    }

    fn update(&self, options: &cli::Update) -> Result<(), Fail> {
        let container = Container::new(&self.root, &options.id)?;
        let _lock = container.lock()?;
        let state = container.read()?;
        if state.shown(running(&state)).status == Status::Stopped {
            return Err(fail(format!("cannot update container {}: {NOT_RUNNING}", options.id)));
        }
        let mut resources = resources_of(options.resources.as_deref())?;
        apply_flags(&mut resources, options);
        let mut notes = Vec::new();
        let limits = plan::limits(&resources, &mut notes).map_err(|e| fail(e.to_string()))?;
        check_sets(&limits)?;
        keeper::ask(container.dir(), &Request::Update(limits))
            .map_err(|why| fail(why.unwrap_or_else(|| NOT_RUNNING.into())))?;
        if resources.devices.iter().any(|rule| rule.allow) {
            notes.push("devices is ignored: a container keeps those it was created with".into());
        }
        for note in &notes {
            self.log.warn(note);
        }
        Ok(())
    }

    /// What `state` and `list` show of a container: its status, `paused`
    /// when its processes are frozen.
    fn shown(&self, state: &State) -> Shown {
        let mut shown = state.shown(running(state));
        if matches!(shown.status, Status::Created | Status::Running) && self.frozen(&state.id) {
            shown.status = Status::Paused;
        }
        shown
    }

    /// Whether the keeper of container `id` says its processes are frozen.
    fn frozen(&self, id: &str) -> bool {
        let Ok(container) = Container::new(&self.root, id) else { return false };
        keeper::ask_for(container.dir(), &Request::Frozen).is_ok_and(|said| said == "yes")
    }

    /// `pause`: the keeper freezes the container's processes.
    fn pause(&self, id: &str) -> Result<(), Fail> {
        let container = Container::new(&self.root, id)?;
        let _lock = container.lock()?;
        let state = container.read()?;
        if !matches!(self.shown(&state).status, Status::Created | Status::Running) {
            return Err(fail(NOT_RUNNING.into()));
        }
        keeper::ask(container.dir(), &Request::Pause)
            .map_err(|why| fail(why.unwrap_or_else(|| NOT_RUNNING.into())))
    }

    /// `resume`: the keeper thaws them.
    fn resume(&self, id: &str) -> Result<(), Fail> {
        let container = Container::new(&self.root, id)?;
        let _lock = container.lock()?;
        let state = container.read()?;
        match self.shown(&state).status {
            Status::Paused => {}
            Status::Stopped | Status::Creating => return Err(fail(NOT_RUNNING.into())),
            Status::Created | Status::Running => return Err(fail(NOT_PAUSED.into())),
        }
        keeper::ask(container.dir(), &Request::Resume)
            .map_err(|why| fail(why.unwrap_or_else(|| NOT_RUNNING.into())))
    }

    /// `ps`: the container's processes, from the keeper, which holds its
    /// domain and number space.
    fn ps(&self, id: &str, format: PsFormat) -> Result<(), Fail> {
        let container = Container::new(&self.root, id)?;
        let state = container.read()?;
        if matches!(state.shown(running(&state)).status, Status::Stopped | Status::Creating) {
            return Err(fail(NOT_RUNNING.into()));
        }
        let records = keeper::processes(container.dir())
            .map_err(|why| fail(why.unwrap_or_else(|| NOT_RUNNING.into())))?;
        match format {
            PsFormat::Table => {
                let boot_ns = proc::stat().map_or(0, |stat| stat.boot_time_ns);
                let look = top::Look {
                    now_ns: proc::uptime_ns(),
                    boot_s: i64::try_from(boot_ns / 1_000_000_000).unwrap_or(0),
                    time: &util::local_time,
                    user: &util::user_name,
                };
                print!("{}", top::table(&records, &look));
            }
            PsFormat::Json => print!("{}", top::json(&records)),
            PsFormat::Figures => {
                for record in &records {
                    println!("{}", record.figures());
                }
            }
        }
        Ok(())
    }

    /// `events --stats`: the line of the container's statistics, from the
    /// keeper, which holds the domain. A container that has not started
    /// has figures too, as runc's cgroup does.
    fn stats(&self, id: &str, interval: Option<&str>) -> Result<(), Fail> {
        let container = Container::new(&self.root, id)?;
        let state = container.read()?;
        if matches!(state.shown(running(&state)).status, Status::Stopped | Status::Creating) {
            return Err(fail(NOT_RUNNING.into()));
        }
        if interval.is_some() {
            self.log.warn("events --interval is ignored: --stats prints the statistics once");
        }
        let said = keeper::ask_for(container.dir(), &Request::Stats)
            .map_err(|why| fail(why.unwrap_or_else(|| NOT_RUNNING.into())))?;
        let figures: stats::Figures = serde_json::from_str(&said)
            .map_err(|error| fail(format!("the keeper's figures: {error}")))?;
        println!("{}", stats::event(id, &figures).map_err(|error| fail(error.to_string()))?);
        Ok(())
    }

    fn list(&self, format: ListFormat, quiet: bool) -> Result<(), Fail> {
        let listing =
            state::list(&self.root, self.root_given, running, |state| self.frozen(&state.id))?;
        for problem in &listing.problems {
            eprintln!("{problem}");
        }
        if quiet {
            for container in &listing.containers {
                println!("{}", container.id);
            }
            return Ok(());
        }
        match format {
            ListFormat::Table => print!("{}", state::table(&listing.containers)),
            ListFormat::Json => print!("{}", state::list_json(&listing.containers)?),
        }
        Ok(())
    }

    /// `checkpoint`: the keeper writes the container to the image folder,
    /// which this makes and opens, as runc has CRIU write it, and unless
    /// `--leave-running` or `--pre-dump` stops it; the container is then
    /// deleted, as runc destroys a checkpointed container.
    fn checkpoint(&self, options: &cli::Checkpoint) -> Result<(), Fail> {
        let container = Container::new(&self.root, &options.id)?;
        let lock = container.lock()?;
        let state = container.read()?;
        let status = self.shown(&state).status;
        if !matches!(status, Status::Running | Status::Paused) {
            return Err(fail(format!("Container cannot be checkpointed in {status} state")));
        }
        let image = make_folder(&options.image.image_path)?;
        let work = make_folder(&options.image.work_path)?;
        let parent = match &options.parent_path {
            None => None,
            Some(path) if !image::is_sibling(path) => {
                return Err(fail(format!(
                    "--parent-path {path}: it must be ../NAME, a folder beside --image-path"
                )));
            }
            Some(path) => {
                let real = Path::new(&options.image.image_path).join(path);
                let opened = Dir::open(&real.to_string_lossy()).map_err(|error| {
                    fail(format!(
                        "invalid --parent-path: {}: {}",
                        real.display(),
                        strip_os_error(&error)
                    ))
                })?;
                let chain = image_chain(&real.to_string_lossy())?;
                image::check_chain(&image, &chain)
                    .map_err(|why| fail(format!("--parent-path {path}: {why}")))?;
                Some(opened)
            }
        };
        let request = CheckpointRequest {
            options: image::Options {
                leave_running: options.leave_running,
                tcp_established: options.image.tcp_established,
                file_locks: options.image.file_locks,
                pre_dump: options.pre_dump,
            },
            parent: options.parent_path.clone(),
        };
        let mut fds = vec![image.as_fd(), work.as_fd()];
        fds.extend(parent.as_ref().map(AsFd::as_fd));
        keeper::checkpoint(container.dir(), &request, &fds)
            .map_err(|why| fail(why.unwrap_or_else(|| NOT_RUNNING.into())))?;
        if options.leave_running || options.pre_dump {
            return Ok(());
        }
        drop(lock);
        self.delete(&options.id, true)
    }

    /// `restore`: builds the container from the bundle as `create` does,
    /// and has the keeper make its processes again from the image. With
    /// `--detach` it returns once they run; without, it waits for process
    /// 1 as `run` does, and deletes the container after it.
    fn restore(&self, options: &cli::Restore) -> Result<i32, Fail> {
        // The image is read before anything is made: one that cannot be
        // read refuses the restore at once.
        let chain = image_chain(&options.image.image_path)?;
        let work = make_folder(&options.image.work_path)?;
        if !options.detach {
            sysapi::signal::block(&PASSED_ON).map_err(|e| failed("its signals", &e))?;
            sysapi::process::become_subreaper().map_err(|e| failed("adopting process 1", &e))?;
        }
        let building = Building {
            id: &options.id,
            bundle: options.bundle.as_deref(),
            pid_file: options.pid_file.as_deref(),
            console_socket: options.console_socket.as_deref(),
            detached: options.detach,
        };
        let pid = self.make(&building, Birth::Restored { options, chain: &chain, work: &work })?;
        if options.detach {
            return Ok(0);
        }
        let code = wait_passing_on(pid);
        let _ = sysapi::signal::unblock(&PASSED_ON);
        self.delete(&options.id, true)?;
        code
    }

    /// `run`: `create`, `start`, a wait for process 1 with the signals
    /// passed on, and `delete`: process 1's exit status.
    fn run_container(&self, options: &cli::Create) -> Result<i32, Fail> {
        sysapi::signal::block(&PASSED_ON).map_err(|e| failed("its signals", &e))?;
        sysapi::process::become_subreaper().map_err(|e| failed("adopting process 1", &e))?;
        let pid = self.create(options, false)?;
        if let Err(failure) = self.start(&options.id) {
            let _ = self.delete(&options.id, true);
            return Err(failure);
        }
        let code = wait_passing_on(pid);
        let _ = sysapi::signal::unblock(&PASSED_ON);
        self.delete(&options.id, true)?;
        code
    }
}

/// What `build` takes of `create`'s and `restore`'s options.
struct Building<'a> {
    id: &'a str,
    bundle: Option<&'a str>,
    pid_file: Option<&'a str>,
    console_socket: Option<&'a str>,
    /// Whether Hull returns before the container ends: `create`, and
    /// `restore --detach`.
    detached: bool,
}

/// How the process 1 of a container `build` builds comes to be.
#[derive(Clone, Copy)]
enum Birth<'a> {
    /// The keeper makes it from `config.json`'s process, to run at
    /// `start`, with this process's descriptors 3 and on up to
    /// `--preserve-fds` (`create`).
    Made { preserve_fds: u32 },
    /// The keeper makes the container's processes again from the image
    /// whose folder is the first of `chain`, its parents' after it
    /// (`restore`).
    Restored { options: &'a cli::Restore, chain: &'a [Dir], work: &'a Dir },
}

/// Makes the folder `path` for the person alone, as runc makes CRIU's,
/// if it is not there, and opens it.
fn make_folder(path: &str) -> Result<Dir, Fail> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| failed(path, &error))?;
    Dir::open(path).map_err(|error| failed(path, &error))
}

/// The folders of the image at `path` and of each parent image it names,
/// nearest first: each parent's path is relative to its child's folder,
/// as `--parent-path` gives it. The keeper reads and checks them whole.
fn image_chain(path: &str) -> Result<Vec<Dir>, Fail> {
    let opened = |path: &Path| {
        let text = path.to_string_lossy();
        Dir::open(&text).map_err(|error| failed(&text, &error))
    };
    let mut at = PathBuf::from(path);
    let mut chain = vec![opened(&at)?];
    while let Some(dir) = chain.last() {
        let header =
            image::read_header(dir).map_err(|why| fail(format!("{}: {why}", at.display())))?;
        let Some(parent) = header.parent else { break };
        if chain.len() > image::CHAIN_MAX {
            return Err(fail(format!(
                "{path}: the image's parent images go on past {}",
                image::CHAIN_MAX
            )));
        }
        at = at.join(parent);
        let dir = Dir::open(&at.to_string_lossy()).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                // An incremental image moved without its parent, as an
                // export of a checkpoint taken --with-previous is.
                fail(format!(
                    "{}: the image is incremental and its parent image is not there: restore it \
                     with its parent beside it (Podman: --import-previous)",
                    at.display()
                ))
            } else {
                failed(&at.to_string_lossy(), &error)
            }
        })?;
        chain.push(dir);
    }
    Ok(chain)
}

/// Refuses CPUs and memory nodes the machine does not have, in Docker's
/// words. The machine is read only when the limits name some.
fn check_sets(limits: &plan::Limits) -> Result<(), Fail> {
    let (cpus, mems) = (limits.cpu.cpus.as_ref(), limits.cpu.mems.as_ref());
    if cpus.is_none() && mems.is_none() {
        return Ok(());
    }
    let machine = Machine::read().map_err(|error| failed("the machine's CPUs", &error))?;
    machine.check(cpus, mems).map_err(fail)
}

/// Whether a container's process 1 lives, as `state` and `list` show it:
/// for a created container, whether the keeper that holds it does.
fn running(state: &State) -> bool {
    match state.status {
        Status::Created => ending::lives(state.keeper.into(), state.keeper_started),
        Status::Running => ending::lives(state.pid.into(), state.pid_started),
        Status::Creating | Status::Stopped | Status::Paused => false,
    }
}

/// The person's own user and group, for a container with no user
/// namespace and for `spec --rootless`, and this process's number, which
/// `/proc/self` in a namespace's path names.
pub(super) fn own_ids() -> Ids {
    Ids {
        uid: sysapi::process::uid(),
        gid: sysapi::process::gid(),
        pid: u64::from(std::process::id()),
    }
}

/// Checks the bind sources of a container Hull makes as root for an
/// administrator ([`layout::check_root_binds`], ADR 1156): at every
/// create, which each start of a Podman container is, so that a source
/// another account changed since the last is refused. A root container
/// that names no asker, as a container service without an account, runs
/// in Spark's view, which bounds what any of its binds reaches.
fn check_root_binds(plan: &Plan, look: &dyn Look) -> Result<(), Fail> {
    if own_ids().uid != 0 {
        return Ok(());
    }
    let Some(asker) = plan.annotations.get(layout::ASKER) else { return Ok(()) };
    let uid = util::user_id(asker)
        .ok_or_else(|| fail(format!("the container was made for {asker}, who has no account")))?;
    let home = util::user_home(uid);
    let sources = layout::checked_binds(plan).unwrap_or_default();
    layout::check_root_binds(sources, uid, home.as_deref(), look).map_err(fail)
}

/// `what: error`, as a failure.
fn failed(what: &str, error: &io::Error) -> Fail {
    fail(format!("{what}: {}", strip_os_error(error)))
}

/// The slot of a descriptor's capability.
fn slot_of_fd(fd: &impl AsFd) -> u32 {
    sysapi::kernel::slot_of(fd)
}

/// `--bundle`, or the folder Hull runs in, absolute and cleaned.
fn bundle_path(bundle: Option<&str>) -> Result<String, Fail> {
    let cwd = std::env::current_dir().map_err(|error| failed(".", &error))?;
    let joined = match bundle {
        Some(bundle) => cwd.join(bundle),
        None => cwd,
    };
    Ok(clean(&joined.to_string_lossy()))
}

/// `root.path`, absolute: relative to the bundle when it is relative.
fn rootfs_path(root: &str, bundle: &str) -> String {
    if root.starts_with('/') { clean(root) } else { clean(&format!("{bundle}/{root}")) }
}

/// Refuses a terminal and a console socket that do not go together, as
/// runc's `checkTerminal` does and in its words: a process that is left
/// running needs a socket to send its terminal to, and only such a one
/// takes a socket. `create` is always left running.
fn check_console(terminal: bool, socket: Option<&str>, detached: bool) -> Result<(), Fail> {
    match (terminal, socket) {
        (true, None) if detached => Err(fail(
            "cannot allocate tty if runc will detach without setting console socket".into(),
        )),
        (true, Some(_)) if detached => Ok(()),
        (_, Some(_)) => {
            Err(fail("cannot use console socket if runc will not detach or allocate tty".into()))
        }
        (_, None) => Ok(()),
    }
}

/// The plan of the `config.json` the container was made from.
fn read_plan(container: &Container) -> Result<Plan, Fail> {
    let path = container.dir().join(CONFIG);
    let text = fs::read(&path).map_err(|error| failed(&path.to_string_lossy(), &error))?;
    plan::from_json(&text, own_ids()).map_err(|error| fail(error.to_string()))
}

/// Writes a file of the state folder, for the person alone.
fn write_file(path: &Path, text: &str) -> Result<(), Fail> {
    util::replace_whole(path, text, 0o600).map_err(|error| failed(&path.to_string_lossy(), &error))
}

/// The person's domain, as this process's `/processes/N/status` names it,
/// with the container's below it: what `state.json` records.
fn domain_path(root: &str, id: &str) -> String {
    let path = format!("/processes/{}/status", std::process::id());
    let status = fs::read_to_string(path).unwrap_or_default();
    let own = status.lines().find_map(|line| line.strip_prefix("domain: "));
    let name = assemble::domain_name(root, id);
    own.map_or_else(|| name.clone(), |own| format!("{own}/{name}"))
}

/// What `create` opens for the keeper and linuxd.
struct Opened {
    fuse: File,
    hull: File,
    linuxd: File,
    null: File,
    log: File,
}

impl Opened {
    fn open(dir: &Path) -> Result<Opened, Fail> {
        let open = |path: &str, write: bool| {
            OpenOptions::new().read(true).write(write).open(path).map_err(|e| failed(path, &e))
        };
        let log = dir.join(KEEPER_LOG);
        Ok(Opened {
            fuse: open(FUSE, true)?,
            hull: open(assemble::HULL, false)?,
            linuxd: open(assemble::LINUXD, false)?,
            null: open(NULL, true)?,
            log: OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&log)
                .map_err(|error| failed(&log.to_string_lossy(), &error))?,
        })
    }
}

/// Sends the terminal's leader over the console socket, as runc does:
/// the terminal's path as the message, the leader as its one descriptor.
/// hull-monitor's socket keeps records' bounds (`SOCK_SEQPACKET`, ADR
/// 0636); conmon's is a stream, which is tried next.
fn send_console(path: &str, master: &OwnedFd, name: &Path) -> Result<(), Fail> {
    let connected = |kind| {
        let socket = Socket::new(Domain::UNIX, kind, None)?;
        unix::connect(&socket, Path::new(path)).map(|()| UnixStream::from(OwnedFd::from(socket)))
    };
    let stream =
        connected(Type::SEQPACKET).or_else(|_| connected(Type::STREAM)).map_err(|why| {
            let why = strip_os_error(&why);
            fail(format!("{path}: cannot connect to the console socket: {why}"))
        })?;
    sysapi::net::send_with_fds(&stream, name.as_os_str().as_bytes(), &[master.as_fd()])
        .map_err(|error| failed(path, &error))
}

/// Waits for process 1, `number`, passing on the signals of
/// [`PASSED_ON`], which the caller has blocked: its exit status, or 128
/// and the signal that ended it. Process 1 is the keeper's child, which
/// the keeper never waits for: this process, the subreaper of what it
/// starts, adopts it when the keeper ends after it, and reaps the keeper
/// and linuxd on the way.
fn wait_passing_on(number: u64) -> Result<i32, Fail> {
    let pid = libc::pid_t::try_from(number).map_err(|_| fail(format!("process {number}")))?;
    exec::pass_on(pid, None, None);
    loop {
        let (ended, status) =
            sysapi::process::wait_any().map_err(|error| failed("waiting", &error))?;
        if ended == pid {
            return Ok(exit_code(status));
        }
    }
}

/// Writes `--pid-file`, if it was given, with `pid`, as runc writes it.
fn write_pid_file(path: Option<&str>, pid: impl std::fmt::Display) -> Result<(), Fail> {
    let Some(path) = path else { return Ok(()) };
    util::replace_whole(Path::new(path), &pid.to_string(), 0o644)
        .map_err(|error| failed(path, &error))
}

/// A status as a shell gives it: the code, or 128 and the signal.
pub(super) fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// `exec`'s process: `--process`'s file, or `config.json`'s with the
/// command line's program, folder, environment, user and terminal.
fn exec_process_plan(base: &ProcessPlan, options: &cli::Exec) -> Result<ProcessPlan, Fail> {
    if let Some(path) = &options.process {
        let text = fs::read(path).map_err(|error| failed(path, &error))?;
        return plan::process_from_json(&text).map_err(|error| fail(error.to_string()));
    }
    if options.args.is_empty() {
        return Err(fail("exec needs a program to run".into()));
    }
    let mut process = base.clone();
    process.args.clone_from(&options.args);
    process.terminal = options.tty;
    if let Some(cwd) = &options.cwd {
        process.cwd.clone_from(cwd);
    }
    process.env.extend(options.env.iter().cloned());
    if let Some(user) = options.user {
        process.user.uid = user.uid;
        if let Some(gid) = user.gid {
            process.user.gid = gid;
        }
    }
    Ok(process)
}

/// `update --resources`: the file, the standard input for `-`, or none.
fn resources_of(path: Option<&str>) -> Result<Resources, Fail> {
    let text = match path {
        None => return Ok(Resources::default()),
        Some("-") => {
            let mut text = Vec::new();
            io::stdin().read_to_end(&mut text).map_err(|error| failed("-", &error))?;
            text
        }
        Some(path) => fs::read(path).map_err(|error| failed(path, &error))?,
    };
    serde_json::from_slice(&text).map_err(|error| fail(format!("the resources: {error}")))
}

/// `update`'s flags over the file's resources: a flag wins.
fn apply_flags(resources: &mut Resources, options: &cli::Update) {
    if let Some(memory) = options.memory {
        resources.memory.get_or_insert_with(Memory::default).limit = Some(memory);
    }
    if let Some(limit) = options.pids_limit {
        resources.pids.get_or_insert_with(Pids::default).limit = Some(limit);
    }
    if let Some(shares) = options.cpu_share {
        resources.cpu.get_or_insert_with(Cpu::default).shares = Some(shares);
    }
    if let Some(weight) = options.blkio_weight {
        resources.block_io.get_or_insert_with(BlockIo::default).weight = Some(weight);
    }
    if let Some(quota) = options.cpu_quota {
        resources.cpu.get_or_insert_with(Cpu::default).quota = Some(quota);
    }
    if let Some(period) = options.cpu_period {
        resources.cpu.get_or_insert_with(Cpu::default).period = Some(period);
    }
    if let Some(burst) = options.cpu_burst {
        resources.cpu.get_or_insert_with(Cpu::default).burst = Some(burst);
    }
    if let Some(idle) = options.cpu_idle {
        resources.cpu.get_or_insert_with(Cpu::default).idle = Some(idle);
    }
    if let Some(cpus) = &options.cpuset_cpus {
        resources.cpu.get_or_insert_with(Cpu::default).cpus = Some(cpus.clone());
    }
    if let Some(mems) = &options.cpuset_mems {
        resources.cpu.get_or_insert_with(Cpu::default).mems = Some(mems.clone());
    }
}

/// `image unpack`: prints the top layer's chain id, which names the
/// read-only snapshot a bundle's root filesystem is made from.
#[cfg(target_os = "radix")]
fn image_unpack(layout: &str, directory: &str) -> Result<i32, Fail> {
    let unpacked = super::image::unpack(&super::image::store::Radix, layout, Path::new(directory))
        .map_err(|error| fail(error.to_string()))?;
    println!("{}", unpacked.top());
    Ok(0)
}

#[cfg(not(target_os = "radix"))]
fn image_unpack(_layout: &str, _directory: &str) -> Result<i32, Fail> {
    Err(fail("hull image unpack makes Btrfs snapshots, which only Dukovo has".into()))
}

/// `layer`: what containers/storage's driver asks of the layers it keeps.
/// `apply` prints the number of bytes it unpacked.
#[cfg(target_os = "radix")]
fn layer(command: &LayerCommand) -> Result<i32, Fail> {
    use super::image::{self, store::Radix};
    let failed = |error: image::Error| fail(error.to_string());
    match command {
        LayerCommand::Create { directory, parent } => {
            image::layer::create(&Radix, Path::new(directory), parent.as_deref().map(Path::new))
        }
        LayerCommand::Apply { directory } => {
            image::layer::apply(&Radix, Path::new(directory), std::io::stdin().lock())
                .map(|size| println!("{size}"))
        }
        LayerCommand::Remove { directory } => image::remove_folder(&Radix, Path::new(directory)),
    }
    .map(|()| 0)
    .map_err(failed)
}

#[cfg(not(target_os = "radix"))]
fn layer(_command: &LayerCommand) -> Result<i32, Fail> {
    Err(fail("hull layer makes Btrfs subvolumes, which only Dukovo has".into()))
}

/// The person's files as the layout looks at them: the root filesystem
/// below its folder, the rest from the person's root.
struct Disk {
    rootfs: PathBuf,
    /// The bind sources found to have no link on the way
    /// ([`layout::checked_binds`]), which are not followed again.
    checked: Vec<String>,
}

impl Disk {
    fn path(&self, source: &Source) -> Option<PathBuf> {
        match source {
            Source::Rootfs(path) if path.is_empty() => Some(self.rootfs.clone()),
            Source::Rootfs(path) => Some(self.rootfs.join(path)),
            Source::Person(path) => Some(PathBuf::from(path)),
            Source::Within { folder, path } => Some(Path::new(folder).join(path)),
            _ => None,
        }
    }
}

/// `path` with the links in it followed, as far as it is there.
fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real(parent).join(name),
        _ => path.to_path_buf(),
    })
}

/// What is at `path`, not following a link at its end.
fn kind_at(path: &Path) -> Option<Kind> {
    let kind = fs::symlink_metadata(path).ok()?.file_type();
    Some(if kind.is_dir() {
        Kind::Folder
    } else if kind.is_file() {
        Kind::File
    } else if kind.is_symlink() {
        Kind::Link(fs::read_link(path).ok()?.to_string_lossy().into_owned())
    } else if kind.is_char_device() || kind.is_block_device() {
        Kind::Device
    } else {
        Kind::Other
    })
}

impl Look for Disk {
    fn list(&self, source: &Source) -> Result<Vec<Entry>, String> {
        let path = self.path(source).ok_or_else(|| format!("{source:?} is no folder"))?;
        let cannot = |error: io::Error| format!("{}: {}", path.display(), strip_os_error(&error));
        let mut entries = Vec::new();
        for entry in fs::read_dir(&path).map_err(cannot)? {
            let entry = entry.map_err(cannot)?;
            if let Some(kind) = kind_at(&entry.path()) {
                let name = entry.file_name().to_string_lossy().into_owned();
                entries.push(Entry { name, kind });
            }
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    fn kind(&self, source: &Source) -> Option<Kind> {
        kind_at(&self.path(source)?)
    }

    fn is_device(&self, source: &Source, kind: DeviceKind, major: u32, minor: u32) -> bool {
        let Some(status) = self.path(source).and_then(|path| fs::symlink_metadata(path).ok())
        else {
            return false;
        };
        let same = match kind {
            DeviceKind::Character => status.file_type().is_char_device(),
            DeviceKind::Block => status.file_type().is_block_device(),
            DeviceKind::Fifo => false,
        };
        same && status.rdev() == libc::makedev(major, minor)
    }

    fn follow(&self, path: &str) -> String {
        if self.checked.iter().any(|checked| checked == path) {
            return path.to_string();
        }
        fs::canonicalize(path)
            .map_or_else(|_| path.to_string(), |real| real.to_string_lossy().into_owned())
    }

    fn step(&self, path: &str) -> Option<layout::Step> {
        let status = fs::symlink_metadata(path).ok()?;
        Some(layout::Step {
            owner: status.uid(),
            mode: status.mode() & 0o7777,
            link: status.file_type().is_symlink(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hull::cli::ExecUser;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hull-commands-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn checkpoint_help_exits_0_as_podman_asks_whether_hull_checkpoints() {
        for verb in ["checkpoint", "restore"] {
            let line = [verb, "--help"].map(std::ffi::OsString::from).to_vec();
            assert_eq!(main(&mut crate::args::Args::new("hull", line)).unwrap(), 0, "{verb}");
        }
    }

    #[test]
    fn the_log_is_runcs_logrus_lines() {
        let time = "2026-12-01T00:00:00Z";
        let json = log_line(LogFormat::Json, "error", "container does not exist", time);
        let object: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(object["level"], "error");
        assert_eq!(object["msg"], "container does not exist");
        assert_eq!(object["time"], time);
        assert!(json.ends_with('\n'));
        let text = log_line(LogFormat::Text, "warning", "a \"b\"", time);
        assert_eq!(text, format!("time=\"{time}\" level=warning msg=\"a \\\"b\\\"\"\n"));
    }

    #[test]
    fn a_terminal_left_running_needs_a_console_socket_and_a_socket_needs_one() {
        assert!(check_console(false, None, true).is_ok());
        assert!(check_console(false, None, false).is_ok());
        assert!(check_console(true, Some("/s"), true).is_ok());
        // A process that is waited for has its terminal copied to.
        assert!(check_console(true, None, false).is_ok());
        let detached = check_console(true, None, true).unwrap_err().message;
        assert_eq!(
            detached,
            "cannot allocate tty if runc will detach without setting console socket"
        );
        let socket = "cannot use console socket if runc will not detach or allocate tty";
        for (terminal, detached) in [(false, true), (true, false), (false, false)] {
            let refused = check_console(terminal, Some("/s"), detached).unwrap_err().message;
            assert_eq!(refused, socket, "terminal {terminal}, detached {detached}");
        }
    }

    #[test]
    fn the_root_filesystem_is_relative_to_the_bundle() {
        assert_eq!(rootfs_path("rootfs", "/home/a/b"), "/home/a/b/rootfs");
        assert_eq!(rootfs_path("/srv/root/", "/home/a/b"), "/srv/root");
        assert_eq!(rootfs_path("../x", "/home/a/b"), "/home/a/x");
    }

    #[test]
    fn an_exec_takes_the_containers_process_with_the_command_lines_changes() {
        let base = ProcessPlan {
            terminal: true,
            args: vec!["sh".into()],
            env: vec!["PATH=/bin".into()],
            cwd: "/".into(),
            user: crate::hull::config::User { uid: 0, gid: 7, ..Default::default() },
            capabilities: None,
            rlimits: Vec::new(),
            no_new_privileges: true,
            oom_score_adj: None,
        };
        let options = cli::Exec {
            args: vec!["true".into()],
            env: vec!["A=b".into()],
            cwd: Some("/work".into()),
            user: Some(ExecUser { uid: 33, gid: None }),
            ..cli::Exec::default()
        };
        let process = exec_process_plan(&base, &options).unwrap();
        assert_eq!(process.args, ["true"]);
        assert_eq!(process.env, ["PATH=/bin", "A=b"]);
        assert_eq!((process.cwd.as_str(), process.user.uid, process.user.gid), ("/work", 33, 7));
        assert!(!process.terminal && process.no_new_privileges);
        let none = cli::Exec::default();
        assert_eq!(
            exec_process_plan(&base, &none).unwrap_err().message,
            "exec needs a program to run"
        );
        let dir = folder("process");
        let file = dir.join("process.json");
        fs::write(&file, r#"{"args": ["id"], "cwd": "/", "user": {"uid": 5}}"#).unwrap();
        let given =
            cli::Exec { process: Some(file.to_string_lossy().into()), ..cli::Exec::default() };
        let process = exec_process_plan(&base, &given).unwrap();
        assert_eq!((process.args[0].as_str(), process.user.uid), ("id", 5));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn updates_flags_win_over_the_file() {
        let mut resources: Resources =
            serde_json::from_str(r#"{"memory": {"limit": 1}, "pids": {"limit": 4}}"#).unwrap();
        let options = cli::Update {
            memory: Some(1 << 26),
            cpu_share: Some(2048),
            blkio_weight: Some(500),
            ..cli::Update::default()
        };
        apply_flags(&mut resources, &options);
        let limits = plan::limits(&resources, &mut Vec::new()).unwrap();
        assert_eq!(limits.memory_pages, Some(16384));
        assert_eq!(limits.threads, Some(4));
        assert!(limits.cpu_weight.is_some() && limits.io.weight.is_some());
    }

    #[test]
    fn the_cpu_flags_set_the_resources_cpu_and_win_over_the_file() {
        let mut resources: Resources =
            serde_json::from_str(r#"{"cpu": {"quota": 1000, "idle": 0}}"#).unwrap();
        let options = cli::Update {
            cpu_quota: Some(-1),
            cpu_period: Some(50_000),
            cpu_burst: Some(7),
            cpu_idle: Some(1),
            cpuset_cpus: Some("0-1".into()),
            cpuset_mems: Some("0".into()),
            ..cli::Update::default()
        };
        apply_flags(&mut resources, &options);
        let cpu = plan::limits(&resources, &mut Vec::new()).unwrap().cpu;
        assert_eq!(cpu.quota_ns, Some(u64::MAX));
        assert_eq!(
            (cpu.period_ns, cpu.burst_ns, cpu.idle),
            (Some(50_000_000), Some(7000), Some(true))
        );
        assert_eq!(cpu.cpus.unwrap().text, "0-1");
        assert_eq!(cpu.mems.unwrap().list.nodes_word(), 1);
    }

    #[test]
    fn the_resources_json_on_the_standard_input_has_the_cpu_fields_too() {
        let text = r#"{"cpu": {"quota": 50000, "period": 100000, "cpus": "1,3", "idle": 1}}"#;
        let resources: Resources = serde_json::from_str(text).unwrap();
        let cpu = plan::limits(&resources, &mut Vec::new()).unwrap().cpu;
        assert_eq!((cpu.quota_ns, cpu.period_ns), (Some(50_000_000), Some(100_000_000)));
        assert_eq!(cpu.cpus.unwrap().list.to_string(), "1,3");
        assert_eq!(cpu.idle, Some(true));
    }

    #[test]
    fn a_status_is_the_code_or_128_and_the_signal() {
        assert_eq!(exit_code(ExitStatus::from_raw(3 << 8)), 3);
        assert_eq!(exit_code(ExitStatus::from_raw(libc::SIGKILL)), 128 + 9);
    }

    #[test]
    fn the_disk_lists_the_root_filesystem_and_the_persons_files() {
        let dir = folder("disk");
        let rootfs = dir.join("rootfs");
        fs::create_dir_all(rootfs.join("etc")).unwrap();
        fs::write(rootfs.join("etc/hosts"), "").unwrap();
        std::os::unix::fs::symlink("/proc/self/fd", rootfs.join("fd")).unwrap();
        let disk = Disk { rootfs: rootfs.clone(), checked: Vec::new() };
        let root = disk.list(&Source::Rootfs(String::new())).unwrap();
        assert_eq!(
            root,
            [
                Entry { name: "etc".into(), kind: Kind::Folder },
                Entry { name: "fd".into(), kind: Kind::Link("/proc/self/fd".into()) },
            ]
        );
        assert_eq!(disk.kind(&Source::Rootfs("etc/hosts".into())), Some(Kind::File));
        assert_eq!(disk.kind(&Source::Rootfs("nope".into())), None);
        let person = Source::Person(rootfs.join("etc").to_string_lossy().into_owned());
        assert_eq!(disk.list(&person).unwrap().len(), 1);
        let within = |path: &str| Source::Within {
            folder: rootfs.to_string_lossy().into_owned(),
            path: path.into(),
        };
        assert_eq!(disk.list(&within("etc")).unwrap().len(), 1);
        assert_eq!(disk.kind(&within("etc/hosts")), Some(Kind::File));
        // A checked source stays the path it was checked as.
        let link = dir.join("link").to_string_lossy().into_owned();
        std::os::unix::fs::symlink(&rootfs, &link).unwrap();
        assert_eq!(disk.follow(&link), fs::canonicalize(&rootfs).unwrap().to_string_lossy());
        let disk = Disk { rootfs: rootfs.clone(), checked: vec![link.clone()] };
        assert_eq!(disk.follow(&link), link);
        assert_eq!(disk.kind(&Source::Memory { size: 0 }), None);
        assert!(disk.list(&Source::Rootfs("nope".into())).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn kill_all_of_a_stopped_container_is_done_and_kill_is_refused() {
        let root = folder("kill");
        let context = Context {
            root: root.clone(),
            root_given: true,
            log: Log { file: None, format: LogFormat::Text },
            systemd_cgroup: false,
        };
        let container = Container::new(&root, "web").unwrap();
        container.create().unwrap();
        let state: State = serde_json::from_value(serde_json::json!({
            "ociVersion": "1.3.0", "id": "web", "pid": 0, "status": "stopped",
            "bundle": "/b", "rootfs": "/b/rootfs", "created": "2026-12-01T00:00:00Z",
            "owner": "alice", "keeper": 0, "domain": "web", "configDigest": "sha256:00"
        }))
        .unwrap();
        container.write(&container.lock().unwrap(), &state).unwrap();
        assert!(context.kill("web", true, libc::SIGKILL).is_ok());
        let refused = context.kill("web", false, libc::SIGTERM).unwrap_err();
        assert_eq!(refused.message, NOT_RUNNING);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn running_asks_the_keeper_for_a_created_container_and_process_1_after() {
        let mut state: State = serde_json::from_value(serde_json::json!({
            "ociVersion": "1.3.0", "id": "web", "pid": 0, "status": "creating",
            "bundle": "/b", "rootfs": "/b/rootfs", "created": "2026-12-01T00:00:00Z",
            "owner": "alice", "keeper": 0, "domain": "web", "configDigest": "sha256:00"
        }))
        .unwrap();
        // No process 0 lives, and on the host the kernel answers nothing.
        for status in [Status::Creating, Status::Created, Status::Running, Status::Stopped] {
            state.status = status;
            assert!(!running(&state));
        }
    }
}
