// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An update staged, tried, proved and rolled back on an installed
//! system's disk, under UEFI (ADRs 0451 to 0454). *sysupdate stage*
//! builds a signed test update, this build under a newer version, into
//! slot B from a FAT disk that holds only the files it changes, while
//! slot A runs. At the restart the boot manager takes one of the update's three
//! tries and starts slot B; the health check finds the essential
//! services running for 10 seconds and makes it the default, with slot
//! A the previous version, and *sysupdate verify* reads it back against
//! the signed list. A setting changed there, the rollback *sysupdate
//! rollback --settings-from-before* then makes slot A the default again,
//! and it starts at the next restart with the settings from before the
//! update, the changed ones kept aside (ADR 0454).
//!
//! Once the update proves itself, the health check has the stage write
//! Rescue again from it (ADR 0543), from the signed metadata the stage
//! kept of the update folder and the files of slot B; `sysupdate status`
//! then names it, and `sysupdate verify` reads the slot back against
//! Rescue's copy of the signed list. The disk has a Rescue too large to
//! keep beside the new one, as releases before ADR 0939 wrote, so the
//! new one takes its place. The rollback leaves Rescue on the newer
//! release.

use super::super::*;
use super::crash_dump::answer_within;

pub const CASE: Case = Case {
    name: "update-stage",
    about: "an update is staged into slot B while slot A runs, starts at the restart as a try, proves itself to the health check and becomes the default, and reads back as its signed list says; Rescue is written again from it and verify reads Rescue's copy of the list (ADR 0543); a rollback with the settings from before the update then starts slot A again, a setting changed since kept aside, and Rescue stays on the newer release (ADRs 0451 to 0454)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: update_stage,
    disks: UPDATE_DISKS,
    second: None,
};

/// The update tests' disk: the test updates, on a virtio disk Spark
/// mounts at [`UPDATES`].
pub const UPDATE_DISKS: &[Disk] = &[update_releases_disk(64 * 1024, "UPDATES")];

/// Where Spark mounts the test updates' disk.
pub const UPDATES: &str = "/volumes/vda";

/// What `sysupdate status` says of the slots and the slot state: each
/// line but the health check's last result, which the check of the start
/// itself can change while a case waits. Kept before a step and after
/// it, once the start is [`seen_through`], it shows that the step changed
/// no slot and wrote no slot state.
pub const SLOT_STATE: &str = "sysupdate status | grep -E '^(Running|Slot|Next start|Last update)'";

/// Waits for the health check to see slot A's start through, which
/// writes the slot state and so changes [`SLOT_STATE`].
pub fn seen_through(vm: &mut Vm) -> Result<(), String> {
    vm.expect_anywhere(&format!(
        "sysupdate: this start of slot A (Dukovo {VERSION}) is seen through"
    ))
}

/// Shell words that wait until the health check has ended, and the write of
/// Rescue that it asks for after an update. After its word that a start is
/// seen through it still looks at the boot manager and the TPM. Both have the
/// EFI system partition mounted, which nobody else can write to as a device
/// then. The health check ends with the write begun, so there is no gap.
pub const HEALTH_CHECK_ENDED: &str = "while service sysupdate status > /dev/null || \
                                      service sysupdate-stage status > /dev/null; do sleep 1; done";

/// How long a command typed at tty1 may take, in seconds: a stage reads
/// the whole slot twice.
const COMMAND_SECONDS: u64 = 300;

/// Waits for the start-trouble screen the boot manager shows, on the serial
/// port too, after a start that was not seen through: its title is "Dukovo
/// did not finish starting last time", or "the last N times". The words
/// are the boot manager's (`words::did_not_finish`). The menu's cursor
/// moves are left out of the cleaned log, so the test expects the words and
/// never a line with its columns. A start from a hidden menu says nothing
/// here: the boot manager draws nothing then.
pub fn start_trouble(vm: &mut Vm) -> Result<(), String> {
    vm.expect("did not finish starting")
}

/// Waits for an installed system that started `slot` (`a` or `b`) to show
/// tty1.
pub fn started(vm: &mut Vm, slot: char) -> Result<(), String> {
    vm.expect(&format!("spark: started slot {slot}, @system.{slot}"))?;
    vm.expect("; tty1 is shown")?;
    Ok(())
}

/// Types `command` at tty1's prompt, on a cleared screen, once the last
/// command has ended. After a kernel panic, as update-panic's tries end,
/// alertd's notification of it may show on the bottom line, below the
/// prompt: it is taken off as crash-dump takes it off.
pub fn type_command(vm: &mut Vm, command: &str) -> Result<(), String> {
    answer_within(vm, "#", &format!("clear; {command}"), COMMAND_SECONDS)
}

/// Types `command`, waits for it to end, and checks that the screen then
/// shows each of `shown`.
pub fn run(vm: &mut Vm, command: &str, shown: &[&str]) -> Result<(), String> {
    type_command(vm, command)?;
    answer_within(vm, "#", "", COMMAND_SECONDS)?;
    vm.expect_screen(shown).map_err(|err| format!("`{command}`: {err}"))
}

/// Stages the test update `name` from the updates' disk, with the health
/// check's wait for a try made 10 seconds, as a test can wait for.
pub fn stage(vm: &mut Vm, name: &str) -> Result<(), String> {
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vda at {UPDATES}"))?;
    run(
        vm,
        "printf 'stable = 10\\n' > /system/settings/sysupdate/health.toml && echo \"short: $((6 * 7))\"",
        &["short: 42"],
    )?;
    let version = test_update_version(name);
    run(
        vm,
        &format!("sysupdate stage {UPDATES}/{name}"),
        &[&format!("sysupdate: staged Dukovo {version} in slot B: it starts at the next restart")],
    )
}

/// Restarts the machine from tty1.
pub fn restart(vm: &mut Vm) -> Result<(), String> {
    type_command(vm, "reboot")?;
    vm.expect("spark: asked to restart the machine")
}

/// Powers the machine off from tty1.
pub fn power_off(vm: &mut Vm) -> Result<(), String> {
    type_command(vm, "poweroff")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Puts a Rescue of 300 MiB on the EFI system partition, which has none
/// in a test's image: with it, the partition has no room for another.
fn large_rescue(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        "mkdir /tmp/esp && mount -t fat sda2 /tmp/esp && mkdir -p /tmp/esp/boot/rescue && head -c \
         $((300 << 20)) /dev/zero > /tmp/esp/boot/rescue/system && umount /tmp/esp && echo \
         \"large: $((9 * 9))\"",
        &["large: 81"],
    )
}

/// Stage, try, prove, and roll back.
fn update_stage(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let version = test_update_version("good");
    started(vm, 'a')?;
    large_rescue(vm)?;
    stage(vm, "good")?;
    run(
        vm,
        "sysupdate status",
        &[
            &format!("Running:  slot A, Dukovo {VERSION}"),
            &format!("Slot B:   Dukovo {version}, an update being tried: 3 tries left"),
            "Next start: slot B",
        ],
    )?;

    // The try: no menu, as the last start was seen through.
    restart(vm)?;
    started(vm, 'b')?;
    vm.expect(&format!(
        "sysupdate: slot B (Dukovo {version}) is an update being tried: it proves itself when \
         its essential services run for 10 seconds"
    ))?;
    vm.expect(&format!(
        "sysupdate: slot B (Dukovo {version}) proved itself: it is now the default, and slot A \
         (Dukovo {VERSION}) the previous version"
    ))?;
    run(
        vm,
        "sysupdate status",
        &[
            &format!("Running:  slot B, Dukovo {version}"),
            &format!("Slot A:   Dukovo {VERSION}, the previous version"),
            &format!("Slot B:   Dukovo {version}, the default"),
            "Next start: slot B",
            "Last health check: passed",
        ],
    )?;
    // The slot read back against the signed list (ADR 0451).
    run(vm, &format!("sysupdate verify {UPDATES}/good"), &[&format!(
        "sysupdate: slot B (Dukovo {version}) is the release its signed list names"
    )])?;
    // Rescue follows it (ADR 0543): the stage writes it while the machine
    // goes on, and verify then reads Rescue's copy of the signed list.
    vm.expect(&format!("sysupdate: Rescue is being written from Dukovo {version}"))?;
    run(
        vm,
        &format!(
            "while service sysupdate-stage status > /dev/null; do sleep 2; done; echo \"written \
             $(log sysupdate-stage | grep -c 'holds Dukovo {version} now') in place $(log \
             sysupdate-stage | grep -c 'has no room for the new copy beside')\"; sysupdate status"
        ),
        &["written 1 in place 1", &format!("Rescue: Dukovo {version}")],
    )?;
    run(
        vm,
        "sysupdate verify > /tmp/verified; echo \"verify $? $(grep -c \"from Rescue's copy\" \
         /tmp/verified)\"",
        &["verify 0 1"],
    )?;

    // Back to the version before, with the settings from before the
    // update: one changed since is kept aside.
    run(
        vm,
        "echo changed > /system/settings/update-test && sysupdate rollback \
         --settings-from-before",
        &[
            &format!(
                "sysupdate: slot A (Dukovo {VERSION}) starts from the next restart on; restart to \
                 go back to it"
            ),
            "sysupdate: the settings from before the update come back at that start; today's are",
        ],
    )?;
    restart(vm)?;
    vm.expect(
        "spark: the rollback asked for the settings from before the update in slot b: putting \
         them back",
    )?;
    started(vm, 'a')?;
    run(
        vm,
        "[ -e /system/settings/update-test ] || echo \"taken back: $((8 * 8))\"; cat \
         /volumes/*/@snapshots/update/settings-failed/update-test",
        &["taken back: 64", "changed"],
    )?;
    run(
        vm,
        "sysupdate status",
        &[
            &format!("Running:  slot A, Dukovo {VERSION}"),
            &format!("Slot A:   Dukovo {VERSION}, the default"),
            &format!("Slot B:   Dukovo {version}, the previous version"),
            "Next start: slot A",
            &format!("Rescue: Dukovo {version}"),
        ],
    )?;
    power_off(vm)
}
