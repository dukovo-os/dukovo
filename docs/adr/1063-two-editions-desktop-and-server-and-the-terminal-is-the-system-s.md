<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1063. Two editions, Desktop and Server, and the terminal is the system's

- Status: Accepted
- Date: 2026-12-11

## Context

The installer's Software page offered four profiles: Minimal, Server,
Cloud and a desktop that was Minimal with the desktop's bundles. The
difference between Server and Cloud was one feature, the first start's
setup from a cloud's metadata, and Minimal was what most people picked
for a machine with a screen. A machine installed for a person then had
no terminal: it was a bundle of the catalog (ADR 0860), which the
person had to install, and whose first run asked for access through
the secure key. A stale copy of that bundle, built before Dukovo's
programs carried their note, ran as a Linux program and ended with
status 132 (ADR 1062).

The install stick's menu opened on *Install Dukovo* and started it by
itself after a few seconds, so a stick left in a machine installed.

## Decision

- **Two editions: Desktop and Server.** The Software page offers them
  first, and the features beneath, which either may pick. Desktop is
  for a person at the machine, with nothing listening; Server turns on
  the web console and SSH. *Cloud setup* is a choice under Server, not
  an edition of its own: picking it is the profile *cloud* of the
  answers file (install-answers(5)). Minimal stays a profile of the
  answers file, for scripts, and a headless edition can come when
  people ask for one. Both editions run in a virtual machine as on
  hardware.
- **The stick says the edition.** Its menus, the boot manager's and
  GRUB's, have *Install Dukovo Desktop* and *Install Dukovo Server*,
  which put `edition=desktop` or `edition=server` on the kernel's
  command line; the Software page starts on that edition.
- **The stick's menus have one order.** *Try Dukovo* first, then the
  installs (Desktop, Server, with speech, on the serial port), then
  *Repair startup*, and *Test the memory* and *Boot from the first
  disk* last. *Try Dukovo* is the default: a stick left in a machine
  starts the live system and installs nothing.
- **The terminal is a program of the system**, `/system/commands/
  terminal`, in every image, updated with it. It is not a bundle, has
  no first-run question, and is there for every edition, so a Desktop
  install needs nothing more. Its windows keep the app id
  `org.dukovo.terminal`. This replaces ADR 0860's choice for the
  terminal; the tree source of ports stays, for the games.

## Alternatives

- **Carry the terminal's bundle on the release and install it at the
  first start.** The bundle is signed with the build machine's key, so
  two builds of one release would differ, and a release would carry a
  catalog key besides the system's. The bundle would still ask its
  first-run question.
- **Keep four profiles.** Cloud setup is one feature, and Minimal is a
  Desktop without the desktop's programs, which the image carries in
  any case.
- **Install by default.** It is the fastest path for someone who means
  to install, and the worst for anyone else; a machine whose stick was
  left in should start as it was.

## Consequences

- Every image carries the terminal and its text shaping, a server's
  too: 4.5 MiB, a third of the window server.
- `bundle install terminal` no longer finds a terminal in the catalog;
  a machine that installed the bundle keeps it until it is removed,
  and `terminal` finds the system's first in the path.
- ADR 0860 still holds for the games built from the tree.
