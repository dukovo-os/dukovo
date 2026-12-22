// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's sleep (ADRs 1180 to 1182), asked for with power(8) at the
//! console of the machine of `acpi-power`: QEMU with the test's SSDT, whose
//! methods the kernel's test hook runs while the machine sleeps
//! (`selftest=acpi-method`).
//!
//! The machine sleeps for ten seconds, and Spark, power(8) and the kernel's
//! log say so. The processors' clock stood for nearly all of it, and
//! sleeptest (userspace/posix/sleeptest.c), a program that ran from before
//! to after, saw it: the monotonic clock stood, the time of day went on,
//! and its timers and waits ended as each clock has it. Then a key wakes
//! the machine, and is typed into no program; the lid, which opens; and the
//! power button, which does not power the machine off as well. After each
//! the disk and the network card work as before. `power awake` is listed
//! while its command runs, and does not keep a person from putting the
//! machine to sleep. The power button of the machine that is awake powers
//! it off, as ever.
//!
//! The lid, idle, the sleep key and an almost empty battery put the machine
//! to sleep in `session-sleep`.

use super::super::*;

/// How long the machine sleeps for in the first sleep, in seconds.
const FOR: u64 = 10;

/// The test.
pub const CASE: Case = Case {
    name: "power-sleep",
    about: "the machine's sleep (ADRs 1180 to 1182), on acpi-power's machine: power sleep puts it to sleep for ten seconds with the clock standing still, which a program sees as the monotonic clock standing while the time of day goes on; a key, the lid and the power button wake it, each named in the log, and the disk and the network work after each; power awake is listed while its command runs; the power button then powers the machine off",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep selftest=acpi-method init-after-selftest console-sign-in=off",
    cpus: 4,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-acpitable",
        POWER_TABLE,
        "-netdev",
        "user,id=n0",
        "-device",
        "virtio-net-pci,netdev=n0",
    ],
    script: power_sleep,
    disks: &[],
    second: None,
};

fn power_sleep(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    answer_prompt(vm, "#", "clear; power")?;
    vm.expect_screen(&["Nothing keeps the machine awake.", "It has not slept since it started."])?;

    for_a_time(vm)?;
    works(vm, "timer")?;

    // The key comes once the machine rests, and is seen by no program.
    answer_prompt(vm, "#", "clear; power sleep; echo \"slept $?\"")?;
    rests(vm)?;
    vm.press(&["x"])?;
    vm.expect("Power: woken by a key after ")?;
    vm.expect("spark: awake after ")?;
    vm.expect_screen(&["Woken by a key or a mouse button after ", "slept 0"])?;
    works(vm, "key")?;

    // A lid that opens wakes it, on its own while no program runs.
    answer_prompt(
        vm,
        "#",
        &format!(
            "clear; {} && {}; power sleep; echo \"slept $?\"",
            run_method("LIDC"),
            run_method("LIDO 4000")
        ),
    )?;
    vm.expect("Power: going to sleep")?;
    vm.expect("Power: woken by the lid after ")?;
    vm.expect_screen(&["Woken by the lid after ", "slept 0"])?;
    works(vm, "lid")?;

    answer_prompt(vm, "#", "clear; power sleep; echo \"slept $?\"")?;
    rests(vm)?;
    vm.press_power_button()?;
    vm.expect("Power: woken by the power button after ")?;
    vm.expect_screen(&["Woken by the power button after ", "slept 0"])?;
    works(vm, "button")?;

    held_awake(vm)?;

    vm.press_power_button()?;
    vm.expect("spark: the power button was pressed; powering off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Waits until the machine sleeps, and a few seconds more, for its
/// processors to rest.
fn rests(vm: &mut Vm) -> Result<(), String> {
    vm.expect("Power: going to sleep")?;
    std::thread::sleep(Duration::from_secs(3));
    Ok(())
}

/// The machine sleeps for [`FOR`] seconds, with sleeptest running.
fn for_a_time(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "#",
        &format!(
            "clear; /system/tests/posix/sleeptest {FOR} > /tmp/saw & until grep -qs ready \
             /tmp/saw; do sleep 0.1; done; power sleep --for {FOR}; wait; tail -n 9 /tmp/saw"
        ),
    )?;
    vm.expect("Power: going to sleep")?;
    vm.expect("Power: woken by the time it was to sleep until after ")?;
    let line = program_line(vm, " s of sleep; the clock stood for ")?;
    let stood: Option<f64> = line.split(' ').next().and_then(|seconds| seconds.parse().ok());
    if stood.is_none_or(|stood| stood < FOR as f64 - 1.0) {
        return Err(format!("the clock stood for {line} of {FOR} s of sleep"));
    }
    vm.expect(&format!("spark: awake after {FOR} s of sleep, woken by the time it was to "))?;
    vm.expect_screen(&[
        &format!("Woken by the time it was to sleep for after {FOR} seconds."),
        "sleeptest: every check passed",
    ])?;
    answer_prompt(vm, "#", "clear; power")?;
    vm.expect_screen(&[&format!("It last slept for {FOR} seconds, until ")])
}

/// The disk the system runs from and the network card still work, after the
/// sleep that `woken` ended.
fn works(vm: &mut Vm, woken: &str) -> Result<(), String> {
    answer_prompt(
        vm,
        "#",
        &format!(
            "clear; dd if=/dev/urandom of=/users/{woken} bs=1M count=2 status=none; sync; \
             echo 3 > /proc/sys/vm/drop_caches; echo \"read $(wc -c < /users/{woken}) {woken}\"; \
             ping -c 1 10.0.2.2 > /dev/null; echo \"ping $? {woken}\""
        ),
    )?;
    vm.expect_screen(&[&format!("read 2097152 {woken}"), &format!("ping 0 {woken}")])
}

/// `power awake` keeps the machine awake for its command: `power` says so,
/// a person's own `power sleep` puts it to sleep all the same, and it is
/// over with the command.
fn held_awake(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "#",
        "clear; power awake --why \"Copying files\" sleep 1000 & sleep 1; power; \
         power sleep --for 2; kill $!; sleep 1; power",
    )?;
    vm.expect("Power: woken by the time it was to sleep until after ")?;
    vm.expect_screen(&[
        "sleep keeps the machine awake: Copying files (process ",
        "Woken by the time it was to sleep for after 2 seconds.",
        "Nothing keeps the machine awake.",
    ])
}
