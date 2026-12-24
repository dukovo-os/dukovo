// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The name server's files, in the format aardvark-dns reads and netavark
//! writes: one file for each network, named for it, in the folder
//! `--config` names.
//!
//! The first line is the gateway addresses of the network, comma
//! separated, then, after a space, the servers that questions about other
//! names go to, if the network has any. Each line after it is a
//! container: its ID, its IPv4 addresses, its IPv6 addresses and its names
//! and aliases, each list comma separated and a list that is empty left
//! empty, then, after a space, the servers that container asks, if it has
//! any.
//!
//! aardvark-dns reads every line after the first as a container and
//! refuses the file for one that has fewer than four columns, so what the
//! name server needs to open the network's segment is not a line of the
//! file. It is the file of the same name in `.segments`: the segment's
//! name on its first line, then the network's prefixes, one on each line,
//! `ADDRESS/LENGTH`, and for a network with no way out the line
//! `internal`. aardvark reads a folder as a file that fails and
//! passes it over, and no network has a name that starts with a dot. The
//! first host of each prefix is a gateway of the first line: a file where
//! it is not is refused.
//!
//! Every change is made with the lock `.lock` held, and a file is written
//! whole to a name of its own and renamed, so that the name server, which
//! reads without the lock, never sees half of one. The names of those
//! files start with a dot, as `.lock` does, which no network's does.
//!
//! The name server is asked to read the files again by a signal and a
//! request: the file `.reload-PID`, which holds the name of the network
//! the process `PID` has changed. The server answers by writing
//! `.reply-PID`, empty when the network is served, or with what is wrong
//! with it, and taking the request away. A request is put before the
//! signal is sent, and the server looks for the requests before it reads
//! the files, so that an answer says the files were read after the change.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use sysapi::fs::{Lock, lock as flock};

use crate::hull::network::{Definition, Prefixes, network_v4, network_v6, prefix_v4, prefix_v6};

/// The file that holds the name server's process number, which
/// aardvark-dns leaves out of the networks too.
pub const PID_FILE: &str = "aardvark.pid";
/// The lock every change is made under.
const LOCK_FILE: &str = ".lock";
/// The folder of the files that name each network's segment and prefixes.
const SEGMENTS: &str = ".segments";
/// The line of a file in [`SEGMENTS`] for a network with no way out.
const INTERNAL: &str = "internal";
/// The start of the name of a request to read the files again.
const REQUEST: &str = ".reload-";
/// The start of the name of the answer to a request.
const REPLY: &str = ".reply-";

/// A container's line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The container's ID.
    pub id: String,
    /// Its IPv4 addresses on the network.
    pub v4: Vec<Ipv4Addr>,
    /// Its IPv6 addresses.
    pub v6: Vec<Ipv6Addr>,
    /// Its name and aliases, lower case.
    pub names: Vec<String>,
    /// The servers it asks for names the network does not hold, and no
    /// others: the network's own servers and the machine's resolver are
    /// asked only when it names none.
    pub servers: Vec<IpAddr>,
}

/// A network's file, and the segment that serves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// The network's name, which the file is named for.
    pub name: String,
    /// The segment that the name server takes its place on.
    pub segment: String,
    /// The segment's prefixes as `ADDRESS/LENGTH`, IPv4 first.
    pub subnets: Vec<String>,
    /// The gateway addresses the questions come to.
    pub gateways: Vec<IpAddr>,
    /// The servers questions about other names go to.
    pub servers: Vec<IpAddr>,
    /// Whether the network has no way out: for a container on such networks
    /// alone, a name they do not hold is no name and is asked of no server.
    pub internal: bool,
    /// The containers on it.
    pub entries: Vec<Entry>,
}

/// A network that cannot be served, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The network's name.
    pub network: String,
    /// What is wrong, in a line.
    pub why: String,
}

/// Why `name` cannot be a network's name: it is the name of a file, so
/// it starts with a letter or a digit and holds no more than letters,
/// digits, underscores, dots and hyphens, as Podman's networks' names do.
///
/// # Errors
///
/// The rule `name` breaks, in words Podman shows after `netavark: `.
pub fn check_network_name(name: &str) -> Result<(), String> {
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if name.is_empty() {
        return Err("Network name must be supplied".into());
    }
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) || !name.chars().all(word) {
        return Err(format!(
            "Invalid characters in network name {name:?}: must match [a-zA-Z0-9][a-zA-Z0-9_.-]*"
        ));
    }
    Ok(())
}

/// Whether `text` may stand in a file as a container's ID, name or alias:
/// aardvark-dns writes none that is empty or has a comma, a space or a
/// newline, so that a line reads back as it was written.
#[must_use]
pub fn is_safe(text: &str) -> bool {
    !text.is_empty() && !text.contains([',', '\n', ' '])
}

fn list<T: ToString>(items: &[T]) -> String {
    items.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

fn addresses<T: std::str::FromStr>(text: &str, what: &str) -> Result<Vec<T>, String> {
    text.split(',').map(|item| item.parse().map_err(|_| format!("'{item}' is no {what}"))).collect()
}

impl Entry {
    fn render(&self) -> String {
        let mut line =
            format!("{} {} {} {}", self.id, list(&self.v4), list(&self.v6), self.names.join(","));
        if !self.servers.is_empty() {
            line.push(' ');
            line.push_str(&list(&self.servers));
        }
        line
    }

    fn parse(line: &str) -> Result<Entry, String> {
        let parts: Vec<&str> = line.split(' ').collect();
        if parts.len() < 4 {
            return Err(format!("'{line}' has fewer than the four columns of a container"));
        }
        fn some(text: &str) -> Option<&str> {
            (!text.is_empty()).then_some(text)
        }
        Ok(Entry {
            id: parts[0].to_lowercase(),
            v4: some(parts[1]).map_or(Ok(Vec::new()), |text| addresses(text, "IPv4 address"))?,
            v6: some(parts[2]).map_or(Ok(Vec::new()), |text| addresses(text, "IPv6 address"))?,
            names: parts[3].split(',').map(str::to_lowercase).collect(),
            servers: parts
                .get(4)
                .and_then(|text| some(text))
                .map_or(Ok(Vec::new()), |text| addresses(text, "server address"))?,
        })
    }
}

impl Network {
    /// The text of the file.
    #[must_use]
    pub fn render(&self) -> String {
        let mut text = list(&self.gateways);
        if !self.servers.is_empty() {
            text.push(' ');
            text.push_str(&list(&self.servers));
        }
        text.push('\n');
        for entry in &self.entries {
            text.push_str(&entry.render());
            text.push('\n');
        }
        text
    }

    /// The text of the file in `.segments`.
    fn render_segment(&self) -> String {
        let mut text = format!("{}\n", self.segment);
        for subnet in &self.subnets {
            text.push_str(subnet);
            text.push('\n');
        }
        if self.internal {
            text.push_str(INTERNAL);
            text.push('\n');
        }
        text
    }

    /// The network `name` that the file's `text` holds, served on the
    /// segment and prefixes that `segment_text`, the file of the same name
    /// in `.segments`, holds.
    ///
    /// # Errors
    ///
    /// The line that is none and why, or that the gateways of the file are
    /// not the first hosts of the segment's prefixes.
    pub fn parse(name: &str, segment_text: &str, text: &str) -> Result<Network, String> {
        let mut lines = text.split('\n').filter(|line| !line.is_empty());
        let first = lines.next().ok_or("it is empty: its first line is the gateways")?;
        let mut columns = first.split(' ');
        let gateways = addresses(columns.next().unwrap_or_default(), "gateway address")?;
        let servers = columns
            .next()
            .filter(|text| !text.is_empty())
            .map_or(Ok(Vec::new()), |text| addresses(text, "server address"))?;
        let entries = lines.map(Entry::parse).collect::<Result<_, _>>()?;
        let mut segment_lines = segment_text.split('\n').filter(|line| !line.is_empty());
        let segment = segment_lines.next().ok_or("its file in .segments is empty")?;
        let (flags, subnets): (Vec<&str>, Vec<&str>) =
            segment_lines.partition(|line| *line == INTERNAL);
        let network = Network {
            name: name.into(),
            segment: segment.into(),
            internal: !flags.is_empty(),
            subnets: subnets.into_iter().map(str::to_owned).collect(),
            gateways,
            servers,
            entries,
        };
        network.check_gateways()?;
        Ok(network)
    }

    /// The segment's prefixes as `open_segment` takes them.
    ///
    /// # Errors
    ///
    /// A segment name or a prefix that is none.
    pub fn prefixes(&self) -> Result<Prefixes, String> {
        let of_family = |six: bool| {
            self.subnets.iter().find(|subnet| subnet.contains(':') == six).map(String::as_str)
        };
        Definition::new(&self.segment, of_family(false), of_family(true))?.prefixes()
    }

    /// That the gateways are the first hosts of the prefixes, which are
    /// the gateways of a segment: the name server answers at them.
    fn check_gateways(&self) -> Result<(), String> {
        self.prefixes()?;
        let mut hosts =
            self.subnets.iter().map(|subnet| first_host(subnet)).collect::<Result<Vec<_>, _>>()?;
        let mut given = self.gateways.clone();
        hosts.sort();
        given.sort();
        if hosts == given {
            return Ok(());
        }
        Err(format!(
            "its gateways {} are not the first hosts of the prefixes {} of its segment {}",
            list(&self.gateways),
            self.subnets.join(","),
            self.segment
        ))
    }
}

/// Whether `address` is in the prefix `subnet`, `ADDRESS/LENGTH`.
fn within(subnet: &str, address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            prefix_v4(subnet).is_ok_and(|(network, length)| network_v4(address, length) == network)
        }
        IpAddr::V6(address) => {
            prefix_v6(subnet).is_ok_and(|(network, length)| network_v6(address, length) == network)
        }
    }
}

/// The first host of the prefix `subnet`, `ADDRESS/LENGTH`: the gateway of
/// a segment.
fn first_host(subnet: &str) -> Result<IpAddr, String> {
    if subnet.contains(':') {
        let (network, _) = prefix_v6(subnet)?;
        Ok(IpAddr::V6(Ipv6Addr::from(u128::from(network) + 1)))
    } else {
        let (network, _) = prefix_v4(subnet)?;
        Ok(IpAddr::V4(Ipv4Addr::from(u32::from(network) + 1)))
    }
}

/// The folder of the files.
#[derive(Debug, Clone)]
pub struct Directory {
    path: PathBuf,
}

/// A request to read the files again, which the process `pid` made after
/// it changed the file of `network`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The process that asked.
    pub pid: u32,
    /// The network it changed.
    pub network: String,
}

impl Directory {
    /// The files in `path`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Directory {
        Directory { path: path.into() }
    }

    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The networks with at least one container, by name, and what is
    /// wrong with each file that cannot be read: a file that is no
    /// network's is told and left, as aardvark-dns does.
    ///
    /// # Errors
    ///
    /// That the folder cannot be read.
    pub fn read(&self) -> io::Result<(Vec<Network>, Vec<Problem>)> {
        let mut names: Vec<String> = fs::read_dir(&self.path)?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.') && name != PID_FILE)
            .collect();
        names.sort();
        let mut networks = Vec::new();
        let mut problems = Vec::new();
        for name in names {
            match self.read_network(&name) {
                Ok(network) if network.entries.is_empty() => {}
                Ok(network) => networks.push(network),
                // A file taken away after the folder was listed is gone,
                // not wrong.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => problems.push(Problem {
                    network: name.clone(),
                    why: format!("{}: {error}", self.path.join(&name).display()),
                }),
            }
        }
        Ok((networks, problems))
    }

    fn read_network(&self, name: &str) -> io::Result<Network> {
        let text = fs::read_to_string(self.path.join(name))?;
        let segment_text =
            fs::read_to_string(self.path.join(SEGMENTS).join(name)).map_err(|error| {
                io::Error::other(format!("it names no segment in {SEGMENTS}: {error}"))
            })?;
        Network::parse(name, &segment_text, &text).map_err(io::Error::other)
    }

    /// Takes the lock that every change is made under, until the guard
    /// is dropped. The name server takes it to decide that it ends.
    ///
    /// # Errors
    ///
    /// That the folder or the lock file cannot be made or opened.
    pub fn lock(&self) -> io::Result<File> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.path)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.path.join(LOCK_FILE))?;
        // The name server catches signals, which end a wait for the lock.
        loop {
            match flock(&file, Lock::Exclusive, true) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                other => {
                    other?;
                    return Ok(file);
                }
            }
        }
    }

    /// Writes `text` as the file `path`, whole or not at all.
    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        let temp = self.path.join(format!(".{}.{}", std::process::id(), path_name(path)));
        let mut file =
            OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, path).inspect_err(|_| {
            // The temporary file is of no use to anyone once it could not
            // take its place; the error that matters is the rename's.
            let _ = fs::remove_file(&temp);
        })
    }

    /// Puts `entry` on the network `made` names, which is made as `made`
    /// says, without its entries, if no container is on it, in place of the
    /// line of the container with its ID if there is one.
    ///
    /// # Errors
    ///
    /// A name that cannot be a network's, and what the lock, the folder or
    /// the files fail with.
    pub fn add(&self, made: &Network, entry: Entry) -> io::Result<()> {
        let name = &made.name;
        check_network_name(name).map_err(not_a_name)?;
        let _lock = self.lock()?;
        let mut network = match self.read_network(name) {
            Ok(network) => network,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Network { entries: Vec::new(), ..made.clone() }
            }
            Err(error) => return Err(error),
        };
        network.entries.retain(|other| other.id != entry.id);
        network.entries.push(entry);
        self.put(&network)
    }

    /// Takes the container `id` off the network `name`, and the network's
    /// file with it if no container is left. A container or network that
    /// is not there is no failure.
    ///
    /// # Errors
    ///
    /// A name that cannot be a network's, and what the lock, the folder or
    /// the files fail with.
    pub fn remove(&self, name: &str, id: &str) -> io::Result<()> {
        check_network_name(name).map_err(not_a_name)?;
        let _lock = self.lock()?;
        let mut network = match self.read_network(name) {
            Ok(network) => network,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        network.entries.retain(|other| other.id != id.to_lowercase());
        if network.entries.is_empty() {
            for file in [self.path.join(name), self.path.join(SEGMENTS).join(name)] {
                match fs::remove_file(file) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => {}
                }
            }
            return Ok(());
        }
        self.put(&network)
    }

    /// Makes `servers` the ones that questions about other names go to on
    /// the network `name`, none for the machine's resolver. Whether the
    /// network has a file: one with no container on it has none, and
    /// keeps nothing.
    ///
    /// # Errors
    ///
    /// A name that cannot be a network's, a server inside the network's own
    /// prefixes, and what the lock, the folder or the files fail with.
    pub fn set_servers(&self, name: &str, servers: &[IpAddr]) -> io::Result<bool> {
        check_network_name(name).map_err(not_a_name)?;
        let _lock = self.lock()?;
        let mut network = match self.read_network(name) {
            Ok(network) => network,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        // The name server asks from the machine's network, where such an
        // address is not the container's network's.
        if let Some(server) =
            servers.iter().find(|server| network.subnets.iter().any(|s| within(s, **server)))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "DNS server {server} is on the network {name} itself, which the name server \
                     cannot reach"
                ),
            ));
        }
        network.servers = servers.to_vec();
        self.put(&network)?;
        Ok(true)
    }

    /// Writes the file of the network's segment, then the network's file.
    fn put(&self, network: &Network) -> io::Result<()> {
        let segments = self.path.join(SEGMENTS);
        DirBuilder::new().recursive(true).mode(0o700).create(&segments)?;
        self.write(&segments.join(&network.name), &network.render_segment())?;
        self.write(&self.path.join(&network.name), &network.render())
    }

    /// Asks the name server to read the files again, as the process that
    /// has changed the file of `network`: the request goes before the
    /// signal that makes the server look for it.
    ///
    /// # Errors
    ///
    /// What the folder fails with.
    pub fn request(&self, network: &str) -> io::Result<()> {
        let id = std::process::id();
        match fs::remove_file(self.path.join(format!("{REPLY}{id}"))) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        self.write(&self.path.join(format!("{REQUEST}{id}")), network)
    }

    /// The requests that wait for an answer.
    ///
    /// # Errors
    ///
    /// That the folder cannot be read.
    pub fn requests(&self) -> io::Result<Vec<Request>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.path)?.filter_map(Result::ok) {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|name| name.strip_prefix(REQUEST)) else {
                continue;
            };
            let Ok(pid) = pid.parse() else { continue };
            match fs::read_to_string(entry.path()) {
                Ok(network) => found.push(Request { pid, network }),
                // Taken away since the folder was listed: it has an answer.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(found)
    }

    /// Answers `request`: `why` is empty for a network that is served,
    /// else what is wrong with it. The answer is there before the request
    /// is gone.
    ///
    /// # Errors
    ///
    /// What the folder fails with.
    pub fn answer(&self, request: &Request, why: &str) -> io::Result<()> {
        self.write(&self.path.join(format!("{REPLY}{}", request.pid)), why)?;
        match fs::remove_file(self.path.join(format!("{REQUEST}{}", request.pid))) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// The answer to this process's request, taken from the folder, or
    /// `None` if there is none yet: empty for a network that is served.
    ///
    /// # Errors
    ///
    /// What the folder fails with.
    pub fn take_answer(&self) -> io::Result<Option<String>> {
        let path = self.path.join(format!("{REPLY}{}", std::process::id()));
        match fs::read_to_string(&path) {
            Ok(text) => fs::remove_file(path).map(|()| Some(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Takes this process's request and answer away, for a request no
    /// server answered.
    ///
    /// # Errors
    ///
    /// What the folder fails with.
    pub fn withdraw(&self) -> io::Result<()> {
        let id = std::process::id();
        for name in [format!("{REQUEST}{id}"), format!("{REPLY}{id}")] {
            match fs::remove_file(self.path.join(name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The error for a network name that cannot be a file's.
fn not_a_name(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why)
}

/// The last component of `path`.
fn path_name(path: &Path) -> String {
    path.file_name().map_or_default(|name| name.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> Directory {
        let path = std::env::temp_dir().join(format!("hull-dns-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        Directory::new(path)
    }

    fn entry(id: &str, last: u8, names: &[&str]) -> Entry {
        Entry {
            id: id.into(),
            v4: vec![Ipv4Addr::new(10, 89, 0, last)],
            v6: Vec::new(),
            names: names.iter().map(|name| (*name).to_string()).collect(),
            servers: Vec::new(),
        }
    }

    fn gateways() -> Vec<IpAddr> {
        vec!["10.89.0.1".parse().unwrap()]
    }

    fn subnets() -> Vec<String> {
        vec!["10.89.0.0/24".into()]
    }

    /// A network `name` as it is made for its first container.
    fn made(name: &str, subnets: &[String], gateways: &[IpAddr], servers: &[IpAddr]) -> Network {
        Network {
            name: name.into(),
            segment: "podman1".into(),
            subnets: subnets.to_vec(),
            gateways: gateways.to_vec(),
            servers: servers.to_vec(),
            internal: false,
            entries: Vec::new(),
        }
    }

    fn lab(name: &str) -> Network {
        made(name, &subnets(), &gateways(), &[])
    }

    #[test]
    fn that_a_network_is_internal_is_kept_beside_its_file() {
        let directory = folder("internal");
        let network = Network { internal: true, ..lab("lab") };
        directory.add(&network, entry("ab12", 2, &["web"])).unwrap();
        let segment = fs::read_to_string(directory.path().join(".segments/lab")).unwrap();
        assert_eq!(segment, "podman1\n10.89.0.0/24\ninternal\n");
        let (networks, problems) = directory.read().unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert!(networks[0].internal);
        assert_eq!(networks[0].subnets, subnets());
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_server_inside_the_network_is_refused() {
        let directory = folder("inside");
        directory.add(&lab("lab"), entry("ab12", 2, &["web"])).unwrap();
        let inside: Vec<IpAddr> = vec!["10.89.0.9".parse().unwrap()];
        let refused = directory.set_servers("lab", &inside).unwrap_err();
        assert!(refused.to_string().contains("10.89.0.9 is on the network lab"), "{refused}");
        assert!(directory.read().unwrap().0[0].servers.is_empty());
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_file_is_written_as_aardvark_dns_reads_it() {
        let directory = folder("format");
        let both = Entry {
            id: "ab12".into(),
            v4: vec!["10.89.0.2".parse().unwrap()],
            v6: vec!["fd00:89::2".parse().unwrap()],
            names: vec!["web".into(), "frontend".into()],
            servers: vec!["9.9.9.9".parse().unwrap()],
        };
        let servers: Vec<IpAddr> = vec!["1.1.1.1".parse().unwrap(), "8.8.8.8".parse().unwrap()];
        let both_gateways: Vec<IpAddr> =
            vec!["10.89.0.1".parse().unwrap(), "fd00:89::1".parse().unwrap()];
        let both_subnets: Vec<String> = vec!["10.89.0.0/24".into(), "fd00:89::/64".into()];
        let network = made("lab", &both_subnets, &both_gateways, &servers);
        directory.add(&network, both).unwrap();
        directory.add(&network, entry("cd34", 3, &["db"])).unwrap();
        let text = fs::read_to_string(directory.path().join("lab")).unwrap();
        assert_eq!(
            text,
            "10.89.0.1,fd00:89::1 1.1.1.1,8.8.8.8\n\
             ab12 10.89.0.2 fd00:89::2 web,frontend 9.9.9.9\n\
             cd34 10.89.0.3  db\n"
        );
        // The segment and its prefixes are no line of the file.
        let segment = fs::read_to_string(directory.path().join(".segments/lab")).unwrap();
        assert_eq!(segment, "podman1\n10.89.0.0/24\nfd00:89::/64\n");
        let (networks, problems) = directory.read().unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(networks.len(), 1);
        assert_eq!(networks[0].segment, "podman1");
        assert_eq!(networks[0].subnets, both_subnets);
        assert_eq!(networks[0].gateways, both_gateways);
        assert_eq!(networks[0].servers, servers);
        assert_eq!(networks[0].entries[1].v4, ["10.89.0.3".parse::<Ipv4Addr>().unwrap()]);
        assert!(networks[0].entries[1].v6.is_empty());
        assert_eq!(networks[0].render(), text);
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_container_added_again_replaces_its_line() {
        let directory = folder("replace");
        directory.add(&lab("lab"), entry("ab12", 2, &["web"])).unwrap();
        directory.add(&lab("lab"), entry("ab12", 5, &["web", "site"])).unwrap();
        let (networks, _) = directory.read().unwrap();
        assert_eq!(networks[0].entries.len(), 1);
        assert_eq!(networks[0].entries[0].names, ["web", "site"]);
        assert_eq!(networks[0].entries[0].v4, ["10.89.0.5".parse::<Ipv4Addr>().unwrap()]);
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn the_last_container_takes_the_file_and_its_segment_with_it() {
        let directory = folder("remove");
        directory.add(&lab("lab"), entry("ab12", 2, &["web"])).unwrap();
        directory.add(&lab("lab"), entry("cd34", 3, &["db"])).unwrap();
        directory.remove("lab", "AB12").unwrap();
        let (networks, _) = directory.read().unwrap();
        assert_eq!(networks[0].entries.len(), 1);
        assert_eq!(networks[0].entries[0].id, "cd34");
        directory.remove("lab", "cd34").unwrap();
        assert!(!directory.path().join("lab").exists());
        assert!(!directory.path().join(".segments/lab").exists());
        // What is not there is not a failure.
        directory.remove("lab", "cd34").unwrap();
        directory.remove("other", "x").unwrap();
        assert!(directory.read().unwrap().0.is_empty());
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn the_servers_of_a_network_are_changed_in_its_first_line() {
        let directory = folder("servers");
        assert!(!directory.set_servers("lab", &[]).unwrap());
        directory.add(&lab("lab"), entry("ab12", 2, &["web"])).unwrap();
        let dns: Vec<IpAddr> = vec!["9.9.9.9".parse().unwrap()];
        assert!(directory.set_servers("lab", &dns).unwrap());
        let text = fs::read_to_string(directory.path().join("lab")).unwrap();
        assert_eq!(text, "10.89.0.1 9.9.9.9\nab12 10.89.0.2  web\n");
        assert!(directory.set_servers("lab", &[]).unwrap());
        let text = fs::read_to_string(directory.path().join("lab")).unwrap();
        assert_eq!(text, "10.89.0.1\nab12 10.89.0.2  web\n");
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_file_that_is_wrong_is_told_and_the_others_are_read() {
        let directory = folder("wrong");
        directory.add(&lab("good"), entry("ab12", 2, &["web"])).unwrap();
        fs::write(directory.path().join("bad"), "10.0.0.1\nonly three columns\n").unwrap();
        fs::write(directory.path().join(SEGMENTS).join("bad"), "podman2\n10.0.0.0/24\n").unwrap();
        fs::write(directory.path().join("nosegment"), "10.0.0.1\nab 10.0.0.2  x\n").unwrap();
        fs::write(directory.path().join("aardvark.pid"), "12").unwrap();
        let (networks, problems) = directory.read().unwrap();
        assert_eq!(networks.len(), 1);
        assert_eq!(networks[0].name, "good");
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems.iter().any(|p| {
            p.network == "bad" && p.why.contains("bad") && p.why.contains("fewer than the four")
        }));
        assert!(problems.iter().any(|p| p.network == "nosegment" && p.why.contains(".segments")));
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn names_and_ids_that_a_line_could_not_hold_are_not_safe() {
        for good in ["web", "a.b-c_d", "ab12"] {
            assert!(is_safe(good), "{good}");
        }
        for bad in ["", "a b", "a,b", "a\nb"] {
            assert!(!is_safe(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_line_in_aardvarks_own_example_is_read() {
        let segment = "podman0\n10.88.0.0/16\n";
        let network =
            Network::parse("podman", segment, "10.88.0.1\nAB12CD 10.88.0.2  Web,Alias\n").unwrap();
        assert_eq!(network.entries[0].id, "ab12cd");
        assert_eq!(network.entries[0].names, ["web", "alias"]);
        assert!(Network::parse("x", segment, "").is_err());
        assert!(Network::parse("x", segment, "not-an-address\n").is_err());
        assert!(Network::parse("x", segment, "10.0.0.1\nab 10.0.0 1 x\n").is_err());
    }

    #[test]
    fn a_file_whose_gateways_are_not_the_first_hosts_of_its_prefixes_is_refused() {
        let segment = "podman1\n10.89.1.0/24\nfd00:89::/64\n";
        // The gateways may come in either order.
        let text = "fd00:89::1,10.89.1.1\nab12 10.89.1.2  web\n";
        let network = Network::parse("lab", segment, text).unwrap();
        assert_eq!(network.subnets, ["10.89.1.0/24", "fd00:89::/64"]);
        let prefixes = network.prefixes().unwrap();
        assert_eq!(prefixes.v4, [10, 89, 1, 0, 24]);
        assert_eq!(prefixes.v6.len(), 17);
        for (gateways, why) in [
            ("10.89.1.9\n", "not the first hosts of the prefixes 10.89.1.0/24,fd00:89::/64"),
            ("10.89.1.1\n", "its gateways 10.89.1.1 are not"),
            ("10.89.2.1,fd00:89::1\n", "of its segment podman1"),
        ] {
            let refused =
                Network::parse("lab", segment, &format!("{gateways}ab12 10.89.1.2  web\n"))
                    .unwrap_err();
            assert!(refused.contains(why), "{gateways}: {refused}");
        }
        // A prefix a segment cannot have, and a file in .segments with no
        // segment on its first line.
        assert!(Network::parse("lab", "podman1\n10.89.1.0/31\n", "10.89.1.1\n").is_err());
        assert!(Network::parse("lab", "\n", "10.89.1.1\n").unwrap_err().contains("is empty"));
    }

    #[test]
    fn a_network_name_that_could_be_a_path_is_never_taken_to_a_file() {
        for good in ["lab", "podman-1", "a.b_c", "0net"] {
            assert_eq!(check_network_name(good), Ok(()), "{good}");
        }
        for bad in ["", ".hidden", "../x", "a/b", "-lab", "a b", "a\nb"] {
            assert!(check_network_name(bad).is_err(), "{bad:?}");
        }
        let directory = folder("names");
        let both = |name: &str| {
            [
                directory.add(&lab(name), entry("ab12", 2, &["web"])),
                directory.remove(name, "ab12"),
                directory.set_servers(name, &[]).map(drop),
            ]
        };
        for name in ["../escape", ".segments", ""] {
            for result in both(name) {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput, "{name:?}");
            }
        }
        assert!(!directory.path().parent().unwrap().join("escape").exists());
        assert!(
            fs::read_dir(directory.path()).map_or(true, |mut entries| entries.next().is_none())
        );
        fs::remove_dir_all(directory.path()).ok();
    }

    #[test]
    fn a_file_that_is_being_written_is_not_read_as_a_network() {
        let directory = folder("partial");
        directory.add(&lab("lab"), entry("ab12", 2, &["web"])).unwrap();
        // What a writer that was killed leaves: the name of a write in
        // progress, which starts with a dot, with half a file in it.
        fs::write(directory.path().join(".4242.lab"), "10.89.0.1\nab12 10.89").unwrap();
        fs::write(directory.path().join(".reload-4242"), "lab").unwrap();
        let (networks, problems) = directory.read().unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(networks.len(), 1);
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_request_is_answered_after_it_is_made_and_gone_once_it_is() {
        let directory = folder("requests");
        fs::create_dir_all(directory.path()).unwrap();
        assert_eq!(directory.take_answer().unwrap(), None);
        directory.request("lab").unwrap();
        let id = std::process::id();
        assert_eq!(directory.requests().unwrap(), [Request { pid: id, network: "lab".into() }]);
        // Neither the request nor its answer is a network.
        assert!(directory.read().unwrap().0.is_empty());
        directory.answer(&directory.requests().unwrap()[0], "network lab is not served").unwrap();
        assert!(directory.requests().unwrap().is_empty());
        assert_eq!(directory.take_answer().unwrap().as_deref(), Some("network lab is not served"));
        // An answer is taken once.
        assert_eq!(directory.take_answer().unwrap(), None);
        // A request made again forgets the answer to the last one.
        directory.request("lab").unwrap();
        directory.answer(&directory.requests().unwrap()[0], "old").unwrap();
        directory.request("lab").unwrap();
        assert_eq!(directory.take_answer().unwrap(), None);
        directory.withdraw().unwrap();
        assert!(directory.requests().unwrap().is_empty());
        fs::remove_dir_all(directory.path()).unwrap();
    }
}
