// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `service add NAME --container --spec JSON` and `service remove NAME`
//! (service(8), ADR 1152): the file of a service that runs a container,
//! written from the spec `containers run` takes (containers(1)), and
//! taken away again.
//!
//! The permissions of the file are derived from the spec, and the file is
//! checked as `service check` checks one. `remove` takes only a file with
//! the line `add` writes first, so that it cannot remove one a person
//! wrote. The `containers-cli` boot test covers both.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use manifest::service::{self, STATES};
use serde::Serialize;

use crate::containers::rules::{self, Caller};
use crate::containers::spec::{self, Checked, Given, Network, Protocol, Spec};
use crate::util::{self, Fail, fail, usage};
use crate::{json, servicefiles, subvolume};

/// The line of a file `service add` wrote, which `service remove` asks for.
const MARK: &str = "# made by service add";

const ADD_USAGE: &str =
    "Usage: service add NAME --container --spec JSON [--no-outbound] [--dry-run] [--json]";

const REMOVE_USAGE: &str = "Usage: service remove NAME [--forget] [--json]";

/// The folders the two commands read and change.
struct Places {
    /// [`servicefiles::DIR`].
    services: PathBuf,
    /// The system's own service files, whose names are taken too.
    defaults: PathBuf,
    /// Spark's last good copies.
    good: PathBuf,
    /// The services' state folders.
    states: PathBuf,
}

impl Places {
    fn system() -> Places {
        Places {
            services: servicefiles::DIR.into(),
            defaults: servicefiles::DEFAULTS.into(),
            good: servicefiles::GOOD.into(),
            states: STATES.into(),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.services.join(format!("{name}.toml"))
    }

    /// Whether the state folder of `name` is one that a container service
    /// left: it holds a Podman store, and no service has the name.
    fn is_left(&self, name: &str) -> bool {
        !self.defaults.join(format!("{name}.toml")).exists()
            && self.states.join(name).join("storage").is_dir()
    }
}

/// What `service add` was asked for.
#[derive(Debug, PartialEq, Eq)]
struct Add<'a> {
    name: &'a str,
    spec: &'a str,
    outbound: bool,
    dry_run: bool,
    json: bool,
}

/// `NAME --container --spec JSON [--no-outbound] [--dry-run] [--json]`.
fn add_options(operands: &[String]) -> Result<Add<'_>, Fail> {
    let (mut name, mut spec) = (None, None);
    let (mut container, mut outbound, mut dry_run, mut json) = (false, true, false, false);
    let mut items = operands.iter();
    while let Some(item) = items.next() {
        match item.as_str() {
            "--container" => container = true,
            "--spec" => spec = items.next(),
            "--no-outbound" => outbound = false,
            "--dry-run" => dry_run = true,
            "--json" => json = true,
            other if other.starts_with('-') => {
                return Err(usage(format!("service add: unknown option `{other}'")));
            }
            other if name.is_none() => name = Some(other),
            _ => return Err(usage(ADD_USAGE.into())),
        }
    }
    match (name, spec) {
        (Some(name), Some(spec)) if container => Ok(Add { name, spec, outbound, dry_run, json }),
        _ => Err(usage(ADD_USAGE.into())),
    }
}

/// A file `service add` made, or with `--dry-run` would make.
#[derive(Debug)]
struct Added {
    path: PathBuf,
    text: String,
    /// What the file lets the service do, in words.
    permissions: Vec<String>,
    /// Whether the file holds environment values, which anyone who reads
    /// it reads.
    environment: bool,
}

/// `service add --dry-run --json`, as the console's review step reads it.
#[derive(Serialize)]
struct Review<'a> {
    /// False: it writes nothing.
    changed: bool,
    file: &'a str,
    permissions: &'a [String],
}

/// What `service add --json` prints of a file it wrote.
#[derive(Serialize)]
struct Written<'a> {
    changed: bool,
    name: &'a str,
    file: String,
}

/// `service add`.
pub(super) fn add(operands: &[String]) -> Result<i32, Fail> {
    let options = add_options(operands)?;
    if !options.dry_run && util::own_user() != 0 {
        return Err(fail(format!(
            "only root may add a service: elevate first, as `sudo service add {} ...`",
            options.name
        )));
    }
    let added = add_in(&Places::system(), &options, &Caller::current())?;
    if added.environment {
        eprintln!(
            "service: the environment values in {} are readable by anyone who reads service files",
            added.path.display()
        );
    }
    let name = options.name;
    match (options.dry_run, options.json) {
        (true, true) => {
            json::print(&review(&added))?;
        }
        (true, false) => {
            println!("{}\nPermissions:", added.text);
            for permission in &added.permissions {
                println!("  {permission}");
            }
        }
        (false, true) => {
            let file = added.path.display().to_string();
            json::print(&Written { changed: true, name, file })?;
        }
        (false, false) => println!(
            "wrote {}: start it with `service {name} start`, and have it start at boot with \
             `service {name} enable`",
            added.path.display()
        ),
    }
    Ok(0)
}

/// What `service add --dry-run --json` prints of `added`.
fn review(added: &Added) -> Review<'_> {
    Review { changed: false, file: &added.text, permissions: &added.permissions }
}

/// Checks `text`, the spec of the service `name`, by what it says itself,
/// as `service add` does before it asks who gives it: for the web console,
/// which refuses a wrong one before it runs anything.
///
/// # Errors
///
/// As [`spec::check_alone`], and a usage failure for what a service does
/// not take.
pub(crate) fn check_spec(name: &str, text: &str) -> Result<(), Fail> {
    let spec = spec::parse(text)?;
    spec::check_alone(&spec)?;
    refuse(name, &spec)
}

/// Checks the request and writes the file into `places`, unless it is a
/// dry run.
fn add_in(places: &Places, options: &Add, caller: &Caller) -> Result<Added, Fail> {
    let name = options.name;
    service::check_name(name).map_err(usage)?;
    let checked = spec::check(spec::parse(options.spec)?, caller)?;
    refuse(name, &checked.spec)?;
    for path in sources(&checked).into_keys() {
        rules::reached_by_a_service(path)?;
    }
    let path = places.file(name);
    let taken = || {
        fail(format!(
            "That name is already taken: there is a service called {name} already (CTR-106)"
        ))
    };
    let default = places.defaults.join(format!("{name}.toml"));
    if path.symlink_metadata().is_ok() || default.symlink_metadata().is_ok() {
        return Err(taken());
    }
    let text = file_text(&checked, &util::user_name(caller.asker), options.outbound);
    servicefiles::check_text(&path, &text)?;
    let permissions = permission_words(&checked, options.outbound);
    let environment = !checked.spec.environment.is_empty();
    if !options.dry_run {
        servicefiles::write_new(&path, &text).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => taken(),
            _ => util::failed(&path.display(), error),
        })?;
    }
    Ok(Added { path, text, permissions, environment })
}

/// What `containers run` takes and a service does not.
fn refuse(name: &str, spec: &Spec) -> Result<(), Fail> {
    let why = if spec.name.is_some() {
        &format!(
            "name is not taken: the service's container is called {}",
            service::container_name(name)
        )
    } else if rules::is_image_id(&spec.image) {
        "image is an ID, and a service names its image in full"
    } else if spec.restart.is_some() {
        "restart is not taken: Spark restarts a service"
    } else if spec.health.is_some() {
        "health is not taken: a container service has no health check of Podman's"
    } else if !spec.secret_names.is_empty() {
        "secret_names are not taken: a service file holds no secrets"
    } else if spec.network.as_deref() == Some("host") {
        "network \"host\" is refused: a service does not take the machine's network"
    } else if spec.cpus.is_some() {
        "cpus is not taken: a service has no limit of processors"
    } else {
        return Ok(());
    };
    Err(usage(format!("the spec's {why}")))
}

/// Each host port of the spec once, in order.
fn listened(checked: &Checked) -> BTreeSet<u16> {
    checked.spec.ports.iter().map(|port| port.host).collect()
}

/// Each machine folder of the spec once, with whether the container may
/// change it: a folder given twice may be changed if either row says so.
fn sources(checked: &Checked) -> BTreeMap<&str, bool> {
    let mut sources = BTreeMap::new();
    for (folder, given) in checked.spec.folders.iter().zip(&checked.given) {
        if let Given::Source(path) = given {
            *sources.entry(path.as_str()).or_insert(false) |= !folder.read_only;
        }
    }
    sources
}

/// What the file lets the service do, a phrase for each permission, as
/// `service status` words them.
fn permission_words(checked: &Checked, outbound: bool) -> Vec<String> {
    let mut words: Vec<String> =
        listened(checked).iter().map(|port| format!("listens on port {port}")).collect();
    for (path, write) in sources(checked) {
        let verb = if write { "reads and changes" } else { "reads" };
        words.push(format!("{verb} {path}"));
    }
    if outbound {
        words.push("connects out".into());
    }
    words
}

/// `text` as a TOML basic string, which is always on one line, so that no
/// value of a spec can start a line of the file.
fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            c if c.is_control() => quoted.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// `items`, each a TOML value, as an array.
fn array(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(", "))
}

/// The service file of `checked`, which [`refuse`] has passed, for the
/// person `asker`: Spark holds the container's folders to the rule they were
/// checked by, for that person, at every start.
fn file_text(checked: &Checked, asker: &str, outbound: bool) -> String {
    let spec = &checked.spec;
    let mut text = format!(
        "{MARK}\nservice_version = 3\ndescription = {}\nenabled = false\n\n[container]\nimage = \
         {}\nasker = {}\n",
        quoted(&format!("Container of {}", spec.image)),
        quoted(&spec.image),
        quoted(asker),
    );
    let mut line = |key: &str, value: String| text.push_str(&format!("{key} = {value}\n"));
    if !spec.command.is_empty() {
        line("command", array(spec.command.iter().map(|word| quoted(word))));
    }
    if !spec.ports.is_empty() {
        let publish = spec.ports.iter().map(|port| {
            let udp = if port.protocol == Protocol::Udp { "/udp" } else { "" };
            quoted(&format!("{}:{}{udp}", port.host, port.container))
        });
        line("publish", array(publish));
    }
    if !spec.folders.is_empty() {
        let volumes = spec.folders.iter().zip(&checked.given).map(|(folder, given)| {
            let (Given::Source(source) | Given::Volume(source)) = given;
            let ro = if folder.read_only { ":ro" } else { "" };
            quoted(&format!("{source}:{}{ro}", folder.target))
        });
        line("volumes", array(volumes));
    }
    if !spec.environment.is_empty() {
        let variables: Vec<String> = spec
            .environment
            .iter()
            .map(|variable| format!("{} = {}", variable.name, quoted(&variable.value)))
            .collect();
        line("environment", format!("{{ {} }}", variables.join(", ")));
    }
    match &checked.network {
        Network::None => line("network", quoted("none")),
        Network::Named(name) => line("network", quoted(name)),
        Network::Default | Network::Host => {}
    }
    if spec.memory.is_some() || spec.processes.is_some() {
        text.push_str(
            "\n# The service's limits, which count Podman with its container.\n[limits]\n",
        );
        if let Some(memory) = spec.memory {
            text.push_str(&format!("memory = {memory}\n"));
        }
        if let Some(processes) = spec.processes {
            text.push_str(&format!("threads = {processes}\n"));
        }
    }
    let mut permissions = String::new();
    let mut line = |key: &str, value: String| permissions.push_str(&format!("{key} = {value}\n"));
    if outbound {
        line("network.outbound", "true".into());
    }
    let ports = listened(checked);
    if !ports.is_empty() {
        line("network.listen", array(ports.iter().map(u16::to_string)));
    }
    let sources = sources(checked);
    for (key, changes) in [("files.read", false), ("files.read-write", true)] {
        let paths = sources.iter().filter(|(_, write)| **write == changes);
        let paths: Vec<String> = paths.map(|(path, _)| quoted(path)).collect();
        if !paths.is_empty() {
            line(key, array(paths));
        }
    }
    if !permissions.is_empty() {
        text.push_str(&format!("\n[permissions]\n{permissions}"));
    }
    text
}

/// What `service remove --json` prints.
#[derive(Serialize)]
struct Removed<'a> {
    changed: bool,
    name: &'a str,
    /// Whether the state folder was removed too.
    forgot: bool,
}

/// `service remove`.
pub(super) fn remove(operands: &[String]) -> Result<i32, Fail> {
    let (mut name, mut forget, mut json) = (None, false, false);
    for operand in operands {
        match operand.as_str() {
            "--forget" => forget = true,
            "--json" => json = true,
            other if other.starts_with('-') => {
                return Err(usage(format!("service remove: unknown option `{other}'")));
            }
            other if name.is_none() => name = Some(other),
            _ => return Err(usage(REMOVE_USAGE.into())),
        }
    }
    let Some(name) = name else { return Err(usage(REMOVE_USAGE.into())) };
    if util::own_user() != 0 {
        return Err(fail(format!(
            "only root may remove a service: elevate first, as `sudo service remove {name}`"
        )));
    }
    let places = Places::system();
    remove_in(&places, name, forget, &stop)?;
    let state = places.states.join(name);
    if json {
        json::print(&Removed { changed: true, name, forgot: forget })?;
    } else if forget {
        println!("removed {name} and its state");
    } else {
        println!("removed {name}; its images and volumes stay in {}", state.display());
    }
    Ok(0)
}

/// Stops service `name` and waits until it has ended. One Spark does not
/// know has nothing to stop.
fn stop(name: &str) -> Result<(), Fail> {
    match super::change("stop", name, &["-q".into()]) {
        Err(failed) if !failed.message.starts_with("no service is called") => Err(failed),
        _ => Ok(()),
    }
}

/// Takes the service `name` that `service add` made out of `places`,
/// stopping it with `stop` first. Spark starts no service whose file is
/// gone, so it needs no word of this one.
///
/// With `forget`, the state folder goes before the file, so that a removal
/// that fails halfway can be asked for again. It may also be all that is
/// left, of a service removed earlier without `forget`.
fn remove_in(
    places: &Places,
    name: &str,
    forget: bool,
    stop: &dyn Fn(&str) -> Result<(), Fail>,
) -> Result<(), Fail> {
    service::check_name(name).map_err(usage)?;
    let path = places.file(name);
    let state = places.states.join(name);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(util::failed(&path.display(), error));
        }
        Err(_) if forget && places.is_left(name) => return forget_state(&state),
        Err(_) => return Err(fail(format!("there is no service called {name} (CTR-103)"))),
    };
    let container = service::from_toml(&text).is_ok_and(|file| file.container.is_some());
    if !container || !text.lines().any(|line| line == MARK) {
        return Err(fail(format!(
            "{} is not a container service's file that `service add` made, so it is not removed",
            path.display()
        )));
    }
    stop(name)?;
    if forget {
        forget_state(&state)?;
    }
    let over = places.services.join(service::OVERRIDES).join(format!("{name}.toml"));
    for file in [&path, &over] {
        match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(util::failed(&file.display(), error));
            }
            _ => {}
        }
    }
    servicefiles::forget_good_in(&places.good, name).map_err(fail)
}

/// Removes the state folder `state`, if it is there, with its Podman
/// storage, whose layers are subvolumes, some of them read-only, which
/// removing their files one by one cannot take.
fn forget_state(state: &Path) -> Result<(), Fail> {
    if state.symlink_metadata().is_err() {
        return Ok(());
    }
    remove_subvolumes(state)?;
    match fs::remove_dir_all(state) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(util::failed(&state.display(), error))
        }
        _ => Ok(()),
    }
}

/// Removes each subvolume at or beneath the folder `folder`, following no
/// link.
fn remove_subvolumes(folder: &Path) -> Result<(), Fail> {
    if subvolume::is_top(folder) {
        return subvolume::remove(folder);
    }
    let failed = |error| util::failed(&folder.display(), error);
    for entry in fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        if entry.file_type().map_err(failed)?.is_dir() {
            remove_subvolumes(&entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
