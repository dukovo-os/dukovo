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
use crate::hull::network::{Place, Prefixes};
use crate::hull::plan::{Protocol, Publish};
use crate::hull_dns::files::Entry;

type Log = Rc<RefCell<Vec<String>>>;

/// The kernel, as far as a network's setup uses it. A call that is in
/// `fail` fails; `publish` fails at the given count of its calls.
struct Fake {
    log: Log,
    fail: Vec<&'static str>,
    publishes_allowed: usize,
    place: Option<Place>,
    segment: Option<String>,
    give: Ipv4Addr,
    next: u32,
    /// What `namespace_of` fails with when it is in `fail`.
    namespace_error: &'static str,
}

impl Fake {
    fn new(log: &Log) -> Fake {
        Fake {
            log: log.clone(),
            fail: Vec::new(),
            publishes_allowed: usize::MAX,
            place: None,
            segment: None,
            give: Ipv4Addr::new(10, 89, 1, 2),
            next: 10,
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

    fn open_segment(&mut self, name: &str, prefixes: &Prefixes) -> Result<u32, Failed> {
        self.call(
            format!("open_segment {name} {:?} {:?}", prefixes.v4, prefixes.v6),
            "open_segment",
        )?;
        self.segment = Some(name.to_owned());
        Ok(self.slot())
    }

    fn join_segment(&mut self, _: u32, _: u32, v4: &[u8], v6: &[u8]) -> Result<(), Failed> {
        self.call(format!("join_segment {v4:?} {v6:?}"), "join_segment")?;
        let address = <[u8; 4]>::try_from(v4).map_or(self.give, Ipv4Addr::from);
        self.place = Some(Place {
            segment: self.segment.clone().unwrap_or_default(),
            ipv4: Some(address),
            ipv6: None,
        });
        Ok(())
    }

    fn leave_segment(&mut self, _: u32) -> Result<(), Failed> {
        self.call("leave_segment".into(), "leave_segment")?;
        self.place = None;
        Ok(())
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

    fn unpublish(&mut self, _: u32, protocol: Protocol, host: u16) -> Result<(), Failed> {
        self.log.borrow_mut().push(format!("unpublish {} {host}", protocol.name()));
        Ok(())
    }

    fn place(&mut self, _: u32) -> Result<Option<Place>, Failed> {
        Ok(self.place.clone())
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
    fn add(
        &mut self,
        network: &str,
        segment: &str,
        subnets: &[String],
        gateways: &[IpAddr],
        servers: &[IpAddr],
        entry: Entry,
    ) -> Result<(), String> {
        self.log.borrow_mut().push(format!(
            "names add {network} {segment} {subnets:?} {gateways:?} {servers:?} {}",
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
    let network = create::create(config, "2026-12-05T10:00:00Z", &mut random)?;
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
    let driver = "a container network on Dukovo is a segment of your own; macvlan and ipvlan are \
                  not available";
    assert_eq!(refused(json!({"driver": "macvlan"})), driver);
    assert_eq!(refused(json!({"driver": "ipvlan"})), driver);
    assert!(refused(json!({"driver": "calico"})).contains("no driver plugin is run"));
    assert!(refused(json!({"ipam_options": {"driver": "dhcp"}})).contains("dhcp is not available"));
    assert!(refused(json!({"ipam_options": {"driver": "none"}})).contains("none is not available"));
    assert!(refused(json!({"internal": true})).contains("no way out"));
    assert!(refused(json!({"options": {"mtu": "1400"}})).contains("bridge option mtu"));
    let route = json!({"routes": [{"destination": "10.1.0.0/16", "gateway": "10.89.0.9"}]});
    assert!(refused(route).contains("routes of a network are not available"));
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
            "open_segment podman1 [10, 89, 1, 0, 24] []",
            "join_segment [10, 89, 1, 7] []",
            "close",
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
        lines(&log)[4..8],
        ["publish tcp 8080", "publish tcp 8081", "publish udp 8081", "close"]
    );
}

#[test]
fn a_failed_join_leaves_nothing_to_take_back() {
    let (log, mut sys, mut names) = rig();
    sys.fail = vec!["join_segment"];
    let why = setup::setup(
        &mut sys,
        Some(&mut names),
        "/proc/9/ns/net",
        5,
        &options(&setup_input(&json!({}))),
    )
    .unwrap_err();
    assert_eq!(why, "join_segment refused");
    assert_eq!(
        lines(&log),
        [
            "namespace_of 9",
            "open_segment podman1 [10, 89, 1, 0, 24] []",
            "join_segment [10, 89, 1, 7] []",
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
        lines(&log)[4..],
        [
            "publish tcp 8080",
            "publish tcp 8081",
            "publish udp 5353",
            // The earlier ports, the last first, then the place.
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_segment",
            "close"
        ]
    );
    assert!(sys.place.is_none());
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
        lines(&log)[7..],
        [
            "names add lab podman1 [\"10.89.1.0/24\"] [10.89.1.1] [] abcdef0123456789",
            "unpublish udp 5353",
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_segment",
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
        lines(&log)[7..],
        [
            "names add lab podman1 [\"10.89.1.0/24\"] [10.89.1.1] [] abcdef0123456789",
            "names refresh lab true",
            "names remove lab ABCDEF0123456789",
            "unpublish udp 5353",
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_segment",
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
    sys.place = Some(Place { segment: "default".into(), ipv4: None, ipv6: None });
    let why = setup::setup(&mut sys, None, "/proc/9/ns/net", 5, &options(&setup_input(&json!({}))))
        .unwrap_err();
    assert!(why.contains("on the network default already"), "{why}");
    assert_eq!(lines(&log), ["namespace_of 9", "close"]);
}

#[test]
fn what_the_options_ask_that_a_segment_cannot_give_is_refused_before_the_kernel_is_asked() {
    let (log, mut sys, _) = rig();
    let refused = |sys: &mut Fake, extra: Value| {
        setup::setup(sys, None, "/proc/9/ns/net", 5, &options(&setup_input(&extra))).unwrap_err()
    };
    let two = json!({"networks": [
        {"name": "lab", "interface_name": "eth0"}, {"name": "other", "interface_name": "eth1"}]});
    assert_eq!(
        refused(&mut sys, two),
        "a container on two networks at once is not available: a network space has one place \
         on a segment"
    );
    let mac = json!({"networks": [{"name": "lab", "interface_name": "eth0", "static_mac": "aa:bb:cc:dd:ee:ff"}]});
    assert!(refused(&mut sys, mac).contains("a fixed MAC address is not available"));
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
    assert!(lines(&log).contains(&"leave_segment".to_owned()));
}

/// The place `setup_input`'s container has: on its segment, at the address
/// Podman gave it.
fn its_place() -> Place {
    Place { segment: "podman1".into(), ipv4: Some(Ipv4Addr::new(10, 89, 1, 7)), ipv6: None }
}

const GONE: &str = "joining the network namespace of process 9: no_such_process";

fn teardown(sys: &mut Fake, names: &mut FakeNames, input: &str) -> Result<(), String> {
    setup::teardown(sys, Some(names), "/proc/9/ns/net", 5, &options(input))
}

#[test]
fn teardown_unpublishes_leaves_and_removes_the_names() {
    let (log, mut sys, mut names) = rig();
    sys.place = Some(its_place());
    teardown(&mut sys, &mut names, &setup_input(&json!({}))).unwrap();
    assert_eq!(
        lines(&log),
        [
            "namespace_of 9",
            "unpublish udp 5353",
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_segment",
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
    sys.place = Some(its_place());
    teardown(&mut sys, &mut names, &value.to_string()).unwrap();
    assert_eq!(
        lines(&log),
        [
            "namespace_of 9",
            "unpublish udp 5353",
            "unpublish tcp 8081",
            "unpublish tcp 8080",
            "leave_segment",
            "close",
            "names remove lab ABCDEF0123456789",
            "names refresh lab false",
        ]
    );
    // What setup refuses for other reasons is no reason to keep a
    // container on its network either.
    let (log, mut sys, mut names) = rig();
    sys.place = Some(its_place());
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["networks"][0]["options"] = json!({"mtu": "9000"});
    value["port_mappings"] = json!([{"host_ip": "", "container_port": 1, "host_port": 1, "range": 1, "protocol": "sctp"}]);
    teardown(&mut sys, &mut names, &value.to_string()).unwrap();
    assert!(lines(&log).contains(&"leave_segment".to_owned()), "{:?}", lines(&log));
}

#[test]
fn teardown_of_a_process_number_that_was_reused_leaves_the_other_container_alone() {
    // Another container's space is on another segment, or at another
    // address of the same one: what Podman gave this container is not
    // what the space has.
    for other in [
        Place { segment: "podman2".into(), ..its_place() },
        Place { ipv4: Some(Ipv4Addr::new(10, 89, 1, 8)), ..its_place() },
        Place { ipv4: None, ..its_place() },
    ] {
        let (log, mut sys, mut names) = rig();
        sys.place = Some(other.clone());
        teardown(&mut sys, &mut names, &setup_input(&json!({}))).unwrap();
        assert_eq!(
            lines(&log),
            [
                "namespace_of 9",
                "close",
                "names remove lab ABCDEF0123456789",
                "names refresh lab false"
            ],
            "{other:?}"
        );
        assert_eq!(sys.place, Some(other));
    }
    // The IPv6 address Podman gave is as good a sign as the IPv4 one.
    let (log, mut sys, mut names) = rig();
    sys.place =
        Some(Place { ipv4: None, ipv6: Some("fd00:89::7".parse().unwrap()), ..its_place() });
    let mut value: Value = serde_json::from_str(&setup_input(&json!({}))).unwrap();
    value["networks"][0]["static_ips"] = json!(["fd00:89::7"]);
    value["network_info"]["lab"]["subnets"] =
        json!([{"subnet": "10.89.1.0/24"}, {"subnet": "fd00:89::/64"}]);
    teardown(&mut sys, &mut names, &value.to_string()).unwrap();
    assert!(lines(&log).contains(&"leave_segment".to_owned()));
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
    assert_eq!(lines(&log)[..2], ["namespace_of 9", "close"]);
}

#[test]
fn update_changes_the_servers_and_has_the_name_server_read_them() {
    let (log, _, mut names) = rig();
    let servers: Vec<IpAddr> = vec!["1.1.1.1".parse().unwrap(), "9.9.9.9".parse().unwrap()];
    setup::update(&mut names, "lab", &servers).unwrap();
    assert_eq!(lines(&log), ["names servers lab [1.1.1.1, 9.9.9.9]", "names refresh lab false"]);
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
    let why =
        run(&Command::Setup("/proc/1/ns/net".into()), "{", &mut sys, None, "", &mut counting())
            .unwrap_err();
    assert!(why.starts_with("failed to load network options: "), "{why}");
    let why = run(&Command::Create, "[]", &mut sys, None, "", &mut counting()).unwrap_err();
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
    let out =
        run(&Command::Create, &input, &mut sys, None, "2026-12-05T10:00:00Z", &mut counting())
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
