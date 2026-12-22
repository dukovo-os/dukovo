// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `storage blink`, `remove` and `rescan` on a kernel of files.

use std::cell::RefCell;
use std::path::PathBuf;

use super::super::tests::Blocks;
use super::*;
use crate::raid::fixture::Tree;

const SLOT: &str = "slot 3\ncontroller 0000:41:00.0\nlight npem\nlocate 0\nremovable 1";
const PORT: &str = "port 2\ncontroller 0000:00:1f.2\nlight none\nlocate 0\nremovable 1";

/// A kernel whose writes are noted, and whose `remove` and `rescan` change
/// the disks as told.
struct Kernel {
    blocks: Blocks,
    written: RefCell<Vec<(String, String)>>,
    /// The errno the write of `remove` fails with, if it does.
    refuses: Option<i32>,
    /// The disks a removal takes, and those a rescan finds.
    leaving: Vec<&'static str>,
    coming: Vec<&'static str>,
    users: Vec<String>,
    asked: RefCell<Vec<String>>,
}

impl Kernel {
    fn new() -> Kernel {
        Kernel {
            blocks: Blocks::new(),
            written: RefCell::default(),
            refuses: None,
            leaving: Vec::new(),
            coming: Vec::new(),
            users: Vec::new(),
            asked: RefCell::default(),
        }
    }

    fn disk(&self, name: &str, bay: &str) {
        self.blocks.disk(name, 2048);
        if !bay.is_empty() {
            self.blocks.put(name, "bay", bay);
        }
    }

    fn run<T>(&self, root: bool, with: impl FnOnce(&Machine) -> T) -> T {
        let rescan = PathBuf::from("/kernel/bus/pci/rescan");
        let write = |path: &Path, number: &str| {
            let short = path.strip_prefix(self.blocks.path()).unwrap_or(path);
            let file = short.display().to_string();
            self.written.borrow_mut().push((file.clone(), number.to_string()));
            if file.ends_with("/remove") {
                if let Some(errno) = self.refuses {
                    return Err(io::Error::from_raw_os_error(errno));
                }
                for name in &self.leaving {
                    fs::remove_dir_all(self.blocks.path().join(name))?;
                }
            }
            if file.ends_with("rescan") {
                for name in &self.coming {
                    self.blocks.disk(name, 2048);
                }
            }
            Ok(())
        };
        let users = |devices: &[String]| {
            self.asked.borrow_mut().extend_from_slice(devices);
            self.users.clone()
        };
        with(&Machine {
            blocks: self.blocks.path(),
            rescan: &rescan,
            raid: self.blocks.path(),
            root,
            write: &write,
            users: &users,
        })
    }

    fn written(&self) -> Vec<(String, String)> {
        self.written.borrow().clone()
    }
}

fn wrote(file: &str, number: &str) -> (String, String) {
    (file.to_string(), number.to_string())
}

#[test]
fn blink_turns_the_light_on_and_off_and_says_where_the_disk_is() {
    let kernel = Kernel::new();
    kernel.disk("nvme0n1", SLOT);
    let said = kernel.run(true, |machine| blink(machine, "nvme0n1", true)).unwrap();
    assert_eq!(said, "Blinking: nvme0n1, slot 3. `storage blink --off nvme0n1` stops it.");
    let said = kernel.run(true, |machine| blink(machine, "nvme0n1", false)).unwrap();
    assert_eq!(said, "Stopped blinking: nvme0n1, slot 3.");
    assert_eq!(kernel.written(), [wrote("nvme0n1/locate", "1"), wrote("nvme0n1/locate", "0")]);
}

#[test]
fn a_disk_with_no_light_says_so_and_where_it_is_when_the_kernel_tells() {
    let kernel = Kernel::new();
    kernel.disk("sda", PORT);
    kernel.disk("vda", "");
    let refused = |disk: &str| kernel.run(true, |machine| blink(machine, disk, true)).unwrap_err();
    assert_eq!(
        refused("sda").message,
        "sda has no light that shows where it is; it is in SATA port 2 of the controller at \
         0000:00:1f.2"
    );
    assert_eq!(refused("vda").message, "vda has no light that shows where it is");
    assert!(kernel.written().is_empty());
}

#[test]
fn a_partition_or_a_disk_that_is_not_there_is_not_taken_for_a_disk() {
    let kernel = Kernel::new();
    kernel.disk("sdb", PORT);
    kernel.blocks.partition("sdb1", 1, 64, 100);
    let found = |name: &str| kernel.run(true, |machine| machine.disk(name)).map(|g| g.disk.name);
    assert_eq!(found("sdb").unwrap(), "sdb");
    assert_eq!(found("sdb1").unwrap_err().message, "sdb1 is a partition: name the disk, sdb");
    assert!(found("sdz").unwrap_err().message.ends_with("(DSK-101)"));
}

#[test]
fn a_disk_in_use_is_not_written_to_and_says_what_uses_it() {
    let mut kernel = Kernel::new();
    kernel.disk("sdb", PORT);
    kernel.blocks.partition("sdb1", 1, 64, 100);
    kernel.users = vec!["sdb1 is mounted at /volumes/USB".into()];
    let refused = kernel.run(true, |machine| remove(machine, "sdb")).err().unwrap();
    assert_eq!(
        refused.message,
        "sdb cannot be taken out: sdb1 is mounted at /volumes/USB. Stop using it first"
    );
    assert_eq!(*kernel.asked.borrow(), ["sdb", "sdb1"]);
    assert!(kernel.written().is_empty());
}

#[test]
fn a_disk_that_leaves_has_its_light_on_and_says_where_it_is() {
    let mut kernel = Kernel::new();
    kernel.disk("nvme0n1", SLOT);
    kernel.leaving = vec!["nvme0n1"];
    let removed = kernel.run(true, |machine| remove(machine, "nvme0n1")).unwrap();
    assert_eq!(removed.said, "nvme0n1 can be taken out now. The light at its bay blinks: slot 3.");
    assert_eq!(removed.disks, ["nvme0n1"]);
    assert_eq!(kernel.written(), [wrote("nvme0n1/locate", "1"), wrote("nvme0n1/remove", "1")]);
}

#[test]
fn a_disk_with_no_light_says_its_port() {
    let mut kernel = Kernel::new();
    kernel.disk("sdb", PORT);
    kernel.leaving = vec!["sdb"];
    let removed = kernel.run(true, |machine| remove(machine, "sdb")).unwrap();
    assert_eq!(
        removed.said,
        "sdb can be taken out now. It is in SATA port 2 of the controller at 0000:00:1f.2."
    );
    assert_eq!(kernel.written(), [wrote("sdb/remove", "1")]);
}

#[test]
fn the_disks_of_one_card_go_together_and_are_named_and_looked_at() {
    let mut kernel = Kernel::new();
    kernel.disk("nvme0n1", SLOT);
    kernel.disk("nvme0n2", SLOT);
    kernel.disk("nvme1n1", "slot 4\ncontroller 0000:42:00.0\nlight none\nlocate 0\nremovable 1");
    kernel.leaving = vec!["nvme0n1", "nvme0n2"];
    let removed = kernel.run(true, |machine| remove(machine, "nvme0n1")).unwrap();
    assert!(removed.said.ends_with("nvme0n2 went with it, on the same card."), "{}", removed.said);
    assert_eq!(removed.disks, ["nvme0n1", "nvme0n2"]);
    assert_eq!(*kernel.asked.borrow(), ["nvme0n1", "nvme0n2"]);
}

#[test]
fn a_refused_removal_puts_back_a_light_it_turned_on_and_no_other() {
    for (locate, written) in [
        ("0", vec![wrote("sda/locate", "1"), wrote("sda/remove", "1"), wrote("sda/locate", "0")]),
        ("1", vec![wrote("sda/remove", "1")]),
    ] {
        let mut kernel = Kernel::new();
        let bay =
            format!("port 0\ncontroller 0000:00:1f.2\nlight ahci\nlocate {locate}\nremovable 1");
        kernel.disk("sda", &bay);
        kernel.refuses = Some(libc::EBUSY);
        let refused = kernel.run(true, |machine| remove(machine, "sda")).err().unwrap();
        assert_eq!(
            refused.message,
            "sda was not let go of: something uses it, or another disk on its card"
        );
        assert_eq!(kernel.written(), written, "{locate}");
    }
}

#[test]
fn the_kernel_s_other_refusals_are_said() {
    for (errno, words) in [
        (libc::ENOTSUP, "it cannot be taken out while the machine runs"),
        (libc::EIO, "(see `dmesg`)"),
    ] {
        let mut kernel = Kernel::new();
        kernel.disk("sdb", PORT);
        kernel.refuses = Some(errno);
        let refused = kernel.run(true, |machine| remove(machine, "sdb")).err().unwrap();
        assert!(refused.message.contains(words), "{}", refused.message);
    }
}

#[test]
fn a_disk_that_cannot_be_taken_out_is_not_written_to() {
    let kernel = Kernel::new();
    kernel.disk("vda", "");
    kernel.disk("nvme0n1", "controller 0000:01:00.0\nlight none\nlocate 0\nremovable 0");
    for disk in ["vda", "nvme0n1"] {
        let refused = kernel.run(true, |machine| remove(machine, disk)).err().unwrap();
        assert!(refused.message.contains("cannot be taken out"), "{}", refused.message);
    }
    assert!(kernel.written().is_empty());
}

#[test]
fn a_rescan_says_the_disks_that_were_not_there() {
    let mut kernel = Kernel::new();
    kernel.disk("sda", PORT);
    assert_eq!(kernel.run(true, rescan).unwrap(), Vec::<String>::new());
    kernel.coming = vec!["sdc", "sdb"];
    assert_eq!(kernel.run(true, rescan).unwrap(), ["sdb", "sdc"]);
    assert_eq!(kernel.written()[0], wrote("/kernel/bus/pci/rescan", "1"));
    let refused = kernel.run(false, rescan).unwrap_err();
    assert_eq!(refused.message, "only root looks for disks; try elevate storage rescan");
}

#[test]
fn a_raid_controller_s_disks_are_told_from_the_others() {
    let tree = Tree::new();
    tree.put(0, "volumes", "target=1\tname=sdb\tlevel=raid1\tos=sda\n");
    tree.put(0, "disks", "id=4\tenclosure=32\tindex=0\tslot=4\tstate=jbod\tos=sdb\n");
    assert_eq!(
        raided(tree.path(), "sda"),
        Some(Raided::Volume { controller: 0, word: "raid0:vol1".into() })
    );
    assert_eq!(
        raided(tree.path(), "sdb"),
        Some(Raided::Passed { controller: 0, bay: "raid0:bay4".into() })
    );
    assert_eq!(raided(tree.path(), "sdc"), None);
}
