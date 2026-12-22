// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! devbox(1): a Linux distribution's tools in a rootless Podman container
//! that has the person's home folder and runs them as themselves
//! (ADR 1154). It reaches Podman through containers(1)'s
//! [`crate::containers::podman`], so Podman's absence and refusal read the
//! same (CTR-101, CTR-102).
//!
//! `create` makes the container ([`create`]), `enter` and `run` start it
//! and execute in it ([`enter`]), and this module lists, stops and removes.
//! The container starts with `/system/resources/devbox/init`, whose lines
//! start with `devbox:` in `podman logs NAME`; that log says why a devbox
//! is not ready. The boot test `containers-devbox` covers it.

mod create;
mod enter;
mod images;

use std::ffi::OsString;
use std::io::{self, Write};

use serde::{Deserialize, Serialize};

use crate::args::{Arg, Args};
use crate::containers::podman::{Podman, Store};
use crate::containers::rules::check_name;
use crate::util::{self, Fail, fail, usage};

/// The name of a devbox made or entered without one.
const DEFAULT_NAME: &str = "devbox";

/// The annotation and label that make a container a devbox. Only the
/// annotation is read, since an image can carry labels but not
/// annotations.
const MARK: &str = "io.dukovo.devbox=1";

const USAGE: &str = "usage: devbox create [NAME] [--image IMAGE] [--json]
       devbox enter [NAME] [--root]
       devbox run NAME [--root] -- COMMAND [ARGUMENT]...
       devbox list [--json]
       devbox stop NAME
       devbox remove NAME [--force]";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    Create { name: String, image: String, json: bool },
    Enter { name: String, root: bool },
    Run { name: String, root: bool, command: Vec<OsString> },
    List { json: bool },
    Stop { name: String },
    Remove { name: String, force: bool },
}

/// `devbox COMMAND ...`.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    match parse(args)? {
        Request::Create { name, image, json } => create::create(&name, &image, json),
        Request::Enter { name, root } => enter::enter(&name, root),
        Request::Run { name, root, command } => enter::run(&name, root, &command),
        Request::List { json } => list(json),
        Request::Stop { name } => stop(&name),
        Request::Remove { name, force } => remove(&name, force),
    }
}

/// Reads the command line, checking names and the image before anything
/// reaches Podman.
fn parse(args: &mut Args) -> Result<Request, Fail> {
    let Some(command) = args.subcommand() else { return Err(usage(USAGE.into())) };
    let command = command.to_string_lossy().into_owned();
    if command == "run" {
        return parse_run(args.rest());
    }
    let mut names = Vec::new();
    let (mut image, mut json, mut root, mut force) = (None, false, false, false);
    while let Some(arg) = args.next()? {
        match (command.as_str(), arg) {
            ("create", Arg::Long(option)) if option == "image" => image = Some(args.text()?),
            ("create" | "list", Arg::Long(option)) if option == "json" => json = true,
            ("enter", Arg::Long(option)) if option == "root" => root = true,
            ("remove", Arg::Long(option)) if option == "force" => force = true,
            (_, Arg::Operand(name)) if names.is_empty() && command != "list" => {
                names.push(devbox_name(&name)?);
            }
            (_, other) => return Err(args.unknown(&other)),
        }
    }
    let name = names.pop();
    let named = |name: Option<String>| {
        name.ok_or_else(|| usage(format!("devbox {command}: give the devbox's name")))
    };
    match command.as_str() {
        "create" => Ok(Request::Create {
            name: name.unwrap_or_else(|| DEFAULT_NAME.into()),
            image: images::reference(image.as_deref().unwrap_or(images::DEFAULT))?,
            json,
        }),
        "enter" => Ok(Request::Enter { name: name.unwrap_or_else(|| DEFAULT_NAME.into()), root }),
        "list" => Ok(Request::List { json }),
        "stop" => Ok(Request::Stop { name: named(name)? }),
        "remove" => Ok(Request::Remove { name: named(name)?, force }),
        _ => Err(usage(USAGE.into())),
    }
}

/// `run NAME [--root] -- COMMAND [ARGUMENT]...`: everything after `--` is
/// the command's, options included.
fn parse_run(mut words: Vec<OsString>) -> Result<Request, Fail> {
    let form = || usage("devbox run: give NAME [--root] -- COMMAND [ARGUMENT]...".into());
    let end = words.iter().position(|word| word == "--").ok_or_else(form)?;
    let command = words.split_off(end + 1);
    words.pop();
    let mut name = None;
    let mut root = false;
    for word in words {
        if word == "--root" {
            root = true;
        } else if name.is_none() && !word.to_string_lossy().starts_with('-') {
            name = Some(devbox_name(&word)?);
        } else {
            return Err(form());
        }
    }
    match name {
        Some(name) if !command.is_empty() => Ok(Request::Run { name, root, command }),
        _ => Err(form()),
    }
}

fn devbox_name(word: &std::ffi::OsStr) -> Result<String, Fail> {
    let name = word.to_string_lossy().into_owned();
    check_name("devbox", &name)?;
    Ok(name)
}

/// One devbox, as `list --json` shows it.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Devbox {
    name: String,
    image: String,
    /// Podman's: `created`, `running`, `exited` and the others.
    state: String,
    /// In RFC 3339, in UTC, as containers(1) gives times.
    created: String,
}

/// What `podman ps --format json` says of a container, as far as a devbox
/// needs it.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listed {
    names: Vec<String>,
    image: String,
    state: String,
    created: i64,
}

/// The devboxes in Podman's `ps` answer `json`, by name.
fn devboxes_in(json: &[u8]) -> Result<Vec<Devbox>, Fail> {
    let listed: Vec<Listed> = serde_json::from_slice(json).map_err(|error| {
        fail(format!("Podman's list of containers does not read: {error} (CTR-114)"))
    })?;
    let mut devboxes: Vec<Devbox> = listed
        .into_iter()
        .filter_map(|container| {
            Some(Devbox {
                name: container.names.into_iter().next()?,
                image: container.image,
                state: container.state,
                created: util::time_text(container.created, "%FT%TZ", true),
            })
        })
        .collect();
    devboxes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(devboxes)
}

fn devboxes(podman: &Podman) -> Result<Vec<Devbox>, Fail> {
    let filter = format!("annotation={MARK}");
    let json = podman.output(&["ps", "--all", "--filter", &filter, "--format", "json"])?;
    devboxes_in(&json)
}

/// The devbox called `name`. A container that is no devbox is not found,
/// so that `devbox` never enters or removes one.
fn devbox_called(podman: &Podman, name: &str) -> Result<Devbox, Fail> {
    devboxes(podman)?.into_iter().find(|devbox| devbox.name == name).ok_or_else(|| {
        fail(format!("there is no devbox called {name}; `devbox list` shows them (CTR-103)"))
    })
}

fn print_json(value: &impl Serialize) -> Result<(), Fail> {
    let text = serde_json::to_string(value)
        .map_err(|error| fail(format!("cannot write the answer: {error} (CTR-114)")))?;
    writeln!(io::stdout(), "{text}")?;
    Ok(())
}

fn list(json: bool) -> Result<i32, Fail> {
    let devboxes = devboxes(&Podman::ready(Store::Own)?)?;
    if json {
        print_json(&devboxes)?;
        return Ok(0);
    }
    io::stdout().write_all(table(&devboxes).as_bytes())?;
    Ok(0)
}

/// `list`'s table.
fn table(devboxes: &[Devbox]) -> String {
    let width = |of: fn(&Devbox) -> &str, heading: &str| {
        devboxes.iter().map(|devbox| util::width(of(devbox))).fold(heading.len(), usize::max)
    };
    let name = width(|devbox| &devbox.name, "NAME");
    let image = width(|devbox| &devbox.image, "IMAGE");
    let state = width(|devbox| &devbox.state, "STATE");
    let mut table = format!("{:name$}  {:image$}  {:state$}  CREATED\n", "NAME", "IMAGE", "STATE");
    for devbox in devboxes {
        table.push_str(&format!(
            "{:name$}  {:image$}  {:state$}  {}\n",
            devbox.name, devbox.image, devbox.state, devbox.created
        ));
    }
    table
}

fn stop(name: &str) -> Result<i32, Fail> {
    let podman = Podman::ready(Store::Own)?;
    devbox_called(&podman, name)?;
    podman.output(&["stop", name])?;
    Ok(0)
}

/// Whether a container in `state` still has processes, which `remove` ends
/// only with `--force`.
fn is_live(state: &str) -> bool {
    matches!(state, "running" | "paused" | "stopping")
}

fn remove(name: &str, force: bool) -> Result<i32, Fail> {
    let podman = Podman::ready(Store::Own)?;
    let devbox = devbox_called(&podman, name)?;
    if force {
        podman.output(&["rm", "--force", name])?;
    } else if is_live(&devbox.state) {
        return Err(fail(format!(
            "{name} is {}: stop it first with `devbox stop {name}`, or give --force (CTR-113)",
            devbox.state
        )));
    } else {
        podman.output(&["rm", name])?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(words: &[&str]) -> Result<Request, Fail> {
        parse(&mut Args::new("devbox", words.iter().map(OsString::from).collect()))
    }

    #[test]
    fn a_name_and_an_image_have_defaults() {
        assert_eq!(
            parsed(&["create"]).unwrap(),
            Request::Create {
                name: "devbox".into(),
                image: "quay.io/toolbx/ubuntu-toolbox:24.04".into(),
                json: false,
            }
        );
        assert_eq!(
            parsed(&["create", "work", "--image", "fedora", "--json"]).unwrap(),
            Request::Create {
                name: "work".into(),
                image: "registry.fedoraproject.org/fedora-toolbox:43".into(),
                json: true,
            }
        );
        assert_eq!(
            parsed(&["enter", "--root"]).unwrap(),
            Request::Enter { name: "devbox".into(), root: true }
        );
    }

    #[test]
    fn what_follows_the_two_dashes_is_the_commands() {
        assert_eq!(
            parsed(&["run", "cdev", "--root", "--", "sh", "-c", "exit 7", "--", "--root"]).unwrap(),
            Request::Run {
                name: "cdev".into(),
                root: true,
                command: ["sh", "-c", "exit 7", "--", "--root"].map(OsString::from).into(),
            }
        );
    }

    #[test]
    fn the_other_commands_take_their_names_and_options() {
        assert_eq!(parsed(&["list", "--json"]).unwrap(), Request::List { json: true });
        assert_eq!(parsed(&["stop", "a"]).unwrap(), Request::Stop { name: "a".into() });
        assert_eq!(
            parsed(&["remove", "--force", "a"]).unwrap(),
            Request::Remove { name: "a".into(), force: true }
        );
    }

    #[test]
    fn a_mistake_in_the_command_line_is_a_usage_failure() {
        let mistakes: &[&[&str]] = &[
            &[],
            &["shell"],
            &["stop"],
            &["remove"],
            &["run", "a"],
            &["run", "a", "id"],
            &["run", "a", "--"],
            &["run", "--", "id"],
            &["run", "a", "b", "--", "id"],
            &["list", "a"],
            &["enter", "a", "b"],
            &["stop", "-a"],
            &["create", "--image"],
            &["create", "--root"],
            &["enter", "a/b"],
        ];
        for words in mistakes {
            assert!(parsed(words).unwrap_err().usage, "{words:?}");
        }
    }

    #[test]
    fn a_short_name_that_is_not_listed_is_refused_as_such() {
        let refused = parsed(&["create", "a", "--image", "nginx"]).unwrap_err();
        assert!(refused.message.ends_with("(CTR-104)"), "{}", refused.message);
    }

    const PS: &str = r#"[
        {"Id": "b2", "Names": ["work"], "Image": "registry.fedoraproject.org/fedora-toolbox:43",
         "State": "exited", "Created": 1766300000, "Labels": {"io.dukovo.devbox": "1"}},
        {"Id": "a1", "Names": ["cdev"], "Image": "docker.io/library/alpine:3.22",
         "State": "running", "Created": 1766300100, "ExitCode": 0}
    ]"#;

    #[test]
    fn a_devbox_is_listed_by_name_with_image_state_and_time() {
        let devboxes = devboxes_in(PS.as_bytes()).unwrap();
        assert_eq!(
            serde_json::to_string(&devboxes[0]).unwrap(),
            r#"{"name":"cdev","image":"docker.io/library/alpine:3.22","state":"running","created":"2025-12-21T06:55:00Z"}"#
        );
        assert_eq!(devboxes[1].name, "work");
        let table = table(&devboxes);
        let mut lines = table.lines();
        assert!(lines.next().unwrap().starts_with("NAME  IMAGE "));
        assert!(lines.next().unwrap().starts_with("cdev  docker.io/library/alpine:3.22 "));
        assert!(devboxes_in(b"[]").unwrap().is_empty());
        assert!(devboxes_in(b"").is_err());
    }

    #[test]
    fn only_a_stopped_devbox_is_removed_without_force() {
        assert!(is_live("running") && is_live("paused"));
        assert!(!is_live("exited") && !is_live("created"));
    }
}
