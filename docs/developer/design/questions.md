<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Questions and undo

A question stops the person. Ask one only when the answer cannot be taken back, and make it answerable without reading it twice.

![Right: A dialog that names the album, says what is lost, and has a Delete album button](picture:userspace/programs/sdk/examples/src/design/questions.rs#questions_right "The buttons say what happens.")
![Wrong: A dialog that asks Are you sure? with Yes, No and Cancel](picture:userspace/programs/sdk/examples/src/design/questions.rs#questions_wrong "Sure of what? Yes is the default.")

## Prefer undo

A command that can be undone runs at once. Record the way back with `cx.undo(..)`, and tell the person with `cx.offer_undo(..)`, which shows a bar at the foot of the window with an Undo button.

![Right: A list of notes with a bar that says a note moved to the trash and offers Undo](picture:userspace/programs/sdk/examples/src/design/questions.rs#undo_right "Done, with a way back.")
![Wrong: A dialog that asks whether to move a note to the trash](picture:userspace/programs/sdk/examples/src/design/questions.rs#undo_wrong "A question before something that can be taken back.")

One undo step covers one thing the person did: moving ten notes to the trash is one step. The bar stays for the time the person's accessibility setting gives, and F6 moves the focus into it. Ctrl+Z takes back the same step after the bar is gone.

## Write the question

- The title asks about the thing by name: "Delete the album “Summer in Porto”?"
- The text says what is lost.
- The button repeats the verb: "Delete album".

`task_dialog` takes these, and DukUI adds Cancel and orders the buttons as the desktop style does.

## Do not ask twice

Ask once, when the person starts the action, and not again for each item. For a question that comes back often and costs little, a task dialog can offer "Don't ask me again".

## What cannot happen by accident

A command marked `destructive` is never the default button, so Enter does not run it. A command marked `confirm` asks before it runs, with the question in its message's `.confirm` attribute. Escape answers as Cancel does.

## What dukovo check looks for

`dukovo check` has no rule for questions or undo. In `dukovo preview`, open each dialog and check that a person who reads only the buttons would choose well, and that Cancel changes nothing.

## More

- [Commands and menus](page:guides/commands)
- [task_dialog](reference:task_dialog)
- [Cx](reference:Cx)
