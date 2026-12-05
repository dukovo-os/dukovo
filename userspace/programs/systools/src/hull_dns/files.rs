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
//! refuses the file for one that has fewer than four columns, so the
//! name of the segment that serves the network is not a line of the file.
//! It is the one line of a file of the same name in `.segments`: aardvark
//! reads a folder as a file that fails and passes it over, and no network
//! has a name that starts with a dot.
//!
//! Every change is made with the lock `.lock` held, and a file is written
//! whole to a name of its own and renamed, so that the name server, which
//! reads without the lock, never sees half of one.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use sysapi::fs::{Lock, lock};

/// The file that holds the name server's process number, which
/// aardvark-dns leaves out of the networks too.
pub const PID_FILE: &str = "aardvark.pid";
/// The lock every change is made under.
const LOCK_FILE: &str = ".lock";
/// The folder of the files that name each network's segment.
const SEGMENTS: &str = ".segments";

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
    /// The servers it asks for names the network does not hold, which the
    /// network's own, and the machine's resolver, come after.
    pub servers: Vec<IpAddr>,
}

/// A network's file, and the segment that serves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// The network's name, which the file is named for.
    pub name: String,
    /// The segment that the name server takes its place on.
    pub segment: String,
    /// The gateway addresses the questions come to.
    pub gateways: Vec<IpAddr>,
    /// The servers questions about other names go to.
    pub servers: Vec<IpAddr>,
    /// The containers on it.
    pub entries: Vec<Entry>,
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

    /// The network `name` that the file's `text` holds, served on
    /// `segment`.
    ///
    /// # Errors
    ///
    /// The line that is none, and why.
    pub fn parse(name: &str, segment: &str, text: &str) -> Result<Network, String> {
        let mut lines = text.split('\n').filter(|line| !line.is_empty());
        let first = lines.next().ok_or("it is empty: its first line is the gateways")?;
        let mut columns = first.split(' ');
        let gateways = addresses(columns.next().unwrap_or_default(), "gateway address")?;
        let servers = columns
            .next()
            .filter(|text| !text.is_empty())
            .map_or(Ok(Vec::new()), |text| addresses(text, "server address"))?;
        let entries = lines.map(Entry::parse).collect::<Result<_, _>>()?;
        Ok(Network { name: name.into(), segment: segment.into(), gateways, servers, entries })
    }
}

/// The folder of the files.
#[derive(Debug, Clone)]
pub struct Directory {
    path: PathBuf,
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
    pub fn read(&self) -> io::Result<(Vec<Network>, Vec<String>)> {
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
                Err(error) => {
                    problems.push(format!("{}: {error}", self.path.join(&name).display()));
                }
            }
        }
        Ok((networks, problems))
    }

    fn read_network(&self, name: &str) -> io::Result<Network> {
        let text = fs::read_to_string(self.path.join(name))?;
        let segment = fs::read_to_string(self.path.join(SEGMENTS).join(name))
            .map_err(|error| {
                io::Error::other(format!("it names no segment in {SEGMENTS}: {error}"))
            })?
            .trim_end()
            .to_string();
        Network::parse(name, &segment, &text).map_err(io::Error::other)
    }

    /// Takes the lock that every change is made under, until the guard
    /// is dropped.
    fn locked(&self) -> io::Result<File> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.path)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.path.join(LOCK_FILE))?;
        lock(&file, Lock::Exclusive, true)?;
        Ok(file)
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
            // take its place.
            let _ = fs::remove_file(&temp);
        })
    }

    /// Puts `entry` on the network `name`, made with `gateways`, `servers`
    /// and `segment` if no container is on it, in place of the line of the
    /// container with its ID if there is one.
    ///
    /// # Errors
    ///
    /// What the lock, the folder or the files fail with.
    pub fn add(
        &self,
        name: &str,
        segment: &str,
        gateways: &[IpAddr],
        servers: &[IpAddr],
        entry: Entry,
    ) -> io::Result<()> {
        let _lock = self.locked()?;
        let mut network = match self.read_network(name) {
            Ok(network) => network,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Network {
                name: name.into(),
                segment: segment.into(),
                gateways: gateways.to_vec(),
                servers: servers.to_vec(),
                entries: Vec::new(),
            },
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
    /// What the lock, the folder or the files fail with.
    pub fn remove(&self, name: &str, id: &str) -> io::Result<()> {
        let _lock = self.locked()?;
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
    /// What the lock, the folder or the files fail with.
    pub fn set_servers(&self, name: &str, servers: &[IpAddr]) -> io::Result<bool> {
        let _lock = self.locked()?;
        let mut network = match self.read_network(name) {
            Ok(network) => network,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        network.servers = servers.to_vec();
        self.put(&network)?;
        Ok(true)
    }

    /// Writes the network's file and the file of its segment.
    fn put(&self, network: &Network) -> io::Result<()> {
        let segments = self.path.join(SEGMENTS);
        DirBuilder::new().recursive(true).mode(0o700).create(&segments)?;
        self.write(&segments.join(&network.name), &format!("{}\n", network.segment))?;
        self.write(&self.path.join(&network.name), &network.render())
    }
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
        directory.add("lab", "podman1", &both_gateways, &servers, both).unwrap();
        directory
            .add("lab", "podman1", &both_gateways, &servers, entry("cd34", 3, &["db"]))
            .unwrap();
        let text = fs::read_to_string(directory.path().join("lab")).unwrap();
        assert_eq!(
            text,
            "10.89.0.1,fd00:89::1 1.1.1.1,8.8.8.8\n\
             ab12 10.89.0.2 fd00:89::2 web,frontend 9.9.9.9\n\
             cd34 10.89.0.3  db\n"
        );
        // The segment is no line of the file.
        let segment = fs::read_to_string(directory.path().join(".segments/lab")).unwrap();
        assert_eq!(segment, "podman1\n");
        let (networks, problems) = directory.read().unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(networks.len(), 1);
        assert_eq!(networks[0].segment, "podman1");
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
        directory.add("lab", "podman1", &gateways(), &[], entry("ab12", 2, &["web"])).unwrap();
        directory
            .add("lab", "podman1", &gateways(), &[], entry("ab12", 5, &["web", "site"]))
            .unwrap();
        let (networks, _) = directory.read().unwrap();
        assert_eq!(networks[0].entries.len(), 1);
        assert_eq!(networks[0].entries[0].names, ["web", "site"]);
        assert_eq!(networks[0].entries[0].v4, ["10.89.0.5".parse::<Ipv4Addr>().unwrap()]);
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn the_last_container_takes_the_file_and_its_segment_with_it() {
        let directory = folder("remove");
        directory.add("lab", "podman1", &gateways(), &[], entry("ab12", 2, &["web"])).unwrap();
        directory.add("lab", "podman1", &gateways(), &[], entry("cd34", 3, &["db"])).unwrap();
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
        directory.add("lab", "podman1", &gateways(), &[], entry("ab12", 2, &["web"])).unwrap();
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
        directory.add("good", "podman1", &gateways(), &[], entry("ab12", 2, &["web"])).unwrap();
        fs::write(directory.path().join("bad"), "10.0.0.1\nonly three columns\n").unwrap();
        fs::write(directory.path().join(SEGMENTS).join("bad"), "podman2\n").unwrap();
        fs::write(directory.path().join("nosegment"), "10.0.0.1\nab 10.0.0.2  x\n").unwrap();
        fs::write(directory.path().join("aardvark.pid"), "12").unwrap();
        let (networks, problems) = directory.read().unwrap();
        assert_eq!(networks.len(), 1);
        assert_eq!(networks[0].name, "good");
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("bad") && p.contains("fewer than the four")));
        assert!(problems.iter().any(|p| p.contains("nosegment") && p.contains(".segments")));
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
        let network =
            Network::parse("podman", "podman0", "10.88.0.1\nAB12CD 10.88.0.2  Web,Alias\n")
                .unwrap();
        assert_eq!(network.entries[0].id, "ab12cd");
        assert_eq!(network.entries[0].names, ["web", "alias"]);
        assert!(Network::parse("x", "y", "").is_err());
        assert!(Network::parse("x", "y", "not-an-address\n").is_err());
        assert!(Network::parse("x", "y", "10.0.0.1\nab 10.0.0 1 x\n").is_err());
    }
}
