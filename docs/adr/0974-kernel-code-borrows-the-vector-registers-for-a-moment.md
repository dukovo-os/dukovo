<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0974. Kernel code borrows the vector registers for a moment

- Status: Accepted
- Date: 2027-01-01

## Context

The kernel is built without SSE ([0011](0011-kernel-target-and-build-std.md)):
the vector registers belong to programs, and a thread that only passes
through the kernel keeps its own in them. AES in software, in constant
time, reads and writes an encrypted disk at some 150 MB/s on one CPU,
while a cheap NVMe disk gives twenty times that. The processor's own AES
instructions do several gigabytes a second, and work only in the vector
registers. Linux lends them to kernel code between `kernel_fpu_begin` and
`kernel_fpu_end`.

## Decision

- **Lent for one call.** `radix_hw::vectors::lend` runs a closure with the
  registers lent to it. The architecture puts away what they hold, keeps
  the thread on its CPU and others off it, and gives the registers back
  afterwards: the running thread's own state if it keeps any, else the
  initial state, so that nothing of a key stays in them.
- **A proof to hold.** The closure is given a `Vectors`, which only the
  architecture can make, and every function that writes the registers asks
  for one. A driver or filesystem, which may use no `unsafe`, cannot run
  them outside.
- **Assembly alone.** The kernel's target stays without SSE, so the
  compiler never uses the registers of its own accord. What needs them is
  assembly in `radix-hw`, which the host's tests run too, against the
  published vectors and against the same cipher in software.
- **Short.** At most 64 KiB are encrypted with the registers lent once,
  some ten microseconds, and some thirty where nothing of them is in the
  processor's cache yet, before another thread may run. Interrupts go on
  coming, and their handlers do not borrow the registers.
- **AES-XTS is the one user so far**: with AES-NI, eight blocks at a time,
  and with VAES and VPCLMULQDQ where the processor and the kernel's XCR0
  have AVX, sixteen. Without AES-NI it is done in software. AVX-512 is not
  used: some processors slow every core down for it.

## Consequences

- An encrypted disk costs a few per cent of a CPU where it cost all of it.
  BitLocker volumes with XTS, which Windows 10 and later make, gain the
  same ([0240](0240-bitlocker-volumes-unlock-with-a-password-or-recovery-key.md)).
- Each borrowing saves and restores the running program's registers, about
  a tenth of a microsecond, whether it encrypts one page or sixteen.
- Other ciphers and checksums can be added the same way, each with its
  assembly and its tests.
- AArch64 and RISC-V lend none yet, and encrypt in software.

## Alternatives considered

- **A target with SSE for some crates.** The compiler would then use the
  registers wherever it likes, in any code inlined there, and the proof
  would prove nothing.
- **Leaving encryption to programs,** through a block device served from
  user space: two switches for each request, and the kernel could not swap
  to it or start from it.
