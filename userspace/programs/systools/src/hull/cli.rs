// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull`'s command line (ADR 0635): runc's global options and each
//! command's options, read into a typed [`Invocation`].
//!
//! Hull takes the options runc takes where Podman and conmon read them,
//! so that a runtime name in `containers.conf` is all Podman needs. An
//! option or command Hull does not have fails with the usage lines, as
//! the other tools do. `checkpoint` and `restore` take runc's options as
//! Podman and conmon pass them; those Dukovo has no use for are taken and
//! do nothing, and those Hull cannot honor ([`REFUSED_OPTIONS`]) come back
//! as [`Command::Refused`] with a sentence that says why. `checkpoint
//! --help` prints the usage lines and succeeds, which is how Podman learns
//! that a runtime checkpoints.
//! `--systemd-cgroup` is read and flagged in [`Global::systemd_cgroup`]
//! for the caller to log that it is ignored: a domain has no systemd
//! slice.
//!
//! An option's value is not checked here beyond its type; the caller
//! finds that a bundle is missing or an ID is taken. `exec` ends its
//! options at the container's ID, so that the program's own options after
//! it are the program's; the other commands take options anywhere.

use std::ffi::OsStr;

use super::network::{self, Unpublish};
use super::plan::Publish;
use crate::args::{Arg, Args};
use crate::util::{Fail, usage};

/// The usage lines every failure of the command line ends with.
pub const USAGE: &str = "Usage: hull [--root DIR] [--log FILE] [--log-format text|json] [--debug]
            [--systemd-cgroup] [--rootless true|false|auto] COMMAND
       hull --version
  create [--bundle DIR] [--pid-file FILE] [--console-socket SOCK] [--no-pivot]
         [--no-new-keyring] [--preserve-fds N] ID
  start ID
  state ID
  kill [--all] ID [SIGNAL]
  delete [--force] ID
  exec [--process FILE | ARGS...] [--detach] [--pid-file FILE]
       [--console-socket SOCK] [--tty] [--cwd DIR] [--env K=V]
       [--user UID[:GID]] [--preserve-fds N] ID
  pause ID
  resume ID
  ps [--format table|json|figures] ID
  features
  update [--resources FILE | --memory N --pids-limit N --cpu-share N
         --blkio-weight N --cpu-quota N --cpu-period N --cpu-burst N
         --cpu-idle 0|1 --cpuset-cpus LIST --cpuset-mems LIST] ID
  list [--format table|json] [--quiet]
  spec [--rootless] [--bundle DIR]
  run [create's options] ID
  events --stats [--interval DURATION] ID
  checkpoint [--image-path DIR] [--work-path DIR] [--parent-path DIR]
             [--leave-running] [--pre-dump] [--tcp-established] [--file-locks]
             [--manage-cgroups-mode MODE] [--auto-dedup] [--tcp-skip-in-flight] ID
  restore [--image-path DIR] [--work-path DIR] [--bundle DIR] [--detach]
          [--pid-file FILE] [--console-socket SOCK] [--tcp-established]
          [--file-locks] [--frozen] [--manage-cgroups-mode MODE] [--auto-dedup]
          [--no-subreaper] [--no-pivot] [--no-new-keyring] [--lsm-profile P]
          [--lsm-mount-context C] ID
  image unpack LAYOUT[:TAG] DIR
  image flaws IMAGE|FOLDER [--json] [--refresh|--kept] [--osv FILE] [--service NAME]
  layer create DIR [--parent PARENT]
  layer apply DIR
  layer remove DIR
  network create NAME [--subnet CIDR] [--subnet6 PREFIX]
  network remove NAME
  network list
  network inspect NAME
  network connect NAME ID [--ip ADDR]
  network disconnect NAME ID
  network publish ID HOST:CONTAINER[/PROTO]
  network publish ID [ADDRESS:]HOST CONTAINER[/PROTO]
  network unpublish ID [ADDRESS:]HOST[/PROTO]";

/// Why `events` without `--stats` fails.
pub const STATS_ONLY: &str = "Hull gives a container's statistics only: use events --stats";

/// runc's options of `checkpoint` and `restore` that Hull refuses: each
/// option, the commands runc has it on, and the sentence that says why.
pub const REFUSED_OPTIONS: [(&str, &[&str], &str); 7] = [
    (
        "ext-unix-sk",
        &["checkpoint", "restore"],
        "--ext-unix-sk: a Unix socket connected outside the container cannot be made again at \
         a restore, so Hull carries none; process 1's standard descriptors come from the new \
         runtime without it.",
    ),
    (
        "shell-job",
        &["checkpoint", "restore"],
        "--shell-job: a container's terminal and session are its own, never a shell's, so \
         there is no shell job to carry.",
    ),
    (
        "lazy-pages",
        &["checkpoint", "restore"],
        "--lazy-pages: Hull writes every page to the image, and no page server hands pages to \
         a restore later.",
    ),
    (
        "page-server",
        &["checkpoint"],
        "--page-server: Hull writes the pages to the image folder alone, as it has no page \
         server to send them to.",
    ),
    (
        "status-fd",
        &["checkpoint"],
        "--status-fd: CRIU writes to it when its lazy pages are ready to be served, and Hull \
         serves no pages lazily.",
    ),
    (
        "empty-ns",
        &["checkpoint", "restore"],
        "--empty-ns: Hull makes each of the container's namespaces from the bundle and the \
         image, and leaves none empty for a hook to fill.",
    ),
    (
        "tcp-close",
        &["restore"],
        "--tcp-close: Hull makes each established TCP connection again, with \
         --tcp-established, or refuses the image; it cannot restore one closed.",
    ),
];

/// The modes of runc's `--manage-cgroups-mode`, which Hull takes and does
/// nothing with, as a resource domain has no cgroup files to manage.
const CGROUP_MODES: [&str; 4] = ["soft", "full", "strict", "ignore"];

/// A command line.
#[derive(Debug, PartialEq, Eq)]
pub struct Invocation {
    /// The options before the command.
    pub global: Global,
    /// The command and its options.
    pub command: Command,
}

/// `--log-format`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// Plain lines.
    Text,
    /// One JSON object for each line.
    Json,
}

/// `--rootless`, runc's switch for ignoring cgroup permission errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rootless {
    /// `auto`: from who runs Hull.
    Auto,
    /// `true`.
    Yes,
    /// `false`.
    No,
}

/// The options before the command.
#[derive(Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // runc's own switches
pub struct Global {
    /// `--root`: where the state folders are. `None` is the default for
    /// the person, which `state::default_root` gives.
    pub root: Option<String>,
    /// `--log`: where Hull's log goes. `None` is the standard error.
    pub log: Option<String>,
    /// `--log-format`.
    pub log_format: LogFormat,
    /// `--debug`.
    pub debug: bool,
    /// `--systemd-cgroup`, which is ignored: the caller says so in the
    /// log.
    pub systemd_cgroup: bool,
    /// `--rootless`.
    pub rootless: Rootless,
}

/// Whether `image flaws` fetches OSV's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetch {
    /// When the copy kept is a day old, or there is none.
    WhenOld,
    /// Always: `--refresh`.
    Always,
    /// Never: `--kept`, the copy kept whatever its age.
    Never,
}

/// What `image flaws` takes.
#[derive(Debug, PartialEq, Eq)]
pub struct ImageFlaws {
    /// `IMAGE|FOLDER`: a folder if it starts with `/`, `./` or `../`.
    pub target: String,
    /// `--json`.
    pub json: bool,
    /// `--refresh` or `--kept`.
    pub fetch: Fetch,
    /// `--osv`: OSV's zip to read, instead of the copy kept or fetched.
    pub osv: Option<String>,
    /// `--service`: the container service whose store holds the image.
    pub service: Option<String>,
}

/// What `create` and `run` take.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Create {
    /// `--bundle`: the folder with `config.json`. `None` is the current
    /// folder.
    pub bundle: Option<String>,
    /// `--pid-file`: where to write process 1's machine number.
    pub pid_file: Option<String>,
    /// `--console-socket`: the socket that receives the terminal's leader.
    pub console_socket: Option<String>,
    /// `--no-pivot`, taken and ignored: a view has no root to pivot.
    pub no_pivot: bool,
    /// `--no-new-keyring`, taken and ignored: Dukovo has no keyring to
    /// start anew.
    pub no_new_keyring: bool,
    /// `--preserve-fds`: how many descriptors after the three standard
    /// ones the container's process keeps.
    pub preserve_fds: u32,
    /// The container's ID.
    pub id: String,
}

/// What `checkpoint` and `restore` both take.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImageOptions {
    /// `--image-path`: the image folder, [`IMAGE_PATH`] if not given.
    pub image_path: String,
    /// `--work-path`: where the log and the stats file go, the image
    /// folder if not given.
    pub work_path: String,
    /// `--tcp-established`: established TCP connections are carried, which
    /// a checkpoint or a restore refuses otherwise, as CRIU does.
    pub tcp_established: bool,
    /// `--file-locks`: locks are carried, which are refused otherwise.
    pub file_locks: bool,
}

/// What `checkpoint` takes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Checkpoint {
    /// The container's ID.
    pub id: String,
    /// The image and work folders, and what the image may hold.
    pub image: ImageOptions,
    /// `--parent-path`: the pre-dump whose pages this image leaves out where
    /// they have not changed, relative to the image folder.
    pub parent_path: Option<String>,
    /// `--leave-running`: the container goes on after the checkpoint.
    pub leave_running: bool,
    /// `--pre-dump`: the memory alone, the container left running.
    pub pre_dump: bool,
}

/// What `restore` takes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Restore {
    /// The container's ID.
    pub id: String,
    /// The image and work folders, and what the restore may take of the
    /// image.
    pub image: ImageOptions,
    /// `--bundle`: the folder with `config.json`; `None` is the current
    /// folder.
    pub bundle: Option<String>,
    /// `--detach`: return once the container runs. Without it, `restore`
    /// waits for process 1 and deletes the container after it, as `run`
    /// does.
    pub detach: bool,
    /// `--pid-file`: where to write process 1's machine number.
    pub pid_file: Option<String>,
    /// `--console-socket`: the socket that receives the new terminal's
    /// leader.
    pub console_socket: Option<String>,
    /// `--frozen`, Dukovo's own: the container stays frozen and its network
    /// quiet, its network sockets made at `resume`.
    pub frozen: bool,
}

/// `--user UID[:GID]` of `exec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecUser {
    /// The user number inside the container.
    pub uid: u32,
    /// The group number, if given.
    pub gid: Option<u32>,
}

/// What `exec` takes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Exec {
    /// The container's ID.
    pub id: String,
    /// `--process`: a file with the process as `config.json`'s `process`.
    /// With it there are no `args`.
    pub process: Option<String>,
    /// The program and its arguments, when there is no `--process`.
    pub args: Vec<String>,
    /// `--detach`.
    pub detach: bool,
    /// `--pid-file`.
    pub pid_file: Option<String>,
    /// `--console-socket`.
    pub console_socket: Option<String>,
    /// `--tty`.
    pub tty: bool,
    /// `--cwd`.
    pub cwd: Option<String>,
    /// `--env`, each `NAME=value`, in the order given.
    pub env: Vec<String>,
    /// `--user`.
    pub user: Option<ExecUser>,
    /// `--preserve-fds`.
    pub preserve_fds: u32,
}

/// What `update` takes. The flags are limits to set on top of those the
/// `--resources` file gives; a flag wins over the file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Update {
    /// The container's ID.
    pub id: String,
    /// `--resources`: a file of `linux.resources` JSON, or `-` for the
    /// standard input.
    pub resources: Option<String>,
    /// `--memory`: the limit in bytes.
    pub memory: Option<i64>,
    /// `--pids-limit`.
    pub pids_limit: Option<i64>,
    /// `--cpu-share`: shares, as `cpu.shares`.
    pub cpu_share: Option<u64>,
    /// `--blkio-weight`: 10 to 1,000.
    pub blkio_weight: Option<u16>,
    /// `--cpu-quota`: microseconds of CPU time in a period, -1 for none.
    pub cpu_quota: Option<i64>,
    /// `--cpu-period`: the period in microseconds.
    pub cpu_period: Option<u64>,
    /// `--cpu-burst`: microseconds of unused quota kept for later periods.
    pub cpu_burst: Option<u64>,
    /// `--cpu-idle`: 1 for the idle class, 0 for the normal one.
    pub cpu_idle: Option<i64>,
    /// `--cpuset-cpus`: the CPUs, in Linux's list form.
    pub cpuset_cpus: Option<String>,
    /// `--cpuset-mems`: the memory nodes, in Linux's list form.
    pub cpuset_mems: Option<String>,
}

/// How `ps` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PsFormat {
    /// `ps -ef`'s table.
    Table,
    /// The machine's process numbers, as a list.
    Json,
    /// A line of tab-separated figures for each process, for the Podman
    /// port.
    Figures,
}

/// How `list` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFormat {
    /// A table with a header.
    Table,
    /// One line of JSON.
    Json,
}

/// What `hull network` does.
#[derive(Debug, PartialEq, Eq)]
pub enum NetworkCommand {
    /// `create`: a network with prefixes of its own, or the default's.
    Create {
        /// The network's name.
        name: String,
        /// `--subnet`: the IPv4 prefix.
        subnet: Option<String>,
        /// `--subnet6`: the IPv6 prefix.
        subnet6: Option<String>,
    },
    /// `remove`.
    Remove {
        /// The network's name.
        name: String,
    },
    /// `list`.
    List,
    /// `inspect`: the network and the containers on it.
    Inspect {
        /// The network's name.
        name: String,
    },
    /// `connect`: a container's space takes a place on the network.
    Connect {
        /// The network's name.
        name: String,
        /// The container's ID.
        id: String,
        /// `--ip`: the address to take, as text.
        ip: Option<String>,
    },
    /// `disconnect`: the space leaves the network.
    Disconnect {
        /// The network's name.
        name: String,
        /// The container's ID.
        id: String,
    },
    /// `publish`: the machine's port goes to the container's.
    Publish {
        /// The container's ID.
        id: String,
        /// The port.
        port: Publish,
    },
    /// `unpublish`.
    Unpublish {
        /// The container's ID.
        id: String,
        /// The machine's port.
        port: Unpublish,
    },
}

/// What `hull layer` does, for containers/storage's driver (ADR 0642).
#[derive(Debug, PartialEq, Eq)]
pub enum LayerCommand {
    /// `create`: a subvolume, empty or a snapshot of `parent`.
    Create {
        /// The subvolume to make.
        directory: String,
        /// `--parent`: the subvolume to snapshot.
        parent: Option<String>,
    },
    /// `apply`: unpacks the tar on the standard input.
    Apply {
        /// The subvolume to unpack into.
        directory: String,
    },
    /// `remove`.
    Remove {
        /// The subvolume to remove.
        directory: String,
    },
}

/// A command and its options.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// `help`, `--help`.
    Help,
    /// `--version`, `-v`: Hull's version and the specification's, as
    /// runc's are printed, which Podman shows in `podman info`.
    Version,
    /// `create`.
    Create(Create),
    /// `run`: create, start, and wait.
    Run(Create),
    /// `start`.
    Start {
        /// The container's ID.
        id: String,
    },
    /// `state`.
    State {
        /// The container's ID.
        id: String,
    },
    /// `kill`.
    Kill {
        /// `--all`: every process of the container's domain.
        all: bool,
        /// The container's ID.
        id: String,
        /// The signal's number, TERM (15) if none was named.
        signal: i32,
    },
    /// `delete`.
    Delete {
        /// `--force`.
        force: bool,
        /// The container's ID.
        id: String,
    },
    /// `exec`.
    Exec(Exec),
    /// `pause`: freeze the container's processes.
    Pause {
        /// The container's ID.
        id: String,
    },
    /// `resume`: thaw them.
    Resume {
        /// The container's ID.
        id: String,
    },
    /// `ps`: the container's processes.
    Ps {
        /// `--format`.
        format: PsFormat,
        /// The container's ID.
        id: String,
    },
    /// `features`.
    Features,
    /// `checkpoint`.
    Checkpoint(Checkpoint),
    /// `restore`.
    Restore(Restore),
    /// `events --stats`: one line of the container's statistics.
    Stats {
        /// The container's ID.
        id: String,
        /// `--interval`, which is taken and ignored: the line is printed
        /// once.
        interval: Option<String>,
    },
    /// `update`.
    Update(Update),
    /// `list`.
    List {
        /// `--format`.
        format: ListFormat,
        /// `--quiet`: only the IDs.
        quiet: bool,
    },
    /// `spec`.
    Spec {
        /// `--bundle`: where to write `config.json`; `None` is the
        /// current folder.
        bundle: Option<String>,
        /// `--rootless`.
        rootless: bool,
    },
    /// `image unpack`: a layer layout into a snapshot folder.
    ImageUnpack {
        /// `LAYOUT[:TAG]`.
        layout: String,
        /// The folder to unpack into.
        directory: String,
    },
    /// `layer`: the layers of a container storage.
    Layer(LayerCommand),
    /// `image flaws`: the known flaws of an image's packages.
    ImageFlaws(ImageFlaws),
    /// `network`: the networks, and a container's place on one.
    Network(NetworkCommand),
    /// `keeper`, which `create` starts and no person types: it holds the
    /// container `id` for its life (`keeper.rs`). Not in the usage lines.
    Keeper {
        /// linuxd's machine number, which the keeper watches.
        linuxd: u64,
        /// The file of the container's mounts, which linuxd is started
        /// again with.
        mounts: String,
        /// The container's ID.
        id: String,
    },
    /// A command, or an option of one, that runc has and Hull refuses.
    Refused {
        /// Its name.
        command: String,
        /// What to say.
        reason: &'static str,
    },
}

/// Reads a command line.
///
/// # Errors
///
/// An option or command Hull has not, a missing or extra ID, or a value of
/// the wrong kind, as a failure that says so and ends with the usage
/// lines.
pub fn parse(args: &mut Args) -> Result<Invocation, Fail> {
    args.stop_at_operand();
    let mut global = Global {
        root: None,
        log: None,
        log_format: LogFormat::Text,
        debug: false,
        systemd_cgroup: false,
        rootless: Rootless::Auto,
    };
    let word = loop {
        match args.next()? {
            Some(Arg::Long(long)) => match long.as_str() {
                "root" => global.root = Some(args.text()?),
                "log" => global.log = Some(args.text()?),
                "log-format" => global.log_format = log_format(&args.text()?)?,
                "debug" => global.debug = true,
                "systemd-cgroup" => global.systemd_cgroup = true,
                "rootless" => global.rootless = rootless(&args.text()?)?,
                "help" => return Ok(Invocation { global, command: Command::Help }),
                "version" => return Ok(Invocation { global, command: Command::Version }),
                _ => return Err(mistake(args, &Arg::Long(long))),
            },
            Some(Arg::Short('v')) => return Ok(Invocation { global, command: Command::Version }),
            Some(Arg::Operand(word)) => break word.to_string_lossy().into_owned(),
            Some(other) => return Err(mistake(args, &other)),
            None => return Err(usage(USAGE.into())),
        }
    };
    let mut rest = Args::new("hull", args.rest());
    let command = command(&word, &mut rest)?;
    Ok(Invocation { global, command })
}

fn command(word: &str, args: &mut Args) -> Result<Command, Fail> {
    match word {
        "help" => Ok(Command::Help),
        "create" => Ok(Command::Create(create(args)?)),
        "run" => Ok(Command::Run(create(args)?)),
        "start" => Ok(Command::Start { id: id_only(args)? }),
        "state" => Ok(Command::State { id: id_only(args)? }),
        "kill" => kill(args),
        "delete" => delete(args),
        "exec" => exec(args),
        "pause" => Ok(Command::Pause { id: id_only(args)? }),
        "resume" => Ok(Command::Resume { id: id_only(args)? }),
        "ps" => ps(args),
        "features" => {
            no_arguments(args)?;
            Ok(Command::Features)
        }
        "events" => events(args),
        "update" => update(args),
        "list" => list(args),
        "spec" => spec(args),
        "image" => image(args),
        "layer" => layer(args).map(Command::Layer),
        "network" => network(args).map(Command::Network),
        "keeper" => keeper(args),
        "checkpoint" => checkpoint(args),
        "restore" => restore(args),
        other => Err(usage(format!("{other} is no command of hull\n{USAGE}"))),
    }
}

/// An option the command has not, with the usage lines after it.
fn mistake(args: &Args, arg: &Arg) -> Fail {
    let failure = args.unknown(arg);
    usage(format!("{}\n{USAGE}", failure.message))
}

/// A failure of the command line that is none of an option's.
fn wrong(message: &str) -> Fail {
    usage(format!("{message}\n{USAGE}"))
}

fn log_format(value: &str) -> Result<LogFormat, Fail> {
    match value {
        "text" => Ok(LogFormat::Text),
        "json" => Ok(LogFormat::Json),
        other => Err(wrong(&format!("invalid log-format: {other}"))),
    }
}

fn rootless(value: &str) -> Result<Rootless, Fail> {
    match value {
        "auto" => Ok(Rootless::Auto),
        "true" => Ok(Rootless::Yes),
        "false" => Ok(Rootless::No),
        other => {
            Err(wrong(&format!("invalid --rootless value '{other}': it is true, false or auto")))
        }
    }
}

/// The operands of a command that takes no options, which must be one ID.
fn id_only(args: &mut Args) -> Result<String, Fail> {
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    one_id(operands)
}

fn no_arguments(args: &mut Args) -> Result<(), Fail> {
    match args.next()? {
        None => Ok(()),
        Some(Arg::Operand(operand)) => {
            Err(wrong(&format!("unexpected argument '{}'", operand.to_string_lossy())))
        }
        Some(other) => Err(mistake(args, &other)),
    }
}

fn one_id(mut operands: Vec<String>) -> Result<String, Fail> {
    match operands.len() {
        0 => Err(wrong("a container ID is needed")),
        1 => Ok(operands.remove(0)),
        _ => Err(wrong(&format!("unexpected argument '{}'", operands[1]))),
    }
}

fn text(operand: &OsStr) -> String {
    operand.to_string_lossy().into_owned()
}

/// `create`'s and `run`'s options.
fn create(args: &mut Args) -> Result<Create, Fail> {
    let mut create = Create::default();
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('b') => create.bundle = Some(args.text()?),
            Arg::Long(long) if long == "bundle" => create.bundle = Some(args.text()?),
            Arg::Long(long) if long == "pid-file" => create.pid_file = Some(args.text()?),
            Arg::Long(long) if long == "console-socket" => {
                create.console_socket = Some(args.text()?);
            }
            Arg::Long(long) if long == "no-pivot" => create.no_pivot = true,
            Arg::Long(long) if long == "no-new-keyring" => create.no_new_keyring = true,
            Arg::Long(long) if long == "preserve-fds" => create.preserve_fds = args.number()?,
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    create.id = one_id(operands)?;
    Ok(create)
}

/// The image folder runc's `--image-path` defaults to.
pub const IMAGE_PATH: &str = "./checkpoint";

/// Takes `long`, one of runc's options that `checkpoint` and `restore`
/// both have and Hull honors, into `image`: `false` for any other.
fn image_option(args: &mut Args, long: &str, image: &mut ImageOptions) -> Result<bool, Fail> {
    match long {
        "image-path" => image.image_path = args.text()?,
        "work-path" => image.work_path = args.text()?,
        "tcp-established" => image.tcp_established = true,
        "file-locks" => image.file_locks = true,
        "manage-cgroups-mode" => {
            let mode = args.text()?;
            if !CGROUP_MODES.contains(&mode.as_str()) {
                return Err(wrong(&format!("invalid manage-cgroups-mode value '{mode}'")));
            }
        }
        // The kernel writes each page once already.
        "auto-dedup" => {}
        _ => return Ok(false),
    }
    Ok(true)
}

/// `long`, an option `verb` does not honor: its refusal if runc has it
/// there and Hull refuses it, the usage failure otherwise.
fn refuse(verb: &str, long: String, args: &Args) -> Result<Command, Fail> {
    let refused =
        REFUSED_OPTIONS.iter().find(|(name, verbs, _)| *name == long && verbs.contains(&verb));
    match refused {
        Some(&(_, _, reason)) => Ok(Command::Refused { command: verb.into(), reason }),
        None => Err(mistake(args, &Arg::Long(long))),
    }
}

/// `image` with runc's folders where none were given: [`IMAGE_PATH`] for
/// the image, and the image's folder for the work.
fn with_folders(mut image: ImageOptions) -> ImageOptions {
    if image.image_path.is_empty() {
        image.image_path = IMAGE_PATH.into();
    }
    if image.work_path.is_empty() {
        image.work_path.clone_from(&image.image_path);
    }
    image
}

/// `checkpoint`'s options and its ID.
fn checkpoint(args: &mut Args) -> Result<Command, Fail> {
    let mut checkpoint = Checkpoint::default();
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('h') => return Ok(Command::Help),
            Arg::Long(long) => match long.as_str() {
                "help" => return Ok(Command::Help),
                "leave-running" => checkpoint.leave_running = true,
                "pre-dump" => checkpoint.pre_dump = true,
                "parent-path" => checkpoint.parent_path = Some(args.text()?),
                // A connection still being made has no record, and the
                // kernel leaves it out already.
                "tcp-skip-in-flight" => {}
                other if image_option(args, other, &mut checkpoint.image)? => {}
                _ => return refuse("checkpoint", long, args),
            },
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    checkpoint.id = one_id(operands)?;
    checkpoint.image = with_folders(checkpoint.image);
    Ok(Command::Checkpoint(checkpoint))
}

/// `restore`'s options and its ID.
fn restore(args: &mut Args) -> Result<Command, Fail> {
    let mut restore = Restore::default();
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('h') => return Ok(Command::Help),
            Arg::Short('b') => restore.bundle = Some(args.text()?),
            Arg::Short('d') => restore.detach = true,
            Arg::Long(long) => match long.as_str() {
                "help" => return Ok(Command::Help),
                "bundle" => restore.bundle = Some(args.text()?),
                "detach" => restore.detach = true,
                "pid-file" => restore.pid_file = Some(args.text()?),
                "console-socket" => restore.console_socket = Some(args.text()?),
                "frozen" => restore.frozen = true,
                // The keeper is the subreaper of every container, a view
                // has no root to pivot, and Dukovo has no keyring to start
                // anew, as for `create`.
                "no-subreaper" | "no-pivot" | "no-new-keyring" => {}
                // Dukovo has no LSM labels.
                "lsm-profile" | "lsm-mount-context" => {
                    args.text()?;
                }
                other if image_option(args, other, &mut restore.image)? => {}
                _ => return refuse("restore", long, args),
            },
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    restore.id = one_id(operands)?;
    restore.image = with_folders(restore.image);
    Ok(Command::Restore(restore))
}

/// `kill [--all] ID [SIGNAL]`.
fn kill(args: &mut Args) -> Result<Command, Fail> {
    let mut all = false;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('a') => all = true,
            Arg::Long(long) if long == "all" => all = true,
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    if operands.len() > 2 {
        return Err(wrong(&format!("unexpected argument '{}'", operands[2])));
    }
    let signal = match operands.get(1).map(String::as_str) {
        None | Some("") => 15,
        Some(name) => signal(name)?,
    };
    operands.truncate(1);
    Ok(Command::Kill { all, id: one_id(operands)?, signal })
}

/// The signals runc names, as Linux numbers them on x86-64 (`SIGCLD`,
/// `SIGIO`, `SIGIOT`, `SIGPOLL` and `SIGUNUSED` are the second names of
/// signals that have one).
const SIGNALS: [(&str, i32); 35] = [
    ("SIGHUP", 1),
    ("SIGINT", 2),
    ("SIGQUIT", 3),
    ("SIGILL", 4),
    ("SIGTRAP", 5),
    ("SIGABRT", 6),
    ("SIGIOT", 6),
    ("SIGBUS", 7),
    ("SIGFPE", 8),
    ("SIGKILL", 9),
    ("SIGUSR1", 10),
    ("SIGSEGV", 11),
    ("SIGUSR2", 12),
    ("SIGPIPE", 13),
    ("SIGALRM", 14),
    ("SIGTERM", 15),
    ("SIGSTKFLT", 16),
    ("SIGCHLD", 17),
    ("SIGCLD", 17),
    ("SIGCONT", 18),
    ("SIGSTOP", 19),
    ("SIGTSTP", 20),
    ("SIGTTIN", 21),
    ("SIGTTOU", 22),
    ("SIGURG", 23),
    ("SIGXCPU", 24),
    ("SIGXFSZ", 25),
    ("SIGVTALRM", 26),
    ("SIGPROF", 27),
    ("SIGWINCH", 28),
    ("SIGIO", 29),
    ("SIGPOLL", 29),
    ("SIGPWR", 30),
    ("SIGSYS", 31),
    ("SIGUNUSED", 31),
];

/// A signal as runc reads it: a number, or a name with or without `SIG`,
/// in any case.
fn signal(text: &str) -> Result<i32, Fail> {
    if let Ok(number) = text.parse::<i32>() {
        return Ok(number);
    }
    let upper = text.to_ascii_uppercase();
    let name = if upper.starts_with("SIG") { upper } else { format!("SIG{upper}") };
    SIGNALS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|&(_, number)| number)
        .ok_or_else(|| usage(format!("unknown signal \"{text}\"")))
}

/// `delete [--force] ID`.
fn delete(args: &mut Args) -> Result<Command, Fail> {
    let mut force = false;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('f') => force = true,
            Arg::Long(long) if long == "force" => force = true,
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    Ok(Command::Delete { force, id: one_id(operands)? })
}

/// `exec`'s options, which end at the container's ID: what follows is
/// the program and its own options.
fn exec(args: &mut Args) -> Result<Command, Fail> {
    args.stop_at_operand();
    let mut exec = Exec::default();
    let id = loop {
        match args.next()? {
            Some(Arg::Short('p')) => exec.process = Some(args.text()?),
            Some(Arg::Long(long)) if long == "process" => exec.process = Some(args.text()?),
            Some(Arg::Short('d')) => exec.detach = true,
            Some(Arg::Long(long)) if long == "detach" => exec.detach = true,
            Some(Arg::Long(long)) if long == "pid-file" => exec.pid_file = Some(args.text()?),
            Some(Arg::Long(long)) if long == "console-socket" => {
                exec.console_socket = Some(args.text()?);
            }
            Some(Arg::Short('t')) => exec.tty = true,
            Some(Arg::Long(long)) if long == "tty" => exec.tty = true,
            Some(Arg::Long(long)) if long == "cwd" => exec.cwd = Some(args.text()?),
            Some(Arg::Short('e')) => exec.env.push(args.text()?),
            Some(Arg::Long(long)) if long == "env" => exec.env.push(args.text()?),
            Some(Arg::Short('u')) => exec.user = Some(exec_user(&args.text()?)?),
            Some(Arg::Long(long)) if long == "user" => exec.user = Some(exec_user(&args.text()?)?),
            Some(Arg::Long(long)) if long == "preserve-fds" => exec.preserve_fds = args.number()?,
            Some(Arg::Operand(id)) => break text(&id),
            Some(other) => return Err(mistake(args, &other)),
            None => return Err(wrong("a container ID is needed")),
        }
    };
    exec.id = id;
    exec.args = args.rest().into_iter().map(|arg| text(&arg)).collect();
    match (&exec.process, exec.args.is_empty()) {
        (Some(_), false) => Err(wrong("exec takes a program after the ID or --process, not both")),
        (None, true) => Err(wrong("exec needs a program after the ID, or --process")),
        _ => Ok(Command::Exec(exec)),
    }
}

/// `UID[:GID]`.
fn exec_user(value: &str) -> Result<ExecUser, Fail> {
    let number =
        |part: &str| part.parse::<u32>().map_err(|_| wrong(&format!("'{value}' is not UID[:GID]")));
    match value.split_once(':') {
        Some((uid, gid)) => Ok(ExecUser { uid: number(uid)?, gid: Some(number(gid)?) }),
        None => Ok(ExecUser { uid: number(value)?, gid: None }),
    }
}

/// `events`' options and its ID. Without `--stats` it is refused as
/// `pause` is.
fn events(args: &mut Args) -> Result<Command, Fail> {
    let (mut stats, mut interval) = (false, None);
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(long) if long == "stats" => stats = true,
            Arg::Long(long) if long == "interval" => interval = Some(args.text()?),
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    let id = one_id(operands)?;
    if !stats {
        return Ok(Command::Refused { command: "events".into(), reason: STATS_ONLY });
    }
    Ok(Command::Stats { id, interval })
}

/// `update`'s options and its ID.
fn update(args: &mut Args) -> Result<Command, Fail> {
    let mut update = Update::default();
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('r') => update.resources = Some(args.text()?),
            Arg::Long(long) if long == "resources" => update.resources = Some(args.text()?),
            Arg::Long(long) if long == "memory" => update.memory = Some(args.number()?),
            Arg::Long(long) if long == "pids-limit" => update.pids_limit = Some(args.number()?),
            Arg::Long(long) if long == "cpu-share" => update.cpu_share = Some(args.number()?),
            Arg::Long(long) if long == "blkio-weight" => {
                update.blkio_weight = Some(args.number()?);
            }
            Arg::Long(long) if long == "cpu-quota" => update.cpu_quota = Some(args.number()?),
            Arg::Long(long) if long == "cpu-period" => update.cpu_period = Some(args.number()?),
            Arg::Long(long) if long == "cpu-burst" => update.cpu_burst = Some(args.number()?),
            Arg::Long(long) if long == "cpu-idle" => update.cpu_idle = Some(args.number()?),
            Arg::Long(long) if long == "cpuset-cpus" => update.cpuset_cpus = Some(args.text()?),
            Arg::Long(long) if long == "cpuset-mems" => update.cpuset_mems = Some(args.text()?),
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    update.id = one_id(operands)?;
    Ok(Command::Update(update))
}

/// `ps [--format table|json|figures] ID`.
fn ps(args: &mut Args) -> Result<Command, Fail> {
    let mut format = PsFormat::Table;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('f') => format = ps_format(&args.text()?)?,
            Arg::Long(long) if long == "format" => format = ps_format(&args.text()?)?,
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    Ok(Command::Ps { format, id: one_id(operands)? })
}

fn ps_format(value: &str) -> Result<PsFormat, Fail> {
    match value {
        "table" => Ok(PsFormat::Table),
        "json" => Ok(PsFormat::Json),
        "figures" => Ok(PsFormat::Figures),
        _ => Err(wrong("invalid format option")),
    }
}

fn list(args: &mut Args) -> Result<Command, Fail> {
    let mut format = ListFormat::Table;
    let mut quiet = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('f') => format = list_format(&args.text()?)?,
            Arg::Long(long) if long == "format" => format = list_format(&args.text()?)?,
            Arg::Short('q') => quiet = true,
            Arg::Long(long) if long == "quiet" => quiet = true,
            Arg::Operand(operand) => {
                return Err(wrong(&format!("unexpected argument '{}'", operand.to_string_lossy())));
            }
            other => return Err(mistake(args, &other)),
        }
    }
    Ok(Command::List { format, quiet })
}

fn list_format(value: &str) -> Result<ListFormat, Fail> {
    match value {
        "table" => Ok(ListFormat::Table),
        "json" => Ok(ListFormat::Json),
        _ => Err(wrong("invalid format option")),
    }
}

fn spec(args: &mut Args) -> Result<Command, Fail> {
    let mut bundle = None;
    let mut rootless = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('b') => bundle = Some(args.text()?),
            Arg::Long(long) if long == "bundle" => bundle = Some(args.text()?),
            Arg::Long(long) if long == "rootless" => rootless = true,
            Arg::Operand(operand) => {
                return Err(wrong(&format!("unexpected argument '{}'", operand.to_string_lossy())));
            }
            other => return Err(mistake(args, &other)),
        }
    }
    Ok(Command::Spec { bundle, rootless })
}

/// `image unpack LAYOUT[:TAG] DIR`.
fn image(args: &mut Args) -> Result<Command, Fail> {
    let Some(word) = args.subcommand() else {
        return match args.next()? {
            Some(other) => Err(mistake(args, &other)),
            None => Err(wrong("image needs a command: unpack or flaws")),
        };
    };
    if word == "flaws" {
        return image_flaws(args).map(Command::ImageFlaws);
    }
    if word != "unpack" {
        return Err(wrong(&format!("{} is no command of hull image", word.to_string_lossy())));
    }
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    match <[String; 2]>::try_from(operands) {
        Ok([layout, directory]) => Ok(Command::ImageUnpack { layout, directory }),
        Err(_) => Err(wrong("image unpack needs LAYOUT[:TAG] and DIR")),
    }
}

/// `layer`'s command and its options.
fn layer(args: &mut Args) -> Result<LayerCommand, Fail> {
    let Some(word) = args.subcommand() else {
        return match args.next()? {
            Some(other) => Err(mistake(args, &other)),
            None => Err(wrong("layer needs a command: create, apply or remove")),
        };
    };
    let word = word.to_string_lossy().into_owned();
    let mut parent = None;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match (word.as_str(), arg) {
            ("create", Arg::Long(long)) if long == "parent" => parent = Some(args.text()?),
            (_, Arg::Operand(operand)) => operands.push(text(&operand)),
            (_, other) => return Err(mistake(args, &other)),
        }
    }
    if !matches!(word.as_str(), "create" | "apply" | "remove") {
        return Err(wrong(&format!("{word} is no command of hull layer")));
    }
    let Ok([directory]) = <[String; 1]>::try_from(operands) else {
        return Err(wrong(&format!("layer {word} needs DIR")));
    };
    Ok(match word.as_str() {
        "create" => LayerCommand::Create { directory, parent },
        "apply" => LayerCommand::Apply { directory },
        _ => LayerCommand::Remove { directory },
    })
}

/// `image flaws`'s options and its one operand.
fn image_flaws(args: &mut Args) -> Result<ImageFlaws, Fail> {
    let (mut json, mut osv, mut service) = (false, None, None);
    let mut fetch = Fetch::WhenOld;
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(long) if long == "json" => json = true,
            Arg::Long(long) if long == "refresh" || long == "kept" => {
                let asked = if long == "kept" { Fetch::Never } else { Fetch::Always };
                if fetch != Fetch::WhenOld && fetch != asked {
                    return Err(wrong("image flaws takes --refresh or --kept, not both"));
                }
                fetch = asked;
            }
            Arg::Long(long) if long == "osv" => osv = Some(args.text()?),
            Arg::Long(long) if long == "service" => service = Some(args.text()?),
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    match <[String; 1]>::try_from(operands) {
        Ok([target]) => Ok(ImageFlaws { target, json, fetch, osv, service }),
        Err(_) => Err(wrong("image flaws needs an IMAGE or a FOLDER")),
    }
}

/// `network`'s command and its options.
fn network(args: &mut Args) -> Result<NetworkCommand, Fail> {
    let Some(word) = args.subcommand() else {
        return match args.next()? {
            Some(other) => Err(mistake(args, &other)),
            None => Err(wrong(
                "network needs a command: create, remove, list, inspect, connect, disconnect, \
                 publish or unpublish",
            )),
        };
    };
    let word = word.to_string_lossy().into_owned();
    let (mut subnet, mut subnet6, mut ip) = (None, None, None);
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match (word.as_str(), arg) {
            ("create", Arg::Long(long)) if long == "subnet" => subnet = Some(args.text()?),
            ("create", Arg::Long(long)) if long == "subnet6" => subnet6 = Some(args.text()?),
            ("connect", Arg::Long(long)) if long == "ip" => ip = Some(args.text()?),
            (_, Arg::Operand(operand)) => operands.push(text(&operand)),
            (_, other) => return Err(mistake(args, &other)),
        }
    }
    let needs = |count: usize, what: &str| {
        if operands.len() == count {
            Ok(())
        } else {
            Err(wrong(&format!("network {word} needs {what}")))
        }
    };
    match word.as_str() {
        "create" => {
            needs(1, "NAME")?;
            Ok(NetworkCommand::Create { name: operands.remove(0), subnet, subnet6 })
        }
        "remove" => {
            needs(1, "NAME")?;
            Ok(NetworkCommand::Remove { name: operands.remove(0) })
        }
        "list" => {
            needs(0, "no operands")?;
            Ok(NetworkCommand::List)
        }
        "inspect" => {
            needs(1, "NAME")?;
            Ok(NetworkCommand::Inspect { name: operands.remove(0) })
        }
        "connect" => {
            needs(2, "NAME and ID")?;
            Ok(NetworkCommand::Connect { name: operands.remove(0), id: operands.remove(0), ip })
        }
        "disconnect" => {
            needs(2, "NAME and ID")?;
            Ok(NetworkCommand::Disconnect { name: operands.remove(0), id: operands.remove(0) })
        }
        "publish" if !operands.is_empty() => {
            let id = operands.remove(0);
            let port = network::publication(&operands).map_err(|why| wrong(&why))?;
            Ok(NetworkCommand::Publish { id, port })
        }
        "unpublish" => {
            needs(2, "ID and [ADDRESS:]HOST[/PROTO]")?;
            let id = operands.remove(0);
            let port = network::unpublication(&operands[0]).map_err(|why| wrong(&why))?;
            Ok(NetworkCommand::Unpublish { id, port })
        }
        "publish" => Err(wrong("network publish needs ID and a port")),
        other => Err(wrong(&format!("{other} is no command of hull network"))),
    }
}

/// `keeper --linuxd N --mounts FILE ID`, as `assemble::keeper_args`
/// writes it.
fn keeper(args: &mut Args) -> Result<Command, Fail> {
    let (mut linuxd, mut mounts) = (None, None);
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(long) if long == "linuxd" => linuxd = Some(args.number()?),
            Arg::Long(long) if long == "mounts" => mounts = Some(args.text()?),
            Arg::Operand(operand) => operands.push(text(&operand)),
            other => return Err(mistake(args, &other)),
        }
    }
    let (Some(linuxd), Some(mounts)) = (linuxd, mounts) else {
        return Err(wrong("keeper needs --linuxd and --mounts"));
    };
    Ok(Command::Keeper { linuxd, mounts, id: one_id(operands)? })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;

    use super::*;

    fn parsed(items: &[&str]) -> Result<Invocation, Fail> {
        let mut args = Args::new("hull", items.iter().map(OsString::from).collect());
        parse(&mut args)
    }

    fn command(items: &[&str]) -> Command {
        parsed(items).unwrap().command
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn the_global_options_come_before_the_command() {
        let invocation = parsed(&[
            "--root",
            "/run/hull",
            "--log=/tmp/hull.log",
            "--log-format",
            "json",
            "--debug",
            "--systemd-cgroup",
            "--rootless",
            "true",
            "state",
            "web",
        ])
        .unwrap();
        assert_eq!(
            invocation.global,
            Global {
                root: Some("/run/hull".into()),
                log: Some("/tmp/hull.log".into()),
                log_format: LogFormat::Json,
                debug: true,
                systemd_cgroup: true,
                rootless: Rootless::Yes,
            }
        );
        assert_eq!(invocation.command, Command::State { id: "web".into() });
    }

    #[test]
    fn the_globals_have_runcs_defaults() {
        let global = parsed(&["list"]).unwrap().global;
        assert_eq!(
            global,
            Global {
                root: None,
                log: None,
                log_format: LogFormat::Text,
                debug: false,
                systemd_cgroup: false,
                rootless: Rootless::Auto,
            }
        );
    }

    #[test]
    fn a_global_option_after_the_command_belongs_to_the_command() {
        let failure = parsed(&["state", "--root", "/x", "web"]).unwrap_err();
        assert!(failure.message.starts_with("unrecognized option '--root'\nUsage: hull "));
    }

    #[test]
    fn create_takes_its_options_before_or_after_the_id() {
        let expected = Command::Create(Create {
            bundle: Some("/b".into()),
            pid_file: Some("/p".into()),
            console_socket: Some("/s".into()),
            no_pivot: true,
            no_new_keyring: true,
            preserve_fds: 3,
            id: "web".into(),
        });
        let before = command(&[
            "create",
            "--bundle",
            "/b",
            "--pid-file=/p",
            "--console-socket",
            "/s",
            "--no-pivot",
            "--no-new-keyring",
            "--preserve-fds",
            "3",
            "web",
        ]);
        assert_eq!(before, expected);
        let after = command(&[
            "create",
            "web",
            "-b",
            "/b",
            "--pid-file",
            "/p",
            "--console-socket",
            "/s",
            "--no-pivot",
            "--no-new-keyring",
            "--preserve-fds=3",
        ]);
        assert_eq!(after, expected);
    }

    #[test]
    fn run_takes_creates_options() {
        let Command::Run(run) = command(&["run", "-b", "/b", "web"]) else {
            panic!("not run");
        };
        assert_eq!((run.bundle.as_deref(), run.id.as_str()), (Some("/b"), "web"));
    }

    #[test]
    fn start_state_and_delete_take_one_id() {
        assert_eq!(command(&["start", "web"]), Command::Start { id: "web".into() });
        assert_eq!(command(&["state", "web"]), Command::State { id: "web".into() });
        assert_eq!(
            command(&["delete", "-f", "web"]),
            Command::Delete { force: true, id: "web".into() }
        );
        assert_eq!(command(&["delete", "web"]), Command::Delete { force: false, id: "web".into() });
        for items in [["start"].as_slice(), &["state", "a", "b"], &["delete", "--force"]] {
            let failure = parsed(items).unwrap_err();
            assert!(failure.usage, "{items:?}");
            assert!(failure.message.ends_with(USAGE), "{items:?}");
        }
    }

    #[test]
    fn kill_takes_a_signal_by_number_or_name() {
        let kill = |items: &[&str]| match command(items) {
            Command::Kill { all, id, signal } => (all, id, signal),
            other => panic!("not kill: {other:?}"),
        };
        assert_eq!(kill(&["kill", "web"]), (false, "web".into(), 15));
        assert_eq!(kill(&["kill", "web", "9"]), (false, "web".into(), 9));
        assert_eq!(kill(&["kill", "web", "KILL"]), (false, "web".into(), 9));
        assert_eq!(kill(&["kill", "web", "sigusr1"]), (false, "web".into(), 10));
        assert_eq!(kill(&["kill", "--all", "web", "SIGTERM"]), (true, "web".into(), 15));
        assert_eq!(kill(&["kill", "-a", "web", ""]), (true, "web".into(), 15));
        assert_eq!(kill(&["kill", "web", "0"]), (false, "web".into(), 0));
    }

    #[test]
    fn an_unknown_signal_is_named_as_runc_names_it() {
        let failure = parsed(&["kill", "web", "BOGUS"]).unwrap_err();
        assert_eq!(failure.message, "unknown signal \"BOGUS\"");
        assert!(parsed(&["kill", "web", "TERM", "extra"]).is_err());
    }

    #[test]
    fn exec_ends_its_options_at_the_id() {
        let Command::Exec(exec) = command(&[
            "exec",
            "--detach",
            "--pid-file",
            "/p",
            "--console-socket=/s",
            "-t",
            "--cwd",
            "/work",
            "--env",
            "A=1",
            "-e",
            "B=2",
            "--user",
            "33:34",
            "--preserve-fds",
            "2",
            "web",
            "ls",
            "-l",
            "--all",
        ]) else {
            panic!("not exec");
        };
        assert_eq!(
            exec,
            Exec {
                id: "web".into(),
                process: None,
                args: strings(&["ls", "-l", "--all"]),
                detach: true,
                pid_file: Some("/p".into()),
                console_socket: Some("/s".into()),
                tty: true,
                cwd: Some("/work".into()),
                env: strings(&["A=1", "B=2"]),
                user: Some(ExecUser { uid: 33, gid: Some(34) }),
                preserve_fds: 2,
            }
        );
    }

    #[test]
    fn exec_takes_a_process_file_or_a_program_not_both() {
        let Command::Exec(exec) = command(&["exec", "-p", "/p.json", "web"]) else {
            panic!("not exec");
        };
        assert_eq!((exec.process.as_deref(), exec.args.len()), (Some("/p.json"), 0));
        assert!(parsed(&["exec", "web"]).is_err());
        assert!(parsed(&["exec", "-p", "/p.json", "web", "ls"]).is_err());
        assert!(parsed(&["exec"]).is_err());
    }

    #[test]
    fn exec_users_are_a_number_and_perhaps_a_group() {
        assert_eq!(exec_user("0").unwrap(), ExecUser { uid: 0, gid: None });
        assert_eq!(exec_user("5:6").unwrap(), ExecUser { uid: 5, gid: Some(6) });
        for bad in ["", "bob", "1:", ":2", "1:x"] {
            assert!(exec_user(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn update_takes_a_resources_file_and_the_limit_flags() {
        let Command::Update(update) = command(&[
            "update",
            "--memory",
            "67108864",
            "--pids-limit",
            "-1",
            "--cpu-share=512",
            "--blkio-weight",
            "300",
            "-r",
            "-",
            "web",
        ]) else {
            panic!("not update");
        };
        assert_eq!(
            update,
            Update {
                id: "web".into(),
                resources: Some("-".into()),
                memory: Some(67_108_864),
                pids_limit: Some(-1),
                cpu_share: Some(512),
                blkio_weight: Some(300),
                ..Update::default()
            }
        );
    }

    #[test]
    fn update_takes_the_cpu_quota_period_burst_idle_and_sets() {
        let Command::Update(update) = command(&[
            "update",
            "--cpu-quota",
            "-1",
            "--cpu-period=50000",
            "--cpu-burst",
            "1000",
            "--cpu-idle",
            "1",
            "--cpuset-cpus",
            "0-2,5",
            "--cpuset-mems=0",
            "web",
        ]) else {
            panic!("not update");
        };
        assert_eq!(
            update,
            Update {
                id: "web".into(),
                cpu_quota: Some(-1),
                cpu_period: Some(50_000),
                cpu_burst: Some(1000),
                cpu_idle: Some(1),
                cpuset_cpus: Some("0-2,5".into()),
                cpuset_mems: Some("0".into()),
                ..Update::default()
            }
        );
        assert!(parsed(&["update", "--cpu-period", "-1", "web"]).is_err());
        assert!(parsed(&["update", "--cpu-quota", "many", "web"]).is_err());
    }

    #[test]
    fn a_number_that_is_not_a_number_fails_in_the_house_style() {
        let failure = parsed(&["update", "--memory", "lots", "web"]).unwrap_err();
        assert_eq!(failure.message, "'lots' is not a valid number");
        assert!(failure.usage);
    }

    #[test]
    fn list_takes_a_format_and_quiet() {
        assert_eq!(command(&["list"]), Command::List { format: ListFormat::Table, quiet: false });
        assert_eq!(
            command(&["list", "--format", "json", "-q"]),
            Command::List { format: ListFormat::Json, quiet: true }
        );
        assert_eq!(
            command(&["list", "-f", "table"]),
            Command::List { format: ListFormat::Table, quiet: false }
        );
        assert_eq!(
            parsed(&["list", "-f", "yaml"]).unwrap_err().message,
            format!("invalid format option\n{USAGE}")
        );
        assert!(parsed(&["list", "web"]).is_err());
    }

    #[test]
    fn spec_takes_a_bundle_and_rootless() {
        assert_eq!(command(&["spec"]), Command::Spec { bundle: None, rootless: false });
        assert_eq!(
            command(&["spec", "--rootless", "--bundle", "/b"]),
            Command::Spec { bundle: Some("/b".into()), rootless: true }
        );
    }

    #[test]
    fn features_takes_nothing() {
        assert_eq!(command(&["features"]), Command::Features);
        assert!(parsed(&["features", "x"]).is_err());
        assert!(parsed(&["features", "--json"]).is_err());
    }

    #[test]
    fn image_unpack_takes_a_layout_and_a_folder() {
        assert_eq!(
            command(&["image", "unpack", "/fixtures/busybox:latest", "/users/alice/containers/b"]),
            Command::ImageUnpack {
                layout: "/fixtures/busybox:latest".into(),
                directory: "/users/alice/containers/b".into(),
            }
        );
        assert!(parsed(&["image", "unpack", "/only-one"]).is_err());
        assert!(parsed(&["image", "list"]).is_err());
        assert!(parsed(&["image"]).is_err());
    }

    #[test]
    fn events_stats_takes_an_id_and_an_interval_it_ignores() {
        assert_eq!(
            command(&["events", "--stats", "web"]),
            Command::Stats { id: "web".into(), interval: None }
        );
        assert_eq!(
            command(&["events", "--stats", "--interval", "5s", "web"]),
            Command::Stats { id: "web".into(), interval: Some("5s".into()) }
        );
        assert_eq!(
            command(&["events", "web"]),
            Command::Refused { command: "events".into(), reason: STATS_ONLY }
        );
        for items in [
            ["events", "--stats"].as_slice(),
            &["events", "--stats", "a", "b"],
            &["events", "--stats", "--interval"],
            &["events", "--filter", "x", "web"],
        ] {
            assert!(parsed(items).is_err(), "{items:?}");
        }
    }

    #[test]
    fn layer_commands_take_a_folder_and_create_a_parent() {
        assert_eq!(
            command(&["layer", "create", "/g/subvolumes/a"]),
            Command::Layer(LayerCommand::Create {
                directory: "/g/subvolumes/a".into(),
                parent: None
            })
        );
        assert_eq!(
            command(&["layer", "create", "/g/subvolumes/b", "--parent", "/g/subvolumes/a"]),
            Command::Layer(LayerCommand::Create {
                directory: "/g/subvolumes/b".into(),
                parent: Some("/g/subvolumes/a".into()),
            })
        );
        assert_eq!(
            command(&["layer", "apply", "/g/subvolumes/a"]),
            Command::Layer(LayerCommand::Apply { directory: "/g/subvolumes/a".into() })
        );
        assert_eq!(
            command(&["layer", "remove", "/g/subvolumes/a"]),
            Command::Layer(LayerCommand::Remove { directory: "/g/subvolumes/a".into() })
        );
    }

    #[test]
    fn layer_commands_with_the_wrong_operands_or_options_are_refused() {
        for items in [
            ["layer"].as_slice(),
            &["layer", "create"],
            &["layer", "create", "a", "b"],
            &["layer", "create", "a", "--read-only"],
            &["layer", "create", "a", "--parent"],
            &["layer", "apply"],
            &["layer", "apply", "a", "--parent", "b"],
            &["layer", "remove"],
            &["layer", "size", "a"],
        ] {
            assert!(parsed(items).is_err(), "{items:?}");
        }
    }

    #[test]
    fn image_flaws_takes_a_target_and_its_options() {
        assert_eq!(
            command(&["image", "flaws", "alpine:3.22"]),
            Command::ImageFlaws(ImageFlaws {
                target: "alpine:3.22".into(),
                json: false,
                fetch: Fetch::WhenOld,
                osv: None,
                service: None,
            })
        );
        assert_eq!(
            command(&["image", "flaws", "--json", "./root", "--refresh", "--osv", "/t/a.zip"]),
            Command::ImageFlaws(ImageFlaws {
                target: "./root".into(),
                json: true,
                fetch: Fetch::Always,
                osv: Some("/t/a.zip".into()),
                service: None,
            })
        );
        assert_eq!(
            command(&["image", "flaws", "--service", "web", "nginx"]),
            Command::ImageFlaws(ImageFlaws {
                target: "nginx".into(),
                json: false,
                fetch: Fetch::WhenOld,
                osv: None,
                service: Some("web".into()),
            })
        );
        let kept = command(&["image", "flaws", "--kept", "nginx"]);
        assert!(matches!(kept, Command::ImageFlaws(ImageFlaws { fetch: Fetch::Never, .. })));
        assert!(parsed(&["image", "flaws", "--kept", "--refresh", "nginx"]).is_err());
        assert!(parsed(&["image", "flaws"]).is_err());
        assert!(parsed(&["image", "flaws", "a", "b"]).is_err());
        assert!(parsed(&["image", "flaws", "--verbose", "a"]).is_err());
    }

    /// The folders runc takes when none are given.
    fn default_image() -> ImageOptions {
        ImageOptions {
            image_path: "./checkpoint".into(),
            work_path: "./checkpoint".into(),
            ..ImageOptions::default()
        }
    }

    #[test]
    fn checkpoint_takes_runcs_options_with_its_defaults() {
        assert_eq!(
            command(&["checkpoint", "web"]),
            Command::Checkpoint(Checkpoint {
                id: "web".into(),
                image: default_image(),
                ..Checkpoint::default()
            })
        );
        // What Podman's CheckpointContainer passes, `--leave-running` twice
        // when it keeps the container.
        let podman = [
            "checkpoint",
            "--image-path",
            "/c/checkpoint",
            "--work-path=/c",
            "--leave-running",
            "--tcp-established",
            "--file-locks",
            "--leave-running",
            "--manage-cgroups-mode",
            "soft",
            "--auto-dedup",
            "--tcp-skip-in-flight",
            "web",
        ];
        assert_eq!(
            command(&podman),
            Command::Checkpoint(Checkpoint {
                id: "web".into(),
                image: ImageOptions {
                    image_path: "/c/checkpoint".into(),
                    work_path: "/c".into(),
                    tcp_established: true,
                    file_locks: true,
                },
                parent_path: None,
                leave_running: true,
                pre_dump: false,
            })
        );
        let line =
            ["checkpoint", "--pre-dump", "--image-path", "p2", "--parent-path", "../p1", "a"];
        let Command::Checkpoint(pre) = command(&line) else { panic!("{line:?}") };
        assert!(pre.pre_dump);
        assert_eq!((pre.image.image_path.as_str(), pre.image.work_path.as_str()), ("p2", "p2"));
        assert_eq!(pre.parent_path.as_deref(), Some("../p1"));
        for mode in CGROUP_MODES {
            assert!(parsed(&["checkpoint", "--manage-cgroups-mode", mode, "web"]).is_ok());
        }
        assert!(parsed(&["checkpoint", "--manage-cgroups-mode", "most", "web"]).is_err());
        assert!(parsed(&["checkpoint"]).is_err());
        assert!(parsed(&["checkpoint", "a", "b"]).is_err());
        assert!(parsed(&["checkpoint", "--link-remap", "web"]).is_err());
        assert!(parsed(&["checkpoint", "--frozen", "web"]).is_err());
    }

    #[test]
    fn checkpoint_help_succeeds_as_podman_asks_it() {
        assert_eq!(command(&["checkpoint", "--help"]), Command::Help);
        assert_eq!(command(&["checkpoint", "-h"]), Command::Help);
        assert_eq!(command(&["restore", "--help"]), Command::Help);
        assert!(USAGE.contains("  checkpoint ["));
        assert!(USAGE.contains("  restore ["));
    }

    #[test]
    fn restore_takes_runcs_options_as_conmon_passes_them_and_frozen() {
        assert_eq!(
            command(&["restore", "web"]),
            Command::Restore(Restore {
                id: "web".into(),
                image: default_image(),
                ..Restore::default()
            })
        );
        // conmon's line for Podman's restore, with Podman's runtime options
        // after its own.
        let conmon = [
            "restore",
            "--bundle",
            "/c",
            "--pid-file",
            "/c/pidfile",
            "--no-new-keyring",
            "--detach",
            "--image-path",
            "/c/checkpoint",
            "--work-path",
            "/c",
            "--tcp-established",
            "--file-locks",
            "--frozen",
            "--manage-cgroups-mode=soft",
            "--lsm-profile",
            "label",
            "--lsm-mount-context",
            "context",
            "--console-socket",
            "/c/console",
            "web",
        ];
        assert_eq!(
            command(&conmon),
            Command::Restore(Restore {
                id: "web".into(),
                image: ImageOptions {
                    image_path: "/c/checkpoint".into(),
                    work_path: "/c".into(),
                    tcp_established: true,
                    file_locks: true,
                },
                bundle: Some("/c".into()),
                detach: true,
                pid_file: Some("/c/pidfile".into()),
                console_socket: Some("/c/console".into()),
                frozen: true,
            })
        );
        let short =
            ["restore", "-b", "/c", "-d", "--no-pivot", "--no-subreaper", "--auto-dedup", "a"];
        let Command::Restore(short) = command(&short) else { panic!("{short:?}") };
        assert_eq!((short.bundle.as_deref(), short.detach), (Some("/c"), true));
        assert!(parsed(&["restore", "--leave-running", "web"]).is_err());
        assert!(parsed(&["restore", "--pre-dump", "web"]).is_err());
        assert!(parsed(&["restore", "a", "b"]).is_err());
    }

    #[test]
    fn each_refused_option_says_why_in_its_own_sentence() {
        let valued = ["page-server", "status-fd", "empty-ns"];
        for (name, verbs, why) in REFUSED_OPTIONS {
            assert!(why.starts_with(&format!("--{name}: ")) && why.ends_with('.'), "{why}");
            for verb in ["checkpoint", "restore"] {
                let option = format!("--{name}");
                let mut line = vec![verb, option.as_str()];
                if valued.contains(&name) {
                    line.push("value");
                }
                line.push("web");
                if verbs.contains(&verb) {
                    let refused = Command::Refused { command: verb.into(), reason: why };
                    assert_eq!(command(&line), refused, "{line:?}");
                } else {
                    // runc has it on the other command alone.
                    assert!(parsed(&line).is_err(), "{line:?}");
                }
            }
        }
        let sentences: BTreeSet<&str> = REFUSED_OPTIONS.iter().map(|(_, _, why)| *why).collect();
        assert_eq!(sentences.len(), REFUSED_OPTIONS.len());
    }

    #[test]
    fn the_pod_probe_is_not_answered_as_runc_answers_it() {
        // Podman restores into a pod only when the runtime's restore says
        // "flag needs an argument" to a bare --lsm-mount-context (change
        // 10): Hull's own words refuse it instead.
        let Err(failure) = parsed(&["restore", "--lsm-mount-context"]) else {
            panic!("the probe parsed");
        };
        assert!(!failure.message.contains("flag needs an argument"), "{}", failure.message);
    }

    #[test]
    fn pause_and_resume_take_one_id() {
        assert_eq!(command(&["pause", "web"]), Command::Pause { id: "web".into() });
        assert_eq!(command(&["resume", "web"]), Command::Resume { id: "web".into() });
        for name in ["pause", "resume"] {
            assert!(parsed(&[name]).is_err());
            assert!(parsed(&[name, "a", "b"]).is_err());
            assert!(parsed(&[name, "--now", "a"]).is_err());
        }
    }

    #[test]
    fn ps_takes_a_format_and_an_id() {
        let ps = |format, id: &str| Command::Ps { format, id: id.into() };
        assert_eq!(command(&["ps", "web"]), ps(PsFormat::Table, "web"));
        assert_eq!(command(&["ps", "--format", "json", "web"]), ps(PsFormat::Json, "web"));
        assert_eq!(command(&["ps", "web", "-f", "figures"]), ps(PsFormat::Figures, "web"));
        assert_eq!(command(&["ps", "--format=table", "web"]), ps(PsFormat::Table, "web"));
        let bad = parsed(&["ps", "--format", "yaml", "web"]).unwrap_err();
        assert!(bad.message.starts_with("invalid format option"), "{}", bad.message);
        assert!(parsed(&["ps"]).is_err());
    }

    #[test]
    fn an_unknown_option_or_command_fails_with_the_usage_lines() {
        let option = parsed(&["--verbose", "list"]).unwrap_err();
        assert_eq!(option.message, format!("unrecognized option '--verbose'\n{USAGE}"));
        assert!(option.usage);
        let short = parsed(&["create", "-x", "web"]).unwrap_err();
        assert_eq!(short.message, format!("invalid option -- 'x'\n{USAGE}"));
        let command = parsed(&["launch", "web"]).unwrap_err();
        assert_eq!(command.message, format!("launch is no command of hull\n{USAGE}"));
        let none = parsed(&[]).unwrap_err();
        assert_eq!(none.message, USAGE);
    }

    #[test]
    fn a_bad_value_of_a_global_option_is_refused() {
        assert!(
            parsed(&["--log-format", "xml", "list"])
                .unwrap_err()
                .message
                .starts_with("invalid log-format: xml")
        );
        assert!(parsed(&["--rootless", "maybe", "list"]).is_err());
        assert!(parsed(&["--root"]).is_err());
    }

    #[test]
    fn help_is_a_command_and_an_option() {
        assert_eq!(command(&["help"]), Command::Help);
        assert_eq!(command(&["--help"]), Command::Help);
        assert_eq!(command(&["--version"]), Command::Version);
        assert_eq!(command(&["-v"]), Command::Version);
    }

    #[test]
    fn the_keeper_reads_the_line_create_starts_it_with() {
        let line =
            crate::hull::assemble::keeper_args("/run/hull", "web", 42, "/run/hull/web/mounts");
        let items: Vec<&str> = line[1..].iter().map(String::as_str).collect();
        let invocation = parsed(&items).unwrap();
        assert_eq!(invocation.global.root.as_deref(), Some("/run/hull"));
        assert_eq!(
            invocation.command,
            Command::Keeper { linuxd: 42, mounts: "/run/hull/web/mounts".into(), id: "web".into() }
        );
        assert!(!USAGE.contains("keeper"));
        assert!(parsed(&["keeper", "--linuxd", "4", "web"]).is_err());
    }

    #[test]
    fn network_create_remove_list_and_inspect() {
        let net = |items: &[&str]| match command(items) {
            Command::Network(network) => network,
            other => panic!("not network: {other:?}"),
        };
        assert_eq!(
            net(&[
                "network",
                "create",
                "lab",
                "--subnet",
                "10.89.0.0/24",
                "--subnet6=fd00:89::/64"
            ]),
            NetworkCommand::Create {
                name: "lab".into(),
                subnet: Some("10.89.0.0/24".into()),
                subnet6: Some("fd00:89::/64".into()),
            }
        );
        assert_eq!(
            net(&["network", "create", "--subnet6", "fd00:89::/64", "lab"]),
            NetworkCommand::Create {
                name: "lab".into(),
                subnet: None,
                subnet6: Some("fd00:89::/64".into()),
            }
        );
        assert_eq!(
            net(&["network", "remove", "lab"]),
            NetworkCommand::Remove { name: "lab".into() }
        );
        assert_eq!(net(&["network", "list"]), NetworkCommand::List);
        assert_eq!(
            net(&["network", "inspect", "lab"]),
            NetworkCommand::Inspect { name: "lab".into() }
        );
    }

    #[test]
    fn network_connect_and_disconnect_take_a_network_and_a_container() {
        let net = |items: &[&str]| match command(items) {
            Command::Network(network) => network,
            other => panic!("not network: {other:?}"),
        };
        assert_eq!(
            net(&["network", "connect", "lab", "web", "--ip", "10.89.0.7"]),
            NetworkCommand::Connect {
                name: "lab".into(),
                id: "web".into(),
                ip: Some("10.89.0.7".into()),
            }
        );
        assert_eq!(
            net(&["network", "connect", "lab", "web"]),
            NetworkCommand::Connect { name: "lab".into(), id: "web".into(), ip: None }
        );
        assert_eq!(
            net(&["network", "disconnect", "lab", "web"]),
            NetworkCommand::Disconnect { name: "lab".into(), id: "web".into() }
        );
    }

    #[test]
    fn network_publish_takes_one_operand_or_two_and_unpublish_a_host_port() {
        let net = |items: &[&str]| match command(items) {
            Command::Network(network) => network,
            other => panic!("not network: {other:?}"),
        };
        let tcp = |host, container, address| Publish {
            host,
            container,
            protocol: crate::hull::plan::Protocol::Tcp,
            address,
        };
        assert_eq!(
            net(&["network", "publish", "web", "8080:80"]),
            NetworkCommand::Publish { id: "web".into(), port: tcp(8080, 80, None) }
        );
        assert_eq!(
            net(&["network", "publish", "web", "8080", "80/udp"]),
            NetworkCommand::Publish {
                id: "web".into(),
                port: Publish { protocol: crate::hull::plan::Protocol::Udp, ..tcp(8080, 80, None) },
            }
        );
        assert_eq!(
            net(&["network", "publish", "web", "127.0.0.1:8080", "80"]),
            NetworkCommand::Publish {
                id: "web".into(),
                port: tcp(8080, 80, Some("127.0.0.1".parse().unwrap())),
            }
        );
        assert_eq!(
            net(&["network", "unpublish", "web", "8080/udp"]),
            NetworkCommand::Unpublish {
                id: "web".into(),
                port: Unpublish {
                    host: 8080,
                    protocol: crate::hull::plan::Protocol::Udp,
                    address: None,
                },
            }
        );
    }

    #[test]
    fn network_commands_with_the_wrong_operands_are_refused() {
        for items in [
            ["network"].as_slice(),
            &["network", "create"],
            &["network", "create", "a", "b"],
            &["network", "remove"],
            &["network", "list", "extra"],
            &["network", "inspect"],
            &["network", "connect", "lab"],
            &["network", "connect", "lab", "web", "--subnet", "10.0.0.0/8"],
            &["network", "create", "lab", "--ip", "10.0.0.1"],
            &["network", "disconnect", "lab"],
            &["network", "publish"],
            &["network", "publish", "web"],
            &["network", "publish", "web", "8080"],
            &["network", "publish", "web", "8080:80/sctp"],
            &["network", "publish", "web", "a", "b", "c"],
            &["network", "unpublish", "web"],
            &["network", "unpublish", "web", "0"],
            &["network", "dance", "x"],
        ] {
            assert!(parsed(items).is_err(), "{items:?}");
        }
    }
}
