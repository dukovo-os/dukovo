// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The request of `containers run --spec` and `service add --container
//! --spec` (ADR 1156, ADR 1152): one JSON value holding the whole
//! container, checked field by field before Podman sees any of it, and the
//! words of Podman's `create` it becomes.
//!
//! What a spec says by itself is checked by [`check_alone`], which the web
//! console asks too before it starts anything, and what depends on who
//! gives it and on the machine by [`check`]. Every folder goes through
//! [`rules::allowed_source`] and every name through
//! [`rules::check_name`]; nothing in a spec reaches Podman as an
//! option of its own, as each value is the argument of the option before
//! it or joined to it with `=`.

use serde::Deserialize;

use super::rules::{self, Caller};
use crate::hull::assemble::layout;
use crate::util::{Fail, fail, usage};

/// The most bytes of a spec.
pub const SPEC_MAX: usize = 16 << 10;

/// The most published ports, folders and environment names of a spec.
pub const PORTS_MAX: usize = 16;
pub const FOLDERS_MAX: usize = 16;
pub const ENVIRONMENT_MAX: usize = 32;

/// The most words of a command or a health check, and bytes of one word.
pub const WORDS_MAX: usize = 256;
pub const WORD_MAX: usize = 4096;

/// The first port only root may publish on: below it, ports are root's.
pub const FIRST_FREE_PORT: u16 = 1024;

/// The fewest bytes of memory Podman starts a container with: 6 MiB.
pub const MEMORY_MIN: u64 = 6 << 20;

/// The most processors a container may be given.
pub const CPUS_MAX: f64 = 1024.0;

/// The longest time between two health checks: a day.
pub const HEALTH_EVERY_MAX: u32 = 86_400;

/// A container to run.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// Its image: a full reference or an image ID.
    pub image: String,
    pub name: Option<String>,
    /// The command, in place of the image's.
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub ports: Vec<Port>,
    #[serde(default)]
    pub folders: Vec<Folder>,
    /// Environment variables with their values, none of them secret.
    #[serde(default)]
    pub environment: Vec<Variable>,
    /// Environment variables whose values come on standard input as
    /// secrets.
    #[serde(default)]
    pub secret_names: Vec<String>,
    pub network: Option<String>,
    pub restart: Option<Restart>,
    pub cpus: Option<f64>,
    /// Bytes.
    pub memory: Option<u64>,
    pub processes: Option<u32>,
    pub health: Option<Health>,
}

/// A published port.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub host: u16,
    pub container: u16,
    #[serde(default)]
    pub protocol: Protocol,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Tcp,
    Udp,
}

impl Protocol {
    pub fn word(self) -> &'static str {
        match self {
            Protocol::Tcp => "tcp",
            Protocol::Udp => "udp",
        }
    }
}

/// A folder of the machine's, or a named volume, given to the container
/// at `target`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    pub source: Option<String>,
    pub volume: Option<String>,
    pub target: String,
    #[serde(default)]
    pub read_only: bool,
}

/// An environment variable and its value.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Variable {
    pub name: String,
    pub value: String,
}

/// What Podman does when the container ends, while the machine runs.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Restart {
    No,
    OnFailure,
    Always,
}

impl Restart {
    pub fn word(self) -> &'static str {
        match self {
            Restart::No => "no",
            Restart::OnFailure => "on-failure",
            Restart::Always => "always",
        }
    }
}

/// A health check: a command run every `every` seconds.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Health {
    pub command: Vec<String>,
    pub every: u32,
}

/// The network a spec names, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Network {
    /// Podman's default for the store.
    Default,
    None,
    /// The machine's own.
    Host,
    Named(String),
}

/// A folder given to the container, checked: a machine folder's clean
/// path, or a volume's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given {
    Source(String),
    Volume(String),
}

/// A spec once every field is checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    pub spec: Spec,
    pub network: Network,
    /// `spec.folders` in order, checked.
    pub given: Vec<Given>,
}

/// A wrong spec: a usage failure, which names the field.
fn wrong(field: &str, why: &str) -> Fail {
    usage(format!("the spec's {field} {why}"))
}

/// Reads `text`, a spec: JSON of at most [`SPEC_MAX`] bytes with no field
/// it does not know.
///
/// # Errors
///
/// A usage failure naming what is wrong.
pub fn parse(text: &str) -> Result<Spec, Fail> {
    if text.len() > SPEC_MAX {
        return Err(usage(format!("the spec has more than {SPEC_MAX} bytes")));
    }
    serde_json::from_str(text).map_err(|error| usage(format!("the spec is wrong: {error}")))
}

/// Checks a word of a command: not empty, at most [`WORD_MAX`] bytes,
/// without a NUL.
fn check_words(field: &str, words: &[String], empty_ok: bool) -> Result<(), Fail> {
    if words.is_empty() && !empty_ok {
        return Err(wrong(field, "needs at least one word"));
    }
    if words.len() > WORDS_MAX {
        return Err(wrong(field, &format!("has more than {WORDS_MAX} words")));
    }
    for word in words {
        if word.len() > WORD_MAX || word.contains('\0') {
            return Err(wrong(
                field,
                &format!("has a word longer than {WORD_MAX} bytes or with a NUL"),
            ));
        }
    }
    Ok(())
}

/// Whether `name` is an environment variable's name: `[A-Za-z_][A-Za-z0-9_]*`.
pub fn variable_ok(name: &str) -> bool {
    super::secrets::variable_ok(name)
}

/// A container's path: absolute, clean, not `/`, and without `:` or `,`,
/// which Podman's `--volume` takes as separators.
fn check_target(target: &str) -> Result<(), Fail> {
    let field = format!("folder target {target:?}");
    match rules::clean_path(target) {
        Some(clean) if clean == target && clean != "/" => {}
        _ => return Err(wrong(&field, "is not a clean full path other than /")),
    }
    if target.contains([':', ',']) {
        return Err(wrong(&field, "has a : or a ,"));
    }
    Ok(())
}

/// What `folder` gives, by its row alone: a source that is a clean full
/// path, or a volume's name, at a clean target.
fn given(folder: &Folder) -> Result<Given, Fail> {
    check_target(&folder.target)?;
    match (&folder.source, &folder.volume) {
        (Some(source), None) => {
            let clean = rules::clean_source(source)?;
            if clean.contains([':', ',']) {
                return Err(wrong(&format!("folder source {source:?}"), "has a : or a ,"));
            }
            Ok(Given::Source(clean))
        }
        (None, Some(volume)) => {
            rules::check_name("volume", volume)?;
            Ok(Given::Volume(volume.clone()))
        }
        _ => Err(wrong("folders", "need a source or a volume in each row, not both")),
    }
}

/// The network `spec` names.
fn network(spec: &Spec) -> Result<Network, Fail> {
    Ok(match spec.network.as_deref() {
        None | Some("default") => Network::Default,
        Some("none") => Network::None,
        Some("host") => Network::Host,
        Some(name) => {
            rules::check_name("network", name)?;
            Network::Named(name.to_string())
        }
    })
}

/// Checks `spec` for `caller`, as `run` takes it (ADR 1156): what it says
/// by itself ([`check_alone`]), a port below [`FIRST_FREE_PORT`] on the
/// host for root alone, and each folder one that the caller may give.
///
/// # Errors
///
/// As [`check_alone`], CTR-107 for a port only root may publish, or CTR-110
/// for a folder.
pub fn check(spec: Spec, caller: &Caller) -> Result<Checked, Fail> {
    check_alone(&spec)?;
    let low = spec.ports.iter().find(|port| port.host < FIRST_FREE_PORT);
    if let Some(port) = low.filter(|_| !caller.is_root()) {
        return Err(fail(format!(
            "port {} on the machine is below {FIRST_FREE_PORT}, which only the administrator may publish (CTR-107)",
            port.host
        )));
    }
    let allowed = |folder| match given(folder)? {
        Given::Source(source) => rules::allowed_source(caller, &source).map(Given::Source),
        volume @ Given::Volume(_) => Ok(volume),
    };
    let given = spec.folders.iter().map(allowed).collect::<Result<_, Fail>>()?;
    let network = network(&spec)?;
    Ok(Checked { spec, network, given })
}

/// Checks what `spec` says by itself, whoever gives it and on whatever
/// machine: a full image reference or ID, names, at most [`PORTS_MAX`]
/// ports (1 to 65535; no host port twice for one protocol), at most
/// [`FOLDERS_MAX`] folders, each a full path or a volume's name at a full
/// path, at most [`ENVIRONMENT_MAX`] environment names with secrets, each
/// once, and limits in range.
///
/// # Errors
///
/// A usage failure, CTR-104 for the image, or CTR-110 for a folder that is
/// no full path.
pub fn check_alone(spec: &Spec) -> Result<(), Fail> {
    rules::check_image(&spec.image, true)?;
    if let Some(name) = &spec.name {
        rules::check_name("container", name)?;
    }
    check_words("command", &spec.command, true)?;
    if spec.ports.len() > PORTS_MAX {
        return Err(wrong("ports", &format!("has more than {PORTS_MAX} rows")));
    }
    for (n, port) in spec.ports.iter().enumerate() {
        if port.host == 0 || port.container == 0 {
            return Err(wrong("ports", "has a port 0: give 1 to 65535"));
        }
        let twice = spec.ports[..n]
            .iter()
            .any(|earlier| earlier.host == port.host && earlier.protocol == port.protocol);
        if twice {
            return Err(wrong(
                "ports",
                &format!("publish {}/{} twice", port.host, port.protocol.word()),
            ));
        }
    }
    if spec.folders.len() > FOLDERS_MAX {
        return Err(wrong("folders", &format!("has more than {FOLDERS_MAX} rows")));
    }
    for folder in &spec.folders {
        given(folder)?;
    }
    let names = spec.environment.iter().map(|variable| &variable.name).chain(&spec.secret_names);
    let names: Vec<&String> = names.collect();
    if names.len() > ENVIRONMENT_MAX {
        return Err(wrong("environment", &format!("has more than {ENVIRONMENT_MAX} names")));
    }
    for (n, name) in names.iter().enumerate() {
        if !variable_ok(name) {
            return Err(wrong(
                "environment",
                &format!("has the name {name:?}: use letters, digits and _"),
            ));
        }
        if names[..n].contains(name) {
            return Err(wrong("environment", &format!("names {name} twice")));
        }
    }
    for variable in &spec.environment {
        if variable.value.len() > WORD_MAX || variable.value.contains('\0') {
            return Err(wrong(
                "environment",
                &format!("value of {} is too long or has a NUL", variable.name),
            ));
        }
    }
    network(spec)?;
    if let Some(cpus) = spec.cpus
        && !(cpus > 0.0 && cpus <= CPUS_MAX)
    {
        return Err(wrong("cpus", &format!("is not above 0 and at most {CPUS_MAX}")));
    }
    if spec.memory.is_some_and(|memory| memory < MEMORY_MIN) {
        return Err(wrong("memory", &format!("is below {MEMORY_MIN} bytes")));
    }
    if spec.processes == Some(0) {
        return Err(wrong("processes", "is 0"));
    }
    if let Some(health) = &spec.health {
        check_words("health command", &health.command, false)?;
        if !(1..=HEALTH_EVERY_MAX).contains(&health.every) {
            return Err(wrong("health every", &format!("is not 1 to {HEALTH_EVERY_MAX} seconds")));
        }
    }
    Ok(())
}

impl Checked {
    /// The words of Podman's `create` for this spec, after the store's
    /// options, with `--secret` for each of `secrets` (from
    /// [`super::secrets::Made::arguments`]). Root's container names who
    /// asked and the folders they gave in annotations, which Hull checks
    /// at each start ([`layout::ASKER`], [`layout::BINDS`]).
    pub fn create_words(&self, caller: &Caller, secrets: &[String]) -> Vec<String> {
        let spec = &self.spec;
        let mut words: Vec<String> = vec!["container".into(), "create".into()];
        let mut option = |name: &str, value: String| {
            words.push(format!("--{name}={value}"));
        };
        if let Some(name) = &spec.name {
            option("name", name.clone());
        }
        for port in &spec.ports {
            option("publish", format!("{}:{}/{}", port.host, port.container, port.protocol.word()));
        }
        for (folder, given) in spec.folders.iter().zip(&self.given) {
            let source = match given {
                Given::Source(path) | Given::Volume(path) => path,
            };
            let ro = if folder.read_only { ":ro" } else { "" };
            option("volume", format!("{source}:{}{ro}", folder.target));
        }
        for variable in &spec.environment {
            option("env", format!("{}={}", variable.name, variable.value));
        }
        match &self.network {
            Network::Default => {}
            Network::None => option("network", "none".into()),
            Network::Host => option("network", "host".into()),
            Network::Named(name) => option("network", name.clone()),
        }
        if let Some(restart) = spec.restart {
            option("restart", restart.word().into());
        }
        if let Some(cpus) = spec.cpus {
            option("cpus", cpus.to_string());
        }
        if let Some(memory) = spec.memory {
            option("memory", format!("{memory}b"));
        }
        if let Some(processes) = spec.processes {
            option("pids-limit", processes.to_string());
        }
        if let Some(health) = &spec.health {
            let test: Vec<&str> =
                std::iter::once("CMD").chain(health.command.iter().map(String::as_str)).collect();
            option("health-cmd", serde_json::to_string(&test).unwrap_or_default());
            option("health-interval", format!("{}s", health.every));
        }
        if let Some(asker) = caller.asker_name() {
            option("annotation", format!("{}={asker}", layout::ASKER));
            let sources: Vec<&str> = self
                .given
                .iter()
                .filter_map(|given| match given {
                    Given::Source(path) => Some(path.as_str()),
                    Given::Volume(_) => None,
                })
                .collect();
            option("annotation", format!("{}={}", layout::BINDS, sources.join("\n")));
        }
        for secret in secrets {
            words.push(secret.clone());
        }
        words.push("--".into());
        words.push(spec.image.clone());
        words.extend(spec.command.iter().cloned());
        words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person() -> Caller {
        Caller { uid: 1000, asker: 1000, home: Some(std::env::temp_dir().to_str().unwrap().into()) }
    }

    const ALPINE: &str = "docker.io/library/alpine:3.22";

    #[test]
    fn a_spec_knows_its_fields_and_its_size() {
        let spec = parse(&format!(r#"{{"image": "{ALPINE}", "name": "web"}}"#)).unwrap();
        assert_eq!((spec.image.as_str(), spec.name.as_deref()), (ALPINE, Some("web")));
        let unknown =
            parse(&format!(r#"{{"image": "{ALPINE}", "privileged": true}}"#)).unwrap_err();
        assert!(unknown.message.contains("unknown field") && unknown.usage, "{}", unknown.message);
        let big = format!(r#"{{"image": "{ALPINE}", "command": ["{}"]}}"#, "x".repeat(SPEC_MAX));
        assert!(parse(&big).unwrap_err().message.contains("more than"));
        let row = parse(&format!(
            r#"{{"image": "{ALPINE}", "ports": [{{"host": 8080, "container": 80, "x": 1}}]}}"#
        ));
        assert!(row.is_err(), "rows know their fields too");
    }

    fn checked(json: &str, caller: &Caller) -> Result<Checked, Fail> {
        check(parse(json).unwrap(), caller)
    }

    #[test]
    fn rows_and_values_are_checked() {
        let caller = person();
        for (json, why) in [
            (r#""image": "alpine""#, "short name"),
            (r#""image": "IMG", "name": "-x""#, "container"),
            (r#""image": "IMG", "ports": [{"host": 80, "container": 80}]"#, "CTR-107"),
            (r#""image": "IMG", "ports": [{"host": 0, "container": 80}]"#, "port 0"),
            (
                r#""image": "IMG", "ports": [{"host": 8080, "container": 80}, {"host": 8080, "container": 81}]"#,
                "twice",
            ),
            (
                r#""image": "IMG", "folders": [{"source": "/system/settings", "target": "/s"}]"#,
                "CTR-110",
            ),
            (r#""image": "IMG", "folders": [{"source": "data", "target": "/s"}]"#, "full path"),
            (r#""image": "IMG", "folders": [{"source": "/a:b", "target": "/s"}]"#, "has a :"),
            (r#""image": "IMG", "folders": [{"volume": "v", "target": "s"}]"#, "clean full path"),
            (r#""image": "IMG", "folders": [{"volume": "v", "target": "/"}]"#, "clean full path"),
            (r#""image": "IMG", "folders": [{"volume": "v", "target": "/a:b"}]"#, "has a :"),
            (r#""image": "IMG", "folders": [{"target": "/a"}]"#, "source or a volume"),
            (
                r#""image": "IMG", "folders": [{"source": "/tmp", "volume": "v", "target": "/a"}]"#,
                "source or a volume",
            ),
            (r#""image": "IMG", "environment": [{"name": "A B", "value": ""}]"#, "letters, digits"),
            (
                r#""image": "IMG", "environment": [{"name": "A", "value": ""}], "secret_names": ["A"]"#,
                "twice",
            ),
            (r#""image": "IMG", "network": "bad name""#, "network"),
            (r#""image": "IMG", "cpus": 0"#, "cpus"),
            (r#""image": "IMG", "memory": 1024"#, "memory"),
            (r#""image": "IMG", "processes": 0"#, "processes"),
            (r#""image": "IMG", "health": {"command": [], "every": 5}"#, "at least one word"),
            (r#""image": "IMG", "health": {"command": ["true"], "every": 0}"#, "health every"),
        ] {
            let json = format!("{{{}}}", json.replace("IMG", ALPINE));
            let refused = checked(&json, &caller).unwrap_err().message;
            assert!(refused.contains(why), "{json}: {refused}");
            // What needs no caller is refused in the same words before one
            // is known, and what needs one is not.
            let alone = check_alone(&parse(&json).unwrap()).err().map(|failure| failure.message);
            let needs_caller = json.contains("/system/settings") || why == "CTR-107";
            assert_eq!(alone, (!needs_caller).then_some(refused), "{json}");
        }
        let root = Caller { uid: 0, asker: 0, home: None };
        assert!(
            checked(
                &format!(r#"{{"image": "{ALPINE}", "ports": [{{"host": 80, "container": 80}}]}}"#),
                &root
            )
            .is_ok()
        );
    }

    #[test]
    fn a_spec_becomes_podmans_words() {
        let caller = person();
        let home = caller.home.clone().unwrap();
        let json = format!(
            r#"{{"image": "{ALPINE}", "name": "web", "command": ["sh", "-c", "--x"],
                "ports": [{{"host": 8080, "container": 80}}, {{"host": 8080, "container": 53, "protocol": "udp"}}],
                "folders": [{{"source": "{home}", "target": "/data", "read_only": true}}, {{"volume": "v", "target": "/v"}}],
                "environment": [{{"name": "MODE", "value": "--privileged"}}],
                "network": "none", "restart": "on-failure", "cpus": 1.5, "memory": 67108864, "processes": 64,
                "health": {{"command": ["curl", "-f", "http://localhost"], "every": 30}}}}"#
        );
        let words = checked(&json, &caller)
            .unwrap()
            .create_words(&caller, &["--secret=web-K,type=env,target=K".into()]);
        let clean = rules::clean_path(&home).unwrap();
        assert_eq!(
            words,
            [
                "container",
                "create",
                "--name=web",
                "--publish=8080:80/tcp",
                "--publish=8080:53/udp",
                &format!("--volume={clean}:/data:ro"),
                "--volume=v:/v",
                "--env=MODE=--privileged",
                "--network=none",
                "--restart=on-failure",
                "--cpus=1.5",
                "--memory=67108864b",
                "--pids-limit=64",
                r#"--health-cmd=["CMD","curl","-f","http://localhost"]"#,
                "--health-interval=30s",
                "--secret=web-K,type=env,target=K",
                "--",
                ALPINE,
                "sh",
                "-c",
                "--x",
            ]
        );
    }

    #[test]
    fn roots_containers_name_who_asked_and_what_they_gave() {
        let home = std::env::temp_dir().to_str().unwrap().to_string();
        let clean = rules::clean_path(&home).unwrap();
        let spec = Checked {
            spec: Spec {
                image: ALPINE.into(),
                folders: vec![
                    Folder {
                        source: Some(clean.clone()),
                        volume: None,
                        target: "/a".into(),
                        read_only: false,
                    },
                    Folder {
                        source: None,
                        volume: Some("v".into()),
                        target: "/v".into(),
                        read_only: false,
                    },
                ],
                ..Spec::default()
            },
            network: Network::Default,
            given: vec![Given::Source(clean.clone()), Given::Volume("v".into())],
        };
        let root = Caller { uid: 0, asker: sysapi::process::euid().max(1), home: Some(home) };
        let words = spec.create_words(&root, &[]);
        let asker =
            format!("--annotation={}={}", layout::ASKER, crate::util::user_name(root.asker));
        assert!(words.contains(&asker), "{words:?}");
        assert!(words.contains(&format!("--annotation={}={clean}", layout::BINDS)), "{words:?}");
        let nobody = Caller { uid: 0, asker: 0, home: None };
        assert!(
            !spec.create_words(&nobody, &[]).iter().any(|word| word.starts_with("--annotation"))
        );
    }
}
