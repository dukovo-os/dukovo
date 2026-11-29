<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0861. The terminal draws its tabs in the region of its title bar, and names only what they take

- Status: Accepted
- Date: 2026-11-29

## Context

A program may draw a part of its window's title bar, between the
window's icon and its buttons, by `dukovo_title_bar_v1` (ADR 0720):
it is told the bar's height and the columns windowd keeps at each end,
and names a rectangle, its region, in which the pixels and the pointer
are its own. windowd keeps the frame, the icon, the buttons and a
strip to move the window by, so that no program can leave a window
without them. A person may give any application's windows windowd's
whole bar instead (`windowd.json`, the window's menu).

The terminal is the first program to use the protocol for what it was
made for: tabs. Three things had to be settled: how much of the bar
the region is, what the terminal does when the bar is not shared, and
how a person moves a window whose bar is full of tabs.

## Decision

- **The tabs lie in the bar's rows**, from the column windowd leaves
  at the left to the one it keeps at the right. A tab is as wide as
  its name needs, between 96 and 220 pixels; when the tabs do not fit
  they narrow, and when they do not fit at 96 pixels the row scrolls,
  with an arrow at each end.
- **The region is what the tabs take, and no more.** The terminal
  names the rectangle from the first tab to the end of the `+` after
  the last one, in the rows the tabs are drawn in, and names it anew
  with the commit that draws a row of another width. The rest of the
  bar stays windowd's: a press there moves the window, a double click
  maximizes it, and the right button shows the window's menu, as on
  any window.
- **Between and above the tabs the terminal moves the window too.** A
  press in the region that is on no tab starts the window's move
  (`xdg_toplevel.move`), so the 3 pixels between two tabs are not a
  dead strip in a row a person drags by.
- **The pixels of the region that are not a tab's are see-through.**
  The bar shows through them (ADR 0862), so the row has the window's
  colour, of the window in front or not, without the terminal knowing
  windowd's looks.
- **A tab carried along the row is drawn 3 pixels higher**, and the
  region is that much higher for as long, within the bar's rows.
- **With windowd's whole bar, the tabs lie in a row of the terminal's
  own** beneath it, 35 pixels high, with a ground of its own and a
  line under it. The terminal follows the `bar` event whenever it
  comes: the person's choice takes effect in an open window.
- **The window's title is the name of the tab in front**, which
  windowd's whole bar shows, and which the list of windows shows
  either way.

## Alternatives

- **The whole of what windowd leaves as the region**, as a browser's
  header bar. The terminal would then have to draw the bar's ground
  itself, in windowd's colours, and move the window from everywhere
  in it; and a window with one tab would have a bar that answers the
  right button differently from every other window's.
- **Tabs under the bar always.** No protocol needed, and a row of the
  screen lost in every terminal window, which is the reason the
  protocol is there.
- **The terminal draws its own frame** (client-side decoration).
  windowd refuses it for every program (ADR 0720): a hung program's
  window must still move and close.

## Consequences

- A terminal window is as high as any window with the same text: the
  tabs cost no row.
- The terminal draws nothing of the bar but its tabs, so a new look of
  windowd's (step 7) changes the bar around them and under them
  without a change to the terminal.
- The region changes with the number and the names of the tabs. It is
  double-buffered with the surface, so the bar and the tabs change in
  one frame.
- In a window narrower than its tabs and the strip windowd keeps, the
  row scrolls; the window is never narrower than 240 pixels.
