<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1253. Random numbers are seeded anew when a virtual machine is taken up from a snapshot

- Status: Accepted
- Date: 2026-12-23

## Context

The kernel's random number generator is seeded once, at boot (ADR 0022).
A virtual machine that is taken up from a snapshot has the keys it had
when the snapshot was made. The SDK's test machine is taken up from the
same snapshot at every start, and two of them may run at once (ADR 1243):
each would make the same keys for its connections, the same temporary
names and the same tokens. Cloud hosts do the same with machines they
start from a warm image.

Hosts have one agreed way to tell a machine that this happened, the VM
Generation ID: an ACPI device whose `ADDR` names 16 bytes of the machine's
memory, where the host writes another number before the machine runs
again. QEMU, Hyper-V and others have it, and Linux and Windows read it.

## Decision

- **The generator compares the number each time before it makes numbers.**
  It is a read of ordinary memory and a comparison, on the path of every
  request: the kernel's own, and each CPU's for programs. A machine
  without the device pays one branch.
- **A number that differs seeds the main generator**, with the number, the
  CPU's random instructions and its clock, mixed into the key it had. The
  generators of the CPUs take new keys as after any seeding, and give out
  nothing of what they had made before.
- **The address is checked before it is read for good.** All 16 bytes have
  to lie in one range of the memory map that the firmware keeps for itself
  (reserved, or ACPI's), and start at a multiple of eight. The kernel hands
  none of that memory out, so a firmware that names a wrong place cannot
  make it read what a program put there. A machine whose device is not
  usable says so in the log and boots.
- **What a program writes to `/devices/random` and `/devices/urandom` is
  mixed in**, as on Linux, where it was accepted and dropped. Whatever
  takes up a machine of a host without the device can then give it a seed.
  It counts as no source, and the old key is part of the new one, so it
  needs no privilege.

## Alternatives

- **The device's notification.** The host also raises an interrupt. It
  arrives after the CPUs run, so numbers made until then would be the
  snapshot's, and Linux's driver, which works this way, documents that
  window. The comparison has none.
- **A seeding every few seconds, or every so many bytes.** It bounds how
  long two machines give the same numbers and does not end it.
- **`RDRAND` in every request.** Not every host offers it to its machines,
  and it costs hundreds of cycles where the comparison costs a few.
- **A page that programs read themselves**, as Linux's vDSO has for
  generators kept in programs. The libraries here ask the kernel for each
  request, so no program needs one.

## Consequences

- Two machines from one snapshot share what was drawn before it: host
  keys, the places of running programs, a program's own generator. The
  test machine makes its host key at its first start, and only the
  developer's own computer reaches it.
- A request under way at the moment of the snapshot can give the same
  number in each machine. A program that must not, as one that makes a
  key, does not run while the test machine's snapshot is made.
- `radix-random` holds one more static cell and the last number, and its
  state is one struct, so the tests make generators of their own.
