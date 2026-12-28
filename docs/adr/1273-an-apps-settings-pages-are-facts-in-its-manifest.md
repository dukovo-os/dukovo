<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1273. An app's settings pages are facts in its manifest

- Status: Accepted
- Date: 2026-12-28

## Context

Every choice is to be a page in Settings, also the choices of an app. An app that drew
inside the window of Settings could draw a page that looks like one of the system's, ask
for a password there, or say that something is off which is on.

A page of an app must also show while the app does not run, be found by the search, and be
read by an AI client.

## Decision

- **A page is rows of facts**, `entries.settings` of manifest version 2: headings, switches,
  numbers between bounds, choices, lines of text and buttons. Settings draws them with its
  own rows, under the app, with the app's icon. A manifest cannot say how a row looks.

- **The build writes them** from `#[derive(Settings)]`, so that a developer says which keys
  stand on which page and writes no kind, bound or label twice.

- **The facts come from the app's `commands/` folder**, which its tests write from the code.
  A setting is a command there already, with its type, range and choices; `[stored.NAME]`
  beside them says the file, the version of its form and the defaults. The labels come from the
  Fluent files. The folder is in the repository, so a review sees what a change does to the
  page. `dukovo pack` runs those tests again for each new program of an app that has a page.

- **What Settings writes must be a value the app takes.** A model with a check of its own has
  no page, and a text has no rule but its length. A page says the version of the stored form,
  so that nobody writes into a file that the app has yet to bring forward.

- **A name that says where a value is kept is one word**: the stored model and the key.
  Neither can name a path.

- **Everything has a bound**: 8 pages, 200 rows, 50 choices, 100 characters of a label.

- **No page takes the name of a page that the system's safety hangs on**, such as Firewall
  or Permissions, in English or in a translation.

- **The words of other languages stand in `translations`**, as every text of a manifest
  does, each under the page's, row's and choice's ID.

- **bundled gives the values and writes them.** An app's folder is closed to the person's
  programs (ADR 1099), and bundled has the manifest that says what a value may be. It gives
  values to Settings alone and takes them from it alone, as authd started it where nothing else
  of the person's can signal it (ADR 1272), and holds each to the row of the version that is
  installed at that moment. So no other program gets at an app's file this way, and a bent
  Settings can set what a person could set there and nothing else.

- **A value is written whole or not at all.** The new file takes the old one's name, under a
  lock that the app takes too as it writes, so that neither loses what the other wrote. A file
  of another form than the manifest's is left for the app to bring forward.

- **The running app hears a change from its file.** DukUI watches the files of the stored models.
  bundled names the keys it set in an extended attribute, `user.dukui.set`, which goes with the
  app's next write. A change of those keys alone begins a chain of the person's, for they made it
  in Settings; any other change of the file stays one of the app's own. The attribute gives nothing
  to a program that could write it: it is in the app's folder already.

- **A button has the app run the command that it names, for a press of the person's alone.** Settings
  asks bundled, which looks that it is Settings and that the version that is installed has the button
  with the command that the person saw. bundled asks the window server, on the link it has for
  permissions (ADR 1270), whether the person pressed it: in an open window of that process, a moment
  ago, once for each press. The window server then tells the app by an event that nobody else can
  have it send, or starts the app as for a key that works everywhere (ADR 1087) and tells it as soon
  as it hears. The person is the command's origin, for it is they who chose it.

- **A value that a setting does not take is the default**, in the app as on the page, each with a
  line in the log: an update may take less than the version before, a smaller range or one choice
  fewer. The settings beside it are what the person chose. Only of a type that derives `Settings`
  is that so: the parts of another stored value may belong together, and one that does not read
  sets its whole file aside.

- **Settings shows an app's page under Apps > Installed apps, never beside its own pages.** The
  app's name and icon stand over it, a search names the app beside what it found, and a title
  that is one of the system's shows as the app's name.

## Ways not taken

- **The command as an argument of the app's start.** Any program of the person's starts an app with
  what arguments it likes, and the app could not tell a press from a script.
- **Settings asks the window server itself.** The window server knows no manifest, and would take a
  command from whatever program calls itself Settings.
- **Only a command that the code marks for it.** The page in the signed manifest is the mark.
- **A call to the running app that says what changed.** The file is there for an app that does not
  run anyway, and two ways could disagree.
- **Asking the running app to write.** It may not run, or hold another value back, and Settings
  would wait on a stranger's program.

- **A surface of the app inside Settings.** It can pretend to be anything.
- **The facts in a section of the program**, as the build reads the names of the commands. A
  derive sees neither what `Default` gives nor the variants of a field's type, which another
  derive has.
- **An app started by the build to print its facts.** A second way beside the tests that write
  `commands/`, code in every app for the sake of the build, and an app for another computer
  than the maker's could not be packed. The tests run there anyway.
- **A pattern that a text must match.** Another language in the manifest, run by the system on
  a stranger's word. A text with rules is a type of its own in the code, and a button here.
- **Numbers with a point in the manifest.** Two readers may round one number two ways. The
  facts count in the last place, and only the stored file has a point.
- **A description that the app gives as it runs.** Nothing shows while it does not, and the
  words are not under the signature.
- **The names of the system's pages in every language in the manifest's reader.** They are
  Settings' words, and change with it. Settings, which has them in the person's language, does
  not show a title that is one there: it shows the app's name in its place.
- **Refusing every name of a page of the system.** An app's own "Notifications" or
  "Display" are what a person looks for.

## Consequences

What does not fit a row, such as a preview or an account to sign in to, is a button that
opens the app. A new kind of row is a new version of the manifest.
