<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0922. A ports cache that restores nothing is tried once more

- Status: Accepted
- Date: 2026-12-01

## Context

Once the Ports job has named or built a cache of the ports
([ADR 0920](0920-ci-names-its-ports-cache-by-the-ports-stamps-and-a-phase-branch-s-pushes-keep-it.md)),
every other job of the run restores it at about the same moment: on
2026-12-01, 27 jobs of one pull request's run, each downloading the same
2.7 GB. GitHub's cache storage refused two of those downloads part way,
with "Egress is over the account limit". A boot shard and the Go suite
then had no ports, and each built every port again, 47 minutes in the Go
suite's case, while the other 25 jobs restored them.

`actions/cache/restore` reports a download it could not finish as it
reports a cache that does not exist: no key matched. A job cannot tell
the two apart.

## Decision

- **Every job restores the ports through one action**,
  `.github/actions/restore-ports`, which holds the paths ports.yml saves,
  in the order it saves them.
- **When nothing was restored, the action tries once more**, after 30 to
  90 seconds, a different wait in each job, so that the jobs refused
  together do not ask again together.

## Consequences

- A refused download costs a job a minute or two, not a build of every
  port.
- A Ports job that finds no cache at all, as on the first run with a new
  Clang, waits that long before it builds every port, which takes most
  of an hour.
- A download refused twice still builds the ports, as before.
- The paths of the ports' cache are written in two places, the action and
  the steps that save it; a cache is found only by the paths it was saved
  with, so a change to one is a change to both.
