<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0924. ob lists the files each port installs, and removes them before the port is built again

- Status: Accepted
- Date: 2026-12-02

## Context

Every port installs into one sysroot, `out/sysroot`
([ADR 0069](0069-clang-toolchain-and-ports.md)), and the ports built
after it compile and link against what is there. ob built a port again
over what its last build had left, and removed nothing: a file that the
new build no longer installs stayed, and the ports built after it found
it.

On 2026-12-02 a checkout that had built `main` was switched to the
`phase/desktop` branch and built again. `main`'s C library has epoll,
eventfd, signalfd and timerfd; the branch's has none of them. ob built
the branch's C library, but `sys/eventfd.h`, `sys/timerfd.h` and the
other headers of `main`'s stayed in the sysroot. Python's configure
script takes a function as there when a header declares it, so the os
module was built with `timerfd_create` and `eventfd_write`, and linking
`_testembed` failed on the functions the C library does not have. CI
meets the same files whenever a run restores a ports cache that another
branch built, which it does when there is none of its own. A check of
the branch with the lists below restored one of `main`'s from before
them, and failed the same way: no list named that cache's builds, so
nothing removed their files.

## Decision

- **Each port's build is listed.** Beside its stamp, in
  `out/ports/NAME.files`, ob keeps the stamp of the port's last build,
  then the files that build wrote into the sysroot, one path beneath it a
  line: those whose inodes changed after the build started. Only the
  kernel sets the time an inode changed; a file's modification time is
  often its source's, which install programs copy, as Meson's does.
- **What a port's last build installed is removed before it is built
  again.** ob removes the port's stamp, then each file of its list, and
  the folders that leaves empty. A file that another port's
  list holds too, as an index both add their entries to, stays for that
  port.
- **A build that fails is listed too**, so that the next build of the
  port removes what it wrote. Its stamp is gone already, so a build cut
  short is never taken for one that is up to date.
- **What a port that `ports/` no longer has installed is removed** each
  time ob builds the ports: the files of its list that no other port's
  holds, and its stamp, so that it is built again if it comes back, as
  when a checkout returns to the branch that has it. A port whose list
  holds no such file, as a bundle's port, which installs into its
  bundle's folder ([ADR 0370](0370-ports-the-catalog-carries-are-packed-as-bundles.md)),
  keeps its stamp and its build.
- **A list names paths beneath the sysroot only.** ob removes what a
  list names, and lists come back with a restored cache, so a list that
  names any other path stops the build.
- **ob stops at a build that no list names.** A port's stamp that its
  list does not name is that of a build an ob without lists made: one
  from before this change, as a checkout of an older commit runs. ob
  cannot tell which files that build installed, so it stops before
  building, and asks for `./ob clean`. Every port's stamp counts that
  its files are listed, so that no stamp an ob without lists writes is
  one that a list names.
- **CI restores only caches of listed builds.** The names of the ports'
  caches start `ports-listed-`, which no cache that an ob without lists
  built has, so a run never restores one that ob would stop at.

## Consequences

- A checkout switched between branches whose ports differ builds the
  ports that differ, as before, and keeps nothing of the other branch's
  builds of them: a configure script finds only what this checkout's
  ports installed.
- Every port is built once more after this change. A checkout that
  built its ports before it stops at its next build until `./ob clean`;
  in CI, the first run of each workflow builds every port, as no cache
  of the new names is there yet.
- After a checkout of an older commit has built ports in a sysroot, ob
  stops there in the same way, as that build's files are unknown.
- After each port it builds, ob reads the inode of every file in the
  sysroot.
- A file that two ports' builds write stays while either port's list
  holds it, even when the port that put it there first is built again
  without it.
