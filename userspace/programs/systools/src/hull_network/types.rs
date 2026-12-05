// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The JSON `hull-network` reads from Podman and writes back, and the
//! prefix type its subnets are.
//!
//! Each type follows the Go type Podman marshals or unmarshals, and
//! netavark 2.1.0's Rust type of the same name, field by field; the tests
//! in `tests.rs` name the file and the type each fixture comes from. A
//! field that Podman leaves out when it is empty (`omitempty`) is
//! optional here, and a list or a map Podman writes as `null` when it has
//! none reads as empty. Fields a type does not name are ignored on input,
//! as Podman's own decoder of netavark's answer ignores them, except in
//! the error answer, which has the one field `error`.

use std::collections::BTreeMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

/// A network address with the length of its prefix, `ADDRESS/LENGTH`: Go's
/// `types.IPNet`, which keeps the address as it was given (a host's, in a
/// container's `ipnet`), and netavark's `IpNet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    /// The address, as given.
    pub address: IpAddr,
    /// The length of the prefix in bits.
    pub length: u8,
}

impl Cidr {
    /// The most bits an address of this family has.
    fn bits(&self) -> u8 {
        if self.address.is_ipv4() { 32 } else { 128 }
    }

    /// The address with the bits after the prefix cleared.
    #[must_use]
    pub fn network(&self) -> IpAddr {
        match self.address {
            IpAddr::V4(address) => {
                let mask = u32::MAX.checked_shl(32 - u32::from(self.length)).unwrap_or(0);
                IpAddr::V4(Ipv4Addr::from(u32::from(address) & mask))
            }
            IpAddr::V6(address) => {
                let mask = u128::MAX.checked_shl(128 - u32::from(self.length)).unwrap_or(0);
                IpAddr::V6(Ipv6Addr::from(u128::from(address) & mask))
            }
        }
    }

    /// Whether `address` is in the prefix.
    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        address.is_ipv4() == self.address.is_ipv4()
            && Cidr { address, length: self.length }.network() == self.network()
    }

    /// Whether the two prefixes share an address: one holds the other's
    /// network address.
    #[must_use]
    pub fn overlaps(&self, other: &Cidr) -> bool {
        self.address.is_ipv4() == other.address.is_ipv4()
            && (self.contains(other.network()) || other.contains(self.network()))
    }

    /// The first host of the prefix, the network address plus one: the
    /// gateway of a segment.
    #[must_use]
    pub fn first_host(&self) -> Option<IpAddr> {
        if self.length >= self.bits() {
            return None;
        }
        Some(match self.network() {
            IpAddr::V4(address) => IpAddr::V4(Ipv4Addr::from(u32::from(address).wrapping_add(1))),
            IpAddr::V6(address) => IpAddr::V6(Ipv6Addr::from(u128::from(address).wrapping_add(1))),
        })
    }
}

impl FromStr for Cidr {
    type Err = String;

    fn from_str(text: &str) -> Result<Cidr, String> {
        let wrong = || format!("'{text}' is not an address and a prefix length, as 10.89.0.0/24");
        let (address, length) = text.split_once('/').ok_or_else(wrong)?;
        let address: IpAddr = address.parse().map_err(|_| wrong())?;
        let length: u8 = length.parse().map_err(|_| wrong())?;
        let cidr = Cidr { address, length };
        if length > cidr.bits() {
            return Err(wrong());
        }
        Ok(cidr)
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}/{}", self.address, self.length)
    }
}

impl Serialize for Cidr {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Cidr {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Cidr, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(de::Error::custom)
    }
}

/// A list Go writes as `null` when it is nil.
fn list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

/// A map Go writes as `null` when it is nil.
fn map<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error> {
    Ok(Option::<BTreeMap<String, String>>::deserialize(deserializer)?.unwrap_or_default())
}

fn is_empty<T>(list: &[T]) -> bool {
    list.is_empty()
}

fn no_options(map: &BTreeMap<String, String>) -> bool {
    map.is_empty()
}

/// A network, as `create` is given it and answers it, and as Podman keeps
/// it and hands it back in `network_info`: Go's `types.Network`
/// (`libnetwork/types/network.go`) and netavark's `network::types::Network`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Network {
    /// Its name.
    pub name: String,
    /// Its ID: 64 hexadecimal digits.
    #[serde(default)]
    pub id: String,
    /// The driver: `bridge`.
    #[serde(default)]
    pub driver: String,
    /// The segment's name, which Go calls the interface on the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_interface: Option<String>,
    /// When it was made, RFC 3339: Go's `time.Time`, which is always
    /// written.
    #[serde(default)]
    pub created: Option<String>,
    /// Its subnets.
    #[serde(default, deserialize_with = "list", skip_serializing_if = "is_empty")]
    pub subnets: Vec<Subnet>,
    /// Its routes: none are available.
    #[serde(default, deserialize_with = "list", skip_serializing_if = "is_empty")]
    pub routes: Vec<Route>,
    /// Whether it has an IPv6 subnet.
    #[serde(default)]
    pub ipv6_enabled: bool,
    /// Whether it has no way out: not available.
    #[serde(default)]
    pub internal: bool,
    /// Whether its containers' names are answered.
    #[serde(default)]
    pub dns_enabled: bool,
    /// The servers questions about other names go to.
    #[serde(default, deserialize_with = "list", skip_serializing_if = "is_empty")]
    pub network_dns_servers: Vec<IpAddr>,
    /// Labels Podman keeps.
    #[serde(default, deserialize_with = "map", skip_serializing_if = "no_options")]
    pub labels: BTreeMap<String, String>,
    /// Driver options: only the bridge's name is taken.
    #[serde(default, deserialize_with = "map", skip_serializing_if = "no_options")]
    pub options: BTreeMap<String, String>,
    /// Options of the address assignment: `driver` is `host-local`.
    #[serde(default, deserialize_with = "map", skip_serializing_if = "no_options")]
    pub ipam_options: BTreeMap<String, String>,
}

/// One subnet of a network: Go's `types.Subnet`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subnet {
    /// The prefix.
    pub subnet: Cidr,
    /// The gateway: the first host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<IpAddr>,
    /// The range Podman leases addresses from, which it keeps to itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_range: Option<LeaseRange>,
}

/// Go's `types.LeaseRange`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaseRange {
    /// The first address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_ip: Option<String>,
    /// The last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ip: Option<String>,
}

/// Go's `types.Route`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Route {
    /// Where it goes.
    pub destination: Cidr,
    /// Through whom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<IpAddr>,
    /// Its metric.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<u32>,
    /// `unicast`, `blackhole`, `unreachable` or `prohibit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_type: Option<String>,
}

/// What `create` reads on its standard input: the `CreateConfigOptions`
/// that `libnetwork/netavark/config.go` builds inside `networkCreate`, and
/// netavark's `NetworkCreateConfig`.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateConfig {
    /// The network to make, as far as it is filled in.
    pub network: Network,
    /// What is taken already.
    pub used: Used,
    /// How to choose what is left out.
    pub options: CreateOptions,
}

/// The `Used` struct of `networkCreate`: names and prefixes not to take.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Used {
    /// The interface names of the bridge networks.
    #[serde(default, deserialize_with = "list")]
    pub interfaces: Vec<String>,
    /// The networks' names, each with its ID.
    #[serde(default, deserialize_with = "map")]
    pub names: BTreeMap<String, String>,
    /// The subnets of the networks and of the machine.
    #[serde(default, deserialize_with = "list")]
    pub subnets: Vec<Cidr>,
}

/// The `ConfigOpts` struct of `networkCreate`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CreateOptions {
    /// Where subnets are taken from.
    #[serde(default, deserialize_with = "list")]
    pub subnet_pools: Vec<Pool>,
    /// The name an interface starts with: `podman`.
    #[serde(default)]
    pub default_interface_name: Option<String>,
    /// Whether the subnets of `used` are not to be taken.
    #[serde(default)]
    pub check_used_subnets: bool,
}

/// Go's `config.SubnetPool`: a prefix cut into subnets of one size.
#[derive(Debug, Clone, Deserialize)]
pub struct Pool {
    /// The prefix.
    pub base: Cidr,
    /// The length of the subnets cut from it.
    pub size: u32,
}

/// What `setup` and `teardown` read: Go's `netavarkOptions`
/// (`libnetwork/netavark/run.go`), which holds `types.NetworkOptions` and
/// `network_info`, and netavark's `NetworkOptions`. Podman writes
/// `networks` as a list; netavark also reads a map of the names to the
/// per-network options, and so does this.
#[derive(Debug, Clone, Deserialize)]
pub struct Options {
    /// The container's ID.
    pub container_id: String,
    /// Its name.
    #[serde(default)]
    pub container_name: String,
    /// Its ports.
    #[serde(default, deserialize_with = "list")]
    pub port_mappings: Vec<PortMapping>,
    /// The networks and what the container asks of each.
    #[serde(deserialize_with = "named_options")]
    pub networks: Vec<Named>,
    /// The servers the container asks about other names.
    #[serde(default, deserialize_with = "list")]
    pub dns_servers: Vec<IpAddr>,
    /// The networks as Podman keeps them, by name.
    #[serde(default)]
    pub network_info: BTreeMap<String, Network>,
}

/// Go's `types.NamedPerNetworkOptions`: the name, and the options.
#[derive(Debug, Clone, Deserialize)]
pub struct Named {
    /// The network's name.
    pub name: String,
    /// What the container asks of it.
    #[serde(flatten)]
    pub options: PerNetwork,
}

/// Go's `types.PerNetworkOptions`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PerNetwork {
    /// The addresses Podman's address assignment gave the container.
    #[serde(default, deserialize_with = "list")]
    pub static_ips: Vec<IpAddr>,
    /// Names the container is also known by on the network.
    #[serde(default, deserialize_with = "list")]
    pub aliases: Vec<String>,
    /// A fixed MAC address: refused.
    #[serde(default)]
    pub static_mac: Option<String>,
    /// The interface's name in the container.
    #[serde(default)]
    pub interface_name: String,
    /// Driver options: none are taken.
    #[serde(default, deserialize_with = "map")]
    pub options: BTreeMap<String, String>,
}

/// `networks` as a list of named options or a map of them.
fn named_options<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Named>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        List(Vec<Named>),
        Map(BTreeMap<String, PerNetwork>),
    }
    Ok(match Option::<Either>::deserialize(deserializer)? {
        None => Vec::new(),
        Some(Either::List(list)) => list,
        Some(Either::Map(map)) => {
            map.into_iter().map(|(name, options)| Named { name, options }).collect()
        }
    })
}

/// Go's `types.PortMapping`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PortMapping {
    /// The machine's address the port is on: empty for all of them.
    #[serde(default)]
    pub host_ip: String,
    /// The container's port.
    pub container_port: u16,
    /// The machine's port.
    pub host_port: u16,
    /// How many ports from these two, counting up: 0 is 1.
    #[serde(default)]
    pub range: u16,
    /// `tcp`, `udp`, or both with a comma; empty is `tcp`.
    #[serde(default)]
    pub protocol: String,
}

/// What `setup` writes for each network: Go's `types.StatusBlock`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    /// The container's interfaces, by their names.
    pub interfaces: BTreeMap<String, Interface>,
    /// The name servers for the container's resolv.conf.
    #[serde(skip_serializing_if = "is_empty")]
    pub dns_server_ips: Vec<IpAddr>,
    /// The search domains.
    #[serde(skip_serializing_if = "is_empty")]
    pub dns_search_domains: Vec<String>,
}

/// Go's `types.NetInterface`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Interface {
    /// Its addresses and their gateways.
    pub subnets: Vec<Address>,
    /// Its MAC address: Go reads a string, as 'aa:bb:cc:dd:ee:ff'.
    pub mac_address: String,
}

/// Go's `types.NetAddress`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Address {
    /// The container's address with the subnet's length.
    pub ipnet: Cidr,
    /// The gateway.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway: Option<IpAddr>,
}

/// What a failure writes on the standard output: `netavarkError` of
/// `libnetwork/netavark/exec.go`, whose one field is `error`.
#[derive(Debug, Serialize)]
pub struct Failure<'a> {
    /// The text, which Podman shows after `netavark: `.
    pub error: &'a str,
}
