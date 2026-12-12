<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1022. An app is components and models, and every change is a command

- Status: Accepted
- Date: 2026-12-12

## Context

DukUI (ADR 1021) needs one way for an app to hold its state and change
it, the same in Rust and in every language that calls DukUI. Whatever it
is, the same changes must also be what a person's undo reverses, what a
script or a client of the app runs, what the accessibility tree offers,
what the menus and the command palette list, and what a test drives.

Three shapes were weighed. Retained widgets with callbacks, as in GTK and
Qt, put state in the widgets and change it from closures anywhere, so
undo, scripting and tests each need their own path to every change.
Signals that update derived values and run effects by themselves, as in
several web kits, spread a change over code that runs when the kit
decides, which is hard to replay, to test and to undo. A view that
describes plain state, and a single place where commands change it,
keeps every change in one function with a name and a value.

## Decision

- **A component is plain state, a `view` and a `run`.** `view` takes
  `&self` and returns elements that describe the screen; it has no
  effects. `run` takes one command and is the only place the state
  changes. Effects outside the state (tasks, windows, focus, sending to a
  model) are asked of `Cx`, which applies them after `run` returns.
- **Every change is a command that names what it acts on.** A command is
  a value of the component's or model's command type, with an ID, its
  arguments, the uses it declares and an optional reply. The same value
  is what a control holds, what the palette and menus list, what a
  script or client sends, what undo records and what a test sends.
- **Data that several windows share lives in models.** A model is state,
  its own commands and a `run`, with no view. The app's one model of a
  type is made in `main`; others are made with `Shared::new` and live as
  long as their handles. Only a model's own commands change it; views
  read it, and DukUI rebuilds exactly the views whose last description
  read the model that changed.
- **No signals.** There are no values that recompute themselves and no
  effects that run on change. A component learns of a model's change
  through a subscription that delivers a command, before any view.

## Consequences

- Undo, scripting, accessibility actions, menus, the palette, replay and
  tests all go through one path, so a change that works for one works for
  all, and two windows cannot race to change shared data.
- Each command's chain carries its origin, so the network, file and
  device uses a command declares can be checked and marked in one place.
- The runtime decides when views are described and rebuilds only the
  component that ran, its holders, its parts and the readers of a changed
  model, so views stay cheap without memoizing by hand.
- An app writes a command type for each component and model, and
  `#[derive(Commands)]` writes the boilerplate. State that only one
  widget needs (a cursor, a scroll position) stays in the widget.
- DukUI's design, sections 8 and 9, gives the full rules; the runtime in
  the `dukui` crate implements them.
