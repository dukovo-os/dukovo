// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tree of a container's linuxd, on a [`kernel::Fake`] machine whose
//! `/processes` is the container's domain's view and a
//! [`container::Fake`] number space, user map, host name and domain.
//!
//! The machine numbers of these tests are all above 80000, and the
//! container's below 10, so that a machine number in any text a test
//! reads is found by looking for "800".

use radix_abi::resource_domain::NO_LIMIT;

use super::super::container::{self, Figures, IdMap, Range};
use super::super::kernel::Fake;
use super::super::node::{Entry, Fixed, Node};
use super::*;
use crate::netlink::NoFiles;

/// The container's init, and the thread it started: processes 1 and
/// threads 1 and 3 there.
const INIT: &str = "number: 80001\nname: init\nstate: running\nthreads: 2\nuser: 1000\n\
    user_group: 100\nparent: 80000\ngroup: 80001\nsession: 80001\nterminal_group: 80000\n\
    user_ns: 2000000000\nsystem_ns: 500000\nrun: sleeping\ndirectory: /\nprogram: /init\n";
/// A child of init, process 2 there.
const CHILD: &str = "number: 80005\nname: sleep\nstate: running\nthreads: 1\nuser: 1000\n\
    user_group: 100\nparent: 80001\ngroup: 80001\nsession: 80001\nuser_ns: 1000000000\n\
    system_ns: 500000\nrun: sleeping\ndirectory: /\nprogram: /sleep\n";
/// What each has open: a device to read and write, a file to read, a pipe to
/// write to, and an object that is no file.
const FILES: &str = "fd=3 kind=char access=rw id=3 path=/dev/null\n\
    fd=4 kind=file access=r id=4 path=/a\nfd=5 kind=pipe access=w id=5\nfd=6 kind=timer id=6\n";
/// The runtime's own process, in the domain but not in the space.
const OUTSIDE: &str = "number: 80000\nname: linuxd\nthreads: 1\nuser: 1000\nuser_group: 100\n\
    parent: 1\ngroup: 80000\nsession: 80000\nrun: sleeping\n";

fn machine() -> Fake {
    Fake::new()
        .with("/kernel/cpus", "2\n")
        .with("/processes/stat", "running: 1\nboot_time_ns: 1700000000123456789\n")
        .with("/processes/uptime", "uptime_ns: 5000000000\n")
        .with("/processes/loadavg", "load_1: 0.05\nload_5: 0.10\nload_15: 1.25\n")
        .with("/processes/meminfo", "total: 4194304 KiB\nfree: 2097152 KiB\n")
        .with("/processes/80001/status", INIT)
        .with("/processes/80001/cmdline", "init\0")
        .with("/processes/80001/maps", "00400000-00401000 r-xp 00000000 00:00 0 /init\n")
        .with("/processes/80001/files", FILES)
        .with(
            "/processes/80001/threads",
            "number=80001 run=sleeping cpu=0 name=init\nnumber=80003 run=sleeping cpu=1 name=io\n",
        )
        .with("/processes/80005/status", CHILD)
        .with("/processes/80005/cmdline", "sleep\0 5\0")
        .with("/processes/80005/maps", "00400000-00401000 r-xp 00000000 00:00 0 /sleep\n")
        .with("/processes/80005/files", FILES)
        .with("/processes/80005/threads", "number=80005 run=sleeping cpu=0 name=sleep\n")
        .with("/processes/80000/status", OUTSIDE)
        .with("/processes/80000/threads", "number=80000 run=sleeping cpu=0 name=linuxd\n")
        .with("/system/settings/hostname", "the-machine\n")
}

fn space() -> container::Fake {
    container::Fake::new(&[(1, 80001), (2, 80005), (3, 80003)])
}

fn tree_of(container: container::Fake) -> Tree<Fake> {
    Tree::new(machine(), Arc::new(Netlinks::new(Box::new(NoFiles))), None, (1000, 100))
        .in_container(Box::new(container))
}

fn tree() -> Tree<Fake> {
    tree_of(space())
}

fn names(children: &[Child]) -> Vec<&str> {
    children.iter().map(|child| child.name.as_str()).collect()
}

fn text(tree: &Tree<Fake>, node: Node) -> String {
    String::from_utf8(tree.read_file(node, 0).unwrap()).unwrap()
}

fn process(pid: u64, entry: Entry) -> Node {
    Node::process(pid, entry).unwrap()
}

/// The file `name` of the container's cgroup.
fn cgroup(tree: &Tree<Fake>, name: &str) -> String {
    let node = tree.lookup(Node::Fixed(Fixed::SysFsCgroup), name, 80001).unwrap().node;
    text(tree, node)
}

#[test]
fn proc_lists_the_containers_processes_by_their_numbers_there() {
    let children = tree().children(Node::Fixed(Fixed::Proc), 0).unwrap();
    let listed: Vec<&str> =
        names(&children).into_iter().filter(|name| decimal(name).is_some()).collect();
    assert_eq!(listed, ["1", "2"]);
}

#[test]
fn a_process_outside_the_space_is_not_found_by_either_number() {
    let tree = tree();
    let proc = Node::Fixed(Fixed::Proc);
    assert_eq!(tree.lookup(proc, "80001", 80001), Err(libc::ENOENT));
    assert_eq!(tree.lookup(proc, "80000", 80001), Err(libc::ENOENT));
    assert_eq!(tree.lookup(proc, "9", 80001), Err(libc::ENOENT));
    assert!(tree.lookup(proc, "1", 80001).is_ok());
}

#[test]
fn self_is_the_readers_number_in_the_space() {
    let tree = tree();
    assert_eq!(tree.readlink(Node::Fixed(Fixed::ProcSelf), 80005, 80005).unwrap(), b"2");
    // Thread 3 of process 1, and a thread that is not in the space.
    let thread_self = Node::Fixed(Fixed::ProcThreadSelf);
    assert_eq!(tree.readlink(thread_self, 80001, 80003).unwrap(), b"1/task/3");
    assert_eq!(tree.readlink(thread_self, 80001, 80000), Err(libc::ENOENT));
    assert_eq!(tree.attr(Node::Fixed(Fixed::ProcSelf), 80005).unwrap().size, 1);
}

#[test]
fn a_reader_outside_the_space_has_no_self() {
    let tree = tree();
    assert_eq!(tree.readlink(Node::Fixed(Fixed::ProcSelf), 80000, 80000), Err(libc::ENOENT));
    assert_eq!(tree.readlink(Node::Fixed(Fixed::ProcThreadSelf), 80000, 80000), Err(libc::ENOENT));
}

#[test]
fn status_has_the_numbers_of_the_space_and_the_owners_inside() {
    let tree = tree();
    let status = text(&tree, process(2, Entry::Status));
    for line in [
        "Tgid:\t2\n",
        "Pid:\t2\n",
        "PPid:\t1\n",
        "NStgid:\t2\n",
        "NSpid:\t2\n",
        "NSpgid:\t1\n",
        "NSsid:\t1\n",
        "Uid:\t0\t0\t0\t0\n",
        "Gid:\t0\t0\t0\t0\n",
    ] {
        assert!(status.contains(line), "{line:?} in {status}");
    }
    let thread = Node::thread(1, 3, Entry::Status).unwrap();
    assert!(text(&tree, thread).contains("Pid:\t3\n"));
}

#[test]
fn a_parent_outside_the_space_is_process_0() {
    let status = text(&tree(), process(1, Entry::Status));
    assert!(status.contains("PPid:\t0\n"), "{status}");
    let stat = text(&tree(), process(1, Entry::Stat));
    assert!(stat.starts_with("1 (init) S 0 1 1 "), "{stat}");
}

#[test]
fn the_directories_of_a_process_show_its_owner_inside() {
    let tree = tree();
    let found = tree.lookup(Node::Fixed(Fixed::Proc), "1", 80001).unwrap();
    assert_eq!((found.user, found.group), (0, 0));
    let mut other = space();
    other.map.owner = 1001;
    other.unmapped.push(80001);
    let found = tree_of(other).lookup(Node::Fixed(Fixed::Proc), "1", 80001).unwrap();
    assert_eq!((found.user, found.group), (65534, 0));
}

/// A container whose process 2 is user and group 33's and 34's.
fn with_two_users() -> container::Fake {
    let mut container = space();
    container.owners.insert(80005, (33, 34));
    container
}

#[test]
fn the_files_of_a_process_belong_to_its_user_inside() {
    let tree = tree_of(with_two_users());
    let owner = |node| {
        let attr = tree.attr(node, 80001).unwrap();
        (attr.user, attr.group)
    };
    assert_eq!(owner(process(1, Entry::Dir)), (0, 0));
    for node in [
        process(2, Entry::Dir),
        process(2, Entry::Status),
        process(2, Entry::Fd),
        Node::thread(2, 2, Entry::Dir).unwrap(),
        Node::descriptor(2, 3).unwrap(),
    ] {
        assert_eq!(owner(node), (33, 34), "{node:?}");
    }
}

#[test]
fn only_its_user_and_a_tracer_look_into_a_process() {
    // Process 1 is root's and process 2 user 33's.
    let files = |pid| {
        [
            process(pid, Entry::Maps),
            process(pid, Entry::Environ),
            Node::thread(pid, pid, Entry::Maps).unwrap(),
        ]
    };
    let links = |pid| {
        [
            process(pid, Entry::Cwd),
            process(pid, Entry::Root),
            process(pid, Entry::Exe),
            Node::thread(pid, pid, Entry::Cwd).unwrap(),
            Node::descriptor(pid, 3).unwrap(),
        ]
    };
    let mut tracing = with_two_users();
    tracing.tracers.push(80001);
    let mut early = space();
    early.unmapped.push(80005);
    for (container, asker, pid, may) in [
        (with_two_users(), 80005, 1, false),
        // Root without CAP_SYS_PTRACE.
        (with_two_users(), 80001, 2, false),
        (with_two_users(), 80001, 1, true),
        (with_two_users(), 80005, 2, true),
        (tracing, 80001, 2, true),
        (space(), 80005, 1, true),
        // An asker the kernel does not name.
        (space(), 0, 1, false),
        (early.clone(), 80001, 2, false),
        (early, 80005, 2, true),
    ] {
        let tree = tree_of(container);
        let refused = if may { None } else { Some(libc::EACCES) };
        for node in files(pid) {
            assert_eq!(tree.open(node, asker).err(), refused, "{asker} opens {node:?}");
            assert_eq!(tree.read_file(node, asker).err(), refused, "{asker} reads {node:?}");
        }
        for node in links(pid) {
            let read = tree.readlink(node, asker, asker);
            assert_eq!(read.err(), refused, "{asker} follows {node:?}");
            assert_eq!(tree.attr(node, asker).unwrap().size > 0, may, "{node:?}");
        }
        // What Linux shows everyone.
        for entry in [Entry::Status, Entry::Stat, Entry::Statm, Entry::Comm, Entry::Cmdline] {
            assert_eq!(tree.open(process(pid, entry), asker), Ok(()), "{entry:?}");
            assert!(tree.read_file(process(pid, entry), asker).is_ok(), "{entry:?}");
        }
    }
}

#[test]
fn the_files_of_a_process_have_the_modes_of_linux() {
    let tree = tree();
    let mode = |node| tree.attr(node, 80001).unwrap().mode;
    for (entry, expected) in [
        (Entry::Dir, 0o555),
        (Entry::Task, 0o555),
        (Entry::Net, 0o555),
        (Entry::Fd, 0o500),
        (Entry::Environ, 0o400),
        (Entry::Maps, 0o444),
        (Entry::Cmdline, 0o444),
        (Entry::Exe, 0o777),
        (Entry::Cwd, 0o777),
        (Entry::Root, 0o777),
        // Its user may write these on Linux; linuxd takes no write of them.
        (Entry::Comm, 0o444),
        (Entry::OomScoreAdj, 0o444),
        (Entry::UidMap, 0o444),
    ] {
        assert_eq!(mode(process(1, entry)), expected, "{entry:?}");
    }
    // The link of a descriptor has what it is open for.
    for (fd, expected) in [(3, 0o700), (4, 0o500), (5, 0o300)] {
        assert_eq!(mode(Node::descriptor(1, fd).unwrap()), expected, "{fd}");
    }
}

#[test]
fn the_threads_are_listed_by_their_numbers_in_the_space() {
    let tree = tree();
    let tasks = tree.children(process(1, Entry::Task), 0).unwrap();
    assert_eq!(names(&tasks), ["1", "3"]);
    assert_eq!(tree.attr(Node::thread(1, 80003, Entry::Dir).unwrap(), 80001), Err(libc::ENOENT));
}

#[test]
fn a_loadavg_and_stat_count_only_the_containers_processes() {
    let tree = tree();
    let stat = text(&tree, Node::Fixed(Fixed::ProcStat));
    assert!(stat.contains("\nprocesses 2\n"), "{stat}");
    let load = text(&tree, Node::Fixed(Fixed::ProcLoadavg));
    assert!(load.ends_with(" 1/3 2\n"), "{load}");
}

#[test]
fn a_containers_boot_time_clock_moves_its_uptime_and_start_times() {
    let mut moved = space();
    // A day ahead of the machine's, as a container restored there reads.
    moved.boottime_ns = 86_400_000_000_000;
    let ahead = tree_of(moved);
    assert_eq!(text(&ahead, Node::Fixed(Fixed::ProcUptime)), "86405.00 0.00\n");
    let stat = text(&ahead, Node::Fixed(Fixed::ProcStat));
    assert!(stat.contains("\nbtime 1699913600\n"), "{stat}");
    // Field 22, the start time in ticks: init started as the machine did.
    let fields: Vec<String> =
        text(&ahead, process(1, Entry::Stat)).split(' ').map(str::to_string).collect();
    assert_eq!(fields[21], "8640000");
    // Without an offset, the machine's.
    assert_eq!(text(&tree(), Node::Fixed(Fixed::ProcUptime)), "5.00 0.00\n");
}

#[test]
fn uid_map_has_linuxs_format() {
    let tree = tree();
    assert_eq!(text(&tree, process(1, Entry::UidMap)), "         0       1000          1\n");
    assert_eq!(text(&tree, process(1, Entry::GidMap)), "         0        100          1\n");
    assert_eq!(text(&tree, process(1, Entry::Setgroups)), "allow\n");
}

#[test]
fn a_map_of_several_ranges_is_one_line_each() {
    let mut other = space();
    other.map.users = IdMap::new(vec![
        Range { inside: 0, outside: 1000, count: 1 },
        Range { inside: 1, outside: 100_000, count: 65_536 },
    ]);
    let text = text(&tree_of(other), process(1, Entry::UidMap));
    assert_eq!(text, "         0       1000          1\n         1     100000      65536\n");
}

#[test]
fn the_map_files_are_a_containers_alone() {
    let plain = Tree::new(machine(), Arc::new(Netlinks::new(Box::new(NoFiles))), None, (1000, 100));
    let dir = Node::process(80001, Entry::Dir).unwrap();
    assert_eq!(plain.lookup(dir, "uid_map", 1), Err(libc::ENOENT));
    assert!(!names(&plain.children(dir, 0).unwrap()).contains(&"uid_map"));
    let listed = tree().children(process(1, Entry::Dir), 0).unwrap();
    for name in ["uid_map", "gid_map", "setgroups"] {
        assert!(names(&listed).contains(&name), "{name}");
    }
}

#[test]
fn the_host_name_is_the_containers() {
    let tree = tree();
    assert_eq!(text(&tree, Node::Fixed(Fixed::KernelHostname)), "box\n");
    assert_eq!(text(&tree, Node::Fixed(Fixed::KernelDomainname)), "(none)\n");
    let mut other = space();
    other.host.name = "renamed".into();
    other.host.domain = "corp".into();
    let tree = tree_of(other);
    assert_eq!(text(&tree, Node::Fixed(Fixed::KernelHostname)), "renamed\n");
    assert_eq!(text(&tree, Node::Fixed(Fixed::KernelDomainname)), "corp\n");
}

#[test]
fn a_domain_without_limits_shows_max() {
    let tree = tree();
    assert_eq!(cgroup(&tree, "memory.max"), "max\n");
    assert_eq!(cgroup(&tree, "pids.max"), "max\n");
    assert_eq!(cgroup(&tree, "cpu.weight"), "100\n");
    assert_eq!(cgroup(&tree, "io.weight"), "default 100\n");
    assert_eq!(cgroup(&tree, "cgroup.controllers"), "cpuset cpu io memory pids\n");
    assert_eq!(cgroup(&tree, "cpu.max"), "max 100000\n");
}

#[test]
fn a_domain_with_limits_shows_them() {
    let mut limited = space();
    limited.figures = Figures {
        limit_pages: 65_536,
        usage_pages: 100,
        peak_pages: 200,
        refused: 3,
        oom_stops: 1,
        threads: 4,
        thread_limit: 128,
        weight: 300,
        ..limited_defaults()
    };
    let tree = tree_of(limited);
    assert_eq!(cgroup(&tree, "memory.max"), "268435456\n");
    assert_eq!(cgroup(&tree, "memory.current"), "409600\n");
    assert_eq!(cgroup(&tree, "memory.peak"), "819200\n");
    assert!(cgroup(&tree, "memory.events").contains("\nmax 3\noom 1\noom_kill 1\n"));
    assert_eq!(cgroup(&tree, "pids.max"), "128\n");
    assert_eq!(cgroup(&tree, "pids.current"), "4\n");
    assert_eq!(cgroup(&tree, "cpu.weight"), "300\n");
}

/// A domain's figures with no rate and no limit, for a test to change.
fn limited_defaults() -> Figures {
    Figures {
        io_weight: 100,
        read_bps: NO_LIMIT,
        write_bps: NO_LIMIT,
        read_iops: NO_LIMIT,
        write_iops: NO_LIMIT,
        ..space().figures
    }
}

#[test]
fn the_cgroup_lists_the_containers_processes_and_threads_by_their_numbers() {
    let tree = tree();
    assert_eq!(cgroup(&tree, "cgroup.procs"), "1\n2\n");
    assert_eq!(cgroup(&tree, "cgroup.threads"), "1\n2\n3\n");
    assert_eq!(cgroup(&tree, "cgroup.events"), "populated 1\nfrozen 0\n");
}

#[test]
fn the_cpu_time_is_the_domains_and_not_the_sum_over_its_live_processes() {
    // The processes' own times add to 3000.5 ms; the domain also counts
    // the threads that have ended.
    let mut counted = space();
    counted.figures = Figures { user_ns: 5_000_000_000, system_ns: 2_000_000, ..counted.figures };
    let tree = tree_of(counted);
    assert_eq!(
        cgroup(&tree, "cpu.stat"),
        "usage_usec 5002000\nuser_usec 5000000\nsystem_usec 2000\n"
    );
}

#[test]
fn a_domains_quota_freeze_and_cpu_sets_are_shown() {
    let mut capped = space();
    capped.figures = Figures {
        cpu_quota_ns: 150_000_000,
        cpu_period_ns: 100_000_000,
        cpu_burst_ns: 10_000_000,
        idle: true,
        periods: 7,
        throttled_periods: 3,
        throttled_ns: 12_000_000,
        freeze_asked: true,
        frozen: true,
        cpus: [0b1010, 0, 0, 0],
        effective_cpus: [0b1010, 0, 0, 0],
        nodes: 0b10,
        effective_nodes: 0b10,
        ..capped.figures
    };
    let tree = tree_of(capped);
    assert_eq!(cgroup(&tree, "cpu.max"), "150000 100000\n");
    assert_eq!(cgroup(&tree, "cpu.max.burst"), "10000\n");
    assert_eq!(cgroup(&tree, "cpu.idle"), "1\n");
    assert!(cgroup(&tree, "cpu.stat").ends_with(
        "nr_periods 7\nnr_throttled 3\nthrottled_usec 12000\nnr_bursts 0\nburst_usec 0\n"
    ));
    assert_eq!(cgroup(&tree, "cgroup.freeze"), "1\n");
    assert_eq!(cgroup(&tree, "cgroup.events"), "populated 1\nfrozen 1\n");
    assert_eq!(cgroup(&tree, "cpuset.cpus"), "1,3\n");
    assert_eq!(cgroup(&tree, "cpuset.cpus.effective"), "1,3\n");
    assert_eq!(cgroup(&tree, "cpuset.mems"), "1\n");
    assert_eq!(cgroup(&tree, "cpuset.mems.effective"), "1\n");
}

#[test]
fn the_cgroup_lists_the_cpu_quota_the_freezer_and_the_cpu_sets() {
    let tree = tree();
    let cgroup_dir = Node::Fixed(Fixed::SysFsCgroup);
    let listed = tree.children(cgroup_dir, 0).unwrap();
    let listed = names(&listed);
    for name in [
        "cgroup.controllers",
        "cgroup.subtree_control",
        "cgroup.procs",
        "cgroup.threads",
        "cgroup.type",
        "cgroup.events",
        "cgroup.stat",
        "memory.current",
        "memory.max",
        "memory.peak",
        "memory.events",
        "pids.current",
        "pids.max",
        "cgroup.freeze",
        "cpu.weight",
        "cpu.max",
        "cpu.max.burst",
        "cpu.idle",
        "cpu.stat",
        "cpuset.cpus",
        "cpuset.cpus.effective",
        "cpuset.mems",
        "cpuset.mems.effective",
        "io.weight",
        "io.max",
        "io.stat",
    ] {
        assert!(listed.contains(&name), "{name} in {listed:?}");
    }
}

#[test]
fn the_cgroup_files_of_a_container_are_not_on_a_machine() {
    let plain = Tree::new(machine(), Arc::new(Netlinks::new(Box::new(NoFiles))), None, (1000, 100));
    let cgroup_dir = Node::Fixed(Fixed::SysFsCgroup);
    for name in ["cpuset.cpus", "cgroup.freeze", "cpu.idle", "cpu.max.burst"] {
        assert_eq!(plain.lookup(cgroup_dir, name, 80001), Err(libc::ENOENT), "{name}");
    }
}

#[test]
fn a_machines_cgroup_is_as_it_was() {
    let plain = Tree::new(machine(), Arc::new(Netlinks::new(Box::new(NoFiles))), None, (1000, 100));
    let listed = plain.children(Node::Fixed(Fixed::SysFsCgroup), 0).unwrap();
    assert_eq!(
        names(&listed),
        ["cgroup.controllers", "cpu.max", "memory.max", "pids.max", "memory.current"]
    );
}

#[test]
fn the_socket_files_are_owned_by_linuxd_itself() {
    // linuxd opens them as itself: owned by the container's root, they
    // would refuse it (EACCES).
    let attr = tree().attr(Node::Fixed(Fixed::Netlink), 80001).unwrap();
    assert_eq!((attr.user, attr.group), (1000, 100));
}

/// Every file of every process, and the lists and links that name them,
/// as a program in the container could read them.
fn everything(tree: &Tree<Fake>) -> Vec<String> {
    let mut texts = Vec::new();
    let proc = Node::Fixed(Fixed::Proc);
    for child in tree.children(proc, 0).unwrap() {
        texts.push(child.name.clone());
        let Some(pid) = decimal(&child.name) else { continue };
        for entry in [Entry::Status, Entry::Stat, Entry::Statm, Entry::Comm, Entry::Cmdline] {
            if let Ok(bytes) = tree.read_file(process(pid, entry), 0) {
                texts.push(String::from_utf8_lossy(&bytes).into_owned());
            }
        }
        for task in tree.children(process(pid, Entry::Task), 0).unwrap() {
            texts.push(task.name.clone());
            let tid = decimal(&task.name).unwrap();
            for entry in [Entry::Status, Entry::Stat] {
                let node = Node::thread(pid, tid, entry).unwrap();
                texts.push(String::from_utf8_lossy(&tree.read_file(node, 0).unwrap()).into_owned());
            }
        }
    }
    for name in [
        "cgroup.procs",
        "cgroup.threads",
        "cgroup.events",
        "cpu.stat",
        "memory.events",
        "pids.current",
    ] {
        texts.push(cgroup(tree, name));
    }
    for fixed in [Fixed::ProcStat, Fixed::ProcLoadavg] {
        texts.push(text(tree, Node::Fixed(fixed)));
    }
    for asker in [80001, 80003, 80005] {
        let link = Node::Fixed(Fixed::ProcSelf);
        texts.push(String::from_utf8(tree.readlink(link, asker, asker).unwrap()).unwrap());
    }
    texts
}

#[test]
fn a_containers_linuxd_never_shows_a_number_from_outside_its_space() {
    let texts = everything(&tree());
    assert!(texts.len() > 20);
    for text in texts {
        assert!(!text.contains("800"), "a machine number in {text:?}");
    }
}

#[test]
fn a_number_it_is_given_is_taken_back_to_the_machines() {
    // Local number 2 reads `/processes/80005`, and the machine's own
    // number is no name in the container's `/proc`.
    let tree = tree();
    assert_eq!(text(&tree, process(2, Entry::Cmdline)), "sleep\0 5\0");
    assert_eq!(tree.read_file(process(80005, Entry::Cmdline), 0), Err(libc::ENOENT));
}

#[test]
fn a_process_that_has_ended_is_gone_from_the_containers_files() {
    let mut machine = machine();
    machine.remove("/processes/80005/status");
    machine.remove("/processes/80005/threads");
    let tree = Tree::new(machine, Arc::new(Netlinks::new(Box::new(NoFiles))), None, (1000, 100))
        .in_container(Box::new(space()));
    assert_eq!(tree.attr(process(2, Entry::Dir), 80001), Err(libc::ENOENT));
    assert_eq!(cgroup(&tree, "cgroup.procs"), "1\n");
}

#[test]
fn the_net_files_of_a_container_process_are_the_kernels_of_its_machine_number() {
    // `/proc/2/net/route` is the file of the network the process is in,
    // which the kernel keeps in the folder of its machine number.
    let machine = machine()
        .with("/processes/80005/net/route", "Iface\tDestination\teth0\n")
        .with("/processes/80001/net/route", "Iface\tDestination\tinit\n");
    let tree = Tree::new(machine, Arc::new(Netlinks::new(Box::new(NoFiles))), None, (1000, 100))
        .in_container(Box::new(space()));
    assert_eq!(text(&tree, process(2, Entry::NetRoute)), "Iface\tDestination\teth0\n");
    assert_eq!(text(&tree, process(1, Entry::NetRoute)), "Iface\tDestination\tinit\n");
    assert_eq!(tree.read_file(process(80005, Entry::NetRoute), 0), Err(libc::ENOENT));
}

#[test]
fn a_container_process_reads_and_writes_the_settings_of_its_space() {
    // The reader is named by its machine number, as the filesystem's
    // requests name it, and its space is the kernel's for that process.
    let network = Arc::new(crate::netlink::space::FakeSpace::new(true));
    let shared: Arc<dyn crate::netlink::space::Space> = network.clone();
    let tree = Tree::new(
        machine().with_space(80001, shared),
        Arc::new(Netlinks::new(Box::new(NoFiles))),
        None,
        (1000, 100),
    )
    .in_container(Box::new(space()));
    let forward = Node::Fixed(Fixed::Ipv4Forward);
    assert_eq!(tree.read_file(forward, 80001).unwrap(), b"0\n");
    tree.write(forward, 80001, b"1\n").unwrap();
    assert_eq!(tree.read_file(forward, 80001).unwrap(), b"1\n");
    // A process of the container that is on the person's network, as one
    // of a container with no network namespace is, has the machine's.
    assert_eq!(tree.read_file(forward, 80005).unwrap(), b"0\n");
    assert_eq!(tree.write(forward, 80005, b"1"), Err(libc::EACCES));
}
