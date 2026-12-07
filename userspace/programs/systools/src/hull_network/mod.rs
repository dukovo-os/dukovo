// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull-network`: the command line of netavark, which Podman's netavark
//! backend runs to make a network and to put a container on it
//! (hull-network(8)). Podman runs it by its own name, `hull-network`, as
//! its settings say, so the program is no `netavark`.
//!
//! ```text
//! hull-network [--config DIR] [--rootless[=BOOL]] [--aardvark-binary PATH]
//!              [--plugin-directory DIR]... COMMAND
//!   create                  stdin: CreateConfigOptions, stdout: Network
//!   setup NETNS             stdin: netavarkOptions, stdout: map of StatusBlock
//!   teardown NETNS          stdin: netavarkOptions
//!   update NETWORK --network-dns-servers LIST
//!   --version               one line, which Podman shows in `podman info`
//! ```
//!
//! Podman writes a JSON document on the standard input and reads one on
//! the standard output of a command that succeeded. A command that fails
//! ends with status 1 and writes `{"error": TEXT}` on the standard output
//! instead, which `libnetwork/netavark/exec.go` decodes with no unknown
//! field allowed, and nothing on the standard error: Podman shows that as
//! the program's log, beside the error it reports. The standard error
//! only has what a failure cannot say, as a step that could not be taken
//! back.
//!
//! Where to look when a container's network does not come up: the text
//! after `netavark:` in Podman's error, then `log -t hull-dns` and the
//! files in `--config`/`aardvark-dns`, then `hull network list` for the
//! segment the network is.

mod create;
mod options;
mod setup;
#[cfg(test)]
mod tests;
mod types;

use std::fs;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::PathBuf;

use ring::rand::{SecureRandom, SystemRandom};

use crate::args::{Arg, Args};
use crate::hull::assemble::Spaces;
use crate::hull::assemble::kernel::Kernel;
use crate::hull_dns::control;
use crate::hull_dns::files::{Directory, Entry};
use crate::util::{self, Fail, usage};
use setup::Names;
use types::{CreateConfig, Failure, Options};

/// Where the kernel lists the machine's routes, as Linux's `/proc/net/route`.
const ROUTES: &str = "/processes/net/route";

/// The folder below `--config` where the name server's files are.
const DNS_FOLDER: &str = "aardvark-dns";

/// What the command line asked for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Create,
    Setup(String),
    Teardown(String),
    Update { network: String, servers: Vec<IpAddr> },
    Version,
}

/// The global options, which only the name server's place and the
/// command's own need.
#[derive(Debug, PartialEq, Eq)]
struct Invocation {
    config: PathBuf,
    aardvark: Option<PathBuf>,
    command: Command,
}

/// The `hull-network` program: `main` of the tool table.
///
/// # Errors
///
/// None: a failure is the JSON error and status 1.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let invocation = match parse(args) {
        Ok(invocation) => invocation,
        Err(failure) => return Ok(fail(&failure.message)),
    };
    if invocation.command == Command::Version {
        return Ok(answered(&format!("hull-network {}", env!("CARGO_PKG_VERSION"))));
    }
    let mut input = String::new();
    if matches!(invocation.command, Command::Create | Command::Setup(_) | Command::Teardown(_))
        && let Err(error) = io::stdin().read_to_string(&mut input)
    {
        return Ok(fail(&format!("failed to read stdin: {error}")));
    }
    let mut files =
        invocation.aardvark.as_ref().filter(|binary| binary.exists()).map(|binary| Files {
            directory: Directory::new(invocation.config.join(DNS_FOLDER)),
            binary: binary.clone(),
        });
    let mut kernel = Kernel::new();
    let names = files.as_mut().map(|files| files as &mut dyn Names);
    let parent = || default_interface(&fs::read_to_string(ROUTES).unwrap_or_default());
    match run(&invocation.command, &input, &mut kernel, names, &now(), &mut random_byte, &parent) {
        Ok(output) if output.is_empty() => Ok(0),
        Ok(output) => Ok(answered(&output)),
        Err(why) => Ok(fail(&why)),
    }
}

/// Writes `text` as the answer and gives the exit status: 1 if it cannot
/// be written, which only the standard error can say.
fn answered(text: &str) -> i32 {
    match write_answer(text) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("hull-network: the answer cannot be written: {error}");
            1
        }
    }
}

/// Writes `text` and a newline on the standard output, and has it
/// written out: Podman reads the answer when the program ends.
fn write_answer(text: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{text}")?;
    out.flush()
}

/// The failure as Podman reads it: the JSON on the standard output,
/// status 1. Nothing goes on the standard error but a failure to write
/// that, since Podman shows the error it reads.
fn fail(text: &str) -> i32 {
    let line = serde_json::to_string(&Failure { error: text })
        .unwrap_or_else(|_| String::from("{\"error\":\"hull-network failed\"}"));
    if let Err(error) = write_answer(&line) {
        eprintln!("hull-network: {text} (and it cannot be written: {error})");
    }
    1
}

fn now() -> String {
    crate::logd::rfc3339(util::now_ns())
}

fn random_byte() -> u8 {
    let mut byte = [0u8];
    // A source that fails gives the zero byte, and the prefix is tried
    // against the used ones all the same.
    let _ = SystemRandom::new().fill(&mut byte);
    byte[0]
}

fn parse(args: &mut Args) -> Result<Invocation, Fail> {
    args.stop_at_operand();
    let mut config = PathBuf::from(".");
    let mut aardvark = None;
    let mut version = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(ref name) if name == "version" => version = true,
            Arg::Short('V') => version = true,
            Arg::Long(ref name) if name == "config" => config = PathBuf::from(args.value()?),
            Arg::Short('c') => config = PathBuf::from(args.value()?),
            // `--rootless=true`, as Podman writes it: a network on Dukovo
            // is the person's own either way.
            Arg::Long(ref name) if name == "rootless" => drop(args.optional_value()),
            Arg::Long(ref name) if name == "aardvark-binary" => {
                let path = args.value()?;
                aardvark = Some(PathBuf::from(path)).filter(|path| !path.as_os_str().is_empty());
            }
            // Directories of plugins, which are never run.
            Arg::Long(ref name) if name == "plugin-directory" => drop(args.value()?),
            Arg::Operand(word) => {
                let rest: Vec<String> =
                    args.rest().into_iter().map(|a| a.to_string_lossy().into_owned()).collect();
                let word = word.to_string_lossy().into_owned();
                let command = command(&word, &rest)?;
                return Ok(Invocation { config, aardvark, command });
            }
            other => return Err(args.unknown(&other)),
        }
    }
    if version {
        return Ok(Invocation { config, aardvark, command: Command::Version });
    }
    Err(usage("a command is needed: create, setup, teardown or update".into()))
}

fn command(word: &str, rest: &[String]) -> Result<Command, Fail> {
    let one = |what: &str| match rest {
        [one] => Ok(one.clone()),
        _ => Err(usage(format!("{word} takes the {what}, and no more"))),
    };
    match word {
        "create" => match rest {
            [] => Ok(Command::Create),
            _ => {
                Err(usage("create takes no operand: the options are on its standard input".into()))
            }
        },
        "setup" => one("path of the network namespace").map(Command::Setup),
        "teardown" => one("path of the network namespace").map(Command::Teardown),
        "update" => update_command(rest),
        other => {
            Err(usage(format!("'{other}' is not a command: create, setup, teardown or update")))
        }
    }
}

/// `update NETWORK --network-dns-servers LIST`, the option before or after
/// the network, with its value joined by `=` or not.
fn update_command(rest: &[String]) -> Result<Command, Fail> {
    let mut network = None;
    let mut servers = None;
    let mut items = rest.iter();
    while let Some(item) = items.next() {
        let value = if item == "--network-dns-servers" {
            Some(
                items
                    .next()
                    .ok_or_else(|| usage("--network-dns-servers needs a value".into()))?
                    .as_str(),
            )
        } else {
            item.strip_prefix("--network-dns-servers=")
        };
        match value {
            Some(list) => servers = Some(list.to_owned()),
            None if network.is_none() && !item.starts_with('-') => network = Some(item.clone()),
            None => return Err(usage(format!("update does not take '{item}'"))),
        }
    }
    let network = network.ok_or_else(|| usage("update takes the name of a network".into()))?;
    let servers = servers.ok_or_else(|| usage("update needs --network-dns-servers".into()))?;
    let servers = servers
        .split(',')
        .filter(|text| !text.is_empty())
        .map(|text| text.parse().map_err(|_| usage(format!("'{text}' is not an address"))))
        .collect::<Result<Vec<IpAddr>, Fail>>()?;
    Ok(Command::Update { network, servers })
}

/// Runs `command` with `input` on the standard input, and gives what goes
/// on the standard output.
fn run(
    command: &Command,
    input: &str,
    sys: &mut dyn Spaces,
    names: Option<&mut dyn Names>,
    now: &str,
    random: &mut dyn FnMut() -> u8,
    default_parent: &dyn Fn() -> Option<String>,
) -> Result<String, String> {
    let own = u64::from(std::process::id());
    match command {
        Command::Create => {
            let config: CreateConfig = serde_json::from_str(input)
                .map_err(|error| format!("failed to load network create: {error}"))?;
            let network = create::create(config, now, random, default_parent)?;
            serde_json::to_string(&network).map_err(|error| error.to_string())
        }
        Command::Setup(path) => {
            let options = options(input)?;
            let status = setup::setup(sys, names, path, own, &options)?;
            serde_json::to_string(&status).map_err(|error| error.to_string())
        }
        Command::Teardown(path) => {
            setup::teardown(sys, names, path, own, &options(input)?)?;
            Ok(String::new())
        }
        Command::Update { network, servers } => {
            let Some(names) = names else { return Ok(String::new()) };
            setup::update(names, network, servers)?;
            Ok(String::new())
        }
        Command::Version => Ok(String::new()),
    }
}

/// The interface of the first default route in `routes`, the text of the
/// kernel's route list: its first field, with a destination and mask of 0,
/// as netavark takes a LAN network's parent.
fn default_interface(routes: &str) -> Option<String> {
    routes.lines().skip(1).find_map(|line| {
        let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
        let (name, destination, mask) = (fields.first()?, fields.get(1)?, fields.get(7)?);
        let zero = |field: &str| u32::from_str_radix(field, 16).is_ok_and(|number| number == 0);
        (zero(destination) && zero(mask) && !name.is_empty()).then(|| (*name).to_string())
    })
}

fn options(input: &str) -> Result<Options, String> {
    serde_json::from_str(input).map_err(|error| format!("failed to load network options: {error}"))
}

/// The name server's folder and program.
struct Files {
    directory: Directory,
    binary: PathBuf,
}

impl Names for Files {
    fn add(
        &mut self,
        network: &str,
        segment: &str,
        subnets: &[String],
        gateways: &[IpAddr],
        servers: &[IpAddr],
        entry: Entry,
    ) -> Result<(), String> {
        self.directory.add(network, segment, subnets, gateways, servers, entry).map_err(|error| {
            format!("{}: {}", self.directory.path().display(), util::strip_os_error(&error))
        })
    }

    fn remove(&mut self, network: &str, id: &str) -> Result<(), String> {
        self.directory.remove(network, id).map_err(|error| {
            format!("{}: {}", self.directory.path().display(), util::strip_os_error(&error))
        })
    }

    fn set_servers(&mut self, network: &str, servers: &[IpAddr]) -> Result<bool, String> {
        self.directory.set_servers(network, servers).map_err(|error| {
            format!("{}: {}", self.directory.path().display(), util::strip_os_error(&error))
        })
    }

    /// The folder's lock is held from the look for a running server to the
    /// signal, or to the start of a new one, so that two processes never
    /// start two. It is let go before the wait for the answer: the server
    /// takes the lock itself when it decides to end.
    fn refresh(&mut self, network: &str, start: bool) -> Result<(), String> {
        let lock = self.directory.lock().map_err(|error| {
            format!("{}: {}", self.directory.path().display(), util::strip_os_error(&error))
        })?;
        let asked = control::reload(&self.directory, network)
            .map_err(|error| format!("failed to send SIGHUP to the name server: {error}"))?;
        match asked {
            Some(asked) => {
                drop(lock);
                asked.wait().map_err(|error| error.to_string())
            }
            None if start => control::start(&self.binary, &self.directory, network),
            None => Ok(()),
        }
    }
}
