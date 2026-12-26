<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Settings

A person changes a setting to see what happens. Make each change hold at once, and let them change it back the same way.

![Right: Switches in two named groups, with no buttons](picture:userspace/programs/sdk/examples/src/design/settings.rs#settings_right "Each switch holds as soon as it moves.")
![Wrong: The same switches with OK, Cancel and Apply buttons](picture:userspace/programs/sdk/examples/src/design/settings.rs#settings_wrong "The person has to guess whether the switch has held.")

## Ask for little

Choose a good default and offer no setting for it. Add one when people differ in what they want. A choice about one document belongs with the document, not in settings.

## One place

Name the settings window with `App::preferences`. The person opens it with the Preferences command, as in other apps.

A settings window needs no OK button: the person closes it when they are done. A setting that cannot work now is dimmed and says why.

## Name what is on

A switch's label says what happens when it is on: "Show page numbers", never "Hide" or "Disable". Group related settings under a heading with `section!`.

## Keep them with a model

A struct that derives `Stored` and `Settings` gives each field a command that sets it, and is saved in the app's data folder. A toggle or a stepper in any window shows the value and changes it, and every window follows. A change records no undo step unless the field says `#[setting(undo)]`.

## System choices stay with the system

Scheme, text size, language and reduced motion are the person's, set for every app. DukUI follows them. Do not add your own.

## What dukovo check looks for

- `nameless`: a control has no name, so a screen reader cannot say which setting it is.
- `small-target`: a control leaves a finger too little room.

Nothing checks whether a change holds at once. Try each setting in `dukovo preview`.

## More

- [Settings](page:guides/settings)
- [Settings derive](reference:Settings)
- [toggle](reference:toggle)
