<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Keys

A person brings their keys with them from every other app. The ones they know work the first time, and new ones have to be learned.

![Right: Ctrl+N for a new note, Ctrl+F for Find, F2 to rename and Delete to delete](picture:userspace/programs/sdk/examples/src/design/keys.rs#keys_right "The keys that the person already uses.")
![Wrong: Ctrl+Alt+M, Ctrl+G, Ctrl+R and Ctrl+D for the same four things](picture:userspace/programs/sdk/examples/src/design/keys.rs#keys_wrong "Four keys to learn, for four things the person knew.")

## Use the standard commands

Copy, Paste, Undo, Find, Select All, Quit and the other standard commands have the keys of the desktop style. Mark your command with `#[command(standard = Delete)]` or another of `Standard` to get them, and do not give those keys another meaning.

| Keys | Does |
| --- | --- |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+X, Ctrl+C, Ctrl+V | Cut, copy, paste |
| Ctrl+F | Find |
| F2 | Rename |
| Escape | Cancel a dialog or close a popup |
| F10 | Open the menu bar |
| Shift+F10 | Open the context menu |

## Give your own commands few keys

Add `#[command(shortcut = "..")]` to what a person does many times in a sitting. A shortcut may be two chords in a row, such as Ctrl+K Ctrl+C. Do not take keys that type text.

## What the keyboard does by itself

Tab and Shift+Tab move the focus in reading order. A list, a toolbar or a set of radio buttons is one stop, and the arrow keys move inside it. A key runs the command nearest the focus, so Delete in a text field edits the text. Alt underlines one letter of each button.

## Show the keys

Menus show each command's key. Ctrl+? lists them all. `keys_label` draws one in your own text.

## What dukovo check looks for

- `out-of-reach`: a control takes no focus and has no shortcut.
- `drags`: something can be dragged and nothing on the keyboard does the same.

Nothing checks which keys you chose. Press Tab through every window of the app.

## More

- [Keys](page:guides/keys)
- [Standard](reference:Standard)
- [keys_label](reference:keys_label)
