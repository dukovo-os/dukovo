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

## Consequences

- A bundle with a window shows on the desktop without any change.
- A manifest with `entries` needs a Dukovo that reads it: an earlier one
  refuses the reserved name.
- A launcher's words are in one language: the list is asked for by an
  account, which names no language.
