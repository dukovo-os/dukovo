// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `create`: fills in the network Podman describes, as netavark's
//! `create` does, and refuses what a segment cannot be.
//!
//! A network on Dukovo is a segment of the kernel's with one IPv4 prefix
//! and at most one IPv6 prefix. A `bridge` network is a segment inside the
//! machine, named by the network's interface name, whose gateway is the
//! prefix's first host. A `macvlan` or `ipvlan` network is a segment on
//! the machine's LAN, on the interface its `parent` names: its prefix and
//! gateway are the LAN's, so they are asked for, where a bridge network
//! is given the next free prefix. The address assignment is Podman's
//! host-local one, or on a macvlan network the LAN's DHCP server. Nothing
//! that asks for more than that (a second subnet of one family, a bridge
//! option no segment has) is taken.

use std::net::{IpAddr, Ipv6Addr};

use super::options::{self, Driver};
use super::types::{Cidr, CreateConfig, Network, Pool, Subnet, Used};
use crate::hull::network::{prefix_v4, prefix_v6};
use crate::hull::places::Lan;
use crate::hull::plan::check_segment;
use crate::hull_dns::files::check_network_name;

/// The bridge option of Docker's that names the interface, which Podman
/// passes on as it was given.
const DOCKER_BRIDGE_NAME: &str = "com.docker.network.bridge.name";
/// How many random IPv6 prefixes are tried before giving up.
const V6_TRIES: usize = 10_000;

/// The network `config` describes, complete.
///
/// `now` is the creation time, RFC 3339, `random` gives the bytes of a
/// random IPv6 prefix, and `default_parent` the interface of the
/// machine's default route, which a LAN network is on when it names none.
///
/// # Errors
///
/// What cannot be a network here, in words Podman shows after
/// `netavark: `.
pub fn create(
    config: CreateConfig,
    now: &str,
    random: &mut dyn FnMut() -> u8,
    default_parent: &dyn Fn() -> Option<String>,
) -> Result<Network, String> {
    let CreateConfig { mut network, used, options } = config;
    name_and_id(&network, &used)?;
    if network.driver.is_empty() {
        network.driver = "bridge".into();
    }
    take_options(&mut network)?;
    let settings = options::settings(&network)?;
    let check = options.check_used_subnets;
    match settings.driver {
        Driver::Bridge => {
            interface(&mut network, &used, options.default_interface_name.as_deref())?;
            subnets(&mut network, &used, &options.subnet_pools, check, random)?;
        }
        Driver::Lan(_) => {
            if network.internal {
                return Err(format!(
                    "a {} network has no internal form: its containers are on the machine's \
                     LAN, which is a way out",
                    settings.driver.name()
                ));
            }
            // Podman answers a network name only on a bridge network.
            network.dns_enabled = false;
            parent(&mut network, default_parent)?;
            lan_subnets(&mut network)?;
        }
    }
    address_assignment(&mut network, settings.driver)?;
    options::check_routes(&network, settings.driver)?;
    if !network.network_dns_servers.is_empty() && !network.dns_enabled {
        return Err("cannot set NetworkDNSServers if DNS is not enabled for the network".into());
    }
    network.created = Some(now.to_owned());
    Ok(network)
}

fn name_and_id(network: &Network, used: &Used) -> Result<(), String> {
    let name = &network.name;
    check_network_name(name)?;
    // Podman looks for these words in the error to say the network
    // exists (`types.ErrNetworkExists`).
    if used.names.contains_key(name) {
        return Err(format!("network already exists {name}"));
    }
    let id = &network.id;
    if id.is_empty() {
        return Err("Network id must be supplied".into());
    }
    if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("Network id must be 64 hexadecimal digits {id:?}"));
    }
    Ok(())
}

fn interface(network: &mut Network, used: &Used, prefix: Option<&str>) -> Result<(), String> {
    if let Some(name) = &network.network_interface {
        check_segment(name).map_err(|why| format!("the network interface {why}"))?;
        if used.interfaces.contains(name) {
            return Err(format!("bridge name {name} already in use"));
        }
        return Ok(());
    }
    let prefix = prefix.ok_or("default interface name is not set")?;
    let free = (1..1_000_000)
        .map(|number| format!("{prefix}{number}"))
        .find(|name| !used.interfaces.contains(name) && !used.names.contains_key(name))
        .ok_or("Could not find a free device name after 1,000,000 attempts")?;
    check_segment(&free).map_err(|why| format!("the network interface {why}"))?;
    network.network_interface = Some(free);
    Ok(())
}

/// Takes the options that are no segment option: the name Docker's
/// option gives a bridge, a LAN network's parent interface, and the routes
/// the option `routes` lists, which join those of the network.
fn take_options(network: &mut Network) -> Result<(), String> {
    if network.driver == "bridge"
        && let Some(name) = network.options.remove(DOCKER_BRIDGE_NAME)
    {
        network.network_interface = Some(name);
    }
    if network.driver != "bridge"
        && let Some(name) = network.options.remove("parent")
    {
        network.network_interface = Some(name);
    }
    if let Some(list) = network.options.remove("routes") {
        for text in list.split(';').filter(|text| !text.trim().is_empty()) {
            network.routes.push(options::parse_route(text)?);
        }
    }
    Ok(())
}

/// The interface a LAN network is on: the one it names, else the machine's
/// default route's.
fn parent(
    network: &mut Network,
    default_parent: &dyn Fn() -> Option<String>,
) -> Result<(), String> {
    let name = match network.network_interface.take() {
        Some(name) => name,
        None => default_parent().ok_or(
            "a LAN network needs a parent interface, and the machine has no default route to \
             take one from: give it with -o parent=INTERFACE",
        )?,
    };
    check_segment(&name).map_err(|why| format!("the parent interface {why}"))?;
    network.network_interface = Some(name);
    Ok(())
}

fn address_assignment(network: &mut Network, driver: Driver) -> Result<(), String> {
    let name = network.ipam_options.get("driver").cloned().unwrap_or_default();
    let keep = match (name.as_str(), driver) {
        ("" | "host-local", _) => "host-local",
        ("dhcp", Driver::Lan(Lan::Macvlan(_))) => "dhcp",
        ("dhcp", Driver::Lan(Lan::Ipvlan(_))) => {
            return Err("the ipam driver dhcp is not available for ipvlan networks: the DHCP \
                        server cannot tell the containers apart, as they share one MAC address; \
                        use a macvlan network"
                .into());
        }
        ("dhcp", Driver::Bridge) => {
            return Err("the ipam driver dhcp is available for macvlan networks only: a bridge \
                        network takes the addresses Podman's host-local assignment gives"
                .into());
        }
        ("none", _) => {
            return Err("the ipam driver none is not available: a container on a segment has \
                        an address"
                .into());
        }
        (other, _) => return Err(format!("Unsupported ipam driver: {other}")),
    };
    network.ipam_options.insert("driver".into(), keep.into());
    Ok(())
}

/// The first subnet of `pools` not in the prefixes `used` holds, if the
/// caller asked for that to be checked.
fn free_v4(pools: &[Pool], used: &[Cidr], check: bool) -> Result<Cidr, String> {
    for pool in pools {
        let IpAddr::V4(base) = pool.base.network() else { continue };
        let Some(length) = u8::try_from(pool.size).ok().filter(|length| {
            pool.base.length <= *length && prefix_v4(&format!("{base}/{length}")).is_ok()
        }) else {
            continue;
        };
        let step = 1u64 << (32 - u32::from(length));
        let mut at = u64::from(u32::from(base));
        while pool.base.contains(IpAddr::V4(u32::try_from(at).unwrap_or(0).into())) {
            let address = IpAddr::V4(u32::try_from(at).unwrap_or(0).into());
            let candidate = Cidr { address, length };
            if !check || !used.iter().any(|other| candidate.overlaps(other)) {
                return Ok(candidate);
            }
            at += step;
            if at > u64::from(u32::MAX) {
                break;
            }
        }
    }
    Err("could not find free subnet from subnet pools".into())
}

/// A random IPv6 prefix of 64 bits in fd00::/8 (RFC 4193) that no used
/// prefix overlaps.
fn free_v6(used: &[Cidr], random: &mut dyn FnMut() -> u8) -> Result<Cidr, String> {
    for _ in 0..V6_TRIES {
        let mut octets = [0u8; 16];
        octets[0] = 0xfd;
        for octet in &mut octets[1..8] {
            *octet = random();
        }
        let candidate = Cidr { address: IpAddr::V6(Ipv6Addr::from(octets)), length: 64 };
        if !used.iter().any(|other| candidate.overlaps(other)) {
            return Ok(candidate);
        }
    }
    Err("failed to get random ipv6 subnet".into())
}

fn subnets(
    network: &mut Network,
    used: &Used,
    pools: &[Pool],
    check: bool,
    random: &mut dyn FnMut() -> u8,
) -> Result<(), String> {
    let v4 = network.subnets.iter().filter(|subnet| subnet.subnet.address.is_ipv4()).count();
    let v6 = network.subnets.len() - v4;
    if v4 > 1 || v6 > 1 {
        return Err("a network has one IPv4 subnet and one IPv6 subnet at most: a segment has no \
                    more prefixes than that"
            .into());
    }
    if v4 == 0 {
        let subnet = free_v4(pools, &used.subnets, check)?;
        network.subnets.push(Subnet { subnet, gateway: None, lease_range: None });
    }
    if v6 == 0 && network.ipv6_enabled {
        let subnet = free_v6(&used.subnets, random)?;
        network.subnets.push(Subnet { subnet, gateway: None, lease_range: None });
    }
    for subnet in &mut network.subnets {
        let cidr = subnet.subnet;
        if check && used.subnets.iter().any(|other| cidr.overlaps(other)) {
            return Err(format!("subnet {cidr} is already used on the host or by another config"));
        }
        // The kernel's own limits of a segment's prefixes, in its words.
        match cidr.address {
            IpAddr::V4(_) => prefix_v4(&cidr.to_string()).map(drop)?,
            IpAddr::V6(_) => {
                network.ipv6_enabled = true;
                prefix_v6(&cidr.to_string()).map(drop)?;
            }
        }
        let first = cidr.first_host().ok_or_else(|| {
            format!("could not create gateway for subnet {cidr} because it has no room for one")
        })?;
        match subnet.gateway {
            None => subnet.gateway = Some(first),
            Some(given) if given == first => {}
            Some(given) => {
                return Err(format!(
                    "gateway {given} is not the first address of subnet {cidr}, {first}, which \
                     is the gateway of a segment"
                ));
            }
        }
        if let Some(range) = &subnet.lease_range {
            for text in [&range.start_ip, &range.end_ip].into_iter().flatten() {
                let address: IpAddr =
                    text.parse().map_err(|_| format!("invalid lease range address {text}"))?;
                if !cidr.contains(address) {
                    return Err(format!("lease range address {address} not in subnet {cidr}"));
                }
            }
        }
    }
    Ok(())
}

/// The prefixes of a LAN network, which are the LAN's: given, never taken
/// from a pool or checked against the machine's own, since a container on
/// the LAN is on the machine's prefix. The IPv4 gateway is the LAN's
/// router, which only a network whose addresses come from DHCP may leave
/// out, as the lease names it.
fn lan_subnets(network: &mut Network) -> Result<(), String> {
    let driver = network.driver.clone();
    let dhcp = network.ipam_options.get("driver").is_some_and(|name| name == "dhcp");
    let v4 = network.subnets.iter().filter(|subnet| subnet.subnet.address.is_ipv4()).count();
    let v6 = network.subnets.len() - v4;
    if v4 > 1 || v6 > 1 {
        return Err("a network has one IPv4 subnet and one IPv6 subnet at most: a segment has no \
                    more prefixes than that"
            .into());
    }
    if v4 == 0 {
        return Err(format!(
            "a {driver} network needs a subnet, the LAN's: there is no default one, as in \
             --subnet 192.168.1.0/24 --gateway 192.168.1.1"
        ));
    }
    if v6 == 0 && network.ipv6_enabled {
        return Err(format!(
            "a {driver} network with IPv6 needs an IPv6 subnet, the LAN's: there is no default \
             one"
        ));
    }
    for subnet in &mut network.subnets {
        let cidr = subnet.subnet;
        match cidr.address {
            IpAddr::V4(_) => prefix_v4(&cidr.to_string()).map(drop)?,
            IpAddr::V6(_) => {
                network.ipv6_enabled = true;
                prefix_v6(&cidr.to_string()).map(drop)?;
            }
        }
        match subnet.gateway {
            Some(gateway) if !cidr.contains(gateway) || gateway == cidr.network() => {
                return Err(format!("gateway {gateway} is not a host of subnet {cidr}"));
            }
            None if cidr.address.is_ipv4() && !dhcp => {
                return Err(format!(
                    "a {driver} network needs a gateway, the LAN's router: there is no default \
                     one, as in --gateway 192.168.1.1"
                ));
            }
            _ => {}
        }
        if let Some(range) = &subnet.lease_range {
            for text in [&range.start_ip, &range.end_ip].into_iter().flatten() {
                let address: IpAddr =
                    text.parse().map_err(|_| format!("invalid lease range address {text}"))?;
                if !cidr.contains(address) {
                    return Err(format!("lease range address {address} not in subnet {cidr}"));
                }
            }
        }
    }
    Ok(())
}
