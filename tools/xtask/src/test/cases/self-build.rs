// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dukovo builds itself (ADR 1445): this tree, on Dukovo, with the tools of
//! the catalog, as the handbook tells a person to do it. Dukovo's root is on
//! a disk with room after it, and a second disk holds the `.dkv` file of
//! every bundle that `./ob doctor` asks for there, and this tree as last
//! committed. Alice grows the root over the room, installs the bundles for
//! herself and unpacks the tree. `./ob doctor` builds `ob` and finds all it
//! needs; each bundle's first run asks whether it may run with her access
//! and is allowed always. `./ob image` then builds Dukovo's image, and
//! then the harness builds the test image and boots it in QEMU, on Dukovo:
//! the Dukovo that Dukovo built starts. `./ob test unit` then runs the unit
//! tests there. The power button ends it.
//!
//! The build fetches the sources of the crates and ports from the internet,
//! and takes hours, as do the compilers it is made with, so only a run that
//! names this test takes it.

use super::super::*;

/// The disk of bundles' label.
const LABEL: &str = "SELFBUILD";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// The tree, packed, on that disk.
const TREE: &str = "dukovo.tgz";

/// The bundles that others need, before those.
const FIRST: [&str; 4] = ["org.dukovo.linux-base", "org.python.python", "org.perl.perl", "org.gnu.m4"];

/// How long a bundle may take to install, in seconds.
const INSTALL_SECONDS: u64 = 600;

/// What Alice runs then, each in the tree but the first: its name, the
/// command, and how long it may take, in seconds.
const STEPS: [(&str, &str, u64); 5] = [
    ("unpack", "tar -xzf /volumes/vdb/dukovo.tgz", 600),
    ("doctor", "cd ~/dukovo && ./ob doctor", 3600),
    ("image", "./ob image", 4 * 3600),
    ("boot", "./ob test boot --case uefi-usb", 2 * 3600),
    ("unit", "./ob test unit", 3 * 3600),
];

/// Dukovo's root on a copy of the test image with room after it, for the
/// bundles, the tree, its sources and all that is built; and the bundles.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        // To 64 GiB; the file on the build machine grows only as it fills.
        kib: 65024 * 1024,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: SELF_BUILD_FILES, ..bundle_files_disk(1536 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "self-build",
    about: "Dukovo builds itself (ADR 1445): every bundle that ./ob doctor asks for on Dukovo is installed for one person from its .dkv file on a root grown to 64 GiB, each asking at its first run whether it may run with her access; ./ob doctor builds ob from this tree as last committed and finds all it needs; ./ob image builds the image, its sources fetched from the internet; ./ob test boot boots a Dukovo built on Dukovo in QEMU on Dukovo; and ./ob test unit runs the unit tests there. Only a run that names it takes it, as it takes hours",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot, without the kernel's checks of its locks, which
    // would make hours of building longer.
    cmdline: "",
    cpus: 8,
    // What CI's machines have: a test program of DukUI or of the system
    // tools takes the compiler 4 to 6 GB by itself.
    memory: "16G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: self_build,
    disks: DISKS,
    second: None,
};

/// The bundles, by their IDs, in the order they are installed in.
fn bundles() -> Vec<&'static str> {
    let mut ids = FIRST.to_vec();
    for id in doctor::bundles_on_dukovo() {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// The numbers in a file's name, by which a later version comes after an
/// earlier one.
fn numbers(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|digits| digits.parse().ok()).collect()
}

/// The file of `id` among `names`, the latest version's.
fn file_of<'a>(id: &str, names: &'a [String]) -> Option<&'a String> {
    let of_id = |name: &&String| name.strip_prefix(id).is_some_and(|rest| rest.starts_with('-'));
    names.iter().filter(of_id).max_by_key(|name| numbers(name))
}

/// Makes the disk: the `.dkv` file of each of [`bundles`], under its ID, and
/// the tree as last committed, without the history.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let dir = crate::bundles::dir(ctx);
    let names: Vec<String> = std::fs::read_dir(&dir)
        .map_err(|err| format!("reading {}: {err} (run `./ob ports --compilers`)", dir.display()))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(&format!(".{}", dkv::EXTENSION)))
        .collect();
    let mut wanted = Vec::new();
    for id in bundles() {
        let name = file_of(id, &names).ok_or_else(|| {
            format!("{} has no file of {id} (run `./ob ports --compilers`)", dir.display())
        })?;
        wanted.push(name);
    }
    make_bundle_disk(ctx, disk, path, |name| wanted.iter().any(|file| *file == name))?;

    let work = path.with_extension("tree");
    let packed = path.with_extension(TREE);
    let _ = std::fs::remove_dir_all(&work);
    let made = pack_tree(ctx, &work, &packed).and_then(|()| {
        host_tool(
            std::process::Command::new("mcopy")
                .arg("-i")
                .arg(path)
                .arg(&packed)
                .arg(format!("::/{TREE}")),
        )
    });
    let _ = std::fs::remove_dir_all(&work);
    let _ = std::fs::remove_file(&packed);
    made.map(drop)
}

/// Packs this tree as last committed into `packed`, as the folder `dukovo`,
/// by way of a clone in `work`.
fn pack_tree(ctx: &Ctx, work: &Path, packed: &Path) -> Result<(), String> {
    let changed = host_tool(std::process::Command::new("git").arg("-C").arg(&ctx.root).args([
        "status",
        "--porcelain",
        "--untracked-files=no",
    ]))?;
    if !changed.is_empty() {
        eprintln!("          the tree has changes that are not committed: they are not built");
    }
    host_tool(
        std::process::Command::new("git")
            .args(["clone", "--quiet", "--depth", "1"])
            .arg(format!("file://{}", ctx.root.display()))
            .arg(work.join("dukovo")),
    )?;
    host_tool(
        std::process::Command::new("tar").arg("-czf").arg(packed).arg("-C").arg(work).arg("dukovo"),
    )
    .map(drop)
}

fn self_build(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // The root grows over the disk's room, in use: its partition, then its
    // Btrfs, named by a folder on it.
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 64 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;

    for (n, id) in bundles().into_iter().enumerate() {
        let command = format!("bundle install --yes {VOLUME}/{id}-*.{}", dkv::EXTENSION);
        does(vm, &format!("install{n}"), &command, INSTALL_SECONDS)?;
    }
    for (name, command, seconds) in STEPS {
        let started = Instant::now();
        does(vm, name, command, seconds)?;
        eprintln!("          {command}: {} s", started.elapsed().as_secs());
    }

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// `command` with its output in Alice's home: it stays on the disk when the
/// machine is off, as what is in `/tmp` does not. If it fails, the names of
/// the tests that failed and the end of the output are shown, then `name`
/// and its status.
fn logged(name: &str, command: &str) -> String {
    let log = format!("~/{name}.log");
    format!(
        "{command} > {log} 2>&1; status=$?; \
         [ $status -eq 0 ] || {{ grep -a 'FAILED$' {log} | tail -n 20; tail -n 12 {log}; }}; \
         echo \"{name} $status\""
    )
}

/// Runs `command`, whose output [`logged`] keeps, for up to `seconds`, and
/// answers each question of a bundle's first run meanwhile: always.
fn does(vm: &mut Vm, name: &str, command: &str, seconds: u64) -> Result<(), String> {
    answer_prompt(vm, "$", &format!("clear; {}", logged(name, command)))?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let status = |line: &String| line.trim().strip_prefix(name)?.trim().parse::<u32>().ok();
    let mut answered: Option<String> = None;
    loop {
        let screen = vm.screen()?;
        match screen.iter().find_map(status) {
            Some(0) => return Ok(()),
            Some(_) => return screen_shows(&screen, &[&format!("{name} 0")]),
            None if Instant::now() >= deadline => {
                return screen_shows(&screen, &[&format!("{name} 0")]);
            }
            None => {}
        }
        // A question stays on the screen for a moment once it is answered.
        let question = screen.into_iter().find(|line| line.contains("A: always"));
        if question.is_some() && question != answered {
            vm.type_text("a")?;
        }
        answered = question;
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundles_file_is_the_latest_versions() {
        let names = ["org.nodejs.node-24.24.0.dkv", "org.nodejs.node-26.9.1.dkv", "org.nodejs.node-26.15.1.dkv", "org.nodejs.nodeling-99.0.dkv"]
            .map(String::from);
        assert_eq!(file_of("org.nodejs.node", &names), Some(&names[2]));
        assert_eq!(file_of("org.nodejs", &names), None);
    }

    /// The wait for the tree's steps is within what times.txt gives the test.
    #[test]
    fn the_steps_fit_the_tests_time() {
        let steps: u64 = STEPS.iter().map(|(_, _, seconds)| seconds).sum();
        assert!(case_budget(&CASE, Duration::ZERO) > Duration::from_secs(steps));
    }
}
