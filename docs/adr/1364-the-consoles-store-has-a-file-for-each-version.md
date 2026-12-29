<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1364. The console's store has a file for each version of its tables

- Status: Accepted
- Date: 2026-12-28

## Context

The web console's store (ADR 0516) is one file that admind brings to the
newest version of its tables, and that an older admind refuses. A new
version came with ADR 1150. A system that updates and then goes back, by
itself or by hand, gets its settings back (ADR 1362) but not this file: it
is state, and state is shared by both slots. The older release's console
then kept no journal and ran no tasks, for good.

The older release is out there and cannot learn anything, so the newer one
has to leave it a file that it can open. Two ways were weighed:

- **Keep the older version's number,** since the new columns only add to
  the tables. The older console would then show everyone the rows that
  ADR 1150 keeps for one person.
- **Leave the older file alone and go on in a copy.** Taken.

## Decision

- The file's name holds the version of its tables: `store-2.db`. The one
  before the name had a number is `store.db`.
- When its own file is not there, admind copies the one before it and
  brings the copy up to date. The copy takes its name only when it is whole
  and on the disk, so a power cut leaves nothing half made. The older file
  is only read.
- If the older file cannot be read, the store is not opened and ADM-126
  says so, as it does for the store itself. An empty journal never takes the
  place of one that is there.

## Consequences

- After going back, the older console has its journal and tasks as they
  were before the update, and keeps them.
- What the older console writes while it is back is not in the newer one's
  journal after the next update. The files it changed are, as changed by
  hand.
- The older file stays. It is a few megabytes as a rule, and holds at most
  the 64 MiB of file versions that ADR 0516 allows and its rows.
- A new version of the tables needs a new name for the file, which a test
  asks for.
