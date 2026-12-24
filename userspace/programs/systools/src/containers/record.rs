// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container as containers(1) reports it (ADR 1156): the fields of
//! Podman's `container inspect` that are read
//! (`libpod/define/container_inspect.go`), and the objects of `list` and
//! `inspect` made from them. Environment values never appear in either:
//! only `env` prints them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::output::nullable;
use super::secrets::podman_name;

/// The annotation devbox(1) puts on the containers it makes. Annotations,
/// unlike labels, come from no image.
const DEVBOX: &str = "io.dukovo.devbox";

/// Podman's label for the Compose project of a container.
pub const PROJECT_LABEL: &str = "com.docker.compose.project";

/// What Podman writes for a secret's value in the environment.
const HIDDEN: &str = "*******";

/// Podman's `container inspect` of one container.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Inspected {
    pub id: String,
    pub name: String,
    /// The image's ID.
    pub image: String,
    pub image_name: String,
    pub created: String,
    pub pod: String,
    pub state: State,
    pub config: Config,
    pub host_config: HostConfig,
    #[serde(deserialize_with = "nullable")]
    pub mounts: Vec<Mount>,
    pub network_settings: NetworkSettings,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct State {
    pub status: String,
    pub exit_code: i64,
    pub started_at: String,
    pub finished_at: String,
    pub stopped_by_user: bool,
    pub checkpointed: bool,
    pub health: Option<Health>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Health {
    pub status: String,
    #[serde(deserialize_with = "nullable")]
    pub log: Vec<HealthRun>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HealthRun {
    pub start: String,
    pub end: String,
    pub exit_code: i64,
    pub output: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Config {
    pub user: String,
    pub working_dir: String,
    #[serde(deserialize_with = "nullable")]
    pub env: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub cmd: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub entrypoint: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub labels: BTreeMap<String, String>,
    #[serde(deserialize_with = "nullable")]
    pub annotations: BTreeMap<String, String>,
    #[serde(deserialize_with = "nullable")]
    pub create_command: Vec<String>,
    pub healthcheck: Option<Healthcheck>,
}

/// How its health is checked.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Healthcheck {
    /// `CMD` and the words, `CMD-SHELL` and a shell's line, or `NONE`.
    #[serde(deserialize_with = "nullable")]
    pub test: Vec<String>,
    /// In nanoseconds.
    pub interval: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HostConfig {
    pub network_mode: String,
    pub ipc_mode: String,
    pub pid_mode: String,
    #[serde(deserialize_with = "nullable")]
    pub port_bindings: BTreeMap<String, Option<Vec<Binding>>>,
    pub restart_policy: Option<RestartPolicy>,
    pub memory: u64,
    pub nano_cpus: u64,
    pub pids_limit: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Binding {
    #[serde(rename = "HostIp")]
    pub host_ip: String,
    #[serde(rename = "HostPort")]
    pub host_port: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct RestartPolicy {
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Mount {
    #[serde(rename = "Type")]
    pub kind: String,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Source")]
    pub source: String,
    #[serde(rename = "Destination")]
    pub destination: String,
    #[serde(rename = "RW")]
    pub writable: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct NetworkSettings {
    #[serde(deserialize_with = "nullable")]
    pub networks: BTreeMap<String, Option<Joined>>,
}

/// What a container has on a network it is on. The addresses are empty while
/// it does not run.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Joined {
    #[serde(rename = "IPAddress")]
    pub ipv4: String,
    #[serde(rename = "GlobalIPv6Address")]
    pub ipv6: String,
    #[serde(rename = "Aliases", deserialize_with = "nullable")]
    pub aliases: Vec<String>,
}

/// A published port.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Port {
    pub host_ip: String,
    pub host: u16,
    pub container: u16,
    pub protocol: String,
}

/// A container as `list` shows it, and `inspect` with more fields.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub image: String,
    pub image_id: String,
    pub state: String,
    pub exit_code: i64,
    pub stopped_by_person: bool,
    pub health: Option<String>,
    pub started: Option<String>,
    pub finished: Option<String>,
    pub created: Option<String>,
    pub ports: Vec<Port>,
    pub networks: Vec<String>,
    pub network_mode: String,
    pub project: Option<String>,
    pub pod: Option<String>,
    pub devbox: bool,
    pub started_by: Option<String>,
    pub labels: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Detail {
    #[serde(flatten)]
    pub listed: Listed,
    pub command: Vec<String>,
    pub entrypoint: Vec<String>,
    pub working_dir: String,
    pub user: String,
    pub restart: String,
    pub limits: Limits,
    pub mounts: Vec<MountShown>,
    pub environment: Vec<Variable>,
    pub network_details: Vec<NetworkShown>,
    pub health_check: Option<HealthCheck>,
    pub health_log: Vec<HealthEntry>,
    pub checkpointed: bool,
    pub can_checkpoint: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// The limits a container has; `null` where it has none.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Limits {
    pub cpus: Option<f64>,
    pub memory: Option<u64>,
    pub processes: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MountShown {
    #[serde(rename = "type")]
    pub kind: String,
    /// A volume's name, or the folder.
    pub source: String,
    pub destination: String,
    pub read_only: bool,
}

/// A network it is on: the addresses it has there, none while it does not
/// run, and the names the others on the network find it by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NetworkShown {
    pub name: String,
    pub addresses: Vec<String>,
    pub names: Vec<String>,
}

/// The check of its health.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HealthCheck {
    /// The words it runs; a shell's line is one word.
    pub command: Vec<String>,
    /// The seconds between two checks; `None` when only a person asks for one.
    pub every: Option<u64>,
}

/// An environment variable; `value` is `None` in `inspect`, and in `env`
/// for a secret, whose value Podman does not give back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Variable {
    pub name: String,
    pub value: Option<String>,
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HealthEntry {
    pub start: String,
    pub end: String,
    pub exit_code: i64,
    pub output: String,
}

/// `text` unless it is empty.
fn filled(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

/// A time of Podman's, unless it is Go's zero time, for what never
/// happened.
fn time(text: &str) -> Option<String> {
    filled(text).filter(|text| !text.starts_with("0001-01-01T"))
}

impl Inspected {
    /// The health check's status, if the container has one.
    pub fn health(&self) -> Option<String> {
        self.state.health.as_ref().and_then(|health| filled(&health.status))
    }

    /// The networks it is on.
    pub fn networks(&self) -> Vec<String> {
        self.network_settings.networks.keys().cloned().collect()
    }

    /// The networks it is on, with its addresses and names there. Podman
    /// gives it its own ID as a name on each, which nobody looks for.
    fn network_details(&self) -> Vec<NetworkShown> {
        let shown = |(name, joined): (&String, &Option<Joined>)| {
            let joined = joined.clone().unwrap_or_default();
            NetworkShown {
                name: name.clone(),
                addresses: [joined.ipv4, joined.ipv6]
                    .iter()
                    .filter_map(|one| filled(one))
                    .collect(),
                names: joined
                    .aliases
                    .into_iter()
                    .filter(|name| !self.id.starts_with(name))
                    .collect(),
            }
        };
        self.network_settings.networks.iter().map(shown).collect()
    }

    /// What checks its health, if anything does.
    fn health_check(&self) -> Option<HealthCheck> {
        let check = self.config.healthcheck.as_ref()?;
        let (kind, words) = check.test.split_first()?;
        let command = match kind.as_str() {
            "NONE" => return None,
            "CMD" | "CMD-SHELL" => words,
            // Podman takes words that name no kind for a command.
            _ => &check.test,
        };
        Some(HealthCheck {
            command: command.to_vec(),
            every: Some(check.interval / 1_000_000_000).filter(|seconds| *seconds > 0),
        })
    }

    /// Why it cannot be checkpointed, as words that follow "it cannot be
    /// checkpointed:": it shares a part of the machine that no checkpoint
    /// carries.
    pub fn no_checkpoint(&self) -> Option<&'static str> {
        let host = &self.host_config;
        if host.network_mode == "host" {
            Some("it is on the machine's network")
        } else if host.ipc_mode == "host" {
            Some("it shares the machine's IPC namespace")
        } else if host.pid_mode == "host" {
            Some("it shares the machine's process namespace")
        } else {
            None
        }
    }

    /// The published ports, in the order of the container's ports.
    fn ports(&self) -> Vec<Port> {
        let mut ports = Vec::new();
        for (key, bindings) in &self.host_config.port_bindings {
            let (container, protocol) = key.split_once('/').unwrap_or((key, "tcp"));
            let Ok(container) = container.parse() else { continue };
            for binding in bindings.iter().flatten() {
                let Ok(host) = binding.host_port.parse() else { continue };
                ports.push(Port {
                    host_ip: binding.host_ip.clone(),
                    host,
                    container,
                    protocol: protocol.to_string(),
                });
            }
        }
        ports.sort_by_key(|port| (port.container, port.host));
        ports
    }

    /// The container as `list` shows it. `pods` names the pods by ID.
    /// `machine` is whether the store is the machine's, whose containers
    /// name the administrator who asked for them.
    pub fn listed(&self, pods: &BTreeMap<String, String>, machine: bool) -> Listed {
        let annotations = &self.config.annotations;
        let started_by =
            annotations.get(crate::hull::assemble::layout::ASKER).filter(|_| machine).cloned();
        Listed {
            id: self.id.clone(),
            name: self.name.trim_start_matches('/').to_string(),
            image: self.image_name.clone(),
            image_id: self.image.clone(),
            state: self.state.status.clone(),
            exit_code: self.state.exit_code,
            stopped_by_person: self.state.stopped_by_user,
            health: self.health(),
            started: time(&self.state.started_at),
            finished: time(&self.state.finished_at),
            created: time(&self.created),
            ports: self.ports(),
            networks: self.networks(),
            network_mode: self.host_config.network_mode.clone(),
            project: self.config.labels.get(PROJECT_LABEL).cloned(),
            pod: filled(&self.pod).map(|id| pods.get(&id).cloned().unwrap_or(id)),
            devbox: annotations.get(DEVBOX).is_some_and(|value| value == "1"),
            started_by,
            labels: self.config.labels.clone(),
        }
    }

    /// The values that the command that made the container gave its
    /// `option`, as `--option VALUE` or `--option=VALUE`.
    fn given(&self, option: &str) -> Vec<&str> {
        let words = &self.config.create_command;
        let mut values = Vec::new();
        for (at, word) in words.iter().enumerate() {
            match word.strip_prefix(option) {
                Some("") => values.extend(words.get(at + 1).map(String::as_str)),
                Some(rest) => values.extend(rest.strip_prefix('=')),
                None => {}
            }
        }
        values
    }

    /// The secrets given to its environment, each with its variable's
    /// name, from the command that made it, as inspect lists none of them.
    fn environment_secrets(&self) -> Vec<(&str, &str)> {
        let env = |value| {
            let (secret, settings) = str::split_once(value, ',')?;
            let settings: BTreeMap<&str, &str> =
                settings.split(',').filter_map(|setting| setting.split_once('=')).collect();
            let target = settings.get("target").copied().unwrap_or(secret);
            (settings.get("type") == Some(&"env")).then_some((secret, target))
        };
        self.given("--secret").into_iter().filter_map(env).collect()
    }

    /// The secrets that may have been made for it alone: those named by
    /// the name it was made with, which a rename leaves as they are.
    pub fn own_secrets(&self) -> Vec<String> {
        let made_as = self.given("--name");
        self.environment_secrets()
            .into_iter()
            .filter(|(secret, variable)| {
                made_as.iter().any(|name| *secret == podman_name(name, variable))
            })
            .map(|(secret, _)| secret.to_string())
            .collect()
    }

    /// Those of [`Inspected::own_secrets`] that no other container of
    /// `every`, the store's, is given: a copy restored from its checkpoint
    /// shares them.
    pub fn unshared_secrets(&self, every: &[Inspected]) -> Vec<String> {
        let mut own = self.own_secrets();
        own.retain(|own| {
            let given = |other: &Inspected| {
                other.environment_secrets().iter().any(|(secret, _)| secret == own)
            };
            !every.iter().any(|other| other.id != self.id && given(other))
        });
        own
    }

    /// The environment, each variable with its value, `None` for a secret.
    pub fn environment(&self) -> Vec<Variable> {
        let secrets: Vec<&str> =
            self.environment_secrets().into_iter().map(|(_, variable)| variable).collect();
        let mut variables: Vec<Variable> = self
            .config
            .env
            .iter()
            .map(|entry| {
                let (name, value) = entry.split_once('=').unwrap_or((entry, ""));
                let secret = value == HIDDEN || secrets.contains(&name);
                Variable {
                    name: name.to_string(),
                    value: (!secret).then(|| value.to_string()),
                    secret,
                }
            })
            .collect();
        for name in secrets {
            if !variables.iter().any(|variable| variable.name == name) {
                variables.push(Variable { name: name.to_string(), value: None, secret: true });
            }
        }
        variables
    }

    /// The container as `inspect` shows it, its environment's values left
    /// out.
    pub fn detail(&self, pods: &BTreeMap<String, String>, machine: bool) -> Detail {
        let host = &self.host_config;
        let why = self.no_checkpoint();
        let restart = host.restart_policy.as_ref().map(|policy| policy.name.as_str());
        let mounts = self.mounts.iter().map(|mount| MountShown {
            kind: mount.kind.clone(),
            source: filled(&mount.name).unwrap_or_else(|| mount.source.clone()),
            destination: mount.destination.clone(),
            read_only: !mount.writable,
        });
        let environment =
            self.environment().into_iter().map(|variable| Variable { value: None, ..variable });
        let health_log = self.state.health.iter().flat_map(|health| &health.log);
        Detail {
            listed: self.listed(pods, machine),
            command: self.config.cmd.clone(),
            entrypoint: self.config.entrypoint.clone(),
            working_dir: self.config.working_dir.clone(),
            user: self.config.user.clone(),
            restart: restart.and_then(filled).unwrap_or_else(|| "no".into()),
            limits: Limits {
                // A billionth of a processor at a time, which f64 holds
                // exactly enough for any machine's count.
                #[allow(clippy::cast_precision_loss)]
                cpus: (host.nano_cpus > 0).then(|| host.nano_cpus as f64 / 1e9),
                memory: (host.memory > 0).then_some(host.memory),
                processes: (host.pids_limit > 0).then_some(host.pids_limit),
            },
            mounts: mounts.collect(),
            environment: environment.collect(),
            network_details: self.network_details(),
            health_check: self.health_check(),
            health_log: health_log
                .map(|run| HealthEntry {
                    start: run.start.clone(),
                    end: run.end.clone(),
                    exit_code: run.exit_code,
                    output: run.output.clone(),
                })
                .collect(),
            checkpointed: self.state.checkpointed,
            can_checkpoint: why.is_none(),
            why: why.map(str::to_string),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// `container inspect` of a stopped web server, with the fields of
    /// Podman's types that are read.
    pub const INSPECT: &str = r#"[{
        "Id": "0123456789abcdef", "Created": "2026-12-21T10:00:00.5Z", "Name": "web",
        "Image": "abcdef012345", "ImageName": "docker.io/library/nginx:1.29.3", "Pod": "",
        "State": {"Status": "exited", "ExitCode": 137, "StartedAt": "2026-12-21T10:00:01Z",
            "FinishedAt": "2026-12-21T10:05:00Z", "StoppedByUser": true,
            "Health": {"Status": "unhealthy", "FailingStreak": 1,
                "Log": [{"Start": "s", "End": "e", "ExitCode": 1, "Output": "no"}]}},
        "Config": {"User": "", "WorkingDir": "/srv", "Entrypoint": null,
            "Env": ["PATH=/bin", "GREETING=hi-there", "TOKEN=*******"],
            "Cmd": ["nginx", "-g", "daemon off;"],
            "Labels": {"com.docker.compose.project": "shop"},
            "Annotations": {"io.dukovo.asker": "alice"},
            "CreateCommand": ["podman", "run", "--name=shop", "--secret", "shop-KEY,type=env,target=API_KEY",
                "--secret=shop-TOKEN,type=env,target=TOKEN", "--secret", "file-one", "nginx"],
            "Healthcheck": {"Test": ["CMD-SHELL", "curl -fs http://localhost/"], "Interval": 60000000000}},
        "HostConfig": {"NetworkMode": "bridge", "IpcMode": "shareable", "PidMode": "private",
            "PortBindings": {"80/tcp": [{"HostIp": "", "HostPort": "8083"}], "53/udp": null},
            "RestartPolicy": {"Name": "", "MaximumRetryCount": 0},
            "Memory": 67108864, "NanoCpus": 1500000000, "PidsLimit": 0},
        "Mounts": [{"Type": "volume", "Name": "data", "Source": "/x/_data", "Destination": "/data", "RW": false}],
        "NetworkSettings": {"Networks": {"podman": {"IPAddress": "10.88.0.4", "GlobalIPv6Address": "",
            "Aliases": ["shop", "0123456789ab"]}}}
    }]"#;

    pub fn web() -> Inspected {
        serde_json::from_str::<Vec<Inspected>>(INSPECT).unwrap().remove(0)
    }

    #[test]
    fn list_carries_podmans_state_and_ports() {
        let listed = web().listed(&BTreeMap::new(), true);
        assert_eq!((listed.name.as_str(), listed.state.as_str()), ("web", "exited"));
        assert!(listed.stopped_by_person && listed.exit_code == 137);
        assert_eq!(listed.health.as_deref(), Some("unhealthy"));
        assert_eq!(listed.project.as_deref(), Some("shop"));
        assert_eq!(listed.pod, None);
        assert_eq!(listed.networks, ["podman"]);
        assert_eq!(listed.started_by.as_deref(), Some("alice"));
        assert!(!listed.devbox);
        assert_eq!(
            listed.ports,
            [Port { host_ip: String::new(), host: 8083, container: 80, protocol: "tcp".into() }]
        );
        assert_eq!(web().listed(&BTreeMap::new(), false).started_by, None);
    }

    #[test]
    fn only_podmans_annotation_makes_a_devbox_and_zero_times_are_none() {
        let mut inspected = web();
        inspected.config.labels.insert(DEVBOX.into(), "1".into());
        assert!(!inspected.listed(&BTreeMap::new(), false).devbox);
        inspected.config.annotations.insert(DEVBOX.into(), "1".into());
        inspected.state.finished_at = "0001-01-01T00:00:00Z".into();
        inspected.pod = "p1".into();
        let pods = BTreeMap::from([("p1".to_string(), "shop".to_string())]);
        let listed = inspected.listed(&pods, false);
        assert!(listed.devbox && listed.finished.is_none());
        assert_eq!(listed.pod.as_deref(), Some("shop"));
    }

    #[test]
    fn inspect_leaves_every_environment_value_out() {
        let detail = web().detail(&BTreeMap::new(), false);
        let json = serde_json::to_string(&detail).unwrap();
        assert!(!json.contains("hi-there") && !json.contains("/bin\""), "{json}");
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["name"], "web");
        assert_eq!(value["environment"][1]["name"], "GREETING");
        assert_eq!(value["environment"][1]["value"], serde_json::Value::Null);
        assert_eq!(value["restart"], "no");
        assert_eq!(value["limits"]["cpus"], 1.5);
        assert_eq!(value["limits"]["processes"], serde_json::Value::Null);
        assert_eq!(value["mounts"][0]["source"], "data");
        assert_eq!(value["mounts"][0]["read_only"], true);
        assert_eq!(value["health_log"][0]["output"], "no");
        assert_eq!(value["can_checkpoint"], true);
        assert!(value.get("why").is_none());
    }

    #[test]
    fn inspect_says_where_it_is_on_each_network() {
        let on = |inspected: &Inspected| inspected.detail(&BTreeMap::new(), false).network_details;
        let shown = |addresses: &[&str], names: &[&str]| {
            let owned = |words: &[&str]| words.iter().map(|word| word.to_string()).collect();
            [NetworkShown {
                name: "podman".into(),
                addresses: owned(addresses),
                names: owned(names),
            }]
        };
        let mut inspected = web();
        assert_eq!(on(&inspected), shown(&["10.88.0.4"], &["shop"]));
        // Podman's answer for a container that never ran.
        inspected.network_settings =
            serde_json::from_str(r#"{"Networks": {"podman": {"Aliases": null}}}"#).unwrap();
        assert_eq!(on(&inspected), shown(&[], &[]));
        inspected.network_settings =
            serde_json::from_str(r#"{"Networks": {"podman": null}}"#).unwrap();
        assert_eq!(on(&inspected), shown(&[], &[]));
    }

    #[test]
    fn inspect_says_how_the_health_is_checked() {
        let checked = |test: &[&str], interval: u64| {
            let mut inspected = web();
            inspected.config.healthcheck = Some(Healthcheck {
                test: test.iter().map(|word| word.to_string()).collect(),
                interval,
            });
            let check = inspected.detail(&BTreeMap::new(), false).health_check;
            check.map(|check| (check.command.join(" "), check.every))
        };
        let shell = web().detail(&BTreeMap::new(), false).health_check.unwrap();
        assert_eq!(shell.command, ["curl -fs http://localhost/"]);
        assert_eq!(shell.every, Some(60));
        assert_eq!(checked(&["CMD", "true", "-x"], 0), Some(("true -x".into(), None)));
        assert_eq!(
            checked(&["/check", "now"], 1_500_000_000),
            Some(("/check now".into(), Some(1)))
        );
        assert_eq!(checked(&["NONE"], 1), None);
        assert_eq!(checked(&[], 1), None);
    }

    #[test]
    fn secrets_are_named_and_never_valued() {
        let variables = web().environment();
        let shown: Vec<(&str, Option<&str>, bool)> =
            variables.iter().map(|v| (v.name.as_str(), v.value.as_deref(), v.secret)).collect();
        assert_eq!(
            shown,
            [
                ("PATH", Some("/bin"), false),
                ("GREETING", Some("hi-there"), false),
                ("TOKEN", None, true),
                ("API_KEY", None, true),
            ]
        );
    }

    #[test]
    fn a_renamed_container_keeps_the_secrets_made_for_it() {
        let mut inspected = web();
        // `shop-KEY` is another's: this container has it as API_KEY.
        assert_eq!(inspected.own_secrets(), ["shop-TOKEN"]);
        inspected.config.create_command[2] = "--name=other".into();
        assert!(inspected.own_secrets().is_empty());
    }

    #[test]
    fn a_secret_that_a_restored_copy_has_too_is_not_unshared() {
        let (removed, mut copy, mut other) = (web(), web(), web());
        assert_eq!(removed.unshared_secrets(&[web()]), ["shop-TOKEN"]);
        copy.id = "copy".into();
        assert!(removed.unshared_secrets(&[web(), copy]).is_empty());
        other.id = "other".into();
        other.config.create_command = vec!["podman".into(), "run".into(), "nginx".into()];
        assert_eq!(removed.unshared_secrets(&[other]), ["shop-TOKEN"]);
    }

    #[test]
    fn the_machines_network_cannot_be_checkpointed() {
        let mut inspected = web();
        inspected.host_config.network_mode = "host".into();
        let detail = inspected.detail(&BTreeMap::new(), false);
        assert!(!detail.can_checkpoint);
        assert_eq!(detail.why.as_deref(), Some("it is on the machine's network"));
    }
}
