// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fixtures are written by hand from the Go types Podman marshals and
//! unmarshals (`go.podman.io/common` v0.70.0, under `libnetwork/`) and
//! from netavark 2.1.0's `src/network/types.rs`; each test says the file
//! and the type its fixture follows. The kernel is a fake that records
//! each call into a log it shares with the fake name server, so that the
//! order of the steps, and of what is taken back, is the log's.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::net::{IpAddr, Ipv4Addr};
use std::rc::Rc;

use radix_abi::process::NamespaceKind;
use serde_json::{Value, json};

use super::setup::{self, Names, mac_address};
use super::types::{CreateConfig, Failure, Options};
use super::{Command, create, parse, run};
use crate::args::Args;
use crate::hull::assemble::{Failed, Spaces};
use crate::hull::network::Prefixes;
use crate::hull::places::{Lan, Link, PlaceSpec, Route, SegmentSpec};
use crate::hull::plan::{Protocol, Publish};
use crate::hull_dns::files::{self, Entry};

type Log = Rc<RefCell<Vec<String>>>;

/// The kernel, as far as a network's setup uses it. A call that is in
/// `fail` fails; `publish` fails at the given count of its calls.
struct Fake {
    log: Log,
    fail: Vec<&'static str>,
    publishes_allowed: usize,
    /// The places the space has, in the order of their numbers.
    links: Vec<Link>,
    /// The segments made, by the slot that holds each.
    segments: BTreeMap<u32, SegmentSpec>,
    /// The address `join_place` gives where none is asked for.
    give: Ipv4Addr,
    next: u32,
    next_index: u32,
    /// What `namespace_of` fails with when it is in `fail`.
    namespace_error: &'static str,
}

impl Fake {
    fn new(log: &Log) -> Fake {
        Fake {
            log: log.clone(),
            fail: Vec::new(),
            publishes_allowed: usize::MAX,
            links: Vec::new(),
            segments: BTreeMap::new(),
            give: Ipv4Addr::new(10, 89, 1, 2),
            next: 10,
            next_index: 2,
            namespace_error: "namespace_of refused",
        }
    }

    fn call(&mut self, text: String, name: &'static str) -> Result<(), Failed> {
        self.log.borrow_mut().push(text);
        if self.fail.contains(&name) { Err(format!("{name} refused")) } else { Ok(()) }
    }

    fn slot(&mut self) -> u32 {
        self.next += 1;
        self.next
    }
}

impl Spaces for Fake {
    fn namespace_of(&mut self, pid: u64, kind: NamespaceKind) -> Result<u32, Failed> {
        assert!(matches!(kind, NamespaceKind::Network));
        self.call(format!("namespace_of {pid}"), "namespace_of")
            .map_err(|_| self.namespace_error.to_owned())?;
        Ok(self.slot())
    }

    fn open_segment(&mut self, _: &str, _: &Prefixes) -> Result<u32, Failed> {
        panic!("hull-network makes its segments with make_segment")
    }

    fn join_segment(&mut self, _: u32, _: u32, _: &[u8], _: &[u8]) -> Result<(), Failed> {
        panic!("hull-network joins with join_place")
    }

    fn publish(&mut self, _: u32, port: &Publish) -> Result<(), Failed> {
        let allowed = self.publishes_allowed;
        self.log.borrow_mut().push(format!("publish {} {}", port.protocol.name(), port.host));
        if allowed == 0 {
            return Err("the port is taken".into());
        }
        self.publishes_allowed = allowed.saturating_sub(1);
        Ok(())
    }

    fn unpublish(
        &mut self,
        _: u32,
        protocol: Protocol,
        host: u16,
        _: Option<IpAddr>,
    ) -> Result<(), Failed> {
        self.log.borrow_mut().push(format!("unpublish {} {host}", protocol.name()));
        Ok(())
    }

    fn make_segment(&mut self, spec: &SegmentSpec) -> Result<u32, Failed> {
        self.call(
            format!(
                "make_segment {} lan={:?} internal={} dhcp={} mtu={} parent={:?} v4={:?} gw={:?}",
                spec.name,
                spec.lan,
                spec.internal,
                spec.dhcp,
                spec.mtu,
                spec.parent,
                spec.v4,
                spec.v4_gateway
            ),
            "make_segment",
        )?;
        let slot = self.slot();
        self.segments.insert(slot, spec.clone());
        Ok(slot)
    }

    fn join_place(&mut self, _: u32, segment: u32, place: &PlaceSpec) -> Result<u32, Failed> {
        self.call(
            format!(
                "join_place {} metric={} v4={:?} v6={:?} mac={:?}{}",
                place.name,
                place.metric,
                place.v4,
                place.v6,
                place.mac,
                if place.no_default_route { " no_default_route" } else { "" }
            ),
            "join_place",
        )?;
        let spec = self.segments[&segment].clone();
        let index = self.next_index;
        self.next_index += 1;
        let v4 = place.v4.or_else(|| (!spec.dhcp).then_some(self.give));
        let mac = place.mac.unwrap_or(if spec.lan.is_some() { [2, 0, 0, 0, 0, 9] } else { [0; 6] });
        self.links.push(Link {
            index,
            name: place.name.clone(),
            segment: spec.name,
            macvlan: matches!(spec.lan, Some(Lan::Macvlan(_))),
            lan: spec.lan.is_some(),
            internal: spec.internal,
            v4,
            v6: place.v6,
            mac,
            ..Link::default()
        });
        Ok(index)
    }

    fn leave_place(&mut self, _: u32, index: u32) -> Result<(), Failed> {
        self.call(format!("leave_place {index}"), "leave_place")?;
        self.links.retain(|link| link.index != index);
        Ok(())
    }

    fn set_routes(&mut self, _: u32, index: u32, routes: &[Route]) -> Result<(), Failed> {
        let shown: Vec<String> = routes
            .iter()
            .map(|r| format!("{}/{} via {} metric {}", r.to, r.prefix, r.via, r.metric))
            .collect();
        self.call(format!("set_routes {index} {shown:?}"), "set_routes")
    }

    fn places(&mut self, _: u32) -> Result<Vec<Link>, Failed> {
        self.call("places".into(), "places")?;
        Ok(self.links.clone())
    }

    fn set_place_address(
        &mut self,
        _: u32,
        index: u32,
        lease: Option<(Ipv4Addr, u8, Option<Ipv4Addr>)>,
    ) -> Result<(), Failed> {
        self.call(format!("set_place_address {index} {lease:?}"), "set_place_address")
    }

    fn close(&mut self, _: u32) {
        self.log.borrow_mut().push("close".into());
    }
}

/// The name server, as far as `hull-network` reaches it.
struct FakeNames {
    log: Log,
    fail_add: bool,
    fail_refresh: bool,
    added: Vec<Entry>,
}

impl FakeNames {
    fn new(log: &Log) -> FakeNames {
        FakeNames { log: log.clone(), fail_add: false, fail_refresh: false, added: Vec::new() }
    }
}

impl Names for FakeNames {
    fn add(&mut self, network: &files::Network, entry: Entry) -> Result<(), String> {
        let files::Network { name, segment, subnets, gateways, servers, .. } = network;
        self.log.borrow_mut().push(format!(
            "names add {name} {segment} {subnets:?} {gateways:?} {servers:?} {}",
            entry.id
        ));
        if self.fail_add {
            return Err("the folder is read-only".into());
        }
        self.added.push(entry);
        Ok(())
    }

    fn remove(&mut self, network: &str, id: &str) -> Result<(), String> {
        self.log.borrow_mut().push(format!("names remove {network} {id}"));
        Ok(())
    }

    fn set_servers(&mut self, network: &str, servers: &[IpAddr]) -> Result<bool, String> {
        self.log.borrow_mut().push(format!("names servers {network} {servers:?}"));
        Ok(true)
    }

    fn refresh(&mut self, network: &str, start: bool) -> Result<(), String> {
        self.log.borrow_mut().push(format!("names refresh {network} {start}"));
        if self.fail_refresh { Err("it would not start".into()) } else { Ok(()) }
    }
}

const ID: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// `CreateConfigOptions` of `libnetwork/netavark/config.go`
/// (`networkCreate`), holding a `types.Network` of
/// `libnetwork/types/network.go` as `podman network create lab` makes it
/// before netavark fills it in: Go writes `created` as the zero time and
/// leaves out what is empty (`omitempty`), and writes `null` for a nil
/// list in `used`.
fn create_input(network: &Value, used: &Value, options: &Value) -> String {
    json!({"network": network, "used": used, "options": options}).to_string()
}

fn podman_network(extra: &Value) -> Value {
    let mut network = json!({
        "name": "lab", "id": ID, "driver": "bridge", "created": "0001-01-01T00:00:00Z",
        "ipv6_enabled": false, "internal": false, "dns_enabled": true
    });
    for (key, value) in extra.as_object().unwrap() {
        network[key] = value.clone();
    }
    network
}

fn pools() -> Value {
    // `[]config.SubnetPool` of `pkg/config/config.go`: `base` is a
    // `types.IPNet`, which marshals as text.
    json!([{"base": "10.89.0.0/16", "size": 24}, {"base": "10.90.0.0/15", "size": 24}])
}

fn made(network: &Value, used: &Value, check: bool) -> Result<Value, String> {
    let options = json!({"subnet_pools": pools(), "default_interface_name": "podman",
                         "check_used_subnets": check});
    let config: CreateConfig = serde_json::from_str(&create_input(network, used, &options))
        .map_err(|error| error.to_string())?;
    let mut random = counting();
    let network =
        create::create(config, "2026-12-05T10:00:00Z", &mut random, &|| Some("net0".to_string()))?;
    Ok(serde_json::to_value(network).unwrap())
}

fn counting() -> impl FnMut() -> u8 {
    let mut n = 0u8;
    move || {
        n = n.wrapping_add(1);
        n
    }
}

fn nothing_used() -> Value {
    json!({"interfaces": null, "names": {}, "subnets": null})
}

// ---- create ----

#[test]
fn create_fills_in_the_interface_the_subnet_and_the_gateway() {
    let network = made(&podman_network(&json!({})), &nothing_used(), true).unwrap();
    assert_eq!(network["network_interface"], "podman1");
    assert_eq!(network["subnets"], json!([{"subnet": "10.89.0.0/24", "gateway": "10.89.0.1"}]));
    assert_eq!(network["ipam_options"], json!({"driver": "host-local"}));
    assert_eq!(network["created"], "2026-12-05T10:00:00Z");
    assert_eq!(network["dns_enabled"], true);
    assert_eq!(network["ipv6_enabled"], false);
    // What Go reads back is exactly the fields of `types.Network`.
    let allowed = [
        "name",
        "id",
        "driver",
        "network_interface",
        "created",
        "subnets",
        "routes",
        "ipv6_enabled",
        "internal",
        "dns_enabled",
        "network_dns_servers",
        "labels",
        "options",
        "ipam_options",
    ];
    for key in network.as_object().unwrap().keys() {
        assert!(allowed.contains(&key.as_str()), "{key}");
    }
}

#[test]
fn create_takes_the_first_interface_and_subnet_that_are_free() {
    let used = json!({
        "interfaces": ["podman0", "podman1", "podman3"],
        "names": {"podman": ID, "podman2": ID},
        "subnets": ["10.89.0.0/24", "10.89.1.128/25", "192.168.0.0/16"]
    });
    let network = made(&podman_network(&json!({})), &used, true).unwrap();
    // podman1 and podman3 are interfaces, podman2 is a network's name.
    assert_eq!(network["network_interface"], "podman4");
    // 10.89.0.0/24 is used and 10.89.1.0/24 holds a used /25.
    assert_eq!(network["subnets"][0]["subnet"], "10.89.2.0/24");
    // Without the check of the used subnets, the first one is taken.
    let network = made(&podman_network(&json!({})), &used, false).unwrap();
    assert_eq!(network["subnets"][0]["subnet"], "10.89.0.0/24");
}

#[test]
fn create_adds_an_ipv6_subnet_of_fd00_when_it_is_asked_for() {
    let network =
        made(&podman_network(&json!({"ipv6_enabled": true})), &nothing_used(), true).unwrap();
    let subnets = network["subnets"].as_array().unwrap();
    assert_eq!(subnets.len(), 2);
    assert_eq!(subnets[0]["subnet"], "10.89.0.0/24");
    assert_eq!(subnets[1]["subnet"], "fd01:203:405:607::/64");
    assert_eq!(subnets[1]["gateway"], "fd01:203:405:607::1");
    // A subnet of IPv6 alone given still gets an IPv4 one: a segment has
    // both prefixes or the default's.
    let given = json!({"subnets": [{"subnet": "fd00:99::/64"}]});
    let network = made(&podman_network(&given), &nothing_used(), true).unwrap();
    assert_eq!(network["ipv6_enabled"], true);
    assert_eq!(network["subnets"][1]["subnet"], "10.89.0.0/24");
}

#[test]
fn create_keeps_a_name_for_the_segment_that_is_one_and_the_dockers_option_for_it() {
    let given = json!({"network_interface": "br-lab"});
    let network = made(&podman_network(&given), &nothing_used(), true).unwrap();
    assert_eq!(network["network_interface"], "br-lab");
    let docker = json!({"options": {"com.docker.network.bridge.name": "dock0"}});
    let network = made(&podman_network(&docker), &nothing_used(), true).unwrap();
    assert_eq!(network["network_interface"], "dock0");
    assert!(network.get("options").is_none());
    let taken = json!({"interfaces": ["br-lab"], "names": {}, "subnets": []});
    let why = made(&podman_network(&given), &taken, true).unwrap_err();
    assert_eq!(why, "bridge name br-lab already in use");
}

#[test]
fn create_refuses_what_a_segment_cannot_be_and_says_why() {
    let refused = |extra: Value| made(&podman_network(&extra), &nothing_used(), true).unwrap_err();
    assert!(refused(json!({"driver": "calico"})).contains("no driver plugin is run"));
    assert!(refused(json!({"ipam_options": {"driver": "dhcp"}})).contains("macvlan networks only"));
    assert!(refused(json!({"ipam_options": {"driver": "none"}})).contains("none is not available"));
    assert!(refused(json!({"options": {"vrf": "x"}})).contains("bridge option vrf"));
    let two = json!({"subnets": [{"subnet": "10.89.5.0/24"}, {"subnet": "10.89.6.0/24"}]});
    assert!(refused(two).contains("one IPv4 subnet and one IPv6 subnet at most"));
    let gateway = json!({"subnets": [{"subnet": "10.89.5.0/24", "gateway": "10.89.5.9"}]});
    assert!(refused(gateway).contains("is not the first address of subnet 10.89.5.0/24"));
    let tight = json!({"subnets": [{"subnet": "10.89.5.0/31"}]});
    assert!(refused(tight).contains("has a prefix length that is not from 1 to 30"));
    let servers = json!({"dns_enabled": false, "network_dns_servers": ["10.0.0.1"]});
    assert_eq!(
        refused(servers),
        "cannot set NetworkDNSServers if DNS is not enabled for the network"
    );
}

#[test]
fn a_bridge_network_takes_internal_mtu_metric_routes_and_the_options_that_change_nothing() {
    let options = json!({"mtu": "1400", "metric": "250", "no_default_route": "true",
                         "isolate": "strict", "mode": "bridge"});
    let given = json!({"internal": true, "options": options});
    let network = made(&podman_network(&given), &nothing_used(), true).unwrap();
    assert_eq!(network["internal"], true);
    assert_eq!(network["options"]["mtu"], "1400");
    // The gateway of the subnet is the one next hop a route has inside
    // the machine, and a metric is optional.
    let route = json!({"routes": [{"destination": "10.1.0.0/16", "gateway": "10.89.5.1", "metric": 7}],
                       "subnets": [{"subnet": "10.89.5.0/24"}]});
    let network = made(&podman_network(&route), &nothing_used(), true).unwrap();
    assert_eq!(network["routes"][0]["destination"], "10.1.0.0/16");
}

#[test]
fn a_bridge_network_refuses_the_options_it_cannot_have_in_netavarks_words() {
    let refused = |options: Value| {
        made(&podman_network(&json!({"options": options})), &nothing_used(), true).unwrap_err()
    };
    assert_eq!(refused(json!({"vlan": "7"})), "use a macvlan network on a VLAN interface");
    assert!(refused(json!({"mtu": "1279"})).contains("invalid mtu"));
    assert!(refused(json!({"metric": "x"})).contains("invalid metric"));
    assert!(refused(json!({"mode": "private"})).contains("bridge is its only mode"));
    assert!(refused(json!({"isolate": "x"})).contains("invalid isolate"));
    assert!(refused(json!({"no_default_route": "1"})).contains("true or false"));
    // Routes come from Podman's --route, and netavark has no option of
    // that name.
    let option = refused(json!({"routes": "10.1.0.0/16,10.89.5.1"}));
    assert!(option.contains("the bridge option routes is not available"), "{option}");
    let routed = |extra: Value| made(&podman_network(&extra), &nothing_used(), true).unwrap_err();
    let outside = json!({"routes": [{"destination": "10.1.0.0/16", "gateway": "10.99.0.1"}]});
    assert!(routed(outside).contains("in none of the network's subnets"));
    let member = json!({"routes": [{"destination": "10.1.0.0/16", "gateway": "10.89.5.9"}],
                        "subnets": [{"subnet": "10.89.5.0/24"}]});
    assert!(routed(member).contains("not the network's gateway"));
    let blank = json!({"routes": [{"destination": "10.1.0.0/16"}]});
    assert!(routed(blank).contains("has no gateway"));
    let many: Vec<Value> = (0..17)
        .map(|n| json!({"destination": format!("10.{}.0.0/16", n + 1), "gateway": "10.89.5.1"}))
        .collect();
    let too_many = json!({"routes": many, "subnets": [{"subnet": "10.89.5.0/24"}]});
    assert!(routed(too_many).contains("at most 16 routes"));
}

fn lan(driver: &str, extra: &Value) -> Result<Value, String> {
    let mut given = json!({"driver": driver, "dns_enabled": true,
        "subnets": [{"subnet": "192.168.77.0/24", "gateway": "192.168.77.1"}]});
    for (key, value) in extra.as_object().unwrap() {
        given[key] = value.clone();
    }
    made(&podman_network(&given), &nothing_used(), true)
}

#[test]
fn a_lan_network_is_on_the_parent_with_the_lans_prefix_and_no_name_server() {
    let network = lan("macvlan", &json!({"options": {"mode": "private", "mtu": "1400"}})).unwrap();
    assert_eq!(network["driver"], "macvlan");
    // The parent is the interface of the default route when none is given.
    assert_eq!(network["network_interface"], "net0");
    assert_eq!(network["dns_enabled"], false);
    assert_eq!(
        network["subnets"],
        json!([{"subnet": "192.168.77.0/24", "gateway": "192.168.77.1"}])
    );
    assert_eq!(network["ipam_options"], json!({"driver": "host-local"}));
    // `-o parent` is the network's interface, and no option of its own.
    let named = lan("ipvlan", &json!({"options": {"parent": "net1", "mode": "l3"}})).unwrap();
    assert_eq!(named["network_interface"], "net1");
    assert_eq!(named["options"], json!({"mode": "l3"}));
    // A VLAN interface is a name like any other.
    assert_eq!(
        lan("macvlan", &json!({"network_interface": "net0.7"})).unwrap()["network_interface"],
        "net0.7"
    );
    // A subnet with no gateway gives its containers no default route, as
    // netavark's.
    let no_gateway = json!({"subnets": [{"subnet": "192.168.77.0/24"}]});
    assert_eq!(lan("macvlan", &no_gateway).unwrap()["ipam_options"]["driver"], "host-local");
    // A macvlan network with no subnet takes its addresses from the LAN's
    // DHCP server, asked for or not, as netavark chooses.
    for asked in [json!({}), json!({"driver": "dhcp"})] {
        let dhcp = json!({"ipam_options": asked, "subnets": []});
        let network = lan("macvlan", &dhcp).unwrap();
        assert_eq!(network["ipam_options"], json!({"driver": "dhcp"}));
        assert!(network.get("subnets").is_none(), "{network}");
    }
}

#[test]
fn a_lan_network_refuses_what_netavark_or_dukovo_cannot_give_it_and_says_why() {
    let refused = |driver: &str, extra: Value| lan(driver, &extra).unwrap_err();
    let mode = |driver: &str, mode: &str| refused(driver, json!({"options": {"mode": mode}}));
    assert!(mode("macvlan", "passthru").contains("macvlan mode passthru is not available"));
    assert!(mode("ipvlan", "l3s").contains("ipvlan mode l3s is not available"));
    assert!(mode("macvlan", "l3").contains("invalid macvlan mode"));
    assert!(mode("ipvlan", "private").contains("invalid ipvlan mode"));
    // An ipvlan network with no subnet would be on DHCP too, which it
    // cannot be.
    for dhcp in [json!({"ipam_options": {"driver": "dhcp"}, "subnets": []}), json!({"subnets": []})]
    {
        let why = refused("ipvlan", dhcp);
        assert!(why.starts_with("ipam driver dhcp is not supported with ipvlan"), "{why}");
        assert!(why.contains("DHCP server cannot tell the containers apart"), "{why}");
    }
    let both = refused("macvlan", json!({"ipam_options": {"driver": "dhcp"}}));
    assert!(both.starts_with("ipam driver dhcp set but subnets are set"), "{both}");
    assert!(refused("macvlan", json!({"internal": true})).contains("no internal form"));
    assert!(refused("macvlan", json!({"options": {"vlan": "7"}})).contains("VLAN interface"));
    // The LAN's prefix is given for host-local addresses: there is no
    // default one.
    let bare = json!({"ipam_options": {"driver": "host-local"}, "subnets": []});
    let why = refused("macvlan", bare);
    assert!(
        why.starts_with(
            "macvlan driver needs at least one subnet specified when the host-local ipam driver \
             is set"
        ),
        "{why}"
    );
    let outside = json!({"subnets": [{"subnet": "192.168.77.0/24", "gateway": "192.168.78.1"}]});
    assert!(refused("ipvlan", outside).contains("is not a host of subnet"));
    let v6 = json!({"ipv6_enabled": true});
    assert!(refused("macvlan", v6).contains("needs an IPv6 subnet"));
    let parent = json!({"network_interface": "a/b"});
    assert!(refused("macvlan", parent).contains("the parent interface"));
    let mut random = counting();
    let config: CreateConfig = serde_json::from_str(&create_input(
        &podman_network(&json!({"driver": "macvlan", "subnets": [{"subnet": "192.168.77.0/24", "gateway": "192.168.77.1"}]})),
        &nothing_used(),
        &json!({"subnet_pools": pools(), "default_interface_name": "podman", "check_used_subnets": true}),
    ))
    .unwrap();
    let why = create::create(config, "", &mut random, &|| None).unwrap_err();
    assert!(why.contains("no default route to take one from"), "{why}");
}

#[test]
fn the_parent_of_a_lan_network_is_the_interface_of_the_first_default_route() {
    let header =
        "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n";
    let routes = format!(
        "{header}net1\t0050A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n\
         net0\t00000000\t0150A8C0\t0003\t0\t0\t0\t00000000\t0\t0\t0\n"
    );
    assert_eq!(super::default_interface(&routes).as_deref(), Some("net0"));
    assert_eq!(super::default_interface(header), None);
    assert_eq!(super::default_interface(""), None);
}

#[test]
fn create_refuses_a_name_that_is_no_segments_with_the_text_hull_uses() {
    let why = made(
        &podman_network(&json!({"network_interface": "an-interface-name-too-long"})),
        &nothing_used(),
        true,
    )
    .unwrap_err();
    assert!(
        why.starts_with(
            "the network interface has 'an-interface-name-too-long', which is no name of a segment"
        ),
        "{why}"
    );
    let why = made(&podman_network(&json!({"network_interface": "br:0"})), &nothing_used(), true)
        .unwrap_err();
    assert!(why.contains("no name of a segment"), "{why}");
}

#[test]
fn create_tells_a_network_that_exists_in_the_words_podman_looks_for() {
    let used = json!({"interfaces": [], "names": {"lab": ID}, "subnets": []});
    // `strings.Contains(err.Error(), "network already exists")` in
    // `libnetwork/netavark/config.go`.
    assert!(
        made(&podman_network(&json!({})), &used, true)
            .unwrap_err()
            .contains("network already exists")
    );
    let why = made(&podman_network(&json!({"id": "abc"})), &nothing_used(), true).unwrap_err();
    assert!(why.contains("64 hexadecimal digits"), "{why}");
    let used = json!({"interfaces": [], "names": {}, "subnets": ["10.89.0.0/16"]});
    let given = json!({"subnets": [{"subnet": "10.89.4.0/24"}]});
    assert_eq!(
        made(&podman_network(&given), &used, true).unwrap_err(),
        "subnet 10.89.4.0/24 is already used on the host or by another config"
    );
    // Podman's default network is made with the check turned off.
    assert!(made(&podman_network(&given), &used, false).is_ok());
}

// ---- setup and teardown ----

/// `netavarkOptions` of `libnetwork/netavark/run.go`: `types.NetworkOptions`
/// (`libnetwork/types/network.go`), whose `networks` is a list of
/// `NamedPerNetworkOptions`, with `PerNetworkOptions` flattened into it,
/// and `network_info`, a map of `types.Network`, as Podman keeps them.
fn setup_input(extra: &Value) -> String {
    let mut options = json!({
        "container_id": "ABCDEF0123456789",
        "container_name": "Web",
        "container_hostname": "web",
        "port_mappings": [
            {"host_ip": "", "container_port": 80, "host_port": 8080, "range": 2, "protocol": "tcp"},
            {"host_ip": "127.0.0.1", "container_port": 53, "host_port": 5353, "range": 1, "protocol": "udp"}
        ],
        "networks": [{
            "name": "lab", "static_ips": ["10.89.1.7"], "aliases": ["Site", "web"],
            "interface_name": "eth0"
        }],
        "network_info": {"lab": {
            "name": "lab", "id": ID, "driver": "bridge", "network_interface": "podman1",
            "created": "2026-12-05T10:00:00Z", "ipv6_enabled": false, "internal": false,
            "dns_enabled": true,
            "subnets": [{"subnet": "10.89.1.0/24", "gateway": "10.89.1.1"}],
            "ipam_options": {"driver": "host-local"}
        }}
    });
    for (key, value) in extra.as_object().unwrap() {
        options[key] = value.clone();
    }
    options.to_string()
}

fn options(input: &str) -> Options {
    serde_json::from_str(input).unwrap()
}

fn rig() -> (Log, Fake, FakeNames) {
    let log: Log = Rc::default();
    (log.clone(), Fake::new(&log), FakeNames::new(&log))
}

fn lines(log: &Log) -> Vec<String> {
    log.borrow().clone()
}

#[test]
fn setup_puts_the_container_on_its_segment_and_answers_as_netavark_does() {
    let (log, mut sys, mut names) = rig();
    let got = setup::setup(
        &mut sys,
        Some(&mut names),
        "/proc/77/ns/net",
        5,
        &options(&setup_input(&json!({}))),
    )
    .unwrap();
    // `map[string]types.StatusBlock`, whose JSON is the keys of
    // `StatusBlock`, `NetInterface` and `NetAddress` in
    // `libnetwork/types/network.go`.
    assert_eq!(
        serde_json::to_value(&got).unwrap(),
        json!({"lab": {
            "interfaces": {"eth0": {
                "subnets": [{"ipnet": "10.89.1.7/24", "gateway": "10.89.1.1"}],
                "mac_address": "0a:58:0a:59:01:07"
            }},
            "dns_server_ips": ["10.89.1.1"],
            "dns_search_domains": ["dns.podman"]
        }})
    );
    assert_eq!(
        lines(&log),
        [
            "namespace_of 77",
            "places",
            "make_segment podman1 lan=None internal=false dhcp=false mtu=0 parent=\"\" v4=Some((10.89.1.0, 24)) gw=None",
            "join_place eth0 metric=100 v4=Some(10.89.1.7) v6=None mac=None",
            "close",
            "places",
            "publish tcp 8080",
            "publish tcp 8081",
            "publish udp 5353",
            "names add lab podman1 [\"10.89.1.0/24\"] [10.89.1.1] [] abcdef0123456789",
            "names refresh lab true",
            "close",
        ]
    );
    // The line the name server reads: lower case, the container's name
    // first, an alias once.
    assert_eq!(names.added[0].names, ["web", "site"]);
    assert_eq!(names.added[0].v4, [Ipv4Addr::new(10, 89, 1, 7)]);
}

#[test]
fn a_mac_address_is_made_from_the_ipv4_address_and_is_locally_administered() {
    let mac = mac_address(Ipv4Addr::new(10, 89, 1, 7));
    assert_eq!(mac, "0a:58:0a:59:01:07");
    let first = u8::from_str_radix(&mac[..2], 16).unwrap();
    assert_eq!(first & 0b10, 0b10, "locally administered");
    assert_eq!(first & 0b01, 0, "unicast");
}

#[test]
fn a_port_with_an_address_is_published_on_it_and_all_zero_is_all() {
    let (log, mut sys, _) = rig();
    let input = setup_input(&json!({"port_mappings": [
        {"host_ip": "0.0.0.0", "container_port": 80, "host_port": 8080, "range": 0, "protocol": ""},
        {"host_ip": "127.0.0.1", "container_port": 81, "host_port": 8081, "range": 1, "protocol": "tcp,udp"}
    ]}));
    let plan = options(&input);
    setup::setup(&mut sys, None, "/proc/self/ns/net", 5, &plan).unwrap();
    assert_eq!(
        lines(&log)[6..10],
        ["publish tcp 8080", "publish tcp 8081", "publish udp 8081", "close"]
    );
}

#[test]
fn a_failed_join_leaves_nothing_to_take_back() {
    let (log, mut sys, mut names) = rig();
    sys.fail = vec!["join_place"];
    let why = setup::setup(
        &mut sys,
        Some(&mut names),
        "/proc/9/ns/net",
        5,
        &options(&setup_input(&json!({}))),
    )
    .unwrap_err();
    assert_eq!(why, "join_place refused");
    assert_eq!(
        lines(&log),
        [
            "namespace_of 9",
            "places",
            "make_segment podman1 lan=None internal=false dhcp=false mtu=0 parent=\"\" v4=Some((10.89.1.0, 24)) gw=None",
            "join_place eth0 metric=100 v4=Some(10.89.1.7) v6=None mac=None",
            "close",
            "close"
        ]
    );
}

#[test]
fn a_port_that_cannot_be_published_takes_the_place_and_the_earlier_ports_back() {
    let (log, mut sys, mut names) = rig();
    sys.publishes_allowed = 2;
    let why = setup::setup(
        &mut sys,
        Some(&mut names),
        "/proc/9/ns/net",
        5,
        &options(&setup_input(&json!({}))),
    )
    .unwrap_err();
    assert_eq!(why, "the port is taken");
    assert_eq!(
        lines(&log)[6..],
        [
            "publish tcp 8080",
            "publish tcp 8081",
            "publish udp 5353",
            // The earlier ports, the last first, then the place.
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_place 2",
            "close"
        ]
    );
    assert!(sys.links.is_empty());
}

#[test]
fn a_name_server_that_cannot_be_written_takes_the_ports_and_the_place_back_in_reverse() {
    let (log, mut sys, mut names) = rig();
    names.fail_add = true;
    let why = setup::setup(
        &mut sys,
        Some(&mut names),
        "/proc/9/ns/net",
        5,
        &options(&setup_input(&json!({}))),
    )
    .unwrap_err();
    assert_eq!(why, "error while applying dns entries: the folder is read-only");
    assert_eq!(
        lines(&log)[9..],
        [
            "names add lab podman1 [\"10.89.1.0/24\"] [10.89.1.1] [] abcdef0123456789",
            "unpublish udp 5353",
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_place 2",
            "close"
        ]
    );
}

#[test]
fn a_name_server_that_cannot_start_loses_the_line_just_written_then_the_rest() {
    let (log, mut sys, mut names) = rig();
    names.fail_refresh = true;
    let why = setup::setup(
        &mut sys,
        Some(&mut names),
        "/proc/9/ns/net",
        5,
        &options(&setup_input(&json!({}))),
    )
    .unwrap_err();
    assert!(why.contains("it would not start"), "{why}");
    assert_eq!(
        lines(&log)[9..],
        [
            "names add lab podman1 [\"10.89.1.0/24\"] [10.89.1.1] [] abcdef0123456789",
            "names refresh lab true",
            "names remove lab ABCDEF0123456789",
            "unpublish udp 5353",
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_place 2",
            "close"
        ]
    );
}

#[test]
fn a_space_that_cannot_be_opened_touches_nothing_else() {
    let (log, mut sys, mut names) = rig();
    sys.fail = vec!["namespace_of"];
    assert!(
        setup::setup(
            &mut sys,
            Some(&mut names),
            "/proc/9/ns/net",
            5,
            &options(&setup_input(&json!({})))
        )
        .is_err()
    );
    assert_eq!(lines(&log), ["namespace_of 9"]);
    // Nor does a path that is none, or the link of another kind.
    let (log, mut sys, _) = rig();
    let plan = options(&setup_input(&json!({})));
    assert!(
        setup::setup(&mut sys, None, "/tmp/net", 5, &plan)
            .unwrap_err()
            .contains("is not a path Hull can join")
    );
    let why = setup::setup(&mut sys, None, "/proc/9/ns/pid", 5, &plan).unwrap_err();
    assert!(why.contains("'pid' namespace, not its network's"), "{why}");
    assert!(lines(&log).is_empty());
}

#[test]
fn a_container_that_is_on_a_segment_already_is_refused_before_anything_changes() {
    let (log, mut sys, _) = rig();
    sys.links = vec![Link { segment: "podman1".into(), name: "eth0".into(), ..Link::default() }];
    let why = setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&setup_input(&json!({}))))
        .unwrap_err();
    assert_eq!(
        why,
        "container ABCDEF0123456789 is already connected to network lab: network is already \
         connected"
    );
    assert_eq!(lines(&log), ["namespace_of 9", "places", "close"]);
    // A link of the name, on another segment, is taken as well.
    let (log, mut sys, _) = rig();
    sys.links = vec![Link { segment: "podman9".into(), name: "eth0".into(), ..Link::default() }];
    let why = setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&setup_input(&json!({}))))
        .unwrap_err();
    assert!(why.contains("interface eth0 of the container exists already"), "{why}");
    assert_eq!(lines(&log), ["namespace_of 9", "places", "close"]);
}

#[test]
fn what_the_options_ask_that_a_segment_cannot_give_is_refused_before_the_kernel_is_asked() {
    let (log, mut sys, _) = rig();
    let refused = |sys: &mut Fake, extra: Value| {
        setup::setup(sys, None, "/proc/9/ns/net", 5, &options(&setup_input(&extra))).unwrap_err()
    };
    let mac = json!({"networks": [{"name": "lab", "interface_name": "eth0", "static_mac": "aa:bb:cc:dd:ee:ff"}]});
    assert!(refused(&mut sys, mac).contains("a fixed MAC address needs a macvlan network"));
    let outside = json!({"networks": [{"name": "lab", "interface_name": "eth0", "static_ips": ["10.1.1.1"]}]});
    assert_eq!(
        refused(&mut sys, outside),
        "requested static ip 10.1.1.1 not in any subnet on network lab"
    );
    let both = json!({"networks": [{"name": "lab", "interface_name": "eth0", "static_ips": ["10.89.1.7", "10.89.1.8"]}]});
    assert!(refused(&mut sys, both).contains("more than one IPv4 address"));
    let option = json!({"networks": [{"name": "lab", "interface_name": "eth0", "options": {"mtu": "9000"}}]});
    assert!(refused(&mut sys, option).contains("network option mtu"));
    let unnamed = json!({"networks": [{"name": "lab", "interface_name": ""}]});
    assert_eq!(refused(&mut sys, unnamed), "interface name on network lab is empty");
    let sctp = json!({"port_mappings": [{"host_ip": "", "container_port": 1, "host_port": 1, "range": 1, "protocol": "sctp"}]});
    assert!(refused(&mut sys, sctp).contains("protocol sctp"));
    let loop_back = json!({"dns_servers": ["10.89.1.1"]});
    assert!(refused(&mut sys, loop_back).contains("forward queries to itself"));
    assert!(refused(&mut sys, json!({"networks": []})).contains("at least one network"));
    assert!(lines(&log).is_empty(), "{:?}", lines(&log));
}

#[test]
fn a_fixed_mac_address_on_a_bridge_network_is_taken_only_as_the_one_made_from_its_ipv4_address() {
    // Podman's restore asks for the address the container showed at its
    // checkpoint, with the IPv4 address it had.
    let asked = |mac: &str| {
        setup_input(&json!({"networks": [{
            "name": "lab", "static_ips": ["10.89.1.7"], "interface_name": "eth0", "static_mac": mac
        }]}))
    };
    let (log, mut sys, _) = rig();
    let got =
        setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&asked("0A:58:0a:59:01:07")))
            .unwrap();
    let status = serde_json::to_value(&got).unwrap();
    assert_eq!(status["lab"]["interfaces"]["eth0"]["mac_address"], "0a:58:0a:59:01:07");
    let joined = "join_place eth0 metric=100 v4=Some(10.89.1.7) v6=None mac=None".to_string();
    assert!(lines(&log).contains(&joined), "{:?}", lines(&log));
    // Any other address, the one another IPv4 address makes among them, is
    // refused before the kernel is asked.
    let (log, mut sys, _) = rig();
    for other in ["0a:58:0a:59:01:08", "02:42:c0:a8:4d:34"] {
        let why =
            setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&asked(other))).unwrap_err();
        assert_eq!(
            why,
            format!(
                "the MAC address {other} is not 0a:58:0a:59:01:07, the one made from the \
                 container's IPv4 address 10.89.1.7: a link of a bridge network has no MAC \
                 address of its own, and another fixed one needs a macvlan network"
            )
        );
    }
    assert!(lines(&log).is_empty(), "{:?}", lines(&log));
}

#[test]
fn more_ports_than_a_space_publishes_are_refused_with_the_limit_named() {
    let (log, mut sys, _) = rig();
    let refused = |sys: &mut Fake, mappings: Value| {
        let input = setup_input(&json!({ "port_mappings": mappings }));
        setup::setup(sys, None, "/proc/9/ns/net", 5, &options(&input))
    };
    // Each mapping is within the limit, and all of them are not: 20 ports
    // and 13 more, in two protocols each, are 66.
    let two = json!([
        {"host_ip": "", "container_port": 100, "host_port": 8000, "range": 20, "protocol": "tcp,udp"},
        {"host_ip": "", "container_port": 200, "host_port": 9000, "range": 13, "protocol": "tcp,udp"}
    ]);
    let why = refused(&mut sys, two).unwrap_err();
    assert!(why.contains("more than 64 ports"), "{why}");
    // A range that would be 131070 publications is refused before it is
    // spread.
    let wide = json!([{"host_ip": "", "container_port": 1, "host_port": 1, "range": 65535, "protocol": "tcp,udp"}]);
    assert!(refused(&mut sys, wide).unwrap_err().contains("more than 64 ports"));
    assert!(lines(&log).is_empty(), "{:?}", lines(&log));
    // Exactly 64 are published.
    let exact = json!([
        {"host_ip": "", "container_port": 100, "host_port": 8000, "range": 20, "protocol": "tcp,udp"},
        {"host_ip": "", "container_port": 200, "host_port": 9000, "range": 24, "protocol": "tcp"}
    ]);
    refused(&mut sys, exact).unwrap();
    assert_eq!(lines(&log).iter().filter(|line| line.starts_with("publish ")).count(), 64);
}

#[test]
fn a_name_that_could_be_a_path_or_a_line_of_the_name_servers_file_is_never_used() {
    let (log, mut sys, mut names) = rig();
    for bad in ["../escape", ".segments", "a/b", ""] {
        let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
        value["networks"][0]["name"] = json!(bad);
        value["network_info"][bad] = value["network_info"]["lab"].clone();
        let input = value.to_string();
        let plan = options(&input);
        let why = setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &plan).unwrap_err();
        assert!(why.to_lowercase().contains("network name"), "{bad}: {why}");
        // The same name takes nothing off in a teardown, and changes no
        // servers in an update.
        let why =
            setup::teardown(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &plan).unwrap_err();
        assert!(why.to_lowercase().contains("network name"), "{bad}: {why}");
        assert!(setup::update(&mut names, bad, &[]).is_err(), "{bad}");
    }
    assert!(lines(&log).is_empty(), "{:?}", lines(&log));
    // The ID is a line's first column: no space, comma or newline in it.
    for id in ["", "a b", "a,b", "a\nb"] {
        let input = setup_input(&json!({ "container_id": id }));
        let why = setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&input))
            .unwrap_err();
        assert!(why.contains("cannot be a line of the name server's file"), "{id:?}: {why}");
    }
    assert!(lines(&log).is_empty(), "{:?}", lines(&log));
}

#[test]
fn a_network_with_no_dns_gives_the_containers_own_servers_and_no_file() {
    let (log, mut sys, mut names) = rig();
    let mut value: Value =
        serde_json::from_str(&setup_input(&json!({"dns_servers": ["9.9.9.9"]}))).unwrap();
    value["network_info"]["lab"]["dns_enabled"] = json!(false);
    let got =
        setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&value.to_string()))
            .unwrap();
    let status = serde_json::to_value(&got).unwrap();
    assert_eq!(status["lab"]["dns_server_ips"], json!(["9.9.9.9"]));
    assert!(status["lab"].get("dns_search_domains").is_none());
    assert!(!lines(&log).iter().any(|line| line.starts_with("names ")), "{:?}", lines(&log));
}

#[test]
fn a_network_with_no_dns_and_no_servers_asked_for_gives_the_gateways_and_no_search_domain() {
    // The default network: the gateway carries port 53 to the machine's
    // resolver, so that is where the container asks.
    let (log, mut sys, mut names) = rig();
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["network_info"]["lab"]["dns_enabled"] = json!(false);
    value["network_info"]["lab"]["subnets"] =
        json!([{"subnet": "10.89.1.0/24"}, {"subnet": "fd00:89::/64"}]);
    let got =
        setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&value.to_string()))
            .unwrap();
    let status = serde_json::to_value(&got).unwrap();
    assert_eq!(status["lab"]["dns_server_ips"], json!(["10.89.1.1", "fd00:89::1"]));
    assert!(status["lab"].get("dns_search_domains").is_none());
    assert!(!lines(&log).iter().any(|line| line.starts_with("names ")));
}

#[test]
fn an_address_the_kernel_did_not_give_is_a_failure_that_takes_the_place_back() {
    let (log, mut sys, _) = rig();
    // The kernel gives the address asked for; a fake that gives another
    // stands for a kernel that does not.
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["networks"][0]["static_ips"] = json!([]);
    sys.give = Ipv4Addr::new(10, 89, 2, 2);
    let why = setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&value.to_string()))
        .unwrap_err();
    assert!(why.contains("no IPv4 address on the network"), "{why}");
    assert!(lines(&log).contains(&"leave_place 2".to_owned()));
}

/// The place `setup_input`'s container has: on its segment, at the address
/// Podman gave it.
fn its_link() -> Link {
    Link {
        index: 2,
        name: "eth0".into(),
        segment: "podman1".into(),
        v4: Some(Ipv4Addr::new(10, 89, 1, 7)),
        ..Link::default()
    }
}

const GONE: &str = "joining the network namespace of process 9: no_such_process";

fn teardown(sys: &mut Fake, names: &mut FakeNames, input: &str) -> Result<(), String> {
    setup::teardown(sys, Some(names), "/proc/9/ns/net", 5, &options(input))
}

#[test]
fn teardown_unpublishes_leaves_and_removes_the_names() {
    let (log, mut sys, mut names) = rig();
    sys.links = vec![its_link()];
    teardown(&mut sys, &mut names, &setup_input(&json!({}))).unwrap();
    assert_eq!(
        lines(&log),
        [
            "namespace_of 9",
            "places",
            "unpublish udp 5353",
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_place 2",
            "close",
            "names remove lab ABCDEF0123456789",
            "names refresh lab false",
        ]
    );
}

#[test]
fn teardown_after_the_networks_dns_servers_were_changed_still_takes_everything_off() {
    // `podman network update --dns-add 10.89.1.1` puts the gateway among
    // the network's servers: a setup of that container is refused, and its
    // teardown, which Podman runs for a container set up before, is not.
    let (log, mut sys, mut names) = rig();
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["network_info"]["lab"]["network_dns_servers"] = json!(["10.89.1.1"]);
    let refused =
        setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&value.to_string()));
    assert!(refused.unwrap_err().contains("forward queries to itself"));
    assert!(lines(&log).is_empty());
    sys.links = vec![its_link()];
    teardown(&mut sys, &mut names, &value.to_string()).unwrap();
    assert_eq!(
        lines(&log),
        [
            "namespace_of 9",
            "places",
            "unpublish udp 5353",
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_place 2",
            "close",
            "names remove lab ABCDEF0123456789",
            "names refresh lab false",
        ]
    );
    // What setup refuses for other reasons is no reason to keep a
    // container on its network either.
    let (log, mut sys, mut names) = rig();
    sys.links = vec![its_link()];
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["networks"][0]["options"] = json!({"mtu": "9000"});
    value["port_mappings"] = json!([{"host_ip": "", "container_port": 1, "host_port": 1, "range": 1, "protocol": "sctp"}]);
    teardown(&mut sys, &mut names, &value.to_string()).unwrap();
    assert!(lines(&log).contains(&"leave_place 2".to_owned()), "{:?}", lines(&log));
}

#[test]
fn teardown_of_a_process_number_that_was_reused_leaves_the_other_container_alone() {
    // Another container's space is on another segment, or at another
    // address of the same one: what Podman gave this container is not
    // what the space has.
    for other in [
        Link { segment: "podman2".into(), ..its_link() },
        Link { name: "eth1".into(), ..its_link() },
        Link { v4: Some(Ipv4Addr::new(10, 89, 1, 8)), ..its_link() },
        Link { v4: None, ..its_link() },
    ] {
        let (log, mut sys, mut names) = rig();
        sys.links = vec![other.clone()];
        teardown(&mut sys, &mut names, &setup_input(&json!({}))).unwrap();
        assert_eq!(
            lines(&log),
            [
                "namespace_of 9",
                "places",
                "close",
                "names remove lab ABCDEF0123456789",
                "names refresh lab false"
            ],
            "{other:?}"
        );
        assert_eq!(sys.links, [other]);
    }
    // The IPv6 address Podman gave is as good a sign as the IPv4 one.
    let (log, mut sys, mut names) = rig();
    sys.links = vec![Link { v4: None, v6: Some("fd00:89::7".parse().unwrap()), ..its_link() }];
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["networks"][0]["static_ips"] = json!(["fd00:89::7"]);
    value["network_info"]["lab"]["subnets"] =
        json!([{"subnet": "10.89.1.0/24"}, {"subnet": "fd00:89::/64"}]);
    teardown(&mut sys, &mut names, &value.to_string()).unwrap();
    assert!(lines(&log).contains(&"leave_place 2".to_owned()));
}

#[test]
fn teardown_of_a_space_that_is_gone_only_takes_the_names() {
    // The process ended (no_such_process), or its number is another
    // program's with no network space of its own (invalid_argument).
    for why in [GONE, "joining the network namespace of process 9: invalid_argument"] {
        let (log, mut sys, mut names) = rig();
        sys.fail = vec!["namespace_of"];
        sys.namespace_error = why;
        teardown(&mut sys, &mut names, &setup_input(&json!({}))).unwrap();
        assert_eq!(
            lines(&log),
            ["namespace_of 9", "names remove lab ABCDEF0123456789", "names refresh lab false"]
        );
    }
}

#[test]
fn teardown_reports_what_else_the_path_gives_after_it_has_removed_the_names() {
    let (log, mut sys, mut names) = rig();
    sys.fail = vec!["namespace_of"];
    sys.namespace_error = "joining the network namespace of process 9: not_permitted";
    let why = teardown(&mut sys, &mut names, &setup_input(&json!({}))).unwrap_err();
    assert!(why.ends_with("not_permitted"), "{why}");
    assert_eq!(
        lines(&log),
        ["namespace_of 9", "names remove lab ABCDEF0123456789", "names refresh lab false"]
    );
    // A path that is none, or of another kind of namespace, is told too.
    let (_, mut sys, mut names) = rig();
    let why = setup::teardown(
        &mut sys,
        Some(&mut names),
        "/tmp/net",
        5,
        &options(&setup_input(&json!({}))),
    )
    .unwrap_err();
    assert!(why.contains("is not a path Hull can join"), "{why}");
    let why = setup::teardown(
        &mut sys,
        Some(&mut names),
        "/proc/9/ns/pid",
        5,
        &options(&setup_input(&json!({}))),
    )
    .unwrap_err();
    assert!(why.contains("'pid' namespace"), "{why}");
}

#[test]
fn teardown_of_a_space_with_no_place_unpublishes_nothing() {
    let (log, mut sys, mut names) = rig();
    teardown(&mut sys, &mut names, &setup_input(&json!({}))).unwrap();
    assert_eq!(lines(&log)[..3], ["namespace_of 9", "places", "close"]);
}

#[test]
fn update_changes_the_servers_and_has_the_name_server_read_them() {
    let (log, _, mut names) = rig();
    let servers: Vec<IpAddr> = vec!["1.1.1.1".parse().unwrap(), "9.9.9.9".parse().unwrap()];
    setup::update(&mut names, "lab", &servers).unwrap();
    assert_eq!(lines(&log), ["names servers lab [1.1.1.1, 9.9.9.9]", "names refresh lab false"]);
}

// ---- several networks, LAN networks and DHCP ----

/// A second bridge network, `other`, on its segment `podman2`.
fn other_network() -> Value {
    json!({
        "name": "other", "id": ID, "driver": "bridge", "network_interface": "podman2",
        "ipv6_enabled": false, "internal": false, "dns_enabled": true,
        "subnets": [{"subnet": "10.90.1.0/24", "gateway": "10.90.1.1"}],
        "ipam_options": {"driver": "host-local"}
    })
}

/// A macvlan network, `wan`, on `net0`, as `create` leaves it.
fn wan_network(extra: &Value) -> Value {
    let mut network = json!({
        "name": "wan", "id": ID, "driver": "macvlan", "network_interface": "net0",
        "ipv6_enabled": false, "internal": false, "dns_enabled": false,
        "subnets": [{"subnet": "192.168.77.0/24", "gateway": "192.168.77.1"}],
        "ipam_options": {"driver": "host-local"}
    });
    for (key, value) in extra.as_object().unwrap() {
        network[key] = value.clone();
    }
    network
}

fn two_networks_input() -> Value {
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["networks"] = json!([
        {"name": "other", "static_ips": ["10.90.1.5"], "interface_name": "eth1"},
        {"name": "lab", "static_ips": ["10.89.1.7"], "interface_name": "eth0"}
    ]);
    value["network_info"]["other"] = other_network();
    value
}

const LAB_SEGMENT: &str = "make_segment podman1 lan=None internal=false dhcp=false mtu=0 \
                           parent=\"\" v4=Some((10.89.1.0, 24)) gw=None";

#[test]
fn setup_puts_the_container_on_each_network_in_the_order_of_its_interfaces() {
    let (log, mut sys, mut names) = rig();
    let input = two_networks_input().to_string();
    let got =
        setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&input)).unwrap();
    // A status for each network, each with its own interface.
    let status = serde_json::to_value(&got).unwrap();
    assert_eq!(status["lab"]["interfaces"]["eth0"]["subnets"][0]["ipnet"], "10.89.1.7/24");
    assert_eq!(status["other"]["interfaces"]["eth1"]["subnets"][0]["ipnet"], "10.90.1.5/24");
    assert_eq!(status["other"]["dns_server_ips"], json!(["10.90.1.1"]));
    // eth0 first, whatever the order of the options, and netavark's metric
    // for each, which is 100 for every bridge network.
    let calls = lines(&log);
    assert_eq!(
        calls[..9],
        [
            "namespace_of 9",
            "places",
            LAB_SEGMENT,
            "join_place eth0 metric=100 v4=Some(10.89.1.7) v6=None mac=None",
            "close",
            "make_segment podman2 lan=None internal=false dhcp=false mtu=0 parent=\"\" v4=Some((10.90.1.0, 24)) gw=None",
            "join_place eth1 metric=100 v4=Some(10.90.1.5) v6=None mac=None",
            "close",
            "places",
        ]
    );
    // The ports are published once, and each network has its line.
    assert_eq!(calls.iter().filter(|line| line.starts_with("publish tcp 8080")).count(), 1);
    assert!(calls.iter().any(|line| line.starts_with("names add lab podman1")));
    assert!(calls.iter().any(|line| line.starts_with("names add other podman2")));
}

#[test]
fn a_network_set_up_later_has_the_same_metric_and_leaves_the_first_alone() {
    // `podman network connect`: the options hold the new network alone.
    let (log, mut sys, _) = rig();
    sys.links = vec![its_link()];
    let mut value = two_networks_input();
    value["networks"] =
        json!([{"name": "other", "static_ips": ["10.90.1.5"], "interface_name": "eth1"}]);
    setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&value.to_string())).unwrap();
    assert!(
        lines(&log)
            .contains(&"join_place eth1 metric=100 v4=Some(10.90.1.5) v6=None mac=None".to_owned())
    );
    assert_eq!(sys.links.len(), 2);
    assert_eq!(sys.links[0], its_link());
}

#[test]
fn a_network_that_cannot_be_joined_takes_the_ones_before_it_back() {
    let (log, mut sys, mut names) = rig();
    sys.fail = vec!["set_routes"];
    let mut value = two_networks_input();
    value["network_info"]["other"]["routes"] =
        json!([{"destination": "10.1.0.0/16", "gateway": "10.90.1.1", "metric": 7}]);
    let why =
        setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&value.to_string()))
            .unwrap_err();
    assert_eq!(why, "set_routes refused");
    let calls = lines(&log);
    assert!(calls.contains(&"set_routes 3 [\"10.1.0.0/16 via 10.90.1.1 metric 7\"]".to_owned()));
    // The place whose routes failed, then the one before it.
    let after = &calls[calls.iter().position(|line| line.starts_with("set_routes")).unwrap()..];
    assert_eq!(
        after,
        [
            "set_routes 3 [\"10.1.0.0/16 via 10.90.1.1 metric 7\"]",
            "leave_place 3",
            "leave_place 2",
            "close"
        ]
    );
    assert!(sys.links.is_empty());
}

#[test]
fn the_options_of_a_network_are_the_segments_and_the_places() {
    let (log, mut sys, _) = rig();
    let mut value: Value =
        serde_json::from_str(&setup_input(&json!({"port_mappings": []}))).unwrap();
    value["network_info"]["lab"]["internal"] = json!(true);
    value["network_info"]["lab"]["options"] =
        json!({"mtu": "1400", "metric": "250", "no_default_route": "true", "isolate": "true"});
    value["network_info"]["lab"]["routes"] =
        json!([{"destination": "10.1.0.0/16", "gateway": "10.89.1.1"}]);
    setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&value.to_string())).unwrap();
    assert_eq!(
        lines(&log)[2..6],
        [
            "make_segment podman1 lan=None internal=true dhcp=false mtu=1400 parent=\"\" v4=Some((10.89.1.0, 24)) gw=None",
            "join_place eth0 metric=250 v4=Some(10.89.1.7) v6=None mac=None no_default_route",
            "close",
            "set_routes 2 [\"10.1.0.0/16 via 10.89.1.1 metric 0\"]",
        ]
    );
}

fn lan_input(info: &Value, network: &Value) -> String {
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["networks"] = json!([network]);
    value["network_info"] = json!({"wan": info});
    value.to_string()
}

#[test]
fn a_macvlan_network_gets_its_fixed_mac_address_and_no_published_ports() {
    let (log, mut sys, mut names) = rig();
    let info = wan_network(&json!({"options": {"mode": "private", "mtu": "1400"}}));
    let network = json!({"name": "wan", "static_ips": ["192.168.77.50"], "interface_name": "eth0",
                         "static_mac": "02:42:c0:a8:4d:34"});
    let input = lan_input(&info, &network);
    let got =
        setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&input)).unwrap();
    assert_eq!(
        serde_json::to_value(&got).unwrap(),
        json!({"wan": {"interfaces": {"eth0": {
            "subnets": [{"ipnet": "192.168.77.50/24", "gateway": "192.168.77.1"}],
            "mac_address": "02:42:c0:a8:4d:34"
        }}}})
    );
    // The segment is named from the network's ID, on the parent, with
    // the LAN's router; nothing is published and no name is given.
    assert_eq!(
        lines(&log),
        [
            "namespace_of 9",
            "places",
            "make_segment lan0123456789ab lan=Some(Macvlan(Private)) internal=false dhcp=false \
         mtu=1400 parent=\"net0\" v4=Some((192.168.77.0, 24)) gw=Some(192.168.77.1)",
            "join_place eth0 metric=99 v4=Some(192.168.77.50) v6=None mac=Some([2, 66, 192, 168, 77, 52])",
            "close",
            "places",
            "close",
        ]
    );
}

#[test]
fn an_ipvlan_network_has_the_parents_mac_and_a_mode_of_its_own() {
    let (log, mut sys, _) = rig();
    let info = wan_network(&json!({"driver": "ipvlan", "options": {"mode": "l3"}}));
    let network = json!({"name": "wan", "static_ips": ["192.168.77.50"], "interface_name": "eth0"});
    let input = lan_input(&info, &network);
    setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&input)).unwrap();
    assert!(lines(&log)[2].contains("lan=Some(Ipvlan(L3))"), "{:?}", lines(&log));
    assert!(lines(&log)[3].ends_with("mac=None"));
}

#[test]
fn a_dhcp_network_joins_with_no_ipv4_address_and_answers_with_none() {
    let (log, mut sys, _) = rig();
    // As `create` leaves it: no subnet, which each lease gives.
    let info = wan_network(&json!({"ipam_options": {"driver": "dhcp"}, "subnets": []}));
    let network = json!({"name": "wan", "static_ips": [], "interface_name": "eth0"});
    let input = lan_input(&info, &network);
    let got = setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&input)).unwrap();
    let calls = lines(&log);
    assert!(calls[2].contains("dhcp=true") && calls[2].ends_with("v4=None gw=None"), "{calls:?}");
    assert_eq!(calls[3], "join_place eth0 metric=99 v4=None v6=None mac=None");
    // A MAC address the kernel made, and no address yet.
    let status = serde_json::to_value(&got).unwrap();
    assert_eq!(status["wan"]["interfaces"]["eth0"]["subnets"], json!([]));
    assert_eq!(status["wan"]["interfaces"]["eth0"]["mac_address"], "02:00:00:00:00:09");
}

#[test]
fn what_a_lan_network_asks_that_dukovo_cannot_give_is_refused_before_the_kernel_is_asked() {
    let (log, mut sys, _) = rig();
    let network = json!({"name": "wan", "static_ips": ["192.168.77.50"], "interface_name": "eth0"});
    let refused = |sys: &mut Fake, info: &Value, network: &Value| {
        let input = lan_input(info, network);
        setup::setup(sys, None, "/proc/9/ns/net", 5, &options(&input)).unwrap_err()
    };
    let passthru = wan_network(&json!({"options": {"mode": "passthru"}}));
    assert!(refused(&mut sys, &passthru, &network).contains("passthru is not available"));
    let l3s = wan_network(&json!({"driver": "ipvlan", "options": {"mode": "l3s"}}));
    assert!(refused(&mut sys, &l3s, &network).contains("l3s is not available"));
    let mut mac = network.clone();
    for (text, says) in [
        ("02:42:c0:a8:4d", "not six hexadecimal bytes"),
        ("02:42:c0:a8:4d:zz", "not six hexadecimal bytes"),
        ("02:42:c0:a8:4d:34:00", "not six hexadecimal bytes"),
        ("03:42:c0:a8:4d:34", "group address"),
    ] {
        mac["static_mac"] = json!(text);
        assert!(refused(&mut sys, &wan_network(&json!({})), &mac).contains(says), "{text}");
    }
    // A fixed MAC address is a macvlan network's.
    mac["static_mac"] = json!("02:42:c0:a8:4d:34");
    let ipvlan = wan_network(&json!({"driver": "ipvlan"}));
    assert!(refused(&mut sys, &ipvlan, &mac).contains("needs a macvlan network"));
    // Two networks cannot be one interface.
    let mut value = two_networks_input();
    value["networks"][0]["interface_name"] = json!("eth0");
    let why = setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&value.to_string()))
        .unwrap_err();
    assert!(
        why.contains("interface name eth0 is asked for by the networks other and lab"),
        "{why}"
    );
    assert!(lines(&log).is_empty(), "{:?}", lines(&log));
}

#[test]
fn a_lan_network_with_other_networks_still_publishes_the_ports_once() {
    let (log, mut sys, _) = rig();
    let mut value = two_networks_input();
    value["network_info"]["wan"] = wan_network(&json!({}));
    value["networks"] = json!([
        {"name": "lab", "static_ips": ["10.89.1.7"], "interface_name": "eth0"},
        {"name": "wan", "static_ips": ["192.168.77.50"], "interface_name": "eth1"}
    ]);
    setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&value.to_string())).unwrap();
    let calls = lines(&log);
    assert_eq!(calls.iter().filter(|line| line.starts_with("publish ")).count(), 3);
    // The LAN's default route wins over the bridge's, as with netavark.
    assert!(calls.iter().any(|line| line.starts_with("join_place eth0 metric=100 ")));
    assert!(calls.iter().any(|line| line.starts_with("join_place eth1 metric=99 ")));
}

#[test]
fn teardown_takes_each_of_the_planned_places_and_leaves_the_others() {
    let (log, mut sys, mut names) = rig();
    let wan = Link {
        index: 3,
        name: "eth1".into(),
        segment: "podman2".into(),
        v4: Some(Ipv4Addr::new(10, 90, 1, 5)),
        ..Link::default()
    };
    let stranger =
        Link { index: 4, name: "eth2".into(), segment: "elsewhere".into(), ..Link::default() };
    sys.links = vec![its_link(), wan, stranger.clone()];
    teardown(&mut sys, &mut names, &two_networks_input().to_string()).unwrap();
    let calls = lines(&log);
    assert_eq!(calls.iter().filter(|line| line.starts_with("leave_place")).count(), 2);
    assert!(
        calls.contains(&"leave_place 2".to_owned()) && calls.contains(&"leave_place 3".to_owned())
    );
    assert_eq!(sys.links, [stranger]);
    assert!(calls.contains(&"names remove other ABCDEF0123456789".to_owned()));
    assert!(calls.contains(&"names remove lab ABCDEF0123456789".to_owned()));
}

/// What Podman's `network connect other` and `network disconnect other`
/// pass for `setup_input`'s container: that network alone, with the
/// container's ports (libpod's `NetworkConnect`, `NetworkDisconnect`).
fn other_alone_input() -> String {
    let mut value = two_networks_input();
    value["networks"] =
        json!([{"name": "other", "static_ips": ["10.90.1.5"], "interface_name": "eth1"}]);
    value.to_string()
}

/// The place on `other` that `other_alone_input` plans.
fn other_link() -> Link {
    Link {
        index: 3,
        name: "eth1".into(),
        segment: "podman2".into(),
        v4: Some(Ipv4Addr::new(10, 90, 1, 5)),
        ..Link::default()
    }
}

fn published(log: &Log) -> (usize, usize) {
    let calls = lines(log);
    let count = |start: &str| calls.iter().filter(|line| line.starts_with(start)).count();
    (count("publish "), count("unpublish "))
}

#[test]
fn a_network_connected_and_disconnected_beside_one_inside_the_machine_leaves_the_ports() {
    let (log, mut sys, mut names) = rig();
    sys.links = vec![its_link()];
    sys.next_index = 3;
    let input = other_alone_input();
    setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&input)).unwrap();
    assert_eq!(sys.links, [its_link(), other_link()]);
    teardown(&mut sys, &mut names, &input).unwrap();
    assert_eq!(sys.links, [its_link()]);
    // The space's ports are lab's place's as much as other's: a second
    // publish would find them taken, and an unpublish would cut lab off.
    assert_eq!(published(&log), (0, 0), "{:?}", lines(&log));
}

#[test]
fn the_ports_go_with_the_last_place_on_a_network_inside_the_machine() {
    let (log, mut sys, mut names) = rig();
    sys.links = vec![its_link(), other_link()];
    // Podman's `network disconnect lab`: the place on other keeps them.
    teardown(&mut sys, &mut names, &setup_input(&json!({}))).unwrap();
    assert_eq!(sys.links, [other_link()]);
    assert_eq!(published(&log), (0, 0), "{:?}", lines(&log));
    // The container's end: its last place goes, and the ports with it.
    teardown(&mut sys, &mut names, &other_alone_input()).unwrap();
    assert!(sys.links.is_empty());
    assert_eq!(published(&log), (0, 3), "{:?}", lines(&log));
}

#[test]
fn a_network_inside_the_machine_connected_beside_a_lan_one_publishes_the_ports() {
    let (log, mut sys, mut names) = rig();
    let wan = Link {
        index: 5,
        name: "eth1".into(),
        segment: "lan0123456789ab".into(),
        macvlan: true,
        lan: true,
        v4: Some(Ipv4Addr::new(192, 168, 77, 50)),
        ..Link::default()
    };
    sys.links = vec![wan.clone()];
    let input = setup_input(&json!({}));
    setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&input)).unwrap();
    assert_eq!(published(&log), (3, 0), "{:?}", lines(&log));
    // And its disconnect takes them back: the LAN's place has none.
    teardown(&mut sys, &mut names, &input).unwrap();
    assert_eq!(sys.links, [wan]);
    assert_eq!(published(&log), (3, 3), "{:?}", lines(&log));
}

// ---- the command line and the error protocol ----

fn command(items: &[&str]) -> Result<super::Invocation, String> {
    parse(&mut Args::new("hull-network", items.iter().map(OsString::from).collect()))
        .map_err(|fail| fail.message)
}

#[test]
fn podmans_command_line_is_read_as_netavarks_is() {
    // `getCommonNetavarkOptions` of `libnetwork/netavark/run.go`, then
    // the command's own arguments from `execNetavark`'s callers.
    let setup = command(&[
        "--config",
        "/run/user/1000/containers/networks",
        "--rootless=true",
        "--aardvark-binary=/system/commands/hull-dns",
        "setup",
        "/proc/4242/ns/net",
    ])
    .unwrap();
    assert_eq!(setup.command, Command::Setup("/proc/4242/ns/net".into()));
    assert_eq!(setup.config, std::path::PathBuf::from("/run/user/1000/containers/networks"));
    assert_eq!(setup.aardvark, Some("/system/commands/hull-dns".into()));
    let create = command(&[
        "--config",
        "/x",
        "--rootless=false",
        "--aardvark-binary=",
        "--plugin-directory",
        "/usr/libexec/netavark",
        "--plugin-directory",
        "/other",
        "create",
    ])
    .unwrap();
    assert_eq!(create.command, Command::Create);
    assert_eq!(create.aardvark, None);
    let teardown =
        command(&["--config", "/x", "--rootless=true", "teardown", "/proc/self/ns/net"]).unwrap();
    assert_eq!(teardown.command, Command::Teardown("/proc/self/ns/net".into()));
    let update = command(&[
        "--config",
        "/x",
        "--rootless=true",
        "update",
        "lab",
        "--network-dns-servers",
        "1.1.1.1,9.9.9.9",
    ])
    .unwrap();
    assert_eq!(
        update.command,
        Command::Update {
            network: "lab".into(),
            servers: vec!["1.1.1.1".parse().unwrap(), "9.9.9.9".parse().unwrap()]
        }
    );
    // `strings.Join` of no servers is the empty string, as the last
    // argument.
    let none = command(&["update", "lab", "--network-dns-servers", ""]).unwrap();
    assert_eq!(none.command, Command::Update { network: "lab".into(), servers: Vec::new() });
    assert_eq!(command(&["--version"]).unwrap().command, Command::Version);
}

#[test]
fn a_command_line_that_is_none_is_refused() {
    assert!(command(&[]).unwrap_err().contains("a command is needed"));
    assert!(command(&["setup"]).is_err());
    assert!(command(&["setup", "a", "b"]).is_err());
    assert!(command(&["create", "extra"]).is_err());
    assert!(command(&["frobnicate"]).unwrap_err().contains("not a command"));
    assert!(command(&["--bogus", "create"]).is_err());
    assert!(command(&["update", "lab"]).unwrap_err().contains("--network-dns-servers"));
    assert!(command(&["update", "lab", "--network-dns-servers", "nope"]).is_err());
}

#[test]
fn an_error_is_one_field_and_podman_decodes_it_with_no_other() {
    // `netavarkError` of `libnetwork/netavark/exec.go`: the json key
    // `error`, decoded with `DisallowUnknownFields`.
    let text = serde_json::to_string(&Failure { error: "no \"way\"\n" }).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 1);
    assert_eq!(value["error"], "no \"way\"\n");
    // A command given input it cannot read fails with that text.
    let (_, mut sys, _) = rig();
    let why = run(
        &Command::Setup("/proc/1/ns/net".into()),
        "{",
        &mut sys,
        None,
        "",
        &mut counting(),
        &|| None,
    )
    .unwrap_err();
    assert!(why.starts_with("failed to load network options: "), "{why}");
    let why =
        run(&Command::Create, "[]", &mut sys, None, "", &mut counting(), &|| None).unwrap_err();
    assert!(why.starts_with("failed to load network create: "), "{why}");
}

#[test]
fn create_answers_one_line_of_json_through_run() {
    let (_, mut sys, _) = rig();
    let input = create_input(
        &podman_network(&json!({})),
        &nothing_used(),
        &json!({"subnet_pools": pools(), "default_interface_name": "podman", "check_used_subnets": true}),
    );
    let out = run(
        &Command::Create,
        &input,
        &mut sys,
        None,
        "2026-12-05T10:00:00Z",
        &mut counting(),
        &|| None,
    )
    .unwrap();
    assert!(!out.contains('\n'));
    let network: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(network["network_interface"], "podman1");
}

#[test]
fn the_networks_of_the_options_may_be_a_map_as_netavark_reads_them() {
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["networks"] = json!({"lab": {"interface_name": "eth0", "static_ips": ["10.89.1.7"]}});
    let read = options(&value.to_string());
    assert_eq!(read.networks.len(), 1);
    assert_eq!(read.networks[0].name, "lab");
    // Go writes the lists that are nil as null.
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["port_mappings"] = Value::Null;
    value["networks"][0]["aliases"] = Value::Null;
    value["networks"][0]["static_ips"] = Value::Null;
    let read = options(&value.to_string());
    assert!(read.port_mappings.is_empty() && read.networks[0].options.aliases.is_empty());
    let _: BTreeMap<String, ()> = BTreeMap::new();
}

#[test]
fn the_family_of_an_unspecified_address_is_kept_and_both_are_every_address() {
    let read = |hosts: &[&str]| {
        let mappings: Vec<_> = hosts
            .iter()
            .map(|host| {
                serde_json::from_value(json!({
                    "host_ip": host, "container_port": 80, "host_port": 8080, "range": 1,
                    "protocol": "tcp"
                }))
                .unwrap()
            })
            .collect();
        let ports = setup::publications(&mappings).unwrap();
        ports.iter().map(|port| port.address.map(|a| a.to_string())).collect::<Vec<_>>()
    };
    let one = |text: &str| Some(text.to_owned());
    assert_eq!(read(&[""]), [None]);
    assert_eq!(read(&["0.0.0.0"]), [one("0.0.0.0")]);
    assert_eq!(read(&["::"]), [one("::")]);
    assert_eq!(read(&["0.0.0.0", "::"]), [None]);
    assert_eq!(read(&["127.0.0.1", "::"]), [one("127.0.0.1"), one("::")]);
}

#[test]
fn a_container_on_internal_networks_alone_runs_without_its_ports() {
    let (log, mut sys, _) = rig();
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["network_info"]["lab"]["internal"] = json!(true);
    setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&value.to_string())).unwrap();
    assert_eq!(sys.links.len(), 1);
    assert_eq!(published(&log), (0, 0), "{:?}", lines(&log));
    // `network connect` of one that is not internal publishes them, and its
    // disconnect takes them back.
    let other = other_alone_input();
    setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&other)).unwrap();
    assert_eq!(published(&log), (3, 0), "{:?}", lines(&log));
    setup::teardown(&mut sys, None, "/proc/9/ns/net", 5, &options(&other)).unwrap();
    assert_eq!(sys.links.len(), 1);
    assert_eq!(published(&log), (3, 3), "{:?}", lines(&log));
    setup::teardown(&mut sys, None, "/proc/9/ns/net", 5, &options(&value.to_string())).unwrap();
    assert_eq!(published(&log), (3, 3), "{:?}", lines(&log));
}

#[test]
fn an_internal_network_connected_beside_a_place_leaves_the_ports_as_they_are() {
    let mut internal: Value = serde_json::from_str(&other_alone_input()).unwrap();
    internal["network_info"]["other"]["internal"] = json!(true);
    let internal = internal.to_string();
    let lan = Link { segment: "lan0123456789ab".into(), lan: true, ..its_link() };
    for beside in [its_link(), lan] {
        let (log, mut sys, _) = rig();
        sys.next_index = 3;
        sys.links = vec![beside.clone()];
        setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&internal)).unwrap();
        setup::teardown(&mut sys, None, "/proc/9/ns/net", 5, &options(&internal)).unwrap();
        assert_eq!(sys.links, [beside]);
        assert_eq!(published(&log), (0, 0), "{:?}", lines(&log));
    }
}

#[test]
fn a_dns_server_on_one_of_the_containers_networks_is_refused() {
    for (network, server) in [("lab", "10.89.1.9"), ("other", "10.90.1.9")] {
        let (_, mut sys, mut names) = rig();
        let mut value = two_networks_input();
        value["network_info"]["lab"]["network_dns_servers"] = json!([server]);
        let why = setup::setup(
            &mut sys,
            Some(&mut names),
            "/proc/9/ns/net",
            5,
            &options(&value.to_string()),
        )
        .unwrap_err();
        assert!(why.contains(&format!("{server} is on network {network}")), "{why}");
        assert!(sys.links.is_empty());
    }
}

#[test]
fn an_internal_networks_name_server_is_given_beside_the_others() {
    let (_, mut sys, mut names) = rig();
    let mut value = two_networks_input();
    value["network_info"]["other"]["internal"] = json!(true);
    let got =
        setup::setup(&mut sys, Some(&mut names), "/proc/9/ns/net", 5, &options(&value.to_string()))
            .unwrap();
    // A disconnect of lab leaves the container the other's.
    let status = serde_json::to_value(&got).unwrap();
    assert_eq!(status["lab"]["dns_server_ips"], json!(["10.89.1.1"]));
    assert_eq!(status["other"]["dns_server_ips"], json!(["10.90.1.1"]));
}
