<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1154. A devbox is a Podman container with the person's home folder and id, made by the `devbox` command

- Status: Accepted
- Date: 2026-12-21

## Context

A developer on a server wants a Linux distribution's own tools, `apt`,
`dnf` or `pacman` and their packages, working on the files in their home
folder, without installing any of it into the system. Toolbx and Distrobox
give that on Linux with a rootless Podman container that shares the home
folder and runs as the person. Dukovo has the parts: rootless Podman, and
keep-id (ADR 1153).

## Decision

- **`devbox` is a native command** of systools: `create`, `enter`, `run`,
  `list`, `stop` and `remove`. It works on the person's own Podman store,
  with the checks that `containers` makes first (ADR 1156).
- **A devbox is an ordinary container** with the annotation and label
  `io.dukovo.devbox=1`, the person's home folder at its own path, keep-id,
  the machine's network and its init, `/system/resources/devbox/init`, mounted
  read-only as its entry point. It has no `--ipc host`, `--pid host` or
  `--privileged`: its processes and its System V objects are its own.
- **Short names for images** that people use for development: `ubuntu`,
  `fedora`, `arch`, `debian` and `alpine` stand for one full reference
  each; any other image is named in full.
- **The init prepares the container once** and then waits. On the first
  start it makes sure the person has a `passwd` line, gives them bash where
  the image has it, installs `sudo` through the image's package manager
  (`apt-get`, `dnf`, `apk`, `pacman` or `zypper`), writes a sudoers rule
  that asks no password, and marks the container. On every start it prints
  `devbox: ready`, which `create` waits for, up to 600 s, and waits for a
  stop signal.
- **`enter` and `run` work as the person** in the current folder when it is
  in the home folder, and `--root` as the container's root.

## Consequences

- A devbox reaches what the person's own terminal reaches: their home
  folder, with the programs of the image, and the machine's network. It is
  a convenience, not a sandbox for code the person does not trust.
- It is not checkpointed, since it is on the machine's network (ADR 0958).
- Files made from inside are the person's own outside (ADR 1157); those
  made with `--root` belong to the container's root and keep a record.
- `remove` never touches the home folder.
- Exporting a devbox's command to the host, and graphical Linux programs
  from a devbox, wait (`docs/deferred.md`).
