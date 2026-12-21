<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1037. Dialogs attach to their windows with xdg-dialog-v1

- Status: Accepted
- Date: 2026-12-21

## Context

A dialog belongs to the window that asked its question. If the window
server knows that, it can keep the dialog over the window, move and
minimize them together, and stop the window from taking input that the
question should answer first. If it does not, each program must fake
those rules with a window of its own, and the result differs from app to
app.

xdg-shell's `set_parent` says which window a toplevel is a dialog of.
xdg-dialog-v1 adds `set_modal`, with which a program says that the
parent must wait for the answer. Popups are a different matter: a menu,
a list or a tooltip is an xdg popup, placed by the window server against
the screen, and belongs with the decision about where the pieces of a
window are drawn (ADR 1038 for menus).

## Decision

- **A DukUI dialog is a toplevel with a parent.** `.dialog(Option<Dialog>)`
  opens a surface of its own, sized to its content, that names the
  window as its parent and, when modal, calls `xdg_dialog_v1.set_modal`.
  windowd offers `xdg_wm_dialog_v1` through Smithay's `XdgDialogState`.
- **A modal dialog with a parent is attached** (`Shape::Attached`).
  windowd draws no frame around it and places it under the parent's
  title bar, in the middle of the parent's width, on the parent's screen.
  Its configure carries no size, since the program chooses it, and it is
  never maximized, fullscreen or tiled. DukUI draws the sheet's edge
  itself.
- **The parent is veiled and takes no input.** While the dialog shows,
  the parent's content is dimmed with black at 110 of 255. In high
  contrast it is hatched instead: stripes 8 px apart, each 2 px of black
  with 1 px of white beside it, so that the hatch shows on any content.
  The parent hears neither the pointer nor the keys; a click on it gives
  the keyboard to the dialog, and the parent has it again when the dialog
  goes. The parent's frame still works, and so do windowd's own keys and
  every other window.
- **The dialog family moves together.** A dialog stays above its parent,
  and moves, minimizes, restores and closes with it, and goes to another
  desktop or screen with it: a shortcut that acts on the window the person
  works in acts on the parent when that is a modal dialog. A dialog first
  shows on its parent's desktop. When the parent goes first, its dialogs
  become dialogs of the parent's own parent, as xdg-shell has it; with none,
  a modal dialog is a window with a frame of windowd's.
- **A popup is placed against the whole screen.** windowd has no work
  area apart from the screen, so a popup that is flipped or slid lies
  within the screen its window is mostly on, whatever panels cover.
- **Focus follows the dialog.** DukUI puts the keyboard in the dialog's
  first text field, else its default button, and gives it back to where
  it was when the dialog closes. Where that was is the focus as the
  dialog opened, or, when the dialog was opened by an item of a menu
  that closed in the same moment, where the menu would have given it
  back. A popup that closes while a dialog opened after it holds the
  focus, as windowd ends a popup's grab when a dialog takes the keyboard,
  leaves the focus in the dialog and hands where it would have given it
  back on to the dialog. The surfaces are kept in the order they opened,
  so Escape and a press always reach the newest. DukUI itself refuses
  input to the window behind a modal dialog, and to the surfaces opened
  before it, as windowd does: the pointer, the screen reader's requests,
  and the window's shortcuts and access keys.

## Alternatives

- **A dialog drawn inside its window's own surface.** It could not leave
  the window, and windowd could not tell the dialog from the content, so
  it could neither veil the window nor keep a dialog with its parent when
  the parent moves.
- **xdg-foreign.** It names a window of another program as a parent,
  which dialogs of the same program never need, and DukUI's choosers are
  windowd's own.
- **A frame of windowd's around the dialog.** The spec's attached sheets
  have none, and a frame would show a second title bar for a window that
  has no title to read.

## Consequences

- Every program that sets a parent and a modal dialog gets the same
  behavior, DukUI's or not.
- A dialog is a window the person can reach with the window list, and the
  window server's own keys still work while one is open.
- A parent that is veiled shows no change in its content until the dialog
  goes, so it must not be the only place that shows progress of what the
  dialog asked for.
- A popup is not kept out of a panel that covers part of the screen
  until windowd has a work area (docs/deferred.md).
