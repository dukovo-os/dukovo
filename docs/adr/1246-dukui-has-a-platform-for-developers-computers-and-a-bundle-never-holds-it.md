<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1246. DukUI has a platform for developers' computers, and a bundle never holds it

- Status: Accepted
- Date: 2026-12-24

## Context

DukUI's apps are windows of windowd's (ADR 1021), and tests run them with
no screen at all. A developer on Linux, macOS or Windows could write and
test an app and see it only on a Dukovo computer or on the test machine
(ADR 1243). Showing an app needs a window server, and DukUI's platform
layer is where one is plugged in.

A developer's system has its own window frames, menus, fonts and keys. An
app shown in those would look like none that Dukovo shows, and what a
preview is for is to show what Dukovo will.

## Decision

- **`dukui-host` is a window server inside the app's process.** Its
  `Stage` is a third platform beside Wayland's and the headless one. It
  places windows, menus and dialogs as windowd does, gives them the
  pointer and the keyboard, and draws the frames with windowd's own
  `window-frame` over Dukovo's wallpaper. The app draws with the renderer
  it has on Dukovo, so what shows is Dukovo's to the pixel.
- **Who shows a stage is another matter.** It has a handle, the `Desk`,
  which takes what the person does and says what changed, and a painter
  that gives the picture. `dukui_host::wire` carries both over a pipe,
  so that `dukovo preview` shows an app that runs in a process of its own
  and lives on when that crashes or is built again.
  `dukui_host::window` shows a stage in a window of the developer's
  system, for `cargo run` and for the preview window, which is a DukUI
  app too.
- **The window is winit's, its pixels go through softbuffer, and
  AccessKit's adapters join the app to the system's screen reader.** No
  other crate uses them. They come with the feature `window`, which no
  build for Dukovo has. The libraries of X11 and Wayland are opened
  as the program runs, so building it takes no C headers.
- **What the developer's system lacks has a stand-in.** A notification
  shows in the corner with "Preview" on it, the chooser shows a sample
  home made for the run, a permission is asked with the real card, and the
  developer answers for the person. The app's own files are in a folder
  that is made for the run. DukUI's file calls refuse every path outside
  of that folder and the home. There is no sandbox around the program: what
  it does with the standard library or another reaches what the developer
  may reach.
- **A bundle never holds any of it.** The feature `preview` does not
  compile for Dukovo. `dukovo` turns it on for the programs it builds for
  the developer's computer, and an app's `Cargo.toml` never names it.

## Alternatives

- **Dukovo in a virtual machine for every look.** What shows is exact, and
  `dukovo run` does it. It takes seconds and gigabytes where a preview
  takes a moment, and shows one theme and one language at a time.
- **A backend that draws with each system's own controls.** The app would
  look at home on the developer's computer, which is not where it runs.
- **windowd itself on the developer's computer.** It is a Wayland server
  with a display, input devices and other clients to look after, built
  for Radix. The rules a preview needs are few, and its frames are shared.
- **A web page that shows the app.** DukUI would need a build for the
  browser, whose text and pixels are not Dukovo's.

## Consequences

- Placing a popup or a dialog is written in windowd and in `dukui-host`.
  Where Dukovo's rule changes, both do.
- On macOS a program's first thread belongs to its window, and an app
  cannot be given to another thread, so `cargo run` shows an app on Linux
  and Windows and names `dukovo preview` on macOS.
- What each system does not tell winit is not there: on macOS the emoji
  panel's and dictation's text, on Windows a pen, and outside of Linux
  the wish for high contrast.
- A window for Dukovo that some app opens by calls of its own, past
  DukUI, does not show.
