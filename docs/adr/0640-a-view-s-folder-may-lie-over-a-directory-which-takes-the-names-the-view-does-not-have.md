<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0640. A view's folder may lie over a directory, which takes the names the view does not have

- Status: Accepted
- Date: 2026-12-02

## Context

A view (ADR 0215) is a small tree of the kernel's own folders, with
places of the tree attached at some of its names and links at others.
Its own folders take no new files, and nothing is attached beneath a
place. Hull (ADR 0635) builds a container's root as a view, so it had to
attach the root filesystem's entries one by one at the view's root, and
split in the same way any folder with a place beneath it (`/etc` with a
bind of `/etc/hosts` in it, `/dev` with its devices). A program in a
container could not make a file or folder at the top of `/`, of `/dev`,
or of a split folder, which on Linux are real directories with mounts on
top, and so take new files. runtime-tools' `start`, `killsig`,
`poststart` and `poststop` write a file at the top of the root and
waited, and runtimetest skipped its check that a writable root takes a
new file. A fifo or a socket at the top of an image's root was left out,
as a view holds no such place.

## Decision

- **`attach_under`** (radix-directory(2), method 61, version 17) puts a
  directory under a view's folder: the folder at a path, which it makes
  with the folders on the way as `attach` does, or the folder the
  capability is to for `.`. Its rules are `attach`'s: the control right
  on the view's folder, the read right on the directory, which acts for
  the view's name (and has the bypass right if the view has it), and
  read-only unless the directory's capability has the write right. A
  folder has one directory under it at most (`exists` for a second), and
  only a directory of the tree goes under one: not a view's own
  (`not_supported`), and not a file or a device (`not_directory`).
- **Names.** In a folder with a directory under it, the view's own names
  come first, as mounts lie on top on Linux. A name the folder does not
  have is the directory's, reached as through `attach`: on the
  directory's own mount, read-only if it went under so. `..` goes back
  along the walk to the view's folder, as from any place.
- **New names.** A file, folder, link, device node or socket's name made
  in such a folder, and the target of `link` or `rename`, is made in the
  directory under it, with the directory's owner and mode checks. A name
  the view has fails with `exists`, as before. Removing or renaming one
  of the directory's names happens there; one of the view's own is still
  refused, as read-only. Two directories on one mount rename between
  each other, and a rename onto another mount is `cross_mount`, as
  anywhere.
- **Status.** `stat`, `check_access`, `set_access` and `set_times` of
  such a folder are the directory's, so `ls -ld /` and `access("/",
  W_OK)` in a container tell the truth about its root filesystem.
- **Listing.** `list` gives the directory's names that the folder does
  not have, then the folder's own. The folder's cursors start at 2^63,
  and a filesystem's own stay below it, as Linux's `d_off` is signed.
- **Folders on the way.** A folder the view makes on the way to a path
  (for `attach`, `attach_link` or `attach_under`) in a folder with a
  directory under it gets that directory's folder of the same name under
  it, when it has one. A folder made before `attach_under` keeps what it
  had.
- **Cost.** A walk looks under a folder only when the view's own lookup
  finds nothing there, and only on a view's mount; the code that does it
  is out of line. Every other walk does what it did.
- **Hull.** `create` puts the root filesystem under the view's root, and
  under the view's folder for any place with places beneath it, its
  folder (the root filesystem's `/etc` under a bind of `/etc/hosts`, a
  tmpfs `/dev`'s memory filesystem under the folder its devices are
  attached in), before the places on top. A folder the source lacks is
  the view's own, which takes no new files, with a note. Places are no
  longer split into entries, so the view holds fewer, and an image's
  fifos and sockets are there.

## Consequences

- A program in a container makes files anywhere its root filesystem lets
  it, and they are kept with the container's folder: `/output`, `/dev/x`
  in a tmpfs `/dev`, and a new file beside a bind in `/etc`.
- runtime-tools' `killsig`, `poststart` and `poststop` run (23 of the 58
  run, and 35 wait), and the listed skip of the root's check goes.
  `start` still waits: its last check asks `start` to succeed for a
  container made with no process, which runc and Hull refuse to create.
  `prestart` still waits, as it holds runtime-spec 1.0.1's timing.
- A Linux program outside a container is not changed: `linux run` makes
  no folder over a directory.
- The vfs unit tests cover names, new names, status, listing across both
  and from each cursor, `..`, read-only, `rename`, `remove` and a second
  `attach_under`; `containers-runtime` writes a file at the top of a
  container's root and reads it back after the container is started
  again.
- **Not yet:** a folder under linuxd's `/proc` or `/sys`, so that a mask
  or a read-only place beneath them is still left out with a note; and
  giving a folder made before `attach_under` its directory later.
