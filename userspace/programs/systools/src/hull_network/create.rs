// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `create`: fills in the network Podman describes, as netavark's
//! `create` does, and refuses what a segment cannot be.
//!
//! A network on Dukovo is a segment of the kernel's, named by the
//! network's interface name, with one IPv4 prefix and at most one IPv6
//! prefix, and its gateway the prefix's first host. So the driver is the
//! bridge, the address assignment is Podman's host-local one, and
//! nothing that asks for more than that (a bridge option, a route, no
//! way out, a second subnet of one family) is taken.

use std::net::{IpAddr, Ipv6Addr};

use super::types::{Cidr, CreateConfig, Network, Pool, Subnet, Used};
use crate::hull::network::{prefix_v4, prefix_v6};
use crate::hull::plan::check_segment;

/// The bridge option of Docker's that names the interface, which Podman
/// passes on as it was given.
const DOCKER_BRIDGE_NAME: &str = "com.docker.network.bridge.name";
/// How many random IPv6 prefixes are tried before giving up.
const V6_TRIES: usize = 10_000;

/// The network `config` describes, complete.
///
/// `now` is the creation time, RFC 3339, and `random` gives the bytes of
/// a random IPv6 prefix.
///
/// # Errors
///
/// What cannot be a network here, in words Podman shows after
/// `netavark: `.
pub fn create(
    config: CreateConfig,
    now: &str,
    random: &mut dyn FnMut() -> u8,
) -> Result<Network, String> {
    let CreateConfig { mut network, used, options } = config;
    name_and_id(&network, &used)?;
    driver(&mut network)?;
    bridge_options(&mut network)?;
    interface(&mut network, &used, options.default_interface_name.as_deref())?;
    address_assignment(&mut network)?;
    if network.internal {
        return Err("a network with no way out is not available: a segment's members always \
                    reach the machine's network through its gateway"
            .into());
    }
    if !network.routes.is_empty() {
        return Err(
            "routes of a network are not available: a segment has the gateway's only".into()
        );
    }
    let check = options.check_used_subnets;
    subnets(&mut network, &used, &options.subnet_pools, check, random)?;
    if !network.network_dns_servers.is_empty() && !network.dns_enabled {
        return Err("cannot set NetworkDNSServers if DNS is not enabled for the network".into());
    }
    network.created = Some(now.to_owned());
    Ok(network)
}

fn name_and_id(network: &Network, used: &Used) -> Result<(), String> {
    let name = &network.name;
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if name.is_empty() {
        return Err("Network name must be supplied".into());
    }
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) || !name.chars().all(word) {
        return Err(format!(
            "Invalid characters in network name {name:?}: must match [a-zA-Z0-9][a-zA-Z0-9_.-]*"
        ));
    }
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

fn driver(network: &mut Network) -> Result<(), String> {
    if network.driver.is_empty() {
        network.driver = "bridge".into();
    }
    match network.driver.as_str() {
        "bridge" => Ok(()),
        "macvlan" | "ipvlan" => Err("a container network on Dukovo is a segment of your own; \
                                     macvlan and ipvlan are not available"
            .into()),
        other => Err(format!(
            "the network driver {other} is not available: a container network on Dukovo is a \
             segment of your own, and no driver plugin is run"
        )),
    }
}

/// Takes the one bridge option a segment has, the name, and refuses the
/// others.
fn bridge_options(network: &mut Network) -> Result<(), String> {
    if let Some(name) = network.options.remove(DOCKER_BRIDGE_NAME) {
        network.network_interface = Some(name);
    }
    if let Some(option) = network.options.keys().next() {
        return Err(format!(
            "the bridge option {option} is not available: a network on Dukovo is a segment of \
             the kernel's, with no link layer to set up"
        ));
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

fn address_assignment(network: &mut Network) -> Result<(), String> {
    let driver = network.ipam_options.get("driver").cloned().unwrap_or_default();
    match driver.as_str() {
        "" | "host-local" => {}
        "dhcp" => {
            return Err("the ipam driver dhcp is not available: a network on Dukovo takes the \
                        addresses Podman's host-local assignment gives"
                .into());
        }
        "none" => {
            return Err("the ipam driver none is not available: a container on a segment has \
                        an address"
                .into());
        }
        other => return Err(format!("Unsupported ipam driver: {other}")),
    }
    network.ipam_options.insert("driver".into(), "host-local".into());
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
