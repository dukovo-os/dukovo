<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1000. The Linux baseline is the kernel a default install of Ubuntu 26.04 LTS boots

- Status: Accepted
- Date: 2026-12-07

## Context

[0290](0290-a-pinned-linux-baseline-and-a-nightly-bench-on-main.md)
pinned the Linux that `ob bench` holds Radix to: Ubuntu's Azure kernel
7.0.0-1017, from Ubuntu 24.04, the flavour CI's runners boot. The lab's
real machines boot the same kernel as their Linux twin, built by `ob lab`
into `out/lab-linux`.

The Azure flavour is built for Azure's virtual machines. It is not what
anyone installing Linux on a computer runs, and it lacks drivers a real
machine needs: on a lab machine it is a Linux nobody would choose.
Dukovo is also to publish its numbers against Linux on dukovo.org, and a
comparison readers can trust names a Linux they can install themselves,
as it is installed.

## Decision

- The baseline is the generic kernel of Ubuntu 26.04 LTS, the kernel its
  default install boots, at one release: 7.0.0-48-generic, from the
  `linux` source package in `pool/main/l/linux`, pinned by the SHA-256 of
  its two packages (the unsigned kernel and its modules) in
  `tools/xtask/src/baseline.rs`. The unsigned kernel is the signed one
  without its Secure Boot signature, which neither a virtual machine nor
  the lab checks.
- It boots with Ubuntu's defaults: no options beyond the serial console,
  `panic=-1` and `quiet`, so its protections against the CPU's flaws stay
  as they ship, as Radix's do
  ([0790](0790-the-kernel-finds-the-processor-s-speculation-flaws-closes-them-by-default-and-reports-them-as-linux-does.md)).
  The lab's twin adds only `linux-bench.clock=base`, which holds the
  CPUs at their base frequency as Dukovo's `benchmark` profile does
  ([0557](0557-the-cpus-can-be-held-at-their-base-frequency-and-the-lab-holds-dukovo-to-linux-there.md)).
- One kernel serves CI's gate, the lab's twins and the published
  comparison, so a number on dukovo.org and a gate's verdict speak of the
  same Linux.
- Ubuntu 26.04 merges `/lib` into `/usr`, so its modules package puts
  the modules in `usr/lib/modules`. `ob bench` links `lib` to `usr/lib`
  in its unpacked copy, as the installed system does, before `depmod`.
- NVMe is a module in the generic kernel, where the Azure one had it
  built in, so the virtual machine's initramfs carries it with Btrfs's and
  the SD card's, and `linux-bench` waits for the NVMe disk to appear as it
  does for the SD card and the disc.
- Later moves follow 0290: a pull request that changes only the pin.

## Consequences

- The gate's bar moves once, in the pull request that makes this change,
  whose Benchmarks job shows every row against the new kernel. A row the
  new kernel wins is made faster in Radix, never answered by keeping the
  older kernel.
- The first fetch downloads about 187 MB of packages, kept in Actions'
  cache as before.
- A lab twin booted from the Azure kernel and one booted from this kernel
  are different kits, and the lab's median of a machine's twin boots
  starts again with the first boot of the new one.
