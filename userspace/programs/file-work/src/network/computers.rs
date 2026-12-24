// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The computers of the network that share files, from what discoverd(8)
//! tells whoever watches it.
//!
//! discoverd tells of services, by the names of their computers, and of
//! Windows computers, by their addresses. One computer is one row here,
//! whatever it offers and by whichever way it was found.

use std::collections::BTreeMap;
use std::net::IpAddr;

use super::Kind;

/// What to write to discoverd's socket: the services with files, each time
/// one comes, changes or goes, for as long as the connection stays open.
pub const WATCH: &str = "watch _smb._tcp _nfs._tcp _sftp-ssh._tcp\n";

/// The most rows, and lines behind them: the network decides how many
/// answer.
const LINES_MAX: usize = 2048;

/// A computer that shares files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Computer {
    /// Its name, as people know it.
    pub name: String,
    /// The name or address to reach it by, as an [`Address`] has it.
    ///
    /// [`Address`]: super::Address
    pub host: String,
    /// Where it said it is: its name may be one that only it answers to.
    pub at: Option<IpAddr>,
    /// Whether it said that it is a Windows computer.
    pub is_windows: bool,
    /// What it offers, and at which port if that is not the usual one.
    pub offers: Vec<(Kind, Option<u16>)>,
}

/// What a line is about: a service's type and name, or a device's endpoint.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Service(Kind, String),
    Device(String),
}

/// The computers found so far.
#[derive(Clone, Debug, Default)]
pub struct Computers {
    found: BTreeMap<Key, Computer>,
}

fn kind_of(service: &str) -> Option<Kind> {
    match service {
        "_smb._tcp" => Some(Kind::Smb),
        "_nfs._tcp" => Some(Kind::Nfs),
        "_sftp-ssh._tcp" => Some(Kind::Sftp),
        _ => None,
    }
}

/// Text from the network as a person may see it: one line, and not long.
fn shown(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(80).collect::<String>().trim().to_owned()
}

/// A computer's host name, of which `.local` goes without saying.
fn host_of(host: &str) -> Option<String> {
    let host = host.trim_end_matches('.').to_lowercase();
    let host = host.strip_suffix(".local").unwrap_or(&host);
    super::address::read_host(host)
}

impl Computers {
    /// Takes one of discoverd's lines, and says whether it changed anything.
    pub fn read(&mut self, line: &str) -> bool {
        let mut fields = line.trim_end_matches(['\r', '\n']).split('\t');
        let mut field = || fields.next().unwrap_or("");
        match field() {
            "service" => {
                let (name, kind, host, port, at) = (field(), field(), field(), field(), field());
                let Some(kind) = kind_of(kind) else { return false };
                let (Some(host), Ok(port)) = (host_of(host), port.parse::<u16>()) else {
                    return false;
                };
                let port = (port != kind.port()).then_some(port);
                let at = at.split(',').find_map(|address| address.parse().ok());
                let key = Key::Service(kind, name.to_owned());
                let name = Some(shown(name)).filter(|name| !name.is_empty());
                let name = name.unwrap_or_else(|| host.clone());
                let offers = vec![(kind, port)];
                self.put(key, Computer { name, host, at, is_windows: false, offers })
            }
            "device" => {
                let (endpoint, types, from, _, name) =
                    (field(), field(), field(), field(), field());
                let is_computer = types.split(' ').any(|of| of == "pub:Computer");
                let Ok(at) = from.parse::<IpAddr>() else { return false };
                if !is_computer || endpoint.is_empty() {
                    return false;
                }
                // Before it said its name it is known by its address.
                let host = host_of(name).unwrap_or_else(|| at.to_string());
                let name = Some(shown(name)).filter(|name| !name.is_empty());
                let name = name.unwrap_or_else(|| host.clone());
                let offers = vec![(Kind::Smb, None)];
                let computer = Computer { name, host, at: Some(at), is_windows: true, offers };
                self.put(Key::Device(endpoint.to_owned()), computer)
            }
            "gone" => {
                let key = match field() {
                    "service" => {
                        let name = field().to_owned();
                        kind_of(field()).map(|kind| Key::Service(kind, name))
                    }
                    "device" => Some(Key::Device(field().to_owned())),
                    _ => None,
                };
                key.is_some_and(|key| self.found.remove(&key).is_some())
            }
            _ => false,
        }
    }

    fn put(&mut self, key: Key, computer: Computer) -> bool {
        if self.found.len() >= LINES_MAX && !self.found.contains_key(&key) {
            return false;
        }
        self.found.insert(key, computer.clone()) != Some(computer)
    }

    /// The computers, by name, without the one named `own`, which is this
    /// one.
    #[must_use]
    pub fn all(&self, own: &str) -> Vec<Computer> {
        let own = own.to_lowercase();
        let mut all: Vec<Computer> = Vec::new();
        for found in self.found.values().filter(|found| found.host != own) {
            let is_same = |other: &&mut Computer| {
                other.host == found.host || (found.is_windows && other.at == found.at)
            };
            let Some(there) = all.iter_mut().find(is_same) else {
                all.push(found.clone());
                continue;
            };
            there.is_windows |= found.is_windows;
            there.at = there.at.or(found.at);
            for offer in &found.offers {
                if !there.offers.iter().any(|(kind, _)| *kind == offer.0) {
                    there.offers.push(*offer);
                }
            }
        }
        all.iter_mut().for_each(|computer| computer.offers.sort_unstable());
        all.sort_by_cached_key(|computer| (computer.name.to_lowercase(), computer.host.clone()));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::{Computers, Kind};

    fn rows(computers: &Computers) -> Vec<String> {
        let all = computers.all("desk");
        let row = |computer: &super::Computer| {
            let offers: Vec<&str> = computer.offers.iter().map(|(kind, _)| kind.scheme()).collect();
            format!("{} {} {}", computer.name, computer.host, offers.join("+"))
        };
        all.iter().map(row).collect()
    }

    #[test]
    fn a_computer_is_one_row_whatever_it_offers() {
        let mut computers = Computers::default();
        for line in [
            "service\tnas\t_smb._tcp\tnas.local\t445\t10.0.0.7,fd00::7\t",
            "service\tnas\t_nfs._tcp\tNAS.local.\t2049\t10.0.0.7\t",
            "service\tstudio\t_sftp-ssh._tcp\tstudio.local\t2222\t10.0.0.8\t",
            "service\tdesk\t_smb._tcp\tdesk.local\t445\t10.0.0.2\t",
            "device\turn:1\twsdp:Device pub:Computer\t10.0.0.9\thttp://10.0.0.9:5357/x\tDANA-PC",
            "device\turn:2\twsdp:Device wprt:PrintDeviceType\t10.0.0.10\t\t",
        ] {
            computers.read(line);
        }
        assert_eq!(
            rows(&computers),
            ["DANA-PC dana-pc smb", "nas nas smb+nfs", "studio studio sftp"]
        );
        let all = computers.all("desk");
        assert!(all[0].is_windows && !all[1].is_windows);
        assert_eq!(all[1].at, Some("10.0.0.7".parse().unwrap()));
        assert_eq!(all[2].offers, [(Kind::Sftp, Some(2222))]);
    }

    #[test]
    fn what_leaves_is_gone_and_what_says_the_same_changes_nothing() {
        let mut computers = Computers::default();
        let line = "service\tnas\t_smb._tcp\tnas.local\t445\t10.0.0.7\t\n";
        assert!(computers.read(line));
        assert!(!computers.read(line));
        assert!(computers.read("service\tnas\t_smb._tcp\tnas.local\t446\t10.0.0.7\t"));
        assert!(!computers.read("gone\tservice\tnas\t_nfs._tcp"));
        assert!(computers.read("gone\tservice\tnas\t_smb._tcp"));
        assert!(computers.all("desk").is_empty());
    }

    #[test]
    fn a_windows_computer_goes_by_its_address_until_it_says_its_name() {
        let mut computers = Computers::default();
        let device = "device\turn:1\tpub:Computer\t10.0.0.9\t\t";
        computers.read(device);
        assert_eq!(rows(&computers), ["10.0.0.9 10.0.0.9 smb"]);
        computers.read(&format!("{device}DANA-PC"));
        assert_eq!(rows(&computers), ["DANA-PC dana-pc smb"]);
        // It says so by multicast DNS as well.
        computers.read("service\tDana\t_smb._tcp\tdana-pc.local\t445\t10.0.0.9\t");
        assert_eq!(rows(&computers), ["Dana dana-pc smb"]);
    }

    #[test]
    fn what_makes_no_sense_is_passed_over() {
        let mut computers = Computers::default();
        for line in [
            "",
            "service",
            "service\tnas\t_ipp._tcp\tnas.local\t631\t\t",
            "gone\tx\ty",
            "service\tnas\t_smb._tcp\t../nas\t445\t\t",
            "service\tnas\t_smb._tcp\tnas\t0x1\t\t",
            "device\t\tpub:Computer\t10.0.0.9\t\t",
            "device\turn:1\tpub:Computer\tnowhere\t\t",
        ] {
            assert!(!computers.read(line), "{line:?}");
        }
        computers.read("service\t\u{7}\t_smb._tcp\tnas\t445\t\t");
        assert_eq!(rows(&computers), ["nas nas smb"]);
    }
}
