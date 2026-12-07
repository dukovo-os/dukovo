<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1010. Hot paths call their hooks directly, as a call through a table costs a retpoline

- Status: Accepted
- Date: 2026-12-07

## Context

The Benchmarks gate failed on main whenever its job ran on an Azure host
with an Intel Xeon Platinum 8573C or a Xeon 6973P-C, and passed on the
same code on AMD EPYC and Intel Xeon 6975P-C hosts. On an 8573C host
(main at 81e9eb1) a file opened by name and closed took Radix 791 ns and
Linux 680 (1.16), a 4 KiB `pwrite` over a tmpfs page 362 and 358 (1.01),
and a `fork`, `_exit` and `waitpid` 46.6 and 43.9 µs (1.06). On a 6975P-C
the same rows were 0.91, 0.85 and 0.84.

The guests on those hosts see no enhanced IBRS, so Radix and Linux both
send every indirect call through a retpoline (ADR 0793), which costs
some 13 ns on a 6975P-C and 16 to 22 on an 8573C, where a plain indirect
call costs one or two. Booting both kernels of a 6975P-C job with
`spectre_v2=retpoline` gave the 8573C's picture on a host that is
otherwise green: open and close 578 against 520 ns (1.11), `pwrite` 284
against 277 (1.03), `fork` 36.3 against 33.9 µs (1.07).

Counting every entry to `__x86_indirect_thunk_r11` under QEMU without
KVM (a gdb breakpoint on the thunk, between two hits of a function the
operation runs once a round) gave, per round on main (a0f31a1):

| Operation | Indirect calls | Where |
| --- | ---: | --- |
| open and close (tmpfs) | 9.1 | the name's `lookup`; the found node's `kind` four times (the walk, `open_file`, the permission check, the system call); the node's `opening` and `open`; the capability store's `released` callback; `FileSystem::light_drops` at the close |
| 4 KiB `pwrite` (tmpfs) | 9.1 | `In::len` twice and `In::get_now`; the backing's `max_size` and `persistent`; the clock; the mount's and the node's `read_only`; `Node::write` |
| `fork`, `_exit`, `waitpid` | 881 | 670 from the page-table walks' per-page callbacks, `&mut dyn FnMut` closures that the x86-64 walk wrapped in closures of its own; 180 from the frame allocator's `dyn Platform` (`disable_interrupts`, `current_cpu`, `restore_interrupts`, `cpu_node` and `direct_map`, for every frame taken and given back) |

Linux's walk reads a name's kind from its inode, and its page allocator
and page-table walks call nothing through a table.

## Decision

**Callbacks called for each page or each call are generic, not `dyn`.**
The HAL's page walks (`UserMode::frames`, `edit_pages`, `copy_pages`,
`scan` and `clear_swapped`) and x86-64's `Walk` take `&mut impl FnMut`,
so each is made for its caller's closure and calls it directly, as does
the fast path of the capability store's `delete`, which every close
takes. The cache's `FileCache::write` is made for each filesystem's
`Backing`, whose largest size and whether it is on a disk are then
direct calls, and constants for tmpfs; it asks the data's length once.

**A walk learns a node's kind once.** `Node::lookup_kind` gives the
entry with its kind, by default from `lookup` and `kind`; tmpfs, which
has both at hand, makes it one call. The walk passes the kind on to the
permission check (`Who::check_as`), to `open_file`, which returns it,
and to the system call, which asks no more.

**An open asks the filesystem once, or not at all.** `Node::opening`
and `Node::open` are one method, `open(want)`. A filesystem whose nodes
keep its default says so (`FileSystem::quiet_opens`, tmpfs), and the
mount keeps the answer, as it keeps `light_drops`, so an open there
calls nothing. A socket's name is refused by the VFS for every
filesystem (no such device, ENXIO, as on Linux) rather than by tmpfs's
`open`.

**The frame allocator holds the CPU as the heap does.** Its per-CPU
caches take and give back frames under `NoInterrupts::enter`, which in
the kernel is `radix_sync::cpu::HeldCpu`, inline (ADR 0406), and pass
the CPU on to the cache's zone; a local allocation asks the platform for
its node only when the CPU's cache cannot serve it, and zeroing uses the
direct map the allocator keeps.

## Consequences

- Per round under QEMU without KVM, the calls through the retpoline
  fall from 9.1 to 1 for an open and close (the directory's
  `lookup_kind`), from 9.1 to 6 for a 4 KiB `pwrite`, and from 881 to 27
  for a `fork`, `_exit` and `waitpid`. Their instructions fall from 4,220
  to 4,101, from 5,451 to 5,368 and from 177,421 to 156,936, and a
  `fork`, `execv` and `waitpid`'s from 486,015 to 449,015. The two
  `fork` rows' budgets are set again from these counts.
- With `spectre_v2=retpoline` on both sides of a 6975P-C job, the three
  rows are 0.91, 0.89 and 0.79 (474 against 521 ns, 246 against 275,
  26.3 against 33.5 µs), about what they are on that host without
  retpolines, where indirect calls cost little.
- Calls through a table stay where what is called differs at run time and
  is called once an operation: a node's `lookup`, `write` and `read`, a
  filesystem's own hooks, the clock, and a mount's and a node's
  `read_only`, which a filesystem may change while mounted.
- The page walks and `FileCache::write` are compiled once for each
  caller's closure or backing: the release kernel's text grows by 70
  KiB, 0.8%.
- A filesystem that overrides `Node::open` must not say `quiet_opens`;
  one that wraps another's nodes and checks names writes `lookup_kind`
  out too (`Named` does).
- A row over the gate on an Intel host is first checked by forcing
  `spectre_v2=retpoline` on a 6975P-C, whose ratios then match the
  8573C's, before blaming the host.
