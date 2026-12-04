// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the stick's *Boot from first disk* starts under UEFI (design
//! 3.6.6, dukovo-boot(7)): the machine's own system, as if the stick were
//! not there.
//!
//! The firmware's boot order holds more than systems on disks: its own
//! menu and shell, kept in its flash (a firmware volume), and the network.
//! A boot option counts only when it is active, is a boot option and not
//! an application (`LOAD_OPTION_CATEGORY`, UEFI 2.10 section 3.1.3), and
//! starts a file on a partition of a disk other than the stick's.
//!
//! An operating system's installer often writes the short form of a path,
//! which starts at the partition (`HD(…)/\EFI\…`): the firmware's own boot
//! manager finds the partition, and `LoadImage` does not. [`reach`] finds
//! it among the volumes the firmware has opened, as the firmware does. If
//! *Boot from first disk* starts the firmware's menu, or nothing, check the
//! boot order's attributes and paths first (`efiboot` on a running system
//! lists them).

use alloc::vec::Vec;

/// A device path node as `(type, subtype, data)`.
pub type Node = (u8, u8, Vec<u8>);

/// `LOAD_OPTION_ACTIVE`.
pub const ACTIVE: u32 = 0x1;

/// `LOAD_OPTION_CATEGORY`: 0 is a boot option; `LOAD_OPTION_CATEGORY_APP`
/// (0x100), such as the firmware's menu, is never started as a system.
pub const CATEGORY: u32 = 0x1F00;

/// A media node's type: partitions, files and firmware volumes.
const MEDIA: u8 = 4;

/// A media node's subtype for a hard drive's partition, `HD(…)`.
const HARD_DRIVE: u8 = 1;

/// How a boot option that counts is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Its path is whole: as it is.
    AsItIs,
    /// Its path starts at its partition, which the volume at this index
    /// holds: the volume's path, then the option's path after its first
    /// node.
    Volume(usize),
}

/// The nodes of `path` that name its disk: those before the first media
/// node (the partition and the file). A path that starts at its partition,
/// or in a firmware volume, has none.
#[must_use]
pub fn disk(path: &[Node]) -> &[Node] {
    let end = path.iter().position(|node| node.0 == MEDIA).unwrap_or(path.len());
    &path[..end]
}

/// Whether *Boot from first disk* may start the boot option with
/// `attributes` and path `path`, and how, when the firmware has opened
/// `volumes` (each a partition's path) and the stick's disk is `own`.
#[must_use]
pub fn reach(attributes: u32, path: &[Node], volumes: &[Vec<Node>], own: &[Node]) -> Option<Reach> {
    if attributes & ACTIVE == 0 || attributes & CATEGORY != 0 {
        return None;
    }
    let (whole, reach) = match path.first() {
        Some(first) if is_partition(first) => {
            let index = volumes.iter().position(|volume| volume.contains(first))?;
            (volumes[index].as_slice(), Reach::Volume(index))
        }
        _ => (path, Reach::AsItIs),
    };
    let on_a_partition = whole.iter().any(is_partition);
    let disk = disk(whole);
    (on_a_partition && !disk.is_empty() && disk != own).then_some(reach)
}

fn is_partition(node: &Node) -> bool {
    node.0 == MEDIA && node.1 == HARD_DRIVE
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn pci(device: u8) -> Node {
        (1, 1, vec![0, device])
    }

    fn root() -> Node {
        (2, 1, vec![0xD0, 0x41, 0x03, 0x0A, 0, 0, 0, 0])
    }

    fn usb() -> Node {
        (3, 5, vec![0, 0])
    }

    fn partition(number: u8) -> Node {
        (MEDIA, HARD_DRIVE, vec![number, 0, 0, 0, 7, 7, 7])
    }

    fn file() -> Node {
        (MEDIA, 4, b"\\\0E\0F\0I\0".to_vec())
    }

    fn firmware_volume() -> Vec<Node> {
        vec![(MEDIA, 7, vec![1; 16]), (MEDIA, 6, vec![2; 16])]
    }

    fn stick() -> Vec<Node> {
        vec![root(), pci(2), usb()]
    }

    fn disk_volume(number: u8) -> Vec<Node> {
        vec![root(), pci(4), partition(number)]
    }

    const BOOT: u32 = ACTIVE;

    #[test]
    fn a_file_on_another_disk_starts_as_it_is() {
        let path = [disk_volume(1), vec![file()]].concat();
        assert_eq!(reach(BOOT, &path, &[], &stick()), Some(Reach::AsItIs));
    }

    #[test]
    fn a_short_path_starts_from_the_volume_that_holds_its_partition() {
        let path = vec![partition(5), file()];
        let volumes = [disk_volume(1), disk_volume(5)];
        assert_eq!(reach(BOOT, &path, &volumes, &stick()), Some(Reach::Volume(1)));
        // A partition no volume holds is not started.
        assert_eq!(reach(BOOT, &[partition(9), file()], &volumes, &stick()), None);
    }

    #[test]
    fn the_sticks_own_disk_the_firmwares_menu_and_shell_and_the_network_are_passed_over() {
        let own = stick();
        let on_the_stick = [own.clone(), vec![partition(1), file()]].concat();
        assert_eq!(reach(BOOT, &on_the_stick, &[], &own), None);
        // The firmware's own menu: an application in its flash.
        assert_eq!(reach(BOOT | 0x100 | 0x8, &firmware_volume(), &[], &own), None);
        // Its shell: a boot option, but in its flash.
        assert_eq!(reach(BOOT, &firmware_volume(), &[], &own), None);
        // The network, and a whole disk with no file.
        let network = vec![root(), pci(3), (3, 11, vec![0; 32]), (3, 12, vec![0; 23])];
        assert_eq!(reach(BOOT, &network, &[], &own), None);
        assert_eq!(reach(BOOT, &[root(), pci(4)], &[], &own), None);
    }

    #[test]
    fn an_inactive_option_is_passed_over() {
        let path = [disk_volume(1), vec![file()]].concat();
        assert_eq!(reach(0, &path, &[], &stick()), None);
    }

    #[test]
    fn a_disk_is_the_nodes_before_its_partition() {
        assert_eq!(disk(&disk_volume(1)), &[root(), pci(4)]);
        assert!(disk(&[partition(1), file()]).is_empty());
        assert_eq!(disk(&stick()), stick().as_slice());
    }
}
