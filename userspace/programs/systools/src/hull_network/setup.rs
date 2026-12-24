// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `setup`, `teardown` and `update`: a container's places on its networks.
//!
//! Setup is each step below, and a step that fails takes the ones before
//! it back, the last first:
//!
//! 1. The options are read once ([`parse`]) and checked, and nothing is
//!    touched. What a segment cannot give is a refusal that is kept in what
//!    is read, which setup alone acts on: a teardown of a container whose
//!    network Podman has changed since (`podman network update --dns-add`)
//!    still takes it off.
//! 2. The container's network space is opened through its path
//!    (`namespace_of`), and must have no link of the names the networks ask
//!    for and no place on their segments yet.
//! 3. For each network, in the order of its interface's name (`eth0`,
//!    `eth1`, ...), the segment is made or found with the network's
//!    options (`make_segment`), the space takes a place on it at the
//!    addresses Podman's address assignment gave, with netavark's metric
//!    ([`Settings::metric`]), the default route and on a macvlan network
//!    the fixed MAC address (`join_place`), and the network's routes are
//!    set (`set_routes`). A network whose addresses come from DHCP joins
//!    with none: the container's keeper asks the LAN's server (hull(1)).
//! 4. Each published port is published (`publish`) when the space takes
//!    its first place on a network inside the machine that is not internal.
//!    As with netavark, a container with no such place runs without its
//!    ports: the LAN reaches it at its own address, and an internal network
//!    has no way in, which is noted on the standard error. The ports are
//!    the space's, not a place's, so a network connected beside such a
//!    place finds them published, and a teardown takes them back with the
//!    last such place.
//! 5. For each network with DNS: the container's line goes in the name
//!    server's file, and the name server is signalled or started.
//!
//! The kernel's calls are `Spaces`, which the real kernel and the tests'
//! fake both are, and the name server's files and process are [`Names`].

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::options::{self, Driver, Settings};
use super::types::{
    Address, Cidr, Interface, Named, Network, Options, PerNetwork, PortMapping, Status,
};
use crate::hull::assemble::{
    Spaces, network_space_is_gone, open_network_space, publish_ports, unpublish_ports,
};
use crate::hull::network::{prefix_v4, prefix_v6};
use crate::hull::places::{Lan, Link, PlaceSpec, Route, SegmentSpec};
use crate::hull::plan::{Protocol, Publish, check_segment};
use crate::hull_dns::answer::SEARCH_DOMAIN;
use crate::hull_dns::files::{self, Entry, check_network_name, is_safe};

/// How many ports a network space publishes (ADR 0638).
const PORTS_MAX: usize = 64;

/// The name server's files and process.
pub trait Names {
    /// Puts `entry` on the network `network` names, which gets a file as
    /// `network` says if it has none.
    ///
    /// # Errors
    ///
    /// Why the file could not be written.
    fn add(&mut self, network: &files::Network, entry: Entry) -> Result<(), String>;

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

    /// Has the name server read its files, after the file of `network`
    /// was changed, and with `start`, starts it where none is running.
    ///
    /// # Errors
    ///
    /// Why it could not be signalled or started, or what it says is wrong
    /// with `network`.
    fn refresh(&mut self, network: &str, start: bool) -> Result<(), String>;
}

/// What a `setup` or `teardown` asks of one network, as the options say
/// it.
#[derive(Debug)]
struct Planned {
    network: String,
    /// The link's name in the container: `eth0`.
    interface: String,
    /// The segment, made or found with these options.
    segment: SegmentSpec,
    /// The metric of the default route.
    metric: u32,
    no_default_route: bool,
    /// The fixed MAC address of a macvlan link (`fixed_mac`).
    mac: Option<[u8; 6]>,
    /// The addresses Podman gave, as the kernel takes them.
    v4: Option<Ipv4Addr>,
    v6: Option<Ipv6Addr>,
    /// The addresses Podman gave, as addresses.
    wanted: Vec<IpAddr>,
    subnets: Vec<Cidr>,
    routes: Vec<Route>,
    names: Vec<String>,
    dns: bool,
    lan: bool,
    dhcp: bool,
    network_servers: Vec<IpAddr>,
}

impl Planned {
    /// The network's subnets, the IPv4 one first.
    fn subnets(&self) -> impl Iterator<Item = &Cidr> {
        let family = |v4: bool| self.subnets.iter().filter(move |s| s.address.is_ipv4() == v4);
        family(true).chain(family(false))
    }

    /// The segment's gateways: the first host of each subnet.
    fn gateways(&self) -> Vec<IpAddr> {
        self.subnets().filter_map(Cidr::first_host).collect()
    }

    /// The segment's prefixes as the name server's file keeps them.
    fn subnet_texts(&self) -> Vec<String> {
        self.subnets().map(|subnet| format!("{}/{}", subnet.network(), subnet.length)).collect()
    }
}

/// What the options ask of the container as a whole.
#[derive(Debug)]
struct Request {
    /// The networks, in the order of their interfaces' names.
    networks: Vec<Planned>,
    ports: Vec<Publish>,
    container_servers: Vec<IpAddr>,
    container: String,
    /// The first thing the options ask that a segment cannot give, which
    /// refuses a setup and no teardown.
    refusal: Option<String>,
}

/// The first refusal of the options, kept as they are read.
#[derive(Default)]
struct Refusals(Option<String>);

impl Refusals {
    fn refuse(&mut self, why: String) {
        self.0.get_or_insert(why);
    }
}

/// The segment a LAN network is made as: its name is made from the
/// network's ID, which is unique, since Podman's `network_interface` of
/// such a network is the parent.
fn lan_segment_name(id: &str) -> String {
    let id = id.to_ascii_lowercase();
    format!("lan{}", &id[..id.len().min(12)])
}

/// The MAC address `text` is, `aa:bb:cc:dd:ee:ff`, as a unicast one.
fn parse_mac(text: &str) -> Result<[u8; 6], String> {
    let wrong =
        || format!("the MAC address '{text}' is not six hexadecimal bytes, as 02:42:c0:a8:4d:34");
    let mut mac = [0u8; 6];
    let mut parts = text.split(':');
    for byte in &mut mac {
        let part = parts.next().filter(|part| part.len() == 2).ok_or_else(wrong)?;
        *byte = u8::from_str_radix(part, 16).map_err(|_| wrong())?;
    }
    if parts.next().is_some() {
        return Err(wrong());
    }
    if mac[0] & 1 != 0 {
        return Err(format!(
            "the MAC address {text} is a group address, and a container's is one's own"
        ));
    }
    Ok(mac)
}

/// The MAC address a place is joined with for Podman's `static_mac`
/// `text`, on a network of `driver` where the container's IPv4 address is
/// `v4`: a macvlan link's own, or none to set on a bridge network, whose
/// link has no MAC address and shows the one made from `v4`
/// ([`mac_address`]). Podman's restore asks for the address the container
/// showed at its checkpoint, which on a bridge network is that one when the
/// container gets its IPv4 address back.
///
/// # Errors
///
/// A malformed or group address, an address on a bridge network that is not
/// the one made from `v4`, or any address on an ipvlan network, whose links
/// have their parent's.
fn fixed_mac(text: &str, driver: Driver, v4: Option<Ipv4Addr>) -> Result<Option<[u8; 6]>, String> {
    let mac = parse_mac(text)?;
    match (driver, v4) {
        (Driver::Lan(Lan::Macvlan(_)), _) => Ok(Some(mac)),
        (Driver::Bridge, Some(v4)) if mac == mac_of(v4) => Ok(None),
        (Driver::Bridge, Some(v4)) => Err(format!(
            "the MAC address {text} is not {}, the one made from the container's IPv4 address \
             {v4}: a link of a bridge network has no MAC address of its own, and another fixed \
             one needs a macvlan network",
            mac_address(v4)
        )),
        (Driver::Bridge, None) => Err(String::from(
            "a fixed MAC address needs a macvlan network: a link of a bridge network has none of \
             its own, and the container has no IPv4 address to make the one shown from",
        )),
        (Driver::Lan(Lan::Ipvlan(_)), _) => Err(String::from(
            "a fixed MAC address needs a macvlan network: the links of an ipvlan network have \
             their parent's",
        )),
    }
}

fn ipv4_of(address: &[IpAddr]) -> Option<Ipv4Addr> {
    address.iter().find_map(|address| if let IpAddr::V4(v4) = address { Some(*v4) } else { None })
}

fn ipv6_of(address: &[IpAddr]) -> Option<Ipv6Addr> {
    address.iter().find_map(|address| if let IpAddr::V6(v6) = address { Some(*v6) } else { None })
}

/// The segment `info` is, as `make_segment` is asked for it, and the
/// settings of its links.
fn segment_of(
    info: &Network,
    name: &str,
    settings: &Settings,
    subnets: &[Cidr],
) -> Result<SegmentSpec, String> {
    let lan = match settings.driver {
        Driver::Bridge => None,
        Driver::Lan(lan) => Some(lan),
    };
    let segment = match lan {
        None => info
            .network_interface
            .clone()
            .ok_or_else(|| format!("network {name} has no interface name"))?,
        Some(_) => lan_segment_name(&info.id),
    };
    check_segment(&segment)
        .map_err(|why| format!("the network {name} has an interface name that {why}"))?;
    let dhcp = segment_dhcp(info);
    // A network on DHCP has no subnet: each lease gives its place one.
    let v4 = match subnets.iter().find(|subnet| subnet.address.is_ipv4()) {
        Some(subnet) => Some(prefix_v4(&subnet.to_string())?),
        None if dhcp => None,
        None => return Err(format!("network {name} has no IPv4 subnet")),
    };
    let v6 = match subnets.iter().find(|subnet| subnet.address.is_ipv6()) {
        Some(subnet) => Some(prefix_v6(&subnet.to_string())?),
        None => None,
    };
    let gateway_of = |ipv4: bool| {
        info.subnets
            .iter()
            .find(|subnet| subnet.subnet.address.is_ipv4() == ipv4)
            .and_then(|subnet| subnet.gateway)
    };
    let parent = match lan {
        Some(_) => info
            .network_interface
            .clone()
            .ok_or_else(|| format!("network {name} has no parent interface"))?,
        None => String::new(),
    };
    Ok(SegmentSpec {
        name: segment,
        lan,
        internal: info.internal,
        dhcp,
        mtu: settings.mtu,
        parent,
        v4,
        v6,
        // A segment inside the machine has the first host for its gateway.
        v4_gateway: lan
            .and(gateway_of(true))
            .and_then(|g| if let IpAddr::V4(g) = g { Some(g) } else { None }),
        v6_gateway: lan
            .and(gateway_of(false))
            .and_then(|g| if let IpAddr::V6(g) = g { Some(g) } else { None }),
    })
}

/// The routes of `info` as a place takes them.
fn routes_of(info: &Network) -> Vec<Route> {
    info.routes
        .iter()
        .filter_map(|route| {
            Some(Route {
                to: route.destination.network(),
                prefix: route.destination.length,
                via: route.gateway?,
                metric: route.metric.unwrap_or(0),
            })
        })
        .collect()
}

/// The aliases and names of the container on one network, lower case.
fn names_of(options: &Options, own: &PerNetwork) -> Vec<String> {
    let mut names = Vec::new();
    for name in std::iter::once(&options.container_name).chain(&own.aliases) {
        let name = name.to_lowercase();
        if is_safe(&name) && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// What the options ask of the network `named`, with what a segment
/// cannot give in `refusals`.
///
/// # Errors
///
/// That the options name no network Podman describes, or a name that
/// cannot be a file's.
fn plan_network(
    options: &Options,
    named: &Named,
    refusals: &mut Refusals,
) -> Result<Planned, String> {
    check_network_name(&named.name)?;
    let info: &Network = options
        .network_info
        .get(&named.name)
        .ok_or_else(|| format!("network {} is not in the network info", named.name))?;
    let settings = options::settings(info).unwrap_or_else(|why| {
        refusals.refuse(why);
        Settings { driver: Driver::Bridge, mtu: 0, metric: None, no_default_route: false }
    });
    let own = &named.options;
    if let Some(option) = own.options.keys().next() {
        refusals.refuse(format!(
            "the network option {option} is not available: a network on Dukovo is a segment of \
             the kernel's"
        ));
    }
    if own.interface_name.is_empty() {
        refusals.refuse(format!("interface name on network {} is empty", named.name));
    }
    let subnets: Vec<Cidr> = info.subnets.iter().map(|subnet| subnet.subnet).collect();
    let segment = segment_of(info, &named.name, &settings, &subnets).unwrap_or_else(|why| {
        refusals.refuse(why);
        SegmentSpec {
            name: String::new(),
            lan: None,
            internal: false,
            dhcp: false,
            mtu: 0,
            parent: String::new(),
            v4: None,
            v6: None,
            v4_gateway: None,
            v6_gateway: None,
        }
    });
    let (mut first, mut second): (Vec<IpAddr>, Vec<IpAddr>) = (Vec::new(), Vec::new());
    for address in &own.static_ips {
        if !subnets.iter().any(|subnet| subnet.contains(*address)) {
            refusals.refuse(format!(
                "requested static ip {address} not in any subnet on network {}",
                named.name
            ));
            continue;
        }
        let slot = if address.is_ipv4() { &mut first } else { &mut second };
        if !slot.is_empty() {
            refusals.refuse(format!(
                "more than one {} address for the container on network {}: a network space has \
                 one of each",
                if address.is_ipv4() { "IPv4" } else { "IPv6" },
                named.name
            ));
            continue;
        }
        slot.push(*address);
    }
    let mac = match own.static_mac.as_deref().filter(|mac| !mac.is_empty()) {
        None => None,
        Some(text) => fixed_mac(text, settings.driver, ipv4_of(&first))
            .map_err(|why| refusals.refuse(why))
            .ok()
            .flatten(),
    };
    let lan = matches!(settings.driver, Driver::Lan(_));
    let planned = Planned {
        network: named.name.clone(),
        interface: own.interface_name.clone(),
        segment,
        metric: settings.metric(),
        no_default_route: settings.no_default_route,
        mac,
        v4: ipv4_of(&first),
        v6: ipv6_of(&second),
        wanted: own.static_ips.clone(),
        subnets,
        routes: routes_of(info),
        names: names_of(options, own),
        dns: info.dns_enabled,
        lan,
        dhcp: segment_dhcp(info),
        network_servers: info.network_dns_servers.clone(),
    };
    if info.dns_enabled && !is_safe(&options.container_id) {
        refusals.refuse(format!(
            "the container ID '{}' cannot be a line of the name server's file: it is empty or has \
             a comma, a space or a newline",
            options.container_id
        ));
    }
    if planned.dns {
        // A name server asked to ask itself would never answer.
        let gateways = planned.gateways();
        for server in planned.network_servers.iter().chain(&options.dns_servers) {
            if gateways.contains(server) {
                refusals.refuse(format!(
                    "DNS server {server} is the gateway of network {}; using it would cause the \
                     name server to forward queries to itself",
                    planned.network
                ));
            }
        }
    }
    Ok(planned)
}

fn segment_dhcp(info: &Network) -> bool {
    info.ipam_options.get("driver").is_some_and(|driver| driver == "dhcp")
}

/// `eth2` after `eth1`, and `eth10` after `eth9`.
fn interface_order(name: &str) -> (usize, &str) {
    (name.len(), name)
}

/// The MAC address of a container's interface on a network inside the
/// machine. A space has no link layer, so there is no hardware address to
/// take; Podman wants one to show, and it is made from the IPv4 address as
/// CNI makes it: `0a:58` and the four bytes of the address. The first byte
/// has the locally administered bit and not the multicast one.
fn mac_of(address: Ipv4Addr) -> [u8; 6] {
    let [a, b, c, d] = address.octets();
    [0x0a, 0x58, a, b, c, d]
}

/// `mac` as Podman reads it: `aa:bb:cc:dd:ee:ff`.
fn mac_text(mac: [u8; 6]) -> String {
    mac.map(|byte| format!("{byte:02x}")).join(":")
}

/// The MAC address shown for a container's interface on a network inside
/// the machine, which is made from its IPv4 `address` (`mac_of`).
#[must_use]
pub fn mac_address(address: Ipv4Addr) -> String {
    mac_text(mac_of(address))
}

/// The ports of the container as one publication each. `host_ip` empty is
/// all of the machine's addresses, `0.0.0.0` or `::` alone all those of one
/// family, and both of them all of both. A space publishes
/// [`PORTS_MAX`] ports, so the count is made before a range is spread.
pub(super) fn publications(mappings: &[PortMapping]) -> Result<Vec<Publish>, String> {
    let mut ports = Vec::new();
    let mut count = 0usize;
    for mapping in mappings {
        let address = match mapping.host_ip.as_str() {
            "" => None,
            text => match text.parse::<IpAddr>() {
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
        let mut kinds = Vec::new();
        for protocol in protocols.split(',') {
            kinds.push(match protocol.trim() {
                "tcp" => Protocol::Tcp,
                "udp" => Protocol::Udp,
                other => {
                    return Err(format!(
                        "the protocol {other} of a port is not available: a network space \
                         publishes tcp and udp ports"
                    ));
                }
            });
        }
        count = count.saturating_add(usize::try_from(range).unwrap_or(usize::MAX) * kinds.len());
        if count > PORTS_MAX {
            return Err(format!(
                "the container publishes more than {PORTS_MAX} ports, which is as many as a \
                 network space publishes (a range and each protocol count one port each)"
            ));
        }
        for protocol in kinds {
            for offset in 0..range {
                // Both sums were kept under 65536 above.
                let host = mapping.host_port + u16::try_from(offset).unwrap_or(0);
                let container = mapping.container_port + u16::try_from(offset).unwrap_or(0);
                add_publication(&mut ports, Publish { host, container, protocol, address });
            }
        }
    }
    Ok(ports)
}

/// Adds `port`, as one publication on every address with the same port on
/// every address of the other family.
fn add_publication(ports: &mut Vec<Publish>, port: Publish) {
    let other = port.address.filter(IpAddr::is_unspecified).map(|address| match address {
        IpAddr::V4(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
    });
    let twin = ports.iter_mut().find(|held| {
        other.is_some()
            && held.address == other
            && (held.protocol, held.host, held.container)
                == (port.protocol, port.host, port.container)
    });
    match twin {
        Some(held) => held.address = None,
        None => ports.push(port),
    }
}

/// What the options ask, read once for `setup` and `teardown`.
///
/// What a segment cannot give is no failure here but the first
/// [`Request::refusal`], so that a teardown of what was set up goes on
/// when Podman has since changed what setup would refuse.
///
/// # Errors
///
/// That the options name no network Podman describes, or a name that
/// cannot be a file's.
fn parse(options: &Options) -> Result<Request, String> {
    let mut refusals = Refusals::default();
    if options.networks.is_empty() {
        return Err("must specify at least one network".into());
    }
    let mut networks = Vec::new();
    for named in &options.networks {
        networks.push(plan_network(options, named, &mut refusals)?);
    }
    networks.sort_by(|a, b| interface_order(&a.interface).cmp(&interface_order(&b.interface)));
    if let Some(pair) = networks.windows(2).find(|pair| pair[0].interface == pair[1].interface) {
        refusals.refuse(format!(
            "the interface name {} is asked for by the networks {} and {}",
            pair[0].interface, pair[0].network, pair[1].network
        ));
    }
    // The name server asks from the machine's network, where an address of
    // one of the container's own networks inside the machine is not theirs.
    // The LAN's addresses are the machine's to reach.
    for asking in networks.iter().filter(|network| network.dns) {
        for server in asking.network_servers.iter().chain(&options.dns_servers) {
            if let Some(holder) = networks.iter().find(|network| {
                !network.lan && network.subnets.iter().any(|subnet| subnet.contains(*server))
            }) {
                refusals.refuse(format!(
                    "DNS server {server} is on network {} of the container itself, which the \
                     name server of network {} cannot reach",
                    holder.network, asking.network
                ));
            }
        }
    }
    let mut ports = publications(&options.port_mappings).unwrap_or_else(|why| {
        refusals.refuse(why);
        Vec::new()
    });
    // A container on the LAN is reached at its own address.
    if networks.iter().all(|network| network.lan) {
        ports.clear();
    }
    Ok(Request {
        networks,
        ports,
        container_servers: options.dns_servers.clone(),
        container: options.container_id.clone(),
        refusal: refusals.0,
    })
}

/// Says on the standard error what an undoing could not do: it is no news
/// beside the failure that made the undoing.
fn note(what: &str, result: Result<(), String>) {
    if let Err(why) = result {
        eprintln!("hull-network: could not take back {what}: {why}");
    }
}

/// `setup`: puts the container whose network space `path` names on its
/// networks.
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
    let request = parse(options)?;
    if let Some(why) = &request.refusal {
        return Err(why.clone());
    }
    let space = open_network_space(sys, path, own)?;
    let result = place(sys, names, space, &request);
    sys.close(space);
    result
}

/// Steps 3 to 5, on the space in `space`.
fn place(
    sys: &mut dyn Spaces,
    names: Option<&mut dyn Names>,
    space: u32,
    request: &Request,
) -> Result<BTreeMap<String, Status>, String> {
    let links = sys.places(space)?;
    for network in &request.networks {
        if links.iter().any(|link| link.segment == network.segment.name) {
            return Err(format!(
                "container {} is already connected to network {}: network is already connected",
                request.container, network.network
            ));
        }
        if links.iter().any(|link| link.name == network.interface) {
            return Err(format!(
                "interface {} of the container exists already: it is not free for the network {}",
                network.interface, network.network
            ));
        }
    }
    // The space publishes its ports while it has a place that takes them
    // (step 4); with one already, they are published.
    let ports = if links.iter().any(Link::takes_ports) {
        &[][..]
    } else if request.networks.iter().any(|network| !network.lan && !network.segment.internal) {
        &request.ports[..]
    } else {
        if !request.ports.is_empty() {
            eprintln!(
                "hull-network: the ports of container {} are not published: every network it has \
                 inside the machine is internal, with no way in",
                request.container
            );
        }
        &[][..]
    };
    let mut joined: Vec<u32> = Vec::new();
    for network in &request.networks {
        match join(sys, space, network) {
            Ok(index) => joined.push(index),
            Err(why) => {
                leave_all(sys, space, &joined);
                return Err(why);
            }
        }
    }
    let status = finish(sys, names, space, request, ports);
    if status.is_err() {
        leave_all(sys, space, &joined);
    }
    status
}

/// Takes the places numbered `joined` back, the last first.
fn leave_all(sys: &mut dyn Spaces, space: u32, joined: &[u32]) {
    for index in joined.iter().rev() {
        note("its place on the network", sys.leave_place(space, *index));
    }
}

/// Step 3 for one network: the segment, the place on it and its routes. A
/// place whose routes cannot be set is taken back, so that a failure
/// leaves nothing of the network.
fn join(sys: &mut dyn Spaces, space: u32, network: &Planned) -> Result<u32, String> {
    let segment = sys.make_segment(&network.segment)?;
    let place = PlaceSpec {
        name: network.interface.clone(),
        metric: network.metric,
        no_default_route: network.no_default_route,
        v4: network.v4.filter(|_| !network.dhcp),
        v6: network.v6,
        mac: network.mac,
    };
    let joined = sys.join_place(space, segment, &place);
    sys.close(segment);
    let index = joined?;
    if !network.routes.is_empty()
        && let Err(why) = sys.set_routes(space, index, &network.routes)
    {
        note("its place on the network", sys.leave_place(space, index));
        return Err(why);
    }
    Ok(index)
}

/// Steps 4 and 5, and the answer, with what they did undone on failure:
/// `ports` are those the space publishes now, none if it had them.
fn finish(
    sys: &mut dyn Spaces,
    mut names: Option<&mut dyn Names>,
    space: u32,
    request: &Request,
    ports: &[Publish],
) -> Result<BTreeMap<String, Status>, String> {
    let links = sys.places(space)?;
    let mut statuses = Vec::new();
    for network in &request.networks {
        let link = links.iter().find(|link| link.name == network.interface).ok_or_else(|| {
            format!("the container has no place on the network {}", network.network)
        })?;
        statuses.push(addresses(network, link)?);
    }
    publish_ports(sys, space, ports)?;
    let mut served: Vec<&Planned> = Vec::new();
    for (network, (addresses, _)) in request.networks.iter().zip(&statuses) {
        let Some(names) = names.as_deref_mut() else { continue };
        if !network.dns {
            continue;
        }
        if let Err(why) = serve_names(names, network, request, addresses) {
            note("its published ports", unpublish_ports(sys, space, ports));
            for done in served {
                note("its name", names.remove(&done.network, &request.container.to_lowercase()));
                note("its name", names.refresh(&done.network, false));
            }
            return Err(why);
        }
        served.push(network);
    }
    Ok(request
        .networks
        .iter()
        .zip(statuses)
        .map(|(network, (_, interface))| {
            (network.network.clone(), status_of(network, request, interface))
        })
        .collect())
}

/// The addresses `link` has on `network`, with the subnet of each, and the
/// interface that Podman is told of.
///
/// # Errors
///
/// An address that was asked for and is not there, or no IPv4 address on
/// a network that is not on DHCP.
fn addresses(network: &Planned, link: &Link) -> Result<(Vec<(IpAddr, Cidr)>, Interface), String> {
    // The kernel also gives the segment's other family an address, which
    // a network of one family does not list: only the subnets Podman holds
    // are shown.
    let given = [link.v4.map(IpAddr::V4), link.v6.map(IpAddr::V6)];
    let addresses: Vec<(IpAddr, Cidr)> = given
        .into_iter()
        .flatten()
        .filter_map(|address| {
            network.subnets.iter().find(|subnet| subnet.contains(address)).map(|s| (address, *s))
        })
        .collect();
    if let Some(wrong) =
        network.wanted.iter().find(|wanted| !addresses.iter().any(|(a, _)| a == *wanted))
    {
        return Err(format!(
            "the kernel did not give the address {wrong} that was asked for on network {}",
            network.network
        ));
    }
    let v4 = ipv4_of(&addresses.iter().map(|(address, _)| *address).collect::<Vec<_>>());
    if v4.is_none() && !network.dhcp {
        return Err(format!(
            "the container has no IPv4 address on the network {}",
            network.network
        ));
    }
    let mac_address = if link.mac == [0; 6] {
        v4.map_or_else(String::new, mac_address)
    } else {
        mac_text(link.mac)
    };
    let subnets = addresses
        .iter()
        .map(|(address, subnet)| Address {
            ipnet: Cidr { address: *address, length: subnet.length },
            gateway: gateway_of(network, *subnet),
        })
        .collect();
    Ok((addresses, Interface { subnets, mac_address }))
}

/// The gateway Podman is told of for `subnet`: the first host of a
/// network inside the machine, and the LAN's router on the LAN.
fn gateway_of(network: &Planned, subnet: Cidr) -> Option<IpAddr> {
    if network.lan {
        network.segment_gateway(subnet.address.is_ipv4())
    } else {
        subnet.first_host()
    }
}

impl Planned {
    /// The gateway of the segment, of the IPv4 or IPv6 family.
    fn segment_gateway(&self, ipv4: bool) -> Option<IpAddr> {
        if ipv4 {
            self.segment.v4_gateway.map(IpAddr::V4)
        } else {
            self.segment.v6_gateway.map(IpAddr::V6)
        }
    }
}

/// What `setup` tells Podman of one network.
fn status_of(network: &Planned, request: &Request, interface: Interface) -> Status {
    // With no name server of its own, a container with no server asked for
    // asks the gateway, which carries port 53 to the machine's resolver
    // (ADR 0638). On the LAN there is no gateway of ours to ask.
    let dns_server_ips = if network.dns || (request.container_servers.is_empty() && !network.lan) {
        network.gateways()
    } else {
        request.container_servers.clone()
    };
    Status {
        interfaces: BTreeMap::from([(network.interface.clone(), interface)]),
        dns_server_ips,
        dns_search_domains: if network.dns { vec![SEARCH_DOMAIN.to_owned()] } else { Vec::new() },
    }
}

/// Step 5 for one network: the container's line in the name server's
/// file, and the name server told. A line that was put and could not be
/// announced is taken off again.
fn serve_names(
    names: &mut dyn Names,
    network: &Planned,
    request: &Request,
    addresses: &[(IpAddr, Cidr)],
) -> Result<(), String> {
    let only: Vec<IpAddr> = addresses.iter().map(|(address, _)| *address).collect();
    let entry = Entry {
        id: request.container.to_lowercase(),
        v4: only
            .iter()
            .filter_map(|a| if let IpAddr::V4(v4) = a { Some(*v4) } else { None })
            .collect(),
        v6: only
            .iter()
            .filter_map(|a| if let IpAddr::V6(v6) = a { Some(*v6) } else { None })
            .collect(),
        names: network.names.clone(),
        servers: request.container_servers.clone(),
    };
    let made = files::Network {
        name: network.network.clone(),
        segment: network.segment.name.clone(),
        subnets: network.subnet_texts(),
        gateways: network.gateways(),
        servers: network.network_servers.clone(),
        internal: network.segment.internal,
        entries: Vec::new(),
    };
    names.add(&made, entry).map_err(|why| format!("error while applying dns entries: {why}"))?;
    if let Err(why) = names.refresh(&network.network, true) {
        note("its name", names.remove(&network.network, &request.container));
        return Err(format!("error while applying dns entries: {why}"));
    }
    Ok(())
}

/// Whether `link` is the place `setup` gave this container on `network`:
/// on the planned segment, as the planned interface, at an address Podman
/// gave in the options. A process number is reused, and the space a path
/// names then is another container's.
fn is_planned(link: &Link, network: &Planned) -> bool {
    link.segment == network.segment.name
        && link.name == network.interface
        && (network.wanted.is_empty()
            || [link.v4.map(IpAddr::V4), link.v6.map(IpAddr::V6)]
                .into_iter()
                .flatten()
                .any(|address| network.wanted.contains(&address)))
}

/// `teardown`: takes the container off its networks, and its published
/// ports with its last place that takes them (step 4). A network
/// space that is gone (the container ended, or its number is another
/// process's with no network space of its own) is not a failure: only its
/// names are taken off. A space whose places are not the ones the options
/// describe is left as it is.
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
    let request = parse(options)?;
    let mut first: Option<String> = None;
    let mut keep = |result: Result<(), String>| {
        if let Err(why) = result {
            first.get_or_insert(why);
        }
    };
    match open_network_space(sys, path, own) {
        Ok(space) => {
            match sys.places(space) {
                Ok(links) => {
                    let ours: Vec<&Link> = links
                        .iter()
                        .filter(|link| request.networks.iter().any(|net| is_planned(link, net)))
                        .collect();
                    // The ports go with the space's last place that takes
                    // them (step 4). A space with none of the places has
                    // nothing to leave: setup failed before them, or it was
                    // torn down already.
                    let stay = links
                        .iter()
                        .filter(|link| !ours.iter().any(|our| our.index == link.index))
                        .any(Link::takes_ports);
                    if ours.iter().any(|link| link.takes_ports()) && !stay {
                        keep(unpublish_ports(sys, space, &request.ports));
                    }
                    for link in ours {
                        keep(sys.leave_place(space, link.index));
                    }
                }
                Err(why) => keep(Err(why)),
            }
            sys.close(space);
        }
        Err(why) if network_space_is_gone(&why) => {}
        Err(why) => keep(Err(why)),
    }
    if let Some(names) = names {
        for network in request.networks.iter().filter(|network| network.dns) {
            keep(names.remove(&network.network, &request.container));
            keep(names.refresh(&network.network, false));
        }
    }
    first.map_or(Ok(()), Err)
}

/// `update`: the upstream servers of `network`'s name server.
///
/// # Errors
///
/// A name that cannot be a network's, why the file could not be changed
/// or the name server told.
pub fn update(names: &mut dyn Names, network: &str, servers: &[IpAddr]) -> Result<(), String> {
    check_network_name(network)?;
    names.set_servers(network, servers)?;
    names.refresh(network, false)
}
