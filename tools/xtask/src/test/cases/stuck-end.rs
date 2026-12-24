// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A machine whose power-off hangs goes off all the same (ADR 0939). The
//! self-test powers the machine off while a thread of its own keeps the
//! list of disks for good, so the power-off waits for it as it flushes
//! them. The kernel must say so once 3 seconds have passed without a step
//! (90 outside the test), show the stack of the thread it waits for among
//! those of the others and that of the one that powers off last, and then
//! power the machine off. An NMI, as a server's NMI button sends one, must
//! have the kernel show the stacks before that too.

use super::super::*;

pub const CASE: Case = Case {
    name: "stuck-end",
    about: "a power-off that hangs says where each thread waits, as an NMI has the kernel do, and the machine goes off (ADR 0939)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep selftest=stuck-end",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: stuck_end,
    disks: &[],
    second: None,
};

/// The `stuck-end` case.
fn stuck_end(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("selftest stuck-end: powering off while a thread keeps the list of disks")?;
    vm.monitor("nmi")?;
    vm.expect(NMI_ANSWER)?;
    vm.expect("radix::user::power::selftest::keep_the_disks")?;
    vm.expect(NMI_ANSWER_END)?;
    vm.expect(&format!("Power: the power-off{STUCK_END}3 s"))?;
    vm.expect("radix::user::power::selftest::keep_the_disks")?;
    vm.expect("Power: Scheduler: ")?;
    vm.expect("Power: thread ")?;
    vm.expect("radix::user::power::wind_down")?;
    vm.expect("Power: powering off (ACPI S5, through uACPI)")?;
    vm.expect_exit(0)
}
