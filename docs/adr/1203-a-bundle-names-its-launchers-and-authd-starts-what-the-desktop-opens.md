<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1203. A bundle names its launchers, and authd starts what the desktop opens

- Status: Accepted
- Date: 2026-12-23

## Context

The desktop needs to show the apps a person has, find them by name, and
start them. A bundle's manifest names programs and commands, which are
not apps: a program may be a helper, one program may be several apps, and
neither says what a menu shows. The system's own apps, such as the
terminal, are commands of the image and in no bundle. The name `entries`
is reserved in manifests for this and for the files and links an app
opens (ADR 0760).

## Decision

- **`entries.launchers` in manifest version 2**, a preview until 1.0.0. A
  launcher has an ID, a name, a summary, a program of the bundle with
  arguments, an icon, keywords, whether it runs in a terminal, and tasks,
  each bounded. `entries.opens` and `entries.types` stay reserved.
- **A bundle that shows windows and names no launcher gets one**, made
  from its first program when the manifest is read. The file is not
  rewritten.
- **The system's own are files of the same keys** in
  `/system/resources/launchers/`, TOML as their neighbors there are, with
  `program` a command of the system's and `listed: false` for those the
  menus do not list.
- **bundled gives the desktop the bundles' launchers** (`launchers`, with
  `follow`) and their icons as descriptors (`launcher-icon`). The
  launchers crate holds the form both sides read.
- **authd starts them.** The desktop asks authd to open a launcher by its
  ID, and authd starts the app, as it starts every app of a session
  (ADR 1098), so that no program of the desktop's makes an app's process.
- **A person has launchers of their own, for commands of theirs.** They are
  files in `~/.local/share/launchers`, which the person or Settings writes,
  and a line in the Run box is a command as well. No list of the system's can
  hold what a person may run, so these go the whole way as a command:
  desktopd names it, windowd and sessiond pass it on, authd has it started.
  It gains nothing by that, since it runs as the person, who can run it in a
  terminal. What must not happen is that something other than the person has
  it started, or that it becomes another on the way:
  - windowd takes the request from the desktopd that it started alone
    (ADR 1201), and only with the serial of the person's own press or key.
    What starts at a sign-in has no serial: windowd reads the launcher's file
    itself then, and starts only what stands there.
  - The command is in a memory file sealed against every change, with bounds
    that each reader checks again, so that what was looked at is what starts.
  - windowd, and sessiond after it, start it only in the session that shows
    and is not locked. authd takes the request from sessiond alone.
  - `login --run` becomes the command, as the person and in their session: it
    enters the folder and finds the program with their rights and never with
    root's. No shell reads the words. The administrator's rights come from
    elevate(8) alone, which has the secure screen ask.
  - An app in a sandbox writes none of the files that such a command comes
    from, with the permission `files.home` either (ADR 1214).

## Consequences

- A bundle with a window shows on the desktop without any change.
- A manifest with `entries` needs a Dukovo that reads it: an earlier one
  refuses the reserved name.
- A launcher's words are in one language: the list is asked for by an
  account, which names no language.
- A program that the person runs outside a sandbox can write a launcher of
  theirs, as it can write their shell's start-up files.
