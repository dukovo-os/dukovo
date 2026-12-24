// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! containers(1)'s networks, volumes and secrets (ADR 1156), from
//! Podman's `network`, `volume` and `secret` commands. A secret's value
//! is never read.

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::output::{self, Change, nullable, podman_rows};
use super::podman::Podman;
use super::rules::{self, Caller};
use super::secrets::LABEL;
use super::spec::SPEC_MAX;
use crate::util::{Fail, fail, usage};

/// A subnet of a network.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Subnet {
    pub subnet: String,
    pub gateway: Option<String>,
}

/// A row of `network ls --format json`, which is also what `networks`
/// prints but for the names of two fields.
#[derive(Default, Deserialize)]
#[serde(default)]
struct NetworkRow {
    name: String,
    id: String,
    driver: String,
    network_interface: String,
    created: String,
    #[serde(deserialize_with = "nullable")]
    subnets: Vec<Subnet>,
    ipv6_enabled: bool,
    internal: bool,
    dns_enabled: bool,
    #[serde(deserialize_with = "nullable")]
    labels: BTreeMap<String, String>,
}

/// The network that Podman has with no file of it. Podman makes it up at
/// each call, and gives the time of the call as the one it was created at.
const MADE_UP: &str = "podman";

/// A network.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Network {
    pub name: String,
    pub id: String,
    pub driver: String,
    pub interface: String,
    /// When it was created; none for [`MADE_UP`], which never was.
    pub created: Option<String>,
    pub subnets: Vec<Subnet>,
    pub ipv6: bool,
    pub internal: bool,
    pub dns: bool,
    pub labels: BTreeMap<String, String>,
}

fn network(row: NetworkRow) -> Network {
    Network {
        created: (row.name != MADE_UP).then_some(row.created),
        name: row.name,
        id: row.id,
        driver: row.driver,
        interface: row.network_interface,
        subnets: row.subnets,
        ipv6: row.ipv6_enabled,
        internal: row.internal,
        dns: row.dns_enabled,
        labels: row.labels,
    }
}

/// The store's networks.
fn every_network(podman: &Podman) -> Result<Vec<Network>, Fail> {
    let rows: Vec<NetworkRow> =
        podman_rows(podman, "network list", &["network", "ls", "--format", "json"])?;
    Ok(rows.into_iter().map(network).collect())
}

/// The one of `found` that `asked` names ([`rules::is_named`]), by its name
/// before any other by its ID; `parts` gives the two.
fn named<'a, T>(
    found: &'a [T],
    kind: &str,
    asked: &str,
    parts: impl Fn(&T) -> (&str, &str),
) -> Result<&'a T, Fail> {
    let by = |is_it: &dyn Fn(&str, &str) -> bool| {
        found.iter().find(|one| {
            let (name, id) = parts(one);
            is_it(name, id)
        })
    };
    by(&|name, _| name == asked)
        .or_else(|| by(&|name, id| rules::is_named(asked, name, id)))
        .ok_or_else(|| fail(format!("there is no {kind} called {asked} (CTR-103)")))
}

/// The name of the network that `asked`, a name or an ID, names.
///
/// # Errors
///
/// CTR-103 if there is none.
pub fn network_name(podman: &Podman, asked: &str) -> Result<String, Fail> {
    let networks = every_network(podman)?;
    let found = named(&networks, "network", asked, |one| (&one.name, &one.id))?;
    Ok(found.name.clone())
}

/// `containers networks`.
pub fn networks(podman: &Podman, json: bool) -> Result<(), Fail> {
    let networks = every_network(podman)?;
    output::answer(json, &networks, || {
        let rows: Vec<Vec<String>> = networks
            .iter()
            .map(|one| {
                let subnets: Vec<&str> = one.subnets.iter().map(|s| s.subnet.as_str()).collect();
                vec![one.name.clone(), one.driver.clone(), subnets.join(", ")]
            })
            .collect();
        output::table(&["NAME", "DRIVER", "SUBNETS"], &rows)
    })
}

/// How a network connects its containers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Driver {
    #[default]
    Bridge,
    Macvlan,
    Ipvlan,
}

impl Driver {
    fn word(self) -> &'static str {
        match self {
            Driver::Bridge => "bridge",
            Driver::Macvlan => "macvlan",
            Driver::Ipvlan => "ipvlan",
        }
    }
}

/// The request of `network create --spec`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkSpec {
    name: String,
    #[serde(default)]
    driver: Driver,
    /// An address and a prefix length, `10.89.1.0/24`.
    subnet: Option<String>,
    gateway: Option<IpAddr>,
    #[serde(default)]
    internal: bool,
    #[serde(default)]
    ipv6: bool,
    /// The machine's interface that a macvlan or ipvlan network is on.
    parent: Option<String>,
}

/// Whether `subnet` is an address and a prefix length it can have.
fn subnet_ok(subnet: &str) -> bool {
    let Some((address, length)) = subnet.split_once('/') else { return false };
    let Ok(length) = length.parse::<u8>() else { return false };
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V4(_)) => length <= 32,
        Ok(IpAddr::V6(_)) => length <= 128,
        Err(_) => false,
    }
}

/// Reads and checks a network's spec, whoever asks: a name, and a subnet
/// and gateway that read.
///
/// # Errors
///
/// A usage failure naming what is wrong.
pub fn read_network_spec(text: &str) -> Result<NetworkSpec, Fail> {
    if text.len() > SPEC_MAX {
        return Err(usage(format!("the spec has more than {SPEC_MAX} bytes")));
    }
    let spec: NetworkSpec =
        serde_json::from_str(text).map_err(|error| usage(format!("the spec is wrong: {error}")))?;
    rules::check_name("network", &spec.name)?;
    if spec.subnet.as_deref().is_some_and(|subnet| !subnet_ok(subnet)) {
        return Err(usage("the spec's subnet is not an address and a prefix length".into()));
    }
    if spec.gateway.is_some() && spec.subnet.is_none() {
        return Err(usage("the spec's gateway needs a subnet".into()));
    }
    if let Some(parent) = &spec.parent {
        if spec.driver == Driver::Bridge {
            return Err(usage("the spec's parent goes with macvlan or ipvlan".into()));
        }
        rules::check_name("interface", parent)?;
    }
    Ok(spec)
}

/// Reads and checks a network's spec ([`read_network_spec`]) that `caller`
/// gives: a macvlan, ipvlan or internal network is for root alone, as
/// Podman's rootless rules have it.
///
/// # Errors
///
/// A usage failure naming what is wrong.
pub fn network_spec(text: &str, caller: &Caller) -> Result<NetworkSpec, Fail> {
    let spec = read_network_spec(text)?;
    if !caller.is_root() && (spec.driver != Driver::Bridge || spec.internal) {
        return Err(usage(
            "macvlan, ipvlan and internal networks are for the administrator, under elevate".into(),
        ));
    }
    Ok(spec)
}

impl NetworkSpec {
    /// The words of Podman's `network create` for it.
    fn words(&self) -> Vec<String> {
        let mut words = vec!["network".to_string(), "create".to_string()];
        words.push(format!("--driver={}", self.driver.word()));
        if let Some(subnet) = &self.subnet {
            words.push(format!("--subnet={subnet}"));
        }
        if let Some(gateway) = self.gateway {
            words.push(format!("--gateway={gateway}"));
        }
        if self.internal {
            words.push("--internal".into());
        }
        if self.ipv6 {
            words.push("--ipv6".into());
        }
        if let Some(parent) = &self.parent {
            words.push(format!("--opt=parent={parent}"));
        }
        words.push(self.name.clone());
        words
    }
}

/// `containers network create`.
pub fn create_network(podman: &Podman, spec: &NetworkSpec, json: bool) -> Result<(), Fail> {
    podman.output(&spec.words())?;
    Change::new(true).print(json, &format!("created network {}", spec.name))
}

/// `containers network remove NAME`.
pub fn remove_network(podman: &Podman, name: &str, json: bool) -> Result<(), Fail> {
    podman.output(&["network", "rm", &network_name(podman, name)?])?;
    Change::new(true).print(json, &format!("removed network {name}"))
}

/// A row of `volume ls --format json`.
#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct VolumeRow {
    name: String,
    driver: String,
    mountpoint: String,
    created_at: String,
    #[serde(deserialize_with = "nullable")]
    labels: BTreeMap<String, String>,
}

/// A volume.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Volume {
    pub name: String,
    pub driver: String,
    pub mountpoint: String,
    pub created: String,
    pub labels: BTreeMap<String, String>,
}

fn volume(row: VolumeRow) -> Volume {
    Volume {
        name: row.name,
        driver: row.driver,
        mountpoint: row.mountpoint,
        created: row.created_at,
        labels: row.labels,
    }
}

/// `containers volumes`.
pub fn volumes(podman: &Podman, json: bool) -> Result<(), Fail> {
    let rows: Vec<VolumeRow> =
        podman_rows(podman, "volume list", &["volume", "ls", "--format", "json"])?;
    let volumes: Vec<Volume> = rows.into_iter().map(volume).collect();
    output::answer(json, &volumes, || {
        let rows: Vec<Vec<String>> = volumes
            .iter()
            .map(|one| vec![one.name.clone(), one.driver.clone(), one.mountpoint.clone()])
            .collect();
        output::table(&["NAME", "DRIVER", "MOUNTPOINT"], &rows)
    })
}

/// `containers volume create NAME`.
pub fn create_volume(podman: &Podman, name: &str, json: bool) -> Result<(), Fail> {
    podman.output(&["volume", "create", name])?;
    Change::new(true).print(json, &format!("created volume {name}"))
}

/// `containers volume remove NAME`, of the whole name: `volume rm` also
/// takes the start of one.
pub fn remove_volume(podman: &Podman, name: &str, json: bool) -> Result<(), Fail> {
    if !podman.has("volume", name)? {
        return Err(fail(format!("there is no volume called {name} (CTR-103)")));
    }
    podman.output(&["volume", "rm", name])?;
    Change::new(true).print(json, &format!("removed volume {name}"))
}

/// Podman's words that remove every volume that no container uses: without
/// `--all` it removes only those that have no name.
const PRUNE_VOLUMES: [&str; 4] = ["volume", "prune", "--all", "--force"];

/// `containers volume prune`.
pub fn prune_volumes(podman: &Podman, json: bool) -> Result<(), Fail> {
    let removed = podman.output(&PRUNE_VOLUMES)?;
    let changed = !removed.iter().all(u8::is_ascii_whitespace);
    let said = if changed { "removed unused volumes" } else { "no volume to remove" };
    Change::new(changed).print(json, said)
}

/// A secret of `secret inspect`.
#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct InspectedSecret {
    #[serde(rename = "ID")]
    id: String,
    created_at: String,
    spec: SecretSpec,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct SecretSpec {
    name: String,
    #[serde(deserialize_with = "nullable")]
    labels: BTreeMap<String, String>,
}

/// A secret, without its value.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Secret {
    pub name: String,
    pub id: String,
    /// The container it was made for, if containers(1) made it.
    pub container: Option<String>,
    pub created: String,
}

fn secret(mut inspected: InspectedSecret) -> Secret {
    Secret {
        container: inspected.spec.labels.remove(LABEL),
        name: inspected.spec.name,
        id: inspected.id,
        created: inspected.created_at,
    }
}

/// The secrets by their names, as Podman gives them in another order each
/// time.
fn by_name(inspected: Vec<InspectedSecret>) -> Vec<Secret> {
    let mut secrets: Vec<Secret> = inspected.into_iter().map(secret).collect();
    secrets.sort_by(|one, other| one.name.cmp(&other.name));
    secrets
}

/// The store's secrets, by name.
fn every_secret(podman: &Podman) -> Result<Vec<Secret>, Fail> {
    // `secret ls` has no JSON form, so the IDs are inspected.
    let ids = podman.output(&["secret", "ls", "--quiet"])?;
    let ids = String::from_utf8_lossy(&ids);
    let mut args = vec!["secret", "inspect"];
    args.extend(ids.split_whitespace());
    let inspected: Vec<InspectedSecret> =
        if args.len() == 2 { Vec::new() } else { podman_rows(podman, "secret inspect", &args)? };
    Ok(by_name(inspected))
}

/// The names of the store's secrets, each with its ID.
///
/// # Errors
///
/// Podman's failure.
pub fn secret_ids(podman: &Podman) -> Result<BTreeMap<String, String>, Fail> {
    Ok(every_secret(podman)?.into_iter().map(|secret| (secret.name, secret.id)).collect())
}

/// `containers secrets`.
pub fn secrets(podman: &Podman, json: bool) -> Result<(), Fail> {
    let secrets = every_secret(podman)?;
    output::answer(json, &secrets, || {
        let rows: Vec<Vec<String>> = secrets
            .iter()
            .map(|one| vec![one.name.clone(), one.container.clone().unwrap_or_default()])
            .collect();
        output::table(&["NAME", "CONTAINER"], &rows)
    })
}

/// `containers secret remove NAME`.
pub fn remove_secret(podman: &Podman, name: &str, json: bool) -> Result<(), Fail> {
    let secrets = every_secret(podman)?;
    let found = named(&secrets, "secret", name, |one| (&one.name, &one.id))?;
    podman.output(&["secret", "rm", &found.id])?;
    Change::new(true).print(json, &format!("removed secret {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_named_by_its_whole_name_or_enough_of_its_id() {
        let secret = |name: &str, id: &str| Secret {
            name: name.into(),
            id: id.into(),
            container: None,
            created: String::new(),
        };
        let secrets = [
            secret("web-KEY", "db0123456789abcdef0123456"),
            secret("cafe", "0a1b2c3d4e5f"),
            secret("db0123456789abcd", "1a1b2c3d4e5f"),
        ];
        let asked = |name: &str| {
            named(&secrets, "secret", name, |one| (&one.name, &one.id)).map(|one| one.name.as_str())
        };
        assert_eq!(asked("web-KEY").unwrap(), "web-KEY");
        assert_eq!(asked("db0123456789").unwrap(), "web-KEY");
        assert_eq!(asked("cafe").unwrap(), "cafe");
        assert_eq!(asked("db0123456789abcd").unwrap(), "db0123456789abcd", "a name goes first");
        for name in ["db", "db012345678", "0a", "web"] {
            let refused = asked(name).unwrap_err().message;
            assert_eq!(refused, format!("there is no secret called {name} (CTR-103)"));
        }
    }

    fn person() -> Caller {
        Caller { uid: 1000, asker: 1000, home: None }
    }

    #[test]
    fn a_networks_spec_is_checked() {
        let spec = network_spec(
            r#"{"name": "cnet", "subnet": "10.89.5.0/24", "gateway": "10.89.5.1"}"#,
            &person(),
        )
        .unwrap();
        assert_eq!(
            spec.words(),
            [
                "network",
                "create",
                "--driver=bridge",
                "--subnet=10.89.5.0/24",
                "--gateway=10.89.5.1",
                "cnet"
            ]
        );
        for (text, why) in [
            (r#"{"name": "-x"}"#, "network name"),
            (r#"{"name": "n", "extra": 1}"#, "unknown field"),
            (r#"{"name": "n", "subnet": "10.0.0.0"}"#, "prefix length"),
            (r#"{"name": "n", "subnet": "10.0.0.0/33"}"#, "prefix length"),
            (r#"{"name": "n", "gateway": "10.0.0.1"}"#, "needs a subnet"),
            (r#"{"name": "n", "parent": "eth0"}"#, "macvlan or ipvlan"),
            (r#"{"name": "n", "internal": true}"#, "administrator"),
            (r#"{"name": "n", "driver": "macvlan"}"#, "administrator"),
        ] {
            let refused = network_spec(text, &person()).unwrap_err();
            assert!(refused.usage && refused.message.contains(why), "{text}: {}", refused.message);
        }
        let root = Caller { uid: 0, asker: 0, home: None };
        let lan =
            network_spec(r#"{"name": "n", "driver": "macvlan", "parent": "eth0"}"#, &root).unwrap();
        assert!(lan.words().contains(&"--opt=parent=eth0".to_string()));
    }

    #[test]
    fn a_prune_of_the_volumes_takes_those_with_a_name() {
        assert!(PRUNE_VOLUMES.contains(&"--all"));
    }

    #[test]
    fn networks_volumes_and_secrets_are_shaped() {
        let rows: Vec<NetworkRow> = output::rows(
            "network list",
            br#"[{"name": "cnet", "id": "1", "driver": "bridge", "network_interface": "podman1", "created": "t", "subnets": [{"subnet": "10.89.0.0/24", "gateway": "10.89.0.1"}], "ipv6_enabled": false, "internal": false, "dns_enabled": true, "labels": null}, {"name": "podman", "created": "the time of the call"}]"#,
        )
        .unwrap();
        let shaped: Vec<Network> = rows.into_iter().map(network).collect();
        assert!(shaped[0].dns && shaped[0].interface == "podman1");
        assert_eq!(shaped[0].subnets[0].gateway.as_deref(), Some("10.89.0.1"));
        let created: Vec<_> = shaped.iter().map(|network| network.created.as_deref()).collect();
        assert_eq!(created, [Some("t"), None]);
        let rows: Vec<VolumeRow> = output::rows(
            "volume list",
            br#"[{"Name": "cvol", "Driver": "local", "Mountpoint": "/m", "CreatedAt": "t", "Labels": {}, "Scope": "local", "Options": {}}]"#,
        )
        .unwrap();
        assert_eq!(volume(rows.into_iter().next().unwrap()).name, "cvol");
        let inspected: Vec<InspectedSecret> = output::rows(
            "secret inspect",
            br#"[{"ID": "s1", "CreatedAt": "t", "UpdatedAt": "t", "Spec": {"Name": "web-K", "Driver": {"Name": "file"}, "Labels": {"io.dukovo.containers.for": "web"}}}, {"ID": "s2", "Spec": {"Name": "mine", "Labels": null}}]"#,
        )
        .unwrap();
        let shaped = by_name(inspected);
        let named: Vec<_> =
            shaped.iter().map(|one| (one.name.as_str(), one.container.as_deref())).collect();
        assert_eq!(named, [("mine", None), ("web-K", Some("web"))]);
    }
}
