<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Building Dukovo with ob

One command, `./ob`, builds everything: the kernel, the boot image, the
documentation and the tests. It needs no root access. This chapter walks
through a first build; `ob(1)` documents every option.

## What you need

- An x86-64 computer running Linux. On macOS or Windows, or on a Linux
  distribution `ob` does not know, use the build container (see
  [Building in a container](#building-in-a-container)).
- About 10 GB of free disk space, most of it build output in `target/`.
- An internet connection for the first build, to download the Rust
  toolchain, crates and the sources of the ported software (the C
  library, Lua and the rest, ADR 0069).

## First build

Get the source and let `ob` set up the Rust toolchain:

```sh
git clone https://github.com/dukovo-os/dukovo
cd dukovo
./ob setup
```

`./ob setup` installs the nightly Rust toolchain pinned in
`rust-toolchain.toml` through rustup, with the Rust sources the kernel
build needs and the AArch64 target the lint step checks against, then runs
`./ob doctor`, which checks every other tool, and `./ob crates`, which
fetches the crates from crates.io that the kernel and the programs build
with patches of their own and patches them into `kernel/patched/` and
`userspace/programs/patched/`. If rustup itself is missing, `ob` says so; install it from your distribution (`rustup`
package) or from <https://rustup.rs>.

When something is missing, `./ob doctor` prints the command that installs
it for your distribution, for example on Ubuntu:

```text
Checking the build host for Dukovo 1.0.0-alpha.2

  ok       rustup          rustup 1.28.2
  ok       Rust toolchain  nightly-2026-10-15
  ok       Rust sources    rust-src
  ok       AArch64 target  aarch64-unknown-none
  MISSING  QEMU            runs and tests the image
  MISSING  xorriso         writes the ISO 9660 part of the image
  ...

On Debian or Ubuntu, install the missing packages with:
  sudo apt install qemu-system-x86 xorriso
```

Run the command, then `./ob doctor` again until everything is `ok`. A
`note` is not an error. Without KVM, QEMU still works, only more slowly;
to use KVM, add yourself to the `kvm` group (`sudo usermod -aG kvm $USER`)
and log in again. GDB is only needed for `./ob run --gdb`.

The packages `ob` needs on each distribution are:

| Distribution | Install command |
| --- | --- |
| Debian, Ubuntu, Linux Mint | `sudo apt install build-essential rustup qemu-system-x86 ovmf flex gawk musl-tools xorriso mtools dosfstools exfatprogs gdisk fdisk sleuthkit btrfs-progs e2fsprogs ntfs-3g dislocker libbde-utils cryptsetup-bin swtpm udftools udfclient genisoimage scdoc mandoc clang-20 lld-20 llvm-20 libclang-rt-20-dev meson ninja-build cmake pkgconf autoconf bison zlib1g-dev libssl-dev libffi-dev libbz2-dev liblzma-dev libpixman-1-dev libxkbcommon-dev xkb-data git`, then `cargo install mdbook --version 0.4.52 --locked` |
| Fedora | `sudo dnf install gcc rustup qemu-system-x86 edk2-ovmf flex gawk musl-gcc xorriso mtools dosfstools exfatprogs gdisk sleuthkit btrfs-progs e2fsprogs ntfsprogs dislocker cryptsetup swtpm udftools genisoimage scdoc mandoc mdbook clang compiler-rt lld llvm meson ninja-build cmake pkgconf-pkg-config autoconf bison zlib-devel openssl-devel libffi-devel bzip2-devel xz-devel pixman-devel libxkbcommon-devel xkeyboard-config git patch` |
| Arch Linux | `sudo pacman -S --needed base-devel rustup qemu-system-x86 edk2-ovmf flex gawk musl libisoburn mtools dosfstools exfatprogs gptfdisk sleuthkit btrfs-progs e2fsprogs ntfs-3g cryptsetup swtpm udftools scdoc mandoc mdbook clang compiler-rt lld llvm meson ninja cmake pkgconf autoconf bison zlib openssl libffi bzip2 xz pixman libxkbcommon xkeyboard-config git` |

dislocker and libbde, which only the BitLocker tests use, are in the AUR
on Arch Linux, and libbde is not packaged for Fedora: build it from
[its source](https://github.com/libyal/libbde) there.

The C compiler (`build-essential`, `gcc` or `base-devel`) is there because
Rust uses it as the linker for `ob` itself and for mdBook; the kernel links
with `rust-lld`. Clang 20 or later, LLD, LLVM's tools, compiler-rt, Meson
and Ninja build the C library and the other ported software for Dukovo,
through wrappers `ob` writes (ADR 0069); Ubuntu 24.04 and Linux Mint 22
have Clang 20 in their updates. They build GRUB and memtest86+ too.

btrfs-progs makes the filesystems Radix's Btrfs tests read. Ubuntu 24.04
and Linux Mint 22 have version 6.6, which lacks options the tests use, so
`./ob test` fetches Ubuntu 26.04's package (6.17.1), checks its SHA-256 and
unpacks it into `.cache/btrfs-progs/` without installing it. Fedora and
Arch Linux have a recent enough version. `./ob image` does not use it: it
makes the image's Dukovo root with the kernel's own Btrfs crate, as
Dukovo's mkfs-btrfs does (ADR 0304).

udftools, UDFclient and genisoimage make and fill the UDF volumes Radix's
UDF tests read. Fedora and Arch Linux have no UDFclient package: build it
from <https://www.13thmonkey.org/udfclient/>, or test in the container.

zlib, OpenSSL, libffi, bzip2 and liblzma are for a Python that `ob` builds
on the host first, and then builds Dukovo's Python and its packages with
(ADR 0915).

pixman, libxkbcommon and xkeyboard-config are what windowd's unit tests
link and read on the host. Only `./ob test unit` needs them, so
`./ob doctor` shows them as a note when they are absent, and the image
builds and boots without them.

The Go toolchain, which builds programs in Go for Radix, is built from
source by `./ob ports` (the `go` port), and only a release of Go builds Go.
`ob` downloads Go's own toolchain module for the release the port pins (about
75 MB), checks its size and SHA-256, and unpacks it once into
`target/ports/sources/`. To build without the download, set
`GOROOT_BOOTSTRAP` to the tree of a Go 1.24.6 or later that you have, such
as a distribution's `golang` package (`go env GOROOT` prints it): `ob` checks
its version and uses it.

Debian 12 and Ubuntu 22.04 (Linux Mint 21) have no `rustup` package and
no Clang 20: install rustup from <https://rustup.rs> and Clang 20 from
LLVM's packages at <https://apt.llvm.org>, or build in the container.

## Building on Dukovo itself

Dukovo builds Dukovo. What `ob` needs there are bundles of the
[catalog](build-tools.md), the [compilers](compilers.md) and QEMU among
them, and `./ob doctor` prints the command for each that is missing:

```
$ git clone https://github.com/dukovo-os/dukovo.git
$ cd dukovo
$ ./ob doctor
$ ./ob image
$ ./ob run
```

`ob` itself is built first, which takes a few minutes: some of the crates
it is made of do not know Dukovo, and it fetches those and changes them.
The Rust of the catalog is the one the newest Dukovo is built with. A
tree from before or after a change of Rust's version needs the bundle of
that time, and `./ob doctor` says so.

Give the machine 8 GB of memory or more, 16 GB for `./ob test unit`, and
40 GB of free disk space. `ob` runs one Rust compiler for every 4 GB at
once, and no more than there are processors; `CARGO_BUILD_JOBS` in the
environment sets another number. Sign in to work: what QEMU needs to run
another computer, memory it may write machine code to, comes with a
session, and the first start of QEMU asks for it.

Three things differ from Linux. Dukovo has no KVM, so `./ob run` and
`./ob test boot` emulate the computer's processor, which takes many times
as long. QEMU opens no window, so `./ob run` shows the serial console in
your terminal. And the tests that compare Dukovo with Linux, or have Linux's
programs make and check disks, need a Linux machine: `./ob test unit` names
those it leaves out, and `./ob doctor` lists the programs as notes. CI runs
them all for a change you send.

The boot test `self-build` does all of this by itself: on Linux, `./ob test
boot --case self-build` starts a Dukovo machine, installs the bundles there,
builds this tree's last commit into an image, starts a Dukovo built on
Dukovo and runs the unit tests there. It needs the compilers' bundles
(`./ob ports --compilers`), 16 GB of memory for the machine and the
internet, and takes hours, so it runs only when it is named.

## Booting Dukovo in QEMU

```sh
./ob run
```

This builds the kernel and the boot image, then starts QEMU with four CPUs.
The guest's serial port is your terminal, and the QEMU window shows the
screen: you see the boot menu, then the kernel's log, which reports what it
found and ends like this:

```text
[    0.000000] Radix 1.0.0-alpha.2 (Dukovo Server 1.0.0-alpha.2)
[    0.000000] Boot loader: Dukovo boot manager 1.0.0-alpha.2
[    0.000000] Firmware: UEFI
[    0.000000] Command line:
[    0.000000] Memory: 1017 MiB usable in 7 regions; memory map:
...
[    0.000000] Random: ChaCha20 seeded before KASLR from RDSEED, RDRAND and timing jitter (4096 samples, 14 stuck)
[    0.000000] KASLR: kernel moved by 0x33200000 (one of 505 places, 12304 addresses patched); direct map one of 65533 places, mapping window one of 32257
[    0.000000] Layout: kernel at 0xffffffffb3300000, direct map at 0xffffba4080000000, mapping window at 0xffffc8e500000000
[    0.000000] Paging: W^X holds: none of 1025 MiB of kernel mappings is writable and executable
...
[    0.254500] Time: TSC at 2807.603 MHz (measured against the HPET); APIC timer input 1004.640 MHz; tick 100 Hz
[    0.284715] Time: the real-time clock says 2026-10-22 04:25:30 (taken as UTC)
[    0.319111] Memory: 1006 MiB free of 1006 MiB in the frame allocator's zones:
[    0.351867]   node 0 DMA32  0x000000100000-0x00003fedbfff  1006 MiB managed,  1006 MiB free,   4 MiB reserve
[    0.383220] Scheduler: EEVDF fair class (3 ms slices) and FIFO and round-robin real-time classes; timer APIC one-shot, idle with HLT; extended state XSAVEOPT on every switch: x87, SSE, AVX, PKRU; 2696-byte areas
[    0.419834] Lock checker: off (the lockdep flag turns it on)
[    0.445393] Capabilities: ready; 32 object kinds, 15 rights, spaces of up to 65536 slots, derivations up to 64 deep
[    0.469304] User mode: SYSCALL/SYSRET entry, user half 0x10000-0x7ffffffff000; SMEP on, SMAP on (lifted for user copies only)
[    0.494239] Files: the root is a tmpfs; Spark mounts the rest
...
[    0.613107] CPUs: 4 of 4 online:
[    0.634020]   cpu0: APIC ID 0, boot CPU, online
[    0.655178]   cpu1: APIC ID 1, online
[    0.676009]   cpu2: APIC ID 2, online
[    0.696883]   cpu3: APIC ID 3, online
[    0.720307] Scheduler: 4 CPUs run threads, on 1 NUMA node
[    0.745062] PCI: 0000:00:00.0 8086:29c0 class 060000: host bridge
...
[    0.964452] PCI: 0000:00:1f.3 8086:2930 class 0c0500: SMBus controller
[    0.985756] PCI: 6 functions on 1 segment; 0 virtio disks
[    1.006700] Timer: all 4 CPUs take timer interrupts at 100 Hz (cpu0 27, cpu1 44, cpu2 42, cpu3 41)
[    1.028489] IPI: all 3 other CPUs answered a ping (xAPIC)
[    1.049978] Boot complete.
[    0.866770] Init: the boot archive is 91956 KiB with 1073 entries; starting /system/commands/spark
[    1.583622] Init: /system/commands/spark is process 1
...
[    1.945004] cpu1: spark[1]: spark: built the hierarchy of 9 directories and mounted 10 filesystems
[    1.994464] cpu1: spark[1]: spark: added 7 default settings to /system/settings
[    2.025364] cpu1: spark[1]: spark: listening at /system/live/spark/control
[    2.059082] cpu1: spark[1]: spark: 4 services in /system/settings/spark/services, 4 enabled
[    2.124318] cpu1: spark[1]: spark: started logd (/system/commands/logd) as process 12
[    2.162156] cpu1: spark[1]: spark: started consoled (/system/commands/consoled) as process 13
[    2.166020] cpu1: spark[1]: spark: started volumed (/system/commands/volumed) as process 14
[    2.171904] cpu1: spark[1]: spark: started diskhealth (/system/commands/diskhealth) as process 15
[    2.207236] Framebuffer: a program took the screen; the log stays off it
```

After `Boot complete.` the kernel starts Spark, the first program, which
builds the directory hierarchy, mounts any FAT disks QEMU has at
`/volumes` (see [Files, the directory hierarchy and /volumes](files.md))
and starts the services. The first is `logd`, which keeps the system's
log (see [Logs, monitoring and troubleshooting](logs.md)); then
`consoled` takes the screen from the kernel's log and shows a shell on
it: the
[Nukesh guide](nukesh.md) goes on from there. `dukovo-boot(7)` and
`spark(8)` explain each step. Press **Ctrl-A** then **X** to quit QEMU,
or type `poweroff` in the shell. Useful variations:

| Command | Effect |
| --- | --- |
| `./ob run --bios` | Boot as a legacy BIOS machine instead of UEFI |
| `./ob run --media cdrom` | Attach the image as a CD-ROM instead of a USB stick (`disk` for a hard disk) |
| `./ob run --headless` | No QEMU window, serial console only |
| `./ob run --no-net` | No network card (by default the guest gets one on QEMU's user network, with SSH on localhost port 2222) |
| `./ob run --debug` | Use a kernel with its assertions, overflow checks and lock checker on |
| `./ob run --cmdline kdb` | Pass kernel flags, here to start the kernel debugger after boot |
| `./ob run --gdb` | Wait for GDB; see [Debugging the kernel](debugging.md) |
| `./ob run -- -d int` | Pass extra arguments to QEMU, here to log interrupts |

The kernel flags are listed in `dukovo-boot(7)`. If the kernel panics,
the report fills the screen; press a key and QEMU boots again, showing the
end of the crashed boot. [Debugging the kernel](debugging.md) explains
what to do with it.

## Running the tests

```sh
./ob test
```

This runs the unit tests on your machine, then the boot tests: QEMU boots
a test image thirty-three times, each with a purpose. Four normal boots, under
UEFI and BIOS and from a USB stick and a CD-ROM, check the memory map, the
CPU list and that all four CPUs take timer interrupts. Others check the
boot log on the screen, the panic report after a deliberate page fault,
the crash log across a restart, every `kdb` command, microcode loading,
the memory manager, the scheduler, capabilities, IPC, Spark and its
services, the consoles and the shell on them, disks and files, and the
POSIX layer: the `posix` boot test runs C programs on the
C library, mlibc's, Lua's, libuv's and libgit2's own test suites,
libc-test, a test of the tree-sitter library, a Rust program on the
standard library and the ported utilities, `ls`, `sort`, `find`, `xargs`
and the rest (radix-posix(7)). The tests read the screen by
comparing QEMU screenshots with the kernel's own font, so what you would
see on a laptop is tested too.

Serial logs and screenshots are kept in `out/test/`, and a boot test that
fails while its machine runs leaves what the screen showed then in
`out/test/NAME-failed.ppm`. `./ob test unit` and
`./ob test boot` run one half, and `./ob test boot --case kdb` runs one
boot test; `./ob help test` lists them. Without KVM the boot tests take a
few minutes.

Before sending a change, also run `./ob lint` and `./ob docs --check`; CI
runs all three. `./ob lint` also checks that the kernel builds for RISC-V,
against placeholders of its hardware layer, and `./ob test riscv` boots a
small RISC-V program on QEMU's `virt` machine (it needs QEMU's RISC-V
emulator, the `qemu-system-misc` package), so that nothing x86-only slips
into the kernel's common code; CI runs that too.

`./ob test go-suite` runs Go's own tests of its standard library on
Dukovo, with the `go` command of the Go bundle, in a machine larger than
the boot tests': about 10 minutes with KVM. `./ob test` leaves it out, and
CI runs it for changes to Go (ADR 0358); its log is
`out/test/go-suite.log`.

Tests that pull cables, cut power or need real machines are the Dukovo
Lab's: `./ob lab run --all` runs them on QEMU (see [Lab tests](lab.md)).

### Power cuts of an update

An update must leave the old system or the new one when the power goes at
any instant, never a mix (ADR 0536). `./ob test replay` checks it from QEMU's
write log: it boots a machine that stages an update, restarts into it and
lets it prove itself, with the boot disk behind QEMU's `blklogwrites`
driver, which logs every write and flush the disk gets. It then rebuilds the
disk as a power cut at each flush of that log would have left it, and as a
cut between two flushes would, when the disk kept only some of the writes
since the last one, and boots each. Each must start slot A or slot B, say
which it runs in `sysupdate status`, read back against its signed list in
`sysupdate verify`, and, on slot A, stage the update again.

```sh
./ob test replay --points 16
./ob test replay --case update-power-replay-bios --points all --part 3/8
```

`--points` takes a number of cuts, drawn by the seed that the run prints
and `--seed` sets, among them the first and the last flush, or `all`;
`--part 3/8` takes the third of eight shares of them. `--case` chooses
the firmware type, `update-power-replay` for UEFI or
`update-power-replay-bios`.

A cut that fails keeps its disk, its serial log, the log and the marks in
`out/test/replay/`, and the run prints the command that boots it again,
from the log, without recording:

```sh
./ob test replay --case update-power-replay --log out/test/replay/update-power-replay.log --point 12 --seed 4711
```

`--point` is the cut's number, which is the same whatever `--points` and
`--part` chose. The boot test `update-first-start-kills` resets an update's
first start at random times instead (`OB_TEST_KILLS` says how many, and
`OB_TEST_SEED` repeats the times). CI runs both each night, and in full
for a release candidate, with `./ob test matrix --list`'s jobs
(`.github/workflows/update-matrix.yml`).

## Building the boot image

```sh
./ob image
```

The result is `out/dukovo-1.0.0-alpha.2-x86_64.img`, the install stick, a hybrid
image that boots on UEFI and BIOS machines into the live system and
carries the signed release the installer installs. `./ob image --iso`
writes the live system as an `.iso` for virtual machines, and
`./ob image --installed` an installed system's disk.
[Creating USB install media](usb-media.md) shows how to write it to a stick.

Two builds of one commit make the same files and give a disk the same
identifiers: its GPT's GUIDs, its filesystems' UUIDs and the serial of its
EFI system partition are made from the version, the time of the commit
(`SOURCE_DATE_EPOCH`), the kind of image and what the identifier is for,
not from chance (ADR 0535). Two sticks written from one image therefore
carry the same ones; `rdisk`'s `u` command gives a partition another
GUID. A system the installer installs gets identifiers of its own, drawn
from the system's random numbers. `./ob release build` builds the release
as an image holds it and prints a hash that two builds of one commit
share; the maintainers' handbook chapter on the release train says how
CI uses it.

## Making the SDK

```sh
./ob sdk
./ob sdk --machine
./ob sdk --local out/sdk-mirror
```

The first makes the packages of the SDK ([The SDK](sdk.md)) from what the
tree builds, building the ports first where they are not built: the
standard library and the C library, the crates that are changed for Dukovo
and DukUI go into `out/sdk/<number>/`, with the icons, fonts, manual
pages and developer pages beside them. The second makes the disk of the
test machine that `dukovo run` starts, an installed system of the tree,
and needs `qemu-img`. The third lists what the other two made in an index in
`out/sdk-mirror/`, signed with keys made for that folder, and prints the
two variables, `DUKOVO_SDK_MIRROR` and `DUKOVO_SDK_ROOT`, with which
`dukovo` takes the packages from there. After a change to the tree, run
the one the change is in again, and then the third. `--index` signs the
index of a release (ob(1)).

`dukovo` itself is a program of the tree, built for your own computer. In
the checkout, after `./ob sdk`:

```sh
cargo build --release -p dukovo \
  --manifest-path userspace/programs/Cargo.toml \
  --config "resolver.lockfile-path='$PWD/userspace/programs/host/Cargo.lock'" \
  --target-dir target/programs-host
```

It is then `target/programs-host/release/dukovo`, one file to put in a
folder of your `PATH`. With it and the two variables you write and run an
app in any folder, with no more of the tree.

`dukovo preview` opens a window of its own program. Add `-p dukovo-preview`
to the line above and put it beside `dukovo`. In a release of the SDK
`dukovo` fetches it from the index when it is first opened.

The workflow `sdk-release.yml` makes all of a release in one run, for every
system, and tries it by writing an app with it. It publishes nothing: a
person signs the index of what it made and uploads it. `./ob sdk --action
FOLDER` lays out the GitHub Action of that release.

The index is good for a month. After that `dukovo` takes it for an old one
that somebody holds back, and fetches no SDK on any computer or in any job.
So whoever signs the releases signs it again every three weeks, and when a
release is late:

```sh
gh release download index --repo dukovo-os/sdk --clobber \
  --dir out/sdk/repository/index
./ob sdk --index --renew --keys FOLDER --serial NUMBER
```

The command prints the line that uploads the index. The first line fetches
the one that is out, which `./ob sdk --index` goes on from for a release
too.

## Configuration

`dukovo.toml` at the top of the repository holds the choices a builder
makes: the build profile, the boot menu's timeout, kernel flags, microcode
to add to the image, and the virtual machine `./ob run` starts. Each key
is described in `dukovo.toml(5)`. Command-line options override the file
for one command.

## Building in a container

Put `--container` before any command to run it inside the pinned build
container, which has every tool at the version CI uses:

```sh
./ob --container test
./ob --container image
```

`ob` uses Podman if it is installed, otherwise Docker. The first run builds
the container image from `tools/container/Containerfile`, which takes a few
minutes. Output still lands in `out/` in your checkout. On macOS and Windows
this works through Podman Desktop or Docker Desktop.

## Documentation

```sh
./ob docs
man -l out/docs/man/man1/ob.1
```

`./ob docs` compiles the man pages into `out/docs/man/` and this handbook
into `out/docs/handbook/` (open `index.html` in a browser).

## When something goes wrong

- Every error starts with `ob: error:`, and most are followed by an
  `ob: hint:` line saying what to do.
- `./ob --verbose <command>` prints each external command before it runs, so
  you can run it by hand.
- `./ob clean` removes build output; `./ob clean --all` also removes the
  build tool and caches, for a completely fresh build.
- If the build tool itself fails to compile after updating the source, run
  `./ob setup` in case the pinned toolchain changed.
