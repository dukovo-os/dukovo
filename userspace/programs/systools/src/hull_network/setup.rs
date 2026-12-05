// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `setup`, `teardown` and `update`: a container's place on a network.
//!
//! Setup is each step below, and a step that fails takes the ones before
//! it back, the last first:
//!
//! 1. The options are checked, and nothing is touched.
//! 2. The container's network space is opened through its path
//!    (`namespace_of`), which must have no place on a segment yet.
//! 3. The space takes a place on the network's segment, at the addresses
//!    Podman's address assignment gave (`join_segment`).
//! 4. Each published port is published (`publish`).
//! 5. For a network with DNS: the container's line goes in the name
//!    server's file, and the name server is signalled or started.
//!
//! The kernel's calls are `Spaces`, which the real kernel and the tests'
//! fake both are, and the name server's files and process are [`Names`].

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};

use super::types::{Address, Cidr, Interface, Network, Options, PortMapping, Status};
use crate::hull::assemble::{
    Spaces, join_named, open_network_space, publish_ports, unpublish_ports,
};
use crate::hull::network::Prefixes;
use crate::hull::plan::{Protocol, Publish, check_segment};
use crate::hull_dns::files::{Entry, is_safe};

/// The search domain every name is also known by.
const SEARCH_DOMAIN: &str = "dns.podman";

/// The name server's files and process.
pub trait Names {
    /// Puts `entry` on `network`, which is served on `segment` at
    /// `gateways` and asks `servers` about other names, if it has no file.
    ///
    /// # Errors
    ///
    /// Why the file could not be written.
    fn add(
        &mut self,
        network: &str,
        segment: &str,
        gateways: &[IpAddr],
        servers: &[IpAddr],
        entry: Entry,
    ) -> Result<(), String>;

    /// Takes the container `id` off `network`.
    ///
    /// # Errors
    ///
    /// Why the file could not be changed.
    fn remove(&mut self, network: &str, id: &str) -> Result<(), String>;

    /// Makes `servers` the network's upstream servers: whether the
    /// network has a file.
    ///
    /// # Errors
    ///
    /// Why the file could not be changed.
    fn set_servers(&mut self, network: &str, servers: &[IpAddr]) -> Result<bool, String>;

    /// Has the name server read its files, and with `start`, starts it
    /// where none is running.
    ///
    /// # Errors
    ///
    /// Why it could not be signalled or started.
    fn refresh(&mut self, start: bool) -> Result<(), String>;
}

/// What a `setup` or `teardown` asks, once it is checked.
#[derive(Debug)]
struct Planned {
    network: String,
    segment: String,
    prefixes: Prefixes,
    /// The addresses Podman gave, as `join_segment` takes them.
    v4: Vec<u8>,
    v6: Vec<u8>,
    /// The addresses Podman gave, as addresses.
    wanted: Vec<IpAddr>,
    subnets: Vec<Cidr>,
    interface: String,
    ports: Vec<Publish>,
    names: Vec<String>,
    dns: bool,
    network_servers: Vec<IpAddr>,
    container_servers: Vec<IpAddr>,
    container: String,
}

impl Planned {
    /// The segment's gateways: the first host of each subnet.
    fn gateways(&self) -> Vec<IpAddr> {
        self.subnets.iter().filter_map(Cidr::first_host).collect()
    }
}

/// The prefix as `open_segment` takes it: the network address and the
/// length.
fn prefix_bytes(subnet: &Cidr) -> Vec<u8> {
    let mut bytes = match subnet.network() {
        IpAddr::V4(address) => address.octets().to_vec(),
        IpAddr::V6(address) => address.octets().to_vec(),
    };
    bytes.push(subnet.length);
    bytes
}

fn address_bytes(address: IpAddr) -> Vec<u8> {
    match address {
        IpAddr::V4(address) => address.octets().to_vec(),
        IpAddr::V6(address) => address.octets().to_vec(),
    }
}

/// The MAC address of a container's interface. A space has no link layer,
/// so there is no hardware address to take; Podman wants one to show, and
/// it is made from the IPv4 address as CNI makes it: `0a:58` and the
/// four bytes of the address. The first byte has the locally administered
/// bit and not the multicast one.
#[must_use]
pub fn mac_address(address: Ipv4Addr) -> String {
    let [a, b, c, d] = address.octets();
    format!("0a:58:{a:02x}:{b:02x}:{c:02x}:{d:02x}")
}

/// The ports of the container as one publication each. `host_ip` empty or
/// unspecified is all of the machine's addresses.
fn publications(mappings: &[PortMapping]) -> Result<Vec<Publish>, String> {
    let mut ports = Vec::new();
    for mapping in mappings {
        let address = match mapping.host_ip.as_str() {
            "" => None,
            text => match text.parse::<IpAddr>() {
                Ok(address) if address.is_unspecified() => None,
                Ok(address) => Some(address),
                Err(_) => return Err(format!("the port's host address '{text}' is no address")),
            },
        };
        let range = u32::from(mapping.range.max(1));
        if u32::from(mapping.host_port) + range > 65_536
            || u32::from(mapping.container_port) + range > 65_536
        {
            return Err(format!(
                "the ports {}+{range} and {}+{range} go past 65535",
                mapping.host_port, mapping.container_port
            ));
        }
        if mapping.host_port == 0 || mapping.container_port == 0 {
            return Err("a port mapping with no port is not available: Podman chooses the \
                        machine's port before it asks for the network"
                .into());
        }
        let protocols = if mapping.protocol.is_empty() { "tcp" } else { mapping.protocol.as_str() };
        for protocol in protocols.split(',') {
            let protocol = match protocol.trim() {
                "tcp" => Protocol::Tcp,
                "udp" => Protocol::Udp,
                other => {
                    return Err(format!(
                        "the protocol {other} of a port is not available: a network space \
                         publishes tcp and udp ports"
                    ));
                }
            };
            for offset in 0..range {
                // Both sums were kept under 65536 above.
                let host = mapping.host_port + u16::try_from(offset).unwrap_or(0);
                let container = mapping.container_port + u16::try_from(offset).unwrap_or(0);
                ports.push(Publish { host, container, protocol, address });
            }
        }
    }
    Ok(ports)
}

/// Checks `options` for the one network a container can be on, and says
/// what to do for it.
fn plan(options: &Options) -> Result<Planned, String> {
    let named = match options.networks.as_slice() {
        [] => return Err("must specify at least one network".into()),
        [one] => one,
        _ => {
            return Err("a container on two networks at once is not available: a network space \
                        has one place on a segment"
                .into());
        }
    };
    let info: &Network = options
        .network_info
        .get(&named.name)
        .ok_or_else(|| format!("network {} is not in the network info", named.name))?;
    if !(info.driver.is_empty() || info.driver == "bridge") {
        return Err(format!(
            "the network {} has the driver {}, and only bridge networks are available",
            named.name, info.driver
        ));
    }
    let own = &named.options;
    if own.static_mac.as_deref().is_some_and(|mac| !mac.is_empty()) {
        return Err("a fixed MAC address is not available: a network space has no link layer, \
                    and the address shown is made from the container's IPv4 address"
            .into());
    }
    if let Some(option) = own.options.keys().next() {
        return Err(format!(
            "the network option {option} is not available: a network on Dukovo is a segment of \
             the kernel's"
        ));
    }
    if own.interface_name.is_empty() {
        return Err(format!("interface name on network {} is empty", named.name));
    }
    let segment = info
        .network_interface
        .clone()
        .ok_or_else(|| format!("network {} has no interface name", named.name))?;
    check_segment(&segment)
        .map_err(|why| format!("the network {} has an interface name that {why}", named.name))?;
    let subnets: Vec<Cidr> = info.subnets.iter().map(|subnet| subnet.subnet).collect();
    let v4 = subnets.iter().find(|subnet| subnet.address.is_ipv4());
    let v6 = subnets.iter().find(|subnet| subnet.address.is_ipv6());
    let Some(v4_subnet) = v4 else {
        return Err(format!("network {} has no IPv4 subnet", named.name));
    };
    let prefixes = Prefixes { v4: prefix_bytes(v4_subnet), v6: v6.map_or_default(prefix_bytes) };
    let (mut first4, mut first6) = (Vec::new(), Vec::new());
    for address in &own.static_ips {
        if !subnets.iter().any(|subnet| subnet.contains(*address)) {
            return Err(format!(
                "requested static ip {address} not in any subnet on network {}",
                named.name
            ));
        }
        let slot = if address.is_ipv4() { &mut first4 } else { &mut first6 };
        if !slot.is_empty() {
            return Err(format!(
                "more than one {} address for the container on network {}: a network space has \
                 one of each",
                if address.is_ipv4() { "IPv4" } else { "IPv6" },
                named.name
            ));
        }
        *slot = address_bytes(*address);
    }
    let mut names = Vec::new();
    for name in std::iter::once(&options.container_name).chain(&own.aliases) {
        let name = name.to_lowercase();
        if is_safe(&name) && !names.contains(&name) {
            names.push(name);
        }
    }
    let planned = Planned {
        network: named.name.clone(),
        segment,
        prefixes,
        v4: first4,
        v6: first6,
        wanted: own.static_ips.clone(),
        subnets,
        interface: own.interface_name.clone(),
        ports: publications(&options.port_mappings)?,
        names,
        dns: info.dns_enabled,
        network_servers: info.network_dns_servers.clone(),
        container_servers: options.dns_servers.clone(),
        container: options.container_id.clone(),
    };
    if planned.dns {
        // A name server asked to ask itself would never answer.
        let gateways = planned.gateways();
        for server in planned.network_servers.iter().chain(&planned.container_servers) {
            if gateways.contains(server) {
                return Err(format!(
                    "DNS server {server} is the gateway of network {}; using it would cause the \
                     name server to forward queries to itself",
                    planned.network
                ));
            }
        }
    }
    Ok(planned)
}

/// Says on the standard error what an undoing could not do: it is no news
/// beside the failure that made the undoing.
fn note(what: &str, result: Result<(), String>) {
    if let Err(why) = result {
        eprintln!("hull-network: could not take back {what}: {why}");
    }
}

/// `setup`: puts the container whose network space `path` names on its
/// network.
///
/// # Errors
///
/// Why it could not be done, with everything it did undone.
pub fn setup(
    sys: &mut dyn Spaces,
    names: Option<&mut dyn Names>,
    path: &str,
    own: u64,
    options: &Options,
) -> Result<BTreeMap<String, Status>, String> {
    let planned = plan(options)?;
    let space = open_network_space(sys, path, own)?;
    let result = place(sys, names, space, &planned);
    sys.close(space);
    let status = result?;
    Ok(BTreeMap::from([(planned.network, status)]))
}

/// Steps 3 to 5, on the space in `space`.
fn place(
    sys: &mut dyn Spaces,
    names: Option<&mut dyn Names>,
    space: u32,
    planned: &Planned,
) -> Result<Status, String> {
    if let Some(there) = sys.place(space)? {
        return Err(format!(
            "the container is on the network {} already: a network space has one place on a \
             segment",
            there.segment
        ));
    }
    join_named(sys, space, &planned.segment, &planned.prefixes, &planned.v4, &planned.v6)?;
    let status = finish(sys, names, space, planned);
    if status.is_err() {
        note("its place on the network", sys.leave_segment(space));
    }
    status
}

/// Steps 4 and 5, and the answer, with what they did undone on failure.
fn finish(
    sys: &mut dyn Spaces,
    names: Option<&mut dyn Names>,
    space: u32,
    planned: &Planned,
) -> Result<Status, String> {
    let given = sys.place(space)?.ok_or("the container has no place on the network")?;
    let mut addresses = Vec::new();
    for (address, subnet) in [given.ipv4.map(IpAddr::V4), given.ipv6.map(IpAddr::V6)]
        .into_iter()
        .flatten()
        .filter_map(|address| {
            planned.subnets.iter().find(|subnet| subnet.contains(address)).map(|s| (address, *s))
        })
    {
        addresses.push((address, subnet));
    }
    if let Some(wrong) =
        planned.wanted.iter().find(|wanted| !addresses.iter().any(|(a, _)| a == *wanted))
    {
        return Err(format!(
            "the kernel did not give the address {wrong} that was asked for on network {}",
            planned.network
        ));
    }
    let v4 = addresses
        .iter()
        .find_map(|(address, _)| if let IpAddr::V4(v4) = address { Some(*v4) } else { None })
        .ok_or("the container has no IPv4 address on the network")?;
    publish_ports(sys, space, &planned.ports)?;
    if let Err(why) = serve_names(names, planned, &addresses) {
        note("its published ports", unpublish_ports(sys, space, &planned.ports));
        return Err(why);
    }
    let gateways = planned.gateways();
    Ok(Status {
        interfaces: BTreeMap::from([(
            planned.interface.clone(),
            Interface {
                subnets: addresses
                    .iter()
                    .map(|(address, subnet)| Address {
                        ipnet: Cidr { address: *address, length: subnet.length },
                        gateway: subnet.first_host(),
                    })
                    .collect(),
                mac_address: mac_address(v4),
            },
        )]),
        dns_server_ips: if planned.dns { gateways } else { planned.container_servers.clone() },
        dns_search_domains: if planned.dns { vec![SEARCH_DOMAIN.to_owned()] } else { Vec::new() },
    })
}

/// Step 5: the container's line in the name server's file, and the name
/// server told. A line that was put and could not be announced is taken
/// off again.
fn serve_names(
    names: Option<&mut dyn Names>,
    planned: &Planned,
    addresses: &[(IpAddr, Cidr)],
) -> Result<(), String> {
    let (Some(names), true) = (names, planned.dns) else { return Ok(()) };
    let entry = Entry {
        id: planned.container.to_lowercase(),
        v4: addresses
            .iter()
            .filter_map(|(a, _)| if let IpAddr::V4(v4) = a { Some(*v4) } else { None })
            .collect(),
        v6: addresses
            .iter()
            .filter_map(|(a, _)| if let IpAddr::V6(v6) = a { Some(*v6) } else { None })
            .collect(),
        names: planned.names.clone(),
        servers: planned.container_servers.clone(),
    };
    names
        .add(
            &planned.network,
            &planned.segment,
            &planned.gateways(),
            &planned.network_servers,
            entry,
        )
        .map_err(|why| format!("error while applying dns entries: {why}"))?;
    if let Err(why) = names.refresh(true) {
        note("its name", names.remove(&planned.network, &planned.container));
        return Err(format!("error while applying dns entries: {why}"));
    }
    Ok(())
}

/// `teardown`: takes the container off its network. A network space that
/// is gone (the container ended) is not a failure: only its names are
/// taken off.
///
/// # Errors
///
/// The first thing that could not be taken back, after all of them were
/// tried.
pub fn teardown(
    sys: &mut dyn Spaces,
    names: Option<&mut dyn Names>,
    path: &str,
    own: u64,
    options: &Options,
) -> Result<(), String> {
    let planned = plan(options)?;
    let mut first: Option<String> = None;
    let mut keep = |result: Result<(), String>| {
        if let Err(why) = result {
            first.get_or_insert(why);
        }
    };
    if let Ok(space) = open_network_space(sys, path, own) {
        // A space with no place has nothing published and nothing to leave:
        // setup failed before it, or it was torn down already.
        match sys.place(space) {
            Ok(Some(_)) => {
                keep(unpublish_ports(sys, space, &planned.ports));
                keep(sys.leave_segment(space));
            }
            Ok(None) => {}
            Err(why) => keep(Err(why)),
        }
        sys.close(space);
    }
    if let (Some(names), true) = (names, planned.dns) {
        keep(names.remove(&planned.network, &planned.container));
        keep(names.refresh(false));
    }
    first.map_or(Ok(()), Err)
}

/// `update`: the upstream servers of `network`'s name server.
///
/// # Errors
///
/// Why the file could not be changed or the name server told.
pub fn update(names: &mut dyn Names, network: &str, servers: &[IpAddr]) -> Result<(), String> {
    names.set_servers(network, servers)?;
    names.refresh(false)
}
