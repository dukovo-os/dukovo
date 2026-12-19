<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1031. Commands have lasting IDs in the commands folder, labels from Fluent that may select on the command's arguments, and go to the nearest offer

- Status: Accepted
- Date: 2026-12-19

## Context

Every change in a DukUI app is a command (ADR 1022), and many things
besides buttons reach commands: shortcuts, menus, the command palette,
access keys, a screen reader's actions, voice control, scripts and
clients. A shortcut or a menu item has no button to say which note to
delete or which message to reply to, so something must supply the
command's arguments. Each surface also needs the command's name, in
the person's language, and a name that stays the same from one release
to the next, since the person's own key bindings, a script and a client
refer to the command by it.

## Decision

- **A command has a lasting ID.** The derive writes it as the group and
  the variant's name in kebab case (`notes.rename`), and the commands
  folder of the app's source records it with the command's arguments
  and attributes (*dukui-commands*(5)). The standard commands have the
  fixed IDs of *dukui-reserved*(7) (`edit.select-all`). The person's
  key bindings and a client's calls name commands by ID alone.
- **Its label comes from Fluent**, from the message the command names.
  The message may select on an argument's value, so "Delete 3 Notes"
  and "Delete Note" are one message and the plural and gender rules of
  the person's language apply to it.
- **A command goes to the nearest offer.** Every control and menu item
  in a view offers its command with its arguments, and `.offer` offers
  one with no control. A key, an access key or the palette takes the
  nearest offer: first the elements on the focus path from the focused
  element outward, then the rest of the window's view in view order. A
  command with no arguments needs no offer: the nearest component on the
  focus path that declares it takes it, else the model that does. The
  nearest offer decides: when it is unavailable the command does not
  run, the reason is said, and no offer further out is tried.
- **Keys reach commands in a fixed order.** A widget that takes keys
  first, then a text control's own editing keys, then the shortcuts of
  the commands by nearness, then DukUI's own commands, then the window,
  whose Tab and arrows move the focus. A shortcut is one chord or a
  sequence of two (`Ctrl+K Ctrl+C`). A shortcut on a command whose value
  is a `bool` flips the value its control shows, and `bind` fixes a
  variant's value for a shortcut and takes its other fields from the
  nearest offer.
- **The desktop style gives the standard commands their keys.** DukUI
  holds one table of them for Horizon (`interface/keymap.toml`), checked
  for two commands on one key and for keys windowd keeps. An app cannot
  change a standard command's key. The person's bindings replace the
  keys of a command by its ID, and apply over an app's own shortcuts and
  the standard ones.

## Built

The IDs, the folder, the labels, the offers, the nearest-offer rule, the
key routing, sequences, `bind`, the Horizon keymap with the layer for the
person's bindings (`Keymap::with_bindings`), and the standard commands'
declarations come with the input and commands pull request (Phase 23a,
3a). The bindings themselves are read from the person's settings when
Settings writes them, in Phase 27; until then tests and a hand-written
file are the only source. Menus draw the offers from 4b, where access
keys in them come too.

## Alternatives

- **Shortcuts attached to the control that shows them.** A command with
  a shortcut and no control in the window could not be reached, and a
  shortcut would act on whatever its control was made with, not on what
  the person is working in.
- **Dispatch by the command's type alone.** Cannot tell which of two
  lists' selections a Delete is for.
- **A label as the command's ID.** Changes with the language and with
  every rewording, and breaks the person's bindings and scripts.

## Consequences

- A shortcut, a menu item, the palette and a screen reader's action run
  exactly what the control in the view would, with the same state and the
  same reason when the command cannot run.
- A command's ID is a contract: renaming one is a change the commands
  folder shows in review and that breaks bindings made to it.
- A view that offers a command with different arguments at two nearby
  elements gets a debug-build warning, since the inner one silently wins.
