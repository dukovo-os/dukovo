// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Dukovo side of `ob bench`'s container rows, `ct_start`, `ct_exec`,
//! `ct_freeze`, `sched_switch_limited`, `ct_tcp_segment`, `ct_tcp_carried`,
//! `ct_podman_run`, `ct_nginx`, `ct_checkpoint` and `ct_restore` (Phase 18, ADRs 0635, 0638, 0641, 0940
//! and 0941), whose Linux side is
//! [`crate::bench_containers`]'s: the POSIX benchmarks' own boot, where
//! Spark runs the program alone, has no bundled to install Podman with, no
//! linuxd for the containers' programs and no person to run Hull and Podman
//! as, so this boots a test image the way `containers-podman` does.
//!
//! Dukovo's root is on a disk grown to 3 GiB, a second disk holds Podman's
//! bundle and a third what the program needs, mounted where the Podman
//! cases mount their archives ([`podman::ARCHIVES`]): busybox's image as an
//! OCI layout for `hull image unpack`, the OCI archives of busybox and
//! nginx for `podman load`, the static `pingpong` the TCP rows run in
//! containers, nginx's settings, and the bundles' `config.json` files and
//! the images' names that [`crate::bench_containers`] writes for both sides.
//! Alice installs Podman's bundle and answers the question of its first run,
//! and then runs the POSIX benchmarks' program, `/system/tests/posix/bench
//! --containers`, from her shell (`userspace/posix/bench.c` says what it
//! times). Its `BENCH` lines, the reasons it gives for a row it could not
//! measure, and the threads of the containers when a command runs too long
//! (`posix-bench: ct_stuck:`) are in the kernel log, which the serial log
//! keeps whole though the screen scrolls; the test saves them to a file
//! that [`radix_numbers`] reads, and the job's log shows all but the rows.
//!
//! The machine has the CPUs of the other Radix measurements and more memory
//! than [`bench::VM_MEMORY`], for Podman. It does not run without KVM:
//! `ob bench` leaves it out then, as the machine of Linux's side. The case
//! is not a boot test of the list, and its serial log is
//! `out/test/boot-container-bench.log`.

use super::*;
use crate::bench::{self, Measurement};
use crate::bench_containers as rows;
use cases::containers_podman as podman;

/// The disk of what the program needs: its label and size. FAT32 holds no
/// fewer than 65,525 clusters, and the disk has 62 MiB of the archives and
/// the layout.
const LABEL: &str = "CTBENCH";
const DISK_KIB: u64 = 96 * 1024;

/// The file `ob bench` reads the lines from, in the folder of the run's
/// logs.
const RESULT_FILE: &str = "container-bench.txt";

/// The program, and what it is given.
const PROGRAM: &str = "/system/tests/posix/bench";

/// How long the program may take, in seconds: 20 runs of Hull's and of
/// Podman's, a container's start and nginx's, each tens of seconds at most.
const RUN_SECONDS: u64 = 2400;

/// How long the whole boot may take: Podman's install, 15 minutes, and the
/// run, 40.
const TIMEOUT: Duration = Duration::from_mins(75);

/// Dukovo's root on a copy of the test image with room after it, Podman's
/// bundle and what the program needs.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: podman::ROOM_KIB,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    podman_files_disk(podman::BUNDLES_KIB, podman::BUNDLES_LABEL),
    container_bench_disk(DISK_KIB, LABEL),
];

/// The machine.
pub(super) const CONTAINER_BENCH: Case = Case {
    name: "container-bench",
    about: "Podman and Hull on Dukovo run the container rows of ob bench",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 2,
    memory: "4G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The card, as containers-podman has it, for the published port.
    qemu: podman::CASE.qemu,
    script: container_bench,
    disks: DISKS,
    second: None,
};

/// Boots Dukovo from what `ob bench` built, with the bundles
/// [`super::ready_bench_machines`] packed, runs the container rows and
/// returns their measurements, each as far as the machine got: the reasons
/// the program gave for rows it could not measure are said on the standard
/// error.
///
/// # Errors
///
/// If the machine does not boot, Podman does not install, or the program
/// ends without saying a number.
pub(crate) fn radix_numbers(ctx: &Ctx, built: &Built) -> Result<Vec<Measurement>> {
    let saved = ctx.out.join("test").join(RESULT_FILE);
    let _ = std::fs::remove_file(&saved);
    let outcome = boot_tests(ctx, built, &[&CONTAINER_BENCH], TIMEOUT, false);
    let text = std::fs::read_to_string(&saved).unwrap_or_default();
    for reason in text.lines().filter(|line| !line.contains("BENCH name=")) {
        eprintln!("    {reason}");
    }
    let numbers = bench::parse(&text);
    match outcome {
        Ok(()) => Ok(numbers),
        Err(err) if numbers.is_empty() => Err(err.hint(format!(
            "the serial log is {}",
            ctx.display(&ctx.out.join("test/boot-container-bench.log"))
        ))),
        Err(err) => {
            eprintln!("    The container rows' machine failed after these rows: {err}");
            Ok(numbers)
        }
    }
}

/// Makes the disk: FAT32 holding what [`radix_numbers`]' program reads, in
/// the names `userspace/posix/bench.c` has for them.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let staged = stage(ctx).map_err(|err| err.to_string())?;
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "43544245", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&staged)
        .map_err(|err| format!("reading {}: {err}", staged.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    host_tool(
        std::process::Command::new("mcopy").args(["-s", "-i", &image]).args(&entries).arg("::/"),
    )
    .map(drop)
}

/// Writes the disk's files in a folder of the target, made anew.
fn stage(ctx: &Ctx) -> Result<PathBuf> {
    let work = ctx.target.join("container-bench");
    let staged = work.join("disk");
    if staged.exists() {
        std::fs::remove_dir_all(&staged).context(|| format!("clearing {}", staged.display()))?;
    }
    process::create_dir(&staged)?;
    let fixtures = container_fixtures::fixtures().map_err(Error::new)?;
    container_fixtures::write_layout(
        ctx,
        "busybox",
        &fixtures["busybox"],
        &staged.join(rows::DISK_LAYOUT),
    )?;
    let cache = container_fixtures::archive_cache(ctx);
    for name in ["busybox", "nginx"] {
        let archive = container_fixtures::cached_archive(ctx, name, &fixtures[name], &cache)?;
        process::copy(&archive, &staged.join(format!("{name}.tar")))?;
    }
    let configs = staged.join(rows::DISK_CONFIGS);
    process::create_dir(&configs)?;
    for (name, text) in rows::radix_configs()? {
        write(&configs.join(format!("{name}.json")), &text)?;
    }
    write(
        &staged.join(rows::DISK_IMAGES),
        &rows::images_file(&fixtures["busybox"].reference(), &fixtures["nginx"].reference()),
    )?;
    let conf = staged.join(rows::DISK_NGINX_CONF);
    process::create_dir(&conf)?;
    write(&conf.join("default.conf"), rows::NGINX_CONF)?;
    if process::find_program("cc").is_some() {
        let program = rows::build_pingpong(ctx, &work)?;
        process::copy(&program, &staged.join(rows::DISK_PINGPONG))?;
    } else {
        eprintln!("    No cc on this machine, so no pingpong for the TCP rows on Dukovo.");
    }
    Ok(staged)
}

fn write(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).context(|| format!("writing {}", path.display()))
}

/// The command that runs the program, as alice, on the disk's folder.
fn run_command() -> String {
    format!("clear; {PROGRAM} --containers {}", podman::ARCHIVES)
}

/// The lines of `log` that are the program's: the rows it measured
/// (`ct_` and `sched_switch_limited`), the reasons it gives for the rows it
/// did not, and what it shows of a command that ran too long, but not its
/// last line.
fn rows_of(log: &str) -> Vec<&str> {
    log.lines()
        .map(str::trim)
        .filter(|line| line.contains("BENCH name=") || line.contains("posix-bench: "))
        .filter(|line| !line.ends_with("posix-bench: done"))
        .collect()
}

fn container_bench(vm: &mut Vm, case: &Case) -> Result<(), String> {
    podman::ready(vm, case)?;
    podman::install(vm, podman::PODMAN_FILE, false)?;
    podman::first_run(vm, "podman --version", "podman version")?;
    let ran = run_within(vm, &run_command(), RUN_SECONDS);
    let log = vm.log();
    let saved = vm.dir().join(RESULT_FILE);
    std::fs::write(&saved, rows_of(&log).join("\n"))
        .map_err(|err| format!("writing {}: {err}", saved.display()))?;
    ran?;
    vm.expect_screen(&["posix-bench: done"])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_runs_as_alice_with_only_the_containers_option_on_the_disk() {
        let command = run_command();
        assert_eq!(command, "clear; /system/tests/posix/bench --containers /volumes/vdc");
        // The disk is the third virtio disk, where Spark mounts it.
        assert_eq!(DISKS.len(), 3);
        assert_eq!(DISKS[2].fat, CONTAINER_BENCH_FILES);
        assert_eq!(podman::ARCHIVES, "/volumes/vdc");
    }

    #[test]
    fn the_machine_has_two_cpus_and_the_card_of_the_podman_cases() {
        assert_eq!(CONTAINER_BENCH.cpus, 2);
        assert_eq!(CONTAINER_BENCH.qemu, podman::CASE.qemu);
        assert!(!CONTAINER_BENCH.qemu.is_empty());
    }

    #[test]
    fn the_run_is_not_a_boot_test_of_the_list() {
        assert!(cases::FILES.iter().all(|(name, _, _)| *name != CONTAINER_BENCH.name));
    }

    #[test]
    fn the_rows_and_the_reasons_are_what_the_program_prints() {
        let log = "[ 1.0] spark: started\n\
                   [ 2.0] BENCH name=ct_start ns=31000000.00 iterations=20\n\
                   [ 3.0] posix-bench: ct_exec: hull exec of true failed in the running container\n\
                   [ 4.0] BENCH name=sched_switch_limited ns=9000.00 iterations=20000\n\
                   [ 5.0] posix-bench: ct_stuck: hull run --bundle /b ob-bench-client has run for 300 s, and is killed\n\
                   [ 6.0] posix-bench: ct_stuck: ob-bench-client 90/91 pingpong waits=held cpu=1 u=1 k=2 sw=3/4\n\
                   [ 7.0] posix-bench: done\n";
        assert_eq!(
            rows_of(log),
            [
                "[ 2.0] BENCH name=ct_start ns=31000000.00 iterations=20",
                "[ 3.0] posix-bench: ct_exec: hull exec of true failed in the running container",
                "[ 4.0] BENCH name=sched_switch_limited ns=9000.00 iterations=20000",
                "[ 5.0] posix-bench: ct_stuck: hull run --bundle /b ob-bench-client has run for 300 s, and is killed",
                "[ 6.0] posix-bench: ct_stuck: ob-bench-client 90/91 pingpong waits=held cpu=1 u=1 k=2 sw=3/4",
            ]
        );
        let measured = bench::parse(&rows_of(log).join("\n"));
        assert_eq!(measured.len(), 2);
        assert_eq!(measured[0].name, "ct_start");
        assert_eq!(measured[1].name, "sched_switch_limited");
        let source = include_str!("../../../../userspace/posix/bench.c");
        assert!(source.contains("\"posix-bench: %s: %s\""));
        assert!(source.contains("\"BENCH name=%s ns=%.2f iterations=%llu\""));
    }
}
