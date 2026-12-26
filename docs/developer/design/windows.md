<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Windows and glass

A window holds one thing the person is doing: a trip, a message, a library. The frame around it belongs to the desktop, so the person moves, resizes and closes every app the same way.

![Right: One title bar, then the command bar and the content](picture:userspace/programs/sdk/examples/src/design/windows.rs#windows_right "The frame carries the title and the close button.")
![Wrong: A second title bar with its own Close button inside the window](picture:userspace/programs/sdk/examples/src/design/windows.rs#windows_wrong "Two titles and two ways to close. The content has less room.")

## Leave the frame to the desktop

Give the window its title with `.window_title(..)`. The desktop draws it, with the window buttons on the side that the desktop style puts them. Do not draw a heading that repeats it or a Close button of your own.

## Glass is for the frame

The frame is glass. `Window::extend_glass` carries it down behind the command bar. Keep text that is read for long, such as a list or a document, on solid ground. When the person turns on reduced transparency, DukUI draws glass solid.

## Sizes

`Window::size` sets the size a window opens at, and `Window::min_size` the smallest it shrinks to. A window can be narrow, as beside another window, so look at it 400 points wide. DukUI keeps each window's place and reopens it there.

## More windows

Open a second window for a second thing, not for a step of the first. Use a dialog for a question about one window: it stays over that window and takes its input until answered.

## What dukovo check looks for

- `overlap`: a control covers another, or words that are not its own.
- `cut-words`: words do not show whole, above all with large text or long translations.

Nothing checks titles or glass. In `dukovo preview`, look at the narrow variant and at high contrast.

## More

- [Windows and dialogs](page:guides/windows)
- [Window](reference:Window)
- [task_dialog](reference:task_dialog)
