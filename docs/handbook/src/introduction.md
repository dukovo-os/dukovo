<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Introduction

Dukovo is an operating system built around **Radix**, a kernel written in
Rust. Radix is a hybrid design: a small trusted core holds the code that
must be trusted, and everything else (drivers, file systems, the network
stack) runs as restartable compartments that cannot use `unsafe` Rust.
Programs reach resources through capabilities, unforgeable references that
carry exactly the rights a program was given.

On top of Radix, Dukovo 1.0 is a headless server system that installs
itself and is run from the shell or from a browser:

- **Spark**, the init and service manager, which supervises services and
  restarts them when they fail;
- **Nukesh**, the shell, which is also the POSIX `/bin/sh` and runs
  bash's scripts as `/bin/bash`, with the commands an administrator
  expects on a Linux server;
- **Btrfs** as the native file system, with snapshots, mirroring across
  disks, and atomic system updates that can be rolled back;
- wired networking with DHCP and DNS, WireGuard, a firewall, users,
  logging and SSH;
- bundles, the signed packages that apps and services come in;
- **Dukovo Admin**, a web console that runs the whole machine from any
  browser;
- an installer with the `rdisk` partitioner, delivered as a USB image,
  and images for clouds and virtual machines.

Go software and Linux containers through Podman run on it today. Rack
servers' own hardware (RAID controllers, 10 to 100 Gb/s network cards, the
management controller and firmware updates) and managing several servers
from one web console complete 1.0. A computer installed as Dukovo Desktop
starts into the default desktop, with Settings and Atlas, the file manager
(see the desktop and Your files chapters); the apps that build on it follow
after 1.0.

## Where the project is

Dukovo is built in phases, each ending in something that runs. Phases 0
to 18 are done, and so are the default desktop and its file manager.
Phase 19, server hardware, is under way. Five releases lead to 1.0.0:
1.0.0-alpha.1, 1.0.0-alpha.2,
1.0.0-beta.1, the release candidates and 1.0.0 itself, as the roadmap's
"Releases to 1.0" sets out.

- **Boot and hardware.** The Radix kernel boots through Dukovo's own boot
  manager under UEFI and through GRUB under legacy BIOS, at a random address, starts every CPU and reads the
  firmware's ACPI tables.
- **Memory and protection.** It manages memory with a frame allocator per
  NUMA node and a kernel heap, and protects itself with W^X page tables,
  guard pages, SMEP and SMAP.
- **Capabilities.** Programs reach every resource through unforgeable
  capabilities (see `radix-capabilities(7)`).
- **Scheduling.** Threads are shared fairly or run first by real-time
  priority, grouped into resource domains (see `radix-scheduling(7)`).
- **IPC.** Programs talk over endpoints, notifications, shared-memory
  channels and rings (see `radix-ipc(7)`).
- **Processes.** Each program runs in a process of its own. Spark starts
  them from a boot archive (see `radix-processes(7)` and `spark(8)`).
- **Files.** Files are reached through directory capabilities, on
  Dukovo's own Btrfs with snapshots, compression and mirroring, and on
  FAT, exFAT, ext4 and NTFS disks (see `radix-files(7)` and the Files
  chapter).
- **POSIX.** Programs written for Unix run on a POSIX layer with fork,
  exec, signals, pipes, terminals and job control (see `radix-posix(7)`),
  through the mlibc C library and a port of Rust's standard library.
- **Shell and tools.** It boots to the Nukesh shell on six virtual
  consoles, with the commands of a Linux server and a manual page for
  each (see the Nukesh guide chapter, `nukesh(1)` and `consoled(8)`).
  Spark supervises the services it starts (see `service(8)`).
- **Debugging.** Crash reports, a kernel debugger and a crash log help
  when things go wrong.
- **Networking.** IPv4 and IPv6 with DHCP, DNS over TLS, a firewall and
  WireGuard (see the Networking chapter).
- **Users and apps.** Accounts that sign in at the consoles or over SSH,
  a keyring, shared folders, and bundles installed from signed catalogs
  (see the Users, SSH and Bundles chapters).
- **Installing and updating.** An installer with the `rdisk`
  partitioner, USB media and images for clouds and virtual machines, and
  system updates that install beside the running system and go back on
  their own when the new one fails its checks (see the Installing and
  Updates chapters).
- **Running a server.** Services with health checks and limits, a serial
  console from the boot menu on, remote logging, metrics and alerts, and
  nginx, certificates, PostgreSQL, SQLite, Valkey, PHP and Python as
  signed bundles (see the Running services chapter).
- **Dukovo Admin.** The web console runs the whole machine from any
  browser, a phone's included (see the Dukovo Admin web console chapter).
- **Go.** The Go toolchain, and Go programs such as Caddy, built as
  ports (see the Go chapter).
- **Containers.** Podman, Docker Compose, devboxes and services that are
  containers, and Linux programs without one (see the Containers and Linux
  programs chapters).
- **The desktop.** A sign-in screen, the taskbar and the Super menu,
  Settings, notifications, and Atlas for files (see the Signing in, desktop
  and Your files chapters).

Chapters for later phases are listed in the table of contents and are
written as those phases land. The full plan is in
[`docs/roadmap.md`](https://github.com/dukovo-os/dukovo/blob/main/docs/roadmap.md).

## How this handbook is organised

- **Getting started** covers building Dukovo, making install media and
  installing it.
- **Using Dukovo** covers the system itself, from the shell to updates.
- **Reference** lists supported hardware, explains how to debug the
  kernel, and lists the manual pages. Every
  command, file format and interface has a man page; this handbook explains
  how the pieces fit together.
