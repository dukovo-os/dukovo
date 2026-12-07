// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A network's driver and the options it takes (`podman network create
//! -d DRIVER -o NAME=VALUE`), read the same way by `create`, which refuses
//! what is wrong, and by `setup`, which makes the segment and the place
//! from them.
//!
//! The drivers are `bridge`, a segment inside the machine, and `macvlan`
//! and `ipvlan`, segments on the machine's LAN (hull-network(8)). Every
//! refusal says what the option is and why Dukovo does not take it, in
//! the words Podman shows after `netavark: `.

use radix_abi::network::{IpvlanMode, MacvlanMode};

use super::types::{Cidr, Network, Route};
use crate::hull::places::{Lan, ROUTES_MAX};

/// The shortest MTU a segment's links have (radix-network(2)).
const MTU_MIN: u32 = 1280;
/// The longest.
const MTU_MAX: u32 = 65520;

/// What a network is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    /// A segment inside the machine, with the machine's gateway.
    Bridge,
    /// A segment on the machine's LAN.
    Lan(Lan),
}

impl Driver {
    /// The word Podman has for it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Driver::Bridge => "bridge",
            Driver::Lan(Lan::Macvlan(_)) => "macvlan",
            Driver::Lan(Lan::Ipvlan(_)) => "ipvlan",
        }
    }
}

/// What a network's options set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Its driver, with the mode of a LAN network.
    pub driver: Driver,
    /// The MTU of its links, 0 for the kind's own.
    pub mtu: u32,
    /// The metric of its default route, if the options name one.
    pub metric: Option<u32>,
    /// Whether it gives its containers no default route.
    pub no_default_route: bool,
}

/// The driver and options of `network`.
///
/// # Errors
///
/// An option or a mode Dukovo does not take, or a value that is none, in
/// words for Podman to show.
pub fn settings(network: &Network) -> Result<Settings, String> {
    let name = if network.driver.is_empty() { "bridge" } else { network.driver.as_str() };
    let mode = network.options.get("mode").map(String::as_str);
    let driver = match name {
        "bridge" => {
            bridge_mode(mode)?;
            Driver::Bridge
        }
        "macvlan" => Driver::Lan(Lan::Macvlan(macvlan_mode(mode)?)),
        "ipvlan" => Driver::Lan(Lan::Ipvlan(ipvlan_mode(mode)?)),
        other => {
            return Err(format!(
                "the network driver {other} is not available: a container network on Dukovo is a \
                 segment of your own, and no driver plugin is run"
            ));
        }
    };
    let mut settings = Settings { driver, mtu: 0, metric: None, no_default_route: false };
    for (key, value) in &network.options {
        match key.as_str() {
            "mode" => {}
            "mtu" => settings.mtu = mtu(value)?,
            "metric" => {
                settings.metric =
                    Some(value.parse().map_err(|_| {
                        format!("invalid metric {value:?}: it is a number, as 100")
                    })?);
            }
            "no_default_route" => settings.no_default_route = boolean(key, value)?,
            "vlan" => return Err("use a macvlan network on a VLAN interface".into()),
            "isolate" if driver == Driver::Bridge => isolate(value)?,
            other => {
                return Err(format!(
                    "the {} option {other} is not available: a network on Dukovo is a segment of \
                     the kernel's, with no link layer to set up",
                    name
                ));
            }
        }
    }
    Ok(settings)
}

fn bridge_mode(mode: Option<&str>) -> Result<(), String> {
    match mode {
        None | Some("bridge") => Ok(()),
        Some(other) => Err(format!(
            "invalid bridge mode {other:?}: a network on Dukovo is a segment, and bridge is its \
             only mode"
        )),
    }
}

fn macvlan_mode(mode: Option<&str>) -> Result<MacvlanMode, String> {
    match mode {
        None | Some("bridge") => Ok(MacvlanMode::Bridge),
        Some("private") => Ok(MacvlanMode::Private),
        Some("vepa") => Ok(MacvlanMode::Vepa),
        Some("passthru") => Err("the macvlan mode passthru is not available: it gives one \
                                 container the whole interface, which the machine keeps"
            .into()),
        Some(other) => {
            Err(format!("invalid macvlan mode {other:?}: the modes are bridge, private and vepa"))
        }
    }
}

fn ipvlan_mode(mode: Option<&str>) -> Result<IpvlanMode, String> {
    match mode {
        None | Some("l2") => Ok(IpvlanMode::L2),
        Some("l3") => Ok(IpvlanMode::L3),
        Some("l3s") => Err("the ipvlan mode l3s is not available: it hooks the container's \
                            traffic into the machine's firewall, which Dukovo does not do; use l3"
            .into()),
        Some(other) => Err(format!("invalid ipvlan mode {other:?}: the modes are l2 and l3")),
    }
}

fn mtu(value: &str) -> Result<u32, String> {
    value
        .parse()
        .ok()
        .filter(|mtu| (MTU_MIN..=MTU_MAX).contains(mtu))
        .ok_or_else(|| format!("invalid mtu {value:?}: it is a number from {MTU_MIN} to {MTU_MAX}"))
}

fn boolean(option: &str, value: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!("invalid {option} {other:?}: it is true or false")),
    }
}

/// `isolate` is taken and changes nothing: segments are always apart.
fn isolate(value: &str) -> Result<(), String> {
    match value {
        "true" | "false" | "strict" => Ok(()),
        other => Err(format!("invalid isolate {other:?}: it is true, false or strict")),
    }
}

/// The route `text` is, `DEST,GATEWAY[,METRIC]`.
///
/// # Errors
///
/// Text that is none, with the syntax.
pub fn parse_route(text: &str) -> Result<Route, String> {
    let wrong = || {
        format!("invalid route {text:?}: it is DEST,GATEWAY[,METRIC], as 10.1.0.0/16,10.89.0.5,100")
    };
    let fields: Vec<&str> = text.split(',').map(str::trim).collect();
    let ([destination, gateway] | [destination, gateway, _]) = fields[..] else {
        return Err(wrong());
    };
    let metric = match fields.get(2) {
        Some(metric) => Some(metric.parse().map_err(|_| wrong())?),
        None => None,
    };
    Ok(Route {
        destination: destination.parse().map_err(|_| wrong())?,
        gateway: Some(gateway.parse().map_err(|_| wrong())?),
        metric,
        route_type: None,
    })
}

/// Whether the routes of `network` are ones a place can have: each has a
/// gateway in one of the network's subnets of its family, and on a
/// network inside the machine that gateway is the network's own, since
/// its members have no router but that.
///
/// # Errors
///
/// The first route that is not.
pub fn check_routes(network: &Network, driver: Driver) -> Result<(), String> {
    if network.routes.len() > ROUTES_MAX {
        return Err(format!("a network has at most {ROUTES_MAX} routes"));
    }
    for route in &network.routes {
        if route.route_type.as_deref().is_some_and(|kind| kind != "unicast") {
            return Err(format!(
                "the route to {} is of the type {}, and only unicast routes are available",
                route.destination,
                route.route_type.as_deref().unwrap_or_default()
            ));
        }
        let Some(gateway) = route.gateway else {
            return Err(format!("the route to {} has no gateway", route.destination));
        };
        if route.destination.address.is_ipv4() != gateway.is_ipv4() {
            return Err(format!(
                "the route to {} goes through {gateway}, which is of the other IP version",
                route.destination
            ));
        }
        let subnet: Option<&Cidr> =
            network.subnets.iter().map(|subnet| &subnet.subnet).find(|s| s.contains(gateway));
        let Some(subnet) = subnet else {
            return Err(format!(
                "the route to {} goes through {gateway}, which is in none of the network's subnets",
                route.destination
            ));
        };
        let own = subnet.first_host();
        if driver == Driver::Bridge && own != Some(gateway) {
            return Err(format!(
                "the route to {} goes through {gateway}, which is not the network's gateway: the \
                 members of a network inside the machine have no router but its gateway",
                route.destination
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(driver: &str, options: &[(&str, &str)]) -> Network {
        Network {
            driver: driver.into(),
            options: options.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
            ..Network::default()
        }
    }

    #[test]
    fn the_modes_are_each_drivers_and_the_refused_ones_say_why() {
        let mode = |driver: &str, mode: &str| settings(&network(driver, &[("mode", mode)]));
        assert_eq!(
            mode("macvlan", "private").unwrap().driver,
            Driver::Lan(Lan::Macvlan(MacvlanMode::Private))
        );
        assert_eq!(
            mode("macvlan", "vepa").unwrap().driver,
            Driver::Lan(Lan::Macvlan(MacvlanMode::Vepa))
        );
        assert_eq!(mode("ipvlan", "l3").unwrap().driver, Driver::Lan(Lan::Ipvlan(IpvlanMode::L3)));
        assert_eq!(mode("bridge", "bridge").unwrap().driver, Driver::Bridge);
        assert!(mode("macvlan", "passthru").unwrap_err().contains("passthru is not available"));
        assert!(mode("ipvlan", "l3s").unwrap_err().contains("l3s is not available"));
        assert!(mode("macvlan", "l2").unwrap_err().contains("bridge, private and vepa"));
        assert!(mode("ipvlan", "bridge").unwrap_err().contains("l2 and l3"));
        assert!(mode("bridge", "private").unwrap_err().contains("bridge is its only mode"));
        assert!(settings(&network("calico", &[])).unwrap_err().contains("no driver plugin"));
        // The default mode of each.
        assert_eq!(
            settings(&network("macvlan", &[])).unwrap().driver,
            Driver::Lan(Lan::Macvlan(MacvlanMode::Bridge))
        );
        assert_eq!(
            settings(&network("ipvlan", &[])).unwrap().driver,
            Driver::Lan(Lan::Ipvlan(IpvlanMode::L2))
        );
        assert_eq!(settings(&network("", &[])).unwrap().driver, Driver::Bridge);
    }

    #[test]
    fn the_numbers_and_flags_are_checked_where_they_are_read() {
        let one = |key: &str, value: &str| settings(&network("bridge", &[(key, value)]));
        let set = settings(&network(
            "bridge",
            &[
                ("mtu", "1400"),
                ("metric", "250"),
                ("no_default_route", "true"),
                ("isolate", "strict"),
            ],
        ))
        .unwrap();
        assert_eq!((set.mtu, set.metric, set.no_default_route), (1400, Some(250), true));
        assert_eq!(
            one("mtu", "1279").unwrap_err(),
            "invalid mtu \"1279\": it is a number from 1280 to 65520"
        );
        assert!(one("mtu", "65521").is_err() && one("mtu", "big").is_err());
        assert!(one("metric", "-1").unwrap_err().contains("invalid metric"));
        assert!(one("no_default_route", "yes").unwrap_err().contains("true or false"));
        assert!(one("isolate", "maybe").unwrap_err().contains("true, false or strict"));
        assert_eq!(one("vlan", "7").unwrap_err(), "use a macvlan network on a VLAN interface");
        let other = one("vrf", "x").unwrap_err();
        assert!(other.contains("the bridge option vrf is not available"), "{other}");
        // `isolate` is a bridge's alone.
        let lan = settings(&network("macvlan", &[("isolate", "true")]));
        assert!(lan.unwrap_err().contains("the macvlan option isolate"));
    }

    #[test]
    fn a_route_is_a_destination_a_gateway_and_maybe_a_metric() {
        let route = parse_route("10.1.0.0/16,10.89.0.1,7").unwrap();
        assert_eq!(route.destination.to_string(), "10.1.0.0/16");
        assert_eq!((route.gateway, route.metric), (Some("10.89.0.1".parse().unwrap()), Some(7)));
        assert_eq!(parse_route("fd00:5::/64, fd00:89::1").unwrap().metric, None);
        for bad in [
            "",
            "10.1.0.0/16",
            "10.1.0.0,10.89.0.1",
            "10.1.0.0/16,gw",
            "a,b,c,d",
            "10.1.0.0/16,10.89.0.1,x",
        ] {
            let why = parse_route(bad).unwrap_err();
            assert!(why.contains("DEST,GATEWAY[,METRIC]"), "{bad}: {why}");
        }
    }
}
