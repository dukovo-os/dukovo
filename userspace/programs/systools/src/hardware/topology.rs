// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which processor and NUMA node each CPU and byte of memory belong to, as
//! `/kernel/devices/system/cpu` and `node` say (radix-sysfs(5), ADR 0668).
//! A kernel without those files gives no processors and no nodes, and the
//! machine is shown as one processor. `hardware`, its check and metricsd(8)
//! read it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// A processor package and the CPUs in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Package {
    /// The kernel's `physical_package_id`.
    pub(crate) id: u32,
    pub(crate) cpus: Vec<u32>,
    pub(crate) cores: usize,
    pub(crate) nodes: Vec<u32>,
}

/// A NUMA node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Node {
    pub(crate) id: u32,
    pub(crate) cpus: Vec<u32>,
    /// MemTotal and MemFree, in bytes.
    pub(crate) bytes: u64,
    pub(crate) free: u64,
}

/// The packages in the order of their ids, which is the order of the
/// processors' numbers from 1, and the nodes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Topology {
    pub(crate) packages: Vec<Package>,
    pub(crate) nodes: Vec<Node>,
}

/// The number after `prefix` in a directory entry's name.
fn numbered(name: &str, prefix: &str) -> Option<u32> {
    name.strip_prefix(prefix)?.parse().ok()
}

/// The directories of `dir` named `prefix` and a number, by number.
fn entries(dir: &Path, prefix: &str) -> Vec<u32> {
    let Ok(found) = fs::read_dir(dir) else { return Vec::new() };
    let mut numbers: Vec<u32> = found
        .flatten()
        .filter_map(|entry| numbered(&entry.file_name().to_string_lossy(), prefix))
        .collect();
    numbers.sort_unstable();
    numbers
}

/// The CPUs of a list such as `0-21,44-65`.
fn cpu_list(text: &str) -> Vec<u32> {
    let mut cpus = Vec::new();
    for range in text.trim().split(',') {
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        if let (Ok(first), Ok(last)) = (first.parse::<u32>(), last.parse::<u32>()) {
            cpus.extend(first..=last);
        }
    }
    cpus
}

/// The bytes of the `label` line of a node's meminfo, which is in kB.
fn node_bytes(text: &str, label: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace().skip(2);
        (words.next()? == label).then(|| words.next()?.parse::<u64>().ok())?.map(|kb| kb * 1024)
    })
}

fn read_nodes(dir: &Path) -> Vec<Node> {
    entries(dir, "node")
        .into_iter()
        .map(|id| {
            let node = dir.join(format!("node{id}"));
            let text = |file: &str| fs::read_to_string(node.join(file)).unwrap_or_default();
            let memory = text("meminfo");
            Node {
                id,
                cpus: cpu_list(&text("cpulist")),
                bytes: node_bytes(&memory, "MemTotal:").unwrap_or(0),
                free: node_bytes(&memory, "MemFree:").unwrap_or(0),
            }
        })
        .collect()
}

impl Topology {
    /// The topology under `kernel`, the machine's `/kernel`.
    pub(crate) fn read(kernel: &Path) -> Topology {
        let cpus = kernel.join("devices/system/cpu");
        let nodes = read_nodes(&kernel.join("devices/system/node"));
        let mut packages: BTreeMap<u32, (Vec<u32>, BTreeSet<u32>)> = BTreeMap::new();
        for cpu in entries(&cpus, "cpu") {
            let topology = cpus.join(format!("cpu{cpu}/topology"));
            let number = |file: &str| {
                fs::read_to_string(topology.join(file)).ok()?.trim().parse::<u32>().ok()
            };
            let Some(package) = number("physical_package_id") else { continue };
            let found = packages.entry(package).or_default();
            found.0.push(cpu);
            found.1.insert(number("core_id").unwrap_or(cpu));
        }
        let packages = packages
            .into_iter()
            .map(|(id, (cpus, cores))| Package {
                id,
                nodes: nodes
                    .iter()
                    .filter(|node| node.cpus.iter().any(|cpu| cpus.contains(cpu)))
                    .map(|node| node.id)
                    .collect(),
                cores: cores.len(),
                cpus,
            })
            .collect();
        Topology { packages, nodes }
    }

    /// The number of the package `id`, from 1.
    pub(crate) fn number(&self, id: u32) -> Option<usize> {
        self.packages.iter().position(|package| package.id == id).map(|at| at + 1)
    }

    /// The memory of the nodes of `package`, in bytes.
    pub(crate) fn memory_of(&self, package: &Package) -> u64 {
        self.nodes.iter().filter(|n| package.nodes.contains(&n.id)).map(|n| n.bytes).sum()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tree under `dir` of the CPUs and nodes of an R740 with two
    /// processors of 22 cores and 2 threads each, the CPUs numbered as
    /// Linux numbers them: each package's even then odd.
    pub(crate) fn r740(kernel: &Path, node_kib: [u64; 2]) {
        for cpu in 0..88u32 {
            let topology = kernel.join(format!("devices/system/cpu/cpu{cpu}/topology"));
            fs::create_dir_all(&topology).unwrap();
            fs::write(topology.join("physical_package_id"), format!("{}\n", cpu % 2)).unwrap();
            fs::write(topology.join("core_id"), format!("{}\n", cpu % 44 / 2)).unwrap();
        }
        for (node, kib) in node_kib.iter().enumerate() {
            let dir = kernel.join(format!("devices/system/node/node{node}"));
            fs::create_dir_all(&dir).unwrap();
            let cpus: Vec<String> =
                (0..88).filter(|c| c % 2 == node).map(|c| c.to_string()).collect();
            fs::write(dir.join("cpulist"), cpus.join(",") + "\n").unwrap();
            fs::write(
                dir.join("meminfo"),
                format!(
                    "Node {node} MemTotal:       {kib} kB\nNode {node} MemFree:  {} kB\n",
                    kib / 2
                ),
            )
            .unwrap();
        }
    }

    pub(crate) fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("topology-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn two_packages_of_22_cores_have_44_cpus_and_a_node_each() {
        let dir = folder("r740");
        r740(&dir, [16_384_000, 16_384_000]);
        let found = Topology::read(&dir);
        assert_eq!(found.packages.len(), 2);
        assert_eq!((found.packages[1].cores, found.packages[1].cpus.len()), (22, 44));
        assert_eq!(found.packages[1].nodes, [1]);
        assert_eq!(found.number(1), Some(2));
        assert_eq!(found.memory_of(&found.packages[0]), 16_384_000 * 1024);
        assert_eq!(found.nodes[0].free, 8_192_000 * 1024);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_kernel_without_the_files_has_none() {
        assert_eq!(Topology::read(Path::new("/nowhere")), Topology::default());
        assert_eq!(cpu_list("0-2,44\n"), [0, 1, 2, 44]);
    }
}
