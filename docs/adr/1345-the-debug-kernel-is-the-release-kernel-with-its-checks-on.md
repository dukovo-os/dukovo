<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1345. The debug kernel is the release kernel with its checks on

- Status: Accepted; amends [0058](0058-kernel-stack-frame-budget.md)
- Date: 2026-12-28

## Context

`./ob run --debug` and `./ob test boot --debug` built the kernel with
Cargo's dev profile, which optimizes nothing. The kernel has outgrown it:

- LLVM cannot compile `sha2`'s SHA-NI code for a target without SSE unless
  the code around it is inlined first.
- 742 functions have a stack frame over the 2 KiB of ADR 0058, and the
  largest takes 53 KiB. A kernel thread's stack has 16 KiB, a program's
  thread's 32 KiB.
- The names of its functions take 23 MB, and the image has room for 2 MiB.

What such a kernel is wanted for is its checks: `debug_assert!`, overflow
in arithmetic, and the lock checker, which is on in it by default (ADR
0028). None of them needs code that is not optimized.

## Decision

- `--debug` builds the kernel with a profile of its own, `checked`: the
  release profile with `debug-assertions` and `overflow-checks` on. The dev
  profile stays for the host tests.
- A debug kernel is held to a frame budget as well, 3 KiB. The checks keep
  more on the stack: 13 functions go past 2 KiB, the largest to 2856 bytes.
  The release kernel's budget is unchanged.
- `.krelocs` has 768 KiB in a debug kernel, as each check points to its
  place in the source, and 384 KiB in a release kernel as before.
- User programs built with `--debug` are not optimized, as before.

## Consequences

- The boot tests can be run on a kernel that checks itself:
  `./ob test boot --debug --case <name>`.
- A debug kernel takes about as long to build as a release kernel.
- In GDB, stepping can jump between lines and some variables have no value
  to print, as in a release kernel.

## Alternatives considered

- **A faster build**, optimized but without link-time optimization: 43
  functions go past 2 KiB, the largest to 12 KiB.
- **Larger stacks in a debug kernel:** frames of 53 KiB in chains of calls
  need megabytes for each thread.
