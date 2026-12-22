<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1153. A person's container may keep the person's own id, with `--userns keep-id`

- Status: Accepted
- Date: 2026-12-21

## Context

In a rootless container's default map the person is the container's root
(ADR 0632). A development container wants the other map: a program in it
runs as the person's own Linux id, under the person's own name, so that
what it writes into the home folder mounted in it is the person's file as
any other. Podman calls this `--userns keep-id`.

Dukovo's build of Podman refused it, because containers/storage makes a
copy of an image's layers with other owners for any map that is not the
default, which a person cannot do. On Dukovo a layer's owners are not the
files' real owners: they are records in an attribute (ADR 0632), and a
record reads the same under any map.

## Decision

- **`--userns keep-id[:uid=U,gid=G]` for a person** is taken (Podman patch
  `0007-keep-id-for-radix.patch`). The runtime specification gets a map in
  which inside id U is the person, U defaulting to the person's Linux id;
  inside 0 to U-1 stand for 100000 onward, and U+1 to 65536 follow them;
  groups are mapped the same way. Podman adds the person's `passwd` and
  `group` lines in the container, as it does on Linux, and without `--user`
  the container runs as the person.
- **The layers are not copied.** Storage is given the default mapping for
  the layers, and only the runtime specification gets the keep-id ranges.
- **`private`, `auto` and `nomap` are still refused** for a person, for the
  reason they were.
- **What the person writes is their own file** (ADR 1157).

## Consequences

- A devbox (ADR 1154) is a container with keep-id and the person's home
  folder.
- An account with no Linux id cannot use keep-id, and says so.
- A keep-id container shows an image's files with the owners their records
  give: root's files are root's, although root inside is one of the
  subordinate ids of the map.
