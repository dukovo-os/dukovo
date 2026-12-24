<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1050. CI holds what DukUI's apps cost to counts of instructions in a file, and reports their times

- Status: Accepted
- Date: 2026-12-23

## Context

A change to DukUI, to the window server or to what both stand on can make
typing, scrolling, starting an app or resting cost more without failing a
test. A time measured on a shared CI runner moves by several percent from
one run to the next, and by more on another machine, so a gate on times
must leave a margin that a slowdown of a few percent passes through, and
a few such changes add up. ADR 0045 holds single operations of the kernel
to counts of instructions for the same reason. What an app does for a key
is spread over the app's threads, the window server, the kernel and the
system's services, and part of it happens seconds later.

## Decision

- **The count gates.** `ob bench --dukui` boots the test image with one
  CPU under QEMU's instruction counting (`-icount shift=0,sleep=off`),
  where an instruction moves the guest's clock by one nanosecond and the
  clock jumps to the next timer while nothing runs. The random numbers, the
  wall clock and the places of programs' memory begin the same way each
  time. The program `dukui-speed` starts the desktop and the apps, drives
  them through windowd's test input (ADR 1039) as a person would, and reads
  the CPU time the kernel charged, which is then a count.
- **A count has all of a step's work.** A row's steps are done once, to
  make what only the first use makes, then counted. The reading after them
  comes 35 seconds later, past every timer that finishes work later, and a
  row in which the app or the window server still ran in the last second
  has no count and fails. Two numbers gate: the apps with the window
  server, and the whole machine without `dukui-speed`, so that work moved
  to a thread, to the kernel or to a service is still counted. Which
  threads ran is said and held to nothing. Memory, program size, bytes read
  at start and wake-ups while idle gate from the same boot.
- **The shipped build is counted.** The apps counted are built as the
  system's own would be. The feature `measure`, with its frame records and
  counters, is in a second build that only timed rows and `--frames` run.
- **The programs share their pages.** The kernel shares a program's pages
  between processes only where its file has no write bits, so `dukui-speed`
  copies the programs from their disk to memory (a tmpfs) without them.
  That also keeps a disk's answers out of the counts.
- **Budgets are a file in the tree**,
  `userspace/programs/dukui/dukui-speed/budgets.toml`. A count more than 2
  percent over the one there fails, and for an app at rest, which has none,
  that is one wake-up. A row over its limit is measured a second time and
  the lower count taken. A count is held to the file and not to the last build, so
  ten changes of 1.9 percent cannot pass one after another. Raising a count
  takes `--bless --why`, whose reason stays in the file and is read in
  review. The file names the QEMU that counted it, and another version is
  refused.
- **Main's own drift is told apart.** With main's newest counts (`--main`),
  a row over its budget fails a change only if the change adds more than
  half a percent to main's count. Otherwise it is reported as main's.
- **Times are reported and gate nothing.** What a person waits for (from a
  key to its frame, late frames, how long a picture takes to show, the
  wait for a CPU under load) is read from frame records under KVM or on the
  lab's machines. A timed budget becomes a gate only by a later decision,
  once releases have met it.
- **Other toolkits are timed by one instrument.** `ob twins` boots Linux
  with the same three apps written with GTK 4, Qt 6 Widgets and Electron, as
  each toolkit's own guide teaches, drawing on the CPU as DukUI does. What
  answers a step is read by `wire-times`, a relay between an app and its
  window server that notes when each input went in and when the frame that
  answers it came out. DukUI's rows are read by the same relay on Dukovo, so
  no toolkit's own word is taken for its speed, DukUI's included. A timed
  budget is the lower of the number set for it and the better of GTK's and
  Qt's on the same machine; one that DukUI misses stays, and its cause is
  mended or listed in `docs/deferred.md`. Every result is kept, also where
  another toolkit is faster.
- **The lab's numbers are kept in the tree**, a file for each class of
  machine in `docs/dukui/speed`, written anew for each release. `ob bench
  --dukui --since TAG` compares them with a release's, as it does the
  budgets.
- **CI** runs the counted rows in a job of their own for changes that can
  move them, and on main, whose counts it keeps for the changes after.

## Consequences

- Two boots of one build differ by 0.3 percent for hovering and by 0.1
  percent or less for starting an app, scrolling and resizing, so a limit
  of 2 percent holds without failing by chance. The row of two clocks
  differs by up to 6 percent either way, since each boot sets anew where in a
  refresh a second begins, and has a limit of 10: one more wake-up of a clock
  at each tick is 12 percent.
- Counting instructions misses what costs no instructions: cache misses,
  contention between CPUs, and how long a device takes. One CPU also hides
  what splitting work over several costs. The timed rows cover these, and
  report only.
- A new toolchain or QEMU moves many counts at once. Its pull request
  blesses the file.
- A change that costs more on purpose says so in the file, which two such
  changes both edit: the conflict is settled by blessing again.
