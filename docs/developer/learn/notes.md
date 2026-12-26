<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The Notes app, in nine steps

This tutorial builds a notes app: a list of notes beside an editor, with
menus, shortcuts, undo, and each note kept as a text file. It takes about an
hour.

![The finished app, with one note open](picture:docs/developer/learn/notes/step-8/src/main.rs#library)

## The steps

1. [A window](notes/1-window.md) that says it has no notes.
2. [A list](notes/2-list.md) of notes, one of them selected.
3. [New and Delete](notes/3-commands.md), with buttons, shortcuts and menus.
4. [An editor](notes/4-editor.md) beside the list.
5. [Undo](notes/5-undo.md).
6. [Reasons](notes/6-reasons.md) why a command cannot be used, and words for
   an empty place.
7. [Files](notes/7-disk.md): the notes are kept on the disk, and the app says
   when that fails.
8. [Tests](notes/8-tests.md) that use the app as a person does.
9. [Finishing](notes/9-finish.md): every theme, language and size, then check,
   run and pack.

## What you need

- [Your first app](../../handbook/src/first-dukui-app.md), done: it sets up
  `dukovo` and explains components, commands and messages.

Each step starts from the one before it, so keep one project and change it as
you go. A page shows the parts that change. Files that a step does not mention
stay as they are.

When the commands of the app change, their record in `commands/notes.toml`
changes too. Write it again from the code with:

```sh
$ DUKUI_BLESS=1 dukovo test
```

On Windows, delete `commands/notes.toml` and run `dukovo test`, which writes a
missing record.

To read a finished app next to your own, make a copy of it with
`dukovo new notes-finished --from notes` in the folder where you keep your
projects. It has more previews and tests than the steps show.

Start with [step 1](notes/1-window.md).
