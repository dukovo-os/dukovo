<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0630. Each person's sessions run in a resource domain of their own, which they may divide

- Status: Accepted
- Date: 2026-11-30

## Context

A resource domain (radix-resource-domain(2), ADR 0098) holds a CPU
weight, a memory limit, a thread limit and disk rates for the processes
in it and the domains below it. Spark makes one for each service below
`services`. authd starts every session with `process::create`, so a
person's shells, their desktop, their SSH sessions and their jobs all ran
in authd's own domain, `services/authd`:

- what a person ran counted against authd's limits, and the
  out-of-memory policy saw one service where there were many people;
- a session held no domain it could make one below, so `linux run`
  started linuxd and the program beside the person's other programs, and
  a container could not be limited at all;
- a crash in a session was filed under authd's domain, and reportd, which
  labels a crash with the service whose domain it ran in, called it "the
  service authd".

Help sessions (ADR 0540) had their own domain, below authd's, through the
`domain` permission, which gives a service a capability to its own
domain.

## Decision

- **A domain for people.** The kernel makes `people` below the root
  beside `services`, in the app class, so that what people run is
  stopped before any service when the machine runs out of memory, and
  hands Spark a capability to it with every right, after the jit
  capability among the capabilities Spark starts with.
- **For authd alone.** A service file's `people = true` (service.toml(5))
  has Spark give it that capability in SLOT_DOMAIN, with the read and
  write rights. Reading a file refuses `people` on any service but authd,
  in Spark and in `service check`, and refuses it beside `domain`, which
  takes the same slot. authd's file asks for `people` in place of
  `domain`.
- **A domain for each person.** authd makes `people/NAME` at a person's
  first session, NAME their account's name, or their number when the name
  is longer than a domain's 23 bytes, and runs every session of theirs in
  it: at a console or in the desktop, over SSH and its forwarder, in the
  web console's terminal and worker, their jobs and their share sessions.
  It keeps the domain while a thread runs in it or below it, and lets go
  of it when it reaps a child and finds none: a program left running when
  a person signs out keeps their domain, and their next session joins it.
  A help session's domain is `help-ID` below its owner's. Without the
  capability, sessions run in authd's own domain as before, and authd's
  log says so once.
- **The write right divides.** Version 4 of `resource_domain` gives a
  domain capability the write right: `create` and `create_process` take
  it or control; every other change still needs control. A session with
  a shell (console, desktop, SSH, web terminal, a job) holds its person's
  domain in SLOT_DOMAIN with the read and write rights, kept through
  `fork` and `exec`: it may divide the domain but not raise its limits.
  The domains it makes come with every right. A worker that serves one
  thing (smbd's, admind's, the forwarder, a follow of the log) runs in the
  domain without holding it.
- **`linux run`** makes `linux-N` below the session's domain, N the
  `linux` process's number, and starts linuxd and the program in it, so
  that a Linux program is counted and limited apart from the person's
  other programs. Without a domain to divide, as for a service's program,
  both run in the caller's own. The tree is then at most four deep, as
  DEPTH_MAX allows: `people`, the person, a run or a container, and one
  level for a container's own division.
- **As many as leave room for others.** The kernel's table of domains is
  one for the machine, so what a person may make without asking anybody
  has a share of it: at most 64 domains below one child of `people`,
  counted at every depth. Everything below services' and people's own
  domains together leaves 128 of the table's 512 places alone, so a
  service starts and a person signs in whatever others have made.
- **A domain's path.** `/processes/N/status`'s `domain` line gives the
  domain's path below the root (`services/sshd`, `people/alice/linux-7`;
  `system` for the root), and `ps -o domain` shows it. A name holds no
  `/` and no control character, so that a path reads one way. Whoever
  divides a domain picks the names, `sshd` too: a program tells a
  service's processes by the whole path, `services/NAME`, and never by
  its last name. reportd labels a crash in `people/NAME`, NAME the name or
  number of the account it ran as, "in NAME's session".

## Consequences

- A person's programs count against their own domain, which an
  administrator may limit, and no longer against authd's.
- linuxd and the Linux program of a `linux run` count together, in a
  domain of the run's own; the first half of the docs/deferred.md row on
  linuxd's domain is closed, and the row keeps the prompt for paths.
- A container (ADR 0635) is a domain below its person's.
- The sshd boot test checks that alice's sessions run in `people/alice`,
  that a second session joins the domain the first left a program in,
  and that a session makes a domain below its own but cannot change its
  limit; help-session checks that the help screen's domain is below
  alice's; linux-programs, that each run's domain is below alice's.
- top(1) keeps procps's columns and shows no domain; `ps -o domain`
  does.
- A crash in a run's or a help session's domain is not labeled with the
  person: only their own domain's path is theirs.
