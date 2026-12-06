// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Dukovo side of `ob bench`'s `lx_` rows: `linux-bench --only linux`,
//! a static Linux program, run under `linux run` on Dukovo as it runs on
//! Linux, so that one program gives both columns' numbers (ADRs 0610 and
//! 0623).
//!
//! The benchmark boot's lone program has no linuxd beside it, so this
//! boots a test image the way the `linux-view` test does: Dukovo's root on
//! a disk with room for the Linux base's bundle, which alice installs from a
//! second disk that also holds `linux-bench`, built by [`bench::linux_bench_static`]
//! as it is built for Linux's side. She copies it to a folder of her home
//! and runs it with `linux run`, which gives it a /proc, a /sys and linuxd
//! to answer its calls. Not to the home itself: `linux run` gives the
//! program's folder read-only, and the program's data folder, which it may
//! change, is in the home. Its `BENCH` lines are what the screen shows
//! once it ends, and [`radix_numbers`] reads them from the file the test
//! saves them to.
//!
//! The machine is set up as the other Radix measurements are, with the CPUs
//! and memory of the Linux virtual machine ([`bench::VM_MEMORY`]) and no
//! lockdep, which would slow what is measured. When the run fails, the
//! serial log is `out/test/boot-linux-bench.log`.

use super::*;
use crate::bench::{self, Measurement};

/// The disk of the bundle and the program: its label, and where Spark
/// mounts it, the second virtio disk's name.
const LABEL: &str = "LINUXBENCH";
const VOLUME: &str = "/volumes/vdb";

/// The program's name on the disk and in the folder it runs from.
const PROGRAM: &str = "linux-bench";

/// The folder of alice's home that the program runs from.
const FOLDER: &str = "bench";

/// The file `ob bench` reads the lines from, in the folder of the run's
/// logs.
const RESULT_FILE: &str = "linux-bench.txt";

/// How long the install of the bundle and the program's run may take, in
/// seconds: the program's rows take seconds each on Linux, and under
/// emulation without KVM minutes.
const INSTALL_SECONDS: u64 = 300;
const RUN_SECONDS: u64 = 600;

/// How long the whole boot may take.
const TIMEOUT: Duration = Duration::from_mins(20);

/// Dukovo's root on a copy of the test image, with room for the base, and the
/// bundle and the program.
const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    linux_bench_disk(64 * 1024, LABEL),
];

/// The machine.
pub(super) const LINUX_BENCH: Case = Case {
    name: "linux-bench",
    about: "linux-bench --only linux run under linux run on Dukovo for ob bench's lx_ rows",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 2,
    memory: bench::VM_MEMORY,
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: linux_bench,
    disks: DISKS,
    second: None,
};

/// Boots Dukovo from what `ob bench` built, with the bundles
/// [`super::ready_bench_machines`] packed, runs `linux-bench --only linux`
/// under `linux run` and returns its measurements.
///
/// # Errors
///
/// If the machine does not boot, the base does not install or the program
/// ends without saying a number.
pub(crate) fn radix_numbers(ctx: &Ctx, built: &Built) -> Result<Vec<Measurement>> {
    let saved = ctx.out.join("test").join(RESULT_FILE);
    let _ = std::fs::remove_file(&saved);
    boot_tests(ctx, built, &[&LINUX_BENCH], TIMEOUT, false)?;
    let text =
        std::fs::read_to_string(&saved).context(|| format!("reading {}", saved.display()))?;
    let numbers = bench::parse(&text);
    if numbers.is_empty() {
        return Err(Error::new("linux-bench said no BENCH line under linux run on Dukovo").hint(
            format!(
                "the serial log is {}",
                ctx.display(&ctx.out.join("test/boot-linux-bench.log"))
            ),
        ));
    }
    Ok(numbers)
}

/// Makes the disk: FAT32 holding the Linux base's bundle and the program,
/// built as a static program for Linux.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| name.starts_with(cases::linux_view::BUNDLE_PREFIX))?;
    let program = bench::linux_bench_static(ctx).map_err(|err| err.to_string())?;
    let mut copy = std::process::Command::new("mcopy");
    copy.arg("-i").arg(path).arg(&program).arg(format!("::/{PROGRAM}"));
    host_tool(&mut copy).map(drop)
}

/// The command that runs the program: from a folder of alice's home, where
/// it has been copied and made executable, under `linux run`, and only its
/// `BENCH` lines are left on the screen.
fn run_command() -> String {
    format!(
        "clear; cd; mkdir -p {FOLDER}; cp {VOLUME}/{PROGRAM} {FOLDER}/{PROGRAM}; \
         chmod 755 {FOLDER}/{PROGRAM}; \
         linux run -- ~/{FOLDER}/{PROGRAM} --only linux 2>&1 | grep BENCH"
    )
}

fn linux_bench(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd {VOLUME}; bundle install --yes {} | tail -1; cd",
            cases::linux_view::FILE
        ),
    )?;
    answer_prompt_within(
        vm,
        "$",
        "clear; ls -d ~/applications/org.dukovo.linux-base*",
        INSTALL_SECONDS,
    )?;
    vm.expect_screen(&["/users/alice/applications/org.dukovo.linux-base"])?;

    run_within(vm, &run_command(), RUN_SECONDS)?;
    let screen = vm.screen()?;
    let lines: Vec<&str> = screen
        .iter()
        .map(|line| line.trim())
        .filter(|line| line.starts_with("BENCH name="))
        .collect();
    let saved = vm.dir().join(RESULT_FILE);
    std::fs::write(&saved, lines.join("\n"))
        .map_err(|err| format!("writing {}: {err}", saved.display()))?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_runs_from_a_folder_of_the_home_under_linux_run_with_its_linux_rows() {
        let command = run_command();
        // Not from the home itself, which would be given read-only with
        // the program's data folder inside it.
        assert!(command.contains("linux run -- ~/bench/linux-bench --only linux"), "{command}");
        assert!(command.contains("chmod 755"), "{command}");
        // The lines the test keeps are the ones ob bench parses.
        assert!(command.ends_with("grep BENCH"));
    }

    #[test]
    fn the_disk_is_the_one_the_harness_makes_for_this_run() {
        assert_eq!(DISKS[1].fat, LINUX_BENCH_FILES);
        assert_eq!(LINUX_BENCH_FILES, 54);
        assert_eq!(LINUX_BENCH.cpus, 2);
    }

    #[test]
    fn the_run_is_not_a_boot_test_of_the_list() {
        assert!(cases::FILES.iter().all(|(name, _, _)| *name != LINUX_BENCH.name));
    }
}
