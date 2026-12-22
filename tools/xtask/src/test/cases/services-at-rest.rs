// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A settled machine's services wait for their work (ADRs 0820 and
//! 0821). With nobody at the machine and nothing plugged in, the test
//! reads how many times each service's threads have given up the CPU to
//! wait, from `/processes` (radix-proc(5)), sleeps 30 seconds, and reads
//! again. The services with nothing to do then (certd, logforward, wgd,
//! volumed, audiod, brailled) have waited twice at most, and those with
//! work on a clock (timed, metricsd, alertd, reportd, logd, admind) 20
//! times at most. A service that sleeps a short time between looks at a
//! flag or at its devices waits once for each sleep, and fails the test;
//! so does one that does not run. The machine as a whole has a budget too
//! (ADR 1187): how often its processors left their idle states in that
//! time, whatever woke them, which is what a laptop's battery pays for.
//! The counts go to the kernel's log.

use super::super::*;

pub const CASE: Case = Case {
    name: "services-at-rest",
    about: "On a settled machine each background service waits for its work: in half a minute those with nothing to do wait twice at most, and those with work on a clock 20 times, and the processors wake no more often than a machine at rest may",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // No program: Spark starts the services, as on a normal boot.
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: services_at_rest,
    disks: &[],
    second: None,
};

/// The services with nothing to do on a settled machine: they wait for
/// a signal, for a device to come or go, or for a day to pass.
const IDLE: &str = "certd logforward wgd volumed audiod brailled";

/// The services with work that is due on a clock: alertd asks Spark about
/// the services every ten seconds, admind and reportd look after
/// themselves every thirty, metricsd reads the machine every minute,
/// timed tries its servers every 32 seconds while none answers, as here,
/// and logd writes what they log.
const TIMED: &str = "timed metricsd alertd reportd logd admind";

/// The most times one of [`IDLE`] may give up the CPU to wait in the half
/// minute, and one of [`TIMED`]. Each waited more often when it slept
/// between looks at a flag or at its devices: the slowest of [`IDLE`], audiod,
/// 15 times, and the slowest of [`TIMED`] 30 times and more.
const MOST_IDLE: u32 = 2;
const MOST_TIMED: u32 = 20;

/// The most times the machine's processors may wake in the half minute, for
/// the kernel's own work, the services' and the interrupts of its devices.
/// At rest they wake some 370 times, about 12 times a second.
const MOST_WAKES: u32 = 750;

/// How long the machine is left alone before the first reading, for the
/// services to finish what they do after their start.
const SETTLE: Duration = Duration::from_secs(20);

/// What the verdict's line on the screen begins with. The command that
/// is typed works the number out, so the line typed does not hold it.
const VERDICT: &str = "at rest 42: ";

fn services_at_rest(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    std::thread::sleep(SETTLE);
    // Each service's name and how many times its threads have given up
    // the CPU to wait; 0 for one that does not run, which fails the test:
    // a service that is not there waits for nothing. The last line is the
    // machine's: how often its processors entered an idle state.
    vm.type_text(&format!(
        "waits() {{ for s in {IDLE} {TIMED}; do p=$(systemctl show -p MainPID --value $s); \
         echo \"$s $(awk '/^voluntary_switches:/ {{ print $2 }}' /processes/$p/status)\"; done; \
         cat /kernel/devices/system/cpu/cpu[0-9]*/cpuidle/state*/usage | \
         awk '{{ rests += $1 }} END {{ print \"machine\", rests }}'; }}\n"
    ))?;
    // The counts go to the screen below the verdict, and to the kernel's
    // log for whoever reads a run's.
    vm.type_text(&format!(
        "clear; waits > /tmp/before; sleep 30; waits > /tmp/after; awk 'NR == FNR {{ before[$1] = $2; next }} \
         {{ waited = $2 - before[$1]; all = all \" \" $1 \" \" waited; \
         most = index(\" {IDLE} \", \" \" $1 \" \") ? {MOST_IDLE} : {MOST_TIMED}; \
         if ($1 == \"machine\") most = {MOST_WAKES}; \
         if ($2 + 0 == 0) gone = gone \" \" $1; else if (waited > most) often = often \" \" $1 }} \
         END {{ print \"at rest \" 6 * 7 \": \" (gone != \"\" ? \"not running:\" gone : \
         often != \"\" ? \"woke on a timer:\" often : \"every service waited for its work\"); \
         print \"waits in 30 seconds:\" all }}' /tmp/before /tmp/after | tee /tmp/verdict; \
         echo \"<6>services-at-rest: $(tail -n 1 /tmp/verdict)\" > /devices/kmsg\n"
    ))?;
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let screen = vm.screen()?;
        let shown = || screen.join(" | ");
        match screen.iter().find_map(|line| line.trim().strip_prefix(VERDICT)) {
            Some("every service waited for its work") => break,
            Some(verdict) => return Err(format!("{verdict}; the screen shows: {}", shown())),
            None if Instant::now() >= deadline => {
                return Err(format!("no verdict on the screen, which shows: {}", shown()));
            }
            None => std::thread::sleep(Duration::from_secs(1)),
        }
    }
    vm.type_text("poweroff\n")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
