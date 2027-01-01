// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reader over a tree like the kernel's `/processes`.

#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;

use processes::{numbers_in, parse_memory, parse_stat, parse_uptime, process_in, read};

/// A folder that goes with the test.
struct Tree(PathBuf);

impl Tree {
    fn new(name: &str) -> Tree {
        let root = std::env::temp_dir().join(format!("processes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("a folder");
        Tree(root)
    }

    fn process(&self, number: &str, status: &str) {
        fs::create_dir_all(self.0.join(number)).expect("a folder");
        fs::write(self.0.join(number).join("status"), status).expect("a status");
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_processes_of_a_tree_are_read_by_number_and_what_is_none_is_left_out() {
    let tree = Tree::new("tree");
    tree.process("30", "name: b\\012c\nprogram: /users/alice/a\\134b\n");
    tree.process("7", "name: a\ndisk_read_bytes: 4096\ndisk_written_bytes: 512\nrun: zombie\n");
    tree.process("net", "name: no process\n");
    // One that ends between the list and its reading has no status.
    fs::create_dir_all(tree.0.join("9")).expect("a folder");
    assert_eq!(numbers_in(&tree.0).expect("the tree"), [7, 9, 30]);
    assert!(process_in(&tree.0, 9).is_err());
    let first = process_in(&tree.0, 7).expect("the first");
    assert_eq!((first.disk_read_bytes, first.disk_written_bytes), (4096, 512));
    assert!(first.zombie() && first.program.is_none());
    let last = process_in(&tree.0, 30).expect("the last");
    assert_eq!(last.name, "b\nc");
    assert_eq!(last.program.expect("a path"), "/users/alice/a\\b");
}

#[test]
fn a_file_is_read_no_further_than_the_bound() {
    let tree = Tree::new("bound");
    let file = tree.0.join("long");
    fs::write(&file, vec![b'x'; 100]).expect("a file");
    assert_eq!(read(&file, 40).expect("the file").len(), 40);
    assert!(read(tree.0.join("none"), 40).is_err());
}

#[test]
fn numbers_that_nobody_can_have_are_no_fault() {
    let stat =
        parse_stat(b"cpus: 4\nuser_ns: 99999999999999999999999\nidle_ns: -3\n: \n\xff\xfe: 1\n");
    assert_eq!((stat.online, stat.all.user_ns, stat.all.idle_ns), (4, 0, 0));
    let memory = parse_memory(b"total: 10 KiB\nfree: 18446744073709551615 KiB\npage_cache: 9\n");
    assert_eq!((memory.available(), memory.used(), memory.swap_used()), (u64::MAX, 0, 0));
    assert_eq!(parse_uptime(b"uptime_ns: 5\nidle_ns: 1\n"), 5);
    assert_eq!(parse_uptime(b""), 0);
}
