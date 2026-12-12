<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1024. windowd gives every app the person's look in a protocol, and an app reads nothing else

- Status: Accepted
- Date: 2026-12-12

## Context

A person chooses how the desktop looks and speaks: a scheme, a window
color, the size of text, whether anything moves or lets the desktop show
through, a language, and the units of measure and temperature. The
window server keeps those choices and draws its own frames with them
(ADR 0871, ADR 0888). An app that draws its own window needs the same
choices, and it needs the colors, spacing and sizes the design gives
the controls of a window.

The systems before Dukovo have each app read them where it can: a
settings file, an environment variable, a theme directory, a portal on
a bus. Each of those is a place an app has to be allowed to read, a
change reaches an app when it next looks, and two toolkits read the
same choice two ways. An app confined to its own files (ADR 0843)
has no settings file to read at all.

## Decision

- **A Wayland protocol of Dukovo's own, `dukovo_look_v1`.** Every app
  may bind it. The window server sends each event when the app binds
  and again when its value changes, each batch ending with `done`,
  so an app applies one change of the person's at once.
- **The look is the scheme, the window color, the text size, what to
  reduce, the renderer, the desktop's style, the languages, the formats
  and the units.** The languages of an app begin with the language the
  person chose for that app, which the window server knows by the app's
  ID from the connection.
- **The tokens of the design come in a file.** The `tokens` event
  carries a memory file of the table of the person's scheme in a
  compact text form: a first line naming the version, then one line
  for each token, a name and a value. Colors are `#RRGGBBAA`, lengths
  are logical pixels and durations milliseconds. An app that reads the
  table refuses a file that is too large, has another first line or has a
  value of a kind it does not know, keeps names of a later version, and
  uses its built-in value for any token the table lacks.
- **The theme file holds the tokens.** The tables `[app]`,
  `[light.app]` and `[high-contrast.app]` of a theme carry them, laid
  over the dark scheme key by key as the other tables are. The crate
  `dukui-tokens` names every token, reads and checks the tables, and
  writes and reads the compact form; the window server reads the
  theme through it, so a wrong key is said by file and key.
- **An app reads nothing else of the look.** It reads no settings, no
  environment variable and no theme file for it.

## Alternatives

- **Each toolkit reads windowd.json and the theme.** An app would need
  to read the files, would not hear a change until it looked again, and
  every toolkit would parse them its own way.
- **A bus of settings, as D-Bus portals have.** Dukovo has no bus in
  the desktop, and the settings would be open to every program of the
  person's.
- **One event for each token.** A scheme's table is some eighty values;
  as events they would grow the protocol with every token the design
  adds, and a program could hear half of a change.

## Consequences

- A change of the person's look reaches every app that listens at the
  same time, in one batch, with nothing to poll.
- The window server parses nothing an app sends, and sends each app
  a file of its own, so an app cannot change what another reads.
- A token the design adds is a line in the theme file and the crate
  `dukui-tokens`; the protocol does not change. A program that
  does not know a token ignores it.
- The window server learns the person's languages and units. They come
  from the sign-in's environment until the installer records the
  language, and `windowd.json` has keys for them (`locale.*`).
- The tokens' text and ground pairs are held to the contrast of WCAG
  2.2 by a test in `dukui-tokens`, in each scheme.
