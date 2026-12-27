<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Before you publish

`dukovo check` finds what a program can find: a word that is cut off, a contrast that is
too low, a button that is too small, a permission that is missing. This list is for the
rest, which takes a person and about an hour.

```sh
dukovo check
dukovo test
dukovo run --fresh
```

## The first minute

- Start it with no data. Does the empty window say what to do first?
  [Empty places](../design/empty.md) shows how.
- Is the first thing that people came for one press away, with no sign-in or tour
  before it?
- Does it ask for a permission at the moment that shows why, and work on after a no?

## Use it another way

- Put the mouse away. Reach and do everything with the keyboard, and see where you
  are at each moment.
- Turn on the screen reader with Super+Ctrl+S, close your eyes and do the main thing.
  [Accessibility](../../handbook/src/dukui-accessibility.md) says what to listen
  for.
- Set the text to its largest, and the window to its narrowest.
- Look at every window in the light scheme, in the dark one and in high contrast.
- Read it in the longest language you have, and from right to left. `dukovo preview`
  shows a made-up one before you have translations.

## Try to break it

- Give it a hundred times as much as you have: names of 200 letters, 10,000 rows, a
  file of 1 GB.
- Pull the network out in the middle of something. Is the person's work still there?
- Close the window and end the app in the middle of a change, and start it again.
- Undo everything, and redo it.
- Open two windows of it with the same thing in both.
- Let it stand in the background for ten minutes. Does it use the processor? The
  inspector's **Frames** says.

## What people read

- Read every sentence aloud. Would you say it to somebody?
  [Words](../design/words.md) has the rules.
- Is there an error that names a type, a number or a path that means nothing to them?
- Are the reasons in `bundle.toml` about what the person gets?
- Look at the icon at 16 and at 256 pixels, on dark and on light.

## The app's page

- Its name and `summary` in one line say what it is for.
- `page.md` begins with what somebody can do with it.
- Up to four previews are marked `#[dukui::preview(page)]`, and they show the app in
  use, with things in it that look real.
- `license`, `homepage` and `support` are filled in.
- `CHANGELOG.md` has a section for this version.

## For scripts and AI clients

- Read `commands/` as somebody who does not know the app. Does each description say
  what it does?
- What deletes something is marked `destructive`, and what sends something names the
  network in its `uses`.
- What is private is marked `sensitive` or `private`.

## Then

- Copy the key: `dukovo key copy FILE`, to a place that is not this computer.
- Put out a test version, install it on another computer from its page, and use it
  for a day:

```sh
dukovo publish --test
```

[Publishing](../../handbook/src/publishing-an-app.md) is the next page.
