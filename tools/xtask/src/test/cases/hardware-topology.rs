// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A server of two processors says where its parts are (ADRs 0668, 0669).
//! QEMU has two sockets of two cores with two threads, a NUMA node each,
//! and the tables of a PowerEdge R740: 24 memory slots, A1 and B1 with 16
//! GiB each, and PCIe Slot 3 with the address 0000:41:00.0. That is a PCIe
//! switch behind a root port of node 1, with an NVMe controller behind it
//! at 0000:43:00.0. From the console as root, the topology and node files
//! have each CPU's package and node, and the controller's folder has a link
//! to its driver and its link's width and speed. The hardware command names
//! two processors, the 24 slots with the advice to fill the channels
//! (HW-192), and the controller in PCIe Slot 3 on node 1. A corrected
//! cache error put on a CPU of the second processor is counted for that
//! package by the kernel, kept by day by metricsd, and told of Processor 2
//! alone.

use super::super::*;

/// The machine's memory devices and its slot, which QEMU gives in place of
/// its own ([`tables`]).
pub const TABLES: &str = "file=server.smbios";

const MACHINE: &[&str] = &[
    "-smp",
    "8,sockets=2,cores=2,threads=2",
    "-object",
    "memory-backend-ram,id=m0,size=1G",
    "-object",
    "memory-backend-ram,id=m1,size=1G",
    "-numa",
    "node,nodeid=0,cpus=0-3,memdev=m0",
    "-numa",
    "node,nodeid=1,cpus=4-7,memdev=m1",
    "-numa",
    "dist,src=0,dst=1,val=21",
    "-smbios",
    "type=1,manufacturer=Dell Inc.,product=PowerEdge R740",
    "-smbios",
    TABLES,
    "-device",
    "pxb-pcie,id=pxb1,bus_nr=0x40,numa_node=1,bus=pcie.0",
    "-device",
    "pcie-root-port,id=rp1,bus=pxb1,chassis=10,slot=1",
    "-device",
    "x3130-upstream,id=up1,bus=rp1",
    "-device",
    "xio3130-downstream,id=down1,bus=up1,chassis=11,slot=1",
    "-drive",
    "driver=null-co,if=none,id=slotdisk,size=64M",
    "-device",
    "nvme,id=slotnvme,serial=slot-nvme-1,bus=down1",
    "-device",
    "nvme-ns,drive=slotdisk,bus=slotnvme",
];

pub const CASE: Case = Case {
    name: "hardware-topology",
    about: "a server of two processors with a NUMA node each, a PowerEdge R740's 24 memory slots and a PCIe slot whose card is a switch with an NVMe controller behind it: the kernel's files have each CPU's package and node and the controller's driver and link, hardware processors, memory and devices name the two processors, the empty channels (HW-192) and the controller's slot and node, and a corrected cache error of the second processor is counted for it alone, also in metricsd's ledger by day (ADRs 0668, 0669)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off mce-poll=1",
    cpus: 8,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    // Without RDRAND and RDSEED, as the harness expects of a model of the
    // test's own.
    cpu_model: Some("Skylake-Server,-rdrand,-rdseed"),
    qemu: MACHINE,
    script: hardware_topology,
    disks: &[],
    second: None,
};

/// The SMBIOS structures of [`TABLES`]: the slots A1 to A12 and B1 to B12,
/// and PCIe Slot 3.
pub fn tables() -> Vec<u8> {
    let mut bytes = Vec::new();
    for (at, letter) in ['A', 'B'].into_iter().enumerate() {
        for number in 1..=12u16 {
            let mib = if number == 1 { 16 * 1024 } else { 0 };
            let handle = 0x1100 + at as u16 * 12 + number;
            bytes.extend(memory_device(handle, &format!("{letter}{number}"), mib));
        }
    }
    // A system slot (type 9, handle 0x0903): PCIe x16 for the type and the
    // width, in use, long, its number, its characteristics, and the address
    // 0000:41:00.0.
    bytes.extend([9, 0x11, 0x03, 0x09, 1, 0xa5, 0x0d, 0x04, 0x04, 3, 0, 0, 0, 0, 0, 0x41, 0]);
    bytes.extend(b"PCIe Slot 3\0\0");
    bytes
}

/// Types `commands` at the shell on a cleared screen and waits for
/// `answers`. No answer is in what is typed, so one is on the screen only
/// once its command has run.
fn asked(vm: &mut Vm, commands: &[&str], answers: &[&str]) -> Result<(), String> {
    answer_prompt(vm, "#", &format!("clear; {}", commands.join("; ")))?;
    vm.expect_screen(answers)
}

/// The kernel's files.
fn files(vm: &mut Vm) -> Result<(), String> {
    asked(
        vm,
        &[
            "cd /kernel/devices/system",
            "echo \"packages $(cat cpu/cpu[0-7]/topology/physical_package_id | tr '\\n' -)\"",
            "echo \"cores $(cat cpu/cpu[0-7]/topology/core_id | tr '\\n' -)\"",
            "echo \"nodes $(cat node/online)\"",
            "echo \"second $(cat node/node1/cpulist)\"",
        ],
        &["packages 0-0-0-0-1-1-1-1-", "cores 0-0-1-1-0-0-1-1-", "nodes 0-1", "second 4-7"],
    )?;
    asked(
        vm,
        &[
            "cd /kernel/bus/pci/devices/0000:43:00.0",
            "echo \"driver $(basename $(readlink driver))\"",
            "echo \"width $(cat current_link_width) of $(cat max_link_width)\"",
            "echo \"speed $(cat current_link_speed)\"",
            "echo \"taken $(ls /kernel/bus/pci/drivers/radix-nvme)\"",
            "echo \"slot $(cut -f5 /kernel/firmware/slots)\"",
        ],
        &["driver radix-nvme", "width 1 of 1", "speed 2.5 GT/s", "taken 0000:43:00.0", "slot 0000:41:00.0"],
    )
}

/// What the hardware command makes of them.
fn commands(vm: &mut Vm) -> Result<(), String> {
    asked(
        vm,
        &[
            "cd /tmp",
            "hardware processors > cpus",
            "echo \"processors $(grep -c '^  2 cores, 4 threads' cpus)\"",
            "hardware memory > map",
            "echo \"filled $(head -1 map)\"",
            "echo \"channels $(grep -c 'uses 1 of its 6 memory channels' map)\"",
            "hardware check population > check",
            "echo \"checked $? $(grep -c HW-192 check)\"",
        ],
        &["processors 2", "filled 32 GiB in 2 of 24 slots", "channels 2", "checked 0 2"],
    )?;
    asked(
        vm,
        &[
            "hardware devices --json > cards",
            "echo \"in the slot $(grep -o '0000:43:00.0\",\"place\":\"[^\"]*\",\"node\":[0-9]*' cards)\"",
            "echo \"others $(grep -c 'On the board' cards)\"",
        ],
        &["in the slot 0000:43:00.0\",\"place\":\"PCIe Slot 3\",\"node\":1", "others 1"],
    )
}

/// A corrected data cache error in bank 2 of CPU 4, on the second package.
fn an_error(vm: &mut Vm) -> Result<(), String> {
    vm.monitor("mce 4 2 0x9c00000000000134 0 0x12345000 0x86")?;
    vm.expect("Machine check: CPU 4 bank 2: corrected data read error in the level 0 data cache")?;
    // metricsd adds the counts to its ledger at its next step, within a
    // minute; the wait ends after two.
    asked(
        vm,
        &[
            "grep '^package' /kernel/ras/counts",
            "for i in $(seq 120); do grep -q processor: /system/state/metrics/errors-by-day.json \
             && break; sleep 1; done",
            "hardware processors | grep errors",
        ],
        &["package 1 corrected 1 uncorrected 0"],
    )?;
    answer_prompt_within(vm, "#", "clear; hardware processors | grep errors", 150)?;
    vm.expect_screen(&[
        "0 corrected and 0 uncorrected errors in the last 30 days",
        "1 corrected and 0 uncorrected errors in the last 30 days",
    ])
}

fn hardware_topology(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    let topology = "CPU topology: 8 hardware threads on 4 cores, 2 last-level caches, 2 \
                    packages, 2 NUMA nodes";
    if !vm.log().contains(topology) {
        return Err(format!("the boot log lacks \"{topology}\""));
    }
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    files(vm)?;
    commands(vm)?;
    an_error(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_structure_ends_where_the_next_begins() {
        let bytes = tables();
        let (mut at, mut found) = (0, Vec::new());
        while at < bytes.len() {
            found.push((bytes[at], u16::from_le_bytes([bytes[at + 2], bytes[at + 3]])));
            let strings = at + usize::from(bytes[at + 1]);
            at = strings + bytes[strings..].windows(2).position(|pair| pair == [0, 0]).unwrap() + 2;
        }
        assert_eq!(found.iter().filter(|(kind, _)| *kind == 17).count(), 24);
        assert_eq!(found.last(), Some(&(9, 0x0903)));
        found.dedup_by_key(|(_, handle)| *handle);
        assert_eq!(found.len(), 25);
    }
}
