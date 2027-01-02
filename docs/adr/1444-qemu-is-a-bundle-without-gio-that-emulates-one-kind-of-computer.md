<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1444. QEMU is a bundle without GIO that emulates one kind of computer

- Status: Accepted
- Date: 2027-01-01

## Context

`ob run` starts Dukovo in QEMU and `ob test boot` tests it there. To
develop Dukovo on Dukovo (ADR 1440) both have to work on a Dukovo
machine, so QEMU has to run on Dukovo, with OVMF, the UEFI firmware that
the emulated computers start with.

QEMU 11.2 can emulate some thirty processors. It needs GLib, whose input
and output library (GIO) starts processes, watches files and talks to
D-Bus in ways that are written for each system. Dukovo has no KVM, and a
program makes machine code only with a right to (ADR 1443).

## Decision

- **QEMU is a bundle of the catalog, `org.qemu.qemu`,** with
  `qemu-system-x86_64` and `qemu-img`, and is not in the image.
- **It emulates x86-64 computers only**, with the disks, network cards,
  sound and displays QEMU has for them. What the tests start on other
  processors stays on Linux.
- **It runs the computer with TCG**, which translates its code. The
  bundle asks for `memory.jit`.
- **GLib, PCRE2 and libslirp are built inside it**, as sources of its
  port (`[[extra]]`): no other port uses them. **GIO is left out** (patch
  0002), as QEMU for x86-64 uses it only for D-Bus displays.
- **A screen is seen over VNC or not at all.** The tests read it through
  QEMU's monitor.
- **Its firmware comes with it**, as QEMU's own release has it built: the
  BIOS, the network cards' and displays' ROMs, and EDK II's OVMF. The
  file OVMF keeps its settings in is written empty by the port's own
  script, in the layout and size that `ob` expects, as Debian's
  `OVMF_VARS_4M.fd` is, byte for byte.

## Alternatives

- **GLib as a port of its own, whole.** GTK programs would need it, and
  then it is worth the work of a Radix backend in GIO. QEMU does not.
- **An emulator of our own, or a smaller one** in Rust or C. The tests
  depend on QEMU's devices, its monitor and its faults on purpose
  (`blkdebug`).
- **KVM's interface in Radix.** It makes tests many times faster, and is
  a hypervisor in the kernel: work of its own, with its own design.

## Consequences

- Dukovo starts in QEMU on Dukovo, at TCG's speed: a boot test takes
  several times as long as with KVM. CI and the lab stay on Linux.
- A window of QEMU's own waits for a DukUI or Wayland display in QEMU.
- GLib, PCRE2 and libslirp are asked about by the daily scan as every
  other source is (ADR 0537).
