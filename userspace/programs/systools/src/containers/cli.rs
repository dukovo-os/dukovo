// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command line of containers(1): every command of containers.1, with
//! the names it gives checked here, before anything runs.

use super::change::{Checkpoint, Verb};
use super::follow::Follow;
use super::rules;
use crate::args::{Arg, Args};
use crate::util::{Fail, usage};

/// The lines of a log shown unless `--lines` says.
const LINES_DEFAULT: u32 = 200;

/// The most lines `--lines` takes.
pub const LINES_MAX: u32 = 5000;

/// The longest search term taken.
pub const TERM_MAX: usize = 256;

/// The options that take no value.
const FLAGS: [&str; 10] = [
    "json",
    "stats",
    "logs",
    "force",
    "volumes",
    "all",
    "leave-running",
    "tcp-established",
    "to-file",
    "kept",
];

/// The options that take a value.
const VALUED: [&str; 6] = ["service", "lines", "output", "spec", "from-file", "name"];

/// A command of containers(1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    List,
    Stats,
    Inspect(String),
    Env(String),
    Processes(String),
    Follow(Follow),
    Logs { container: String, lines: u32 },
    Images,
    ImageFlaws { id: String, kept: bool },
    ImageRemove { id: String, force: bool },
    ImagePrune { all: bool },
    Pull(String),
    Search(String),
    Networks,
    NetworkCreate(String),
    NetworkRemove(String),
    Volumes,
    VolumeCreate(String),
    VolumeRemove(String),
    VolumePrune,
    Secrets,
    SecretRemove(String),
    Checkpoints,
    Trust,
    Usage,
    State { verb: Verb, container: String },
    Remove { container: String, force: bool, volumes: bool },
    Health(String),
    Rename { container: String, new: String },
    Project { verb: Verb, project: String },
    Network { connect: bool, network: String, container: String },
    Checkpoint { container: String, options: Checkpoint },
    Restore { container: String, tcp_established: bool },
    RestoreFile { file: String, name: Option<String>, tcp_established: bool },
    Run(String),
    Shell(String),
}

impl Command {
    /// Whether `--service` goes with it: the reads of containers and
    /// `image flaws`.
    fn reads_a_service(&self) -> bool {
        matches!(
            self,
            Command::List
                | Command::Stats
                | Command::Inspect(_)
                | Command::Env(_)
                | Command::Processes(_)
                | Command::Follow(_)
                | Command::Logs { .. }
                | Command::ImageFlaws { .. }
        )
    }
}

/// A command line, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    /// The container service whose store it reads.
    pub service: Option<String>,
    pub json: bool,
    pub command: Command,
}

/// A wrong command line.
fn wrong(why: &str) -> Fail {
    usage(format!("{why}; containers(1) says how it is used"))
}

/// The options given, each taken by the command it belongs to.
struct Given(Vec<(String, Option<String>)>);

impl Given {
    fn flag(&mut self, name: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|(given, _)| given != name);
        self.0.len() != before
    }

    fn value(&mut self, name: &str) -> Result<Option<String>, Fail> {
        let mut found = None;
        for (given, value) in &mut self.0 {
            if given == name {
                if found.is_some() {
                    return Err(wrong(&format!("--{name} is given twice")));
                }
                found = value.take();
            }
        }
        self.flag(name);
        Ok(found)
    }

    fn required(&mut self, name: &str) -> Result<String, Fail> {
        self.value(name)?.ok_or_else(|| wrong(&format!("this command needs --{name}")))
    }
}

/// The operands, taken in order.
struct Operands(std::vec::IntoIter<String>);

impl Operands {
    fn next(&mut self, what: &str) -> Result<String, Fail> {
        self.0.next().ok_or_else(|| wrong(&format!("this command needs a {what}")))
    }

    fn optional(&mut self) -> Option<String> {
        self.0.next()
    }

    /// An operand that names a `what`.
    fn name(&mut self, what: &str) -> Result<String, Fail> {
        let name = self.next(what)?;
        rules::check_name(what, &name)?;
        Ok(name)
    }

    fn container(&mut self) -> Result<String, Fail> {
        self.name("container")
    }

    /// An image's ID, `sha256:` taken off.
    fn image(&mut self) -> Result<String, Fail> {
        let id = self.next("image ID")?;
        let id = id.strip_prefix("sha256:").unwrap_or(&id);
        if !rules::is_image_id(id) {
            return Err(wrong("an image is named by its ID, 12 to 64 hex digits"));
        }
        Ok(id.to_string())
    }
}

/// Reads the arguments after `containers`.
///
/// # Errors
///
/// A usage failure, or CTR-104 for `pull` of a short name.
pub fn parse(args: &mut Args) -> Result<Invocation, Fail> {
    let mut given = Given(Vec::new());
    let mut words = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if FLAGS.contains(&name.as_str()) => given.0.push((name, None)),
            Arg::Long(name) if VALUED.contains(&name.as_str()) => {
                let value = args.text()?;
                given.0.push((name, Some(value)));
            }
            Arg::Operand(word) => {
                words.push(word.into_string().map_err(|_| wrong("an argument is not UTF-8"))?);
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let service = given.value("service")?;
    if let Some(service) = &service {
        manifest::service::check_name(service).map_err(usage)?;
    }
    let json = given.flag("json");
    let mut words = Operands(words.into_iter());
    let command = command(&mut words, &mut given)?;
    if let Some((name, _)) = given.0.first() {
        return Err(wrong(&format!("--{name} does not go with this command")));
    }
    if let Some(extra) = words.optional() {
        return Err(wrong(&format!("unexpected argument {extra:?}")));
    }
    if service.is_some() && !command.reads_a_service() {
        return Err(wrong(
            "--service takes only the reads and `image flaws`: a service's containers are changed \
             with service(8)",
        ));
    }
    Ok(Invocation { service, json, command })
}

/// The command that `words` name, with the options of `given` it takes.
fn command(words: &mut Operands, given: &mut Given) -> Result<Command, Fail> {
    let first = words.next("command")?;
    Ok(match first.as_str() {
        "list" => Command::List,
        "stats" => Command::Stats,
        "inspect" => Command::Inspect(words.container()?),
        "env" => Command::Env(words.container()?),
        "processes" => Command::Processes(words.container()?),
        "follow" => Command::Follow(follow(words, given)?),
        "logs" => Command::Logs { container: words.container()?, lines: lines(given)? },
        "images" => Command::Images,
        "image" => image(words, given)?,
        "pull" => {
            let reference = words.next("image reference")?;
            rules::check_image(&reference, false)?;
            Command::Pull(reference)
        }
        "search" => Command::Search(term(words.next("search term")?)?),
        "networks" => Command::Networks,
        "network" => match words.next("network command")?.as_str() {
            "create" => Command::NetworkCreate(given.required("spec")?),
            "remove" => Command::NetworkRemove(words.name("network")?),
            other => return Err(wrong(&format!("there is no `network {other}`"))),
        },
        "volumes" => Command::Volumes,
        "volume" => match words.next("volume command")?.as_str() {
            "create" => Command::VolumeCreate(words.name("volume")?),
            "remove" => Command::VolumeRemove(words.name("volume")?),
            "prune" => Command::VolumePrune,
            other => return Err(wrong(&format!("there is no `volume {other}`"))),
        },
        "secrets" => Command::Secrets,
        "secret" => match words.next("secret command")?.as_str() {
            "remove" => Command::SecretRemove(words.name("secret")?),
            other => return Err(wrong(&format!("there is no `secret {other}`"))),
        },
        "checkpoints" => Command::Checkpoints,
        "trust" => Command::Trust,
        "usage" => Command::Usage,
        "remove" => Command::Remove {
            container: words.container()?,
            force: given.flag("force"),
            volumes: given.flag("volumes"),
        },
        "health" => Command::Health(words.container()?),
        "rename" => Command::Rename { container: words.container()?, new: words.container()? },
        "project" => {
            let verb = words.next("project command")?;
            let verb = match verb.as_str() {
                "start" => Verb::Start,
                "stop" => Verb::Stop,
                "restart" => Verb::Restart,
                other => return Err(wrong(&format!("there is no `project {other}`"))),
            };
            Command::Project { verb, project: words.name("project")? }
        }
        "connect" | "disconnect" => Command::Network {
            connect: first == "connect",
            network: words.name("network")?,
            container: words.container()?,
        },
        "checkpoint" => Command::Checkpoint {
            container: words.container()?,
            options: Checkpoint {
                leave_running: given.flag("leave-running"),
                tcp_established: given.flag("tcp-established"),
                to_file: given.flag("to-file"),
            },
        },
        "restore" => restore(words, given)?,
        "run" => Command::Run(given.required("spec")?),
        "shell" => Command::Shell(words.container()?),
        other => match verb(other) {
            Some(verb) => Command::State { verb, container: words.container()? },
            None => return Err(wrong(&format!("there is no command {other:?}"))),
        },
    })
}

/// The change of state that `word` asks for.
fn verb(word: &str) -> Option<Verb> {
    Some(match word {
        "start" => Verb::Start,
        "stop" => Verb::Stop,
        "restart" => Verb::Restart,
        "pause" => Verb::Pause,
        "resume" => Verb::Resume,
        _ => return None,
    })
}

fn image(words: &mut Operands, given: &mut Given) -> Result<Command, Fail> {
    Ok(match words.next("image command")?.as_str() {
        "flaws" => Command::ImageFlaws { id: words.image()?, kept: given.flag("kept") },
        "remove" => Command::ImageRemove { id: words.image()?, force: given.flag("force") },
        "prune" => Command::ImagePrune { all: given.flag("all") },
        other => return Err(wrong(&format!("there is no `image {other}`"))),
    })
}

/// `--lines`, 0 to [`LINES_MAX`].
fn lines(given: &mut Given) -> Result<u32, Fail> {
    let Some(text) = given.value("lines")? else { return Ok(LINES_DEFAULT) };
    text.parse()
        .ok()
        .filter(|lines| *lines <= LINES_MAX)
        .ok_or_else(|| wrong(&format!("--lines takes 0 to {LINES_MAX}")))
}

fn follow(words: &mut Operands, given: &mut Given) -> Result<Follow, Fail> {
    let container = words.optional();
    if let Some(container) = &container {
        rules::check_name("container", container)?;
    }
    if given.required("output")? != "json" {
        return Err(wrong("follow takes --output json"));
    }
    let stats = given.flag("stats");
    let logs = given.flag("logs");
    if !stats && !logs {
        return Err(wrong("follow needs --stats or --logs"));
    }
    if logs && container.is_none() {
        return Err(wrong("follow --logs needs a container"));
    }
    let count = lines(given)?;
    Ok(Follow { container, stats, logs: logs.then_some(count) })
}

/// `restore NAME`, or `restore --from-file FILE [--name NEW]`.
fn restore(words: &mut Operands, given: &mut Given) -> Result<Command, Fail> {
    let tcp_established = given.flag("tcp-established");
    let Some(file) = given.value("from-file")? else {
        return Ok(Command::Restore { container: words.container()?, tcp_established });
    };
    let name = given.value("name")?;
    if let Some(name) = &name {
        rules::check_name("container", name)?;
    }
    Ok(Command::RestoreFile { file, name, tcp_established })
}

/// A search term: one word, which Podman could not take for an option.
fn term(term: String) -> Result<String, Fail> {
    let odd = |c: char| c.is_whitespace() || c.is_control();
    if term.is_empty() || term.len() > TERM_MAX || term.starts_with('-') || term.contains(odd) {
        return Err(wrong("a search term is one word that starts with no `-`"));
    }
    Ok(term)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    fn read(words: &[&str]) -> Result<Invocation, Fail> {
        let items = words.iter().map(OsString::from).collect();
        parse(&mut Args::new("containers", items))
    }

    fn command_of(words: &[&str]) -> Command {
        read(words).unwrap().command
    }

    const ID: &str = "0123456789ab";

    #[test]
    fn every_command_of_the_man_page_reads() {
        let web = || "web".to_string();
        let cases: Vec<(&[&str], Command)> = vec![
            (&["list"], Command::List),
            (&["stats"], Command::Stats),
            (&["inspect", "web"], Command::Inspect(web())),
            (&["env", "web"], Command::Env(web())),
            (&["processes", "web"], Command::Processes(web())),
            (&["logs", "web"], Command::Logs { container: web(), lines: 200 }),
            (&["logs", "web", "--lines", "20"], Command::Logs { container: web(), lines: 20 }),
            (
                &["follow", "web", "--logs", "--output", "json"],
                Command::Follow(Follow { container: Some(web()), stats: false, logs: Some(200) }),
            ),
            (
                &["follow", "--stats", "--output=json"],
                Command::Follow(Follow { container: None, stats: true, logs: None }),
            ),
            (&["images"], Command::Images),
            (&["image", "flaws", ID], Command::ImageFlaws { id: ID.into(), kept: false }),
            (&["image", "flaws", ID, "--kept"], Command::ImageFlaws { id: ID.into(), kept: true }),
            (
                &["image", "remove", "sha256:0123456789ab", "--force"],
                Command::ImageRemove { id: ID.into(), force: true },
            ),
            (&["image", "prune", "--all"], Command::ImagePrune { all: true }),
            (
                &["pull", "docker.io/library/alpine"],
                Command::Pull("docker.io/library/alpine".into()),
            ),
            (&["search", "alpine"], Command::Search("alpine".into())),
            (&["networks"], Command::Networks),
            (&["network", "create", "--spec", "{}"], Command::NetworkCreate("{}".into())),
            (&["network", "remove", "net"], Command::NetworkRemove("net".into())),
            (&["volumes"], Command::Volumes),
            (&["volume", "create", "v"], Command::VolumeCreate("v".into())),
            (&["volume", "remove", "v"], Command::VolumeRemove("v".into())),
            (&["volume", "prune"], Command::VolumePrune),
            (&["secrets"], Command::Secrets),
            (&["secret", "remove", "s"], Command::SecretRemove("s".into())),
            (&["trust"], Command::Trust),
            (&["usage"], Command::Usage),
            (&["start", "web"], Command::State { verb: Verb::Start, container: web() }),
            (&["resume", "web"], Command::State { verb: Verb::Resume, container: web() }),
            (
                &["remove", "web", "--force", "--volumes"],
                Command::Remove { container: web(), force: true, volumes: true },
            ),
            (&["health", "web"], Command::Health(web())),
            (&["rename", "web", "new"], Command::Rename { container: web(), new: "new".into() }),
            (
                &["project", "restart", "shop"],
                Command::Project { verb: Verb::Restart, project: "shop".into() },
            ),
            (
                &["disconnect", "net", "web"],
                Command::Network { connect: false, network: "net".into(), container: web() },
            ),
            (
                &["checkpoint", "web", "--to-file", "--leave-running"],
                Command::Checkpoint {
                    container: web(),
                    options: Checkpoint {
                        leave_running: true,
                        tcp_established: false,
                        to_file: true,
                    },
                },
            ),
            (&["restore", "web"], Command::Restore { container: web(), tcp_established: false }),
            (
                &["restore", "--from-file", "f.tar.gz", "--name", "new", "--tcp-established"],
                Command::RestoreFile {
                    file: "f.tar.gz".into(),
                    name: Some("new".into()),
                    tcp_established: true,
                },
            ),
            (&["run", "--spec", "{}"], Command::Run("{}".into())),
            (&["shell", "web"], Command::Shell(web())),
        ];
        for (words, expected) in cases {
            assert_eq!(command_of(words), expected, "{words:?}");
        }
    }

    #[test]
    fn a_service_is_read_and_never_changed() {
        let read_of = read(&["--service", "web", "list", "--json"]).unwrap();
        assert_eq!((read_of.service.as_deref(), read_of.json), (Some("web"), true));
        assert!(read(&["--service", "web", "image", "flaws", ID]).is_ok());
        // A service's name may start with `_`, where a container's may not.
        assert_eq!(read(&["--service", "_web", "list"]).unwrap().service.unwrap(), "_web");
        assert!(read(&["--service", "-web", "list"]).unwrap_err().usage);
        for words in [&["stop", "web"][..], &["images"], &["run", "--spec", "{}"], &["shell", "x"]]
        {
            let mut line = vec!["--service", "web"];
            line.extend(words);
            let refused = read(&line).unwrap_err();
            assert!(refused.usage && refused.message.contains("service(8)"), "{words:?}");
        }
    }

    #[test]
    fn a_wrong_command_line_is_a_usage_failure() {
        for words in [
            &[][..],
            &["frobnicate"],
            &["list", "web"],
            &["list", "--force"],
            &["list", "--verbose"],
            &["inspect"],
            &["inspect", "a/b"],
            &["stop", "--", "-a"],
            &["logs", "web", "--lines", "5001"],
            &["logs", "web", "--lines", "x"],
            &["follow", "web", "--logs"],
            &["follow", "web", "--logs", "--output", "text"],
            &["follow", "--logs", "--output", "json"],
            &["follow", "web", "--output", "json"],
            &["image", "remove", "alpine"],
            &["run"],
            &["run", "--spec", "{}", "--spec", "{}"],
            &["search", "-x"],
            &["restore", "web", "--name", "x"],
        ] {
            assert!(read(words).unwrap_err().usage, "{words:?}");
        }
        let short = read(&["pull", "alpine"]).unwrap_err();
        assert!(!short.usage && short.message.ends_with("(CTR-104)"), "{}", short.message);
    }
}
