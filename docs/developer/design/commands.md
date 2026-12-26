<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Commands and menus

A person does the same thing from a button, a menu or a key, and expects it to be one thing. Show the few things done often, and keep the rest a step away.

![Right: A command bar with Import, Share, Print and a More menu](picture:userspace/programs/sdk/examples/src/design/commands.rs#commands_right "The frequent commands show. The rest are in More.")
![Wrong: Seven buttons of equal weight in two rows, two of them primary](picture:userspace/programs/sdk/examples/src/design/commands.rs#commands_wrong "Everything shouts, so nothing stands out.")

## Write each command once

A command is a variant of an enum with `#[derive(Commands)]`. Its label comes from the app's Fluent file, and its icon and shortcut are written on it. Buttons, menus, the command bar and the command palette all read them, so they never differ.

## Choose where it shows

- A command bar holds what the window is used for. What does not fit goes in a More menu. `.keep_visible()` holds an entry out of it.
- A menu bar holds every command of the app, in groups.
- A context menu holds what applies to the thing under the pointer.
- One primary button at most, for the step most people take next.

## Say why a command cannot run

Return `CommandState::unavailable(reason)` from `command_state`. The button and the menu item are dimmed and say the reason. Keep them in place rather than hiding them, so that the person finds them again.

## Mark what destroys

`#[command(destructive)]` keeps a command from ever being a dialog's default button. Put it last in its group, apart from the others.

## The palette comes with it

Ctrl+Shift+P opens every command the person can run, and Ctrl+? lists the shortcuts. You write nothing for either.

## What dukovo check looks for

- `out-of-reach`: the keyboard does not reach a control.
- `names`: two controls share a name, so a voice or a screen reader cannot tell them apart.
- `commands`: a command of the last packed version is gone or takes less, while the major version is the same.

## More

- [Commands and menus](page:guides/commands)
- [Commands](reference:Commands)
- [CommandState](reference:CommandState)
