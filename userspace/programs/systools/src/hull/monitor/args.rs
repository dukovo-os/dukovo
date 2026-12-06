// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! hull-monitor's command line, which is conmon 2.2.1's: every option
//! `cli.c` defines, read as GLib's option parser reads it, then checked as
//! `process_cli` and `configure_log_drivers` check it.
//!
//! GLib's rules, which Podman's argument lists rely on and which differ
//! from `getopt_long`:
//!
//! - a long option's value is the next argument whatever it starts with
//!   (`--runtime-arg --log-format=json`), or follows `=`;
//! - a short option's value is always the next argument, never the rest of
//!   its word, so `-cID` is the options `-c`, `-I` and `-D`;
//! - a flag takes no value, and `--terminal=x` is the flag all the same;
//! - `--api-version` is a flag: `--api-version 1` is the flag and a stray
//!   operand, and the flag means version 1;
//! - an operand is ignored, and so is everything after `--`.
//!
//! A failure is an [`ArgsError`] whose text is the line conmon prints, and
//! whose exit status is 1. The options Podman 6.2.1 passes are honored. The
//! others are parsed and kept, except those hull-monitor cannot serve:
//! `--seccomp-notify-socket` and the `journald` log driver are refused.
//!
//! Where to look: the table of command lines in this file's tests is one
//! row for each way Podman 6.2.1 starts conmon (`libpod/oci_conmon_common.go`
//! `sharedConmonArgs` and `createOCIContainer`, `oci_conmon_exec_common.go`
//! `startExec`).

use std::fmt;

/// The command line could not be used. Its text is the line conmon prints
/// before it exits with status 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgsError(String);

impl ArgsError {
    fn exit(message: impl fmt::Display) -> Self {
        ArgsError(format!("[conmon:e]: {message}"))
    }

    /// The error for a runtime path that is not executable, which the
    /// caller finds with `access(2)` and conmon words as `pexitf` does.
    pub fn runtime_path_invalid(path: &str, reason: &str) -> Self {
        ArgsError::exit(format!("Runtime path {path} is not valid {reason}"))
    }
}

impl fmt::Display for ArgsError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

impl std::error::Error for ArgsError {}

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invocation {
    /// Run a container or an exec session.
    Run(Box<Options>),
    /// Print this text and exit with status 0 (`--version`).
    Version(String),
    /// Print this text and exit with status 0 (`--help`, `-h`, `-?`).
    Help(String),
}

/// The log drivers `-l` named. `none` leaves no mark, as in conmon, where
/// `--log-driver journald --log-driver none` still logs to journald.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogDrivers {
    /// The `k8s-file` log's path.
    pub k8s_file: Option<String>,
    /// The container's streams stay the monitor's own: no log, no attach
    /// socket.
    pub passthrough: bool,
}

/// How much the monitor says about itself, as `--log-level` names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// `error`, `fatal` and `panic`.
    Exit,
    /// `warn` and `warning`, the default.
    #[default]
    Warn,
    /// `info`.
    Info,
    /// `debug`.
    Debug,
    /// `trace`.
    Trace,
}

/// The command line, read and checked. A field that conmon leaves unset
/// is `None` or empty here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// `--api-version`: 1 when the flag is given, else 0 (legacy).
    pub api_version: i32,
    /// `-t`: the container has a terminal.
    pub terminal: bool,
    /// `-i`: the container's standard input is a pipe from attached clients.
    pub stdin: bool,
    /// `--leave-stdin-open`: a client's end does not close the container's
    /// standard input.
    pub leave_stdin_open: bool,
    /// `--syslog`.
    pub syslog: bool,
    /// `-c`: the container's ID, which the runtime is given last.
    pub cid: String,
    /// `-u`: the container's UUID, or an exec session's ID. Only a legacy
    /// exec has none.
    pub cuuid: Option<String>,
    /// `-n`.
    pub name: Option<String>,
    /// `-r`: the OCI runtime.
    pub runtime: String,
    /// `-b`: the bundle. Empty only for a legacy exec; for create and
    /// restore it defaults to the working folder.
    pub bundle: String,
    /// `--persist-dir` (`-0`): where `exit` and `oom` go.
    pub persist_dir: Option<String>,
    /// `-p`, `--container-pidfile` and `--pidfile`: where the runtime
    /// writes the container's process ID, `pidfile-ID` in the working
    /// folder by default.
    pub container_pidfile: String,
    /// `-P`: where the monitor writes its own process ID.
    pub conmon_pidfile: Option<String>,
    /// `-s`: the runtime uses systemd for cgroups.
    pub systemd_cgroup: bool,
    /// `--no-pivot`.
    pub no_pivot: bool,
    /// `--exec-attach`: a client attaches to the exec session.
    pub exec_attach: bool,
    /// `--exec-process-spec`, which an exec must have.
    pub exec_process_spec: String,
    /// `-e`: an exec session, not a container.
    pub exec: bool,
    /// `--restore`: the checkpoint to restore.
    pub restore: Option<String>,
    /// `--runtime-opt` and `--restore-arg`, in the order given.
    pub runtime_opts: Vec<String>,
    /// `--runtime-arg`, in the order given.
    pub runtime_args: Vec<String>,
    /// `-l`, as every driver the options name.
    pub log_paths: Vec<String>,
    /// What `-l` came to.
    pub log: LogDrivers,
    /// `--exit-dir`.
    pub exit_dir: Option<String>,
    /// `--timeout` (`-T`) in seconds; 0 or less means none.
    pub timeout: i32,
    /// `--log-size-max`; 0 or less means no limit.
    pub log_size_max: i64,
    /// `--log-global-size-max`; 0 or less means no limit.
    pub log_global_size_max: i64,
    /// `--socket-dir-path`: where the attach socket's symlink goes when
    /// `--full-attach` is not given.
    pub socket_dir_path: String,
    /// `--no-new-keyring`.
    pub no_new_keyring: bool,
    /// `--exit-command`.
    pub exit_command: Option<String>,
    /// `--exit-command-arg`, in the order given.
    pub exit_command_args: Vec<String>,
    /// `--exit-delay` in seconds.
    pub exit_delay: i32,
    /// `--healthcheck-command`, hull-monitor's own: the program that runs
    /// one health check of the container ([`super::health`]).
    pub healthcheck_command: Option<String>,
    /// `--healthcheck-command-arg`, in the order given.
    pub healthcheck_command_args: Vec<String>,
    /// `--replace-listen-pid`.
    pub replace_listen_pid: bool,
    /// `--log-level`.
    pub log_level: LogLevel,
    /// `--log-tag`.
    pub log_tag: Option<String>,
    /// `--log-label`, in the order given.
    pub log_labels: Vec<String>,
    /// `--no-container-partial-message`.
    pub no_container_partial_message: bool,
    /// `--sync`: the monitor does not fork into the background.
    pub sync: bool,
    /// `--no-sync-log`.
    pub no_sync_log: bool,
    /// `--sdnotify-socket`.
    pub sdnotify_socket: Option<String>,
    /// `--full-attach`: the attach socket is `BUNDLE/attach`, whatever the
    /// path's length.
    pub full_attach: bool,
    /// `--seccomp-notify-socket`, which is refused.
    pub seccomp_notify_socket: Option<String>,
    /// `--seccomp-notify-plugins`.
    pub seccomp_notify_plugins: Option<String>,
    /// `--log-rotate`: a full log is rotated, not truncated.
    pub log_rotate: bool,
    /// `--log-max-files`: the backups a rotation keeps.
    pub log_max_files: i32,
    /// `--log-allowlist-dir`.
    pub log_allowlist_dirs: Vec<String>,
    /// What conmon warns of at start, as the lines it prints.
    pub warnings: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            api_version: 0,
            terminal: false,
            stdin: false,
            leave_stdin_open: false,
            syslog: false,
            cid: String::new(),
            cuuid: None,
            name: None,
            runtime: String::new(),
            bundle: String::new(),
            persist_dir: None,
            container_pidfile: String::new(),
            conmon_pidfile: None,
            systemd_cgroup: false,
            no_pivot: false,
            exec_attach: false,
            exec_process_spec: String::new(),
            exec: false,
            restore: None,
            runtime_opts: Vec::new(),
            runtime_args: Vec::new(),
            log_paths: Vec::new(),
            log: LogDrivers::default(),
            exit_dir: None,
            timeout: 0,
            log_size_max: -1,
            log_global_size_max: -1,
            socket_dir_path: String::from("/var/run/crio"),
            no_new_keyring: false,
            exit_command: None,
            exit_command_args: Vec::new(),
            exit_delay: 0,
            healthcheck_command: None,
            healthcheck_command_args: Vec::new(),
            replace_listen_pid: false,
            log_level: LogLevel::Warn,
            log_tag: None,
            log_labels: Vec::new(),
            no_container_partial_message: false,
            sync: false,
            no_sync_log: false,
            sdnotify_socket: None,
            full_attach: false,
            seccomp_notify_socket: None,
            seccomp_notify_plugins: None,
            log_rotate: false,
            log_max_files: 1,
            log_allowlist_dirs: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

/// The text `--version` prints. Podman reads the number after `conmon
/// version`.
const VERSION_TEXT: &str = "conmon version 2.2.1\ncommit: hull-monitor\n";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Flag,
    Text,
    TextList,
    Int,
    Int64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Id {
    ApiVersion,
    Bundle,
    Cid,
    ConmonPidfile,
    ContainerPidfile,
    Cuuid,
    Exec,
    ExecAttach,
    ExecProcessSpec,
    ExitCommand,
    ExitCommandArg,
    ExitDelay,
    ExitDir,
    LeaveStdinOpen,
    LogLevel,
    LogPath,
    LogSizeMax,
    LogGlobalSizeMax,
    LogTag,
    LogLabel,
    NoContainerPartialMessage,
    Name,
    NoNewKeyring,
    NoPivot,
    NoSyncLog,
    PersistDir,
    ReplaceListenPid,
    Restore,
    RuntimeOpt,
    Runtime,
    RuntimeArg,
    SdnotifySocket,
    SocketDirPath,
    Stdin,
    Sync,
    Syslog,
    SystemdCgroup,
    Terminal,
    Timeout,
    Version,
    FullAttach,
    SeccompNotifySocket,
    SeccompNotifyPlugins,
    LogRotate,
    LogMaxFiles,
    LogAllowlistDir,
    HealthcheckCommand,
    HealthcheckCommandArg,
}

struct Entry {
    long: &'static str,
    short: Option<char>,
    kind: Kind,
    id: Id,
    hidden: bool,
    help: &'static str,
}

const fn entry(
    long: &'static str,
    short: Option<char>,
    kind: Kind,
    id: Id,
    help: &'static str,
) -> Entry {
    Entry { long, short, kind, id, hidden: false, help }
}

const fn hidden(long: &'static str, kind: Kind, id: Id, help: &'static str) -> Entry {
    Entry { long, short: None, kind, id, hidden: true, help }
}

/// The options in the order `cli.c` lists them.
const ENTRIES: &[Entry] = &[
    entry("api-version", None, Kind::Flag, Id::ApiVersion, "Conmon API version to use"),
    entry("bundle", Some('b'), Kind::Text, Id::Bundle, "Location of the OCI Bundle path"),
    entry("cid", Some('c'), Kind::Text, Id::Cid, "Identification of Container"),
    entry(
        "conmon-pidfile",
        Some('P'),
        Kind::Text,
        Id::ConmonPidfile,
        "PID file for the conmon process",
    ),
    entry(
        "container-pidfile",
        Some('p'),
        Kind::Text,
        Id::ContainerPidfile,
        "PID file for the initial pid inside of container",
    ),
    entry("cuuid", Some('u'), Kind::Text, Id::Cuuid, "Container UUID"),
    entry("exec", Some('e'), Kind::Flag, Id::Exec, "Exec a command into a running container"),
    entry("exec-attach", None, Kind::Flag, Id::ExecAttach, "Attach to an exec session"),
    entry(
        "exec-process-spec",
        None,
        Kind::Text,
        Id::ExecProcessSpec,
        "Path to the process spec for execution",
    ),
    entry(
        "exit-command",
        None,
        Kind::Text,
        Id::ExitCommand,
        "Path to the program to execute when the container terminates its execution",
    ),
    entry(
        "exit-command-arg",
        None,
        Kind::TextList,
        Id::ExitCommandArg,
        "Additional arg to pass to the exit command.  Can be specified multiple times",
    ),
    entry(
        "exit-delay",
        None,
        Kind::Int,
        Id::ExitDelay,
        "Delay before invoking the exit command (in seconds)",
    ),
    entry(
        "exit-dir",
        None,
        Kind::Text,
        Id::ExitDir,
        "Path to the directory where exit files are written",
    ),
    entry(
        "leave-stdin-open",
        None,
        Kind::Flag,
        Id::LeaveStdinOpen,
        "Leave stdin open when attached client disconnects",
    ),
    entry("log-level", None, Kind::Text, Id::LogLevel, "Print debug logs based on log level"),
    entry("log-path", Some('l'), Kind::TextList, Id::LogPath, "Log file path"),
    entry("log-size-max", None, Kind::Int64, Id::LogSizeMax, "Maximum size of log file"),
    entry(
        "log-global-size-max",
        None,
        Kind::Int64,
        Id::LogGlobalSizeMax,
        "Maximum size of all log files",
    ),
    entry("log-tag", None, Kind::Text, Id::LogTag, "Additional tag to use for logging"),
    entry(
        "log-label",
        None,
        Kind::TextList,
        Id::LogLabel,
        "Additional label to include in logs. Can be specified multiple times",
    ),
    entry(
        "no-container-partial-message",
        None,
        Kind::Flag,
        Id::NoContainerPartialMessage,
        "Do not set CONTAINER_PARTIAL_MESSAGE=true for partial lines in journald logs (journald \
         driver only)",
    ),
    entry("name", Some('n'), Kind::Text, Id::Name, "Container name"),
    entry(
        "no-new-keyring",
        None,
        Kind::Flag,
        Id::NoNewKeyring,
        "Do not create a new session keyring for the container",
    ),
    entry("no-pivot", None, Kind::Flag, Id::NoPivot, "Do not use pivot_root"),
    entry(
        "no-sync-log",
        None,
        Kind::Flag,
        Id::NoSyncLog,
        "Do not manually call sync on logs after container shutdown",
    ),
    entry(
        "persist-dir",
        Some('0'),
        Kind::Text,
        Id::PersistDir,
        "Persistent directory for a container that can be used for storing container data",
    ),
    hidden("pidfile", Kind::Text, Id::ContainerPidfile, "PID file (DEPRECATED)"),
    entry(
        "replace-listen-pid",
        None,
        Kind::Flag,
        Id::ReplaceListenPid,
        "Replace listen pid if set for oci-runtime pid",
    ),
    entry("restore", None, Kind::Text, Id::Restore, "Restore a container from a checkpoint"),
    hidden(
        "restore-arg",
        Kind::TextList,
        Id::RuntimeOpt,
        "Additional arg to pass to the restore command. Can be specified multiple times. \
         (DEPRECATED)",
    ),
    entry(
        "runtime",
        Some('r'),
        Kind::Text,
        Id::Runtime,
        "Path to store runtime data for the container",
    ),
    entry(
        "runtime-arg",
        None,
        Kind::TextList,
        Id::RuntimeArg,
        "Additional arg to pass to the runtime. Can be specified multiple times",
    ),
    entry(
        "runtime-opt",
        None,
        Kind::TextList,
        Id::RuntimeOpt,
        "Additional opts to pass to the restore or exec command. Can be specified multiple times",
    ),
    entry(
        "sdnotify-socket",
        None,
        Kind::Text,
        Id::SdnotifySocket,
        "Path to the host's sd-notify socket to relay messages to",
    ),
    entry(
        "socket-dir-path",
        None,
        Kind::Text,
        Id::SocketDirPath,
        "Location of container attach sockets",
    ),
    entry(
        "stdin",
        Some('i'),
        Kind::Flag,
        Id::Stdin,
        "Open up a pipe to pass stdin to the container",
    ),
    entry(
        "sync",
        None,
        Kind::Flag,
        Id::Sync,
        "Keep the main conmon process as its child by only forking once",
    ),
    entry(
        "syslog",
        None,
        Kind::Flag,
        Id::Syslog,
        "Log to syslog (use with cgroupfs cgroup manager)",
    ),
    entry(
        "systemd-cgroup",
        Some('s'),
        Kind::Flag,
        Id::SystemdCgroup,
        "Enable systemd cgroup manager, rather then use the cgroupfs directly",
    ),
    entry(
        "terminal",
        Some('t'),
        Kind::Flag,
        Id::Terminal,
        "Allocate a pseudo-TTY. The default is false",
    ),
    entry(
        "timeout",
        Some('T'),
        Kind::Int,
        Id::Timeout,
        "Kill container after specified timeout in seconds.",
    ),
    entry("version", None, Kind::Flag, Id::Version, "Print the version and exit"),
    entry(
        "full-attach",
        None,
        Kind::Flag,
        Id::FullAttach,
        "Don't truncate the path to the attach socket. This option causes conmon to ignore \
         --socket-dir-path",
    ),
    entry(
        "seccomp-notify-socket",
        None,
        Kind::Text,
        Id::SeccompNotifySocket,
        "Path to the socket where the seccomp notification fd is received",
    ),
    entry(
        "seccomp-notify-plugins",
        None,
        Kind::Text,
        Id::SeccompNotifyPlugins,
        "Plugins to use for managing the seccomp notifications",
    ),
    entry(
        "log-rotate",
        None,
        Kind::Flag,
        Id::LogRotate,
        "Enable log rotation instead of truncation when log-size-max is reached",
    ),
    entry(
        "log-max-files",
        None,
        Kind::Int,
        Id::LogMaxFiles,
        "Number of backup log files to keep (default: 1)",
    ),
    entry("log-allowlist-dir", None, Kind::TextList, Id::LogAllowlistDir, "Allowed log directory"),
    entry(
        "healthcheck-command",
        None,
        Kind::Text,
        Id::HealthcheckCommand,
        "Path to the program that runs one health check of the container",
    ),
    entry(
        "healthcheck-command-arg",
        None,
        Kind::TextList,
        Id::HealthcheckCommandArg,
        "Additional arg to pass to the health check command.  Can be specified multiple times",
    ),
];

/// The options as the parser has them, and whether `--version` was seen.
#[derive(Default)]
struct State {
    options: Options,
    version: bool,
    log_level_name: Option<String>,
}

/// Reads `args`, which exclude the program's name, and checks them as
/// conmon does. `cwd` is the working folder, where the bundle and the
/// container's pid file default to.
///
/// # Errors
///
/// An [`ArgsError`] with the line conmon prints when the line is not one
/// it accepts, or one hull-monitor refuses.
pub fn parse(args: &[String], cwd: &str) -> Result<Invocation, ArgsError> {
    let mut state = State::default();
    let mut index = 0;
    let mut options_end = false;
    while index < args.len() {
        let arg = &args[index];
        if arg.len() < 2 || !arg.starts_with('-') || options_end {
            // An operand. conmon takes no operands and ignores them, which
            // is how `--api-version 1` works.
            index += 1;
            continue;
        }
        if let Some(name) = arg.strip_prefix("--") {
            if name.is_empty() {
                options_end = true;
            } else if name == "help" || name == "help-all" {
                return Ok(Invocation::Help(help_text()));
            } else {
                index = long_option(args, index, name, &mut state)?;
            }
        } else {
            match short_options(args, index, &mut state)? {
                Some(next) => index = next,
                None => return Ok(Invocation::Help(help_text())),
            }
        }
        index += 1;
    }
    if state.version {
        return Ok(Invocation::Version(VERSION_TEXT.to_owned()));
    }
    check(state.options, state.log_level_name.as_deref(), cwd)
        .map(|options| Invocation::Run(Box::new(options)))
}

fn parse_failure(message: impl fmt::Display) -> ArgsError {
    ArgsError(format!("conmon: option parsing failed: {message}"))
}

/// Handles `--name`, `--name=value` or `--name value` at `index`, and gives
/// the index of the last argument it used.
fn long_option(
    args: &[String],
    mut index: usize,
    name: &str,
    state: &mut State,
) -> Result<usize, ArgsError> {
    let found = ENTRIES.iter().find(|entry| {
        let rest = name.strip_prefix(entry.long);
        (entry.kind == Kind::Flag && name == entry.long)
            || rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
    });
    let Some(entry) = found else {
        return Err(parse_failure(format!("Unknown option {}", args[index])));
    };
    let option_name = format!("--{}", entry.long);
    let attached = name[entry.long.len()..].strip_prefix('=');
    let value = if entry.kind == Kind::Flag {
        None
    } else if let Some(value) = attached {
        Some(value)
    } else if index + 1 < args.len() {
        index += 1;
        Some(args[index].as_str())
    } else {
        return Err(parse_failure(format!("Missing argument for {option_name}")));
    };
    apply(state, entry, value, &option_name).map_err(parse_failure)?;
    Ok(index)
}

/// Handles a word of short options at `index`. It gives the index of the
/// last argument used, or `None` for the help options.
fn short_options(
    args: &[String],
    index: usize,
    state: &mut State,
) -> Result<Option<usize>, ArgsError> {
    let mut last = index;
    for letter in args[index][1..].chars() {
        if letter == '?' || letter == 'h' {
            return Ok(None);
        }
        let Some(entry) = ENTRIES.iter().find(|entry| entry.short == Some(letter)) else {
            return Err(parse_failure(format!("Unknown option {}", args[index])));
        };
        let option_name = format!("-{letter}");
        let value = if entry.kind == Kind::Flag {
            None
        } else if last > index {
            return Err(parse_failure(format!("Error parsing option {option_name}")));
        } else if index + 1 < args.len() {
            last = index + 1;
            Some(args[last].as_str())
        } else {
            return Err(parse_failure(format!("Missing argument for {option_name}")));
        };
        apply(state, entry, value, &option_name).map_err(parse_failure)?;
    }
    Ok(Some(last))
}

fn apply(
    state: &mut State,
    entry: &Entry,
    value: Option<&str>,
    option_name: &str,
) -> Result<(), String> {
    let options = &mut state.options;
    let text = value.unwrap_or_default().to_owned();
    match entry.id {
        Id::ApiVersion => options.api_version = 1,
        Id::Bundle => options.bundle = text,
        Id::Cid => options.cid = text,
        Id::ConmonPidfile => options.conmon_pidfile = Some(text),
        Id::ContainerPidfile => options.container_pidfile = text,
        Id::Cuuid => options.cuuid = Some(text),
        Id::Exec => options.exec = true,
        Id::ExecAttach => options.exec_attach = true,
        Id::ExecProcessSpec => options.exec_process_spec = text,
        Id::ExitCommand => options.exit_command = Some(text),
        Id::ExitCommandArg => options.exit_command_args.push(text),
        Id::ExitDelay => options.exit_delay = number_int(&text, option_name)?,
        Id::ExitDir => options.exit_dir = Some(text),
        Id::HealthcheckCommand => options.healthcheck_command = Some(text),
        Id::HealthcheckCommandArg => options.healthcheck_command_args.push(text),
        Id::LeaveStdinOpen => options.leave_stdin_open = true,
        Id::LogLevel => state.log_level_name = Some(text),
        Id::LogPath => options.log_paths.push(text),
        Id::LogSizeMax => options.log_size_max = number_int64(&text, option_name)?,
        Id::LogGlobalSizeMax => options.log_global_size_max = number_int64(&text, option_name)?,
        Id::LogTag => options.log_tag = Some(text),
        Id::LogLabel => options.log_labels.push(text),
        Id::NoContainerPartialMessage => options.no_container_partial_message = true,
        Id::Name => options.name = Some(text),
        Id::NoNewKeyring => options.no_new_keyring = true,
        Id::NoPivot => options.no_pivot = true,
        Id::NoSyncLog => options.no_sync_log = true,
        Id::PersistDir => options.persist_dir = Some(text),
        Id::ReplaceListenPid => options.replace_listen_pid = true,
        Id::Restore => options.restore = Some(text),
        Id::RuntimeOpt => options.runtime_opts.push(text),
        Id::Runtime => options.runtime = text,
        Id::RuntimeArg => options.runtime_args.push(text),
        Id::SdnotifySocket => options.sdnotify_socket = Some(text),
        Id::SocketDirPath => options.socket_dir_path = text,
        Id::Stdin => options.stdin = true,
        Id::Sync => options.sync = true,
        Id::Syslog => options.syslog = true,
        Id::SystemdCgroup => options.systemd_cgroup = true,
        Id::Terminal => options.terminal = true,
        Id::Timeout => options.timeout = number_int(&text, option_name)?,
        Id::Version => state.version = true,
        Id::FullAttach => options.full_attach = true,
        Id::SeccompNotifySocket => options.seccomp_notify_socket = Some(text),
        Id::SeccompNotifyPlugins => options.seccomp_notify_plugins = Some(text),
        Id::LogRotate => options.log_rotate = true,
        Id::LogMaxFiles => options.log_max_files = number_int(&text, option_name)?,
        Id::LogAllowlistDir => options.log_allowlist_dirs.push(text),
    }
    Ok(())
}

enum NumberError {
    Syntax,
    Range,
}

/// `strtol` with base 0, as GLib calls it: leading white space, a sign,
/// then `0x` for hexadecimal, a leading `0` for octal, else decimal, and
/// nothing after the digits.
fn number(text: &str) -> Result<i64, NumberError> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() && matches!(bytes[at], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        at += 1;
    }
    let negative = bytes.get(at) == Some(&b'-');
    if matches!(bytes.get(at), Some(b'-' | b'+')) {
        at += 1;
    }
    let hexadecimal = matches!(bytes.get(at..at + 2), Some([b'0', b'x' | b'X']))
        && bytes.get(at + 2).is_some_and(u8::is_ascii_hexdigit);
    let radix = if hexadecimal {
        at += 2;
        16
    } else if bytes.get(at) == Some(&b'0') {
        8
    } else {
        10
    };
    let first_digit = at;
    let mut magnitude: u128 = 0;
    let mut too_big = false;
    while let Some(digit) = bytes.get(at).and_then(|byte| char::from(*byte).to_digit(radix)) {
        match magnitude.checked_mul(u128::from(radix)) {
            Some(shifted) if shifted <= u128::from(u64::MAX) => {
                magnitude = shifted + u128::from(digit);
            }
            _ => too_big = true,
        }
        at += 1;
    }
    if at == first_digit || at != bytes.len() {
        return Err(NumberError::Syntax);
    }
    let limit = if negative {
        u128::from(i64::MIN.unsigned_abs())
    } else {
        u128::from(i64::MAX.unsigned_abs())
    };
    if too_big || magnitude > limit {
        return Err(NumberError::Range);
    }
    let magnitude = i128::try_from(magnitude).map_err(|_| NumberError::Range)?;
    i64::try_from(if negative { -magnitude } else { magnitude }).map_err(|_| NumberError::Range)
}

fn number_int64(text: &str, option_name: &str) -> Result<i64, String> {
    number(text).map_err(|error| number_message(&error, text, option_name))
}

fn number_int(text: &str, option_name: &str) -> Result<i32, String> {
    let wide = number(text).map_err(|error| number_message(&error, text, option_name))?;
    i32::try_from(wide).map_err(|_| number_message(&NumberError::Range, text, option_name))
}

fn number_message(error: &NumberError, text: &str, option_name: &str) -> String {
    match error {
        NumberError::Syntax => {
            format!("Cannot parse integer value \u{201c}{text}\u{201d} for {option_name}")
        }
        NumberError::Range => {
            format!("Integer value \u{201c}{text}\u{201d} for {option_name} out of range")
        }
    }
}

fn log_level(name: &str) -> Result<LogLevel, ArgsError> {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "error" | "fatal" | "panic" => Ok(LogLevel::Exit),
        "warn" | "warning" => Ok(LogLevel::Warn),
        "info" => Ok(LogLevel::Info),
        "debug" => Ok(LogLevel::Debug),
        "trace" => Ok(LogLevel::Trace),
        _ => Err(ArgsError::exit(format!("No such log level {name}"))),
    }
}

fn help_text() -> String {
    let mut text = String::from(
        "Usage:\n  conmon [OPTION\u{2026}] - conmon utility\n\nHelp Options:\n  -h, --help    \
         Show help options\n\nApplication Options:\n",
    );
    for entry in ENTRIES.iter().filter(|entry| !entry.hidden) {
        let short = entry.short.map_or_else(String::new, |letter| format!("-{letter}, "));
        let value = if entry.kind == Kind::Flag { "" } else { "=ARG" };
        text.push_str(&format!("  {short}--{}{value}  {}\n", entry.long, entry.help));
    }
    text
}

/// The checks `initialize_cli` and `process_cli` make once the line is
/// read, in their order, and the defaults they fill in.
fn check(
    mut options: Options,
    log_level_name: Option<&str>,
    cwd: &str,
) -> Result<Options, ArgsError> {
    if options.log_max_files < 0 {
        return Err(ArgsError(format!(
            "conmon: log-max-files must be non-negative, got {}",
            options.log_max_files
        )));
    }
    if options.log_rotate && options.log_max_files == 0 {
        return Err(ArgsError(format!(
            "conmon: log-max-files must be at least 1 when log-rotate is enabled, got {}",
            options.log_max_files
        )));
    }
    // An empty container ID, runtime or process spec can never work, so it
    // counts as absent where conmon would take it as given.
    if options.cid.is_empty() {
        return Err(ArgsError(String::from("conmon: Container ID not provided. Use --cid")));
    }
    if let Some(name) = log_level_name {
        options.log_level = log_level(name)?;
    }
    if options.restore.is_some() && options.exec {
        return Err(ArgsError::exit("Cannot use 'exec' and 'restore' at the same time"));
    }
    if !options.exec && options.exec_attach {
        return Err(ArgsError::exit("Attach can only be specified with exec"));
    }
    if options.api_version < 1 && options.exec_attach {
        return Err(ArgsError::exit("Attach can only be specified for a non-legacy exec session"));
    }
    if options.cuuid.is_none() && (!options.exec || options.api_version >= 1) {
        return Err(ArgsError::exit("Container UUID not provided. Use --cuuid"));
    }
    if options.runtime.is_empty() {
        return Err(ArgsError::exit("Runtime path not provided. Use --runtime"));
    }
    if options.exec && options.exec_process_spec.is_empty() {
        return Err(ArgsError::exit(
            "Exec process spec path not provided. Use --exec-process-spec",
        ));
    }
    if options.bundle.is_empty() && !options.exec {
        cwd.clone_into(&mut options.bundle);
    }
    if options.exit_delay < 0 {
        return Err(ArgsError::exit(
            "Delay before invoking exit command must be greater than or equal to 0",
        ));
    }
    if options.container_pidfile.is_empty() {
        options.container_pidfile = format!("{cwd}/pidfile-{}", options.cid);
    }
    check_logs(&mut options)?;
    if options.seccomp_notify_socket.is_some() {
        return Err(ArgsError::exit("seccomp support not present"));
    }
    Ok(options)
}

/// `configure_log_drivers`, less the driver hull-monitor refuses.
fn check_logs(options: &mut Options) -> Result<(), ArgsError> {
    if options.log_paths.is_empty() {
        return Err(ArgsError::exit("Log driver not provided. Use --log-path"));
    }
    let mut journald = false;
    for config in &options.log_paths {
        match log_driver(config)? {
            Driver::Ignored => {}
            Driver::Passthrough => options.log.passthrough = true,
            Driver::Journald => journald = true,
            Driver::K8sFile(path) => options.log.k8s_file = Some(path),
        }
    }
    if journald {
        return Err(ArgsError::exit(
            "The journald log driver is not available: Dukovo has no journal yet. Use k8s-file, \
             none or passthrough",
        ));
    }
    if options.log.k8s_file.is_some() {
        if options.log_tag.is_some() {
            return Err(ArgsError::exit("k8s-file doesn't support --log-tag"));
        }
        if !options.log_labels.is_empty() {
            return Err(ArgsError::exit("k8s-file doesn't support --log-label"));
        }
    }
    if options.no_container_partial_message {
        options.warnings.push(String::from(
            "[conmon:w]: --no-container-partial-message has no effect without journald log driver",
        ));
    }
    Ok(())
}

enum Driver {
    Ignored,
    Passthrough,
    Journald,
    K8sFile(String),
}

/// `parse_log_path`: a `-l` value is `DRIVER:PATH`, a bare path (the
/// `k8s-file` driver), or `:PATH`. conmon splits it with `strtok`, so empty
/// parts vanish and a path holding a colon ends at it.
fn log_driver(config: &str) -> Result<Driver, ArgsError> {
    let mut parts = config.split(':').filter(|part| !part.is_empty());
    let first = parts.next();
    let second = parts.next();
    let (driver, path) = match (first, second) {
        (None, _) => return Err(ArgsError::exit("log-path must not be empty")),
        (Some(path), None) if config.starts_with(':') => ("k8s-file", Some(path)),
        (Some(driver), path) => (driver, path),
    };
    match driver {
        "off" | "null" | "none" => Ok(Driver::Ignored),
        "passthrough" => Ok(Driver::Passthrough),
        "journald" => Ok(Driver::Journald),
        "k8s-file" => path
            .map(|path| Driver::K8sFile(path.to_owned()))
            .ok_or_else(|| ArgsError::exit("k8s-file requires a filename")),
        _ if path.is_none() && !config.contains(':') => Ok(Driver::K8sFile(driver.to_owned())),
        _ => Err(ArgsError::exit(format!("No such log driver {driver}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CWD: &str = "/run/work";

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn run(args: &[&str]) -> Options {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, CWD) {
            Ok(Invocation::Run(options)) => *options,
            other => panic!("{args:?} gave {other:?}"),
        }
    }

    fn refused(args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, CWD) {
            Err(error) => error.to_string(),
            Ok(other) => panic!("{args:?} was accepted: {other:?}"),
        }
    }

    /// What `sharedConmonArgs` builds for a container, with the log driver
    /// argument `LOG`.
    fn shared(log: &str) -> Vec<&str> {
        let mut args =
            vec!["--api-version", "1", "-c", "ctr1", "-u", "ctr1", "-r", "/usr/bin/crun"];
        args.extend(["-b", "/run/ctr1", "-p", "/run/ctr1/pidfile", "-n", "web"]);
        args.extend(["--exit-dir", "/run/exits", "--persist-dir", "/run/persist/ctr1"]);
        args.extend(["--full-attach", "-l", log, "--log-level", "warning", "--syslog"]);
        args
    }

    #[test]
    fn a_container_create_as_podman_builds_it() {
        let mut args = shared("k8s-file:/var/log/ctr1.log");
        args.extend(["--log-size-max", "1048576", "--no-new-keyring"]);
        args.extend(["--exit-command", "/usr/bin/podman"]);
        args.extend(["--exit-command-arg", "--root", "--exit-command-arg", "/var/lib/c"]);
        args.extend(["--exit-command-arg", "container", "--exit-command-arg", "cleanup"]);
        args.extend(["--exit-command-arg", "ctr1"]);
        let options = run(&args);
        assert_eq!(options.api_version, 1);
        assert_eq!(options.cid, "ctr1");
        assert_eq!(options.cuuid.as_deref(), Some("ctr1"));
        assert_eq!(options.runtime, "/usr/bin/crun");
        assert_eq!(options.bundle, "/run/ctr1");
        assert_eq!(options.container_pidfile, "/run/ctr1/pidfile");
        assert_eq!(options.name.as_deref(), Some("web"));
        assert_eq!(options.exit_dir.as_deref(), Some("/run/exits"));
        assert_eq!(options.persist_dir.as_deref(), Some("/run/persist/ctr1"));
        assert!(options.full_attach && options.syslog && options.no_new_keyring);
        assert_eq!(options.log.k8s_file.as_deref(), Some("/var/log/ctr1.log"));
        assert_eq!(options.log_level, LogLevel::Warn);
        assert_eq!(options.log_size_max, 1_048_576);
        assert_eq!(options.exit_command.as_deref(), Some("/usr/bin/podman"));
        assert_eq!(options.exit_command_args, words("--root /var/lib/c container cleanup ctr1"));
        assert!(!options.terminal && !options.stdin && !options.exec);
        assert_eq!(options.timeout, 0);
        assert_eq!(options.healthcheck_command, None);
    }

    #[test]
    fn a_container_with_a_health_check_has_the_command_that_runs_one() {
        let mut args = shared("passthrough");
        args.extend(["--healthcheck-command", "/usr/bin/podman"]);
        for arg in ["--root", "/var/lib/c", "healthcheck", "run", "--ignore-result", "ctr1"] {
            args.extend(["--healthcheck-command-arg", arg]);
        }
        let options = run(&args);
        assert_eq!(options.healthcheck_command.as_deref(), Some("/usr/bin/podman"));
        assert_eq!(
            options.healthcheck_command_args,
            words("--root /var/lib/c healthcheck run --ignore-result ctr1")
        );
    }

    #[test]
    fn a_container_with_a_terminal_a_timeout_and_the_extras() {
        let mut args = shared("k8s-file:/var/log/ctr1.log");
        args.extend(["-s", "--runtime-arg", "--root", "--runtime-arg", "/run/crun"]);
        args.extend(["--sdnotify-socket=/run/notify.sock", "-t", "--timeout=30"]);
        args.extend(["--conmon-pidfile", "/run/ctr1/conmon.pid", "--no-pivot"]);
        args.extend(["--exit-command", "/usr/bin/podman"]);
        let options = run(&args);
        assert!(options.systemd_cgroup && options.terminal && options.no_pivot);
        assert_eq!(options.runtime_args, words("--root /run/crun"));
        assert_eq!(options.sdnotify_socket.as_deref(), Some("/run/notify.sock"));
        assert_eq!(options.timeout, 30);
        assert_eq!(options.conmon_pidfile.as_deref(), Some("/run/ctr1/conmon.pid"));
    }

    #[test]
    fn a_container_with_stdin_and_the_oci_log_and_no_cgroups() {
        let mut args = shared("none");
        args.extend(["--runtime-arg", "--log-format=json", "--runtime-arg", "--log"]);
        args.extend(["--runtime-arg=/run/ctr1/oci-log"]);
        args.extend(["--runtime-arg", "--cgroup-manager", "--runtime-arg", "disabled", "-i"]);
        let options = run(&args);
        assert!(options.stdin && !options.terminal);
        assert_eq!(options.log, LogDrivers::default());
        assert_eq!(
            options.runtime_args,
            words("--log-format=json --log /run/ctr1/oci-log --cgroup-manager disabled")
        );
    }

    #[test]
    fn a_container_that_passes_its_streams_through() {
        let options = run(&shared("passthrough"));
        assert!(options.log.passthrough);
        assert_eq!(options.log.k8s_file, None);
    }

    #[test]
    fn a_container_that_keeps_descriptors_for_the_runtime() {
        let mut args = shared("none");
        args.extend(["--runtime-opt", "--preserve-fds", "--runtime-opt", "3"]);
        let options = run(&args);
        assert_eq!(options.runtime_opts, words("--preserve-fds 3"));
    }

    #[test]
    fn a_restore_as_podman_builds_it() {
        let mut args = shared("k8s-file:/var/log/ctr1.log");
        args.extend(["--restore", "/var/lib/c/checkpoint", "--runtime-opt", "--tcp-established"]);
        args.extend(["--runtime-opt", "--file-locks", "--runtime-opt", "--lsm-profile=selinux:p"]);
        let options = run(&args);
        assert_eq!(options.restore.as_deref(), Some("/var/lib/c/checkpoint"));
        assert_eq!(
            options.runtime_opts,
            words("--tcp-established --file-locks --lsm-profile=selinux:p")
        );
    }

    /// `startExec` with `sharedConmonArgs` for a session `SESSION`, which
    /// logs nowhere.
    fn exec_line(extra: &[&'static str]) -> Vec<&'static str> {
        let mut args =
            vec!["--api-version", "1", "-c", "ctr1", "-u", "session9", "-r", "/usr/bin/crun"];
        args.extend(["-b", "/run/ctr1/exec/session9", "-p", "/run/ctr1/exec/session9/pidfile"]);
        args.extend(["-n", "web", "--exit-dir", "/run/ctr1/exec/session9/exit"]);
        args.extend(["--persist-dir", "/run/persist/session9", "--full-attach"]);
        args.extend(["-l", "none", "--log-level", "debug", "--syslog"]);
        args.extend(extra);
        args.extend([
            "-e",
            "--exec-attach",
            "--exec-process-spec",
            "/run/ctr1/exec/session9/process.json",
        ]);
        args
    }

    #[test]
    fn an_exec_with_attach_as_podman_builds_it() {
        let options = run(&exec_line(&["-t", "-i"]));
        assert!(options.exec && options.exec_attach && options.terminal && options.stdin);
        assert_eq!(options.cid, "ctr1");
        assert_eq!(options.cuuid.as_deref(), Some("session9"));
        assert_eq!(options.log_level, LogLevel::Debug);
        assert_eq!(options.exec_process_spec, "/run/ctr1/exec/session9/process.json");
        assert_eq!(options.log, LogDrivers::default());
    }

    #[test]
    fn an_exec_with_runtime_options_and_an_exit_command_with_a_delay() {
        let options = run(&exec_line(&[
            "--runtime-opt",
            "--preserve-fds",
            "--runtime-opt",
            "2",
            "--exit-command",
            "/usr/bin/podman",
            "--exit-command-arg",
            "exec",
            "--exit-command-arg",
            "cleanup",
            "--exit-delay",
            "5",
        ]));
        assert_eq!(options.runtime_opts, words("--preserve-fds 2"));
        assert_eq!(options.exit_command_args, words("exec cleanup"));
        assert_eq!(options.exit_delay, 5);
    }

    #[test]
    fn an_exec_without_input_has_no_stdin() {
        let options = run(&exec_line(&[]));
        assert!(!options.stdin && !options.terminal);
    }

    #[test]
    fn a_legacy_exec_needs_no_uuid_and_no_bundle() {
        let options = run(&[
            "-c",
            "ctr1",
            "-r",
            "/usr/bin/crun",
            "-l",
            "none",
            "-e",
            "--exec-process-spec",
            "/p.json",
        ]);
        assert!(options.exec);
        assert_eq!(options.api_version, 0);
        assert_eq!(options.cuuid, None);
        assert_eq!(options.bundle, "");
        assert_eq!(options.container_pidfile, "/run/work/pidfile-ctr1");
    }

    #[test]
    fn the_bundle_and_pid_file_default_to_the_working_folder() {
        let options = run(&["-c", "c1", "-u", "u1", "-r", "/r", "-l", "none"]);
        assert_eq!(options.bundle, "/run/work");
        assert_eq!(options.container_pidfile, "/run/work/pidfile-c1");
    }

    #[test]
    fn each_option_in_both_forms_gives_the_same_options() {
        let long = run(&[
            "--cid",
            "c",
            "--cuuid",
            "u",
            "--runtime",
            "/r",
            "--log-path",
            "none",
            "--bundle",
            "/b",
            "--container-pidfile",
            "/p",
            "--name",
            "n",
            "--persist-dir",
            "/x",
            "--conmon-pidfile",
            "/cp",
            "--stdin",
            "--terminal",
            "--systemd-cgroup",
            "--timeout",
            "7",
        ]);
        let short = run(&[
            "-c", "c", "-u", "u", "-r", "/r", "-l", "none", "-b", "/b", "-p", "/p", "-n", "n",
            "-0", "/x", "-P", "/cp", "-i", "-t", "-s", "-T", "7",
        ]);
        assert_eq!(long, short);
        let equals = run(&[
            "--cid=c",
            "--cuuid=u",
            "--runtime=/r",
            "--log-path=none",
            "--bundle=/b",
            "--container-pidfile=/p",
            "--name=n",
            "--persist-dir=/x",
            "--conmon-pidfile=/cp",
            "--stdin",
            "--terminal",
            "--systemd-cgroup",
            "--timeout=7",
        ]);
        assert_eq!(long, equals);
    }

    #[test]
    fn short_flags_bundle_and_a_value_comes_from_the_next_word() {
        let options = run(&["-ti", "-c", "c", "-u", "u", "-r", "/r", "-l", "none"]);
        assert!(options.terminal && options.stdin);
        let options = run(&["-tc", "c", "-u", "u", "-r", "/r", "-l", "none"]);
        assert!(options.terminal);
        assert_eq!(options.cid, "c");
    }

    #[test]
    fn a_short_option_does_not_take_the_rest_of_its_word() {
        assert_eq!(
            refused(&["-cabc", "-u", "u", "-r", "/r", "-l", "none"]),
            "conmon: option parsing failed: Unknown option -cabc"
        );
    }

    #[test]
    fn two_short_options_that_want_values_in_one_word_are_an_error() {
        assert_eq!(
            refused(&["-cu", "c", "u"]),
            "conmon: option parsing failed: Error parsing option -u"
        );
    }

    #[test]
    fn repeated_options_keep_the_last_and_lists_keep_all() {
        let options = run(&[
            "-c",
            "first",
            "-c",
            "second",
            "-u",
            "u",
            "-r",
            "/r",
            "-l",
            "none",
            "-l",
            "/x.log",
            "--runtime-arg",
            "a",
            "--runtime-arg",
            "b",
            "--runtime-opt",
            "c",
            "--restore-arg",
            "d",
            "-p",
            "/one",
            "--pidfile",
            "/two",
        ]);
        assert_eq!(options.cid, "second");
        assert_eq!(options.log_paths, words("none /x.log"));
        assert_eq!(options.log.k8s_file.as_deref(), Some("/x.log"));
        assert_eq!(options.runtime_args, words("a b"));
        assert_eq!(options.runtime_opts, words("c d"));
        assert_eq!(options.container_pidfile, "/two");
    }

    #[test]
    fn a_long_option_takes_a_value_that_starts_with_a_dash() {
        let options =
            run(&["-c", "c", "-u", "u", "-r", "/r", "-l", "none", "--runtime-arg", "--debug"]);
        assert_eq!(options.runtime_args, words("--debug"));
    }

    #[test]
    fn a_flag_takes_no_value_but_an_equals_sign_is_ignored() {
        let options = run(&["-c", "c", "-u", "u", "-r", "/r", "-l", "none", "--terminal=no"]);
        assert!(options.terminal);
    }

    #[test]
    fn the_api_version_is_a_flag_and_means_one() {
        let base = ["-c", "c", "-u", "u", "-r", "/r", "-l", "none"];
        let mut args = vec!["--api-version", "7"];
        args.extend(base);
        assert_eq!(run(&args).api_version, 1);
        let mut args = vec!["--api-version=0"];
        args.extend(base);
        assert_eq!(run(&args).api_version, 1);
    }

    #[test]
    fn operands_and_what_follows_a_double_dash_are_ignored() {
        // The operand is skipped; `-u` and `-r` after `--` are not read.
        assert_eq!(
            refused(&["x", "-c", "c", "--", "-u", "-r"]),
            "[conmon:e]: Container UUID not provided. Use --cuuid"
        );
    }

    #[test]
    fn the_numbers_follow_strtol_with_base_zero() {
        let line = |timeout: &str| {
            let args = ["-c", "c", "-u", "u", "-r", "/r", "-l", "none", "--timeout", timeout];
            run(&args).timeout
        };
        assert_eq!(line("010"), 8);
        assert_eq!(line("0x1f"), 31);
        assert_eq!(line(" -5"), -5);
        assert_eq!(line("+9"), 9);
    }

    #[test]
    fn a_number_that_is_not_one_names_the_option() {
        let base = ["-c", "c", "-u", "u", "-r", "/r", "-l", "none"];
        let with = |option: &'static str, value: &'static str| {
            let mut args = base.to_vec();
            args.extend([option, value]);
            refused(&args)
        };
        assert_eq!(
            with("--timeout", "soon"),
            "conmon: option parsing failed: Cannot parse integer value \u{201c}soon\u{201d} for --timeout"
        );
        assert_eq!(
            with("-T", ""),
            "conmon: option parsing failed: Cannot parse integer value \u{201c}\u{201d} for -T"
        );
        assert_eq!(
            with("--exit-delay", "4x"),
            "conmon: option parsing failed: Cannot parse integer value \u{201c}4x\u{201d} for --exit-delay"
        );
        assert_eq!(
            with("--timeout", "2147483648"),
            "conmon: option parsing failed: Integer value \u{201c}2147483648\u{201d} for --timeout out of range"
        );
        assert_eq!(
            with("--log-size-max", "99999999999999999999"),
            "conmon: option parsing failed: Integer value \u{201c}99999999999999999999\u{201d} for \
             --log-size-max out of range"
        );
        assert_eq!(
            with("--log-size-max", "08"),
            "conmon: option parsing failed: Cannot parse integer value \u{201c}08\u{201d} for --log-size-max"
        );
    }

    #[test]
    fn a_log_size_may_be_negative_and_means_no_limit() {
        let options =
            run(&["-c", "c", "-u", "u", "-r", "/r", "-l", "none", "--log-size-max", "-1"]);
        assert_eq!(options.log_size_max, -1);
    }

    #[test]
    fn an_option_conmon_lacks_is_unknown() {
        let base = ["-c", "c", "-u", "u", "-r", "/r", "-l", "none"];
        let with = |option: &'static str| {
            let mut args = base.to_vec();
            args.extend([option, "3"]);
            refused(&args)
        };
        // Podman passes the preserved descriptors through --runtime-opt.
        assert_eq!(
            with("--preserve-fds"),
            "conmon: option parsing failed: Unknown option --preserve-fds"
        );
        assert_eq!(with("--bund"), "conmon: option parsing failed: Unknown option --bund");
        assert_eq!(with("-x"), "conmon: option parsing failed: Unknown option -x");
        assert_eq!(with("--cidx=1"), "conmon: option parsing failed: Unknown option --cidx=1");
    }

    #[test]
    fn a_missing_value_names_the_option() {
        assert_eq!(
            refused(&["--cid"]),
            "conmon: option parsing failed: Missing argument for --cid"
        );
        assert_eq!(refused(&["-r"]), "conmon: option parsing failed: Missing argument for -r");
        assert_eq!(refused(&["-tr"]), "conmon: option parsing failed: Missing argument for -r");
    }

    #[test]
    fn the_version_is_printed_and_podman_can_read_it() {
        let args = vec![String::from("--version")];
        let Ok(Invocation::Version(text)) = parse(&args, CWD) else { panic!("no version") };
        assert!(text.starts_with("conmon version 2.2.1\n"), "{text}");
        let args = vec![String::from("--version"), String::from("--cid")];
        assert!(parse(&args, CWD).is_err(), "the missing value is found first");
    }

    #[test]
    fn help_lists_the_options_and_hides_the_deprecated_ones() {
        for flag in ["--help", "-h", "-?", "--help-all"] {
            let Ok(Invocation::Help(text)) = parse(&[flag.to_owned()], CWD) else {
                panic!("{flag} gave no help")
            };
            assert!(text.contains("-c, --cid=ARG  Identification of Container"), "{text}");
            assert!(text.contains("--full-attach  "), "{text}");
            assert!(!text.contains("--pidfile"), "{text}");
        }
    }

    #[test]
    fn the_required_options_are_checked_in_conmons_order() {
        assert_eq!(refused(&[]), "conmon: Container ID not provided. Use --cid");
        assert_eq!(refused(&["-c", "c"]), "[conmon:e]: Container UUID not provided. Use --cuuid");
        assert_eq!(
            refused(&["-c", "c", "-u", "u"]),
            "[conmon:e]: Runtime path not provided. Use --runtime"
        );
        assert_eq!(
            refused(&["-c", "c", "-u", "u", "-r", "/r"]),
            "[conmon:e]: Log driver not provided. Use --log-path"
        );
        assert_eq!(
            refused(&["-c", "c", "-u", "u", "-r", "/r", "-e", "-l", "none"]),
            "[conmon:e]: Exec process spec path not provided. Use --exec-process-spec"
        );
    }

    #[test]
    fn combinations_conmon_refuses_are_refused_with_its_text() {
        let base = ["-c", "c", "-u", "u", "-r", "/r", "-l", "none"];
        let with = |extra: &[&'static str]| {
            let mut args = base.to_vec();
            args.extend(extra);
            refused(&args)
        };
        assert_eq!(
            with(&["-e", "--restore", "/ck", "--exec-process-spec", "/p"]),
            "[conmon:e]: Cannot use 'exec' and 'restore' at the same time"
        );
        assert_eq!(with(&["--exec-attach"]), "[conmon:e]: Attach can only be specified with exec");
        assert_eq!(
            with(&["-e", "--exec-attach", "--exec-process-spec", "/p"]),
            "[conmon:e]: Attach can only be specified for a non-legacy exec session"
        );
        assert_eq!(
            with(&["--exit-delay", "-1"]),
            "[conmon:e]: Delay before invoking exit command must be greater than or equal to 0"
        );
        assert_eq!(
            with(&["--log-max-files", "-2"]),
            "conmon: log-max-files must be non-negative, got -2"
        );
        assert_eq!(
            with(&["--log-rotate", "--log-max-files", "0"]),
            "conmon: log-max-files must be at least 1 when log-rotate is enabled, got 0"
        );
        assert_eq!(with(&["--log-level", "loud"]), "[conmon:e]: No such log level loud");
    }

    #[test]
    fn the_log_level_names_are_conmons_in_any_case() {
        let level = |name: &'static str| {
            run(&["-c", "c", "-u", "u", "-r", "/r", "-l", "none", "--log-level", name]).log_level
        };
        assert_eq!(level("PANIC"), LogLevel::Exit);
        assert_eq!(level("fatal"), LogLevel::Exit);
        assert_eq!(level("error"), LogLevel::Exit);
        assert_eq!(level("Warning"), LogLevel::Warn);
        assert_eq!(level("warn"), LogLevel::Warn);
        assert_eq!(level("info"), LogLevel::Info);
        assert_eq!(level("debug"), LogLevel::Debug);
        assert_eq!(level("trace"), LogLevel::Trace);
    }

    #[test]
    fn the_journald_driver_and_seccomp_notification_are_refused() {
        let args = shared("journald:");
        assert_eq!(
            refused(&args),
            "[conmon:e]: The journald log driver is not available: Dukovo has no journal yet. Use \
             k8s-file, none or passthrough"
        );
        let mut args = shared("none");
        args.extend(["--seccomp-notify-socket", "/run/seccomp.sock"]);
        assert_eq!(refused(&args), "[conmon:e]: seccomp support not present");
    }

    #[test]
    fn a_k8s_file_log_takes_no_tag_and_no_label() {
        let mut args = shared("k8s-file:/l");
        args.extend(["--log-tag", "t"]);
        assert_eq!(refused(&args), "[conmon:e]: k8s-file doesn't support --log-tag");
        let mut args = shared("k8s-file:/l");
        args.extend(["--log-label", "A=b"]);
        assert_eq!(refused(&args), "[conmon:e]: k8s-file doesn't support --log-label");
    }

    #[test]
    fn the_log_driver_words_are_read_as_strtok_reads_them() {
        let driver = |config: &'static str| {
            let args = ["-c", "c", "-u", "u", "-r", "/r", "-l", config];
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
            match parse(&args, CWD) {
                Ok(Invocation::Run(options)) => Ok(options.log),
                Ok(other) => panic!("{other:?}"),
                Err(error) => Err(error.to_string()),
            }
        };
        let k8s =
            |path: &str| Ok(LogDrivers { k8s_file: Some(path.to_owned()), passthrough: false });
        assert_eq!(driver("/var/log/c.log"), k8s("/var/log/c.log"));
        assert_eq!(driver("k8s-file:/var/log/c.log"), k8s("/var/log/c.log"));
        assert_eq!(driver(":/var/log/c.log"), k8s("/var/log/c.log"));
        assert_eq!(driver("k8s-file:/a:b"), k8s("/a"));
        for ignored in ["none", "none:", "off", "null:", "none:/ignored"] {
            assert_eq!(driver(ignored), Ok(LogDrivers::default()), "{ignored}");
        }
        assert_eq!(driver("passthrough:"), Ok(LogDrivers { k8s_file: None, passthrough: true }));
        assert_eq!(driver(""), Err(String::from("[conmon:e]: log-path must not be empty")));
        assert_eq!(driver(":"), Err(String::from("[conmon:e]: log-path must not be empty")));
        assert_eq!(
            driver("k8s-file"),
            Err(String::from("[conmon:e]: k8s-file requires a filename"))
        );
        assert_eq!(
            driver("k8s-file:"),
            Err(String::from("[conmon:e]: k8s-file requires a filename"))
        );
        assert_eq!(driver("syslog:x"), Err(String::from("[conmon:e]: No such log driver syslog")));
        assert_eq!(driver("syslog:"), Err(String::from("[conmon:e]: No such log driver syslog")));
    }

    #[test]
    fn a_partial_message_option_without_journald_is_a_warning() {
        let mut args = shared("none");
        args.push("--no-container-partial-message");
        assert_eq!(
            run(&args).warnings,
            vec![String::from(
                "[conmon:w]: --no-container-partial-message has no effect without journald log driver"
            )]
        );
    }

    #[test]
    fn the_options_conmon_takes_and_podman_does_not_pass_are_kept() {
        let options = run(&[
            "-c",
            "c",
            "-u",
            "u",
            "-r",
            "/r",
            "-l",
            "none",
            "--sync",
            "--leave-stdin-open",
            "--no-sync-log",
            "--replace-listen-pid",
            "--socket-dir-path",
            "/s",
            "--log-rotate",
            "--log-max-files",
            "3",
            "--log-global-size-max",
            "100",
            "--log-allowlist-dir",
            "/a",
            "--log-allowlist-dir",
            "/b",
            "--seccomp-notify-plugins",
            "p",
        ]);
        assert!(options.sync && options.leave_stdin_open && options.no_sync_log);
        assert!(options.replace_listen_pid && options.log_rotate);
        assert_eq!(options.socket_dir_path, "/s");
        assert_eq!(options.log_max_files, 3);
        assert_eq!(options.log_global_size_max, 100);
        assert_eq!(options.log_allowlist_dirs, words("/a /b"));
        assert_eq!(options.seccomp_notify_plugins.as_deref(), Some("p"));
    }

    #[test]
    fn the_defaults_are_conmons() {
        let options = run(&["-c", "c", "-u", "u", "-r", "/r", "-l", "none"]);
        assert_eq!(options.log_size_max, -1);
        assert_eq!(options.log_global_size_max, -1);
        assert_eq!(options.socket_dir_path, "/var/run/crio");
        assert_eq!(options.log_max_files, 1);
        assert_eq!(options.log_level, LogLevel::Warn);
        assert_eq!(options.api_version, 0);
    }

    #[test]
    fn the_runtime_path_error_reads_as_conmons() {
        assert_eq!(
            ArgsError::runtime_path_invalid("/usr/bin/crun", "No such file or directory")
                .to_string(),
            "[conmon:e]: Runtime path /usr/bin/crun is not valid No such file or directory"
        );
    }
}
