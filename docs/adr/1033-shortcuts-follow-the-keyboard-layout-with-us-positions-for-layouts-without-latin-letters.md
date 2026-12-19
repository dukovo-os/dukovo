<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1033. Shortcuts follow the keyboard layout, with US positions for layouts without Latin letters

- Status: Accepted
- Date: 2026-12-19

## Context

A shortcut such as `Ctrl+Z` is a letter, and the person knows it by the
letter printed on the key. On a French or a German keyboard that key is
not where the US layout puts Z, so a shortcut matched by the key's
place would take the wrong key. A layout with no Latin letters, such as
Russian, Greek or Arabic, types none, so a shortcut matched by the
character would never fire there. Games want the opposite: movement keys
under the same fingers on every layout.

## Decision

- **A shortcut's letter is matched against the character the key types
  on the person's layout**, as xkbcommon reports it, with Shift and the
  other modifiers left out of the comparison, so `Ctrl+Z` is the key
  labeled Z on a French or a German keyboard.
- **A layout without Latin letters** matches the key's Latin letter on
  the US layout instead, as the terminal does (ADR 0863). The platform
  gives that letter beside the typed one in each key event, so a
  shortcut keeps working while the person's layout is Russian.
- **A key that types nothing** (a function key, an arrow, Escape) is
  matched by its name.
- **Games read keys by their place.** `KeyEvent::code()` names the
  key's place on the keyboard and is what a canvas or a GPU view reads,
  so movement keys sit under the same fingers on every layout. A
  shortcut never reads it.
- The person's own bindings and a global shortcut (ADR 1087) are
  matched the same way.

## Alternatives

- **Match by place everywhere.** Gives French and German keyboards a
  Ctrl+Z on the wrong key, which the person cannot find by its label.
- **Match by character alone.** Leaves the person who types in Russian
  with no shortcuts at all.
- **A per-app choice.** Every app would decide again, and no two would
  agree.

## Consequences

- A person who switches layouts finds each shortcut on the key labeled
  with it, and keeps their shortcuts while typing in a script without
  Latin letters.
- A shortcut written with a punctuation key follows the layout too, so
  two commands that the US layout keeps apart may take one key on
  another layout; a clash found at run time resolves by nearness, as any
  dispatch does.
- Tests set the layout (`app.set_layout(..)`) to check a French and a
  Russian keyboard.
