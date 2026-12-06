<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0927. A POSIX process is in /processes until its parent waits for it, and a zombie only once it can

- Status: Accepted
- Date: 2026-12-06

## Context

`/processes` (radix-proc(5)) found a process by its number in the
capability store, or else as a zombie in the POSIX process tree. The
store keeps a process while a capability names it. A forked process
holds its own original capability, in SLOT_PROCESS, and usually nothing
else names it: its parent waits for it through the tree. When the
process finishes (`ProcessObject::finish`), emptying its capability
space deletes that capability and the store lets the process go. It
becomes a zombie only at the end of finishing, when `posix::exited`
tells its parent: after its memory has been freed, its domain left and
its exit notification signalled, and, for a process the store released
while it had no thread left, after the rest of the store's change
(`report_finished`). Between the two, a lookup of `/processes/<n>` found
nothing and the listing left the process out. That time is the time it
takes to free the process's memory, so it grows with the process.

LTP's semctl01 waits for a child to become a zombie by reading
`/proc/<pid>/stat` (`TST_PROCESS_STATE_WAIT(pid, 'Z')`), which linuxd
makes from `/processes/<n>/status`. One read fell in that time, on a pull
request's Linux suite run, and the case failed with ENOENT.

On Linux a task is in `/proc` from `fork` until `release_task`, which
comes when its parent waits for it, or at once for a child whose parent
ignores SIGCHLD. `exit_notify` makes the task a zombie and tells its
parent in one hold of `tasklist_lock`, so a task that `/proc` shows as Z
is one that `wait` finds. Dukovo's `status` said *zombie* as soon as the
process had *exited*, which it is from the end of finishing, before the
tree hears of it: a parent that read *zombie* and then called `waitpid`
with WNOHANG could still get 0.

## Decision

- **`/processes` finds a process in the tree first**, alive or a zombie,
  then in the store. The tree holds a POSIX process from its `fork` (or
  the `exec` of a created process, or its first POSIX call) until its
  parent waits for it, so the process is found through all of its end.
  The listing has every member of the tree as well as the store's
  processes. A process in no tree is found as before, while a capability
  names it. The tree is asked first because it walks only processes,
  where the store walks every object it keeps.
- **A process in the tree is a *zombie* exactly when the tree has it as
  one**, which is when `wait` can take it. A process in no tree is a
  *zombie* once it has *exited*, as before. A process whose last thread
  has gone, and which the kernel is still finishing, is *running*, as
  Linux shows a task in `do_exit`.
- **linuxd takes the state of `/proc/<pid>/stat` and `status` from
  `run` alone**, not from `state: exited`.

Making the zombie before the store lets the process go was not chosen.
The tree's zombie is what tells the parent, and the parent hears of the
end only after the child's memory has gone, as on Linux: its own pages
that it shared with the child since `fork` are then its alone, and a
supervisor that counts what is left in the child's domain finds the
child gone. Finding the process on the list of those `finish_pending`
finished was not chosen either: that covers only a process the store
released, not one its last thread finishes.

## Consequences

- A program that reads `/proc/<pid>/stat` or `/processes/<n>/status`
  until a child ends finds the child at every read until it waits for
  it, and a zombie it reads there is one it can wait for at once.
- A lookup of a POSIX process takes the tree's lock and no longer walks
  the store, which costs less. A lookup of a process in no tree takes
  both, as a zombie's did.
- The `fork` test program checks it (`listed_until_waited`): children
  that have written 16 MiB, so that their end lasts, exit on another CPU
  while the parent reads their status and the listing, and the parent
  waits for each with WNOHANG once its status says *zombie*.
