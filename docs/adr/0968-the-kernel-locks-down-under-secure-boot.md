<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0968. The kernel locks down under Secure Boot

- Status: Accepted
- Date: 2026-12-04

## Context

Under Secure Boot the firmware starts only programs whose signature it
trusts: Dukovo's boot manager, its startup images and the memory test
(ADR 0966). The startup image names its kernel and modules by SHA-256
(ADR 0961), so the chain holds up to the kernel's first instruction. It
is worth little if the kernel can then be changed by a flag on its
command line or a program running as root. A flag can start a debugger
that reads the kernel's memory, put the kernel at a fixed address, turn
off DMA protection, or turn off the CPU flaw protections. Once root can
change the running kernel, root can hide anything from the next start's
checks.

Linux answers this with lockdown. Under Secure Boot its *integrity*
level keeps root from changing the running kernel: no module that is
not signed, no `/dev/mem`, no kexec of an image that is not signed, no
ACPI table from a file, no debugger that writes memory. Radix has no
modules, no `/dev/mem` and no kexec, and its kernel debugger writes no
memory. What it does have is a command line with flags of that kind,
user-space drivers that reach a card's memory, and the firmware's
variables, which the platform capability writes.

The kernel needs to know whether Secure Boot is on before it reads its
first flag, and it needs to learn that from something an attacker with
root cannot change.

This record amends ADR 0313: the firmware variables the kernel writes
gain Secure Boot's keys, as signed writes only.

## Decision

### How the kernel knows

The startup stub reads the firmware's `SecureBoot`, `SetupMode` and
`DeployedMode` before boot services end. It hands the kernel what it
found in a Multiboot2 tag of Dukovo's own, type `0x4B55_4400` ("DUK"
and a zero byte, far from Multiboot2's numbers), 16 bytes:

| Bytes | Field |
| --- | --- |
| 0-3 | type |
| 4-7 | size, 16 |
| 8-11 | flags: bit 0 Secure Boot on, bit 1 setup mode, bit 2 deployed mode, bit 3 read failed |
| 12-15 | reserved, 0 |

The tag comes from code the firmware checked, written to memory that no
disk reaches, so no file or flag can forge it. A stub that cannot read
`SecureBoot` sets "read failed", and the kernel takes that as on: a
firmware fault cannot leave the kernel open. GRUB writes no such tag.

`radix_hal::lockdown` holds the kernel's level: off, or *integrity*.
It is raised, never lowered, with the reason it was raised for. The
x86-64 entry raises it from the tag before it reads the command line,
and so does KASLR's choice of place, which reads `nokaslr` before the
image moves. The level is stored as a number, not a pointer, because
that first raise runs before the image moves and an address taken then
would point at the image's old place. Once the firmware's runtime
services work, the kernel reads `SecureBoot` itself. If the firmware
says on where the boot loader said nothing, the kernel locks down then
and warns that the flags it read before were taken without lockdown. If
the stub said on and the firmware now says off, lockdown stays on.

The log says `Lockdown: on (integrity): Secure Boot is on`, and the
kernel's description says `Secure Boot: on`, with the firmware's mode.
`/kernel/security/lockdown` reads `none [integrity]` or `[none]
integrity`, as Linux's file does, without Linux's *confidentiality*
level.

### Flags

Every kernel flag (`radix_hal::cmdline::FLAGS`) says what lockdown does
with it: `Allowed`, `Refused` in any form, or `RefusedValues` for the
values that turn a protection off. A flag cannot be added without that
choice, and a test holds the list to this table:

| Refused under lockdown | Why |
| --- | --- |
| `kdb` | a console that reads any of the kernel's memory |
| `nokaslr`, `norandmaps` | address randomization |
| `iommu=off` | DMA protection |
| `mitigations=off`, `nospectre_v1`, `spectre_v2=off`, `nospectre_v2`, `spectre_v2_user=off`, `spec_store_bypass_disable=off`, `nospec_store_bypass_disable`, `retbleed=off`, `spec_rstack_overflow=off`, `indirect_target_selection=off`, `pti=off`, `nopti`, `mds=off`, `tsx_async_abort=off`, `mmio_stale_data=off`, `reg_file_data_sampling=off`, `tsa=off`, `srbds=off`, `gather_data_sampling=off`, `tsx=on` | the CPU flaw protections; a stronger value of the same flag stays allowed |
| `selftest`, `init-after-selftest`, `fuzz-seed`, `qemu-exit`, `test-hang`, `init` | tests and development; `init` names what runs as process 1 |

A second test walks the CPU flaw flags and checks that every value that
turns a protection off is refused, and that `nosmt` is not.

Every accessor of `CommandLine` passes over a refused flag. The words
after a lone `--` are the first program's and are not read as flags.
`/kernel/cmdline` leaves the refused flags out, because Spark and other
programs read their flags there (`test-hang` is Spark's). The log names
each one: `Lockdown: ignored the flag iommu=off: it weakens the kernel
under Secure Boot`. dukovo-boot(7) marks each refused flag, and `ob
docs --check` holds the page to the list.

Allowed: everything else. That includes `dbc` (a console; `kdb` is what
reads memory through it), `trace` (it records what the kernel chose to
record), crash dumps and crash records (they write the kernel's state
out and change nothing in it), and the words for Spark and the other
programs that come from the boot manager's entry. The boot manager's
editor is already shut under Secure Boot (ADR 0960), and it stays shut
when the boot manager cannot read `SecureBoot`.

### Firmware variables

The platform capability writes the boot manager's variables as before
(ADR 0313). It also writes Secure Boot's keys, `PK` and `KEK` of the
global vendor and `db` and `dbx` of the image security database, but
only as signed writes: with the attributes non-volatile, boot services'
access, runtime access and time-based authenticated write, and append
or not, with data that is never empty. Anything else is refused with
`invalid_argument`. The firmware checks each signature against the keys
it holds, so the kernel decides nothing about who may change them, and
it never deletes one. This holds with lockdown off or on, since the
firmware's check is what protects them. Each write is logged with the
program and the variable, and an append says so (`EFI: secureboot added
to dbx`). The 5 KiB room rule holds for these writes too. `SbatLevel`
and the boot manager's timing variables stay out of reach: the first is
for boot services only, and the others are volatile.

### Device cards

Under lockdown Spark gives a service the PCI cards its file names only
if the service is the system's own driver: run by no account, from a
program under `/system`. Any other is not started, with "Secure Boot is
on: only the system's own drivers may drive a card", and the audit log
records it. A driver reaches its card's registers, and the card reaches
the machine's memory where the IOMMU allows. The platform capability is
given as before: it reaches no device's memory, and the kernel's rules
above hold under it.

### What was checked and needs nothing

- `kdb` reads memory and writes none: its commands (`x`, `sym`, `bt`,
  `regs` and the rest) have no write. It is refused anyway, since what
  it reads includes keys.
- The trace interface (`abi/trace.ridl`) reads trace points into a ring
  and writes no kernel memory, and it needs a capability that only
  Spark holds.
- Crash dumps and crash records (ADRs 0483 and 0530) write the kernel's
  state to disk and change nothing in it.
- ACPI: the kernel takes only the firmware's tables, through the RSDP
  the boot loader copied. uACPI is given no table from a file or a flag,
  and a test holds that: no kernel flag names a table.
- Microcode comes only from the boot archive's file, which the stub
  checked by SHA-256, and the CPU checks the vendor's signature.
- Radix has no `/dev/mem`, no kexec and no loadable modules.

## Consequences

- With Secure Boot on, nothing reached from the command line or from
  root changes the running kernel: the chain the firmware started holds
  until the machine restarts.
- Images that run with Secure Boot off are not affected. The boot tests
  sign with the test key and run with Secure Boot off; the Secure Boot
  cases run without the refused flags, and so cannot use `qemu-exit`.
- A person who needs `kdb` or `nokaslr` on a machine turns Secure Boot
  off in the firmware's menu, as on Linux.
- Every new kernel flag must say what lockdown does with it.

## Alternatives considered

- **Read `SecureBoot` only through runtime services.** The kernel reads
  its first flags long before runtime services work, so the flags would
  be taken first. The stub's tag is there from the first instruction.
- **Refuse the whole command line under Secure Boot.** It would lose
  `console=`, `loglevel=`, the boot manager's own words and every
  harmless choice, which servers need.
- **Linux's *confidentiality* level as well.** It also keeps root from
  reading the kernel's memory. Radix has no interface that reads it,
  other than `kdb`, which *integrity* already refuses, so the level would
  add nothing yet.
- **Let lockdown be lowered (Linux's SysRq+x).** A way to lower it is a
  way around it.
