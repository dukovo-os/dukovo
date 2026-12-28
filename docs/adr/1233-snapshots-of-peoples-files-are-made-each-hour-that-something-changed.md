<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1233. Snapshots of people's files are made each hour that something changed

- Status: Accepted
- Date: 2026-12-24

## Context

The `snap` service makes one snapshot a day of `/users`, `/shared` and
`/system/settings`, and keeps those of 7 days and 4 weeks (ADR 0461). A
document that was overwritten after lunch is not in the snapshot of the night
in the form it had at noon, and one that was begun and deleted on the same
day is in none. A person who asks for the version from before the last hour's
work, as they can on other desktops, needs snapshots closer together.

A Btrfs snapshot shares every block with what it was made of. One each hour
costs what was written in that hour, and two small trees' roots. What it costs
beyond that is the time until a deleted file's room is free again, the write
of the snapshot itself, and the length of the lists.

The service wakes each hour already, to see whether the day has its snapshot.

## Decision

- **`snap.toml` gains `hourly`, 24 by default**, also for a file that does not
  name it. Retention keeps the newest snapshot of each of the latest 24 hours
  that have one, then of 7 days and of 4 weeks as before. An hour without a
  snapshot is not counted, as a day without one is not, so that the 24 go back
  as far as the work does. Hours are counted from 1970 and not by the local
  clock, which has one twice in autumn.

- **The service makes one in an hour in which the place changed.** Btrfs says
  in which transaction a subvolume last changed, and in which a snapshot was
  made. A snapshot is made in a transaction of its own, so a place whose
  number is lower than its newest snapshot's has not changed since, and gets
  none. Snapshots given a name do not count: they may be deleted any time.

- **The first of a day is made whatever else is so, and the others only with
  power and room to spare.** None is made on a battery that runs down and is
  below 20 percent, and none while less than 5 percent of the disk is free. On
  a disk that is that full, the snapshots kept for their hour alone go, the
  oldest first and whichever place they are of, until 5 percent is free.
  Those of days and weeks stay. A snapshot that cannot be made holds back
  neither the pruning nor this: it is tried once more after them.

- **`snap set` changes the counts**, and the web console's Snapshots page does
  so with it: `hourly`, `daily` and `weekly`. It keeps the file's comments and
  order (ADR 0516).

- **Who may read a snapshot does not change** (ADR 0461): a file is readable
  in one to those who could read it when it was made, and apps see none. A
  version that is put back in the place of the present file has the rights of
  that file, so one that was made private since stays private. A folder that
  is gone and comes back with a version has the rights it has in the
  snapshot, and all of it is one job, which one Undo takes back.

## Consequences

- A person loses an hour of work at most, on a computer with power and room.
- Room that a deleted file took is free after the hours it is in are gone, and
  no longer at the next night. On a nearly full disk the service sees to it.
- `/users` changes in nearly every hour in which someone is signed in, so it
  has 24 snapshots after three days of work. A listing of a file's versions
  asks 35 snapshots and not 11, each with one lookup.
- The console shows a day's newest three and a line for the rest.
- A machine whose files change much and whose disk is small can say
  `hourly = 0`, and has what it had before.

## Alternatives considered

- **Every quarter of an hour, thinned out by age**, as some systems do. Four
  times the snapshots to list and to remove, for a step that undo in the
  programs covers better.
- **Watching the files, and keeping a version at each save.** It needs a
  process that sees every write of every program, and gives no picture of a
  folder as it was.
- **A round that asks each file whether it changed.** The two transaction
  numbers say so at once, for a place of any size.
