<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0942. A resource domain names the CPUs and memory nodes its threads use

- Status: Accepted
- Date: 2026-12-07

## Context

A thread could be bound to CPUs one at a time (`set_affinity`, ADR 0093),
and the memory manager had node policies for one allocation (`Local`,
`Prefer`, `Only`), but a domain tied its threads to neither. Hull
refused `linux.resources.cpu.cpus` and `mems` (ADR 0635), so
`podman run --cpuset-cpus` and `--cpuset-mems` failed, and the runtime
tests `linux_cgroups_cpus` and `linux_cgroups_relative_cpus` could not
run.

Linux's cgroup v2 `cpuset` controller is what Docker, Podman and Compose
ask for: a group's `cpuset.cpus` and `cpuset.mems`, empty meaning the
parent's, and the `.effective` files that hold what applies.

## Decision

- **A domain has a CPU set and a node mask** (`set_cpus` of
  radix-resource-domain(2), version 6): its own CPUs, a mask as
  radix-process(2)'s `set_affinity` takes one, and its own memory nodes,
  a bit each (at most `NODES_MAX`, 8); empty and 0 mean its parent's.
  The root has neither and refuses `set_cpus`, as Linux's root group has
  no `cpuset.cpus`, so the kernel's threads that are bound to a CPU stay
  there. A CPU past `MAX_CPUS` or a node past `NODES_MAX` is
  invalid_argument; a CPU that is not online is taken, as Linux takes it,
  and used once it is.
- **The effective sets** are worked out down the chain from the root: each
  domain's own set narrows the one above it (`CpuSet::narrow`), its own
  CPUs among the parent's, or all of the parent's if it has none of them,
  and likewise for nodes. `cpus` returns the domain's own mask, the
  effective mask, the own and effective nodes, and the pages not moved.
  No lock is taken to read them, and no domain is read while no domain has
  CPUs of its own.
- **A thread runs on what it asked for among its domain's CPUs**, or on all
  of them if it asked for none of them. The thread keeps its requested
  mask (`sched_setaffinity`'s), and `sched::place` works out where it may
  run: the requested mask narrowed by the domain's effective CPUs, online
  only. `set_cpus` places every thread within the domain again
  (`sched::place_within`, a registry walk), which moves a queued thread off
  a CPU it may no longer use at once and a running one at its next
  switch. A thread made in the domain starts with its creator's request
  and the domain's set. A mask with no CPU of the thread's domain fails
  with invalid_argument, as Linux's `sched_setaffinity` fails with EINVAL,
  and `sched_getaffinity` through linuxd returns the mask it runs on, so
  `nproc` in a container shows its CPU set.
- **User pages come from the domain's nodes.** `NodePolicy::Within(mask)`
  takes the local node if it is in the mask, else the nearest in the mask,
  never a node outside it; a thread of a domain whose effective nodes are
  not every node allocates its user pages with it
  (`Frames::set_user_nodes`). Kernel memory (`kmalloc`, page tables) stays
  local. The page cache's new pages, read by the domain's threads, come
  from the nodes too.
- **Pages already taken on other nodes are moved after the call returns.**
  A change of a domain's nodes starts the `migrate` kernel thread
  (`user::memory::migrate`), which walks each address space charged to the
  domain or a domain below it, a batch of up to 512 pages at a time
  (`radix_mm::migrate`). For each anonymous page on a node outside the
  set it takes a frame on the nearest node of the set, copies the page
  while no CPU can reach the old one, and maps the new frame in its place;
  a thread that touches the page meanwhile waits in its fault for the
  space's regions. The walk holds the address space's regions locked
  during a batch and lets go between batches, yields the CPU between them
  and runs at nice 5. A change made while a walk runs starts it again over
  the nearest domain above all the changes, so the last change gets a
  whole walk. A page that a shared mapping holds, that another space maps
  too, or that a device has pinned stays, and `unmoved_pages` counts it.
  When the nodes have no frame free above their reserves the walk only
  counts: it never reclaims memory or stops a domain to make room.
- **The kernel shows the nodes.** `/processes/meminfo` has
  `nodeN_total` and `nodeN_free` for each node, after its other lines.
  linuxd serves `cpuset.cpus`, `cpuset.cpus.effective`, `cpuset.mems` and
  `cpuset.mems.effective` in Linux's list form (`0-2,5`), and
  `cgroup.controllers` and `cgroup.subtree_control` say
  `cpuset cpu io memory pids`.
- **Hull** takes `cpus` and `mems` in that form, and a CPU or node the
  machine does not have fails with Docker's text ("Requested CPUs are not
  available - requested 0-63, available: 0-3"; "Requested memory nodes
  are not available - requested 5, available: 0-1"). The keeper calls
  `set_cpus` after `create` and on `update` (`--cpuset-cpus`,
  `--cpuset-mems`).

## Linux, and where Dukovo differs

Dukovo matches cgroup v2's rules for empty sets, the effective sets, a
thread's CPUs as its request among the group's, EINVAL for a mask with no
CPU of the group, a move of the tasks at once, and a move of the pages
when the nodes change. It differs in these ways:

- **Pages move after the call, in the background.** Linux v2 moves them in
  the writer's call. Here `set_cpus` returns at once and the `migrate`
  thread moves them, so a test or program looks at
  `/processes/meminfo`'s node lines for the move to end.
- **Only private anonymous pages move.** A page of the page cache, a
  page in a shared mapping, or one that more than one space maps stays
  where it is: the kernel keeps no record of the other spaces that map a
  frame, and the page cache is the machine's, not a domain's. Linux moves
  page-cache pages the group owns. `unmoved_pages` counts the pages the
  last walk left on other nodes, those pinned for a device among them.
- **No CPU hot-unplug path.** No CPU goes offline today, so nothing places
  a domain's threads again when one does; the next \`set_cpus\` or
  \`set_affinity\` does. A set that names a CPU that is not online is taken
  and used once it is, as on Linux.
- **Kernel memory is not confined**, as on Linux.

## Consequences

- `--cpuset-cpus` and `--cpuset-mems` work for Podman and Compose
  (`cpuset`), and `podman update` of them.
- The boot case `containers-cpu` runs on 4 CPUs on two NUMA nodes and
  checks `nproc`, the CPUs a thread runs on, a move by `hull update`,
  EINVAL, the effective files, the refusals, the node a container's pages
  are taken from, and a move of 256 MiB to the other node with its data
  unchanged. Host tests cover the effective derivation, the re-placement
  rule and the batch walker over a fake address space.
- The row for CPU sets is closed. The rows for the page cache's pages
  and for CPU hot-unplug are in `docs/deferred.md`.
