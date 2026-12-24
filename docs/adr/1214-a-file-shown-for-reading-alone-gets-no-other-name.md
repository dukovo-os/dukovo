<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1214. A file shown for reading alone gets no other name

- Status: Accepted
- Date: 2026-12-23

## Context

An app's view may hold a folder of the person's for reading alone, beside
one of the app's own that it writes. Both can lie on one filesystem. Linux
makes each attached place a mount of its own, and refuses a hard link from
one mount to another, so a file seen for reading alone cannot get a second
name in the folder that is written. Dukovo's views keep the filesystem's
mount and mark the place read-only, and `link` compared the mounts alone:
an app could give the file a name in its own folder, and write it there.

The desktop's settings make this matter more. Once a file of the person's
can name a command that the desktop starts, an app with `files.home` has to
see it for reading alone, since the command starts outside the app's
sandbox (ADR 1203).

## Decision

`link` refuses a file reached through a read-only place with EXDEV, the
error Linux gives for a bind mount, whatever filesystem the new name is on.
`rename` asks both sides, the folder the name leaves and the one it goes to,
and fails with EROFS where either is for reading alone.

## Alternatives

- **EROFS.** The folder that is written is not read-only, and programs that
  copy when they cannot link look for EXDEV.
- **A mount for each attached place.** It is Linux's own way, and costs
  every view a mount for each of its places for what one comparison does.

## Consequences

- `cp -l` and `ln` out of a folder shown read-only fail in a sandbox, as in
  a container on Linux; `git clone` of such a folder copies.
- Everything else a view does with a read-only place is held to it too: a
  write, a removal and a new name in it, and a change of an owner, a mode or
  the times, in the folders the view makes over the place as well.
