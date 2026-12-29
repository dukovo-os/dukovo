// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan-to-calls mapping of `create`, against a fake system that
//! records each call in words and makes objects in slots from 1000, which
//! the checkpoint's tests make their processes with too.

use std::collections::BTreeSet;

use radix_abi::capability::Rights;
use radix_abi::process::{Credentials, ExecFilterFlags, LimitKind, NamespaceKind};
use radix_abi::resource_domain::IO_WEIGHT_DEFAULT;
use radix_abi::startup;

use super::layout::{Attach, Entry, Kind, Layout, Look, Source};
use super::*;
use crate::hull::network::{Definition, Join};
use crate::hull::places::{Link, PlaceSpec, Route, SegmentSpec};
use crate::hull::plan::{Ids, from_json};

/// A system that records what it is asked.
#[derive(Default)]
pub(crate) struct Fake {
    pub(crate) calls: Vec<String>,
    next: u32,
    /// The call, by its first word, that fails.
    pub(crate) failing: Option<&'static str>,
    /// The paths `open_program` finds, those it refuses, and those that
    /// `exec` finds the process may not run.
    programs: BTreeSet<String>,
    refused: BTreeSet<String>,
    denied: BTreeSet<String>,
    /// The places a space has, which `places` says.
    links: Vec<Link>,
    /// How many `publish` calls succeed before the next one fails.
    publishes_allowed: Option<usize>,
    /// The paths in a view that `attach_folder` finds a view's own folder.
    views_own: BTreeSet<String>,
    /// The cap and the CPU mask and nodes word the domain has, which
    /// `cpu_cap` and `cpu_sets` say.
    cap: CpuCap,
    sets: (Vec<u8>, u64),
    /// The disk weight and rates it has, which `io` says.
    io: (u32, [u64; 4]),
    /// The state linuxd describes, as JSON.
    pub(crate) linuxd_state: serde_json::Value,
    /// Why linuxd refuses an `adopt`, if it does.
    pub(crate) adopt_refusal: Option<&'static str>,
    /// The states linuxd was asked to adopt.
    pub(crate) adopted: Vec<serde_json::Value>,
}

impl Fake {
    pub(crate) fn new() -> Fake {
        let linuxd_state = serde_json::json!({"version": 1, "netlink": {"last": 0, "sockets": {}}});
        let io = (IO_WEIGHT_DEFAULT, [NO_LIMIT; 4]);
        Fake { next: 1000, linuxd_state, io, ..Fake::default() }
    }

    pub(crate) fn call(&mut self, words: String) -> Result<(), Failed> {
        let name = words.split(' ').next().unwrap_or_default().to_string();
        self.calls.push(words);
        if self.failing == Some(name.as_str()) { Err(format!("{name}: refused")) } else { Ok(()) }
    }

    pub(crate) fn make(&mut self, words: impl std::fmt::Display) -> Result<u32, Failed> {
        let slot = self.next;
        self.next += 1;
        self.call(format!("{words} -> {slot}"))?;
        Ok(slot)
    }

    /// The calls that start with `start`.
    pub(crate) fn all(&self, start: &str) -> Vec<&String> {
        self.calls.iter().filter(|call| call.starts_with(start)).collect()
    }

    /// The index of the first call that starts with `start`.
    pub(crate) fn at(&self, start: &str) -> usize {
        self.calls
            .iter()
            .position(|call| call.starts_with(start))
            .unwrap_or_else(|| panic!("no call {start}: {:#?}", self.calls))
    }

    pub(crate) fn has(&self, start: &str) -> bool {
        self.calls.iter().any(|call| call.starts_with(start))
    }

    /// The slot the `nth` call that starts with `start` made.
    fn made_nth(&self, start: &str, nth: usize) -> u32 {
        let call = self.all(start)[nth];
        call.rsplit(' ').next().unwrap().parse().unwrap()
    }

    fn made(&self, start: &str) -> u32 {
        self.made_nth(start, 0)
    }
}

impl Spaces for Fake {
    fn namespace_of(&mut self, pid: u64, kind: NamespaceKind) -> Result<u32, Failed> {
        self.make(format!("namespace_of {pid} {kind:?}"))
    }
    fn open_segment(&mut self, name: &str, prefixes: &Prefixes) -> Result<u32, Failed> {
        self.make(format!("open_segment {name} {:?} {:?}", prefixes.v4, prefixes.v6))
    }
    fn join_segment(
        &mut self,
        space: u32,
        segment: u32,
        v4: &[u8],
        v6: &[u8],
    ) -> Result<(), Failed> {
        self.call(format!("join_segment {space} {segment} {v4:?} {v6:?}"))
    }
    fn publish(&mut self, space: u32, port: &Publish) -> Result<(), Failed> {
        if let Some(allowed) = &mut self.publishes_allowed {
            if *allowed == 0 {
                self.calls.push(format!("publish {space} {} {}", port.protocol.name(), port.host));
                return Err("publish: refused".into());
            }
            *allowed -= 1;
        }
        let address = port.address.map_or(String::new(), |address| format!(" on {address}"));
        self.call(format!(
            "publish {space} {} {} {}{address}",
            port.protocol.name(),
            port.host,
            port.container
        ))
    }
    fn unpublish(
        &mut self,
        space: u32,
        protocol: Protocol,
        host: u16,
        address: Option<IpAddr>,
    ) -> Result<(), Failed> {
        let address = address.map_or(String::new(), |address| format!(" on {address}"));
        self.call(format!("unpublish {space} {} {host}{address}", protocol.name()))
    }
    fn make_segment(&mut self, spec: &SegmentSpec) -> Result<u32, Failed> {
        self.make(format!("make_segment {}", spec.name))
    }
    fn join_place(&mut self, space: u32, segment: u32, place: &PlaceSpec) -> Result<u32, Failed> {
        self.call(format!(
            "join_place {space} {segment} {} {} {:?} {:?}",
            place.name, place.metric, place.v4, place.v6
        ))?;
        Ok(1)
    }
    fn leave_place(&mut self, space: u32, index: u32) -> Result<(), Failed> {
        self.call(format!("leave_place {space} {index}"))
    }
    fn set_routes(&mut self, space: u32, index: u32, routes: &[Route]) -> Result<(), Failed> {
        self.call(format!("set_routes {space} {index} {}", routes.len()))
    }
    fn places(&mut self, space: u32) -> Result<Vec<Link>, Failed> {
        self.call(format!("places {space}"))?;
        Ok(self.links.clone())
    }
    fn set_place_address(
        &mut self,
        space: u32,
        index: u32,
        lease: Option<(std::net::Ipv4Addr, u8, Option<std::net::Ipv4Addr>)>,
    ) -> Result<(), Failed> {
        self.call(format!("set_place_address {space} {index} {lease:?}"))
    }
    fn close(&mut self, slot: u32) {
        self.calls.push(format!("close {slot}"));
    }
}

impl System for Fake {
    fn create_domain(
        &mut self,
        parent: u32,
        name: &str,
        weight: u32,
        pages: u64,
    ) -> Result<u32, Failed> {
        self.make(format!("create_domain {parent} {name} {weight} {pages}"))
    }
    fn set_weight(&mut self, domain: u32, weight: u32) -> Result<(), Failed> {
        self.call(format!("set_weight {domain} {weight}"))
    }
    fn set_memory_limit(&mut self, domain: u32, pages: u64) -> Result<(), Failed> {
        self.call(format!("set_memory_limit {domain} {pages}"))
    }
    fn io(&mut self, domain: u32) -> Result<(u32, [u64; 4]), Failed> {
        self.call(format!("io {domain}"))?;
        Ok(self.io)
    }
    fn set_threads(&mut self, domain: u32, limit: u32) -> Result<(), Failed> {
        self.call(format!("set_threads {domain} {limit}"))
    }
    fn set_io(&mut self, domain: u32, weight: u32, rates: [u64; 4]) -> Result<(), Failed> {
        self.call(format!("set_io {domain} {weight} {rates:?}"))
    }
    fn set_cpu(&mut self, domain: u32, cap: CpuCap) -> Result<(), Failed> {
        let CpuCap { quota_ns, period_ns, burst_ns, idle } = cap;
        self.call(format!("set_cpu {domain} {quota_ns} {period_ns} {burst_ns} {idle}"))
    }
    fn cpu_cap(&mut self, domain: u32) -> Result<CpuCap, Failed> {
        self.call(format!("cpu_cap {domain}"))?;
        Ok(self.cap)
    }
    fn set_cpus(&mut self, domain: u32, cpus: &[u8], nodes: u64) -> Result<(), Failed> {
        self.call(format!("set_cpus {domain} {cpus:?} {nodes}"))
    }
    fn cpu_sets(&mut self, domain: u32) -> Result<(Vec<u8>, u64), Failed> {
        self.call(format!("cpu_sets {domain}"))?;
        Ok(self.sets.clone())
    }
    fn processes(&mut self, domain: u32) -> Result<u32, Failed> {
        self.make(format!("processes {domain}"))
    }
    fn make_number_space(&mut self) -> Result<u32, Failed> {
        self.make("make_number_space")
    }
    fn make_user_map(&mut self, users: &[u8], groups: &[u8]) -> Result<u32, Failed> {
        self.make(format!("make_user_map {users:?} {groups:?}"))
    }
    fn make_host_name(&mut self, name: &str, domain: &str) -> Result<u32, Failed> {
        self.make(format!("make_host_name {name:?} {domain:?}"))
    }
    fn make_network_space(&mut self) -> Result<u32, Failed> {
        self.make("make_network_space")
    }
    fn set_setting(&mut self, space: u32, name: &str, value: &str) -> Result<(), Failed> {
        self.call(format!("set_setting {space} {name} {value}"))
    }
    fn make_view_shared(&mut self, of: u32) -> Result<u32, Failed> {
        self.make(format!("make_view_shared {of}"))
    }
    fn share_cgroup_namespace(&mut self, domain: u32, with: u32) -> Result<(), Failed> {
        self.call(format!("share_cgroup_namespace {domain} {with}"))
    }
    fn narrow(&mut self, slot: u32, rights: Rights) -> Result<u32, Failed> {
        let words = if rights == GIVEN {
            "given"
        } else if rights == READ_ONLY {
            "read"
        } else if rights == SPACE_GIVEN {
            "space"
        } else {
            "other"
        };
        self.make(format!("narrow {slot} {words}"))
    }
    fn map_owners(&mut self, tree: u32, map: u32) -> Result<u32, Failed> {
        self.make(format!("map_owners {tree} {map}"))
    }
    fn memory_filesystem(&mut self, of: u32, size: u64, domain: u32) -> Result<u32, Failed> {
        self.make(format!("memory_filesystem {of} size={size} domain={domain}"))
    }

    fn pts_instance(&mut self, of: u32) -> Result<u32, Failed> {
        self.make(format!("pts_instance {of}"))
    }
    fn open(&mut self, from: u32, path: &str, folder: bool, write: bool) -> Result<u32, Failed> {
        self.make(format!("open {from} {path} folder={folder} write={write}"))
    }
    fn open_program(&mut self, from: u32, path: &str) -> Result<Option<u32>, Failed> {
        if self.programs.contains(path) {
            self.make(format!("open_program {from} {path}")).map(Some)
        } else if self.refused.contains(path) {
            Err("permission denied".into())
        } else {
            self.call(format!("open_program {from} {path} missing")).map(|()| None)
        }
    }
    fn make_endpoint(&mut self) -> Result<u32, Failed> {
        self.make("make_endpoint")
    }
    fn serve_fuse(&mut self, connection: u32, map: u32) -> Result<u32, Failed> {
        self.make(format!("serve_fuse {connection} {map}"))
    }
    fn make_view(&mut self, of: u32) -> Result<u32, Failed> {
        self.make(format!("make_view {of}"))
    }
    fn attach(&mut self, view: u32, at: &str, what: u32) -> Result<(), Failed> {
        self.call(format!("attach {view} {at} {what}"))
    }
    fn attach_folder(
        &mut self,
        view: u32,
        at: &str,
        what: u32,
        under: bool,
    ) -> Result<bool, Failed> {
        if self.views_own.contains(at) {
            self.call(format!("views_own {view} {at} {what}"))?;
            return Ok(false);
        }
        let attached =
            if under { self.attach_under(view, at, what) } else { self.attach(view, at, what) };
        attached.map(|()| true)
    }
    fn attach_under(&mut self, view: u32, at: &str, what: u32) -> Result<(), Failed> {
        self.call(format!("attach_under {view} {at} {what}"))
    }
    fn attach_names(
        &mut self,
        view: u32,
        at: &str,
        what: u32,
        names: &[String],
    ) -> Result<(), Failed> {
        self.call(format!("attach_names {view} {at} {what} {}", names.join(",")))
    }
    fn attach_link(&mut self, view: u32, at: &str, target: &str) -> Result<(), Failed> {
        self.call(format!("attach_link {view} {at} {target}"))
    }
    fn create_process(&mut self) -> Result<u32, Failed> {
        self.make("create_process")
    }
    fn create_process_in(&mut self, domain: u32) -> Result<u32, Failed> {
        self.make(format!("create_process_in {domain}"))
    }
    fn set_server(&mut self, domain: u32, child: u32) -> Result<(), Failed> {
        self.call(format!("set_server {domain} {child}"))
    }
    fn join(&mut self, child: u32, what: u32) -> Result<(), Failed> {
        self.call(format!("join {child} {what}"))
    }
    fn exec_filter(
        &mut self,
        child: u32,
        program: &[u8],
        flags: ExecFilterFlags,
    ) -> Result<(), Failed> {
        self.call(format!("exec_filter {child} {} {}", program.len(), flags.0))
    }
    fn set_credentials(&mut self, child: u32, block: &[u8]) -> Result<(), Failed> {
        self.call(format!("set_credentials {child} {}", block.len()))
    }
    fn start_limit(
        &mut self,
        child: u32,
        kind: LimitKind,
        soft: u64,
        hard: u64,
    ) -> Result<(), Failed> {
        self.call(format!("start_limit {child} {kind:?} {soft} {hard}"))
    }
    fn share(&mut self, child: u32, from: u32, to: u32, rights: Rights) -> Result<(), Failed> {
        self.call(format!("share {child} {from} {to} {}", rights.bits()))
    }
    fn give_network(&mut self, child: u32) -> Result<(), Failed> {
        self.call(format!("give_network {child}"))
    }
    fn give_jit(&mut self, child: u32) -> Result<(), Failed> {
        self.call(format!("give_jit {child}"))
    }
    fn number(&mut self, child: u32) -> Result<u64, Failed> {
        self.call(format!("number {child}"))?;
        Ok(u64::from(child) + 5000)
    }
    fn local_number(&mut self, numbers: u32, machine: u64) -> Result<u64, Failed> {
        self.call(format!("local_number {numbers} {machine}"))?;
        Ok(machine - 5000 - 990)
    }
    fn exec(
        &mut self,
        child: u32,
        program: u32,
        block: &[u8],
        umask: Option<u32>,
    ) -> Result<(), NotRun> {
        let failed = |why| NotRun { denied: false, why };
        if let Some(mask) = umask {
            self.call(format!("umask {mask:03o}")).map_err(failed)?;
        }
        // The block's strings, NUL-ended after a header of 16 bytes.
        let strings: Vec<String> = block[16..]
            .split(|&byte| byte == 0)
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect();
        // Its last is the program's path.
        if strings
            .iter()
            .rev()
            .find(|text| !text.is_empty())
            .is_some_and(|p| self.denied.contains(p))
        {
            return Err(NotRun { denied: true, why: "permission denied".into() });
        }
        self.call(format!("exec {child} {program} {}", strings.join(" ").trim_end()))
            .map_err(failed)
    }
    fn stop(&mut self, domain: u32) {
        self.calls.push(format!("stop {domain}"));
    }
    fn socket_pair(&mut self) -> Result<(u32, u32), Failed> {
        Ok((self.make("socket_pair")?, self.make("socket_pair other")?))
    }
    fn ask_linuxd(&mut self, control: u32, request: &[u8]) -> Result<Vec<u8>, Failed> {
        let request: serde_json::Value = serde_json::from_slice(request).unwrap();
        let kind = request["request"].as_str().unwrap();
        self.call(format!("ask_linuxd {control} {kind}"))?;
        let answer = if kind == "describe" {
            serde_json::json!({"ok": true, "state": self.linuxd_state})
        } else {
            self.adopted.push(request["state"].clone());
            match self.adopt_refusal {
                Some(why) => serde_json::json!({"ok": false, "error": why}),
                None => serde_json::json!({"ok": true}),
            }
        };
        Ok(answer.to_string().into_bytes())
    }
}

const OWN: Ids = Ids { uid: 1000, gid: 1000, pid: 4242 };

/// The `linux` of a container with every namespace, mapped to the person.
const ALL: &str = r#"{"namespaces": [{"type": "pid"}, {"type": "mount"}, {"type": "ipc"},
    {"type": "uts"}, {"type": "network"}, {"type": "user"}],
    "uidMappings": [{"containerID": 0, "hostID": 1000, "size": 1}],
    "gidMappings": [{"containerID": 0, "hostID": 1000, "size": 1}]}"#;

/// A root shell's `process`.
const ROOT_SHELL: &str = r#"{"cwd": "/work", "args": ["sh"], "env": ["PATH=/bin"],
    "user": {"uid": 0, "gid": 0}}"#;

/// A plan of `process`, `linux` and `extra` members.
fn plan_of(process: &str, linux: &str, extra: &str) -> Plan {
    let text = format!(
        r#"{{"ociVersion": "1.3.0", "process": {process}, "root": {{"path": "rootfs"}},
            "linux": {linux} {extra}}}"#
    );
    from_json(text.as_bytes(), OWN).unwrap()
}

/// The plan of a root shell in every namespace of its own, as other
/// modules' tests take it too.
pub(crate) fn plan() -> Plan {
    plan_of(ROOT_SHELL, ALL, r#", "hostname": "box""#)
}

/// `ALL` without the namespace `name`.
fn without(name: &str) -> String {
    ALL.replace(&format!(r#"{{"type": "{name}"}},"#), "")
}

fn layout() -> Layout {
    let attach = |at: &str, source: Source, write, folder| Attach {
        at: at.into(),
        source,
        write,
        folder,
        under: false,
    };
    let under = |at: &str, source: Source| Attach { under: true, ..attach(at, source, true, true) };
    Layout {
        attaches: vec![
            under("/", Source::Rootfs(String::new())),
            attach("/usr", Source::Rootfs("usr".into()), true, true),
            under("/dev", Source::Memory { size: 65536 << 10 }),
            attach("/proc", Source::Linuxd("proc".into()), true, true),
            attach("/dev/null", Source::Person("/devices/null".into()), true, false),
            attach("/dev/shm", Source::Ipc, true, true),
            attach("/dev/pts", Source::Pts, true, true),
            attach("/tmp", Source::Memory { size: 0 }, true, true),
            attach("/usr/lib", Source::Memory { size: 0 }, false, true),
            attach("/dev/fd", Source::Link("/proc/self/fd".into()), true, false),
            attach(
                "/devices",
                Source::Names {
                    folder: "/devices".into(),
                    names: vec!["ptmx".into(), "tty".into()],
                },
                true,
                true,
            ),
        ],
        ..Layout::default()
    }
}

/// The person's folders as the tests list them: `/system` has a folder,
/// a file and a link, and its folder `commands` a program.
struct Listing;

impl Look for Listing {
    fn list(&self, source: &Source) -> Result<Vec<Entry>, String> {
        let entry = |name: &str, kind: Kind| Entry { name: name.into(), kind };
        match source {
            Source::Person(path) if path == "/system" => Ok(vec![
                entry("commands", Kind::Folder),
                entry("motd", Kind::File),
                entry("current", Kind::Link("commands".into())),
            ]),
            Source::Within { folder, path } if folder == "/system" && path == "commands" => {
                Ok(vec![entry("ls", Kind::File)])
            }
            _ => Err(format!("{source:?}: not listed")),
        }
    }

    fn kind(&self, _: &Source) -> Option<Kind> {
        None
    }
}

fn linuxd_root() -> Vec<Attach> {
    vec![
        Attach {
            at: "/system".into(),
            source: Source::Person("/system".into()),
            write: true,
            folder: true,
            under: false,
        },
        Attach {
            at: "/processes".into(),
            source: Source::Processes,
            write: false,
            folder: true,
            under: false,
        },
    ]
}

fn held() -> Held {
    Held { connection: 70, hull: 71, linuxd: 72, daemon_stdio: [80, 81, 81] }
}

const ID: &str = "0123456789abcdef0123456789abcdef";

/// Builds `plan`, failing at `failing`: what came of it, and the fake's
/// record.
fn assembled(plan: &Plan, failing: Option<&'static str>) -> (Result<Built, String>, Fake) {
    assembled_on(plan, failing, &Prefixes::default())
}

/// [`assembled`], on a segment with `prefixes`.
fn assembled_on(
    plan: &Plan,
    failing: Option<&'static str>,
    prefixes: &Prefixes,
) -> (Result<Built, String>, Fake) {
    let mut fake = Fake::new();
    fake.failing = failing;
    assembled_by(plan, fake, prefixes)
}

/// [`assembled`] by `fake`, made ready beforehand.
fn assembled_by(plan: &Plan, mut fake: Fake, prefixes: &Prefixes) -> (Result<Built, String>, Fake) {
    let layout = layout();
    let daemon_root = linuxd_root();
    let held = held();
    let input = Input {
        id: ID,
        plan,
        layout: &layout,
        linuxd_root: &daemon_root,
        look: &Listing,
        rootfs: "/home/alice/b/rootfs",
        machine_name: "machine",
        root: "/system/state/hull/1000",
        mounts_file: "/system/state/hull/1000/x/mounts",
        prefixes,
        held: &held,
    };
    let result = build(&mut fake, &input);
    (result, fake)
}

/// The slot of linuxd's process, the one process `build` makes in the
/// domain.
fn linuxd_of(fake: &Fake) -> u32 {
    assert_eq!(fake.all("create_process_in").len(), 1, "{:#?}", fake.calls);
    fake.made("create_process_in")
}

/// The keeper's slots, as process 1 and an exec's process are put in them.
const JOINED: Joined = Joined {
    domain: 89,
    view: 90,
    numbers: 91,
    users: 92,
    host: Some(93),
    network: Some(95),
    ipc: None,
    cgroup: None,
    endpoint: 94,
};

/// Process 1's descriptors, as `create` sends them to the keeper.
const FIRST_FDS: [(u32, u32); 4] = [(64, 0), (65, 1), (66, 2), (67, 3)];

/// A filter of two instructions and no flags.
fn filter() -> Filter {
    Filter { program: vec![0; 16], flags: ExecFilterFlags::NONE }
}

/// Process 1 as the keeper makes it from `plan` with `filter`, failing at
/// `failing`: what came of it, and the fake's record.
fn first_of(
    plan: &Plan,
    filter: Option<&Filter>,
    failing: Option<&'static str>,
) -> (Result<Made, String>, Fake) {
    let mut fake = Fake::new();
    fake.failing = failing;
    let made = make_process(&mut fake, &JOINED, &plan.process, filter, &FIRST_FDS);
    (made, fake)
}

#[test]
fn a_container_without_a_pid_namespace_is_refused_before_any_call() {
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &without("pid"), ""), None);
    let refused = result.unwrap_err();
    assert!(refused.contains("has no pid namespace"), "{refused}");
    assert!(fake.calls.is_empty());
}

#[test]
fn a_folder_that_is_a_views_own_is_attached_entry_by_entry() {
    // A service's view makes /system of what it attaches, and no view may
    // attach a view's own folder: its entries are attached in its stead,
    // down to folders that are places.
    let mut fake = Fake::new();
    fake.views_own.insert("system".into());
    let (result, fake) = assembled_by(&plan_of(ROOT_SHELL, ALL, ""), fake, &Prefixes::default());
    result.unwrap();
    let own = fake.all("views_own ");
    assert_eq!(own.len(), 1, "{:#?}", fake.calls);
    let view = own[0].split(' ').nth(1).unwrap();
    let opened = |path: &str| {
        let call = fake.calls.iter().find(|call| call.starts_with("open ") && call.contains(path));
        call.unwrap().rsplit(' ').next().unwrap().to_string()
    };
    // Each is opened from the folder, which is opened for it.
    let commands = opened(" commands folder=true write=true");
    assert!(fake.has(&format!("attach {view} system/commands {commands}")), "{:#?}", fake.calls);
    let motd = opened(" motd folder=false write=false");
    assert!(fake.has(&format!("attach {view} system/motd {motd}")));
    assert!(fake.has(&format!("attach_link {view} system/current commands")));
    assert!(fake.all(&format!("attach {view} system ")).is_empty());
}

#[test]
fn a_views_own_folder_with_places_beneath_it_gives_its_other_entries() {
    let place = |at: &str, source, under| Attach {
        at: at.into(),
        source,
        write: true,
        folder: true,
        under,
    };
    let commands = Source::Within { folder: "/system".into(), path: "commands".into() };
    let attaches = [
        place("/host", Source::Person("/system".into()), true),
        place("/host/commands", commands, true),
        place("/host/commands/hidden", Source::Memory { size: 0 }, false),
    ];
    let mut fake = Fake::new();
    fake.views_own.insert("host".into());
    attach_all(&mut fake, 9, &attaches, &sources(false), &Listing).unwrap();
    // The folder of a place is the layout's, under it, and attached once.
    let order: Vec<usize> = [
        "views_own 9 host ",
        "attach 9 host/motd ",
        "attach_link 9 host/current commands",
        "attach_under 9 host/commands ",
        "attach 9 host/commands/hidden ",
    ]
    .map(|call| fake.at(call))
    .to_vec();
    assert!(order.is_sorted(), "{:#?}", fake.calls);
    assert!(!fake.has("attach 9 host/commands "), "{:#?}", fake.calls);
}

/// The person's root in slot 5, opened from `by_parts`.
fn sources(by_parts: bool) -> Sources {
    Sources {
        rootfs: None,
        person: 5,
        by_parts,
        fs_root: 0,
        memory: 0,
        domain: 0,
        ipc: 0,
        processes: 0,
    }
}

#[test]
fn what_a_root_container_binds_is_opened_a_part_at_a_time() {
    let mut attach = Attach {
        at: "/data".into(),
        source: Source::Person("/srv/site/web".into()),
        write: true,
        folder: true,
        under: false,
    };
    let opens = |attach: &Attach| {
        let mut fake = Fake::new();
        let attached =
            attach_all(&mut fake, 9, std::slice::from_ref(attach), &sources(true), &Listing);
        attached.unwrap();
        fake.calls
    };
    let calls = [
        "open 5 srv folder=true write=true -> 1000",
        "open 1000 site folder=true write=true -> 1001",
        "close 1000",
        "open 1001 web folder=true write=true -> 1002",
        "close 1001",
    ];
    assert_eq!(opens(&attach)[..5], calls);
    // The bound folder that a place is within, too.
    attach.source = Source::Within { folder: "/srv/site/web".into(), path: "in/it".into() };
    let within = opens(&attach);
    assert_eq!(within[..5], calls);
    assert_eq!(within[5], "open 1002 in/it folder=true write=true -> 1003");

    // The assembly does so for a container made for an administrator.
    let mut plan = plan();
    assert!(assembled(&plan, None).1.has(&format!("open {} /devices/null ", startup::SLOT_ROOT)));
    plan.annotations.insert(layout::ASKER.into(), "alice".into());
    let (_, fake) = assembled(&plan, None);
    let devices = fake.made(&format!("open {} devices folder=true", startup::SLOT_ROOT));
    assert!(fake.has(&format!("open {devices} null folder=false")), "{:#?}", fake.calls);
}

#[test]
fn a_place_within_a_folder_is_opened_from_the_folder() {
    let attach = Attach {
        at: "/data/sub/file".into(),
        source: Source::Within { folder: "/home/alice/web".into(), path: "sub/file".into() },
        write: false,
        folder: false,
        under: false,
    };
    let from = sources(false);
    let mut fake = Fake::new();
    attach_all(&mut fake, 9, std::slice::from_ref(&attach), &from, &Listing).unwrap();
    let folder = fake.made("open 5 /home/alice/web folder=true write=false");
    let file = fake.made(&format!("open {folder} sub/file folder=false write=false"));
    assert!(fake.has(&format!("attach 9 data/sub/file {file}")), "{:#?}", fake.calls);
    for slot in [folder, file] {
        assert!(fake.has(&format!("close {slot}")), "{:#?}", fake.calls);
    }

    // Both are closed when the place cannot be attached.
    let mut fake = Fake::new();
    fake.failing = Some("attach");
    attach_all(&mut fake, 9, &[attach], &from, &Listing).unwrap_err();
    assert_eq!(fake.all("close ").len(), 2, "{:#?}", fake.calls);
}

#[test]
fn the_domain_is_named_for_the_id_with_the_plans_limits() {
    let linux = ALL.replace(
        r#""namespaces""#,
        r#""resources": {"memory": {"limit": 67108864}, "pids": {"limit": 32},
            "blockIO": {"weight": 500}}, "namespaces""#,
    );
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &linux, ""), None);
    result.unwrap();
    let name = domain_name("/system/state/hull/1000", ID);
    let domain = format!("create_domain {} {name} 100 16384", startup::SLOT_DOMAIN);
    assert_eq!(fake.calls[0], format!("{domain} -> 1000"));
    // 32 of the container's own, and linuxd's.
    assert_eq!(fake.calls[1], format!("set_threads 1000 {}", 32 + sysapi::domain::LINUXD_THREADS));
    let no = u64::MAX;
    assert_eq!(fake.calls[3], format!("set_io 1000 4950 [{no}, {no}, {no}, {no}]"));
}

/// The calls `create` makes for a plan whose `linux.resources` is `resources`.
fn cpu_calls(resources: &str, fake: Fake) -> Vec<String> {
    let linux =
        ALL.replace(r#""namespaces""#, &format!(r#""resources": {resources}, "namespaces""#));
    let (result, fake) = assembled_by(&plan_of(ROOT_SHELL, &linux, ""), fake, &Prefixes::default());
    result.unwrap();
    fake.calls.into_iter().filter(|call| call.contains("cpu")).collect()
}

#[test]
fn a_cpu_cap_is_set_over_the_domains_own_after_its_io() {
    let mut fake = Fake::new();
    fake.cap = CpuCap { period_ns: 50_000_000, ..CpuCap::default() };
    let calls = cpu_calls(r#"{"cpu": {"quota": 25000, "idle": 1}}"#, fake);
    assert_eq!(calls, ["cpu_cap 1000", "set_cpu 1000 25000000 50000000 0 true"]);
}

#[test]
fn a_cap_the_domain_has_already_is_not_set_again() {
    // Podman writes an idle of 0 for every container.
    let calls = cpu_calls(r#"{"cpu": {"idle": 0}}"#, Fake::new());
    assert_eq!(calls, ["cpu_cap 1000"]);
}

#[test]
fn a_plan_with_no_cpu_limits_asks_the_kernel_nothing_of_them() {
    assert_eq!(
        cpu_calls(r#"{"cpu": {"shares": 512}, "pids": {"limit": 3}}"#, Fake::new()),
        Vec::<String>::new()
    );
}

#[test]
fn cpus_alone_keep_the_domains_nodes_and_mems_alone_keep_its_cpus() {
    let mut fake = Fake::new();
    fake.sets = (vec![0b11], 0b10);
    let calls = cpu_calls(r#"{"cpu": {"cpus": "1,3"}}"#, fake);
    assert_eq!(calls, ["cpu_sets 1000", "set_cpus 1000 [10] 2"]);
    let mut fake = Fake::new();
    fake.sets = (vec![0b11], 0b10);
    let calls = cpu_calls(r#"{"cpu": {"mems": "0"}}"#, fake);
    assert_eq!(calls, ["cpu_sets 1000", "set_cpus 1000 [3] 1"]);
}

#[test]
fn a_domain_with_no_cpus_of_its_own_keeps_its_parents_when_only_nodes_are_set() {
    let calls = cpu_calls(r#"{"cpu": {"mems": "1"}}"#, Fake::new());
    assert_eq!(calls, ["cpu_sets 1000", "set_cpus 1000 [] 2"]);
}

#[test]
fn the_cap_and_the_sets_are_both_set_when_both_are_given() {
    let calls = cpu_calls(r#"{"cpu": {"quota": 25000, "cpus": "0", "mems": "0"}}"#, Fake::new());
    assert_eq!(
        calls,
        [
            "cpu_cap 1000",
            "set_cpu 1000 25000000 100000000 0 false",
            "cpu_sets 1000",
            "set_cpus 1000 [1] 1",
        ]
    );
}

#[test]
fn a_refused_cap_ends_the_assembly_with_the_kernels_words() {
    let linux =
        ALL.replace(r#""namespaces""#, r#""resources": {"cpu": {"quota": 500}}, "namespaces""#);
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &linux, ""), Some("set_cpu"));
    assert_eq!(result.unwrap_err(), "set_cpu: refused");
    assert!(!fake.has("make_number_space"), "{:#?}", fake.calls);
}

#[test]
fn the_spaces_are_made_from_the_plan() {
    let (result, fake) = assembled(&plan(), None);
    result.unwrap();
    let numbers = fake.made("make_number_space");
    let users = fake.made("make_user_map");
    let host = fake.made("make_host_name");
    let mut triple = Vec::new();
    for word in [0u32, 1000, 1] {
        triple.extend_from_slice(&word.to_le_bytes());
    }
    assert!(fake.has(&format!("make_user_map {triple:?} {triple:?}")));
    assert!(fake.has(r#"make_host_name "box" """#));
    assert!([numbers, users, host].iter().all(|space| !fake.has(&format!("join {space}"))));
}

#[test]
fn process_1_joins_the_spaces_before_its_filter_and_credentials() {
    let (made, fake) = first_of(&plan(), Some(&filter()), None);
    let first = made.unwrap().slot;
    let order = [
        format!("join {first} 91"),
        format!("join {first} 92"),
        format!("join {first} 93"),
        // Root of the map holds CAP_SYS_ADMIN: no flag.
        format!("exec_filter {first} 16 0"),
        format!("set_credentials {first} {}", Credentials::SIZE),
    ];
    let indexes: Vec<usize> = order.iter().map(|call| fake.at(call)).collect();
    assert!(indexes.windows(2).all(|pair| pair[0] < pair[1]), "{:#?}", fake.calls);
}

#[test]
fn without_a_uts_namespace_linuxd_is_given_the_machines_name() {
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &without("uts"), ""), None);
    result.unwrap();
    let host = fake.made(r#"make_host_name "machine" """#);
    let linuxd = linuxd_of(&fake);
    let shared = format!("share {linuxd} {host} {} {}", startup::SLOT_HOST, Rights::READ.bits());
    assert!(fake.has(&shared));
}

#[test]
fn the_ipc_filesystem_is_its_own_with_an_ipc_namespace_and_the_persons_without() {
    let (result, fake) = assembled(&plan(), None);
    result.unwrap();
    let base = fake.made(&format!("narrow {} given", startup::SLOT_ROOT));
    assert!(fake.has(&format!("memory_filesystem {base}")));
    assert!(!fake.calls.iter().any(|call| call.contains("/devices/shm")));
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &without("ipc"), ""), None);
    result.unwrap();
    let mapped = fake.made("map_owners");
    assert!(fake.has(&format!("open {mapped} /devices/shm folder=true write=true")));
}

/// `ALL` with the type `kind` joined by the path of process 77's, which
/// `ALL` leaves a `cgroup` out of.
fn joining(kind: &str) -> String {
    let path = format!(r#"{{"type": "{kind}", "path": "/proc/77/ns/{kind}"}}"#);
    if kind == "cgroup" {
        return ALL.replace(r#"{"type": "pid"}"#, &format!(r#"{{"type": "pid"}}, {path}"#));
    }
    ALL.replace(&format!(r#"{{"type": "{kind}"}}"#), &path)
}

#[test]
fn an_ipc_namespace_joined_by_its_path_is_a_file_the_keeper_holds_and_shm_is_its_own() {
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &joining("ipc"), ""), None);
    result.unwrap();
    let file = fake.made("namespace_of 77 Ipc");
    let keeper = fake.made("create_process ->");
    let rights = Rights::ALL.bits();
    let slot = startup::SLOT_FD_BASE + KEEPER_IPC;
    assert!(fake.has(&format!("share {keeper} {file} {slot} {rights}")), "{:#?}", fake.calls);
    // /dev/shm is the container's own, as a new namespace's has it, and
    // never the person's.
    let base = fake.made(&format!("narrow {} given", startup::SLOT_ROOT));
    assert!(fake.has(&format!("memory_filesystem {base}")));
    assert!(!fake.calls.iter().any(|call| call.contains("/devices/shm")));
    assert!(!fake.has("namespace_of 77 Cgroup"));
    // Without one, or with a namespace of its own, nothing is held.
    for linux in [ALL.to_string(), without("ipc")] {
        let (result, fake) = assembled(&plan_of(ROOT_SHELL, &linux, ""), None);
        result.unwrap();
        assert!(!fake.has("namespace_of"), "{linux}");
        // No call shares anything into the keeper's slot for it.
        let slot = (startup::SLOT_FD_BASE + KEEPER_IPC).to_string();
        let shared =
            fake.all("share ").into_iter().any(|call| call.split(' ').nth(3) == Some(&slot));
        assert!(!shared, "{slot}");
    }
}

#[test]
fn the_keeper_alone_holds_the_containers_shm_with_the_bypass_right_and_views_narrow_it() {
    let (result, fake) = assembled(&plan(), None);
    result.unwrap();
    let base = fake.made(&format!("narrow {} given", startup::SLOT_ROOT));
    let shm = fake.made(&format!("memory_filesystem {base}"));
    let keeper = fake.made("create_process ->");
    // Every right `memory_filesystem` gave, which radix-directory(2)'s
    // `ipc_records`, `ipc_restore` and `ipc_attach` of any segment need.
    let slot = startup::SLOT_FD_BASE + KEEPER_SHM;
    let all = Rights::ALL.bits();
    assert!(fake.has(&format!("share {keeper} {shm} {slot} {all}")), "{:#?}", fake.calls);
    let shares: Vec<_> = fake
        .all("share ")
        .into_iter()
        .filter(|call| call.split(' ').nth(2) == Some(&shm.to_string()))
        .collect();
    assert_eq!(shares.len(), 1, "{shares:?}");
    // Each view attaches it narrowed, without bypass: never as it is.
    let narrowed = format!("narrow {shm} given -> ");
    let given: Vec<&str> =
        fake.all(&narrowed).into_iter().filter_map(|call| call.strip_prefix(&narrowed)).collect();
    let view = fake.made_nth("make_view", 1);
    let at = fake.all(&format!("attach {view} dev/shm "))[0];
    assert!(given.iter().any(|slot| at.ends_with(&format!(" {slot}"))), "{at}: {given:?}");
    let attached = fake.all("attach").into_iter().any(|call| call.ends_with(&format!(" {shm}")));
    assert!(!attached, "{:#?}", fake.calls);
    // Without an IPC namespace of its own, the container's System V
    // objects are not the keeper's to read, and it holds no filesystem.
    for linux in [without("ipc"), joining("ipc")] {
        let (result, fake) = assembled(&plan_of(ROOT_SHELL, &linux, ""), None);
        result.unwrap();
        let slot = slot.to_string();
        let shared =
            fake.all("share ").into_iter().any(|call| call.split(' ').nth(3) == Some(&slot));
        assert!(!shared, "{linux}");
    }
}

#[test]
fn a_cgroup_namespace_joined_by_its_path_is_a_file_the_keeper_holds_and_none_is_shared() {
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &joining("cgroup"), ""), None);
    result.unwrap();
    let file = fake.made("namespace_of 77 Cgroup");
    let keeper = fake.made("create_process ->");
    let rights = Rights::ALL.bits();
    let slot = startup::SLOT_FD_BASE + KEEPER_CGROUP;
    assert!(fake.has(&format!("share {keeper} {file} {slot} {rights}")), "{:#?}", fake.calls);
    assert!(!fake.has("share_cgroup_namespace"));
    assert!(!fake.has("namespace_of 77 Ipc"));
}

#[test]
fn a_process_with_a_terminal_leads_a_session_on_it() {
    let mut plan = plan();
    plan.process.terminal = true;
    let (made, fake) = first_of(&plan, None, None);
    let first = made.unwrap().slot;
    let terminal = FIRST_FDS[0].0;
    assert!(fake.has(&format!("join {first} {terminal}")), "{:#?}", fake.calls);
    // Its other descriptors, and those of a process with no terminal, are
    // files as any.
    assert_eq!(fake.all("join ").len(), 5, "{:#?}", fake.calls);
}

#[test]
fn every_process_joins_the_ipc_and_cgroup_files_after_its_numbers() {
    let joined = Joined { ipc: Some(96), cgroup: Some(97), ..JOINED };
    let mut fake = Fake::new();
    let made = make_process(&mut fake, &joined, &plan().process, Some(&filter()), &FIRST_FDS);
    let first = made.unwrap().slot;
    // A join of the numbers makes the process's record whole, so those of
    // the files come after it; then the network, and the filter.
    let order = [
        format!("join {first} 91"),
        format!("join {first} 92"),
        format!("join {first} 93"),
        format!("join {first} 96"),
        format!("join {first} 97"),
        "narrow 95".to_string(),
        format!("exec_filter {first} 16 0"),
    ];
    let indexes: Vec<usize> = order.iter().map(|call| fake.at(call)).collect();
    assert!(indexes.windows(2).all(|pair| pair[0] < pair[1]), "{:#?}", fake.calls);
    // A container that joined none has its processes join the four spaces
    // it made.
    let (made, fake) = first_of(&plan(), None, None);
    made.unwrap();
    assert_eq!(fake.all("join ").len(), 4, "{:#?}", fake.calls);
    // And the process `exec` makes is put in them the same way.
    let mut fake = Fake::new();
    fake.programs.insert("/bin/sh".into());
    let started = exec_process(&mut fake, &joined, &plan().process, None, &[]);
    started.unwrap();
    let child = fake.made("create_process_in 89");
    for file in [96, 97] {
        assert!(fake.has(&format!("join {child} {file}")), "{file}");
    }
}

#[test]
fn a_file_that_cannot_be_joined_stops_the_process_that_joins_it() {
    let joined = Joined { ipc: Some(96), ..JOINED };
    let mut fake = Fake::new();
    fake.failing = Some("join");
    let made = make_process(&mut fake, &joined, &plan().process, None, &FIRST_FDS);
    assert_eq!(made.unwrap_err(), "join: refused");
}

#[test]
fn linuxd_starts_in_the_domain_with_its_slots_before_the_view_is_built() {
    let (result, fake) = assembled(&plan(), None);
    let built = result.unwrap();
    let linuxd = linuxd_of(&fake);
    let exec = fake.at(&format!("exec {linuxd} 72 linuxd serve --container"));
    assert!(fake.calls[exec].contains("LINUXD_MOUNTS=/system/state/hull/1000/x/mounts"));
    assert!(fake.calls[exec].contains("LINUXD_OOM_SCORE_ADJ=0"));
    // The domain's server, which a pause leaves running (ADR 0953).
    let made = &fake.calls[fake.at("create_process_in")];
    let domain = made.split_whitespace().nth(1).unwrap();
    assert!(fake.at(&format!("set_server {domain} {linuxd}")) < exec);
    // Its files' owners are the container's ids.
    let users = fake.made("make_user_map");
    let fs_root = fake.made(&format!("serve_fuse 70 {users}"));
    assert!(fake.at(&format!("open {fs_root} proc")) > exec);
    assert!(fake.has(&format!("share {linuxd} 70 {} ", startup::SLOT_FD_BASE + 3)));
    assert!(fake.has(&format!("share {linuxd} {fs_root} {} ", startup::SLOT_FD_BASE + 4)));
    let endpoint = fake.made("make_endpoint");
    let receive = Rights::RECEIVE.bits();
    assert!(fake.has(&format!("share {linuxd} {endpoint} {} {receive}", startup::SLOT_LINUX)));
    // Its root shows the domain's processes as /processes, attached as
    // the domain gives them: with the read right alone, which no copy can
    // be made of.
    let processes = fake.made("processes 1000");
    assert!(!fake.has(&format!("narrow {processes} ")));
    let root = fake.made("make_view");
    assert!(fake.has(&format!("attach {root} processes {processes}")));
    assert_eq!(built.linuxd, u64::from(linuxd) + 5000);
}

#[test]
fn linuxd_has_one_end_of_its_control_socket_as_its_5_and_the_keeper_the_other() {
    let (result, fake) = assembled(&plan(), None);
    result.unwrap();
    let (linuxd, keeper) = (linuxd_of(&fake), fake.made("create_process ->"));
    let given = fake.made("socket_pair ->");
    let kept = fake.made("socket_pair other");
    let all = Rights::ALL.bits();
    let fd = |n: u32| startup::SLOT_FD_BASE + n;
    assert!(fake.has(&format!("share {linuxd} {given} {} {all}", fd(5))));
    assert!(fake.has(&format!("share {keeper} {kept} {} {all}", fd(KEEPER_CONTROL))));
    // Once linuxd holds its end, the starter's would only keep it open.
    let exec = fake.at(&format!("exec {linuxd} "));
    assert!(fake.at(&format!("close {given}")) > exec);
    assert!(!fake.has(&format!("close {kept}")));
}

#[test]
fn a_linuxd_that_cannot_be_started_goes_with_both_ends_of_its_control_socket() {
    let mut fake = Fake::new();
    fake.failing = Some("exec");
    let daemon = Daemon {
        domain: 1,
        numbers: 2,
        users: 3,
        host: 4,
        endpoint: 5,
        connection: 6,
        fs_root: 7,
        root: 8,
        program: 9,
        stdio: [10, 11, 11],
        mounts_file: "/mounts".into(),
        oom_score_adj: 0,
    };
    assert_eq!(start_linuxd(&mut fake, &daemon, true).unwrap_err(), "exec: refused");
    let given = fake.made("socket_pair ->");
    let kept = fake.made("socket_pair other");
    assert!(fake.has(&format!("close {given}")) && fake.has(&format!("close {kept}")));
}

#[test]
fn each_place_is_opened_from_its_source_and_attached() {
    let (result, fake) = assembled(&plan(), None);
    result.unwrap();
    let mapped = fake.made("map_owners");
    let rootfs = fake
        .made(&format!("open {} /home/alice/b/rootfs folder=true write=true", startup::SLOT_ROOT));
    let usr = fake.made(&format!("open {rootfs} usr folder=true write=true"));
    let view = fake.made_nth("make_view", 1);
    // The view acts through the map, as every path in it is walked from
    // its root.
    assert!(fake.has(&format!("make_view {mapped}")));
    assert!(fake.has(&format!("attach {view} usr {usr}")));
    // The root filesystem lies under the view's root, and /dev's memory
    // filesystem under its /dev, each before the places on top of it.
    let whole = fake.made(&format!("narrow {rootfs} given"));
    let under = fake.at(&format!("attach_under {view} . {whole}"));
    assert!(under < fake.at(&format!("attach {view} usr {usr}")));
    let dev = fake.at(&format!("attach_under {view} dev "));
    assert!(fake.calls[dev - 1].starts_with("memory_filesystem"));
    assert!(dev < fake.at(&format!("attach {view} dev/null")));
    let null =
        fake.made(&format!("open {} /devices/null folder=false write=true", startup::SLOT_ROOT));
    assert!(fake.has(&format!("attach {view} dev/null {null}")));
    assert!(fake.has(&format!("attach_link {view} dev/fd /proc/self/fd")));
    let devices =
        fake.made(&format!("open {} /devices folder=true write=true", startup::SLOT_ROOT));
    assert!(fake.has(&format!("attach_names {view} devices {devices} ptmx,tty")));
    // A devpts mount is a folder of pseudo-terminals of the container's
    // own.
    let pts = fake.at(&format!("attach {view} dev/pts "));
    assert!(fake.calls[pts - 1].starts_with("pts_instance"));
    // A masked folder is an empty memory filesystem without the write
    // right.
    let lib = fake.at(&format!("attach {view} usr/lib"));
    let memory = fake.calls[lib - 3].rsplit(' ').next().unwrap().to_string();
    assert!(fake.calls[lib - 3].starts_with("memory_filesystem"));
    assert!(fake.calls[lib - 2].starts_with(&format!("narrow {memory} read")));
}

#[test]
fn memory_filesystems_are_the_containers_to_pay_for_and_as_large_as_its_file_says() {
    let mounts = r#", "mounts": [
        {"destination": "/dev/shm", "type": "tmpfs", "source": "shm", "options": ["size=64m"]}]"#;
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, ALL, mounts), None);
    result.unwrap();
    let base = fake.made(&format!("narrow {} given", startup::SLOT_ROOT));
    let domain = fake.made("create_domain");
    let made: Vec<_> = fake
        .all("memory_filesystem ")
        .into_iter()
        .map(|call| call.rsplit_once(" ->").unwrap().0.to_string())
        .collect();
    let of = |size: u64| format!("memory_filesystem {base} size={size} domain={domain}");
    // /dev/shm, which is made first, then /dev, /tmp and the masked folder.
    assert_eq!(made, [of(64 << 20), of(65536 << 10), of(0), of(0)]);
}

#[test]
fn process_1_is_given_the_view_and_descriptors_and_is_held_unstarted() {
    let (made, fake) = first_of(&plan(), None, None);
    let made = made.unwrap();
    let first = fake.made("create_process_in 89");
    assert_eq!(
        made,
        Made { slot: first, local: u64::from(first) - 990, machine: u64::from(first) + 5000 }
    );
    assert!(!fake.has("exec "));
    assert!(!fake.has(&format!("close {first}")));
    assert!(fake.has(&format!("share {first} 67 {} ", startup::SLOT_FD_BASE + 3)));
    assert!(fake.has(&format!("share {first} 90 {} ", startup::SLOT_ROOT)));
    // A container with a network space holds no network of the machine's.
    assert!(!fake.has(&format!("give_network {first}")));
    let mut fake = Fake::new();
    let joined = Joined { network: None, ..JOINED };
    make_process(&mut fake, &joined, &plan().process, None, &FIRST_FDS).unwrap();
    assert!(fake.has("give_network"));
    assert!(!fake.has("narrow"));
}

#[test]
fn a_process_1_that_cannot_be_made_goes_with_its_capability() {
    let (made, fake) = first_of(&plan(), None, Some("set_credentials"));
    assert_eq!(made.unwrap_err(), "set_credentials: refused");
    let first = fake.made("create_process_in 89");
    assert_eq!(fake.calls.last().unwrap(), &format!("close {first}"));
}

#[test]
fn the_keeper_is_started_last_holding_the_view_and_process_1_is_left_to_it() {
    let (result, fake) = assembled(&plan(), None);
    let built = result.unwrap();
    let keeper = fake.made("create_process ->");
    assert_eq!(built.keeper, u64::from(keeper) + 5000);
    // Only linuxd is made in the domain: process 1 would end with this
    // process, which ends before `start`.
    linuxd_of(&fake);
    let view = fake.made(&format!("narrow {} given", fake.made_nth("make_view", 1)));
    assert!(fake.has(&format!("share {keeper} {view} {} ", startup::SLOT_FD_BASE + KEEPER_VIEW)));
    let exec = fake.all(&format!("exec {keeper} 71 "))[0];
    let args = format!(
        "hull --root /system/state/hull/1000 keeper --linuxd {} --mounts \
         /system/state/hull/1000/x/mounts {ID}",
        built.linuxd
    );
    assert!(exec.contains(&args), "{exec}");
    assert!(exec.ends_with("PATH=/system/commands / /system/commands/hull"), "{exec}");
    assert!(fake.at("exec ") < fake.at(&format!("exec {keeper} ")));
}

#[test]
fn a_failure_part_way_stops_the_domain() {
    let (result, fake) = assembled(&plan(), Some("attach_link"));
    assert_eq!(result.unwrap_err(), "attach_link: refused");
    assert_eq!(fake.calls.last().unwrap(), "stop 1000");
    assert!(!fake.has("create_process ->"));
}

#[test]
fn rlimits_become_start_limits() {
    let process = r#"{"cwd": "/", "args": ["sh"],
        "rlimits": [{"type": "RLIMIT_NOFILE", "soft": 1024, "hard": 4096}]}"#;
    let (made, fake) = first_of(&plan_of(process, ALL, ""), None, None);
    let first = made.unwrap().slot;
    assert!(fake.has(&format!("start_limit {first} Files 1024 4096")));
}

#[test]
fn credentials_carry_the_ids_groups_and_capability_sets() {
    let process = r#"{"cwd": "/", "args": ["sh"],
        "user": {"uid": 33, "gid": 34, "additionalGids": [5, 6]},
        "capabilities": {"bounding": ["CAP_CHOWN", "CAP_KILL"], "permitted": ["CAP_KILL"],
                         "effective": ["CAP_KILL"]}}"#;
    let block = credentials(&plan_of(process, ALL, "").process).unwrap();
    let word = |at: usize| u32::from_le_bytes(block[at..at + 4].try_into().unwrap());
    let long = |at: usize| u64::from_le_bytes(block[at..at + 8].try_into().unwrap());
    assert_eq!(word(Credentials::OFFSET_USER), 33);
    assert_eq!(word(Credentials::OFFSET_FS_USER), 33);
    assert_eq!(word(Credentials::OFFSET_SAVED_GROUP), 34);
    assert_eq!(word(Credentials::OFFSET_GROUP_COUNT), 2);
    assert_eq!(word(Credentials::OFFSET_GROUPS + 4), 6);
    assert_eq!(long(Credentials::OFFSET_BOUNDING), 1 | 1 << 5);
    assert_eq!(long(Credentials::OFFSET_PERMITTED), 1 << 5);
    assert_eq!(long(Credentials::OFFSET_EFFECTIVE), 1 << 5);
    assert_eq!(long(Credentials::OFFSET_AMBIENT), 0);
}

#[test]
fn without_capabilities_root_keeps_every_one_and_another_user_none() {
    let long = |block: &[u8], at: usize| u64::from_le_bytes(block[at..at + 8].try_into().unwrap());
    let block = credentials(&plan().process).unwrap();
    assert_eq!(long(&block, Credentials::OFFSET_EFFECTIVE), (1 << 41) - 1);
    let user = r#"{"cwd": "/", "args": ["sh"], "user": {"uid": 5, "gid": 5}}"#;
    let block = credentials(&plan_of(user, ALL, "").process).unwrap();
    assert_eq!(long(&block, Credentials::OFFSET_PERMITTED), 0);
    assert_eq!(long(&block, Credentials::OFFSET_BOUNDING), (1 << 41) - 1);
}

#[test]
fn sets_the_kernel_would_refuse_are_named() {
    let process = r#"{"cwd": "/", "args": ["sh"],
        "capabilities": {"permitted": ["CAP_KILL"], "effective": ["CAP_CHOWN"]}}"#;
    let refused = credentials(&plan_of(process, ALL, "").process).unwrap_err();
    assert!(refused.contains("'process.capabilities.effective'"), "{refused}");
}

#[test]
fn the_filter_takes_no_new_privs_only_when_the_process_asks() {
    // Root of the map, with every capability, and a user with none: the
    // kernel asks neither for no_new_privs in a map.
    let user = r#"{"cwd": "/", "args": ["sh"], "user": {"uid": 5}}"#;
    for mut process in [plan().process, plan_of(user, ALL, "").process] {
        assert_eq!(filter_flags(&process), ExecFilterFlags::NONE);
        process.no_new_privileges = true;
        assert_eq!(filter_flags(&process), NO_NEW_PRIVS);
    }
    // radix-process(2)'s flag `no_new_privs = 2` is its bit 2.
    assert_eq!(NO_NEW_PRIVS.0, 1 << 2);
}

#[test]
fn process_1_and_an_exec_are_given_no_new_privs_as_no_new_privileges_says() {
    let filter = Filter { flags: ExecFilterFlags::LOG, ..filter() };
    for (asked, flags) in [("false", 0), ("true", NO_NEW_PRIVS.0)] {
        let with_log = flags | ExecFilterFlags::LOG.0;
        let process = format!(
            r#"{{"cwd": "/", "args": ["sh"], "user": {{"uid": 5}},
                "noNewPrivileges": {asked}}}"#
        );
        let plan = plan_of(&process, ALL, "");
        let (made, fake) = first_of(&plan, Some(&filter), None);
        let first = made.unwrap().slot;
        assert!(fake.has(&format!("exec_filter {first} 16 {with_log}")), "{:#?}", fake.calls);
        // Without a profile, no_new_privs comes with a filter that allows
        // every call, of one instruction.
        let (made, fake) = first_of(&plan, None, None);
        let bare = format!("exec_filter {} 8 {flags}", made.unwrap().slot);
        assert_eq!(fake.has(&bare), asked == "true", "{:#?}", fake.calls);
        assert_eq!(fake.has("exec_filter"), asked == "true", "{:#?}", fake.calls);
        let mut fake = Fake::new();
        fake.programs.insert("/bin/sh".into());
        let joined = Joined { host: None, ..JOINED };
        exec_process(&mut fake, &joined, &plan.process, Some(&filter), &[]).unwrap();
        let child = fake.made("create_process_in");
        assert!(fake.has(&format!("exec_filter {child} 16 {with_log}")), "{:#?}", fake.calls);
    }
}

#[test]
fn the_program_is_looked_for_in_path_as_go_looks() {
    let env = ["A=b".to_string(), "PATH=/usr/bin::rel".to_string()];
    assert_eq!(candidates("sh", &env, "/work"), ["/usr/bin/sh", "/work/sh", "/work/rel/sh"]);
    assert_eq!(candidates("./run", &env, "/work"), ["/work/run"]);
    assert_eq!(candidates("/bin/true", &[], "/"), ["/bin/true"]);
    assert_eq!(candidates("ls", &[], "/")[0], "/usr/local/sbin/ls");
    assert_eq!(not_found("nope"), "exec: \"nope\": executable file not found in $PATH");
    assert_eq!(not_found("/nope"), "exec: \"/nope\": stat /nope: no such file or directory");
}

#[test]
fn the_program_is_execed_from_the_first_path_that_has_it() {
    let mut fake = Fake::new();
    fake.programs.insert("/bin/sh".into());
    let program = Program {
        args: vec!["sh".into(), "-c".into(), "true".into()],
        env: vec!["PATH=/usr/bin:/bin".into()],
        cwd: "/".into(),
        umask: 0o077,
    };
    exec_in_view(&mut fake, 5, 6, &program).unwrap();
    assert!(fake.has("open_program 5 /usr/bin/sh missing"));
    let exec = &fake.calls[fake.at("exec 6 ")];
    assert!(exec.ends_with("sh -c true PATH=/usr/bin:/bin / /bin/sh"), "{exec}");
    assert_eq!(fake.at("umask 077") + 1, fake.at("exec 6 "));
    let mut empty = Fake::new();
    assert_eq!(exec_in_view(&mut empty, 5, 6, &program).unwrap_err(), not_found("sh"));
}

#[test]
fn a_search_in_path_goes_on_past_what_cannot_be_run_and_a_path_is_refused_as_it_is() {
    let mut fake = Fake::new();
    fake.refused.insert("/usr/bin/sh".into());
    fake.programs.insert("/bin/sh".into());
    let mut program = Program {
        args: vec!["sh".into()],
        env: vec!["PATH=/usr/bin:/bin".into()],
        cwd: "/".into(),
        umask: 0o022,
    };
    exec_in_view(&mut fake, 5, 6, &program).unwrap();
    assert!(fake.calls[fake.at("exec 6 ")].ends_with("/bin/sh"), "{:#?}", fake.calls);
    // One that opens, but that the process may not run, is as little of a
    // find; by its own path it is refused.
    fake.programs.insert("/usr/bin/sh".into());
    fake.denied.insert("/usr/bin/sh".into());
    fake.refused.clear();
    fake.calls.clear();
    exec_in_view(&mut fake, 5, 6, &program).unwrap();
    assert!(fake.calls[fake.at("exec 6 ")].ends_with("/bin/sh"), "{:#?}", fake.calls);
    let by_path = Program { args: vec!["/usr/bin/sh".into()], ..program.clone() };
    let refused = exec_in_view(&mut fake, 5, 6, &by_path).unwrap_err();
    assert_eq!(refused, "exec: \"/usr/bin/sh\": permission denied");
    fake.programs.clear();
    fake.refused.insert("/usr/bin/sh".into());
    assert_eq!(exec_in_view(&mut fake, 5, 6, &program).unwrap_err(), not_found("sh"));
    program.args = vec!["/usr/bin/sh".into()];
    let refused = exec_in_view(&mut fake, 5, 6, &program).unwrap_err();
    assert_eq!(refused, "exec: \"/usr/bin/sh\": permission denied");
}

#[test]
fn a_program_starts_with_the_mask_of_its_user_or_runcs() {
    let given = r#"{"cwd": "/", "args": ["sh"], "user": {"uid": 5, "umask": 63}}"#;
    assert_eq!(program_of(&plan_of(given, ALL, "").process).umask, 0o077);
    assert_eq!(program_of(&plan().process).umask, 0o022);
}

#[test]
fn limits_and_names_map_to_the_kernels() {
    assert_eq!(limit_kind("RLIMIT_NOFILE"), Some(LimitKind::Files));
    assert_eq!(limit_kind("RLIMIT_RTTIME"), Some(LimitKind::RealtimeTime));
    assert_eq!(limit_kind("RLIMIT_NOPE"), None);
    let ranges = [IdRange { inside: 0, outside: 1000, size: 1 }];
    assert_eq!(triples(&ranges).len(), 12);
    assert_eq!(thread_limit(u64::from(u32::MAX) + 1), NO_THREAD_LIMIT - 1);
    assert_eq!(thread_limit(NO_THREADS), NO_THREAD_LIMIT);
}

#[test]
fn a_domain_is_named_so_that_ids_that_start_alike_are_told_apart() {
    let full = "a".repeat(NAME_MAX as usize);
    assert_eq!(domain_name("/r", "short"), "short");
    assert_eq!(domain_name("/r", &full), full);
    let ids = ["myservice-production-web-1", "myservice-production-web-2"];
    let [one, two] = ids.map(|id| domain_name("/r", id));
    assert_eq!(one.len(), NAME_MAX as usize);
    assert!(one.starts_with("myservice-prod-") && two.starts_with("myservice-prod-"));
    assert_ne!(one, two);
    assert_ne!(one, domain_name("/other", ids[0]));
}

#[test]
fn an_update_sets_what_it_is_given_over_what_the_domain_has() {
    let updated = |limits: Limits| {
        let mut fake = Fake::new();
        fake.io = (200, [1000, 2000, NO_LIMIT, 40]);
        update(&mut fake, 7, &limits).unwrap();
        fake.calls
    };
    assert!(updated(Limits::default()).is_empty());
    let io = IoLimits { weight: Some(300), ..IoLimits::default() };
    assert_eq!(
        updated(Limits { io, ..Limits::default() }),
        ["io 7".to_string(), format!("set_io 7 300 [1000, 2000, {NO_LIMIT}, 40]")]
    );
    // A rate of 0 takes the rate away.
    let io = IoLimits { read_bytes: Some(5), write_bytes: Some(0), ..IoLimits::default() };
    assert_eq!(
        updated(Limits { io, ..Limits::default() })[1],
        format!("set_io 7 200 [5, {NO_LIMIT}, {NO_LIMIT}, 40]")
    );
    // No limit is a limit given.
    let none = Limits {
        cpu_weight: Some(50),
        memory_pages: Some(NO_LIMIT),
        threads: Some(NO_THREADS),
        ..Limits::default()
    };
    assert_eq!(
        updated(none),
        [
            "set_weight 7 50".to_string(),
            format!("set_memory_limit 7 {NO_LIMIT}"),
            format!("set_threads 7 {NO_THREAD_LIMIT}"),
        ]
    );
}

#[test]
fn an_exec_joins_the_containers_spaces_before_its_filter_and_runs_in_the_view() {
    let mut fake = Fake::new();
    fake.programs.insert("/bin/sh".into());
    let plan = plan();
    let (local, machine) =
        exec_process(&mut fake, &JOINED, &plan.process, Some(&filter()), &[(64, 0), (65, 1)])
            .unwrap();
    let child = fake.made("create_process_in 89");
    assert_eq!((local, machine), (u64::from(child) - 990, u64::from(child) + 5000));
    // The space goes in narrowed, with no control over it.
    let space = fake.made("narrow 95 space");
    let joins = [91, 92, 93, space].map(|what| fake.at(&format!("join {child} {what}")));
    assert!(joins.is_sorted());
    let filter = fake.at("exec_filter");
    assert!(joins[3] < filter && filter < fake.at("set_credentials"));
    assert!(fake.at(&format!("join {child} {space}")) < fake.at(&format!("close {space}")));
    assert!(fake.has(&format!("share {child} 90 {} ", startup::SLOT_ROOT)));
    assert!(fake.has(&format!("share {child} 65 {} ", startup::SLOT_FD_BASE + 1)));
    let endpoint = format!("share {child} 94 {} {}", startup::SLOT_LINUX, PROGRAM_ENDPOINT.bits());
    assert!(fake.has(&endpoint), "{:#?}", fake.calls);
    assert!(!fake.has("give_network"));
    assert!(!fake.has("create_process ->"));
    // Its numbers are read while it cannot have ended, and the keeper
    // keeps no capability to it.
    assert!(fake.at(&format!("local_number 91 {machine}")) < fake.at("exec "));
    assert!(fake.at("exec ") < fake.at(&format!("close {child}")));
    let mut without_host = Fake::new();
    without_host.programs.insert("/bin/sh".into());
    let joined = Joined { host: None, network: None, ..JOINED };
    exec_process(&mut without_host, &joined, &plan.process, None, &[]).unwrap();
    assert_eq!(without_host.all("join").len(), 2);
    assert!(without_host.has("give_network"));
}

#[test]
fn an_exec_that_fails_leaves_no_process_behind() {
    let plan = plan();
    for failing in ["set_credentials", "share", "open_program"] {
        let mut fake = Fake::new();
        fake.programs.insert("/bin/sh".into());
        fake.failing = Some(failing);
        assert!(exec_process(&mut fake, &JOINED, &plan.process, None, &[]).is_err());
        let child = fake.made("create_process_in");
        assert_eq!(fake.calls.last().unwrap(), &format!("close {child}"), "{failing}");
    }
    let mut missing = Fake::new();
    let refused = exec_process(&mut missing, &JOINED, &plan.process, None, &[]);
    assert_eq!(refused.unwrap_err(), not_found("sh"));
    assert!(!missing.has("exec "));
    assert!(missing.has(&format!("close {}", missing.made("create_process_in"))));
}

/// `plan()`'s file with `annotations` and `sysctl` added to its `linux`.
fn networked(annotations: &str, sysctl: &str) -> Plan {
    let linux = ALL.replace(r#""namespaces""#, &format!(r#""sysctl": {sysctl}, "namespaces""#));
    plan_of(ROOT_SHELL, &linux, &format!(r#", "annotations": {annotations}"#))
}

#[test]
fn a_network_space_is_made_put_on_its_segment_set_and_published_before_the_keeper() {
    let plan = networked(
        r#"{"org.dukovo.hull.network": "lab",
            "org.dukovo.hull.ports": "8080:80/tcp,5353:53/udp"}"#,
        r#"{"net.ipv4.ip_forward": "1", "net.ipv4.ping_group_range": "0 2147483647"}"#,
    );
    let prefixes = Prefixes { v4: vec![10, 89, 0, 0, 24], v6: Vec::new() };
    let (result, fake) = assembled_on(&plan, None, &prefixes);
    result.unwrap();
    let space = fake.made("make_network_space");
    let segment = fake.made("open_segment lab");
    assert!(fake.has("open_segment lab [10, 89, 0, 0, 24] []"));
    // The place is the next free host of each address, and the segment's
    // capability goes once the space has it.
    let joined = fake.at(&format!("join_segment {space} {segment} [] []"));
    assert!(
        fake.at("make_network_space") < fake.at("open_segment") && fake.at("open_segment") < joined
    );
    assert!(joined < fake.at(&format!("close {segment}")));
    // Each parameter, in the order of the table, then each port.
    let steps = [
        format!("set_setting {space} ip_forward 1"),
        format!("set_setting {space} ping_group_range 0 2147483647"),
        format!("publish {space} tcp 8080 80"),
        format!("publish {space} udp 5353 53"),
    ];
    let at: Vec<usize> = steps.iter().map(|step| fake.at(step)).collect();
    assert!(joined < at[0] && at.is_sorted(), "{:#?}", fake.calls);
    // The keeper holds it, with every right, and the person's network too,
    // to open segments through.
    let keeper = fake.made("create_process ->");
    let given = format!("share {keeper} {space} {KEEPER_SPACE} {}", Rights::ALL.bits());
    assert!(fake.has(&given), "{:#?}", fake.calls);
    assert!(fake.has(&format!("give_network {keeper}")));
    // The domain and linuxd have none.
    assert!(!fake.has(&format!("share {} {space}", linuxd_of(&fake))));
}

#[test]
fn a_network_space_on_the_default_segment_asks_for_no_prefix() {
    let (result, fake) = assembled(&plan(), None);
    result.unwrap();
    assert!(fake.has("open_segment default [] []"));
    assert!(!fake.has("set_setting"));
    assert!(!fake.has("publish"));
}

#[test]
fn a_network_space_on_no_segment_is_set_and_published_and_joins_none() {
    let plan = networked(
        r#"{"org.dukovo.hull.network": "none", "org.dukovo.hull.ports": "8080:80"}"#,
        r#"{"net.ipv4.ip_forward": "1"}"#,
    );
    let (result, fake) = assembled(&plan, None);
    result.unwrap();
    let space = fake.made("make_network_space");
    assert!(!fake.has("open_segment") && !fake.has("join_segment"), "{:#?}", fake.calls);
    assert!(fake.has(&format!("set_setting {space} ip_forward 1")));
    assert!(fake.has(&format!("publish {space} tcp 8080 80")));
}

#[test]
fn a_network_joined_by_its_path_is_the_space_of_that_process_and_takes_its_settings() {
    let linux =
        ALL.replace(r#"{"type": "network"}"#, r#"{"type": "network", "path": "/proc/77/ns/net"}"#);
    let linux =
        linux.replace(r#""namespaces""#, r#""sysctl": {"net.ipv4.ip_forward": "0"}, "namespaces""#);
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &linux, ""), None);
    result.unwrap();
    let space = fake.made("namespace_of 77 Network");
    assert!(fake.has(&format!("set_setting {space} ip_forward 0")));
    // It is no space of this container's making, on no segment of its
    // choosing, with nothing to publish.
    for call in ["make_network_space", "open_segment", "join_segment", "publish"] {
        assert!(!fake.has(call), "{call}");
    }
    let keeper = fake.made("create_process ->");
    assert!(fake.has(&format!("share {keeper} {space} {KEEPER_SPACE} ")));
}

#[test]
fn a_container_with_no_network_namespace_is_on_the_persons_network() {
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &without("network"), ""), None);
    result.unwrap();
    for call in ["make_network_space", "namespace_of", "open_segment", "set_setting", "publish"] {
        assert!(!fake.has(call), "{call}");
    }
    let keeper = fake.made("create_process ->");
    assert!(fake.has(&format!("give_network {keeper}")));
    assert!(!fake.has(&format!("{KEEPER_SPACE} ")), "{:#?}", fake.calls);
    // Its ping range is recorded and no space holds it.
    let linux = without("network").replace(
        r#""namespaces""#,
        r#""sysctl": {"net.ipv4.ping_group_range": "0 9"}, "namespaces""#,
    );
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &linux, ""), None);
    result.unwrap();
    assert!(!fake.has("set_setting"));
}

#[test]
fn a_port_that_cannot_be_published_takes_the_ones_before_it_back() {
    let port = |host, protocol, address: &str| {
        let address = address.parse().ok();
        Publish { host, container: 80, protocol, address }
    };
    // One port on two addresses is two publications, each taken back alone.
    let ports = [
        port(8080, Protocol::Tcp, "127.0.0.1"),
        port(8080, Protocol::Tcp, "192.0.2.1"),
        port(8082, Protocol::Udp, ""),
    ];
    let mut fake = Fake::new();
    fake.publishes_allowed = Some(2);
    let refused = publish_ports(&mut fake, 1000, &ports).unwrap_err();
    assert_eq!(refused, "publish: refused");
    // The last that was published goes first.
    let published: Vec<&str> = fake
        .calls
        .iter()
        .filter(|call| call.starts_with("publish") || call.starts_with("unpublish"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        published,
        [
            "publish 1000 tcp 8080 80 on 127.0.0.1",
            "publish 1000 tcp 8080 80 on 192.0.2.1",
            "publish 1000 udp 8082",
            "unpublish 1000 tcp 8080 on 192.0.2.1",
            "unpublish 1000 tcp 8080 on 127.0.0.1",
        ]
    );
    let mut fake = Fake::new();
    publish_ports(&mut fake, 1000, &ports).unwrap();
    unpublish_ports(&mut fake, 1000, &ports).unwrap();
    assert_eq!(fake.all("unpublish").len(), 3);
}

#[test]
fn a_failure_in_the_network_steps_stops_the_domain() {
    let plan = networked(r#"{"org.dukovo.hull.ports": "8080:80"}"#, "{}");
    for failing in ["make_network_space", "open_segment", "join_segment", "publish"] {
        let (result, fake) = assembled(&plan, Some(failing));
        assert_eq!(result.unwrap_err(), format!("{failing}: refused"));
        assert_eq!(fake.calls.last().unwrap(), "stop 1000", "{failing}");
        assert!(!fake.has("create_process ->"), "{failing}");
    }
}

#[test]
fn a_namespace_joined_by_its_path_is_that_processs_and_not_made() {
    let kinds = |kind: &str| format!(r#"{{"type": "{kind}", "path": "/proc/77/ns/{kind}"}}"#);
    let linux = ALL
        .replace(r#"{"type": "pid"}"#, &kinds("pid"))
        .replace(r#"{"type": "uts"}"#, &kinds("uts"))
        .replace(r#"{"type": "user"}"#, &kinds("user"))
        .replace(r#""uidMappings": [{"containerID": 0, "hostID": 1000, "size": 1}],"#, "")
        .replace(r#""gidMappings": [{"containerID": 0, "hostID": 1000, "size": 1}]"#, r#""x": 1"#);
    let linux = linux.replace(r#", "x": 1"#, "");
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &linux, ""), None);
    result.unwrap();
    let numbers = fake.made("namespace_of 77 Numbers");
    let users = fake.made("namespace_of 77 Users");
    let host = fake.made("namespace_of 77 Host");
    for call in ["make_number_space", "make_user_map", "make_host_name"] {
        assert!(!fake.has(call), "{call}");
    }
    // linuxd and the keeper are given the joined ones, as they would be
    // given their own.
    let linuxd = linuxd_of(&fake);
    for (object, slot) in
        [(numbers, startup::SLOT_NUMBERS), (users, startup::SLOT_USERS), (host, startup::SLOT_HOST)]
    {
        assert!(fake.has(&format!("share {linuxd} {object} {slot} ")), "{slot}");
    }
    assert!(fake.has(&format!("map_owners {} {users}", fake.made("narrow 7 given"))));
}

#[test]
fn a_container_with_no_mount_namespace_has_its_makers_view() {
    let (result, fake) = assembled(&plan(), None);
    result.unwrap();
    assert!(!fake.has("make_view_shared"));
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &without("mount"), ""), None);
    result.unwrap();
    let mapped = fake.made("map_owners");
    let view = fake.made(&format!("make_view_shared {mapped}"));
    // The place attached under it are the same; linuxd's own view is its
    // own.
    assert!(fake.has(&format!("attach_under {view} . ")));
    assert!(
        fake.has(&format!(
            "make_view {}",
            fake.made(&format!("narrow {} given", startup::SLOT_ROOT))
        ))
    );
}

#[test]
fn a_container_with_no_cgroup_namespace_shares_its_makers_after_its_limits() {
    let linux = ALL.replace(
        r#""namespaces""#,
        r#""resources": {"pids": {"limit": 32}, "blockIO": {"weight": 500}}, "namespaces""#,
    );
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &linux, ""), None);
    result.unwrap();
    let share = format!("share_cgroup_namespace 1000 {}", startup::SLOT_DOMAIN);
    assert!(fake.at("set_io") < fake.at(&share), "{:#?}", fake.calls);
    assert!(fake.at(&share) < fake.at("make_number_space"));
    // With one of its own, nothing is shared.
    let own = ALL.replace(r#"{"type": "pid"}"#, r#"{"type": "pid"}, {"type": "cgroup"}"#);
    let (result, fake) = assembled(&plan_of(ROOT_SHELL, &own, ""), None);
    result.unwrap();
    assert!(!fake.has("share_cgroup_namespace"));
}

#[test]
fn the_container_view_and_linuxds_view_each_have_places_attached() {
    // The lock flag is set by the kernel system's attach calls, which have
    // no host test: the recording is of what the assembly asks of them.
    let (result, fake) = assembled(&plan(), None);
    result.unwrap();
    assert!(fake.all("attach ").len() >= 2);
    let views = [fake.made_nth("make_view", 0), fake.made_nth("make_view", 1)];
    for view in views {
        assert!(!fake.all(&format!("attach {view} ")).is_empty(), "{view}");
    }
}

#[test]
fn connect_gives_the_space_one_more_place_on_the_network_named() {
    let mut fake = Fake::new();
    let network = Definition::new("lab", Some("10.89.0.0/24"), None).unwrap();
    let join = Join { network, ip: Some("10.89.0.7".parse().unwrap()) };
    connect(&mut fake, 90, "c1", &join).unwrap();
    assert!(fake.has("places 90"));
    let segment = fake.made("open_segment lab [10, 89, 0, 0, 24] []");
    let joined = fake.at(&format!("join_place 90 {segment} eth0 100 Some(10.89.0.7) None"));
    assert!(joined < fake.at(&format!("close {segment}")));
    // An IPv6 address goes in the other slot, and none asks for the next
    // free host of each.
    let mut fake = Fake::new();
    let network = Definition::default_network();
    connect(
        &mut fake,
        90,
        "c1",
        &Join { network: network.clone(), ip: Some("fd00:88::9".parse().unwrap()) },
    )
    .unwrap();
    assert!(fake.has("join_place 90 1000 eth0 100 None Some(fd00:88::9)"));
    let mut fake = Fake::new();
    connect(&mut fake, 90, "c1", &Join { network, ip: None }).unwrap();
    assert!(fake.has("join_place 90 1000 eth0 100 None None"));
}

#[test]
fn connect_takes_the_first_free_interface_with_the_metric_of_its_number() {
    let mut fake = Fake::new();
    fake.links = vec![
        Link { index: 2, name: "eth0".into(), segment: "default".into(), ..Link::default() },
        Link { index: 4, name: "eth2".into(), segment: "lab".into(), ..Link::default() },
    ];
    let network = Definition::new("other", Some("10.90.0.0/24"), None).unwrap();
    connect(&mut fake, 90, "c1", &Join { network: network.clone(), ip: None }).unwrap();
    // eth1's metric is the kernel's for eth1, as `join_segment` gives it.
    assert!(fake.has("join_place 90 1000 eth1 101 None None"), "{:#?}", fake.calls);
    let links = fake.links.clone();
    let mut fake = Fake::new();
    fake.links = links;
    fake.links.push(Link { index: 5, name: "eth1".into(), ..Link::default() });
    let other = Definition::new("third", Some("10.91.0.0/24"), None).unwrap();
    connect(&mut fake, 90, "c1", &Join { network: other, ip: None }).unwrap();
    assert!(fake.has("join_place 90 1000 eth3 103 None None"), "{:#?}", fake.calls);
}

#[test]
fn connect_to_a_network_the_space_is_on_says_which_and_changes_nothing() {
    let mut fake = Fake::new();
    fake.links =
        vec![Link { index: 2, name: "eth0".into(), segment: "default".into(), ..Link::default() }];
    let join = Join { network: Definition::default_network(), ip: None };
    let refused = connect(&mut fake, 90, "c1", &join).unwrap_err();
    assert_eq!(
        refused,
        "container c1 is already connected to network default: network is already connected"
    );
    assert!(!fake.has("open_segment") && !fake.has("join_place"));
}

#[test]
fn connect_with_every_place_taken_says_so() {
    let mut fake = Fake::new();
    fake.links = (0..8)
        .map(|number| Link {
            index: number + 2,
            name: format!("eth{number}"),
            segment: format!("net{number}"),
            ..Link::default()
        })
        .collect();
    let join = Join { network: Definition::default_network(), ip: None };
    let refused = connect(&mut fake, 90, "c1", &join).unwrap_err();
    assert_eq!(refused, "container c1 is on 8 networks, which is as many as a network space takes");
    assert!(!fake.has("join_place"));
}

#[test]
fn disconnect_takes_only_the_place_on_the_network_named() {
    let mut fake = Fake::new();
    fake.links = vec![
        Link { index: 2, name: "eth0".into(), segment: "default".into(), ..Link::default() },
        Link { index: 3, name: "eth1".into(), segment: "lab".into(), ..Link::default() },
    ];
    disconnect(&mut fake, 90, "c1", "lab").unwrap();
    assert_eq!(fake.calls, ["places 90", "leave_place 90 3"]);
    let mut fake = Fake::new();
    let refused = disconnect(&mut fake, 90, "c1", "lab").unwrap_err();
    assert_eq!(refused, "container c1 is not connected to network lab");
    assert!(!fake.has("leave_place"));
}
