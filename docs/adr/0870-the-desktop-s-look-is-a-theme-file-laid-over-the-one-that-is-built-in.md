<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0870. The desktop's look is a theme file laid over the one that is built in

- Status: Accepted
- Date: 2026-11-29

## Context

Every size and colour of a window's frame came from one table in the
`window-frame` library (ADR 0719), written in Rust. That served one
look. Release 1.1 brings a light scheme, a high contrast one, a window
colour of the person's choosing and, later, looks made by other
people. A table in the source cannot be changed without building
windowd, and what the boot tests draw on the host has to be the same
table to the byte.

## Decision

- **A theme is a TOML file.** It holds every size and colour of the
  frame and of what windowd shows over the windows: the menus and
  lists, the banners, the tips. Nothing in the library or in windowd
  holds a size or a colour of its own.
- **One theme, `dukovo`, is built into windowd**, from
  `window-frame/themes/dukovo.toml`. The same file is installed at
  `/system/resources/themes/dukovo.toml` for a person to read and to
  copy from. windowd draws with the built-in text whatever is on the
  disk: a desktop never fails to start for want of a theme.
- **A person's settings name a theme** (`look.name`, windowd.json(5)).
  windowd looks for `NAME.toml` among the person's themes
  (`~/.config/windowd/themes`), then the system's
  (`/system/resources/themes`), and reads the first it finds. A name
  is small letters, digits and hyphens, so that it names a file in
  those two folders and nowhere else.
- **The file found is laid over the built-in theme key by key.** A
  file of three keys changes three things, and a theme written for
  this release still draws everything a later release adds. A file
  named `dukovo` is laid over the built-in theme too.
- **What a file has wrong is refused by name, and the built-in value
  stays**: a key the theme does not know, a colour that is not
  `#RRGGBB` or `#RRGGBBAA`, a size outside its range. windowd says
  each in its log with the file's name and the key's, as it does for
  a settings file (ADR 0722), and goes on.
- **The file is read when windowd starts and again with the settings**
  at SIGUSR1. Every frame, panel and banner that shows is drawn anew.
- **The layout of the file** is the dark scheme at the top, the tables
  `[light]` and `[high-contrast]` with what differs from it (ADR
  0871), `[designed]` and `[colours]` for the window colour (ADR
  0872), `[fonts]` and `[text]` for the words (ADR 0873). It is
  written out in windowd-theme(5).

## Alternatives

- **Keep the table in Rust and add a scheme parameter.** Three
  schemes would have been three tables in the source, and a look of
  another person's a patch to the library.
- **A theme replaces the built-in one whole.** Every theme would have
  to carry every key, and would draw nothing for a key added after it
  was written.
- **CSS, or a format of the UI kit's.** The kit is a later release
  (1.4); the frame's table is flat, and TOML is what the system's
  other files are written in (ADR 0216).
- **Read the installed file and fail without it.** An image without
  the file, or with a broken one, would have no desktop.

## Consequences

- A look is changed with a text editor, and tried by sending the
  desktop SIGUSR1.
- The boot tests draw on the host from the same text windowd has
  built in, and lay the same file over it when a test has one.
- A theme can make a frame hard to use: sizes are held to ranges, and
  the title is kept readable by the colour rule (ADR 0872), but a file
  may still choose colours a person finds poor. It is the person's
  file.
- The keys are an interface from this release on. A key is added and
  never given another meaning; a file with a key a later windowd no
  longer knows is told so in the log and draws with the rest.
