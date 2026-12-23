// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hull's networks (ADR 0638): the segments a container's network space
//! joins, and `hull network`, which makes, lists and removes them and
//! moves a container on and off one.
//!
//! A segment is the kernel's (`network_space(2)`): a small network of the
//! person's own, found by name, which goes with its last member. What
//! Hull keeps for a network is what the kernel does not, its prefixes, in
//! `NAME.json` in the `networks` folder of `--root`. The kernel's segment
//! is opened by name, with those prefixes, when a container joins it, so
//! that a network made and never used holds nothing. The network
//! `default`, 10.88.0.0/16 and fd00:88::/64, is the kernel's own default
//! and has no file.
//!
//! `connect`, `disconnect`, `publish` and `unpublish` act on a running
//! container's space, which only its keeper holds, so they ask the keeper
//! (`keeper.rs`). `list` and `inspect` find the members of a network the
//! same way, by asking each keeper where its container is.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::cli::NetworkCommand;
use super::keeper::{self, Request};
use super::plan::{self, DEFAULT_SEGMENT, Network, Protocol, Publish};
use super::state::{Container, NETWORKS};
use crate::util::{Fail, fail};

/// The prefix of the default segment's IPv4 addresses, which a container
/// on it is shown beside.
pub const DEFAULT_SUBNET: &str = "10.88.0.0/16";
/// The prefix of the default segment's IPv6 addresses.
pub const DEFAULT_SUBNET6: &str = "fd00:88::/64";

/// The longest IPv4 prefix a segment has: it needs a gateway and a
/// member.
const SUBNET_LONGEST: u8 = 30;
/// The longest IPv6 prefix a segment has.
const SUBNET6_LONGEST: u8 = 120;

/// A network: its name and the prefixes of its segment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    /// Its name, which is the segment's.
    pub name: String,
    /// The IPv4 prefix as `ADDRESS/LENGTH`, left out for the default's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subnet: Option<String>,
    /// The IPv6 prefix, left out for the default's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subnet6: Option<String>,
}

/// A segment's prefixes as `open_segment` takes them: an address and its
/// prefix's length, 5 bytes for IPv4 and 17 for IPv6, empty for the live
/// segment's or else the default's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prefixes {
    /// The IPv4 prefix.
    pub v4: Vec<u8>,
    /// The IPv6 prefix.
    pub v6: Vec<u8>,
}

/// Where a container's network space stands on its segment, as `state`
/// shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The segment's name.
    pub segment: String,
    /// The space's IPv4 address on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv4: Option<Ipv4Addr>,
    /// Its IPv6 address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6: Option<Ipv6Addr>,
}

/// What `connect` asks the keeper: the network to join, and the address
/// to take there if the person chose one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Join {
    /// The network.
    pub network: Definition,
    /// The address, IPv4 or IPv6; each of the two the kernel gives from
    /// the segment's free hosts when it is not named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<IpAddr>,
}

/// What `unpublish` asks the keeper: the port to stop publishing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unpublish {
    /// The machine's port.
    pub host: u16,
    /// What it carries.
    pub protocol: Protocol,
    /// The one address it is published on: every one it is on if none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<IpAddr>,
}

impl Definition {
    /// The network `default`, which the kernel's segment of that name
    /// has the prefixes of.
    #[must_use]
    pub fn default_network() -> Definition {
        Definition { name: DEFAULT_SEGMENT.into(), subnet: None, subnet6: None }
    }

    /// A network of `name` with the prefixes given, each written as the
    /// kernel will have it: the address of the network, then the length.
    ///
    /// # Errors
    ///
    /// A name or prefix that is none, with why, or the name `default`,
    /// which is built in.
    pub fn new(
        name: &str,
        subnet: Option<&str>,
        subnet6: Option<&str>,
    ) -> Result<Definition, String> {
        plan::check_segment(name).map_err(|problem| format!("network name {problem}"))?;
        if name == DEFAULT_SEGMENT {
            return Err(format!(
                "the network '{DEFAULT_SEGMENT}' is built in, with {DEFAULT_SUBNET} and \
                 {DEFAULT_SUBNET6}"
            ));
        }
        let subnet = subnet
            .map(|text| prefix_v4(text).map(|(address, length)| format!("{address}/{length}")))
            .transpose()?;
        let subnet6 = subnet6
            .map(|text| prefix_v6(text).map(|(address, length)| format!("{address}/{length}")))
            .transpose()?;
        Ok(Definition { name: name.into(), subnet, subnet6 })
    }

    /// The IPv4 prefix, the default's if the network has none of its own.
    #[must_use]
    pub fn subnet_shown(&self) -> &str {
        self.subnet.as_deref().unwrap_or(DEFAULT_SUBNET)
    }

    /// The IPv6 prefix, the default's if the network has none of its own.
    #[must_use]
    pub fn subnet6_shown(&self) -> &str {
        self.subnet6.as_deref().unwrap_or(DEFAULT_SUBNET6)
    }

    /// The prefixes as `open_segment` takes them. A network with none of
    /// its own leaves them empty, which the live segment's or the
    /// default's fill.
    ///
    /// # Errors
    ///
    /// A prefix in the file that is none, as an edited file may have.
    pub fn prefixes(&self) -> Result<Prefixes, String> {
        let mut prefixes = Prefixes::default();
        if let Some(text) = &self.subnet {
            let (address, length) = prefix_v4(text)?;
            prefixes.v4 = address.octets().into_iter().chain([length]).collect();
        }
        if let Some(text) = &self.subnet6 {
            let (address, length) = prefix_v6(text)?;
            prefixes.v6 = address.octets().into_iter().chain([length]).collect();
        }
        Ok(prefixes)
    }
}

/// An IPv4 prefix, `ADDRESS/LENGTH`, as the address of its network.
pub(crate) fn prefix_v4(text: &str) -> Result<(Ipv4Addr, u8), String> {
    let wrong = || format!("'{text}' is no IPv4 prefix: it is ADDRESS/LENGTH, as 10.89.0.0/24");
    let (address, length) = text.split_once('/').ok_or_else(wrong)?;
    let address: Ipv4Addr = address.parse().map_err(|_| wrong())?;
    let length: u8 =
        length.parse().ok().filter(|length| (1..=SUBNET_LONGEST).contains(length)).ok_or_else(
            || format!("'{text}' has a prefix length that is not from 1 to {SUBNET_LONGEST}"),
        )?;
    Ok((network_v4(address, length), length))
}

/// `address` with the bits after the first `length` cleared: the address
/// of its network. A `length` of 0 clears them all.
pub(crate) fn network_v4(address: Ipv4Addr, length: u8) -> Ipv4Addr {
    let mask = u32::MAX.checked_shl(32 - u32::from(length)).unwrap_or(0);
    Ipv4Addr::from(u32::from(address) & mask)
}

/// An IPv6 prefix, `ADDRESS/LENGTH`, as the address of its network.
pub(crate) fn prefix_v6(text: &str) -> Result<(Ipv6Addr, u8), String> {
    let wrong = || format!("'{text}' is no IPv6 prefix: it is ADDRESS/LENGTH, as fd00:89::/64");
    let (address, length) = text.split_once('/').ok_or_else(wrong)?;
    let address: Ipv6Addr = address.parse().map_err(|_| wrong())?;
    let length: u8 =
        length.parse().ok().filter(|length| (1..=SUBNET6_LONGEST).contains(length)).ok_or_else(
            || format!("'{text}' has a prefix length that is not from 1 to {SUBNET6_LONGEST}"),
        )?;
    Ok((network_v6(address, length), length))
}

/// As [`network_v4`], for an IPv6 address.
pub(crate) fn network_v6(address: Ipv6Addr, length: u8) -> Ipv6Addr {
    let mask = u128::MAX.checked_shl(128 - u32::from(length)).unwrap_or(0);
    Ipv6Addr::from(u128::from(address) & mask)
}

/// The folder of the networks' files, below `--root`.
fn folder(root: &Path) -> PathBuf {
    root.join(NETWORKS)
}

/// The file of the network `name`.
fn file(root: &Path, name: &str) -> PathBuf {
    folder(root).join(format!("{name}.json"))
}

/// The network `name`: `default` is built in, and any other is the file
/// `hull network create` wrote.
///
/// # Errors
///
/// That there is no such network, or a file that is none.
pub fn load(root: &Path, name: &str) -> Result<Definition, Fail> {
    if name == DEFAULT_SEGMENT {
        return Ok(Definition::default_network());
    }
    plan::check_segment(name).map_err(|problem| fail(format!("network name {problem}")))?;
    let path = file(root, name);
    let text = fs::read(&path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            fail(format!("network {name} does not exist: make it with hull network create {name}"))
        } else {
            fail(format!("{}: {error}", path.display()))
        }
    })?;
    let definition: Definition = serde_json::from_slice(&text)
        .map_err(|error| fail(format!("{}: {error}", path.display())))?;
    // The prefixes are read again by the kernel's call, so a file that was
    // edited into nonsense is refused here, with its name.
    definition.prefixes().map_err(|why| fail(format!("{}: {why}", path.display())))?;
    Ok(definition)
}

/// Every network, `default` first and the rest by name.
fn all(root: &Path) -> Result<Vec<Definition>, Fail> {
    let mut networks = vec![Definition::default_network()];
    let entries = match fs::read_dir(folder(root)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(networks),
        Err(error) => return Err(fail(format!("{}: {error}", folder(root).display()))),
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| name.strip_suffix(".json").map(str::to_string))
        .collect();
    names.sort();
    for name in names {
        networks.push(load(root, &name)?);
    }
    Ok(networks)
}

/// Writes the network's file, whole or not at all, and fails if a file by
/// that name is there: it is written under a name of this process's and
/// then linked to the network's, which a name that is taken refuses, so
/// that two `create`s of one name at once leave the first one's file as
/// it was written (a rename would replace it).
///
/// # Errors
///
/// "network NAME exists", or the file's failure.
fn save(root: &Path, definition: &Definition) -> Result<(), Fail> {
    let dir = folder(root);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|error| fail(format!("{}: {error}", dir.display())))?;
    let path = file(root, &definition.name);
    let temp = dir.join(format!("{}.json.{}.tmp", definition.name, std::process::id()));
    let text = serde_json::to_vec_pretty(definition).map_err(|error| fail(error.to_string()))?;
    let written = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&temp)
        .and_then(|mut written| written.write_all(&text).and_then(|()| written.sync_all()))
        .map_err(|error| fail(format!("{}: {error}", temp.display())));
    let linked = written.and_then(|()| {
        fs::hard_link(&temp, &path).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                fail(format!("network {} exists", definition.name))
            } else {
                fail(format!("{}: {error}", path.display()))
            }
        })
    });
    // The temporary name goes whether or not the link was made.
    let _ = fs::remove_file(&temp);
    linked
}

/// Where the container in `dir` is on each of its segments, in the order
/// of its links, or nothing for one that is on none or has no keeper to
/// ask.
#[must_use]
pub fn places_of(dir: &Path) -> Vec<Place> {
    let Ok(said) = keeper::ask_for(dir, &Request::Address) else { return Vec::new() };
    serde_json::from_str(&said).unwrap_or_default()
}

/// Where the container in `dir` is on its first segment, which `state`
/// shows.
#[must_use]
pub fn place_of(dir: &Path) -> Option<Place> {
    places_of(dir).into_iter().next()
}

/// The containers below `root` that are on the network `name`, by ID,
/// each with its place on it.
fn members(root: &Path, name: &str) -> Vec<(String, Place)> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    let mut found: Vec<(String, Place)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|id| id != NETWORKS)
        .filter_map(|id| {
            let place =
                places_of(&root.join(&id)).into_iter().find(|place| place.segment == name)?;
            Some((id, place))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Whether `hull network connect`, `disconnect`, `publish` and `unpublish`
/// may change the network space of a container that has `network`: only
/// a space the container made. One it joined by a path is another
/// process's, and so is the person's own network, which is no space.
///
/// # Errors
///
/// Why the container's network is not its to change.
pub fn changeable(network: &Network) -> Result<(), String> {
    match network {
        Network::Space { .. } => Ok(()),
        Network::Host => Err("the container is on the person's own network, and has no network \
                              space of its own to change"
            .into()),
        Network::Join(pid) => {
            Err(format!("the container shares the network of process {pid}; change that one's"))
        }
    }
}

/// `hull network`: runs `command`, as the person whose containers are
/// below `root`.
///
/// # Errors
///
/// The command's failure.
pub fn run(root: &Path, command: &NetworkCommand) -> Result<i32, Fail> {
    match command {
        NetworkCommand::Create { name, subnet, subnet6 } => {
            create(root, name, subnet.as_deref(), subnet6.as_deref())
        }
        NetworkCommand::Remove { name } => remove(root, name),
        NetworkCommand::List => list(root),
        NetworkCommand::Inspect { name } => inspect(root, name),
        NetworkCommand::Connect { name, id, ip } => connect(root, name, id, ip.as_deref()),
        NetworkCommand::Disconnect { name, id } => disconnect(root, name, id),
        NetworkCommand::Publish { id, port } => {
            tell(root, id, &Request::Publish(*port)).map(|()| 0)
        }
        NetworkCommand::Unpublish { id, port } => {
            tell(root, id, &Request::Unpublish(*port)).map(|()| 0)
        }
    }
}

fn create(
    root: &Path,
    name: &str,
    subnet: Option<&str>,
    subnet6: Option<&str>,
) -> Result<i32, Fail> {
    let definition = Definition::new(name, subnet, subnet6).map_err(fail)?;
    // The file may be made between this look and the save, which then
    // fails as well: `save` never replaces one.
    if file(root, name).exists() {
        return Err(fail(format!("network {name} exists")));
    }
    save(root, &definition)?;
    Ok(0)
}

fn remove(root: &Path, name: &str) -> Result<i32, Fail> {
    if name == DEFAULT_SEGMENT {
        return Err(fail(format!("the network '{DEFAULT_SEGMENT}' is built in and stays")));
    }
    load(root, name)?;
    if let Some((id, _)) = members(root, name).first() {
        return Err(fail(format!("network {name} is in use by container {id}")));
    }
    let path = file(root, name);
    fs::remove_file(&path).map_err(|error| fail(format!("{}: {error}", path.display())))?;
    Ok(0)
}

/// A table of the networks, as `hull list` lays out its own: a column as
/// wide as its longest cell plus 3 spaces, at least 12.
fn list(root: &Path) -> Result<i32, Fail> {
    let mut rows = vec![["NAME", "SUBNET", "SUBNET6"].map(String::from)];
    for network in all(root)? {
        rows.push([
            network.name.clone(),
            network.subnet_shown().to_string(),
            network.subnet6_shown().to_string(),
        ]);
    }
    let mut widths = [0usize; 2];
    for (column, width) in widths.iter_mut().enumerate() {
        let longest = rows.iter().map(|row| row[column].chars().count()).max().unwrap_or(0);
        *width = (longest + 3).max(12);
    }
    let mut text = String::new();
    for row in &rows {
        for (column, width) in widths.iter().enumerate() {
            text.push_str(&row[column]);
            text.push_str(&" ".repeat(width - row[column].chars().count()));
        }
        text.push_str(&row[2]);
        text.push('\n');
    }
    print!("{text}");
    Ok(0)
}

/// The network as JSON: its name, prefixes and the containers on it with
/// their addresses.
fn inspect(root: &Path, name: &str) -> Result<i32, Fail> {
    let network = load(root, name)?;
    let containers: Vec<serde_json::Value> = members(root, name)
        .into_iter()
        .map(|(id, place)| serde_json::json!({ "id": id, "ipv4": place.ipv4, "ipv6": place.ipv6 }))
        .collect();
    let shown = serde_json::json!({
        "name": network.name,
        "subnet": network.subnet_shown(),
        "subnet6": network.subnet6_shown(),
        "containers": containers,
    });
    let text = serde_json::to_string_pretty(&shown).map_err(|error| fail(error.to_string()))?;
    println!("{text}");
    Ok(0)
}

/// Asks the keeper of container `id` for `request`.
fn tell(root: &Path, id: &str, request: &Request) -> Result<(), Fail> {
    let container = Container::new(root, id)?;
    keeper::ask(container.dir(), request).map_err(|why| fail(why.unwrap_or_else(not_running)))
}

/// What the commands say of a container with no keeper to ask.
fn not_running() -> String {
    super::state::NOT_RUNNING.into()
}

fn connect(root: &Path, name: &str, id: &str, ip: Option<&str>) -> Result<i32, Fail> {
    let network = load(root, name)?;
    let ip = ip
        .map(|text| {
            text.parse::<IpAddr>().map_err(|_| fail(format!("'{text}' is no IPv4 or IPv6 address")))
        })
        .transpose()?;
    tell(root, id, &Request::Connect(Join { network, ip }))?;
    Ok(0)
}

fn disconnect(root: &Path, name: &str, id: &str) -> Result<i32, Fail> {
    // The keeper takes away the place on the network named and no other,
    // and refuses a container that is not on it.
    tell(root, id, &Request::Disconnect(name.to_string()))?;
    Ok(0)
}

/// The port `HOST:CONTAINER[/PROTO]`, as `hull network publish` takes it
/// in one operand and `org.dukovo.hull.ports` lists it, or `[ADDRESS:]HOST`
/// and `CONTAINER[/PROTO]` as two.
///
/// # Errors
///
/// What is wrong with it.
pub fn publication(operands: &[String]) -> Result<Publish, String> {
    match operands {
        [one] => plan::publication(one).map_err(|why| format!("'{one}' {why}")),
        [host, container] => {
            let (address, host) = address_and_port(host);
            let published = plan::publication(&format!("{host}:{container}"))
                .map_err(|why| format!("'{host} {container}' {why}"))?;
            Ok(Publish { address, ..published })
        }
        _ => Err("it takes HOST:CONTAINER[/PROTO], or [ADDRESS:]HOST CONTAINER[/PROTO]".into()),
    }
}

/// The machine's address `[ADDRESS:]HOST` has, if it has one, and its port
/// as it is written.
fn address_and_port(text: &str) -> (Option<IpAddr>, String) {
    match text.parse::<std::net::SocketAddr>() {
        Ok(socket) => (Some(socket.ip()), socket.port().to_string()),
        Err(_) => (None, text.to_string()),
    }
}

/// The port `[ADDRESS:]HOST[/PROTO]` that `unpublish` stops publishing,
/// `tcp` if the protocol is left out: on the address, or on every address
/// it is published on.
///
/// # Errors
///
/// What is wrong with it.
pub fn unpublication(text: &str) -> Result<Unpublish, String> {
    let (host, protocol) = match text.split_once('/') {
        None => (text, Protocol::Tcp),
        Some((host, "tcp")) => (host, Protocol::Tcp),
        Some((host, "udp")) => (host, Protocol::Udp),
        Some(_) => return Err(format!("'{text}' has a protocol that is neither tcp nor udp")),
    };
    let (address, host) = address_and_port(host);
    let host = host.parse::<u16>().ok().filter(|port| *port != 0).ok_or_else(|| {
        format!("'{text}' has '{host}' for a port, which is a number from 1 to 65535")
    })?;
    Ok(Unpublish { host, protocol, address })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_of(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hull-network-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_prefix_is_written_as_the_address_of_its_network() {
        let made = Definition::new("lab", Some("10.89.0.7/24"), Some("fd00:89::5/64")).unwrap();
        assert_eq!(made.subnet.as_deref(), Some("10.89.0.0/24"));
        assert_eq!(made.subnet6.as_deref(), Some("fd00:89::/64"));
        let prefixes = made.prefixes().unwrap();
        assert_eq!(prefixes.v4, [10, 89, 0, 0, 24]);
        assert_eq!(prefixes.v6.len(), 17);
        assert_eq!(&prefixes.v6[..4], [0xfd, 0, 0, 0x89]);
        assert_eq!(prefixes.v6[16], 64);
    }

    #[test]
    fn a_network_with_no_prefix_leaves_the_kernel_to_fill_it() {
        let made = Definition::new("plain", None, None).unwrap();
        assert_eq!(made.prefixes().unwrap(), Prefixes::default());
        assert_eq!(made.subnet_shown(), DEFAULT_SUBNET);
        assert_eq!(made.subnet6_shown(), DEFAULT_SUBNET6);
    }

    #[test]
    fn a_name_or_prefix_the_kernel_would_refuse_is_refused_here() {
        for (name, subnet, subnet6, says) in [
            ("default", None, None, "built in"),
            ("", None, None, "no name of a segment"),
            ("sixteen-letters-x", None, None, "no name of a segment"),
            ("a b", None, None, "no name of a segment"),
            ("none", None, None, "kept for a container on no segment"),
            ("lab", Some("10.89.0.0"), None, "ADDRESS/LENGTH"),
            ("lab", Some("10.89.0.0/0"), None, "from 1 to 30"),
            ("lab", Some("10.89.0.0/31"), None, "from 1 to 30"),
            ("lab", Some("10.89.0/24"), None, "no IPv4 prefix"),
            ("lab", None, Some("fd00:89::"), "ADDRESS/LENGTH"),
            ("lab", None, Some("fd00:89::/121"), "from 1 to 120"),
            ("lab", None, Some("10.0.0.0/8"), "no IPv6 prefix"),
        ] {
            let refused = Definition::new(name, subnet, subnet6).unwrap_err();
            assert!(refused.contains(says), "{name} {subnet:?} {subnet6:?}: {refused}");
        }
    }

    #[test]
    fn networks_are_kept_in_files_and_default_is_built_in() {
        let root = folder_of("files");
        assert_eq!(load(&root, "default").unwrap(), Definition::default_network());
        let missing = load(&root, "lab").unwrap_err().message;
        assert!(missing.contains("does not exist"), "{missing}");
        create(&root, "lab", Some("10.89.0.0/24"), None).unwrap();
        let again = create(&root, "lab", None, None).unwrap_err().message;
        assert_eq!(again, "network lab exists");
        let loaded = load(&root, "lab").unwrap();
        assert_eq!(loaded.subnet.as_deref(), Some("10.89.0.0/24"));
        let names: Vec<String> = all(&root).unwrap().into_iter().map(|n| n.name).collect();
        assert_eq!(names, ["default", "lab"]);
        remove(&root, "lab").unwrap();
        assert!(!file(&root, "lab").exists());
        let built_in = remove(&root, "default").unwrap_err().message;
        assert!(built_in.contains("built in"), "{built_in}");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_network_made_between_the_look_and_the_save_is_not_replaced() {
        let root = folder_of("race");
        create(&root, "lab", Some("10.89.0.0/24"), None).unwrap();
        // What a second `create` does after its look found no file, which
        // another `create` made since.
        let other = Definition::new("lab", Some("10.90.0.0/24"), None).unwrap();
        let refused = save(&root, &other).unwrap_err().message;
        assert_eq!(refused, "network lab exists");
        assert_eq!(load(&root, "lab").unwrap().subnet.as_deref(), Some("10.89.0.0/24"));
        // Nothing of the failed save is left beside it.
        let names: Vec<String> = fs::read_dir(folder(&root))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["lab.json"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_a_space_the_container_made_is_its_to_change() {
        let made = Network::Space { segment: Some("lab".into()), publish: Vec::new() };
        assert_eq!(changeable(&made), Ok(()));
        assert_eq!(
            changeable(&Network::Join(77)).unwrap_err(),
            "the container shares the network of process 77; change that one's"
        );
        assert!(changeable(&Network::Host).unwrap_err().contains("own network"));
    }

    #[test]
    fn a_file_edited_into_nonsense_is_refused_with_its_name() {
        let root = folder_of("edited");
        create(&root, "lab", None, None).unwrap();
        fs::write(file(&root, "lab"), r#"{"name":"lab","subnet":"nonsense"}"#).unwrap();
        let refused = load(&root, "lab").unwrap_err().message;
        assert!(refused.contains("lab.json") && refused.contains("no IPv4 prefix"), "{refused}");
        fs::write(file(&root, "lab"), r#"{"name":"lab","colour":"red"}"#).unwrap();
        assert!(load(&root, "lab").unwrap_err().message.contains("colour"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_published_port_is_one_operand_or_an_address_and_two() {
        let tcp =
            |host, container| Publish { host, container, protocol: Protocol::Tcp, address: None };
        let operands = |items: &[&str]| items.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(publication(&operands(&["8080:80"])).unwrap(), tcp(8080, 80));
        assert_eq!(
            publication(&operands(&["5353:53/udp"])).unwrap(),
            Publish { protocol: Protocol::Udp, ..tcp(5353, 53) }
        );
        assert_eq!(publication(&operands(&["8080", "80"])).unwrap(), tcp(8080, 80));
        assert_eq!(
            publication(&operands(&["127.0.0.1:8080", "80/tcp"])).unwrap(),
            Publish { address: Some("127.0.0.1".parse().unwrap()), ..tcp(8080, 80) }
        );
        assert_eq!(
            publication(&operands(&["[::1]:8080", "80"])).unwrap(),
            Publish { address: Some("::1".parse().unwrap()), ..tcp(8080, 80) }
        );
        for bad in [
            operands(&[]),
            operands(&["8080"]),
            operands(&["0:80"]),
            operands(&["8080:70000"]),
            operands(&["8080:80/sctp"]),
            operands(&["8080", "80", "90"]),
        ] {
            assert!(publication(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_unpublished_port_is_the_machines_with_its_protocol() {
        assert_eq!(
            unpublication("8080").unwrap(),
            Unpublish { host: 8080, protocol: Protocol::Tcp, address: None }
        );
        assert_eq!(
            unpublication("5353/udp").unwrap(),
            Unpublish { host: 5353, protocol: Protocol::Udp, address: None }
        );
        for (text, address) in [("127.0.0.1:8080", "127.0.0.1"), ("[::]:8080/tcp", "::")] {
            assert_eq!(
                unpublication(text).unwrap(),
                Unpublish {
                    host: 8080,
                    protocol: Protocol::Tcp,
                    address: Some(address.parse().unwrap()),
                }
            );
        }
        for bad in ["", "0", "x", "80/icmp", "65536", "127.0.0.1", "127.0.0.1:0", "::1"] {
            assert!(unpublication(bad).is_err(), "{bad}");
        }
    }
}
