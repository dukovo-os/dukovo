// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's developer tools run on Dukovo: shfmt, Git LFS, GitHub CLI and
//! GitLab CLI, built with Go (ADR 0600), and pkgconf, GNU m4, GNU Make, GNU
//! Awk, GNU Bison and flex, built with configure, and scdoc. Dukovo's root is
//! on a disk with room after it, and a second disk holds the `.dkv` files `ob
//! ports` packed for them. Alice grows the root over the room, then installs
//! each for herself, in her own applications folder; each command's first run
//! asks, with a warning, whether it may run with her access, is allowed always,
//! and says its version. shfmt rewrites a script of hers with its spaces wrong
//! as a formatted one. In a new git repository, Git LFS tracks a kind of file;
//! git commits one through its filter, which keeps the file in the repository's
//! own store and commits a pointer naming its hash, and gives the file back
//! from that store when it is checked out again. GNU Make makes the goal named
//! before its options, not the first rule, running the goal's two
//! prerequisites' recipes at once. GNU Awk sorts an array with asort and
//! formats the start of 1970 in UTC with strftime, functions of its own that
//! the One True Awk lacks. GNU Bison writes a parser of a small grammar with
//! the names she asks for, finding GNU m4 on her PATH and its skeletons in her
//! applications folder. flex writes a scanner of hers whose functions take the
//! prefix she gives it, running GNU m4 as GNU Bison does. scdoc turns a page
//! of hers into roff, dated as she asks, which mandoc lays out. GitHub CLI
//! says its telemetry is disabled and that she is not signed in to any host;
//! GitLab CLI says its telemetry and its daily check for updates are off, as
//! Dukovo builds them. Each asks its first question of signing in on the
//! terminal, a list whose answer Down moves to, and Ctrl-C leaves it: survey's
//! prompt for gh, Bubble Tea's for glab, each with the terminal in raw mode.
//! The power button ends it.

use super::super::*;
use super::go_commands::shows_within;
use super::go_toolchain::succeeds;

/// The disk of bundles' label.
const LABEL: &str = "TOOLS";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// The start of the names of the eleven tools' bundle files: they are on
/// this test's disk alone ([`DEV_TOOLS_FILES`]), about 80 MiB together, so
/// that the disks of the others stay small.
pub(in crate::test) const BUNDLE_PREFIXES: [&str; 11] = [
    "io.github.mvdan.shfmt-",
    "com.git-lfs.git-lfs-",
    "com.github.cli.gh-",
    "com.gitlab.cli.glab-",
    "io.github.pkgconf.pkgconf-",
    "org.gnu.m4-",
    "org.gnu.make-",
    "org.gnu.gawk-",
    "org.gnu.bison-",
    "io.github.westes.flex-",
    "site.srht.sircmpwn.scdoc-",
];

/// The bundle files, and what each command's first run prints of its
/// version.
const BUNDLES: &[(&str, &str, &str)] = &[
    ("io.github.mvdan.shfmt-3.15.0.dkv", "shfmt --version", "v3.15.0"),
    (
        "com.git-lfs.git-lfs-3.8.1.dkv",
        "git lfs version",
        "git-lfs/3.8.1 (Dukovo; radix amd64; go 1.27.5; git a662a6db)",
    ),
    ("com.github.cli.gh-2.108.0.dkv", "gh --version", "gh version 2.108.0 (2026-01-01)"),
    ("com.gitlab.cli.glab-1.141.0.dkv", "glab --version", "glab 1.141.0 (891223a4)"),
    ("io.github.pkgconf.pkgconf-3.0.11.dkv", "pkgconf --version", "3.0.11"),
    ("org.gnu.m4-1.4.21.dkv", "m4 --version", "m4 (GNU M4) 1.4.21"),
    ("org.gnu.make-4.4.1.dkv", "make --version", "GNU Make 4.4.1"),
    ("org.gnu.gawk-5.4.2.dkv", "gawk --version", "GNU Awk 5.4.2"),
    ("org.gnu.bison-3.8.2.dkv", "bison --version", "bison (GNU Bison) 3.8.2"),
    ("io.github.westes.flex-2.7.25.dkv", "flex --version", "flex 2.7.25"),
    ("site.srht.sircmpwn.scdoc-1.11.5.dkv", "scdoc -v", "scdoc 1.11.5"),
];

/// How long a step may take under emulation: a bundle of up to 90 MiB
/// unpacked, or a program of that size read in at its first run.
const SECONDS: u64 = 300;

/// The hash of the file Git LFS keeps, `large file` and a newline.
const BLOB_OID: &str = "429f3467c4c4e8362adacbf3e0bf9d5e1210cb876293612ed0af8bafe0e67541";

/// Dukovo's root on a copy of the test image with 512 MiB of room after
/// it, which the eleven tools, about 180 MiB unpacked, take a third of; and
/// the bundles.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: 512 * 1024,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: DEV_TOOLS_FILES, ..bundle_files_disk(128 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "developer-tools",
    about: "the catalog's developer tools run: shfmt, Git LFS, GitHub CLI and GitLab CLI, built with Go (ADR 0600), and pkgconf, GNU m4, GNU Make, GNU Awk, GNU Bison, flex and scdoc, installed for one person from their .dkv files on a root grown to 1 GiB, each asking at its first run whether it may run with her access; shfmt formats a script; in a new repository Git LFS tracks *.bin, git commits a file through its filter as a pointer naming its hash, and checking it out again gives the file back from Git LFS's store; GNU Make makes the goal named before its options, running its two prerequisites' recipes at once; GNU Awk sorts an array with asort and formats the start of 1970 in UTC with strftime, functions of its own; GNU Bison makes a parser of a grammar with the prefix it is given; flex makes a scanner with the prefix it is given; scdoc turns a page into roff that mandoc lays out; gh says its telemetry is disabled and that she is signed in to no host; glab says its telemetry and its update check are off; gh's and glab's sign-in each ask on the terminal in raw mode, Down picks the next answer and Ctrl-C leaves",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: developer_tools,
    disks: DISKS,
    second: None,
};

/// Makes the disk of bundles: the eleven tools' `.dkv` files.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| {
        BUNDLE_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
    })
}

fn developer_tools(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // The root grows over the disk's room, in use: its partition, then its
    // Btrfs, named by a folder on it.
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 1 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;

    // For herself, in ~/applications; each command runs with her access,
    // so its first run asks, with a warning, and is allowed always: git
    // runs git-lfs for `git lfs`, as it does later for its filter.
    for (n, &(file, version, says)) in BUNDLES.iter().enumerate() {
        let name = format!("install{n}");
        succeeds(vm, &name, &format!("bundle install --yes {VOLUME}/{file}"), SECONDS)?;
        run_answering_until(vm, &format!("clear; {version}"), says, SECONDS)?;
    }

    // shfmt: a script with its spaces wrong, rewritten in place with
    // indents of two spaces; tr shows its lines on one.
    answer_prompt(
        vm,
        "$",
        "clear; printf 'if true;then\\necho  hi\\nfi\\n' > tidy.sh; shfmt -i 2 -w tidy.sh && echo \
         \"tidy: $(tr '\\n' '|' < tidy.sh)\"",
    )?;
    shows_within(vm, &["tidy: if true; then|  echo hi|fi|"], SECONDS)?;

    // Git LFS: its filter set up for her, then a new repository whose .bin
    // files it keeps. The commit holds a pointer to the file, which Git LFS
    // keeps in .git/lfs; a checkout gives the file back from there.
    answer_prompt(
        vm,
        "$",
        "clear; git lfs install; mkdir lfs; cd lfs; git init -q; git lfs track '*.bin'",
    )?;
    shows_within(vm, &["Git LFS initialized.", "Tracking \"*.bin\""], SECONDS)?;
    answer_prompt(
        vm,
        "$",
        "clear; printf 'large file\\n' > blob.bin; git add .gitattributes blob.bin; git -c \
         user.name=A -c user.email=a@a commit -q -m blob; git lfs ls-files",
    )?;
    shows_within(vm, &[&format!("{} * blob.bin", &BLOB_OID[..10])], SECONDS)?;
    answer_prompt(vm, "$", "clear; git show HEAD:blob.bin")?;
    vm.expect_screen(&[
        "version https://git-lfs.github.com/spec/v1",
        &format!("oid sha256:{BLOB_OID}"),
        "size 11",
    ])?;
    answer_prompt(
        vm,
        "$",
        "clear; rm blob.bin; git checkout -q blob.bin; echo \"back: $(cat blob.bin)\"; cd",
    )?;
    shows_within(vm, &["back: large file"], SECONDS)?;

    // GNU Make: a goal named before an option is still the goal, and its
    // two prerequisites' recipes run at once. The first rule, which would
    // be the goal without it, fails.
    answer_prompt(
        vm,
        "$",
        "clear; make -f /dev/null both -j2 --eval 'all: ; @false' --eval 'both: one two' --eval \
         'one: ; @echo made-one' --eval 'two: ; @echo made-two'; echo \"make $?\"",
    )?;
    shows_within(vm, &["made-one", "made-two", "make 0"], SECONDS)?;

    // GNU Awk: asort sorts an array and strftime formats the start of 1970
    // in UTC, functions of its own that the One True Awk lacks.
    answer_prompt(
        vm,
        "$",
        "clear; gawk 'BEGIN { n = split(\"pear apple fig\", f); asort(f); print f[1], f[2], f[3], \
         strftime(\"%Y-%m-%d\", 0, 1) }'; echo \"gawk $?\"",
    )?;
    shows_within(vm, &["apple fig pear 1970-01-01", "gawk 0"], SECONDS)?;

    // GNU Bison: a grammar of hers becomes a parser named with the prefix
    // -D gives. bison runs m4, by its name, over the skeletons it finds
    // in its own folder, which is in her applications folder.
    answer_prompt(
        vm,
        "$",
        "clear; echo '%token X' > list.y; echo '%%' >> list.y; echo 'list: %empty' >> list.y; echo \
         'list: list X' >> list.y; bison '-Dapi.prefix={list}' --header=list.h -o list.c list.y; \
         echo \"bison $?\"; grep listparse list.h",
    )?;
    shows_within(vm, &["bison 0", "int listparse (void);"], SECONDS)?;

    // flex: a scanner of hers is written with the prefix -P gives. flex
    // passes what it writes through m4, which it runs by its name.
    answer_prompt(
        vm,
        "$",
        "clear; echo '%option noyywrap' > words.l; echo '%%' >> words.l; echo x >> words.l; \
         flex -Pwords --header-file=words.h -o words.c words.l; echo \"flex $?\"; \
         grep 'define yylex' words.h",
    )?;
    shows_within(vm, &["flex 0", "#define yylex wordslex"], SECONDS)?;

    // scdoc: a page of hers becomes roff, dated as SOURCE_DATE_EPOCH
    // says, which mandoc, Dukovo's man, reads and lays out.
    answer_prompt(
        vm,
        "$",
        "clear; printf 'hello(1)\\n\\n# NAME\\n\\nhello - greets\\n' > hello.1.scd; \
         SOURCE_DATE_EPOCH=0 scdoc < hello.1.scd > hello.1; echo \"scdoc $?\"; \
         mandoc -T ascii hello.1 | tail -1",
    )?;
    shows_within(vm, &["scdoc 0", "1970-01-01"], SECONDS)?;

    // GitHub CLI: telemetry is off until she turns it on, and with no
    // token it says she is signed in nowhere, and fails.
    answer_prompt(vm, "$", "clear; gh config get telemetry; gh auth status; echo \"gh $?\"")?;
    shows_within(vm, &["disabled", "You are not logged into any GitHub hosts.", "gh 1"], SECONDS)?;
    // Its sign-in asks on the terminal, in raw mode: Down moves to the
    // next answer, and Ctrl-C leaves, which gh counts as cancelled.
    answer_prompt(vm, "$", "clear; gh auth login; echo \"login $?\"")?;
    shows_within(vm, &["Where do you use GitHub?", "> GitHub.com"], SECONDS)?;
    vm.press(&["down"])?;
    vm.expect_screen(&["> Other"])?;
    vm.press(&["ctrl-c"])?;
    vm.expect_screen(&["login 2"])?;

    // GitLab CLI: telemetry and the daily check for updates, which the
    // catalog's updates stand in for, are off until she turns them on.
    answer_prompt(
        vm,
        "$",
        "clear; echo \"glab $(glab config get telemetry) $(glab config get check_update)\"",
    )?;
    shows_within(vm, &["glab false false"], SECONDS)?;
    // Its sign-in says where the token will be kept, with no keyring to
    // reach, and asks in Bubble Tea's form, in raw mode.
    answer_prompt(vm, "$", "clear; glab auth login; echo \"login $?\"")?;
    shows_within(
        vm,
        &[
            "Storing credentials as plaintext in the configuration file.",
            "What GitLab instance do you want to sign in to?",
            "> gitlab.com",
        ],
        SECONDS,
    )?;
    vm.press(&["down"])?;
    vm.expect_screen(&["> GitLab Self-Managed or GitLab Dedicated instance"])?;
    vm.press(&["ctrl-c"])?;
    vm.expect_screen(&["Cancelled.", "login 1"])?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
