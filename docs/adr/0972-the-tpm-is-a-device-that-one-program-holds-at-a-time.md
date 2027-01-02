<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0972. The TPM is a device that one program holds at a time

- Status: Accepted
- Date: 2027-01-01

## Context

Measured boot and encrypted disks use the TPM 2.0. Its commands are used at
start, when an update seals a key anew, and when a person asks: a few at a
time, minutes or months apart. The chip takes one command at a time, and
what one user of it loads or leaves open, transient objects and sessions,
takes up the few places it has. Linux shares it through a resource manager
in the kernel (`/dev/tpmrm0`), and systems add a broker service
(`tpm2-abrmd`) besides. A service of our own, `tpmd`, would rest in memory
for good to arbitrate what the kernel can.

## Decision

- **No service.** `/devices/tpm0`, root's alone, takes and gives the bytes
  of the TPM 2.0 library specification, as Linux's `/dev/tpm0` does, so that
  tpm2-tools work unchanged.
- **One holder.** The first open file to write holds the TPM until it
  closes; another's write fails with `busy`. Each user of the TPM is a
  short-lived command that waits for the holder to go, empties the TPM of
  what the last one left, does its work and closes.
- **The kernel's part is small.** It drives the FIFO and command response
  buffer interfaces, polling, and sends only `GetRandom`, `GetCapability`,
  `Startup` where the firmware did not, and `Shutdown` at power-off and
  restart. While a program holds the TPM the kernel sends nothing but
  `Shutdown`.
- **The answer is kept once** and wiped when it is read or dropped, as it
  may hold a secret.
- **The chip is not trusted.** Each length it gives is checked against the
  buffer, and its buffers may not be in RAM the kernel hands out.

## Consequences

- Nothing rests in memory for the TPM but the driver and its 4 KiB buffer.
- A program that holds the TPM and hangs keeps others out until it ends.
- Programs that expect the resource manager's `/dev/tpmrm0` and share the
  TPM among themselves are not served.

## Alternatives considered

- **A service, `tpmd`, that owns the TPM.** It could queue users and keep
  their objects apart, for a memory cost that never goes away and one more
  protocol between the user and the chip.
- **A resource manager in the kernel, as Linux's.** It saves and loads
  each user's objects around each command, which parses the TPM's commands
  in the kernel for a sharing nothing here needs.
