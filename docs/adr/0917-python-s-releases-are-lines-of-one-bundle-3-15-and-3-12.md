<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0917. Python's releases are lines of one bundle, 3.15 and 3.12

- Status: Accepted
- Date: 2026-12-06

## Context

The catalog's Python is one bundle, `org.python.python`, at 3.15.2, with
no line (ADR 0495). Many projects and packages are still tested against
an older release, and a project pins its Python with pyenv's
`.python-version` file. ADR 0387 gives a catalog lines of one ID
(`ID@LINE`), which may add the same commands, with `line_files` to let a
project choose. An unlined bundle and a lined one may not both add a
command, so the bundle installed today would stand in the way of the
first line.

## Decision

- **Two lines**: `org.python.python@3.15` (3.15.2) and
  `org.python.python@3.12` (3.12.16), each a port: `ports/python` and
  `ports/python3.12`. They share one build script and pip's wrapper,
  which `ports/python3.12` holds as file links to `ports/python`'s, so
  that ob counts the shared script in both ports' stamps; the script
  takes the version and the line from the port's recipe. Each line has
  its own patches, those of 3.15 rebased on 3.12 where 3.12 needs them.
- Each line adds `python3` and `pip3`, also named `python` and `pip`, and
  `python3.15` and `pip3.15`, or `python3.12` and `pip3.12`. A project
  chooses its line with `.python-version`, whose first word (`3.12` or
  `3.12.16`) names it. A command that one line alone adds, as
  `python3.12`, runs that line wherever it is run: bundled offers a
  choice of lines only among those that add the command.
- Each line ships the pip its CPython release carries in `ensurepip`.
- **The installed bundle moves by itself.** bundled moves a bundle
  installed with no line to its ID's newest line, ordered as versions,
  when its catalog lists lines of the ID and no newer version with
  none: `bundle update`, and updating by itself, install the line in the
  same place, switch its folder in, record the line and forget the old
  bundle in one write of the registry, then remove the old folders and
  give the line the old bundle's grants and its data folder. It says so
  in one line, and the history records it as an update of the line that
  names the bundle it moved from. A held bundle is not moved, nor one
  that runs services, as a line runs none yet, nor one whose newest line
  is older than the version installed. A bundle installed as a line never
  moves to another.

## Consequences

- No one has to act: an installed `org.python.python` becomes
  `org.python.python@3.15` at its next update, and no computer has an
  unlined and a lined Python claiming `python3`.
- A move cannot be rolled back: the old bundle is removed, and only the
  line's own earlier version is kept.
- A line's folder is named by its full ID, so the move changes the path
  of Python installed for everyone from
  `/applications/org.python.python/bin/python3` to
  `/applications/org.python.python@3.15/bin/python3`. An Ansible
  inventory that names the old path names the new one after the move; ob's
  Ansible test and the handbook name the line's.
- An app's entries in a person's keyring, kept under its ID, stay under
  the old ID after a move: bundled cannot rename them without the
  person's unlocked keyring (deferred; a Python bundle keeps none).
- Packages installed with `pip install --user` are per version, in
  `~/.local/lib/python3.X`, so the lines never see each other's.
- `bundle history` of the old ID does not show the move; that of the line
  does.
