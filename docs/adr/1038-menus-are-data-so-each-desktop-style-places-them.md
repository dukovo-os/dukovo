<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1038. Menus are data, so each desktop style places them

- Status: Accepted
- Date: 2026-12-21

## Context

The desktop styles (Horizon, Zenith, Quadrant and Meridian) put menus in
different places: a bar at the top of the window or of the screen, a
button's drop-down, a context menu at the pointer. An app that built its
menus out of widgets would have to know where each style wants them; an
app that describes them as data does not.

A menu's items also depend on the window: whether Copy can run depends on
the focus, and the Edit menu's items depend on what the focused field
handles. The app cannot know that when it builds its view.

## Decision

- **A menu is data built in `view`.** `menu![title, entries...]` makes a
  `Menu`, `context_menu![entries...]` a menu with no title, `menu_bar![..]`
  the bar of a window's menus. The entries are `menu::item(command)`,
  `menu::check_item(value, make)`, `menu::radio_items(value, make)`,
  `menu::separator()`, `menu::submenu(label, method)` and `submenu![label,
  entries...]`; an `Option` of an entry leaves it out when `None`. An item
  takes its label, icon and shortcut from its command, and a standard
  command (`Standard::Copy`) goes to the nearest offer.
- **The standard menus are written with their module.** `menu::file!`,
  `edit!`, `view!`, `format!`, `window!` and `help!` hold the standard
  entries the window can answer, then the app's own.
- **Submenus are built when they open.** A submenu names a method of the
  component; DukUI calls it when the submenu opens and again while it stays
  open if the view is built again, so a long list is never built unseen.
- **Elements open menus.** The menu bar, `menu_button(label, menu)`,
  `split_button(command, menu)` and the modifier `.context_menu(method)`
  show their menu as a grabbing popup surface of the window, placed
  against the element (against the pressed point for a context menu); the
  window server flips and slides it. A context menu opens with a
  secondary press, the menu key or Shift+F10.
- **The window resolves what only it knows.** The host answers, for the
  standard commands and the standard menus, which the focused widget
  handles and whether each can run, and builds the menus a component's
  methods give, and asks the state of every command item. An item that
  cannot run is shown unavailable and read as disabled with its reason; the
  keys pass over it and pressing it says why.
- **The keys are the same in every menu.** F10 and Alt pressed alone open
  the bar; the arrows move among items, Left and Right between menus or
  into and out of a submenu (swapped in a right-to-left window), Home and
  End go to the ends, typed letters to the next item that starts with
  them, Enter runs the item, and Escape closes the last menu. The focus
  goes back to where it was.

## Alternatives

- **Menus built from widgets by the app.** Each app would place them, so a
  style could not move them.
- **Menu bars of the window server's, sent over a protocol.** No protocol
  carries what the menus here carry, and a program's menus would not
  follow its own commands' states.

## Consequences

- A style that places menus differently changes DukUI's openers, not the
  apps.
- A menu is tested by reading the tree: items are nodes with the roles of
  menus, so the same tests and the screen reader see what a person sees.
- The reader's nodes of a popup are in the parent window's tree (docs/deferred.md),
  so a driver that clicks a node's center lands wrong for a menu's items.
