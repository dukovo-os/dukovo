<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1074. Every DukUI interface can be driven with a controller: spatial focus, standard buttons, controller bindings for commands, and couch mode as an idiom of its own, apart from the width classes

- Status: Accepted; built in part: the `gamepad` attribute of a command is recorded and checked (Phase 23a, 3a), and the width classes with the couch idiom (`system::size_class()`, `system::idiom()`, `adaptive(..).couch(..)`, 4b); a command run by its binding comes with the controller itself in Phase 45
- Date: 2026-12-19

## Context

A game controller drives a game, and it should drive a settings page, a
menu and a dialog as well, as a keyboard does: a person on a sofa with a
controller in hand cannot reach for a mouse. If each app mapped its own
buttons, no two would agree on which button confirms or goes back, and a
new controller would need work in every app. The couch is also a way of
using an interface that differs from a small window in more than width:
targets are larger and farther apart, and there is no pointer.

## Decision

- **Every interface can be driven with a controller.** The system reads
  each controller in one standard layout, the one SDL's gamepad mappings
  define, and the focus moves spatially: a direction reaches the nearest
  control that way, not the next one in reading order.
- **A command may bind a standard button.** `#[command(gamepad = ..)]`
  names the buttons of the layout (`South`, `LeftShoulder`, `DpadUp` and
  the rest) that reach the command, as `shortcut` names keys. A button
  runs the command's nearest offer and is checked and rebound as a
  shortcut is.
- **Couch mode is an idiom of its own**, apart from the width classes:
  `system::idiom()` says `Couch`, and a view may lay itself out for it
  with `.couch(..)`.

## Built

- **Phase 23a, PR 3a: the `gamepad` attribute.** The derive parses it, the
  commands folder records it (*dukui-commands*(5)), and both refuse a
  binding that is no button of the standard layout, a system button such
  as `Guide`, a shoulder or a trigger alone (they page and switch tabs in
  every app, so a chord holds one, as `LeftShoulder+West`), and the same
  binding on two commands of an enum, as a shortcut clash is refused.
  `Attributes::gamepad` carries it at run time, and the shortcuts window
  lists a command's controller binding beside its keys. No controller is
  read, so nothing runs a command by a button yet.
- **Not built.** `system::idiom()` says `Desk` on every desk, and a
  test sets `Couch` with `TestApp::set_idiom`, which gives text at 175
  percent. Running a command by its binding, spatial focus, the
  controller's input, the person's rebinding, couch mode's larger targets
  and couch mode itself wait for Phase 45 with the game session.

## Alternatives

- **Each app maps its own buttons.** No two apps would agree, and the
  person could not rebind a button once for all of them.
- **Treat a controller as a pointer.** Makes every control a small target
  to aim at with a stick, which is the opposite of what a controller is
  good at.
- **Couch mode as a very wide window.** Misses the larger targets, the
  lack of a pointer and the distance to the screen, which are not width.

## Consequences

- A command's controller binding is recorded and checked from the start,
  so the commands folder of an app written now needs no change when the
  controller arrives.
- Until Phase 45 an app cannot be tested with a controller.
