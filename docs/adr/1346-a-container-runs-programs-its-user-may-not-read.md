<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1346. A container runs programs its user may not read

- Status: Accepted; amends [0214](0214-names-and-the-second-gate.md) and
  [0632](0632-a-user-map-shows-a-container-s-owners-and-modes-from-the-records-its-files-keep.md)
- Date: 2026-12-28

## Context

On Linux, running a program takes execute permission alone. Fedora ships
`sudo` and a few other programs with mode 4111, so that nobody but root reads
them and everybody runs them.

On Dukovo, `exec` needs the read right on the program's file as well. The
reason is what a process is here: whoever holds the control right on one can
take its address space, map its memory and start threads in it. A program that
runs is a program whose holder can read it. So a file that may not be read
could not be run, and `sudo` failed in a Fedora container with "Permission
denied" for every user but root.

Linux has the same question for a tracer and a core dump, and answers it by
marking the process: one that runs a program its user may not read cannot be
traced or dumped by that user. Dukovo has no such mark, because the right to a
process is a capability that was given out before the program ran, perhaps to
several holders.

## Decision

A Linux program that its user may run and not read runs where nobody who can
hold the control right on its process gains by it. That is so when all of
these hold:

1. The process is in the user map that the program's file was reached through:
   it runs in the container whose file this is.
2. The person the map is of may read the file. A container's files are that
   person's, whatever owner and mode the container shows. The processes outside
   the container that hold its processes, which are Hull and what the person
   runs, are the person's too.
3. The thread that calls `exec` does not have `no_new_privs`. Inside a
   container, a Linux program has no call that gives it a capability to a
   process. A Dukovo program has such calls, and in a map it always has
   `no_new_privs`, as does every process it makes, forks or runs. Hull is
   outside, so a container's first process may be such a program even where
   the container is set to give `no_new_privs`.

In every other case `exec` needs the read right, as before. A Dukovo program
always does, as its calls and what they are given can be traced.

What this takes:

- `exec` accepts a capability to the file without the read right, and checks
  the three conditions. It asks for execute permission in the name of the
  process that is to run the program, not of the one that made it.
- An interpreter, of a script or of a dynamic program, is found by its path
  from the process's root. It follows the same rule.
- An open that asks for neither the read right nor the write right names a
  plain file or a directory, and has no effect on it. The capability gives its
  status and can be passed to `exec`. It reads nothing, maps nothing, locks
  nothing, and cannot be opened again for more. For a pipe or a device, where
  an open alone has an effect, such an open is denied.
- Hull's `exec` opens a program to read it, and if that is denied, opens it
  so. `exec` then decides.
- Linux's `execve` does the same, but keeps the file to itself. A descriptor
  would be there for the program's other threads before `exec` has checked
  that the program may be run.

## Consequences

- `sudo` works in a Fedora container and in a devbox made from one, as do the
  other programs that a distribution ships with mode 4111 or 0111. Their files
  stay unreadable: by their path, by `/proc/self/exe` and by a descriptor.
- Outside a container a program must still be readable to run. The same holds
  in a user namespace made inside a container, and for a process with
  `no_new_privs`, which gains nothing from a set-user-ID bit in any case. An
  open with `O_PATH` still needs read permission, so `execveat` runs no such
  program through a descriptor.
- `LD_PRELOAD` has a dynamic program load a library of its runner's choice, on
  Linux too, unless the set-user-ID bit counts. A run-only mode is no secret
  from the one who runs it.
- The boot tests `posix` (`users`) and `containers-runtime` (`linux-core`'s
  `users`, and Hull's `exec`) run such programs and try to read them.
