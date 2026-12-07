<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0946. An elevated command runs in its asker's resource domain, which it may divide

- Status: Accepted
- Date: 2026-12-07

## Context

ADR 0630 moved each person's sessions out of authd's domain into one of
their own, `people/NAME`, and gave a session with a shell that domain in
SLOT_DOMAIN with the read and write rights, so that `linux run` and
containers make their domains below it. An elevated command (ADR 0219)
stayed where it was: in authd's own domain, holding no domain at all.

Root's Podman, the way to put a container on the LAN (ADR 0944), could
therefore not start a container from a terminal. Hull makes each
container a domain below the one in SLOT_DOMAIN (ADR 0635), and in an
elevated command the slot was empty: `elevate podman run` failed with
`OCI runtime error: hull: making the domain ...: empty_slot`. Root
containers ran only as a service whose file asks for `domain`. What an
administrator ran as root also counted against authd's limits, as their
sessions did before ADR 0630.

On Linux, sudo leaves its command in the control group of the session it
was typed in, so the limits of the person's slice apply to it, and
`sudo podman run` makes a control group of the container's own.

## Decision

- **In the asker's domain.** authd runs an elevated command in the
  domain of the person who asked, `people/NAME`, made at need as for a
  session (ADR 0630), and gives it that domain in SLOT_DOMAIN with the
  read and write rights, as a shell has it: the command makes domains and
  processes below it but cannot raise its limits or stop it.
- **In a help screen,** where an elevated command already ran in the help
  session's domain (ADR 0540), it now holds that domain the same way.
- **Without the people domain,** as when authd's service file does not ask
  for it, the command runs in authd's own domain and holds none, as
  before. Hull then says that the process holds no resource domain to
  make the container's below, not `empty_slot`.

## Consequences

- `elevate podman run` starts a container, whose domain is below its
  asker's, beside their own containers; `ps -o domain` shows
  `people/alice/...` for it. A container that should belong to no person
  runs as a service.
- An elevated command, and every root container it starts, counts against
  its asker's domain, which an administrator may limit, and no longer
  against authd's. authd keeps the person's domain while one of them
  runs, as it does for a program left running.
- Signals (ADR 0526): an elevated command reaches root's processes in its
  asker's domain, which are their other elevated commands. It no longer
  reaches authd's own process, nor the elevated commands of other people.
  A container's processes are in a domain below and stay out of its
  reach, as before; `podman kill` reaches them through Hull.
- An elevated command is still authd's child and still ends when authd
  does.
- The `containers-lan` boot test runs root Podman through elevate in
  every phase, and its first step checks that an elevated command's
  domain is `people/alice`.
