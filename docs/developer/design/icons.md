<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Icons

An icon helps a person find a command they already know. A word tells them what it is the first time.

![Right: Four buttons that say Add to week, Pin, Servings and Cook view](picture:userspace/programs/sdk/examples/src/design/icons.rs#icons_right "Words say what each button does.")
![Wrong: Four small buttons with only icons](picture:userspace/programs/sdk/examples/src/design/icons.rs#icons_wrong "The person has to press to find out.")

## Words first

Show an icon with its word, as a command bar does. Show an icon alone only when nearly everyone knows it: search, close, back, add. `.icon_only()` keeps the command's label as the button's name and tooltip, so a screen reader still says it.

## Use the system's set

`icon(name, description)` draws an icon by name, in the size its place needs, and the name is checked when the app builds. Names follow the freedesktop naming rules where they name the thing, such as `edit-delete` or `document-open`. A command names its icon with `#[command(icon = "..")]`.

## One meaning each

An icon means the same everywhere in the app, and what it means in other apps. Do not use the trash for "remove from this list", or a gear for anything but settings.

## Say what carries meaning

An icon that tells the person something, such as a lock on a note, takes a description. One that only decorates is made with `icon::decorative(name)` and is not read.

## Never color alone

Do not let two states differ only in the color of an icon. Change the shape or add a word.

## What dukovo check looks for

- `nameless`: a control has no name, or an icon that is read has no description.
- `labels`: a control shows one label and has another name.
- `icon`: the app's own icon file is missing or cannot be used.

## More

- [Commands and menus](page:guides/commands)
- [icon](reference:icon)
- [button](reference:button)
