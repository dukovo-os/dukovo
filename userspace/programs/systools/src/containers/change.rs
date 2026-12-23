// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! containers(1)'s changes to containers (ADR 1156): `start`, `stop`,
//! `restart`, `pause`, `resume`, `remove`, `health`, `rename`, `project`,
//! `connect`, `disconnect`, `checkpoint`, `restore`, `run` and `shell`.
//! Each reads the state before and after it, so that `changed` says
//! whether the machine is different.

use std::os::unix::process::ExitStatusExt;

use serde::Deserialize;

use super::output::{Change, podman_rows};
use super::podman::{Podman, SHELL_OPTIONS, Store};
use super::read::{inspect_one, inspect_store};
use super::record::{Inspected, PROJECT_LABEL};
use super::resources::network_name;
use super::rules::Caller;
use super::spec::{Checked, Network};
use super::{checkpoint, secrets, stop};
use crate::util::{self, Fail, fail, usage};

/// A change of a container's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Start,
    Stop,
    Restart,
    Pause,
    Resume,
}

impl Verb {
    /// Podman's command for it.
    fn command(self) -> &'static str {
        match self {
            Verb::Start => "start",
            Verb::Stop => "stop",
            Verb::Restart => "restart",
            Verb::Pause => "pause",
            Verb::Resume => "unpause",
        }
    }

    /// What the text output says of a container that it changed.
    fn done(self) -> &'static str {
        match self {
            Verb::Start => "started",
            Verb::Stop => "stopped",
            Verb::Restart => "restarted",
            Verb::Pause => "paused",
            Verb::Resume => "resumed",
        }
    }

    /// Whether a container in `state` needs Podman to run for it; `false`
    /// when it is as asked already.
    ///
    /// # Errors
    ///
    /// CTR-113 for a pause of a container that does not run, or a resume
    /// of one that is not paused.
    fn needed(self, state: &str) -> Result<bool, Fail> {
        let refused = |why: &str| Err(fail(format!("the container is {state}: {why} (CTR-113)")));
        match self {
            Verb::Start => Ok(state != "running"),
            Verb::Stop => {
                Ok(matches!(state, "running" | "paused" | "stopping" | "restarting" | "removing"))
            }
            Verb::Restart => Ok(true),
            Verb::Pause => match state {
                "paused" => Ok(false),
                "running" => Ok(true),
                _ => refused("only a running container can be paused"),
            },
            Verb::Resume => match state {
                "running" => Ok(false),
                "paused" => Ok(true),
                _ => refused("only a paused container can be resumed"),
            },
        }
    }
}

/// What a change of state is judged by: the state, and when the container
/// last started and ended, which a start of a command that ends at once
/// moves.
fn mark(inspected: &Inspected) -> (String, String, String) {
    let state = &inspected.state;
    (state.status.clone(), state.started_at.clone(), state.finished_at.clone())
}

/// `containers start|stop|restart|pause|resume NAME`.
pub fn state(podman: &Podman, verb: Verb, container: &str, json: bool) -> Result<(), Fail> {
    let before = inspect_one(podman, container)?;
    let changed = if verb.needed(&before.state.status)? {
        podman.output(&["container", verb.command(), &before.id])?;
        mark(&before) != mark(&inspect_one(podman, &before.id)?)
    } else {
        false
    };
    let said = if changed {
        format!("{} {container}", verb.done())
    } else {
        format!("{container} is {} already", before.state.status)
    };
    Change::new(changed).print(json, &said)
}

/// `containers remove NAME`: the container, and the secrets made for it
/// that no other container is given.
pub fn remove(
    podman: &Podman,
    container: &str,
    force: bool,
    volumes: bool,
    json: bool,
) -> Result<(), Fail> {
    let before = inspect_one(podman, container)?;
    let name = before.name.trim_start_matches('/');
    // Read first: a removed container's secrets can be asked for no more.
    let secrets = if before.own_secrets().is_empty() {
        Vec::new()
    } else {
        before.unshared_secrets(&inspect_store(podman)?.0)
    };
    let mut args = vec!["container", "rm"];
    if force {
        args.push("--force");
    }
    if volumes {
        args.push("--volumes");
    }
    args.push(&before.id);
    podman.output(&args)?;
    secrets::remove(podman, &secrets)?;
    Change::new(true).print(json, &format!("removed {name}"))
}

/// `containers health NAME`: runs the health check once. A failing check
/// is its answer, not a failure of the command.
pub fn health(podman: &Podman, container: &str, json: bool) -> Result<(), Fail> {
    let inspected = inspect_one(podman, container)?;
    let before = inspected.health();
    podman.output(&["healthcheck", "run", "--ignore-result", &inspected.id])?;
    let after = inspect_one(podman, &inspected.id)?.health();
    let said = after.clone().unwrap_or_else(|| "no health check".into());
    let mut change = Change::new(before != after);
    change.health = after;
    change.print(json, &said)
}

/// `containers rename NAME NEW`.
pub fn rename(podman: &Podman, container: &str, new: &str, json: bool) -> Result<(), Fail> {
    let inspected = inspect_one(podman, container)?;
    let changed = inspected.name.trim_start_matches('/') != new;
    if changed {
        podman.output(&["container", "rename", &inspected.id, new])?;
    }
    Change::new(changed).print(json, &format!("{container} is {new}"))
}

/// A container of a project, as `ps` gives it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Member {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "State", default)]
    state: String,
    #[serde(rename = "StartedAt", default)]
    started: i64,
    #[serde(rename = "ExitedAt", default)]
    exited: i64,
}

fn members(podman: &Podman, filter: &str) -> Result<Vec<Member>, Fail> {
    let args = ["ps", "--all", "--filter", filter, "--format", "json"];
    let mut members: Vec<Member> = podman_rows(podman, "container list", &args)?;
    members.sort();
    Ok(members)
}

/// Whether any of `members` needs Podman to run `verb` for the project.
fn project_needs(verb: Verb, members: &[Member]) -> bool {
    members.iter().any(|member| verb.needed(&member.state).unwrap_or(false))
}

/// `containers project start|stop|restart PROJECT`: every container of the
/// Compose project.
pub fn project(podman: &Podman, verb: Verb, project: &str, json: bool) -> Result<(), Fail> {
    let filter = format!("label={PROJECT_LABEL}={project}");
    let before = members(podman, &filter)?;
    if before.is_empty() {
        return Err(fail(format!("there is no project called {project} (CTR-103)")));
    }
    let changed = if project_needs(verb, &before) {
        podman.output(&[verb.command(), "--filter", &filter])?;
        before != members(podman, &filter)?
    } else {
        false
    };
    let said = if changed {
        format!("{} project {project}", verb.done())
    } else {
        format!("nothing of project {project} to change")
    };
    Change::new(changed).print(json, &said)
}

/// `containers connect|disconnect NETWORK NAME`.
pub fn network(
    podman: &Podman,
    connect: bool,
    network: &str,
    container: &str,
    json: bool,
) -> Result<(), Fail> {
    let network = &network_name(podman, network)?;
    let inspected = inspect_one(podman, container)?;
    let changed = inspected.networks().contains(network) != connect;
    let verb = if connect { "connect" } else { "disconnect" };
    if changed {
        podman.output(&["network", verb, network, &inspected.id])?;
    }
    let said = if changed {
        format!("{verb}ed {container} and {network}")
    } else {
        format!("{container} is {}on {network} already", if connect { "" } else { "not " })
    };
    Change::new(changed).print(json, &said)
}

/// The options of `checkpoint`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checkpoint {
    pub leave_running: bool,
    pub tcp_established: bool,
    pub to_file: bool,
}

/// `containers checkpoint NAME`.
pub fn checkpoint(
    podman: &Podman,
    caller: &Caller,
    container: &str,
    options: Checkpoint,
    json: bool,
) -> Result<(), Fail> {
    let inspected = inspect_one(podman, container)?;
    let status = &inspected.state.status;
    if status != "running" && status != "paused" {
        return Err(fail(format!(
            "the container is {status}: only a running container can be checkpointed (CTR-113)"
        )));
    }
    if let Some(why) = inspected.no_checkpoint() {
        return Err(fail(format!("{container} cannot be checkpointed: {why} (CTR-112)")));
    }
    let mut change = Change::new(true);
    let said = if options.to_file {
        if *podman.store() != Store::Own {
            return Err(usage("a service's containers are not checkpointed here".into()));
        }
        let file = checkpoint::save(podman, caller, &inspected, options)?;
        change.file = Some(file.clone());
        file
    } else {
        let mut args = vec!["container", "checkpoint"];
        if options.leave_running {
            args.push("--leave-running");
        }
        if options.tcp_established {
            args.push("--tcp-established");
        }
        args.push(&inspected.id);
        podman.output(&args)?;
        format!("checkpointed {container}")
    };
    change.print(json, &said)
}

/// `containers restore NAME`, from the checkpoint Podman kept.
pub fn restore(
    podman: &Podman,
    container: &str,
    tcp_established: bool,
    json: bool,
) -> Result<(), Fail> {
    let inspected = inspect_one(podman, container)?;
    let running = inspected.state.status == "running";
    if !running {
        let mut args = vec!["container", "restore"];
        if tcp_established {
            args.push("--tcp-established");
        }
        args.push(&inspected.id);
        podman.output(&args)?;
    }
    let said = if running { "is running already" } else { "restored" };
    Change::new(!running).print(json, &format!("{container}: {said}"))
}

/// `containers restore --from-file FILE`.
pub fn restore_file(
    podman: &Podman,
    caller: &Caller,
    file: &str,
    name: Option<&str>,
    tcp_established: bool,
    json: bool,
) -> Result<(), Fail> {
    checkpoint::restore(podman, caller, file, name, tcp_established)?;
    Change::new(true).print(json, &format!("restored {file}"))
}

/// Checks that the names of `given`, read from the standard input, are the
/// spec's `secret_names`.
fn same_names(spec: &[String], given: &[secrets::Secret]) -> Result<(), Fail> {
    let mut wanted: Vec<&str> = spec.iter().map(String::as_str).collect();
    let mut named: Vec<&str> = given.iter().map(|secret| secret.name.as_str()).collect();
    wanted.sort_unstable();
    named.sort_unstable();
    if wanted == named {
        return Ok(());
    }
    Err(usage(format!(
        "the standard input gives the secrets [{}] and the spec names [{}]",
        named.join(", "),
        wanted.join(", ")
    )))
}

/// Takes away the container `name` that a `create` which a signal ended may
/// have left: one of that name that was made at `since` or later, in seconds
/// since 1970. An older one is somebody's, and why the `create` failed.
fn remove_left(podman: &Podman, name: &str, since: i64) -> Result<(), Fail> {
    let id = inspect_one(podman, name)?.id;
    let made = podman.output(&["container", "inspect", "--format", "{{.Created.Unix}}", &id])?;
    if String::from_utf8_lossy(&made).trim().parse::<i64>().is_ok_and(|made| made >= since) {
        podman.output(&["container", "rm", "--force", "--volumes", &id])?;
    }
    Ok(())
}

/// Makes the container of `checked`, with Podman's `arguments` for its
/// secrets, and gives its ID.
fn create(
    podman: &Podman,
    caller: &Caller,
    checked: &Checked,
    arguments: &[String],
) -> Result<String, Fail> {
    let since = util::now_ns() / 1_000_000_000;
    match podman.output(&checked.create_words(caller, arguments)) {
        Ok(output) => String::from_utf8_lossy(&output)
            .split_whitespace()
            .last()
            .map(str::to_string)
            .ok_or_else(|| fail("Podman made a container and gave no ID (CTR-114)".into())),
        Err(failed) => {
            if let (true, Some(name)) = (stop::asked(), &checked.spec.name) {
                // The stop is what is told, and most often there is no
                // container to take away.
                let _ = remove_left(podman, name, i64::try_from(since).unwrap_or(i64::MAX));
            }
            stop::check()?;
            Err(failed)
        }
    }
}

/// `containers run --spec JSON`, with the secrets' values on the standard
/// input. A run that fails, or that a signal stops, takes away the container
/// and the secrets it made.
pub fn run(podman: &Podman, caller: &Caller, checked: &Checked, json: bool) -> Result<(), Fail> {
    let spec = &checked.spec;
    let given = if spec.secret_names.is_empty() { Vec::new() } else { secrets::read_input()? };
    same_names(&spec.secret_names, &given)?;
    if let Network::Named(name) = &checked.network {
        // Podman would take the start of another network's ID for it.
        network_name(podman, name)?;
    }
    stop::hold()?;
    let made = secrets::make(podman, spec.name.as_deref(), &given)?;
    // A `podman run` whose start fails leaves its container behind, under
    // the name asked for, so the two steps are taken apart.
    let id = create(podman, caller, checked, &made.arguments())?;
    let started = stop::check().and_then(|()| podman.output(&["container", "start", &id]));
    if let Err(failed) = started {
        // The start's failure is what is told, whether or not this works.
        let _ = podman.output(&["container", "rm", "--force", "--volumes", &id]);
        return Err(failed);
    }
    made.keep();
    let mut change = Change::new(true);
    change.id = Some(id.clone());
    change.print(json, &id)
}

/// Podman's arguments for a shell in `container`.
fn shell_words(container: &str) -> Vec<&str> {
    let mut words = vec!["exec", "-it"];
    words.extend(SHELL_OPTIONS);
    words.extend([container, "/bin/sh"]);
    words
}

/// `containers shell NAME`: a shell in the container on the caller's
/// terminal, whose exit status is the command's.
pub fn shell(podman: &Podman, container: &str) -> Result<i32, Fail> {
    let inspected = inspect_one(podman, container)?;
    let status = inspected.state.status;
    if status != "running" {
        return Err(fail(format!(
            "the container is {status}: only a running container has a shell (CTR-113)"
        )));
    }
    let status = podman
        .command(&shell_words(&inspected.id))?
        .status()
        .map_err(|error| fail(format!("cannot run Podman: {error} (CTR-114)")))?;
    Ok(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::super::record::tests::web;
    use super::super::secrets::Secret;
    use super::*;

    #[test]
    fn a_change_needs_podman_only_when_the_state_differs() {
        for (verb, state, needed) in [
            (Verb::Start, "exited", Some(true)),
            (Verb::Start, "running", Some(false)),
            (Verb::Stop, "running", Some(true)),
            (Verb::Stop, "paused", Some(true)),
            (Verb::Stop, "exited", Some(false)),
            (Verb::Stop, "created", Some(false)),
            (Verb::Restart, "exited", Some(true)),
            (Verb::Pause, "running", Some(true)),
            (Verb::Pause, "paused", Some(false)),
            (Verb::Pause, "exited", None),
            (Verb::Resume, "paused", Some(true)),
            (Verb::Resume, "running", Some(false)),
            (Verb::Resume, "exited", None),
        ] {
            match (verb.needed(state), needed) {
                (Ok(got), Some(expected)) => assert_eq!(got, expected, "{verb:?} {state}"),
                (Err(failure), None) => assert!(failure.message.ends_with("(CTR-113)")),
                (got, _) => panic!("{verb:?} {state}: {}", got.is_ok()),
            }
        }
    }

    #[test]
    fn a_shell_ends_with_its_terminal_and_has_every_key() {
        assert_eq!(
            shell_words("web"),
            ["exec", "-it", "--env", "HULL_EXEC_HANGS_UP=1", "--detach-keys=", "web", "/bin/sh"]
        );
    }

    #[test]
    fn a_start_of_a_command_that_ends_at_once_still_changed() {
        let before = web();
        let mut after = before.clone();
        assert_eq!(mark(&before), mark(&after));
        after.state.started_at = "2026-12-21T11:00:00Z".into();
        assert_ne!(mark(&before), mark(&after));
    }

    #[test]
    fn a_project_changes_when_any_container_needs_it() {
        let members: Vec<Member> = serde_json::from_str(
            r#"[{"Id": "1", "State": "running", "StartedAt": 5, "ExitedAt": 0}, {"Id": "2", "State": "exited"}]"#,
        )
        .unwrap();
        assert!(project_needs(Verb::Start, &members));
        assert!(project_needs(Verb::Stop, &members));
        assert!(!project_needs(Verb::Stop, &members[1..]));
        assert!(!project_needs(Verb::Start, &members[..1]));
    }

    #[test]
    fn the_secrets_given_are_the_specs() {
        let secret = |name: &str| Secret { name: name.into(), value: b"v".to_vec() };
        let names = vec!["B".to_string(), "A".to_string()];
        assert!(same_names(&names, &[secret("A"), secret("B")]).is_ok());
        for given in [vec![secret("A")], vec![secret("A"), secret("C")], Vec::new()] {
            let refused = same_names(&names, &given).unwrap_err();
            assert!(refused.usage && !refused.message.contains("\"v\""));
        }
    }
}
