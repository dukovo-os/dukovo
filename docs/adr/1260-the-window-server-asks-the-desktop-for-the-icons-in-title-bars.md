<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1260. The window server asks the desktop for the icons in title bars

- Status: Accepted
- Date: 2026-12-24

## Context

The desktop's design has each app's own icon at the start of its title bar:
the folder for files, the prompt for a terminal. windowd draws the bar and
had no icon to draw there but one for windows in general, the same in every
bar.

The icons are drawings in SVG, from the system's folder and from people's
bundles. Reading one takes a parser and a renderer for a format that anyone
who makes a bundle writes. windowd holds every program's input, and when it
ends the session ends with it. It decodes no picture file: the pictures
behind the windows come to it as pixels from desktopd (ADR 1202).

desktopd reads the icons already, for the taskbar and the Super menu, and is
started again if one of them ends it (ADR 1201). It does not know how large
a title bar's icon is, though: that is the theme's, times the size the person
chose and the scale of the screen that the window is on.

## Decision

- **windowd asks.** `dukovo_shell_windows_v1` has the event
  `icon_wanted(app, side)`: an app has a window, or is about to, and its title
  bar has room for an icon of so many pixels. desktopd answers with
  `set_icon`, the pixels in a sealed memory file, or with `no_icon`. Each size
  is asked for once for as long as the app has a window.
- **desktopd gives an icon again when it is another**, at every size it was
  asked for: after an update of the bundle, or when a launcher appears.
- **No window waits.** The general icon shows until the app's own is there,
  and stays for an app that has none, a program that no launcher started, and
  a desktop without desktopd. windowd asks as the app's first window is set
  up, before its program has drawn anything, so that the icon is most often
  there with the window. At a size that was not given yet, the icon at
  another size stands in for it, resized.
- **windowd keeps what it asked for and nothing else.** The file must be
  sealed and hold the picture whole, or desktopd's connection ends. An icon
  for an app without a window, or of a size that no title bar has, is passed
  over before a pixel is read: it is no fault, since the window may have
  closed while the icon was drawn. An icon is at most 512 pixels wide, and an
  app has 16 sizes at most.
- **The icons go with the app's last window, and not with desktopd.** The next
  desktopd is asked for all of them anew, and meanwhile the bars stay as they
  are.
- **Whose icon it is comes from who started the program** (ADR 1200), never
  from what the program calls itself. The window of an elevated program has
  the shield, and no icon is asked for.
- **It shows wherever windowd draws the bar or stands in for the window**: in the
  bar of a maximized window, in the pictures of the windows (ADR 1215), and on
  the tile of a window that is offered a place beside a snapped one.

## Alternatives

- **desktopd gives the icons without being asked**, as an app's first window
  opens and when the theme or a scale changes. It would have to know the
  theme's sizes, the person's choice of size and each window's screen, and to
  follow all three as windowd does. Where the two differ the icon would be
  scaled, or missing.
- **A decoder in windowd.** One bad icon in a bundle could end the session.
- **A decoder in a process that windowd starts.** desktopd is one already.
- **xdg-toplevel-icon**, by which a program gives the icon of its own window.
  A program could then look like another in its title bar.

## Consequences

- A title bar draws from pixels windowd holds: a frame reads no file and copies
  no icon.
- An app whose program is started by hand in a terminal has the general icon,
  as it has on the taskbar.
- Each icon is drawn once more than for the taskbar, at the title bar's size.
