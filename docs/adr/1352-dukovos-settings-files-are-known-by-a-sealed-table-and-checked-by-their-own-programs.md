<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1352. Dukovo's settings files are known by a sealed table and checked by their own programs

- Status: Accepted
- Date: 2026-12-27

## Context

A mistake in a settings file shows when the program starts again, perhaps days
later and perhaps on a computer that then cannot be reached. The editor should
say it before the save. A copy of each program's rules in the editor would be
wrong with the next version of the program.

## Decision

- **A table in the sealed image**, `/system/resources/text/known.toml`, names each
  file or pattern: its kind, its schema, its manual page, which program checks it
  and what is still to be done after a save. An update brings its own table.
- **The table names a check and never a command.** Two are built in: `service
  check` and `sshd -t`. Another is a change of Dukovo's code.
- **The program itself checks.** It gets the text that is about to be saved, in a box
  without network or the person's files, with five seconds and without an
  administrator's rights. Its words are shown at the line it names.
- **A mistake stops nothing.** The person is asked, and can save anyway: they may know
  more than the check.
- **A check that did not run says so.** It is never taken for a yes.
- **Each schema is held to its program by a test** beside that program: the example of the
  manual page and the file as built pass both, and the keys of the two are the
  same.

## Consequences

- A new key in a program fails a test until the schema has it.
- Files of other programs have checks of their form alone.
- Any app can do the same with `SystemFile` of the SDK. Nothing of it is the
  editor's own.
