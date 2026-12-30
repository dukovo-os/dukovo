<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1400. A process can confine itself for good

- Status: Accepted
- Date: 2026-12-27

## Context

A web engine reads what strangers wrote, in a process for each site. Whoever
finds a fault in the engine runs code of their own in that process, so the
process must be worth nothing to them.

A process that let go of its root, its network and its other capabilities can
open and reach nothing (ADR 1229). One capability stays: the one to its own
process. The C library starts threads, waits for files, reads the clock and
handles signals with it. The same capability forks, runs programs, signals and
traces other processes of the same person and opens files that name them, all
by number, with the control right that `start` needs too. A number space
(ADR 0631) narrows those numbers, but leaves everything else, and takes a
launcher that makes one for each process.

A process can also turn data into code. memory.jit (ADR 0624) keeps memory
from being writable and executable at once, not from being written first and
run later, which every dynamic linker does.

## Decision

- **`confine`, a method of radix-process(2), parts the two uses for good.**
  A process calls it on itself. From then on that interface answers it a list
  of methods and refuses the rest.
- **The list says what is allowed.** A method that is added later is refused
  until it is put on the list, and a host test fails until it stands on one
  side or the other. The list is plain data in `radix_posix::confine`.
- **The numbers of other processes tell it nothing.** Where an allowed method
  takes a number, any but its own and its threads' fails as for a process that
  is not there. That includes the owner of a file. Methods of other
  interfaces that report who did something, as the holder of a file's lock or
  the sender of a datagram, still do.
- **The methods of radix-process(2) on another process are refused**, should
  it be sent a capability to one. A few methods of other interfaces take a
  process as an argument (radix-jit(2)'s `allow`, radix-resource-domain(2)'s
  `set_server`); each needs a second capability that no program holds by
  chance.
- **It makes no code**, unless it says `keep_code`. The address space itself
  refuses, under the lock that every mapping takes, so that no thread's call
  slips between the look at what is there and the change. `confine` fails while
  something executable can still be written: a page that is writable too, a
  memory file that is not sealed, mapped shared or private, a System V segment,
  a frame, or memory that a device is filling at that moment. What is executable
  stays so, and neither grows nor is mapped twice.
- **A terminal is for reading and writing.** Its other requests signal the
  processes of a session, move them or tell their numbers. They are refused,
  and job control stops nobody for it. A control character that it types on a
  pseudo-terminal's master signals nobody. Closing the last master hangs the
  terminal up, as ever: whoever gives a process its only master gives it that.
- **It makes no sockets**, unless it says `keep_sockets`, for a process that
  speaks to the network.
- **It never gets looser.** There is no method that takes it away, a second
  call only adds to it, and a checkpoint keeps it. `/processes/<n>/status`
  shows it.
- **What it holds stays its own.** The caller lets go first, then confines.
  Files that are sent to it later are the sender's decision.

## Alternatives

- **A right of its own for each use**, so that a process holds a narrowed
  capability to itself. Rights are bits that every kind of object shares, and
  the C library would have to know which slot holds which. A process could
  also be sent a wider one.
- **Filters that a program writes**, as seccomp's. Dukovo has them for Linux
  programs, whose calls are numbers with arguments. A filter is a program to
  get right in each application. One list, kept beside the interface, is
  read once.
- **A flag at the start of a program**, set by its launcher. The engine loads
  its libraries, fonts and snapshots first and only then has to be locked.
- **Refusing to be sent capabilities.** Pages are drawn into memory that they
  are sent.

## Consequences

- One load and a comparison are added to the methods of radix-process(2) other
  than `poll`, whose way in is its own and which stays allowed.
- A program that confines itself must have done all that needs the refused
  methods, and has no children afterwards. It does so with one thread, or none
  that forks: a child whose fork another thread was in is confined too if the
  fork sees it, and else is not. Even then the child can make no code until it
  runs another program, or its start fails with busy.
- Pages of a private mapping are read from their file when they are first
  touched. A program that holds a file it runs with the write right, or a
  directory by which it can open one to write, could write code there, so it
  must not. Memory files are the exception: `confine` sees them.
- Programs that the kernel's own loader starts at boot run from frames. They
  cannot confine themselves without `keep_code`.
- A checkpoint says of a mapping of a memory file whether the file is sealed
  against writing, as a file that only its mappings keep has no record of its
  own. Hull seals it again. Else the restored process could not start.
- Spark's command line has `--jit` beside `--firewall`, for the boot test of the
  busy answer.
- The interface is version 22.
