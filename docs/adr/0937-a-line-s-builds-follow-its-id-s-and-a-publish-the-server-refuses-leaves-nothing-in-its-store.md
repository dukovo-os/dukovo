<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0937. A line's builds follow its ID's, and a publish the server refuses leaves nothing in its store

- Status: Accepted
- Date: 2026-12-11

## Context

A bundle's file in the catalog is named by its ID without its line:
`bundles/ID-VERSION.dkv`. catalog-repo and `ob catalog sign --next-build`
counted a version's builds by the full ID, line and all (ADR 0595). So
when a port that had packed `org.python.python` 3.15.2 began to pack the
line `org.python.python@3.15`, the line's 3.15.2 counted no build. The
plan listed it as new, under the file name of `org.python.python` 3.15.2,
which the catalog had published as other bytes, and it was signed so.

The server refused the deploy, as its store held the published bytes. But
its publish had already copied the batch's other files into the store,
which keeps a file once it has it (ADR 0382), and a deploy counts the
files of the server's incoming folder as the server's own. Every port
packs as other bytes after every commit (ADR 0595), so a batch packed
again after the tools were updated would have been refused for every one
of those files.

## Decision

- **A version's builds are counted by file name.** The builds of the ID
  and of each of its lines count together, in catalog-repo and in `ob
  catalog sign --next-build`. A line's pack of a version its ID was listed
  with is held to the newest build of it, as any pack of a listed version
  is (ADR 0595), and publishes as the next build.
- **No batch adds a path the targets list.** catalog-repo refuses one when
  it lists the changes, which `sign --preview` does, and again when it
  signs, before a key is asked for. A published file never changes.
- **A publish the server refuses takes back what it added.** publish.sh
  writes down each file it adds to the store. When the publish fails and
  what is served is what was served before it, it removes those files from
  the store, and the deploy's copies of them from the incoming folder, so
  that the next deploy sends the bytes it signed. A file the store held
  before the run is never touched.

## Consequences

- The server takes the new publish.sh when `ob catalog server setup` runs
  again.
- Files a publish refused before this record left in the store stay there:
  a batch that lists them again must carry the same bytes. Only a person
  may take such files off the server, and only those that no served
  targets list.
- Dukovo Ops ticks a next build by an ID without a line. Until it takes a
  line's, `./ob catalog sign --preview --next-build ID@LINE --rebuild-reason
  TEXT` gives one.
