<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1243. The SDK's test machine is a snapshot of an image that no release can be

- Status: Accepted
- Date: 2026-12-23

## Context

A developer on Linux, macOS or Windows needs a Dukovo to run an app on.
Installing one takes an evening, and a released system is not made for it:
somebody has to create an account and sign in at its screen, its window
server takes no input from a test (ADR 1039), and it starts as slowly as any
computer, each time.

A system without those hindrances is one that anybody who reaches it is
in. It must never be mistaken for a release, by a person, by the installer
or by an update, and nothing of it may find its way into one.

## Decision

- **`dukovo machine start` runs an image of its own in QEMU.** `./ob sdk
  --machine` makes it, an installed system of the same tree, and it is
  fetched as the SDK's package `machine`. QEMU is the computer's own. The
  machine is reached over SSH, at a port of 127.0.0.1, and by nothing else.
- **It reaches the developer's computer at 10.0.2.2.** So does Android's
  emulator, and an app under development talks to a server under
  development that way. That server may listen at 127.0.0.1 alone, and so
  may other programs of the developer's: what runs in the machine is the
  developer's own code, and reaches what that code would reach outside it.
  A stranger's app is tried on a computer, or a machine, of its own.
- **It boots once.** `machine-ready` waits until the desktop has drawn its
  first picture and sshd, bundled and authd answer. `dukovo` then has QEMU
  keep a snapshot of the whole machine, memory and disk, and each later
  start takes that up, in at most 5 seconds with KVM. QEMU can keep none
  with Windows' hypervisor, so there each start is a boot.
- **QEMU's control is a socket in the machine's folder, never a port.** Who
  speaks to it can run programs as the developer, and it asks for no
  password. Windows has such sockets too.
- **`machine-awake SECONDS SEED` brings a machine taken up into the
  present.** It sets the clock and gives the kernel 32 random bytes. The
  kernel has seeded itself by then where the hypervisor has a VM Generation
  ID (ADR 1253); the bytes are for one that has none. A build that is sent
  to a machine that was not used for a minute has the clock set first, as
  the machine's stands still while the developer's computer sleeps. Both
  commands are for `developer`, over SSH.
- **Everything the image has that others do not is in
  `tools/xtask/src/sdk/machine.rs`**, and its programs in
  `userspace/programs/sdk/test-machine`. The tables below list it all.
- **A file marks the system, and its version ends in `-dev`.**
  `/system/resources/test-machine` is the mark. A release list that has the
  file or such a version does not parse, so that the installer, the updater,
  Rescue and the repository's tools all refuse it, and `sysupdate stage`
  refuses to run on such a machine. An SDK's newer machine comes with the
  newer SDK.
- **A release is checked to have none of it.** Three checks hold that: the
  unit tests of `ob`, against the lists of what a release has; windowd's, for
  the test input (ADR 1039); and the boot test `sdk-machine`, which looks for
  each thing on a release's system and on the test machine, and has to find
  none on the one and all on the other.

### What the image has and no release does

| What | Where | Why |
| --- | --- | --- |
| The mark | `resources/test-machine` | Tells every program which system this is |
| windowd with the feature `test-input` | `commands/windowd` | Tests drive the desktop as a person does |
| The driver | `commands/dukui-driver` | Uses that input |
| The machine's own program and its two commands | `commands/test-machine`, `machine-ready`, `machine-awake` | See above |
| Its service | `resources/default-settings/spark/services/test-machine.toml` | Puts the key in place, signs `developer` in, sets the clock as root |
| The wallpaper, with the line "Test machine, SDK 1.0. Do not keep anything here." | `resources/wallpapers/test-machine.svg` | Nobody takes the window for a computer of their own |
| The person `developer`, an administrator whose password is empty and who elevates without typing it | the accounts, and a home | Nobody has to be asked anything |

Paths are below `/system`. The key that lets `dukovo` in comes on a virtio
disk with the serial number `dukovo-setup`, made for each machine, whose
first line test-machine writes into `developer`'s `authorized_keys`. sshd
waits for that. It takes keys alone, from `developer` alone, so that the
empty password opens nothing but the machine's own screen.

### What its settings say

All of it is in `/system/settings`, where an administrator's own choices
are; no file of a release is changed.

- sessiond and the graphical console are on, as on a desktop's install, and
  sshd is.
- The screen never turns off, the machine never sleeps, and the session
  never locks by itself: nobody touches it while tests run.
- The wallpaper is named in `desktop.json`, and stretched to the screen, so
  that its line stays at the top of a window of any shape.
- Problem reports have no server to go to, so that crashes stay on it.
- Ten services are off, as the next part says.

### What a jump of days does

A machine taken up today from last week's snapshot finds that a week has
passed in a moment. What falls due by the clock starts then, while a
developer waits.

| What | What the jump does | So it is |
| --- | --- | --- |
| `dukovo-check`, `dukovo-canary-report`, `logturn`, `website-count` | timerd starts each once, as their time has passed | off: none has work on such a machine |
| `snap`, `updated` | a snapshot of the disk and a look at the update server fall due | off: `dukovo machine reset` is the way back, and the machine is not updated |
| `metricsd` | readings days apart foretell a full disk | off |
| `timed` | its exchange with a time server ends in an error, and it could set the clock against `machine-awake` | off |
| `admind` | nothing; but its console would let `developer` in with no password | off |
| `serial-console` | nothing; but `dukovo` keeps the port's text as the machine's log | off |
| `timerd` | runs what fell due once, and a person's own crontab the same way | on: apps may use it |
| `netd` | nothing: a lease runs by the monotonic clock, which stands still with the machine, and QEMU gives the same address again | on |
| `resolved` | nothing: its answers age by the monotonic clock | on |
| The idle and lock timers | nothing: they count from the last input by the monotonic clock, and are off besides | off |
| `certd` | makes the machine's certificate again if it runs out within 30 days | on |
| `backup`, `diskhealth` | look at the next hour or ten minutes, and find no destination and no health record | on |

No connection is open at the snapshot: `dukovo` closes its own first, and
no service of the machine holds one.

### What it leaves out

The disk has 16 GiB and takes as much of the developer's as is written to
it. Packed, it is held to 450 MiB, and `ob sdk --machine` prints the size
and fails above that. `LEFT_OUT` names what of a release's system it goes
without, with a reason a line: the boot tests' programs and data, the
installer, and the network and server tools ipmitool, iperf3, mtr and
tcpdump. A path in the list that no release has fails the build. It has no
copy of Rescue either: a machine that does not start is made anew.

## Alternatives

- **A release's image, set up by `dukovo` over the serial port.** It would
  need a way in without a password at a time when nobody has an account, in
  every release, and the test input too.
- **A switch in every image**, a kernel argument or a file on a disk that
  makes a system a test machine. Whoever gives a virtual machine its disks
  could then open any Dukovo. ADR 1039 refuses the same for the test input.
- **A snapshot in the package.** It is of one version of QEMU and one kind
  of processor, and holds the machine's memory besides its disk, which a
  developer would fetch. The first start makes one that fits the computer.
- **Suspending to disk inside the machine.** Taking it up boots the
  firmware and a kernel first, which leaves little of the 5 seconds.
- **Answering at 127.0.0.1 with a password everybody knows.** Any program on
  the developer's computer, another person's among them, could sign in. The
  key is readable by its owner alone.

## Consequences

- What is written on the machine after the snapshot is gone when it is
  started again, and `dukovo` sends the app's files anew.
- The image is built from the release's own programs with one more build of
  windowd, so that a test on it says little of a windowd without the test
  input. The boot tests of releases do that.
- A service with a timer that a release gains runs on the test machine as
  soon as a jump makes it due. Its author decides whether it is one for
  `OFF`.
- The tables here and the code say the same, and are changed together.
- The machine cannot run where QEMU has no x86-64 processor to lend and
  emulates one: on a Mac with an Apple processor a first start takes many
  minutes, and `dukovo` gives it that time.
