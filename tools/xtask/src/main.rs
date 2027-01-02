// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob`, the Dukovo build tool.
//!
//! The `./ob` shell wrapper at the top of the repository builds this program
//! with the pinned toolchain and runs it. Every command is documented in
//! ob(1); `docs/man/ob.1.scd` is the source of that page.

#![forbid(unsafe_code)]

mod account;
mod ansible;
mod app;
mod baseline;
mod bench;
mod bench_containers;
mod boot;
mod btrfs;
mod build_cache;
mod bundles;
mod catalog;
mod catalog_pr;
mod comes_with;
mod config;
mod corpus;
mod deploy;
mod desktop_bench;
mod developer;
mod disc_drive;
mod docs;
mod doctor;
mod dukui_speed;
mod earlier_settings;
mod elf;
mod fixture;
mod frames;
mod golang;
#[cfg(test)]
mod golden_sizes;
mod grub;
mod grub_theme;
mod identity;
mod image;
mod kernel;
mod krelocs;
mod ksyms;
mod kthunks;
mod lab;
mod lab_canary;
mod lab_net;
mod libc_check;
mod licenses;
mod lint;
mod linux_desktop;
mod linux_twins;
mod look;
mod manuals;
mod memtest;
mod names;
mod npm;
mod patched;
mod performance;
#[cfg(test)]
mod performance_rows;
mod personality;
mod pin;
mod ports;
mod process;
mod python_packages;
mod qemu;
mod redteam;
mod release;
mod release_gates;
mod release_images;
mod release_notes;
mod release_publish;
mod release_secure_boot;
mod release_sign;
mod release_status;
mod repro;
mod riscv;
mod rootfs;
mod rustc_wrapper;
mod scaling;
mod screen;
mod sdk;
mod secure_boot;
mod secure_boot_cloud;
mod secure_boot_objects;
mod security;
mod security_key;
mod shared_dukui;
mod shellbench;
mod signoff;
mod site;
mod speech;
mod test;
mod tla;
mod tuf;
mod twins;
mod unsafe_code;
mod updates;
mod upstream;
mod usbredir;
mod userspace;
mod vex;
mod vt;
mod wheels;
mod writelog;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use config::{Config, Profile};

/// The Dukovo version, shared by the kernel and every image.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Every command with a one-line summary, in the order `ob help` lists them.
/// `ob docs --check` verifies that ob(1) documents each one.
pub const COMMANDS: &[(&str, &str)] = &[
    ("setup", "Install the pinned Rust toolchain, then run doctor and crates"),
    ("doctor", "Check host tools and print the commands that install what is missing"),
    ("build", "Build the kernel, with its symbol table, and the user programs into out/sysroot"),
    ("build-cache", "Record the build in target/ for CI's build cache, or take up one CI restored"),
    ("ports", "Build the ports (the C library and programs from elsewhere) into out/sysroot"),
    ("crates", "Fetch the crates.io crates the kernel and the programs patch, and patch them"),
    (
        "wheels",
        "Build Python packages for Dukovo as wheels, from their sources, and check what they link",
    ),
    ("sdk", "Make the SDK's packages, which `dukovo` builds apps with"),
    ("app", "Build an app's folder for Dukovo, pack its bundle and open it in QEMU (dukui run)"),
    ("image", "Build the bootable USB image, an ISO or an installed system's disk"),
    ("boot", "Record the boot menu's voice with eSpeak NG, or check the recordings"),
    ("run", "Boot the image in QEMU with the serial console on this terminal"),
    ("test", "Run unit tests, then boot the image in QEMU under UEFI and BIOS"),
    ("catalog", "Make and sign the catalog's TUF repository, with YubiKeys"),
    ("release", "Deploy the system's releases to the update server, and check what it serves"),
    ("security", "Check the security advisories, start a new one, and scan for known flaws"),
    (
        "updates",
        "Show what the update server serves: the catalog, the system's releases, rollouts and when signatures run out",
    ),
    ("lab", "Run the Dukovo Lab's tests (lab/tests) on its machines with dukovo-lab"),
    ("bench", "Measure system calls and IPC round trips on Radix and on this machine's Linux"),
    ("twins", "Time the same apps in GTK, Qt and Electron on Linux, as DukUI's are timed"),
    ("soak", "Run an installed system under load for hours or days, and check for creep"),
    ("fixture", "Make test data that only Linux makes, such as a Btrfs log of fsyncs"),
    (
        "disc-drive",
        "Plug an emulated USB CD drive or burner into a machine in QEMU, for the lab's tests",
    ),
    (
        "docs",
        "Build the man pages, the handbook, the support center and the developer site into out/docs",
    ),
    (
        "earlier-settings",
        "Take the default settings earlier releases shipped from their tags, for updates",
    ),
    ("lint", "Check formatting and run Clippy with warnings denied"),
    ("fmt", "Format all Rust code"),
    ("signoff", "Check new commits for a Developer Certificate of Origin sign-off"),
    ("clean", "Remove build output"),
    ("help", "Show help for ob or for one command"),
];

const USAGE: &str = "\
Usage: ./ob [--verbose] <command> [options]
       ./ob --container <command> [options]

The Dukovo build tool. Settings come from dukovo.toml; options override them.

Commands:
";

const FOOTER: &str = "
Global options:
  -v, --verbose    Print every external command before running it
  --container      Run the command inside the pinned build container
                   (Podman or Docker); handled by the ./ob wrapper
  -h, --help       Show this help, or a command's help after its name
  -V, --version    Print the Dukovo version

Start with `./ob setup`, then `./ob run`. Full manual: ob(1), or
`man -l out/docs/man/man1/ob.1` after `./ob docs`.";

/// Per-command usage, shown by `ob help <command>` and `ob <command> --help`.
fn command_usage(name: &str) -> Option<&'static str> {
    Some(match name {
        "setup" => {
            "Usage: ./ob setup

Installs the Rust toolchain pinned in rust-toolchain.toml with rustup,
including its rust-src component (the kernel builds `core` itself), the
aarch64-unknown-none target (CI checks the AArch64 HAL stubs) and the
x86_64-unknown-uefi target (the boot manager and the stub), then runs
`./ob doctor` and `./ob crates`, so that editors find the crates the kernel
patches."
        }
        "sdk" => {
            "Usage: ./ob sdk
       ./ob sdk --machine
       ./ob sdk --index --keys <folder> [--serial <number>] [--first | --renew]
       ./ob sdk --local <folder>
       ./ob sdk --action <folder>

Makes the SDK's packages, which `dukovo` builds apps with where there is no
source tree, in out/sdk/<number>, and packs each into a .tar.zst file beside
its folder: rust (Rust's standard library for Dukovo, the C library, the
crates Dukovo needs changed and DukUI) and dev (icons, fonts and manual
pages).

--machine makes the third package, machine: the disk of the test machine that
`dukovo machine` starts, an installed system of this tree that signs the
developer in with no password. It needs qemu-img. Never use it as a release.

--index signs the list of what is packed, and of the programs of dukovo in
out/sdk/programs, into out/sdk/repository, with the keys in the folder:
root.json, signed by a person, and ROLE.key for each role whose secret is a
file; --serial adds a YubiKey's release key. The index that is out has to be
there; --first begins one that lists nothing yet, and --renew signs the one
that is out for another month. --local makes a repository in the folder,
signed with keys made for it, for trying things, and prints the variables
that have dukovo use it.

--action lays out the GitHub Action setup-dukovo in the folder, with the
SHA-256 of each dukovo in out/sdk/programs, which a job then brings."
        }
        "app" => {
            "Usage: ./ob app <folder> [--no-open] [--released]

Builds the app in <folder>, one `dukui new` wrote, for Dukovo with the
toolchain the ports build, packs its bundle into out/apps and prints the
bundle's path. Without --no-open it then boots the image in QEMU, as
`./ob run` does, with a disk that holds the bundle and a script, and prints
the command that starts the app in the desktop. `dukui run` runs this.

What the app offers scripts and AI clients is made from its commands
folder, and each rule it breaks is a line that begins with `error`,
`warning` or `note` (dukui-commands(5)). With --released, the folder is
kept in commands/.released as the one of this version, which later builds
are compared with."
        }
        "crates" => {
            "Usage: ./ob crates

Fetches each crate from crates.io that kernel/patches/crates.toml or
userspace/programs/patches/crates.toml lists, checks the SHA-256 of its
.crate file, applies its patch from the list's folder and puts it in
kernel/patched or userspace/programs/patched, where the workspace's
Cargo.toml takes it from in place of crates.io's (ADR 0182). A crate
already there from the same file and patch is left as it is. ob's own
commands do this before any Cargo command on the workspace; run it before
Cargo commands of your own, such as cargo-deny's."
        }
        "doctor" => {
            "Usage: ./ob doctor

Checks every host tool the build needs and prints the exact command that
installs anything missing on Debian, Ubuntu, Fedora or Arch Linux.
Exits with status 1 when a required tool is missing."
        }
        "build" => {
            "Usage: ./ob build [--debug | --release]

Builds the Radix kernel for its own target (kernel/targets/), writes the
kernel symbol table into it, and places it in out/sysroot/boot/radix. Then
writes the C headers of the system call interface (abi/*.ridl) into
out/sysroot/system/include/radix, builds those of the ports that the image
needs and that changed (`./ob ports` builds them all) and the C test
programs, builds the user programs (userspace/, for userspace/targets/),
places their test image in out/sysroot/boot/usertests, and writes the boot
archive.

  --debug      Build with assertions, overflow checks and the lock checker on
  --release    Build with optimization (the default from dukovo.toml)"
        }
        "wheels" => {
            "Usage: ./ob wheels [<project>]...
       ./ob wheels --list
       ./ob wheels check <file.whl>

Builds the Python packages that wheels/<project>/recipe.toml lists (ADR
0915), or the projects named, as wheels for Dukovo (ADR 0913): for each
line of Python the recipe names, from the project's sdist, which is fetched
from PyPI once and checked against the recipe's SHA-256, with the build
Python of the python port (out/ports/<port>/build-python), a virtual
environment of the pinned requirements in wheels/build-requirements-<line>.txt,
and the toolchain's compilers. Each wheel's compiled files must follow the
policy of tools/xtask/src/wheels/policy/dukovo_1_0.toml: they need only the
C library and the C++ runtime, use only their symbols and the
interpreter's, and keep no executable stack, no segment both writable and
executable and no text relocations. A wheel that breaks it stops the build,
with the file and the name. The wheels are written the same on every run to
out/wheels/<line>/, with out/wheels/wheels.json and an SPDX document beside
them. A wheel whose inputs did not change is not built again.

A C++ module needs libc++.so.1 (ADR 0919), a package built with Meson is
given a cross file for Radix, and a package in Rust is built by the
toolchain's maturin, with its crates fetched into target/wheels/cargo (ADR
0914), so that these need the llvm-runtimes and maturin ports built too.

`check` checks a wheel that is already built, against the same policy, and
its tag and its RECORD.
Run `./ob ports` first."
        }
        "build-cache" => {
            "Usage: ./ob build-cache record
       ./ob build-cache adopt

CI's cache of the kernel and program builds (ADR 0928). `record` writes
down in target/build-cache.toml which commit the build in target/ is of,
and refuses a tree whose tracked files differ from it; main's first boot
shard runs it before saving the build. `adopt` takes up a build that a
pull request's job restored: it fetches the recorded commit, sets every
tracked file and folder that is unchanged since then, and Rust's own
sources, to a time before any build, and checks that what changed is
newer than the build, so that Cargo builds again just what the change
reaches. If `adopt` fails, the restored build must not be used."
        }
        "ports" => {
            "Usage: ./ob ports [--rebuild <name>]... [--no-python-apps] [--compilers]
       ./ob ports [--rebuild <name>]... (--image | --part <number>/<count>)
       ./ob ports outdated [--tsv]
       ./ob ports audit
       ./ob ports stamps [--no-python-apps] [--compilers]

Builds the ports in ports/, each after those it needs: the C library
(mlibc), the C++ headers it is built with, and programs from elsewhere.
Each source is fetched with git into target/ports once, by the commit its
recipe pins, and checked to be that commit; a port is built again only
when its directory, the toolchain or a port it needs changed. Before it
is, the files its last build wrote into out/sysroot, which ob lists in
out/ports/<name>.files, are removed, as are those of a port that ports/
no longer has (ADR 0924). A build that no list names, as an older ob's,
stops this until `./ob clean`. The toolchain is the host's Clang (20 or
later) and LLD, wrapped by out/toolchain/bin/x86_64-radix-cc and the
Meson cross files in out/toolchain/meson. `./ob build` runs this first,
without the ports of Python applications.

A port whose recipe has a [bundle] table is the catalog's, not the
image's: its build.sh installs into $PORT_BUNDLE, and ob packs that into a
signed out/bundles/<id>-<version>.dkv with its manifest, SBOM and licenses
(ADR 0370). A port whose recipe has a [python] table is a Python
application's bundle, whose packages come from the wheels built on the
other ports (ADRs 0934, 0936 and 1141): `./ob ports` builds the other
ports, then the wheels, each only when what it is built from changed, then
these. No other command that builds the ports builds these.

A port whose recipe says `compiler = true` is one of the compilers that run
on Dukovo, which take hours to build: only `./ob ports --compilers` builds
them, with the other ports (ADR 1442).

`outdated` lists the ports whose upstream has released a newer version than
the tag the recipe pins: a port pinned to a git tag is asked in its own
repository, and a port pinned by a release archive in the repository its
[upstream] table names; a recipe's `series`, such as 3.5 for a long-term
release, limits it to that series (--tsv: name, pin and newer release, for
CI). `audit`
checks the Cargo.lock of each bundle's port in Rust with cargo-audit.
`stamps` prints each port's name and the stamp a build of it would have,
one port a line, without fetching or building anything: CI names its
cache of the built ports by them.

  --rebuild <name>   Build this port even if nothing changed; repeat for more
  --no-python-apps   Leave out the ports of Python applications and the ports
                     that need one: build, fetch and print the stamps of
                     the others only
  --compilers        Take the compilers that run on Dukovo too
  --image            Build only the ports that an image needs, as `./ob build`
                     does
  --part <n>/<m>     Build the ports an image needs, and of the others, but
                     those of Python applications and the compilers, only part
                     n of m that take about as long as each other: CI's Ports
                     job builds each on a machine of its own when every port
                     has to be built (ADR 1450)"
        }
        "image" => {
            "Usage: ./ob image [--iso | --installed | --cloud | --lab [--lab-key <file>] [--lab-password <file>]]
                  [--cmdline <flags>] [--microcode <path>] [--disk-check <serial>]
                  [--user <name> [--full-name <name>] [--password-file <path>]
                  [--test-cost]] [--debug | --release]

Builds the kernel, then a hybrid boot image that starts under UEFI and
legacy BIOS from a USB stick, a hard disk or optical media:
  out/dukovo-<version>-x86_64.img             (default)
  out/dukovo-<version>-x86_64.iso             (with --iso)
  out/dukovo-<version>-x86_64-installed.img   (with --installed)
  out/dukovo-<version>-x86_64-lab.img         (with --lab)
  out/dukovo-<version>-x86_64-cloud.img       (with --cloud; and .qcow2, .vmdk, .vhdx, .vhd)
The .img is the install stick: its menu starts the live system, and its
DUKOVO_LIVE partition holds the signed release the installer installs
(ADR 0308).

  --iso                Name the output .iso for virtual machines and optical media:
                       the live system, without the release
  --installed          The disk of an installed system instead: GRUB starts the
                       kernel and the startup archive from the root's system slot,
                       and the system runs from the disk, not from memory (ADR 0307)
  --cloud              A cloud machine's disk: an installed system's, with
                       cloud-setup(8) and sshd turned on, raw and, by the host's
                       qemu-img, as qcow2 (KVM, Proxmox, OpenStack, DigitalOcean),
                       VMDK (VMware, VirtualBox) and VHDX (Hyper-V); at its first
                       boot it takes its name, accounts and SSH keys from a
                       config disk labelled cidata or the cloud (ADR 0328)
  --lab                An installed system's disk for the Dukovo Lab, never a
                       release: beside the system's slot, an administrator's
                       account `lab` that signs in only over SSH with the lab's
                       key, sshd turned on and a banner saying so (ADR 0401)
  --lab-key <file>     The lab's public key (default
                       ~/.config/dukovo-lab/lab_ed25519.pub, which
                       `dukovo-lab key` makes)
  --lab-password <file>
                       The lab account's password, its first line, for tests
                       that run as root (default ~/.config/dukovo-lab/lab_password,
                       which `dukovo-lab key` makes too; without it the
                       account's password is one no one knows; ADR 0408)
  --cmdline <flags>    Kernel flags instead of boot.cmdline (dukovo-boot(7))
  --microcode <path>   Intel or AMD microcode file or directory instead of image.microcode
  --disk-check <serial>
                       Add a boot entry that checks, and erases, the disk with
                       this serial number, and Linux's side of the check in
                       crosscheck/ (the handbook's Supported hardware chapter)
  --user <name>        With --installed, make an administrator's account of this
                       name in the root, asking for its password twice; authd
                       makes its home at the first boot (ADR 0218)
  --full-name <name>   The account's full name
  --password-file <path>
                       Take the password from the first line of this file
  --test-cost          Hash the password at the boot tests' Argon2id cost, which
                       is quick to check under emulation, and to guess"
        }
        "boot" => {
            "Usage: ./ob boot speech [--check]

Records the boot menu's voice (Phase 21, step 1c): every text of the boot
manager's vocabulary (boot/manager/src/speech/vocabulary.rs), spoken by the
eSpeak NG that the espeak-ng port builds for this machine, in the screen
reader's voice and rate (readerd's defaults: en, 175 words a minute), 22,050
Hz mono, with the silence at each end cut, one gain so that the loudest
sample is at -6 dBFS, and IMA ADPCM. It writes boot/speech/clips/NNNN.ima,
one for each entry, and boot/speech/clips.toml, which names each clip's text,
sample count, start and SHA-256 and the engine, voice and rate; only the files
that change are written, and a clip no entry names is removed. The recordings
are kept in the tree and `./ob build` and `./ob image` join them into
speech.dat, so that every build of a release has the same voice.

eSpeak NG is the port's build for this machine, target/ports/work/espeak-ng/
build/host, which `./ob ports` makes; OB_ESPEAK_HOST names the folder of
another checkout's.

  --check      Record nothing: fail, naming the entry, when a text was added,
               removed, changed or moved, or a clip is not the file
               clips.toml hashes; the builds make the same check"
        }
        "run" => {
            "Usage: ./ob run [--bios | --uefi] [--media usb|cdrom|ide-cdrom|disk] [--installed] [--headless]
                [--gdb] [--no-net] [--cmdline <flags>] [--microcode <path>] [--user <name> ...]
                [--debug | --release] [-- <extra QEMU arguments>]

Builds the image and boots it in QEMU. The serial console is this terminal;
press Ctrl-A then X to quit QEMU. KVM is used when /dev/kvm is accessible.

  --bios               Boot through SeaBIOS (legacy BIOS)
  --uefi               Boot through OVMF (UEFI)
  --media <kind>       Attach the image as a USB stick, SATA or IDE CD-ROM (ide-cdrom),
                       or SATA disk
  --installed          Boot the disk of an installed system (./ob image --installed),
                       as a SATA disk unless --media says otherwise
  --headless           Do not open a QEMU window (automatic without a display)
  --gdb                Wait for GDB on localhost:1234; writes out/qemu/radix.gdb,
                       which stops at the kernel's first Rust function (adds
                       nokaslr, so the kernel runs where its symbols say)
  --no-net             No network card; by default the guest gets a virtio card
                       on QEMU's user network, with its SSH port on localhost:2222
                       (extra QEMU network arguments after -- replace it too)
  --cmdline <flags>    Kernel flags instead of boot.cmdline, such as \"kdb\"
  --microcode <path>   Intel or AMD microcode file or directory instead of image.microcode
  --user <name>        With --installed, make an administrator's account in the
                       image, with --full-name, --password-file and --test-cost
                       as ./ob image takes them"
        }
        "test" => {
            "Usage: ./ob test [unit | boot | kani | tla | tuf | corpus | riscv | lab-writer | go-suite
                 | linux-suite] [--case <name>]... [--shard <part>/<parts>]
                 [--timeout <seconds>] [--retry] [--debug | --release]
       ./ob test boot --affected <commit> [--shard <part>/<parts> | --list | --plan] [--retry]
       ./ob test boot --case <name>... --image-only
       ./ob test replay [--case <name>] [--points all|<n>] [--part <k>/<m>] [--seed <n>]
                 [--log <path> [--point <n>]] [--timeout <seconds>]
       ./ob test fuzz [--target <name>] [--seconds <n>]
       ./ob test matrix --list [--full]
       ./ob test --list

Runs host unit tests, then the boot tests: QEMU boots a test image under
UEFI and BIOS, from USB and CD-ROM, with 4 CPUs, and each test follows the
serial console, types kdb commands and reads the framebuffer from
screenshots. Logs go to out/test/. Give `unit` or `boot` to run only that
part; `kani` checks the Kani proof harnesses instead (those of the kernel's
libraries and of the slot state), `tla` the TLA+
models with TLC, `tuf` the TUF conformance suite against the TUF client
(it needs Python with venv, and faketime; ob fetches the pinned suite into
.cache/tuf-conformance), and `corpus` compares Nukesh with dash and bash on
POSIX's shell tests and real projects' scripts, in a sandbox (minutes each, so plain
`ob test` leaves them out; TLC needs Java, and ob downloads the pinned TLA+
tools into .cache/tla). With `corpus`, --case names a source in
userspace/programs/nukesh/tests/corpus.toml. `riscv` builds the RISC-V smoke
boot and boots it on QEMU's virt machine under OpenSBI (seconds; it needs
qemu-system-riscv64). `lab-writer` net boots the lab's disk writer in
QEMU from a pretend lab, as a real lab machine boots it (ADR 0429), and
checks what it writes (a minute or two with KVM). `go-suite` runs Go's own
tests of its standard library on Dukovo, with the Go bundle's `go`: an
hour or more with KVM, which is why plain `ob test` leaves it out; --timeout
is how long the machine may run (3 hours 32 minutes without it), and the
log is out/test/go-suite.log. `linux-suite` builds LTP's system call tests,
runs them on this machine's Linux as an ordinary user, and runs the ones that
pass there in Dukovo's Linux view, with the seccomp differential: about 8
minutes on Linux and up to 2 hours on Dukovo, and the report is
out/test/linux-suite.txt. `boot --shard 2/5`
runs the second of five shares of the boot tests, as CI's parallel jobs
do; the shares take about as long by the times in
tools/xtask/src/test/times.txt. `boot --affected
origin/main` runs only the boot tests the changes since origin/main reach,
by tools/xtask/src/test/covers.txt, as CI does for a pull request (ADR
0421); with --list it names them, and --plan prints how many of CI's
machines they need. `boot --case smbd
--image-only` boots nothing: it writes the case's image, its command line in
place, to out/test/smbd.img, for CI's Windows job to boot. --list names every
boot test; those that Phases 11 to 13 add from now on are listed only there
(ob(1) has them all). `replay` records the update-power-replay boot test (or
update-power-replay-bios, with --case) with its boot disk behind QEMU's write
log, rebuilds the disk as a power cut at each point of the log would have
left it, and boots each: slot A or slot B must start whole (ADR 0536). It
takes --points all, or a number of cuts (16 without it), --part 3/8 for the
third of eight shares of them, and --seed for the draw; out/test/replay
keeps what a failed cut needs, and --log with --point boots that cut again
from the kept log. `fuzz` runs the cargo-fuzz targets of the update path's
parsers (userspace/programs/fuzz), each for --seconds (60 without it) on a
corpus in .cache/fuzz/<target>, which starts from the seeds in git; --target
runs one. A crash fails the run and leaves its input in out/fuzz/<target>
(it needs the cargo-fuzz that `ob doctor` names). `matrix --list` prints the
jobs of the nightly update test matrix as one line of JSON, which
update-matrix.yml runs; --full lists a release candidate's.
The boot tests are:
  uefi-usb, bios-usb, uefi-cdrom, bios-cdrom   normal boots (bios-usb with the
                   lock checker on, uefi-cdrom in xAPIC mode, bios-cdrom
                   without KASLR and PCIDs)
  screen           the boot log on the UEFI framebuffer
  consoles         a shell on consoled's virtual consoles: typing, Alt+F2,
                   a German keyboard layout, poweroff
  power-button     pressing the ACPI power button powers the machine off,
                   after Spark stops the services, both through uACPI
  aml-off          the same with aml=off, without uACPI, under UEFI
  acpi-power       a battery, AC adapter, lid and power button of an ACPI
                   table of the test's, in /sys/class/power_supply and
                   /proc/acpi/button/lid; the lid as an input device and
                   /kernel/supply_changes, moved by the table's test methods
  acpi-thermal     a thermal zone of an ACPI table of the test's, in
                   /sys/class/thermal, warms past its trip points to the
                   critical one, which powers the machine off
  power-sleep      the machine sleeps with its programs and its clock
                   stopped; its timer, a key, the lid and the power button
                   wake it
  tune-battery     the performance profile follows the battery: it saves
                   power there and suspends an unused USB device, and an
                   almost empty battery has power-saver in use
  usb-devices      the xHCI controller names the boot stick, a keyboard, two
                   hubs and the devices behind them, follows devices
                   plugged in and pulled out, and has no Debug Capability
  usb-input        a USB keyboard types into the console beside the PS/2
                   one, and repeats a held key; /devices/mouse reads a USB
                   mouse and a tablet
  watchdog, watchdog-tco   a Spark that stops responding leaves the hardware
                   watchdog unpetted, and it restarts the machine (QEMU's
                   i6300esb under BIOS, q35's TCO timer under UEFI)
  machine-check    QEMU puts errors in the CPUs' machine-check banks: a
                   corrected one is logged, memory errors are counted by
                   channel, an uncorrected one panics and the next boot
                   finds it
  machine-check-program   bad memory a program reads ends only it, with
                   SIGBUS, and its page leaves use for good
  spark-oom        a service that runs the machine out of memory is stopped
                   and started again
  swap             a program fills more memory than the machine has, with a
                   swap area Linux's mkswap made on, and gets it all back
  spark-stop       Spark stops a service that ignores SIGTERM, and what a
                   service leaves behind
  service-graph    services start after what they require once it is ready,
                   health checks, giving up, circles, and stops in order
  logging          logd keeps the kernel log and the services' lines; log,
                   journalctl and dmesg read them; a restart keeps none twice;
                   the audit log, and logtrim
  principals       alice and bob, each with a root of their own name, and the
                   second gate between them: owners, modes, signals, tracing
  views            alice in a view made of attached capabilities, as a
                   session's: real paths, .., links, a /tmp of its own
  services         service files in TOML: service check, new and edit, old
                   files converted, and the last good copy of a broken one
  accounts         authd, user and passwd: accounts made and their files,
                   passwords checked with a wait after a wrong one, and alice
                   changing her own
  signin           sign-in on the consoles: the owner's account at the first
                   boot, two people side by side, neither in the other's home
  elevate          elevate and sudo: alice runs commands as root after her
                   password, once a pane for 15 minutes; bob may not
  startup-trouble  the boot menu's startup-trouble entry resets an
                   administrator's password, and she is told at sign-in
  spark-network    Spark gives each service the network its file asks for
  page-fault       a page fault's panic report, on serial and on screen
  crash-log-uefi   the panic report survives a restart (UEFI)
  crash-log-bios   the same under BIOS
  kdb              a breakpoint and every kdb command
  mm-stress        tens of millions of heap objects on 4 CPUs and 2 NUMA nodes
  tlb              TLB shootdowns and address-space switches
  framework-ec     a Framework EC's ACPI device with no EC behind it, and ectool
  smbus            q35's SMBus controller, its memory modules' EEPROMs and DDR4 SPD data
  smbios           QEMU's SMBIOS tables under UEFI, /sys/class/dmi/id and hwinfo
  gpio             an AMD and an Intel GPIO controller in a test device's memory,
                   and the firmware's events on their pins
  i2c              an Intel LPSS and an AMD I2C controller in a test device's
                   memory, and the devices on their buses
  msr              a read of an MSR the CPU lacks faults and goes on
  caps             no capability forged or widened; revokes against 3 CPUs
  stack-overflow   a kernel stack overflow stops at its guard page
  smep, smap       the kernel cannot run or read a user page
  microcode        a microcode module on an emulated Intel CPU
  fpu              vector registers survive thousands of thread switches
  sched-fair       fair shares by nice level and resource-domain CPU weight
  sched-rt         real-time preemption and timer latency, FIFO and round robin
  sched-pi         priority inheritance, plain and through a chain of mutexes
  sched-balance    threads spread from one CPU over 4 CPUs and 2 NUMA nodes
  lockdep          the lock checker catches seeded deadlocks
  rcu              RCU readers never see an object retired too early
  user             a user program checks every system call and method;
                   8 kinds of fault each end only their program
  ipc              user programs ping-pong over endpoints, capabilities in
                   messages, notifications, channels and rings, on 1 and 2 CPUs
  fuzz             groups of programs make random system calls; nothing leaks
  spark            the kernel starts Spark, which starts a program and reaps it
  storage          four FAT disks: what is written reads back after a reboot
                   and on the host
  storage-sata     the same on four SATA disks of an AHCI controller, the
                   partition in a GPT
  storage-usb      the same on four USB sticks, two behind a full-speed hub;
                   then one is pulled out and plugged in again
  storage-uas      the same on four disks of three USB devices that speak
                   UAS, at SuperSpeed and high speed; then one is pulled out
  volumes          volumed mounts a stick plugged in again by its label; a
                   program writes to it and ejects it, the host reads it back
  storage-nvme     the same on four NVMe namespaces of two controllers,
                   with a queue for each of 4 CPUs, the partition in a GPT
  storage-4k       the same on two virtio disks and two NVMe namespaces of
                   4 KiB sectors, the partition in a GPT of 4 KiB blocks
  exfat-write      the storage test on two exFAT disks Linux made; the host
                   checks them with fsck.exfat and The Sleuth Kit
  disk-raw         raw reads, writes and discards of a virtio, a SATA and an
                   NVMe disk, and Linux's block requests; the host checks
                   every byte
  disk-raw-4k      the same on a virtio disk and an NVMe namespace of 4 KiB
                   sectors
  iommu            disk-raw behind QEMU's VT-d unit, each device reaching
                   only what is mapped for it and raising only its own
                   interrupts; QEMU's edu device is stopped writing where
                   it was not given memory and raising another's interrupt
  iommu-amd        the same behind QEMU's AMD IOMMU
  disk-check       the disk check of a real machine, on an NVMe disk found
                   by its serial number; Linux's side checks it on the host
  disk-errors      QEMU fails SATA and NVMe reads and writes: retried, then
                   EIO
  disk-health      Spark's diskhealth service logs that a SATA disk and an
                   NVMe drive pass; diskhealth shows them at the console
  storage-tools    lsblk, blkid and findmnt name a FAT partition in a GPT
                   and a Btrfs disk, their labels and their mounts; fstrim
                   trims the Btrfs, iostat counts its discards
  btrfs            two Btrfs disks Linux made, compressed, mounted
                   read-only: every file reads as the host wrote it, a
                   damaged one fails
  btrfs-write      the storage test on two Btrfs disks Linux made, past
                   their first data chunk; Linux's btrfs check passes
  btrfs-stress     torture changes files on two Btrfs disks for two
                   minutes, one compressing, checking every byte; after a
                   reboot they hold what was synced, btrfs check passes
  btrfs-power-cut  the power is cut while Btrfs files are synced: btrfs
                   check passes, every synced file is whole
  btrfs-log        a Btrfs disk Linux left with a log of fsyncs: the mount
                   replays it, and every file lists as after Linux's replay
  btrfs-raid       a Btrfs RAID1 of two disks: written, then read back with one
                   pulled out, which a third replaces; quotas go on, a
                   fourth is added, every chunk moved, and the first taken
                   out; btrfs check passes after each boot, from each disk
                   alone too, and counts every quota group again
  btrfs-raid-pull  a disk of a Btrfs RAID1 fails at a random write while it
                   is written; back after a reboot, a scrub catches it up
  ext4-write       the storage test on two ext4 disks Linux made; the host
                   checks them with e2fsck and debugfs, the journal replayed
  ext4-power-cut   the power is cut while ext4 files are synced: e2fsck
                   passes after the journal's replay, every synced file is
                   whole
  root             Dukovo's root on a copy of the image: Spark mounts its
                   subvolumes, and what is written lasts through a reboot
  posix            C programs on mlibc, a Rust std one and the ported
                   utilities: fork, exec, signals, pipes, terminals, files,
                   threads
  oom              out of memory stops an app, then a restarted service
  net              a virtio network card behind QEMU's VT-d unit takes the
                   ip= and gateway= address; QEMU's router answers 4 pings
  sockets          a program connects and listens over TCP and UDP on lo and
                   a virtio card, only as far as its network capabilities
                   allow
  interfaces       a virtio card with no address: a bound socket sends a
                   DHCPDISCOVER and gets QEMU's offer, and ip sets it up
  dhcp             netd sets a virtio card up by DHCP, keeps the lease and
                   goes on with it, and takes the settings file's address

  --case <name>         Run only this boot test; repeat for more
  --timeout <seconds>   Limit for each boot test (default 300)
  --retry               Run a failed boot test once more; one that then passes
                        is flaky, named in out/test/flaky.txt, and fails nothing"
        }
        "bench" => {
            "Usage: ./ob bench [--no-linux] [--gate [--defer-close]] [--linux-kernel <file>]
                [--runs <n>] [--instructions] [--shell] [--scaling] [--desktop] [--from <file>]
                [--summary <file>] [--debug | --release]
       ./ob bench --dukui [--gate [--main <file>] | --bless [--why <text>] | --runs <n> | --frames]
                [--summary <file>] [--debug | --release] [<row>...]
       ./ob bench --dukui --timed [--summary <file>] [--debug | --release] [<row>...]
       ./ob bench --dukui --since <tag> [--summary <file>]
       ./ob bench --dukui --keep <label> <log>...
       ./ob bench --affected <commit>

Boots Radix in QEMU on 2 CPUs with selftest=bench, where user programs time
the cheapest system calls and IPC round trips over endpoints,
notifications, shared-memory channels and rings, on one CPU and across
two. Then measures the closest Linux operations (tools/linux-bench) in a
virtual machine set up the same way, the baseline, which boots one
pinned release of Ubuntu's kernel, and on this machine for reference.
Writes out/bench/report.md and out/bench/results.json and prints the
report. Without KVM the Radix numbers measure QEMU's emulation
and take minutes.

  --no-linux          Skip the Linux baseline
  --shell             Only time nukesh next to bash on this machine
  --scaling           Only time open and close by 1, 4 and 8 threads and
                      processes at once, on 4 CPUs, Radix next to Linux
                      (out/bench-scaling/report.md); with --gate, every
                      row is held to Linux's time
  --desktop           Only measure the desktop's everyday work (a frame, a
                      key, a window moved and resized), Dukovo's desktop
                      next to labwc on Linux, whose packages are fetched
                      once into .cache/linux-desktop
                      (out/bench/desktop.md); a look, with no gate
  --gate              Fail if Radix takes longer than Linux in the same
                      virtual machine at any operation, measuring its
                      machine and Linux again (up to 4 more runs) while
                      one is over
  --defer-close       With --gate: when every operation over it is within
                      1.10 times Linux's time, name them in
                      out/bench/close.txt and pass, for CI to run the gate
                      again on another runner
  --linux-kernel <file>
                      Boot this Linux kernel instead of the pinned baseline
                      (Ubuntu's, fetched once into .cache/linux-baseline)
  --runs <n>          Measure Radix and Linux in turn this many times and
                      keep each operation's fastest run (default 3; one
                      without KVM)
  --instructions      Count the instructions each operation takes instead,
                      under QEMU's instruction counting; with --gate, fail
                      if an operation on one CPU goes over its budget
  --dukui             Count what each step of DukUI's apps costs instead (a
                      key typed, a list scrolled, an app started), the same
                      on any machine (out/bench/dukui.md); with rows named,
                      only those. --gate fails when one is over its budget
                      in userspace/programs/dukui/dukui-speed/budgets.toml,
                      and with --main <file>, the dukui-counts.toml of a run
                      on main, passes what main already is over by itself.
                      --bless writes the counts as the budgets, and needs
                      --why <text> to raise one. --runs <n> boots n times
                      and says how far each count spreads. --frames lists
                      every frame of the steps, with when each part of it
                      was done (out/bench/dukui-frames.txt). --timed
                      measures by the clock instead, under KVM on 4 CPUs, at
                      1920 by 1080 and at 3840 by 2160 at scale 2
                      (out/bench/dukui-timed.md), with no gate. --since <tag>
                      measures nothing and says how each budget moved since
                      that release, and why, and how the lab's numbers did.
                      --keep <label> takes those from the logs of the lab's
                      runs on a machine, into docs/dukui/speed/<label>.json
  --from <file>       Measure nothing: report a real machine's numbers, from
                      the dukovo-bench.txt of the disk check's run.sh
  --affected <commit> Measure nothing: print bench=true if the changes since
                      <commit> reach what CI's benchmark jobs measure, else
                      bench=false, and why for each changed file
  --summary <file>    Also append the Markdown report to <file> (CI passes
                      $GITHUB_STEP_SUMMARY)"
        }
        "soak" => {
            "Usage: ./ob soak [--hours <n>] [--summary <file>] [--debug | --release]

Boots an installed system's disk in QEMU and runs a mixed load on it in
rounds until the time is up: 128 MiB of files written, copied, compared
and removed, 300 programs run, and 32 MiB taken over the network. Each
round records the memory in use and the disk space used, in
out/test/soak/rounds.csv. Fails at once when a round's load fails, and at
the end when the last quarter of the rounds uses more memory or disk than
the second quarter did, past a small slack (ADR 0427). Releases soak for
seven days on the lab's PC; CI soaks for five hours each week.

  --hours <n>        How long the load runs (default 168, seven days)
  --summary <file>   Also append the Markdown report to <file> (CI passes
                     $GITHUB_STEP_SUMMARY)"
        }
        "twins" => {
            "Usage: ./ob twins [--quick] [--framebuffer] [--rows <row>,...]
                  [--toolkits gtk,qt,electron] [--linux-kernel <file>]
       ./ob twins --kit <dir>
       ./ob twins --pins

The toolkit comparison: the counter, Notes and the editor written in GTK 4,
Qt 6 Widgets and Electron (tools/twins), under labwc drawing on the CPU,
with dukui-speed's timed rows played on them by tools/twins/drive. Puts
the Linux tree together from pinned packages of Ubuntu 26.04 and
Electron's release (into .cache/linux-twins), builds the twins against it
and boots it in QEMU with 4 CPUs, 4 GB and a screen of 1920 by 1080, then
prints a line for each number. Without KVM the numbers mean nothing.

  --quick             A few steps of each row, to see that they run
  --framebuffer       Boot with UEFI on a standard VGA card, whose only
                      driver is the firmware's framebuffer, as on a lab
                      machine
  --rows <row>,...    Only these rows
  --toolkits <name>,...
                      Only these toolkits
  --linux-kernel <file>
                      Boot this Linux kernel instead of the pinned baseline
  --kit <dir>         Only make the folder dukovo-lab boots (kernel,
                      initramfs, kit.toml); `ob lab` passes it on with
                      --kit twins=<dir> once .cache/linux-twins was made
  --pins              Make tools/xtask/src/linux_twins.pins again from
                      linux_twins.names and the archive's index"
        }
        "lab" => {
            "Usage: ./ob lab [--no-build | --image <file>] [--lab-key <file>] [--lab-password <file>]
              [--debug | --release]
              [<dukovo-lab command>] [options]
       ./ob lab coverage [--check]
       ./ob lab canary <name> [--config <dir>] [--store <dir>]

Runs dukovo-lab, the Dukovo Lab's harness (github.com/dukovo-os/lab), on
this tree's tests in lab/tests (ADR 0401).

Plain ./ob lab, with no command, sets up the lab and opens it: it checks
QEMU, OVMF, OpenSSH, git and gzip are installed (printing the apt line if
not), installs dukovo-lab or updates it to the newest, makes the lab key
and password, clones dukovo-os/lab-results for Send (over SSH, else HTTPS;
the PC's GitHub account needs push access, and without it Send stays off),
then does what ./ob lab ui does. Each setup step is skipped once done.

For `run` and `ui` (the runner page), builds the lab image first, as
`./ob image --lab` does, and passes it on with this tree's version and
commit; the other commands (list, show, machines, status, stop, done,
results, runs, findings, send) pass through as they are. Each test boots the image on a machine of the lab's, QEMU by
default, and the run leaves a bundle of results and logs under
~/.local/share/dukovo-lab/runs. ob exits as dukovo-lab does: 0 every test
passed, 1 a test failed, 2 a bad request or test file, 3 the lab broke,
4 a machine was busy with another run.
dukovo-lab is found on PATH, in ~/.cargo/bin, or at OB_LAB (which plain
./ob lab then leaves as it is).

./ob lab coverage is ob's own and runs no test: it prints each command,
service, console page and API route new since 0.15 beside the lab tests
that cover it (lab/coverage.toml). With --check, as CI runs it, it exits
1 while one has no entry, an entry's tests are missing or never name it,
or an entry is of something the tree no longer has, or an action in
lab/actions.toml names a test (host, boot or lab) that is not in the tree.

./ob lab canary makes a lab machine a canary of the beta channel, in 20 to
40 minutes, in a terminal on the lab PC (KVM, QEMU, OVMF, gh and dukovo-lab).
The machine's file needs a driver that boots it from the lab network (amt,
plug or redfish) and its MAC address. It installs the release beta serves in
QEMU from its signed install stick, enrolls it with sysupdate canary enrol,
sets role = \"canary\" in the machine's file, puts it on the update server's
list with its key, has the lab write the disk to the machine, and waits
until the update server has the canary's first report. It updates
dukovo-lab first, and loads the KVM module when /dev/kvm is missing.
sudo is asked once for the lab network's route out for canaries, and the
update server asks for its own password.

  --no-build         Test the lab image already in out/
  --image <file>     Test this image instead of building one
  --lab-key <file>   The lab's public key, as ./ob image --lab takes it
  --lab-password <file>
                     The lab's password, as ./ob image --lab takes it

Examples:
  ./ob lab                  # set up, then open the runner page
  ./ob lab list
  ./ob lab run --all
  ./ob lab run boot/ drivers/link-pull --machine qemu,qemu-bios
  ./ob lab run --preset quick --detach
  ./ob lab status --wait
  ./ob lab findings
  ./ob lab send --all
  ./ob lab coverage --check"
        }
        "fixture" => {
            "Usage: ./ob fixture btrfs-log|btrfs-radix-log|btrfs-send|ntfs-3g [--linux-kernel <file>]
       ./ob fixture btrfs-send --check <dir>
       ./ob fixture release <version> [--check]

Makes test data that only Linux makes. btrfs-log boots Linux in QEMU on a
new Btrfs disk with tools/linux-bench as its only process, which commits
files, changes them with an fsync after each change and powers off, so the
changes are in Btrfs's log tree alone; then boots it on a copy to list the
disk before and after Linux replays the log. Writes the disk and the lists
to kernel/fs/btrfs/src/tests/fixtures, which the Btrfs host tests check
Radix's replay against. btrfs-radix-log has Linux replay a log Radix wrote.
btrfs-send (as root) has this machine's Linux fill a Btrfs subvolume,
snapshot it, change it and snapshot it again, and writes btrfs send's
streams of both snapshots, with lists of their files, to the same folder;
with --check, it has Linux's btrfs receive take the streams Radix sent
that the Btrfs host tests kept in <dir> (run with SEND_STREAMS_TO=<dir>),
and checks each copy against the list of the snapshot sent (ADR 0462).
ntfs-3g fills an NTFS volume through ntfs-3g's FUSE driver (as root), with
links, junctions, hard links and compressed and sparse files, and writes it
to kernel/fs/ntfs/src/fixtures, which the NTFS host tests and the ntfs boot
test read.
release <version> builds the installed disk of an old release with that
release's own tree, from its tag v<version> in a git worktree, as
target/fixtures/<version>/installed.img, and keeps a copy of the release
keys it trusts (this checkout's .cache/release-keys, made first if absent)
in target/fixtures/<version>/release-keys. The boot tests update-from-<version>
boot a copy-on-write overlay of a sparse copy of it with room to grow its
root into. With --check, it says whether the
fixture is made and trusts .cache/release-keys (ADR 0536).

  --linux-kernel <file>
                      The Linux kernel to boot (else OB_LINUX_KERNEL or this
                      machine's own); it needs Btrfs, built in or as a
                      module in OB_LINUX_MODULES
  --check <dir>       btrfs-send: receive Radix's streams in <dir> with
                      Linux and check the copies"
        }
        "disc-drive" => {
            "Usage: ./ob disc-drive <socket> [<disc>]

Plugs an emulated USB CD drive (ADR 0447) into the machine whose QEMU
listens on <socket> with a usb-redir device, as the lab's harness does for
tests of audio CDs, which QEMU's own drives cannot play, and of discs
burned (ADR 0449), which they cannot record. <disc> is a cue sheet and the
files it names (audio and data tracks, and CD-Text from its TITLE and
PERFORMER lines) or an ISO image. Each line on standard input asks
something of the drive:

  insert <disc>   Put a disc in, the tray shut
  blank <kind> [<sectors>]
                  Put a blank disc in: cd-r, cd-rw, dvd-r, dvd+rw, dvd+r,
                  bd-r or bd-re, of a whole disc's sectors or <sectors>
  save <path>     Write the data burned on the disc to <path>, and print
                  \"saved <sectors>\"
  take-out        Take the disc out, even one the machine locked in
  button          Press the eject button: a locked disc stays, and the
                  drive asks the machine to let it go
  locked          Print \"locked yes\" or \"locked no\"
  unplug          Unplug the drive and end, as the end of the input does"
        }
        "docs" => {
            "Usage: ./ob docs [--check]
       ./ob docs site [--check] [--version <name>]
       ./ob docs developer [--check] [--out <folder>]

Builds the man pages from docs/man/*.scd into out/docs/man (checked with
mandoc -T lint) and the handbook from docs/handbook into out/docs/handbook.

  --check      Also fail when an ob command or dukovo.toml key is not
               documented in its man page, an example marked as a test
               cannot be run, a guide, tutorial or runbook has no lab test,
               or an error ID and its page in docs/errors do not match

`ob docs site` builds the support center into out/docs/site: every man
page, the handbook, the design notes, the decision records, the roadmap,
and the tutorials, guides, runbooks and error pages, with search.

  --check      Also fail when a link between pages or to a part of a page
               leads nowhere, or searching for a command, one of its other
               names or an error ID does not show its page
  --version    The release the pages describe (default: this tree's version)

`ob docs developer` builds the developer site into out/docs/developer: the
tutorial and the guides, the design pages, the reference from the SDK's doc
comments, what an app can use of the system, and the samples. It builds
the code of every page and takes the pages' pictures from it.

  --check      Also run the tests of that code, and fail when a link leads
               nowhere, a public name has no group or no example, a page
               shows code that is not built, a permission has no row, search
               does not find a page by its name, or the front page or the
               search index is too big
  --out        The folder to write the site into"
        }
        "earlier-settings" => {
            "Usage: ./ob earlier-settings [--check]

Writes the default settings that each release from 0.15.0 to 1.0.0-alpha.1
shipped, from its tag, to userspace/earlier-settings/VERSION. They go with the
image, so that an update knows a setting that nobody edited from one that the
administrator did (ADR 1362). A system of a later release keeps a record of what
it was shipped, so a new release adds none.

Options:
    --check    Write nothing, and fail if a tag's are missing"
        }
        "lint" => {
            "Usage: ./ob lint

Checks formatting with rustfmt, checks that every crate outside the trusted
computing base forbids unsafe code in each of its targets (ADR 0730), and
runs Clippy on the host tools, the kernel (for x86-64, and for AArch64 against
the HAL stubs), the kernel libraries and the user programs, treating every
warning as an error."
        }
        "fmt" => {
            "Usage: ./ob fmt

Formats every Rust source file in the repository with rustfmt."
        }
        "catalog" => {
            "Usage: ./ob catalog key yubikey [--serial <number>]
       ./ob catalog key new <file> <name> [<role>]...
       ./ob catalog root [--days <n>] [--key <file>]...
       ./ob catalog sign [--days <n>] [--remove <path>]... [--renew]
                         [--yes | --preview | --expect <digest>] [--key <file>]...
                         [<bundle>]...
       ./ob catalog withdraw <id> <version> --kind broken|malicious --reason <text>
                         [--yes | --preview | --expect <digest>] [--key <file>]...
       ./ob catalog publish --key <file>
       ./ob catalog status [--json]
       ./ob catalog server setup [--dukovo]
       ./ob catalog deploy
       ./ob catalog check [<url>]
       ./ob catalog verify
       ./ob catalog pr

Makes and signs the catalog's TUF repository in catalog/ (ADR 0381), with
catalog-repo, which it builds for this machine. Root and targets are signed
by a YubiKey, either of the catalog's two alone; `key yubikey` adds the
P-256 key in a YubiKey's slot 9c, made with ykman as catalog/README.md says.
`root` signs the next root from the keys in catalog/keys/. `sign` lists
what changes, the bundles in out/bundles/ by default, and signs them into
the next targets with one touch of a YubiKey; a version the catalog lists
already, packed again as other bytes, is kept as signed and named, and the
rest is signed (ADR 0594). `sign --renew` signs the targets again with no
bundle. `--preview` lists the change, writes it to out/catalog/plan.json
with its digest and signs nothing; `--expect` signs only a plan of that
digest, with no question, and otherwise says to prepare again. `withdraw`
signs the next targets with one version the targets list marked as
withdrawn, broken or malicious (ADR 0593), as `sign` does. `verify` checks
catalog/ offline, as a computer does, and `pr` opens the pull request that
records what `deploy` published, with auto-merge (it needs `gh`, signed in,
and git's user.name and user.email). `publish` signs a snapshot
and timestamp with the online key and lays out what the server serves in
out/catalog/site/, then reads it back as a client. --key names an Ed25519
secret key file that signs in place of a YubiKey: the online key, or a
test's. The YubiKeys need yubikey-manager (`sudo apt install
yubikey-manager`).

The update server (ADR 0382) is reached over SSH as `$OB_UPDATE_SSH`, by
default updates.dukovo.org, and needs only ssh, sh and tar: it may be an
Ubuntu server or a Dukovo one. `server setup` copies tools/update-server/,
catalog-repo and system-release there and runs its setup.sh through sudo;
`server setup --dukovo` copies tools/update-server/dukovo/, the scripts and
catalog-repo built for Radix there instead, and runs its setup through
elevate. Either then writes the server's online keys to
catalog/keys/online.json, which `sign` needs, and releases/keys/online.json
(see ./ob help release): the targets delegate the daily list of the
bundles' known flaws to it (ADR 0389). `deploy` sends the catalog's keys and
metadata whole, and the signed bundles the server does not hold, then has the
server publish them, and checks what it serves. `check` reads a served
catalog, by default https://updates.dukovo.org/catalog/, as a client would."
        }
        "updates" => {
            "Usage: ./ob updates status [--json]

Shows what the update server serves, read as a new computer reads it, from the
first roots in catalog/ and releases/: the catalog (`catalog-repo served`), and
the system's releases (`system-release served`), which ob builds for this
machine. It fetches no bundle and no release file, only the metadata, the
catalog's list of known flaws and the rollouts. Each side says when its
signatures run out, and what needs you: a root or targets signature that has
run out or does within 30 days, which only the YubiKeys can sign again; a
signature the server makes itself that has run out, which means its refresh job
has stopped; a rollout that is held; or a side that cannot be read. Without
--json it prints a short summary ending in one line, `Updates: all well` or
`Updates: 2 things need you`. With --json it prints the whole status as JSON,
for Dukovo Ops. The system's releases are not read until releases/metadata/
1.root.json is signed (ADR 0457). Exits 0 whenever a status was printed, even
when something needs you."
        }
        "security" => {
            "Usage: ./ob security check
       ./ob security advisory new
       ./ob security scan [--json] [--osv-url <url>]

The project's security advisories, DKSA (ADR 0534): one OSV 1.6 file each, as
security/advisories/DKSA-YYYY-NNNN.json. `check` reads every one of them as
system-release, which ob builds for this machine, reads them when it signs them
for the update server: the file must be valid OSV with Dukovo's fields, have the
id its file is named for and a number of its own, give versions in Dukovo's
order, and say no TODO. It prints how many there are and the worst severity, and
exits 1 when one does not check. It checks security/vex.json too (ADR 0537): an
OpenVEX 0.2.0 document whose statements each have a status of not_affected,
fixed, affected or under_investigation, products named as package URLs with a
version, a reason in status_notes or impact_statement, a justification or an
impact_statement when the status is not_affected, and an action_statement when
it is affected. CI runs it. `advisory new` writes the next free number of this
year, from a template with today's date and the severity medium, whose text says
TODO where an advisory needs writing: the check refuses it until it is written.
The runbook docs/runbooks/security-advisory.md goes from a report to a published
advisory.

`scan` looks for known flaws in what the system is built from: `cargo audit
--json` on every tracked Cargo.lock (which it does not change) and on the lock
of every Rust port that `ports audit` audits, and OSV, asked by the commit each
port's recipe pins and each of its extra sources, by the commit of the tag the
[upstream] of a port pinned by a release archive names (one `git ls-remote` for
each port), and by name and version for each crate a recipe lists that no
audited Cargo.lock lists. A port whose [upstream] says none cannot be asked, and
a port with `data_only` takes only data from its source, so the scan does not
ask about the project's flaws; each is listed as not asked about, with its
reason. A finding has the severity its advisory names, or the base score of its
CVSS 3 vector gives, and none when the advisory gives neither, and a product:
the package URL pkg:generic/<port>@<version> for a port and its extra sources,
pkg:cargo/<name>@<version> for a crate. A finding that a statement of
security/vex.json clears, by an ID or alias it names and the product, with the
status not_affected or fixed, is left out of the findings and listed as not
affected; a statement that clears no finding is listed too, so that it can be
removed. The text lists the findings, most severe first; --json prints one
object, with `findings`, `not_affected`, `not_covered` and `unused_statements`,
for the daily scan of .github/workflows/upstream.yml. --osv-url names another
server that answers as OSV does. It exits 0 whatever it finds, and non-zero only
when it could not run (cargo-audit missing, OSV out of reach, a tag it could not
resolve)."
        }
        "release" => {
            "Usage: ./ob release status [--json]
       ./ob release start <version>
       ./ob release rerun <version>
       ./ob release build [--out <dir>]
       ./ob release sign <version> [--channel <channel>] [--serial <number>]
                         [--preview | --expect <digest>]
       ./ob release record <version>
       ./ob release images <version> [--serial <number>] [--expect <list SHA-256>]
                           [--unsigned]
       ./ob release publish <version> [--notes-from main]
       ./ob release notes <version>
       ./ob release key yubikey [--serial <number>]
       ./ob release key secure-boot [--replace | pr]
       ./ob release verify-build <version>
       ./ob release root [--repo <repository>]
       ./ob release server setup [--dukovo]
       ./ob release channel <repository> (<channel> <version>
                                          | --firmware <version>|none <channel>)
       ./ob release advisories <repository>
       ./ob release deploy <repository>
       ./ob release send [--copy-only] <repository>
       ./ob release check [--root <file>] [<url>]
       ./ob release rollout (pause <version> <reason> | resume <version>)
       ./ob release canaries [--json]
       ./ob release canary (add <name> <key> | remove <name>
                            | <name> red|green <reason> | <name> auto)

A release is made in Dukovo Ops' release card, which runs these commands in
order (ADR 0783), or by hand with them. `status` says where the release of the
version main builds is, or the release branch that the checkout is on (ADR
1484): the checkout, the three gates on its commit read with
gh, this PC's build beside CI's, what is signed and made in out/, the version
updates.dukovo.org serves on beta, and the release's tag and GitHub page. Its
last line is what moves the release on, and the command that does; with
--json it prints all of it as one line of JSON, the format Ops reads. It
writes nothing but CI's lists of the commit, which it downloads once the
reproducible run passed. `start` pulls that branch, refuses unless it builds
<version>, has its notes in releases/notes/<version>.md and this PC can build
it, starts each gate that has not run on the commit, and waits until GitHub
shows a run of each. `rerun` runs the failed jobs of each gate that failed
again.

`build` builds the system as this commit makes it, as the slot of an image
holds it, and writes what two builds of the commit are compared by (ADR 0535)
into <dir>, by default out/release-build: files.txt, a list with a line for
each folder, file and link of the tree (its kind, mode, SHA-256, size and
time, and a link's target), sorted by path; system.json, the release list
unsigned, as `system-release list` writes it; and system.json.sha256. The last
line it prints is that SHA-256, which two builds of one commit make the same
on any machines (ADR 0457's three builds). It signs nothing: the tree trusts a
fixed root, releases/metadata/1.root.json once the key ceremony has signed it
and releases/stand-in-root.json until then, and not this machine's, which
would make the tree differ from every other machine's. The tree stays in
out/release-build-tree. SOURCE_DATE_EPOCH is the commit's time unless it is
set, and the build takes as long as `./ob build`. On a system that is not
Ubuntu 24.04 or made from it, as CI's are, it runs in the pinned container, as
the builds of `sign`, `images` and `verify-build` do (ADR 1484), and <dir> is
in the checkout.

`sign` signs this commit's release on a YubiKey (ADRs 0457 and 0778), as
releases/README.md walks through. It refuses unless the checkout has nothing
changed and builds <version>, and the commit is on main or a release branch
with CI passed, a full update matrix run and a reproducible run green on it,
read with gh. It downloads that run's two builds, runs `build`, and refuses
unless the three are the same. Then it reads what the update server serves
into out/release-sign/<version>, adds the release and points <channel> (beta
by default) at it with the security advisories, shows what it will sign, asks
for the version to be typed, and signs on the YubiKey with its PIN and a
touch. Last, it sends the signature to Sigstore's Rekor log and keeps the
answer beside it; `record` sends it again when the log could not be reached,
and $DUKOVO_REKOR names another log. `deploy` then sends the repository.
--preview does everything but sign: it writes what would be signed, with the
release's notes as its page shows them and a digest of what the YubiKey would
sign, to out/release-sign/plan.json, and prints `Plan: PATH` last. --expect
<digest> signs that without the version typed, from the build the preview
made, and signs nothing when what the server serves moved since, so that the
digest differs.

`images` makes the project's install stick and ISO of <version> once it is
signed and deployed (ADR 0779), as releases/README.md walks through. It
refuses unless the checkout has nothing changed and builds <version>. It runs
`build`, reads the release as updates.dukovo.org serves it, from
releases/metadata/1.root.json, and refuses unless it is the one just built,
byte for byte. The stick and the ISO trust that root and carry the release as
served, so a system installed from one takes its updates from the server.
Then it writes their SHA256SUMS, shows it, asks for the version to be typed,
signs it on a YubiKey (SHA256SUMS.yubikey-SERIAL.sig, which `openssl dgst
-sha256 -verify releases/keys/yubikey-SERIAL.pem` checks), and sends the
signature to the Rekor log, as `sign` does; `record` sends both. All of it is
left in out/release-images/<version>. With --expect, the release built must
be the one whose list has that SHA-256, the one reviewed and signed, and the
checksums are signed without the version typed. With --unsigned, it makes the
images and stops before the checksums.

`publish` puts the release on GitHub: it checks the images as a tester does,
with openssl and sha256sum, sends a signature the Rekor log has not answered
yet, pushes the annotated tag v<version> on the commit the release was signed
from, and makes the GitHub release, a pre-release for a version with a
pre-release part, with the notes and the four files, or completes the one
there, uploading only what differs. The notes are releases/notes/<version>.md
at the tag, with the download section put in place of its line `<!-- dukovo:
download -->`; with --notes-from main, main's file, for a fix that merged
after the tag. It prints the release's address last. `notes` prints the notes
as `publish` puts them.

`key secure-boot` is the Secure Boot key ceremony (ADR 0965), with both
release YubiKeys plugged in: the CA in slot 93 of both, each one's signing key
in slot 94, certified by the other's CA, the certificates in
releases/keys/secure-boot/, checked by system-release and proposed to main in a
pull request with auto-merge on, whose address it prints last. `pr` proposes
them again, when the ceremony could not. --replace writes over slots that
hold keys.

`key yubikey` and `root` are the key ceremony (ADRs 0457 and 0538), as
releases/README.md says. `key yubikey` adds releases/keys/yubikey-SERIAL.json,
the P-256 key in slot 95 of the YubiKey plugged in, or of the one --serial
names, made with ykman, and the key alone in PEM beside it,
releases/keys/yubikey-SERIAL.pem. `root` signs root version 1 on both YubiKeys, a PIN
and a touch for each, from the two YubiKeys' keys and the server's online key
in releases/keys/, and writes releases/metadata/1.root.json; the last line it
prints is the root's SHA-256. Once that is there, `root` signs the next root
(ADR 0780) from the keys releases/keys/ holds then, which is how a lost or
stolen YubiKey is dropped, a new one or a new online key named, and the root
signed again each year: it shows what changes and asks for the version to be
typed, signs on every YubiKey plugged in that either root names (one of the
root before's, and every one new to the root), and writes
releases/metadata/N.root.json. It fetches what the server serves into
out/release-root/N with the source tree's roots, and signs its targets again
under the new root, for `./ob release deploy out/release-root/N`; while the
server serves no release, the first that `sign` signs carries the root. With
--repo, the root goes into that repository, one deployed before such as
out/release-sign/VERSION, in place of what the server serves: for a new
server that replaces one broken into.

Deploys the system's releases to the update server (ADR 0467), reached over
SSH as `$OB_UPDATE_SSH` (default updates.dukovo.org), as `ob catalog` deploys
the catalog. `server setup` is `ob catalog server setup`: it sets up both, and
writes the server's online key for the system's releases to
releases/keys/online.json, for the release keys' next root to name beside
their own snapshot and timestamp keys (`system-release keys --online`).
`channel` has the channel of an update repository, which system-release's add
made, offer a release, or with --firmware a firmware set or none, as
`system-release channel` does with this machine's release keys; it signs the
security advisories of security/advisories in the same targets version, as the
index advisories/index.json and a target for each (ADR 0534), so that a machine
that takes the release reads what is known of it. `advisories` signs the
advisories alone, in one targets version, for a corrected advisory that goes out
without a release; it signs nothing when they are as the repository has them,
and a file taken out of security/advisories leaves the repository's targets.
`deploy` sends an update repository that system-release's add and channel
signed to the server: the metadata and targets whole, and the files its store
does not hold; the server takes the roots, targets, lists, channels and
files, signs a snapshot and
timestamp with its online key, and reads it all back before serving it. The
repository's first root must be releases/metadata/1.root.json, which the key
ceremony signs on the hardware keys (ADR 0457): until then nothing is
deployed. `send` does what `deploy` does to the server $OB_UPDATE_SSH names,
whatever the repository's first root is, and reads nothing back: for a server
of a test or a lab, which `$OB_UPDATE_SSH_OPTIONS`, ssh's own options as words
set apart by blanks, may reach at a port with a key of its own; with
--copy-only it stops once the files are in the server's incoming folder, before
it says the deploy is ready, so that the server publishes nothing of it. `check`
reads the releases served at <url>, by default
https://updates.dukovo.org/system/, as a computer online would, from that
first root; with --root, from the first root in <file>, for a server of a test
or a lab. `rollout` holds or frees a release's waves on the server, and signs
the rollouts again (ADR 0469).

The canaries are machines that send the server a signed report each hour
(ADR 0533). While one has no report, has been silent for two hours, failed a
check, fell back, has a failed service, or did not take a release its channel
offered six hours ago, the waves of the system's releases and of the catalog's
bundles stay where they are. `canary add <name> <key>` enrols one, with the key
`sysupdate canary enrol` printed on it, and `canary remove <name>` takes it
off; `canary <name> red <reason>` or `green <reason>` sets its colour by hand,
which wins over its reports until `canary <name> auto`. They run on the server
through sudo, or through elevate on a Dukovo one, which ask for your password.
`canaries` shows each canary's colour and why, when it last reported, the
release it runs and any colour set by hand, read with no password where the
server's setup allows it; with --json it prints them as JSON, for Dukovo Ops.
The old `rollout canary <name> red|green`, here and for the catalog, is
refused."
        }
        "signoff" => {
            "Usage: ./ob signoff [<base>]

Checks that every commit after <base> (by default, where HEAD left
origin/main) has a Signed-off-by line certifying the Developer Certificate
of Origin. A person signs off their own commits; a commit written by a tool,
such as an AI assistant, needs the sign-off of the person submitting it,
and a tool's own sign-off does not count. Merge commits are skipped.
A commit that is already on a shared branch without its sign-off is signed
off afterwards: a later commit that the same person signed off says, on a
line of its message, \"I, Name <email>, hereby add my Signed-off-by to this
commit: <the commit's whole hash>\".
CI runs this on the commits of every pull request."
        }
        "clean" => {
            "Usage: ./ob clean [--all]

Removes out/ and the kernel's and user programs' build directories.

  --all        Also remove target/, .cache/, kernel/patched/ and
               userspace/programs/patched/ (the build tool, caches and the
               crates the kernel and the programs patch)"
        }
        "help" => {
            "Usage: ./ob help [<command>]

Shows the list of commands, or the help for one command."
        }
        _ => return None,
    })
}

fn print_usage() {
    print!("{USAGE}");
    for (name, summary) in COMMANDS {
        println!("  {name:<8} {summary}");
    }
    println!("{FOOTER}");
}

/// An error with an optional hint telling the user what to do about it.
#[derive(Debug)]
pub struct Error {
    message: String,
    hint: Option<String>,
}

impl Error {
    /// Creates an error from a message.
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), hint: None }
    }

    /// Adds a hint, printed on its own line after the message.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<app_build::Error> for Error {
    fn from(error: app_build::Error) -> Self {
        Self { message: error.message, hint: error.hint }
    }
}

/// Result type used throughout the build tool.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Returns early with a formatted [`Error`].
#[macro_export]
macro_rules! bail {
    ($($arg:tt)*) => {
        return Err($crate::Error::new(format!($($arg)*)))
    };
}

/// Adds a description of what was being done to I/O errors.
pub trait Context<T> {
    /// Wraps the error as "`what`: <error>".
    fn context(self, what: impl FnOnce() -> String) -> Result<T>;
}

impl<T> Context<T> for io::Result<T> {
    fn context(self, what: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|err| Error::new(format!("{}: {err}", what())))
    }
}

/// Paths and settings shared by every command.
pub struct Ctx {
    /// Repository root.
    pub root: PathBuf,
    /// Build output (`out/`).
    pub out: PathBuf,
    /// Cargo output (`target/`, or `$OB_TARGET_DIR`).
    pub target: PathBuf,
    /// Contents of `dukovo.toml`.
    pub config: Config,
    /// Print external commands before running them.
    pub verbose: bool,
}

impl Ctx {
    fn load(verbose: bool) -> Result<Self> {
        let root = std::env::var_os("OB_ROOT")
            .map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), PathBuf::from);
        let root = root
            .canonicalize()
            .context(|| format!("cannot find the repository root at {}", root.display()))?;
        let target =
            std::env::var_os("OB_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
        let config = Config::load(&root.join("dukovo.toml"))?;
        Ok(Self { out: root.join("out"), target, config, verbose, root })
    }

    /// Path relative to the repository root, for messages.
    pub fn display(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).unwrap_or(path).display().to_string()
    }
}

/// Command-line arguments of one command, consumed as they are recognised.
pub struct Args {
    command: &'static str,
    args: Vec<String>,
    passthrough: Vec<String>,
}

impl Args {
    fn new(command: &'static str, mut args: Vec<String>) -> Self {
        let passthrough = match args.iter().position(|arg| arg == "--") {
            Some(index) => {
                let rest = args.split_off(index);
                rest[1..].to_vec()
            }
            None => Vec::new(),
        };
        Self { command, args, passthrough }
    }

    /// Removes `name` if present and reports whether it was.
    pub fn flag(&mut self, name: &str) -> bool {
        match self.args.iter().position(|arg| arg == name) {
            Some(index) => {
                self.args.remove(index);
                true
            }
            None => false,
        }
    }

    /// Removes `name <value>` or `name=<value>` and returns the value.
    pub fn value(&mut self, name: &str) -> Result<Option<String>> {
        let prefix = format!("{name}=");
        if let Some(index) = self.args.iter().position(|arg| arg.starts_with(&prefix)) {
            return Ok(Some(self.args.remove(index)[prefix.len()..].to_string()));
        }
        match self.args.iter().position(|arg| arg == name) {
            Some(index) if index + 1 < self.args.len() => {
                self.args.remove(index);
                Ok(Some(self.args.remove(index)))
            }
            Some(_) => bail!("{name} needs a value; see `./ob help {}`", self.command),
            None => Ok(None),
        }
    }

    /// Removes and returns the first argument that is not an option.
    pub fn positional(&mut self) -> Option<String> {
        let index = self.args.iter().position(|arg| !arg.starts_with('-'))?;
        Some(self.args.remove(index))
    }

    /// Reads `--debug` / `--release`, falling back to dukovo.toml.
    pub fn profile(&mut self, config: &Config) -> Result<Profile> {
        match (self.flag("--debug"), self.flag("--release")) {
            (true, true) => bail!("--debug and --release cannot be combined"),
            (true, false) => Ok(Profile::Debug),
            (false, true) => Ok(Profile::Release),
            (false, false) => Ok(config.build.profile),
        }
    }

    /// Every argument not yet taken, for commands that pass them on.
    pub fn rest(&mut self) -> Vec<String> {
        std::mem::take(&mut self.args)
    }

    /// Arguments after `--`, for commands that pass them on.
    pub fn take_passthrough(&mut self) -> Vec<String> {
        std::mem::take(&mut self.passthrough)
    }

    /// Fails if any argument was not recognised.
    pub fn finish(&self) -> Result<()> {
        if let Some(arg) = self.args.first() {
            bail!(
                "unknown argument `{arg}` for `./ob {}`; see `./ob help {}`",
                self.command,
                self.command
            );
        }
        if !self.passthrough.is_empty() {
            bail!("`./ob {}` takes no arguments after `--`", self.command);
        }
        Ok(())
    }
}

/// `./ob ports` and `./ob ports stamps`: the ports they take. The Python
/// applications', whose wheels `./ob wheels` builds after the other ports
/// (ADR 0936), are taken without `--no-python-apps`, and the compilers that
/// run on Dukovo, which take hours to build (ADR 1442), with `--compilers`.
fn port_set(args: &mut Args) -> ports::PortSet {
    ports::PortSet {
        bundles: true,
        python_apps: !args.flag("--no-python-apps"),
        compilers: args.flag("--compilers"),
        part: None,
    }
}

fn dispatch(argv: Vec<String>) -> Result<()> {
    let mut verbose = false;
    let mut rest = argv.into_iter().peekable();
    while let Some(arg) = rest.peek() {
        match arg.as_str() {
            "-v" | "--verbose" => verbose = true,
            "-h" | "--help" => {
                print_usage();
                return Ok(());
            }
            "-V" | "--version" => {
                println!("ob {VERSION}");
                return Ok(());
            }
            "--container" => {
                return Err(Error::new("--container is handled by the ./ob wrapper script")
                    .hint("run the command through ./ob from the repository root"));
            }
            _ => break,
        }
        rest.next();
    }
    let Some(command) = rest.next() else {
        print_usage();
        return Ok(());
    };
    let Some(&(name, _)) = COMMANDS.iter().find(|(name, _)| *name == command) else {
        return Err(Error::new(format!("unknown command `{command}`"))
            .hint("run `./ob help` for the list of commands"));
    };
    let mut args = Args::new(name, rest.collect());
    if name != "help" && (args.flag("--help") || args.flag("-h")) {
        println!("{}", command_usage(name).unwrap_or_default());
        return Ok(());
    }
    if name == "help" {
        match args.positional() {
            Some(topic) => match command_usage(&topic) {
                Some(text) => println!("{text}"),
                None => bail!("unknown command `{topic}`; run `./ob help` for the list"),
            },
            None => print_usage(),
        }
        return args.finish();
    }

    let ctx = Ctx::load(verbose)?;
    match name {
        "setup" => {
            args.finish()?;
            doctor::setup(&ctx)
        }
        "doctor" => {
            args.finish()?;
            doctor::doctor(&ctx)
        }
        "crates" => {
            args.finish()?;
            patched::ensure_all(&ctx)
        }
        "build" => {
            let profile = args.profile(&ctx.config)?;
            args.finish()?;
            kernel::build(&ctx, profile)?;
            userspace::build(&ctx, profile).map(|_| ())
        }
        "ports" => {
            // Before the command's first word, which may be their value.
            let mut rebuild = Vec::new();
            while let Some(name) = args.value("--rebuild")? {
                rebuild.push(name);
            }
            let part = args.value("--part")?;
            let word = args.positional();
            if let Some(word) = &word
                && (part.is_some() || !rebuild.is_empty())
            {
                bail!("`./ob ports {word}` takes no --rebuild and no --part");
            }
            match word.as_deref() {
                Some("outdated") => {
                    let tsv = args.flag("--tsv");
                    args.finish()?;
                    return upstream::outdated(&ctx, tsv);
                }
                Some("audit") => {
                    args.finish()?;
                    return upstream::audit(&ctx);
                }
                Some("stamps") => {
                    let set = port_set(&mut args);
                    args.finish()?;
                    userspace::install_headers(&ctx)?;
                    return ports::print_stamps(&ctx, set);
                }
                Some(other) => bail!("`./ob ports` has no `{other}`; see `./ob help ports`"),
                None => {}
            }
            let set = match (args.flag("--image"), part) {
                (true, Some(_)) => bail!("--image and --part cannot be combined"),
                (true, None) => ports::PortSet::IMAGE,
                (false, Some(part)) => {
                    ports::PortSet { part: Some(part.parse()?), ..ports::PortSet::BASE }
                }
                (false, None) => port_set(&mut args),
            };
            args.finish()?;
            userspace::install_headers(&ctx)?;
            if set.python_apps {
                ports::build_and_pack_with_wheels(&ctx, &rebuild, set.compilers)
            } else {
                ports::build_and_pack(&ctx, &rebuild, set)
            }
            .map(|_| ())
        }
        "app" => app::command(&ctx, &mut args),
        "sdk" => sdk::command(&ctx, &mut args),
        "boot" => speech::command(&ctx, &mut args),
        "wheels" => wheels::run(&ctx, &mut args),
        "image" => {
            let kinds = [
                (args.flag("--iso"), image::Kind::Iso),
                (args.flag("--installed"), image::Kind::Installed),
                (args.flag("--lab"), image::Kind::Lab),
                (args.flag("--cloud"), image::Kind::Cloud),
            ];
            let mut asked = kinds.iter().filter(|(asked, _)| *asked).map(|&(_, kind)| kind);
            let kind = match (asked.next(), asked.next()) {
                (None, _) => image::Kind::Stick,
                (Some(kind), None) => kind,
                (Some(_), Some(_)) => {
                    bail!("--iso, --installed, --lab and --cloud cannot be combined")
                }
            };
            let lab_key = args.value("--lab-key")?;
            let lab_password = args.value("--lab-password")?;
            if (lab_key.is_some() || lab_password.is_some()) && kind != image::Kind::Lab {
                bail!("--lab-key and --lab-password go with --lab");
            }
            let account = account::Options::from_args(&mut args)?;
            if !kind.installed() && account.any() {
                bail!(
                    "--user makes an account in an installed system's root, which only --installed \
                     makes: the stick and the ISO run the live system, which keeps no accounts"
                );
            }
            let mut overrides = image::Overrides {
                cmdline: args.value("--cmdline")?,
                microcode: args.value("--microcode")?,
                disk_check: args.value("--disk-check")?,
                tests: false,
                account: None,
                lab: None,
                release: None,
            };
            let profile = args.profile(&ctx.config)?;
            args.finish()?;
            overrides.account = account.account(&ctx)?;
            if kind == image::Kind::Lab {
                overrides.lab =
                    Some(lab::Access::read(lab_key.as_deref(), lab_password.as_deref(), None)?);
            }
            let path = image::build_release(&ctx, profile, kind, &overrides)?;
            println!("\nImage ready: {}", ctx.display(&path));
            if kind == image::Kind::Lab {
                println!("A test image, never a release: test it with ./ob lab run.");
            } else if kind == image::Kind::Cloud {
                for (extension, _, _, takes) in image::CLOUD_FORMATS {
                    let file = path.with_extension(extension);
                    println!("              {} ({takes})", ctx.display(&file));
                }
                println!(
                    "The .img is raw, for AWS and any cloud that takes raw disks. Give the machine \
                     a config disk labelled cidata, or run it on DigitalOcean, AWS or Azure, and \
                     cloud-setup sets it up (the handbook's Cloud and virtual machines chapter)."
                );
            } else if kind == image::Kind::Installed {
                println!("Boot it with ./ob run --installed, or write it to a disk of its own.");
            } else if kind == image::Kind::Iso {
                println!(
                    "Burn it to a DVD as the handbook shows (Creating USB install media, The install DVD), or boot it with ./ob run --media cdrom."
                );
            } else {
                println!(
                    "Write it to a USB stick as shown in ob(1), EXAMPLES, or boot it with ./ob run."
                );
            }
            Ok(())
        }
        "run" => qemu::run_command(&ctx, &mut args),
        "test" => test::command(&ctx, &mut args),
        "bench" => bench::command(&ctx, &mut args),
        "twins" => twins::command(&ctx, &mut args),
        "soak" => test::soak::command(&ctx, &mut args),
        "lab" => lab::command(&ctx, &mut args),
        "fixture" => fixture::command(&ctx, &mut args),
        "disc-drive" => disc_drive::command(&ctx, &mut args),
        "docs" => match args.positional().as_deref() {
            Some("site") => {
                let check = args.flag("--check");
                let version = args.value("--version")?;
                args.finish()?;
                site::build(&ctx, version.as_deref(), check)
            }
            Some("developer") => {
                let check = args.flag("--check");
                let out = args.value("--out")?;
                args.finish()?;
                developer::build(&ctx, out.as_deref().map(Path::new), check)
            }
            Some(other) => bail!("unknown `./ob docs` command `{other}`; see `./ob help docs`"),
            None => {
                let check = args.flag("--check");
                args.finish()?;
                docs::build(&ctx, check)
            }
        },
        "earlier-settings" => {
            let check = args.flag("--check");
            args.finish()?;
            earlier_settings::command(&ctx, check)
        }
        "lint" => {
            args.finish()?;
            lint::lint(&ctx)
        }
        "fmt" => {
            args.finish()?;
            lint::fmt(&ctx)
        }
        "catalog" => catalog::command(&ctx, args.rest()),
        "release" => release::command(&ctx, &args.rest()),
        "security" => security::command(&ctx, &args.rest()),
        "updates" => updates::command(&ctx, &args.rest()),
        "build-cache" => build_cache::command(&ctx, &args.rest()),
        "signoff" => {
            let base = args.positional();
            args.finish()?;
            signoff::check(&ctx, base.as_deref())
        }
        "clean" => {
            let all = args.flag("--all");
            args.finish()?;
            clean(&ctx, all)
        }
        _ => unreachable!("every command in COMMANDS is dispatched"),
    }
}

fn clean(ctx: &Ctx, all: bool) -> Result<()> {
    if ctx.out.exists() {
        process::step(&format!("Removing {}", ctx.display(&ctx.out)));
        bundles::clean_out(ctx)?;
    }
    let mut paths = vec![
        ctx.target.join("kernel"),
        ctx.target.join("userspace"),
        ctx.root.join("kernel/target"),
    ];
    if all {
        paths.push(ctx.target.clone());
        paths.push(ctx.root.join(".cache"));
        paths.extend(patched::SETS.iter().map(|set| ctx.root.join(set.dir)));
    }
    for path in paths {
        if path.exists() {
            process::step(&format!("Removing {}", ctx.display(&path)));
            std::fs::remove_dir_all(&path).context(|| format!("removing {}", path.display()))?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = rustc_wrapper::internal(&argv) {
        return code;
    }
    if let Some(code) = corpus::internal(&argv) {
        return code;
    }
    match dispatch(argv) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ob: error: {err}");
            if let Some(hint) = &err.hint {
                eprintln!("ob: hint: {hint}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Args {
        Args::new("run", list.iter().map(ToString::to_string).collect())
    }

    #[test]
    fn parses_flags_values_and_passthrough() {
        let mut a = args(&["--bios", "--media=cdrom", "--", "-s", "-S"]);
        assert!(a.flag("--bios"));
        assert!(!a.flag("--uefi"));
        assert_eq!(a.value("--media").unwrap().as_deref(), Some("cdrom"));
        assert_eq!(a.take_passthrough(), ["-s", "-S"]);
        a.finish().unwrap();
    }

    #[test]
    fn value_may_be_separate() {
        let mut a = args(&["--timeout", "60"]);
        assert_eq!(a.value("--timeout").unwrap().as_deref(), Some("60"));
        assert!(args(&["--timeout"]).value("--timeout").is_err());
    }

    #[test]
    fn rejects_unknown_arguments() {
        assert!(args(&["--frobnicate"]).finish().is_err());
    }

    #[test]
    fn every_command_has_usage() {
        for (name, _) in COMMANDS {
            assert!(command_usage(name).is_some(), "{name} has no usage text");
        }
    }

    #[test]
    fn test_usage_lists_every_boot_test() {
        let usage = command_usage("test").unwrap();
        let words: Vec<&str> = usage
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|w| !w.is_empty())
            .collect();
        for case in test::CASES {
            assert!(words.contains(&case.name), "`ob help test` does not list {}", case.name);
        }
    }

    #[test]
    fn workspace_versions_match() {
        for (path, manifest) in [
            ("kernel/Cargo.toml", include_str!("../../../kernel/Cargo.toml")),
            ("boot/Cargo.toml", include_str!("../../../boot/Cargo.toml")),
            ("userspace/Cargo.toml", include_str!("../../../userspace/Cargo.toml")),
            (
                "userspace/programs/Cargo.toml",
                include_str!("../../../userspace/programs/Cargo.toml"),
            ),
            (
                "userspace/programs/fuzz/Cargo.toml",
                include_str!("../../../userspace/programs/fuzz/Cargo.toml"),
            ),
        ] {
            let table: toml::Table = manifest.parse().unwrap();
            let version = table["workspace"]["package"]["version"].as_str().unwrap();
            assert_eq!(version, VERSION, "{path} and Cargo.toml disagree on the version");
        }
    }
}
