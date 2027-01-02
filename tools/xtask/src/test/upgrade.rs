// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A machine installed from an old release updates to this build, keeps
//! all it held, goes back, and updates again (ADR 0536). One case for each
//! release in *FIXTURE_RELEASES* (tools/xtask/src/test/upgrade.rs), under
//! UEFI as *update-from-VERSION* and under a BIOS as
//! *update-from-VERSION-bios*, so that GRUB's *core.img* in the BIOS boot
//! partition is the old release's too. The machine boots a copy-on-write
//! overlay of a sparse copy of the release's fixture (*ob fixture release
//! VERSION*), the disk that release's own tree made, with 2 GiB of room
//! after its partitions; the fixture is never written, and the keys it
//! trusts are this checkout's, adopted before anything is signed when it
//! has none.
//!
//! The old release runs first, and alice, its administrator, fills the
//! machine with commands that release has: the root grown to the disk's
//! end (*rdisk --grow*, *device resize max*), as an installed machine's
//! root fills its disk, since the second stage builds a slot while both
//! releases' slots are there; a second account, bob
//! (*user*), files in her home and a checksum of one, a hostname and a
//! time zone (*hostname*, *timedatectl*), a setting of her shell, a
//! service that is off until it is turned on, *sshd* (*service*), a key
//! she signs in over SSH with, another processor share for *authd* in its
//! service file, the health check's *stable* wait made 10 seconds, and an
//! app she makes, packs and installs (*bundle*) from nothing the network
//! gives. Each thing is checked on the old release's own console, and she
//! signs in over SSH.
//!
//! A second disk holds a full repository of this build, signed by the
//! fixture's keys and updating from the oldest fixture release, with no
//! file left out, since the slot it is staged from is the old release's.
//! *sysupdate stage* builds it into slot B, the restart tries it, and it
//! proves itself; each thing is checked again, the app's data among them
//! as its run counts on. Spark has brought the settings up to date, where
//! the old release's default ones are older (ADR 1362): *authd*'s service
//! file has what the new release needs of it, and the edit, and *netd*'s,
//! never edited, is the new release's own.
//! *sysupdate verify* reads the slot back against the signed list.
//! *sysupdate rollback --keep-settings* makes the old release the default;
//! it starts with the service files it had, and each thing is checked once
//! more.
//!
//! The update is staged again, over the slot it left, and broken in the
//! slot so that every service runs and nobody can sign in. Its health
//! check finds that (BOOT-109, ADR 1363), and the machine is back in the
//! old release by itself, where alice signs in and every thing is checked.
//! Staged once more, the update proves itself, every thing is checked a
//! last time, the graphical sign-in is turned on, and after a restart
//! alice signs in at it. The machine powers off.

use std::sync::OnceLock;

use super::cases::crash_dump::answer_within;
use super::cases::session_sign_in::{GRAPHICAL_LINES, opened, write_script};
use super::cases::update_stage::{UPDATES, started};
use super::*;
use crate::fixture::release;

/// The releases the machine can be installed from, with a fixture each
/// (`./ob fixture release VERSION`): a case of each is made under both
/// firmware types. The list grows as releases are tagged.
pub const FIXTURE_RELEASES: [&str; 3] = ["0.15.0", "1.0.0-alpha.1", "1.0.0-alpha.2"];

/// Those of them whose default settings this build brings up to date (ADR
/// 1362), with another service file for *authd*. That of the later ones has
/// what this build needs, and Spark may have nothing to bring.
const OLDER_SETTINGS: [&str; 2] = ["0.15.0", "1.0.0-alpha.1"];

/// The releases whose Btrfs can refuse a write on a disk with room for it,
/// as it still counts data that was written back in the same moment.
const ROOM_LOST: [&str; 2] = ["1.0.0-alpha.2", "1.0.0-alpha.3"];

/// What they say then, without its spaces.
const DISK_FULL: &str = "Nospaceleftondevice";

/// What a case's name starts with, before the release.
const PREFIX: &str = "update-from-";

/// What a BIOS case's name ends with.
const BIOS_SUFFIX: &str = "-bios";

/// The size of the disk that holds the full repository of this build, in
/// KiB: the slot of a system is a few hundred MiB, and its files take more
/// on the disk, which counts in whole clusters.
const FULL_KIB: u64 = 2 * 1024 * 1024;

/// The room after the fixture's partitions on the disk the machine boots,
/// which the fill grows the root over: a root of [`image::ROOT_BYTES`]
/// holds two slots, and the second stage builds a third beside them.
const ROOM: u64 = 2 << 30;

/// The disk of the full repository, which Spark mounts at
/// [`UPDATES`].
const UPGRADE_DISKS: &[Disk] = &[update_full_disk(FULL_KIB, "UPDATES")];

/// The folder of the repository on the disk.
const FULL: &str = "full";

/// The test update the repository is made as: this build under the
/// version of `good`.
const UPDATE: &str = "good";

/// The machine's graphics card: a virtio one that is the VGA card too, as
/// the graphical sign-in needs a card with a driver, and Dukovo 0.15.0 has
/// a driver for none and shows its console on what the firmware leaves.
const CARD: &[&str] = &["-vga", "none", "-device", "virtio-vga,id=gpu0,xres=1024,yres=768"];

/// Where the services' files are, and the running release's own.
const SERVICES: &str = "/system/settings/spark/services";
const DEFAULT_SERVICES: &str = "/system/resources/default-settings/spark/services";

/// How long a prompt may take after a start, in seconds: the machine is
/// the old release's, under emulation too.
const SIGN_IN_SECONDS: u64 = 240;

/// How long a command typed at the console may take, in seconds: a stage
/// reads a whole slot and writes another.
const COMMAND_SECONDS: u64 = 600;

/// How long a command of a check of what the fill made may take, in
/// seconds: each reads a few files and asks a service or two.
const CHECK_SECONDS: u64 = 120;

/// The name of the case that boots the fixture of `release`, under a
/// BIOS if `bios`.
pub fn case_name(release: &str, bios: bool) -> String {
    format!("{PREFIX}{release}{}", if bios { BIOS_SUFFIX } else { "" })
}

/// The release a case's name says it updates from: `None` for a case that
/// is none of these.
pub fn release_of(case: &Case) -> Option<&'static str> {
    if case.image != TestImage::Fixture {
        return None;
    }
    let rest = case.name.strip_prefix(PREFIX)?;
    let release = rest.strip_suffix(BIOS_SUFFIX).unwrap_or(rest);
    FIXTURE_RELEASES.iter().copied().find(|&known| known == release)
}

/// The cases, a pair for each of [`FIXTURE_RELEASES`]: UEFI, then BIOS.
pub fn cases() -> &'static [Case] {
    static CASES: OnceLock<Vec<Case>> = OnceLock::new();
    CASES.get_or_init(|| {
        FIXTURE_RELEASES
            .iter()
            .flat_map(|release| [false, true].map(|bios| case(release, bios)))
            .collect()
    })
}

/// The case of `release` under UEFI, or under a BIOS. Its name and its
/// description are made once and kept for as long as the program runs.
fn case(release: &str, bios: bool) -> Case {
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let firmware = if bios { "a BIOS" } else { "UEFI" };
    Case {
        name: leak(case_name(release, bios)),
        about: leak(format!(
            "a machine installed from Dukovo {release}, under {firmware}, filled with accounts, files, settings, a service and an app, updates to this build, keeps all of it and brings its settings up to date, rolls back to {release} keeping all of it, falls back by itself from an update nobody can sign in to, and updates again, to a sign-in at the console, over SSH and at the desktop (ADRs 0536, 1362 and 1363)"
        )),
        firmware: if bios { Firmware::Bios } else { Firmware::Uefi },
        media: Media::Disk,
        // The fixture's disk keeps the command line the release made.
        cmdline: "",
        cpus: 2,
        memory: "1G",
        reboot: true,
        image: TestImage::Fixture,
        cpu_model: None,
        qemu: CARD,
        script: update_from_release,
        disks: UPGRADE_DISKS,
        second: None,
    }
}

/// The cases with the description `dukovo-boot-tests(7)` gives them: this
/// file's, and for the BIOS ones what differs.
pub fn described() -> Vec<(&'static Case, String)> {
    let doc = super::file_doc(include_str!("upgrade.rs"));
    cases()
        .iter()
        .map(|case| {
            let text = match release_of(case) {
                Some(release) if case.firmware == Firmware::Bios => format!(
                    "As *{}*, under a BIOS: GRUB's *core.img* in the BIOS boot partition is \
                     Dukovo {release}'s, which the update keeps and the rollback starts again.",
                    case_name(release, false)
                ),
                _ => doc.clone(),
            };
            (case, text)
        })
        .collect()
}

/// Whether `case` boots a fixture, which `ob fixture release` makes
/// beforehand: a run that is not asked for it by name leaves it out.
pub fn needs_fixture(case: &Case) -> bool {
    case.image == TestImage::Fixture
}

/// `cases` without those that need a fixture, for a run that did not name
/// them (`--shard`, `--affected`, no `--case`): they run from the update
/// matrix, where the fixture is restored first.
pub fn without_fixture_cases(cases: Vec<&Case>) -> Vec<&Case> {
    let before = cases.len();
    let kept: Vec<&Case> = cases.into_iter().filter(|case| !needs_fixture(case)).collect();
    if kept.len() != before {
        eprintln!(
            "{} boot tests that update from an old release's fixture are left out; name them \
             with --case, after `./ob fixture release VERSION`",
            before - kept.len()
        );
    }
    kept
}

/// The releases whose fixtures `cases` boot, each once, in the order they
/// come.
pub fn releases_of(cases: &[&Case]) -> Vec<&'static str> {
    let mut releases = Vec::new();
    for release in cases.iter().filter_map(|case| release_of(case)) {
        if !releases.contains(&release) {
            releases.push(release);
        }
    }
    releases
}

/// Makes the release keys of this checkout those the fixtures of `cases`
/// trust, before anything is signed or built: see
/// [`release::adopt_keys`].
pub fn adopt_keys(ctx: &Ctx, cases: &[&Case]) -> Result<()> {
    let local = ctx.root.join(crate::release::KEYS_DIR);
    for version in releases_of(cases) {
        if release::adopt_keys(&ctx.target, version, &local)? == release::Adopted::Copied {
            step(&format!(
                "Using the release keys the fixture of {version} trusts, in {}",
                crate::release::KEYS_DIR
            ));
        }
    }
    Ok(())
}

/// The disk `case` boots, the fixture of its release, which is attached
/// as a copy-on-write overlay (QEMU's `snapshot=on`) and never written.
pub fn fixture_image(ctx: &Ctx, case: &Case) -> Result<std::path::PathBuf, String> {
    let version = release_of(case).ok_or_else(|| format!("{} boots no fixture", case.name))?;
    let image = release::image(&ctx.target, version);
    if !image.is_file() {
        return Err(format!(
            "{} is not made: run {}",
            image.display(),
            release::make_command(version)
        ));
    }
    Ok(image)
}

/// The disk `case` boots, made in the boot tests' folder `dir`: a sparse
/// copy of its release's fixture with [`ROOM`] after it, which QEMU
/// attaches as a copy-on-write overlay (`snapshot=on`).
pub fn grown_fixture(ctx: &Ctx, case: &Case, dir: &Path) -> Result<std::path::PathBuf, String> {
    let fixture = fixture_image(ctx, case)?;
    let copy = dir.join(format!("{}.img", case.name));
    (|| -> std::io::Result<()> {
        let mut from = std::fs::File::open(&fixture)?;
        let len = from.metadata()?.len();
        let mut to = std::fs::File::create(&copy)?;
        to.set_len(len + ROOM)?;
        image::copy_sparse(&mut from, 0, &mut to, 0, len)
    })()
    .map_err(|err| format!("copying {} to {}: {err}", fixture.display(), copy.display()))?;
    Ok(copy)
}

/// The FAT32 disk of `kib` KiB, labelled `label`, that holds the full
/// repository of this build ([`UPDATE_FULL`]).
pub const fn update_full_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: UPDATE_FULL, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// Where the full repository is made, in the boot tests' folder `dir`.
pub fn full_dir(dir: &Path) -> std::path::PathBuf {
    dir.join("updates-full")
}

/// Makes the full repository, in [`full_dir`] of `dir`, if a case of
/// `cases` has the disk that holds it: the slot as
/// [`image::stage_system`] stages it, under the version of the test
/// update `good`, updating from the oldest fixture release, signed with
/// this machine's release keys, with every file in its store. A stage from
/// an old release's slot needs the files that differ from that slot's,
/// which are not known here.
pub fn make_full_repository(ctx: &Ctx, built: &Built, dir: &Path, cases: &[&Case]) -> Result<()> {
    if !cases.iter().any(|case| case.disks.iter().any(|disk| disk.fat == UPDATE_FULL)) {
        return Ok(());
    }
    let out = full_dir(dir);
    let staging = dir.join("updates-full-staging");
    for path in [&out, &staging] {
        if path.exists() {
            std::fs::remove_dir_all(path).context(|| format!("removing {}", path.display()))?;
        }
    }
    let tree = staging.join("slot");
    image::stage_system(ctx, &built.kernel, &built.programs, None, &tree)?;
    // As a release has them: an old release's sysupdate must be able to stage
    // a system that lacks what is in the tests' folders (ADR 1361).
    let tests = userspace::TESTS_DIR.strip_prefix("system/").expect("it is in the system");
    remove_files(&tree.join(tests))?;
    let version = test_update_version(UPDATE);
    let about = slots::about::About { version: version.clone(), flags: String::new() };
    let path = tree.join(image::SLOT_STARTUP).join(image::SLOT_ABOUT);
    std::fs::write(&path, about.encode()).context(|| format!("writing {}", path.display()))?;
    image::restage_startup(ctx, &tree, &version, "")?;
    crate::release::make_as(ctx, &tree, &out, &version, FIXTURE_RELEASES[0])?;
    std::fs::remove_dir_all(&staging).context(|| format!("removing {}", staging.display()))?;
    let needed = repository_bytes(&out)?;
    if needed > FULL_KIB * 1024 {
        crate::bail!(
            "the full repository needs about {} MiB on its FAT disk, which holds {} MiB: raise \
             FULL_KIB in tools/xtask/src/test/upgrade.rs",
            needed >> 20,
            FULL_KIB >> 10
        );
    }
    Ok(())
}

/// Removes the files in `folder` and in the folders in it, which stay.
fn remove_files(folder: &Path) -> Result<()> {
    for entry in std::fs::read_dir(folder).context(|| format!("reading {}", folder.display()))? {
        let path = entry.context(|| format!("reading {}", folder.display()))?.path();
        if path.is_dir() && !path.is_symlink() {
            remove_files(&path)?;
        } else {
            std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
        }
    }
    Ok(())
}

/// The bytes a FAT32 disk needs for the files under `dir`.
fn repository_bytes(dir: &Path) -> Result<u64> {
    fn walk(dir: &Path, sizes: &mut Vec<u64>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), sizes)?;
            } else {
                sizes.push(entry.metadata()?.len());
            }
        }
        Ok(())
    }
    let mut sizes = Vec::new();
    walk(dir, &mut sizes).context(|| format!("reading {}", dir.display()))?;
    Ok(fat_bytes(&sizes))
}

/// The bytes a FAT32 disk needs for files of `sizes`: each whole
/// clusters, which `mkfs.fat` makes 4 KiB for a disk this size, a twentieth
/// more for the tables and long names, and 4 MiB for the rest.
pub fn fat_bytes(sizes: &[u64]) -> u64 {
    const CLUSTER: u64 = 4096;
    let data: u64 = sizes.iter().map(|size| size.div_ceil(CLUSTER).max(1) * CLUSTER).sum();
    data + data / 20 + (4 << 20)
}

/// Makes the [`UPDATE_FULL`] disk: FAT32 holding the repository
/// [`make_full_repository`] made, in the folder [`FULL`].
pub fn make_full_disk(disk: &Disk, path: &Path, repository: &Path) -> Result<(), String> {
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    host_tool(
        std::process::Command::new("mcopy")
            .args(["-s", "-i", &image])
            .arg(repository)
            .arg(format!("::/{FULL}")),
    )?;
    Ok(())
}

/// What the machine is filled with, by the commands of the old release.
///
/// Each is a command typed at alice's prompt, and the lines the screen
/// then shows. Only commands the manual pages of Dukovo 0.15.0 describe:
/// *rdisk*(8), *device*(8), *user*(8), *hostname*(5), *timedatectl*(1),
/// *service*(8), *health.toml*(5), *bundle*(1) and *settings.toml*(5).
fn fill_steps() -> Vec<(String, Vec<&'static str>)> {
    vec![
        // The root, sda3, grown over the room after it.
        (
            as_root("sh -c 'rdisk --grow sda 3 && device resize max /system/settings'"),
            vec![
                "/devices/sda3 grows from 512 MiB to",
                "Resized device id 1 of '/system/settings' to",
            ],
        ),
        // Root's: an account, the machine's name and zone, the health
        // check's wait made short, and a service that is off until it is
        // turned on.
        (
            as_root(
                "sh -c 'echo \"white rabbit\" | user add --full-name \"Bob Builder\" bob; \
                 hostname studio; timedatectl set-timezone Europe/Berlin; printf \"stable = \
                 10\\n\" > /system/settings/sysupdate/health.toml; service sshd enable; sed -i \
                 \"s/^cpu_weight.*/cpu_weight = 300/\" /system/settings/spark/services/authd.toml; \
                 sha256sum /system/settings/spark/services/authd.toml > \
                 /system/settings/authd.sha256; echo \"filled: $((6 * 7))\"'",
            ),
            vec!["filled: 42", "sshd is running"],
        ),
        // Alice's: files, a checksum of one, and a setting of her shell.
        (
            "cd; mkdir -p documents .config/nukesh; echo off with their heads > \
             documents/note.txt; cp /system/commands/bundle documents/big; sha256sum \
             $HOME/documents/big > documents/big.sha256; printf '[prompt]\\ngit-dirty = \
             false\\n' > .config/nukesh/settings.toml; echo \"made: $((6 * 7))\""
                .into(),
            vec!["made: 42"],
        ),
        // The key she signs in to the machine itself with, over SSH.
        (
            "cd; mkdir -m 700 -p .ssh; ssh-keygen -q -t ed25519 -N '' -f .ssh/id_ed25519; cp \
             .ssh/id_ed25519.pub .ssh/authorized_keys; chmod 600 .ssh/authorized_keys; echo \
             \"key: $((6 * 7))\""
                .into(),
            vec!["key: 42"],
        ),
        // Her app: made, packed, installed and sealed, which counts its
        // runs in the data the system keeps for it.
        (
            "cd; bundle new org.example.keep keep > /dev/null; printf '#!/bin/sh\\nn=$(cat \
             $HOME/runs 2>/dev/null || echo 0)\\nn=$((n + 1))\\necho $n > $HOME/runs\\necho \
             \"keep runs: $n\"\\n' > keep/bin/keep; chmod 755 keep/bin/keep; bundle pack keep -o \
             keep.dkv > /dev/null; bundle install --yes keep.dkv | tail -1; rm -r keep keep.dkv"
                .into(),
            vec!["installed org.example.keep 0.1.0, for you"],
        ),
    ]
}

/// `command` as root: alice, the owner, is an administrator, and elevate
/// reads her password from its standard input with `-S`.
fn as_root(command: &str) -> String {
    format!("echo '{}' | elevate -S {command}", release::PASSWORD)
}

/// Types `command` at alice's prompt, waits for it to end, and checks that
/// the screen then shows each of `shown`.
fn run(vm: &mut Vm, command: &str, shown: &[&str]) -> Result<(), String> {
    run_within(vm, command, shown, COMMAND_SECONDS)
}

/// [`run`], with `seconds` for the command to end in.
fn run_within(vm: &mut Vm, command: &str, shown: &[&str], seconds: u64) -> Result<(), String> {
    answer_within(vm, "$", &format!("clear; {command}"), seconds)?;
    answer_within(vm, "$", "", seconds)?;
    vm.expect_screen(shown).map_err(|err| format!("`{command}`: {err}"))
}

/// Signs alice in at tty1, once the start shows its console.
fn sign_in(vm: &mut Vm) -> Result<(), String> {
    answer_within(vm, "Name:", "alice", SIGN_IN_SECONDS)?;
    answer_within(vm, "Password:", release::PASSWORD, SIGN_IN_SECONDS)
}

/// What the fill leaves, as each stage of the case checks it: the same
/// lines whatever release runs, but for the app's count of its runs,
/// `runs`, which each check adds one to.
fn check_steps(runs: u32) -> Vec<(String, Vec<String>)> {
    vec![
        (
            "cd; echo \"alice: $(user list | grep -c alice) bob: $(user list | grep -c bob)\"; \
             echo \"note: $(cat documents/note.txt)\"; sha256sum -c documents/big.sha256; echo \
             \"prompt: $(grep -c 'git-dirty = false' .config/nukesh/settings.toml)\""
                .into(),
            vec![
                "alice: 1 bob: 1".into(),
                "note: off with their heads".into(),
                "documents/big: OK".into(),
                "prompt: 1".into(),
            ],
        ),
        // Spark's control socket is root's on 0.15.0, so the service's
        // state is asked for as root.
        (
            format!(
                "echo \"host: $(hostname)\"; echo \"zone: $(readlink /system/settings/localtime \
                 | grep -c Europe/Berlin)\"; echo \"health: $(cat \
                 /system/settings/sysupdate/health.toml)\"; grep -q 'enabled = true' \
                 /system/settings/spark/services/sshd.toml && echo \"sshd file: on\"; {} > \
                 /dev/null && echo \"sshd: running\"",
                as_root("service sshd status")
            ),
            vec![
                "host: studio".into(),
                "zone: 1".into(),
                "health: stable = 10".into(),
                "sshd file: on".into(),
                "sshd: running".into(),
            ],
        ),
        (
            "echo \"app: $(bundle list | grep -c org.example.keep)\"; bundle run org.example.keep"
                .into(),
            vec!["app: 1".into(), format!("keep runs: {runs}")],
        ),
        (
            "ssh -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null localhost 'echo \
             \"over ssh: $(id -un) $((6 * 7))\"'"
                .into(),
            vec!["over ssh: alice 42".into()],
        ),
    ]
}

/// What the service files are, on this build, updated from the release
/// `updated`, or on the old release: *netd*'s, never edited, is the running
/// release's own, and *authd*'s, whose processor share the fill edited, has
/// the edit with what this build needs of it (`people`, for the sessions it
/// starts, in place of the `domain` of [`OLDER_SETTINGS`], whose file is
/// kept beside it), and is the very file the fill left on the old release.
fn service_files(updated: Option<&str>) -> (String, [&'static str; 2]) {
    let authd = match updated {
        Some(old) => {
            let kept = if OLDER_SETTINGS.contains(&old) { " && test -e $f.before" } else { "" };
            format!(
                "f={SERVICES}/authd.toml; grep -q \"^cpu_weight = 300\" $f && grep -q \"^people \
                 = true\" $f && ! grep -q ^domain $f{kept}"
            )
        }
        None => "sha256sum -c /system/settings/authd.sha256 > /dev/null".into(),
    };
    let look = format!(
        "{authd} && echo \"authd file: $((6 * 7))\"; cmp {SERVICES}/netd.toml \
         {DEFAULT_SERVICES}/netd.toml && echo \"netd file: $((6 * 7))\""
    );
    (as_root(&format!("sh -c '{look}'")), ["authd file: 42", "netd file: 42"])
}

/// Checks each thing the fill made, as the `runs`th time the app runs, on
/// this build, updated from the release `updated`, or on the old release.
fn check(vm: &mut Vm, runs: u32, updated: Option<&str>) -> Result<(), String> {
    let (command, shown) = service_files(updated);
    run_within(vm, &command, &shown, CHECK_SECONDS)
        .map_err(|err| format!("check {runs}: {err}"))?;
    for (command, shown) in check_steps(runs) {
        let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
        run_within(vm, &command, &shown, CHECK_SECONDS)
            .map_err(|err| format!("check {runs}: {err}"))?;
    }
    Ok(())
}

/// Starts the machine's slot `slot`, and signs alice in.
fn start(vm: &mut Vm, slot: char) -> Result<(), String> {
    started(vm, slot)?;
    sign_in(vm)
}

/// Restarts the machine from alice's console.
fn restart(vm: &mut Vm) -> Result<(), String> {
    answer_within(vm, "$", &as_root("reboot"), COMMAND_SECONDS)?;
    vm.expect("spark: asked to restart the machine")
}

/// Stages this build from the disk of the full repository, the release
/// `old` running; on a failure, says what root finds of that disk, and what
/// the serial log says of it. A release of [`ROOM_LOST`] that says its disk
/// is full stages once more, as a person is told to.
fn stage(vm: &mut Vm, version: &str, old: &str) -> Result<(), String> {
    let command = as_root(&format!("sysupdate stage {UPDATES}/{FULL}"));
    // As much of the line as a screen of 80 columns shows on one row.
    let staged = format!("sysupdate: staged Dukovo {version} in slot B: it starts at the next");
    let mut done = run(vm, &command, &[&staged]);
    // The line may go on in the next row, and no row ends in a space.
    let full = |rows: Vec<String>| rows.concat().replace(' ', "").contains(DISK_FULL);
    if done.is_err() && ROOM_LOST.contains(&old) && vm.screen().is_ok_and(full) {
        done = run(vm, &command, &[&staged]);
    }
    done.map_err(|err| format!("{err}\n{}", what_is_there(vm)))
}

/// What root sees of the disk of the full repository, one line, and the
/// lines of the serial log that name its device or volumed.
fn what_is_there(vm: &mut Vm) -> String {
    let look = format!(
        "ls {UPDATES} {UPDATES}/{FULL} {UPDATES}/{FULL}/metadata; ls {UPDATES}/{FULL}/files | wc \
         -l; volumed --list; df {UPDATES}"
    );
    let command = as_root(&format!("sh -c '{look}'"));
    let screen = answer_within(vm, "$", &format!("clear; {command}"), COMMAND_SECONDS)
        .and_then(|()| answer_within(vm, "$", "", COMMAND_SECONDS))
        .and_then(|()| vm.screen());
    let seen = match screen {
        Ok(lines) => {
            let lines: Vec<&str> = lines.iter().map(|line| line.trim_end()).collect();
            format!("root sees: {}", lines.join(" | "))
        }
        Err(err) => format!("root: {err}"),
    };
    let log = vm.log();
    let said: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("vda") || line.contains("volumed") || line.contains("FAT"))
        .collect();
    format!("{seen}\nthe serial log of vda: {}", said.join(" | "))
}

/// Restarts into the staged update, and waits for it to prove itself.
fn try_update(vm: &mut Vm, version: &str, old: &str) -> Result<(), String> {
    restart(vm)?;
    vm.expect("spark: started slot b, @system.b")?;
    if OLDER_SETTINGS.contains(&old) {
        vm.expect("spark: brought the settings up to date with this release: ")?;
    }
    vm.expect("; tty1 is shown")?;
    vm.expect(&format!("sysupdate: slot B (Dukovo {version}) is an update being tried"))?;
    vm.expect(&format!(
        "sysupdate: slot B (Dukovo {version}) proved itself: it is now the default, and slot A \
         (Dukovo {old}) the previous version"
    ))?;
    sign_in(vm)
}

/// Breaks the staged update in slot B: a copy of the slot, whose own
/// service file for *authd* asks for a domain in place of the people's,
/// takes its place, as a slot is sealed read-only. Every service runs with
/// that, and the kernel refuses *authd* the session it starts, as it did
/// after an update that left the file of Dukovo 1.0.0-alpha.1 as it was.
/// The checksum of the default settings changes with the file, so that
/// Spark brings it to the settings of a release that ships the same ones.
fn break_update(vm: &mut Vm) -> Result<(), String> {
    let script = format!(
        "d=$(dirname /volumes/*/@system.b); f=$d/broken{}; subvolume snapshot \
         $d/@system.b $d/broken && sed -i \"s/^people = true/domain = true/\" $f && grep -q \
         \"^domain = true\" $f && echo broken > $d/broken{} && subvolume delete $d/@system.b && \
         subvolume snapshot -r $d/broken $d/@system.b && subvolume delete $d/broken && echo \
         \"broken: $((6 * 7))\"",
        format!("{DEFAULT_SERVICES}/authd.toml").trim_start_matches("/system"),
        userspace::DEFAULTS_SUM.trim_start_matches("system")
    );
    run(vm, &as_root(&format!("sh -c '{script}'")), &["broken: 42"])
}

/// Restarts into the broken update: every service runs, nobody can sign
/// in, and the machine goes back to slot A by itself.
fn try_broken(vm: &mut Vm, version: &str, old: &str) -> Result<(), String> {
    restart(vm)?;
    vm.expect("spark: started slot b, @system.b")?;
    vm.expect(&format!(
        "sysupdate: slot B (Dukovo {version}) failed its health check: nobody can sign in: "
    ))?;
    vm.expect("(BOOT-109)")?;
    vm.expect(&format!(
        "sysupdate: the update gives up its tries; restarting into slot A (Dukovo {old})"
    ))?;
    vm.expect("spark: the settings from before the update are back")?;
    started(vm, 'a')?;
    vm.expect(&format!("sysupdate: the update in slot B (Dukovo {version}) did not prove itself"))?;
    // It says why on the screen's bottom line until a key is pressed: below
    // alice's prompt if she signed in first.
    vm.expect_screen(&["failed its health check: nobody can sign in"])?;
    vm.press(&["shift"])?;
    vm.expect_screen_without("changes --failed says")?;
    sign_in(vm)
}

/// Turns the graphical sign-in on, as the installer's Desktop edition has
/// it, restarts, and signs alice in at it.
fn desktop(vm: &mut Vm) -> Result<(), String> {
    write_script(vm, "~/graphical.sh", GRAPHICAL_LINES)?;
    run(
        vm,
        &as_root(
            "sh -c 'sh /users/alice/graphical.sh && service check sessiond consoled && echo \
             \"graphical: $((6 * 7))\"'",
        ),
        &["graphical: 42"],
    )?;
    restart(vm)?;
    vm.expect("spark: started slot b, @system.b")?;
    // Her tile is the first: no one has signed in here yet, and the tiles
    // go by name.
    vm.expect("sessiond: the screens show the people")?;
    vm.expect_anywhere("sessiond: inputd is back: ")?;
    vm.press(&["ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    vm.type_text(&format!("{}\n", release::PASSWORD))?;
    let session = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {session} is in front"))
}

/// Checks that no start so far had a console that could not open its store:
/// each release opens the one of its own (ADR 1364).
fn console_store(vm: &Vm) -> Result<(), String> {
    let log = vm.log();
    match log.lines().find(|line| line.contains("the console keeps no journal")) {
        Some(line) => Err(format!("a console without its store: {line}")),
        None => Ok(()),
    }
}

/// Fills the machine, updates it, goes back, and updates again; on a
/// failure, says what the screen shows and what the serial log tells of
/// each start ([`story`]).
fn update_from_release(vm: &mut Vm, case: &Case) -> Result<(), String> {
    update_and_back(vm, case).map_err(|err| {
        let screen = match vm.screen() {
            Ok(lines) => {
                let lines: Vec<&str> =
                    lines.iter().map(|line| line.trim_end()).filter(|l| !l.is_empty()).collect();
                format!("the screen: {}", lines.join(" | "))
            }
            Err(why) => format!("the screen: {why}"),
        };
        format!("{err}\n{screen}\n{}", story(&vm.log()))
    })
}

/// The lines of the serial log `log` that tell the case's story: the slot
/// each start started and what its `/system` is, what sysupdate said,
/// each command run as root, sshd's lines, and each service that could
/// not start; the last [`STORY_LINES`] of them.
fn story(log: &str) -> String {
    const MARKS: [&str; 10] = [
        "started slot",
        "spark: brought",
        "BOOT-109",
        "sessiond:",
        "/system is",
        "sysupdate:",
        "could not start",
        "elevated on",
        "slot A",
        "sshd",
    ];
    let lines: Vec<&str> =
        log.lines().filter(|line| MARKS.iter().any(|mark| line.contains(mark))).collect();
    let told = &lines[lines.len().saturating_sub(STORY_LINES)..];
    let mut out = String::from("the serial log's starts, updates and elevated commands:");
    for line in told {
        out.push_str("\n  | ");
        out.push_str(line);
    }
    out
}

/// How many lines of the serial log [`story`] tells at most.
const STORY_LINES: usize = 150;

/// [`update_from_release`], but for what a failure says.
fn update_and_back(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let old = release_of(case).ok_or_else(|| format!("{} is no update-from case", case.name))?;
    let version = test_update_version(UPDATE);

    // The old release, filled.
    start(vm, 'a')?;
    for (command, shown) in fill_steps() {
        run(vm, &command, &shown)?;
    }
    check(vm, 1, None)?;

    // The update, tried and proved, with all of it kept.
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vda at {UPDATES}"))?;
    stage(vm, &version, old)?;
    try_update(vm, &version, old)?;
    run(
        vm,
        &as_root("sysupdate status"),
        &[
            &format!("Running:  slot B, Dukovo {version}"),
            &format!("Slot A:   Dukovo {old}, the previous version"),
            "Next start: slot B",
        ],
    )?;
    check(vm, 2, Some(old))?;
    run(
        vm,
        &as_root(&format!("sysupdate verify {UPDATES}/{FULL}")),
        &[&format!("sysupdate: slot B (Dukovo {version}) is the release its signed list names")],
    )?;

    // Back to the old release, keeping the settings as they are.
    run(
        vm,
        &as_root("sysupdate rollback --keep-settings"),
        // The rest of the line is on the next row of a screen of 80 columns.
        &[&format!("sysupdate: slot A (Dukovo {old}) starts from the next restart on;")],
    )?;
    restart(vm)?;
    start(vm, 'a')?;
    vm.expect(&format!("sysupdate: this start of slot A (Dukovo {old}) is seen through"))?;
    run(
        vm,
        &as_root("sysupdate status"),
        &[&format!("Running:  slot A, Dukovo {old}"), "Next start: slot A"],
    )?;
    check(vm, 3, None)?;
    console_store(vm)?;

    // The update again, over the slot the first one left, and broken.
    stage(vm, &version, old)?;
    break_update(vm)?;
    try_broken(vm, &version, old)?;
    check(vm, 4, None)?;

    // Whole, it proves itself, and the desktop signs a person in.
    stage(vm, &version, old)?;
    try_update(vm, &version, old)?;
    check(vm, 5, Some(old))?;
    desktop(vm)?;
    vm.press(&["ctrl-alt-f1"])?;
    sign_in(vm)?;
    answer_within(vm, "$", &as_root("poweroff"), COMMAND_SECONDS)?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)?;
    console_store(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_tells_the_starts_and_updates_of_the_serial_log() {
        let log = "[    1.2] spark: started slot B, @system.b\n\
                   [    1.3] timed: no server gave the time\n\
                   [    2.0] spark: could not start reportd: /system/commands/reportd: not_found\n\
                   [    9.1] authd: alice elevated on pts/0 (unlocked): process 9 runs sysupdate status\n";
        let told = story(log);
        assert!(told.contains("started slot B"), "{told}");
        assert!(told.contains("could not start reportd"), "{told}");
        assert!(told.contains("runs sysupdate status"), "{told}");
        assert!(!told.contains("timed:"), "{told}");
        let long = (0..STORY_LINES + 5)
            .map(|n| format!("sysupdate: line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let told = story(&long);
        assert_eq!(told.lines().count(), 1 + STORY_LINES);
        assert!(told.ends_with(&format!("sysupdate: line {}", STORY_LINES + 4)), "{told}");
    }

    fn named(name: &str) -> &'static Case {
        cases().iter().find(|case| case.name == name).unwrap()
    }

    #[test]
    fn a_pair_of_cases_is_made_for_each_release_under_both_firmware_types() {
        assert_eq!(cases().len(), 2 * FIXTURE_RELEASES.len());
        let uefi = named("update-from-0.15.0");
        let bios = named("update-from-0.15.0-bios");
        assert_eq!(uefi.firmware, Firmware::Uefi);
        assert_eq!(bios.firmware, Firmware::Bios);
        for case in [uefi, bios] {
            assert!(case.image == TestImage::Fixture);
            assert_eq!(case.media, Media::Disk);
            assert!(case.reboot);
            assert_eq!(case.disks.len(), 1);
            assert_eq!(case.disks[0].fat, UPDATE_FULL);
            assert!(case.about.contains("0.15.0"));
            assert!(needs_fixture(case));
        }
        assert_eq!(case_name("0.15.0", false), uefi.name);
        assert_eq!(case_name("0.15.0", true), bios.name);
    }

    #[test]
    fn a_case_says_which_release_it_boots() {
        assert_eq!(release_of(named("update-from-0.15.0")), Some("0.15.0"));
        assert_eq!(release_of(named("update-from-0.15.0-bios")), Some("0.15.0"));
        let stage = all_cases().find(|case| case.name == "update-stage").unwrap();
        assert_eq!(release_of(stage), None);
        assert!(!needs_fixture(stage));
    }

    #[test]
    fn the_cases_are_among_all_of_them_and_described_for_the_manual() {
        for case in cases() {
            assert!(all_cases().any(|other| std::ptr::eq(other, case)), "{}", case.name);
        }
        let described = described();
        assert_eq!(described.len(), cases().len());
        for (case, doc) in &described {
            assert!(!doc.is_empty() && !doc.starts_with('`'), "{}", case.name);
        }
        assert!(described[1].1.starts_with("As *update-from-0.15.0*, under a BIOS"));
        assert!(described[0].1.contains("FIXTURE_RELEASES"));
    }

    #[test]
    fn a_run_not_asking_for_them_leaves_the_fixture_cases_out() {
        let all: Vec<&Case> = all_cases().collect();
        assert!(all.iter().any(|case| needs_fixture(case)));
        let kept = without_fixture_cases(all.clone());
        assert_eq!(kept.len(), all.len() - cases().len());
        assert!(kept.iter().all(|case| !needs_fixture(case)));
    }

    #[test]
    fn each_release_is_named_once_for_the_keys() {
        let all: Vec<&Case> = all_cases().collect();
        assert_eq!(releases_of(&all), FIXTURE_RELEASES);
        let both: Vec<&Case> = cases().iter().collect();
        assert_eq!(releases_of(&both), FIXTURE_RELEASES);
        let stage = all.iter().copied().find(|case| case.name == "update-stage").unwrap();
        assert!(releases_of(&[stage]).is_empty());
    }

    #[test]
    fn the_fixture_releases_are_releases_with_tags() {
        for release in FIXTURE_RELEASES {
            assert!(release::valid_version(release), "{release}");
        }
    }

    #[test]
    fn a_repository_needs_whole_clusters_and_room_for_the_tables() {
        assert_eq!(fat_bytes(&[]), 4 << 20);
        // Each file takes whole clusters, an empty one a cluster.
        let one = fat_bytes(&[1]);
        assert_eq!(one, (4 << 20) + 4096 + 4096 / 20);
        assert_eq!(fat_bytes(&[0]), one);
        assert!(fat_bytes(&[4097]) > fat_bytes(&[4096]));
        let many = vec![1; 1000];
        assert_eq!(fat_bytes(&many), (4 << 20) + 1000 * 4096 + 1000 * 4096 / 20);
    }

    #[test]
    fn the_repository_is_measured_by_its_files_in_every_folder() {
        let dir = std::env::temp_dir().join(format!("ob-upgrade-repo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("files")).unwrap();
        std::fs::write(dir.join("root.json"), vec![0u8; 5000]).unwrap();
        std::fs::write(dir.join("files/a"), vec![0u8; 10]).unwrap();
        assert_eq!(repository_bytes(&dir).unwrap(), fat_bytes(&[5000, 10]));
        assert!(repository_bytes(&dir.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_disk_is_a_fat32_virtio_disk_that_holds_the_repository() {
        let disk = &UPGRADE_DISKS[0];
        assert_eq!(disk.fat, UPDATE_FULL);
        assert_eq!(disk.kib, FULL_KIB);
        assert_eq!(disk.label, "UPDATES");
        assert_ne!(UPDATE_FULL, UPDATE_RELEASES);
        // 512 MiB is room for the root of one slot, with the tables.
        const { assert!(FULL_KIB * 1024 >= image::ROOT_BYTES) };
    }

    #[test]
    fn the_fill_uses_commands_the_old_release_has() {
        let fill: String = fill_steps().into_iter().map(|(command, _)| command).collect();
        for command in [
            "user add",
            "hostname studio",
            "timedatectl set-timezone",
            "service sshd enable",
            "bundle new",
            "bundle pack",
            "bundle install --yes",
            "elevate -S",
            "health.toml",
        ] {
            assert!(fill.contains(command), "{command}");
        }
        // Nothing of a later release: no web console, no catalog.
        assert!(!fill.contains("admin ") && !fill.contains("catalog"));
    }

    #[test]
    fn each_check_runs_the_app_once_more() {
        for runs in 1..=4 {
            let checks = check_steps(runs);
            let shown: Vec<&String> = checks.iter().flat_map(|(_, shown)| shown).collect();
            assert!(shown.contains(&&format!("keep runs: {runs}")));
        }
        // What is checked is what the fill made.
        let fill: String = fill_steps().into_iter().map(|(command, _)| command).collect();
        for needle in
            ["off with their heads", "big.sha256", "git-dirty = false", "org.example.keep"]
        {
            assert!(fill.contains(needle), "{needle}");
            let checked: String = check_steps(1).into_iter().map(|(command, _)| command).collect();
            assert!(checked.contains(needle) || needle.starts_with("off"), "{needle}");
        }
    }

    #[test]
    fn root_is_asked_through_elevate_with_alices_password() {
        assert_eq!(as_root("reboot"), format!("echo '{}' | elevate -S reboot", release::PASSWORD));
    }

    #[test]
    fn the_cases_are_in_covers_and_times() {
        let covers = include_str!("covers.txt");
        let times = include_str!("times.txt");
        for case in cases() {
            assert!(
                covers.lines().any(|line| line.split(' ').next() == Some(case.name)),
                "covers.txt names {}",
                case.name
            );
            assert!(
                times.lines().any(|line| line.split(' ').next() == Some(case.name)),
                "times.txt names {}",
                case.name
            );
        }
    }

    #[test]
    fn the_update_matrix_restores_each_fixture_before_ob_runs() {
        let workflow = include_str!("../../../../.github/workflows/update-matrix.yml");
        let releases = FIXTURE_RELEASES.map(|release| format!("\"{release}\"")).join(", ");
        let made = format!("        release: [{releases}]\n");
        assert!(workflow.contains(&made), "update-matrix.yml makes other fixtures than {made}");
        let (fixtures, run) = workflow.split_once("\n  run:\n").unwrap();
        for (job, release) in [(fixtures, "matrix.release"), (run, "steps.kind.outputs.fixture")] {
            for needle in [
                format!("target/fixtures/${{{{ {release} }}}}/installed.img"),
                format!("target/fixtures/${{{{ {release} }}}}/release-keys"),
                format!("key: fixture-${{{{ {release} }}}}-v1"),
            ] {
                assert!(job.contains(&needle), "update-matrix.yml has no {needle}");
            }
        }
        assert!(fixtures.contains("./ob fixture release \"$RELEASE\""));
    }
}
