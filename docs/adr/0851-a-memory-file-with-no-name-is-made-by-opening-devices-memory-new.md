<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0851. A memory file with no name is made by opening `/devices/memory/new`

- Status: Accepted; its files take seals since [1079](1079-dukui-draws-into-the-buffer-it-maps-and-seals-against-other-writers.md)
- Date: 2026-11-28

## Context

A program shares a window's pixels with the desktop as a memory file:
it makes the file, sizes it, maps it and hands its descriptor to
windowd over their connection (ADR 0712). The programs of the system
made such a file in `/devices/shm`, under a name nothing else had, and
took the name away at once.

`/devices/shm` is one flat folder for the whole system (ADR 0490). A
program that has it opens every file there that its account may, by
name, and reaches System V's segments and semaphores through it. That
is why a bundle's sandbox has none (ADR 0225). Release 1.1 gives a
bundle's program its own way to the desktop (ADR 0841), and the first
boot of a sandboxed program with a window found that it could not make
the memory its window is drawn in.

Giving such a sandbox `/devices/shm` would let every app that shows a
window open the person's other shared memory by name: a database's
buffers, another program's semaphores, and any file whose name has not
been taken away yet. Keeping programs apart on the desktop is what
ADRs 0840 to 0844 are for.

A named memory file's pages are charged to the filesystem's room, half
of the machine's memory for every program together.

## Decision

- **Each open of `/devices/memory/new` makes a memory file with no
  name.** The handle the open returns is the one way to the file. It
  is a memory file as those of `/devices/shm` are: `ftruncate` sizes
  it, every `MAP_SHARED` mapping of it is the same pages, `read` and
  `write` reach them, and a process hands it to another over a socket.
  It is gone with its last handle and mapping.
- **Nothing names it.** No folder lists it, and it is given no name
  in `/devices/shm` afterwards. A program reaches the files it made
  and those it was handed, and no other.
- **It belongs to the name its maker acts for, with mode 0600.**
- **Its pages are charged to the domain of the program that made
  it**, as a shared anonymous mapping's are to the domain of the
  program that mapped it. A sandbox's limit bounds what its program
  keeps in such files, and what one program fills takes no room from
  another.
- **A page the maker's limit refuses is a full file to whoever
  touches it**: ENOSPC for a write, SIGBUS for a fault, as for a named
  file when the filesystem's room is full. It is never the end of the
  program that touched the page for want of memory, because that
  program may be of another domain: windowd reads an app's pixels, and
  disconnects a program whose pixels are not there (ADR 0717).
- **The file is in a folder of its own.** A view holds what was
  opened to be attached to it (ADR 0215), and an open of `new` is
  already one memory file, which every program of the view would then
  share. So a view is given the folder `/devices/memory`, and each
  open through it is a new file.
- **Every program has the folder**, to write: a service's view and a
  bundle's sandbox. A sandbox still has no `/devices/shm`. A service
  that holds a class of devices in place of `/devices` (ADR 0473) has
  neither, as before.
- **`sysapi::memory::MemoryFile` opens it**, so windowd, the display
  layer's test programs and every program that draws with the system's
  library make their pixels this way.

## Alternatives

- **Give `/devices/shm` to bundles that show windows.** A small
  change, and the sharing by name described above.
- **A memory filesystem for each sandbox**, mounted on its
  `/devices/shm`. It would give a sandboxed program `shm_open` and
  System V IPC of its own as well, and stays wanted (ADRs 0490, 0522).
  It needs a way for the bundle's runner, a program of the person's,
  to make a filesystem, and a room for each that some limit bounds.
- **A system call that makes the file.** A file a program opens by
  its path is given or kept back by its view, as everything else of a
  sandbox is, and needs no new call.
- **Attach `new` itself by its name**, as Spark attaches
  `/devices/ptmx` through a folder with only some of its names
  (ADR 0473). The bundle's runner and reach(1) attach each device by
  itself beside it, which a folder by names does not allow.
- **Charge the pages to the room of `/devices/shm`.** One program
  could fill what all share.
- **Charge the pages to whoever touches them first**, as Linux's
  memory controller does. windowd would pay for the pixels of the
  programs it shows, without a limit of theirs.

## Consequences

- A bundle's program shows a window from its sandbox, which the
  `desktop-apps` boot test boots. `posix`'s `shm` program checks the
  file itself, and the `limits` boot test fills one under a service's
  memory limit: the write that the limit refuses fails with ENOSPC,
  the program goes on, and what it cuts and closes is given back.
- A program is charged twice for a page it both made and maps, once
  as the file's maker and once as a space that maps it, as with a
  shared anonymous mapping.
- The file's size is not a promise of memory: a page is made when it
  is first touched, and that is when a full limit shows.
- `memfd_create` has what it needs beneath it. The call itself, with
  its seals, is the Linux layer's (docs/deferred.md).
- A sandboxed program that calls `shm_open` still finds no
  `/devices/shm`.
