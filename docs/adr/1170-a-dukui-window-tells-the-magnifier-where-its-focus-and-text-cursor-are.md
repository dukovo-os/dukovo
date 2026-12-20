<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1170. A DukUI window tells the magnifier where its focus and text cursor are

- Status: Accepted
- Date: 2026-12-20

## Context

The magnifier's view follows the thing with the keyboard and the text
cursor (ADR 0886). A program says where they are with the request
`spot` of `dukovo_accessibility_v1`, which the window server asks for
only while its view follows one of them (ADR 0880). The terminal says
where its cursor is; no DukUI window said anything, so a person who
magnifies lost the field they typed in as soon as it left the view.
DukUI's design leaves the magnifier to the window server and gives the
toolkit one part: telling it where the focus and the caret are
(sections 17.6 and 17.7).

## Decision

- **Every DukUI window says both places, with no code of the app's.**
  After each turn of its loop, once the window is laid out, the host
  takes the place of the control with the keyboard and the caret of
  that control, when it takes typed text, from the tree it laid out.
- **In the window's points, as the input method is told the caret.**
  The person's text size is in them and the window's scale is not, so
  the window server needs no word of the toolkit's units. A place is
  cut to the window; a caret, a line with no width, is a point wide.
  A control that takes no text has no caret, and a window with no
  focus has neither: the request says nowhere with a place of no size.
- **The platform keeps what it was told and sends it only while it is
  asked.** The host tells the platform when either place moved; the
  platform sends what changed while the window server wants the spot,
  and, when it begins to, both places unasked, as
  `dukovo-accessibility(7)` says a program does. An app whose person
  does not magnify sends nothing.
- **The headless platform keeps them too,** so a test reads what the
  window server would be sent.

## Alternatives

- **The places from the accessibility tree.** The tree is built only
  while a screen reader listens; a person who magnifies often has none.
- **Sending every frame.** The window server would move its view back
  to the caret after each pointer motion that took it away.
- **A spot for each focused element of a popup or a list's row.** The
  focus place is the control's own, which for a list is the row with
  the keyboard; nothing more is needed while popups are drawn in the
  window.

## Consequences

- A DukUI app is followed by the magnifier as the terminal is. A test
  of windowd shows the view going to a DukUI window's field and then
  to its caret.
- Places are as of the last layout; a list the render thread scrolls
  between layouts is followed when the UI thread next lays it out.
