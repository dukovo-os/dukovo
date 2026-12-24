<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Errors

When something fails, a person wants to know what it means for their work and what to do now. Codes and internal names answer neither.

![Right: A bar that says the message is not sent because the server does not answer, with Send again](picture:userspace/programs/sdk/examples/src/design/errors.rs#errors_right "What happened, why, and the next step.")
![Wrong: A bar with an error code and an OK button](picture:userspace/programs/sdk/examples/src/design/errors.rs#errors_wrong "OK to what? The message is still not sent.")

## Write the message

- Say what did not happen: "Not sent".
- Say why, if you know it, in the person's words.
- Offer the step that helps: "Send again", "Choose another folder".
- Keep codes for the log, or for details that the person opens.

## Put it where it belongs

| Failure | Show it with |
| --- | --- |
| A field's value is wrong | `.error(..)` under the field |
| Part of the window cannot work | `info_bar` with a command |
| Nothing can show | `status_page` with Try again |
| The person must decide now | A dialog |

A passing note such as `cx.show_note(..)` never holds an error, because it goes away by itself.

An `info_bar` takes its look from its kind. Use the error kind for what failed, and the warning kind for what may fail soon.

## Lose nothing

Keep what the person typed or chose when an action fails, so that they can try again without doing it twice.

## Say it before it happens

A command that cannot run now is better dimmed with a reason, from `command_state`, than allowed to fail. The person learns why before they spend any work, and the reason shows where they look.

## What dukovo check looks for

- `refused`: with every permission and the network refused, the window shows nothing, or the app ends.
- `contrast`: words stand out too little, as red text on a red ground can.

Nothing checks the wording. Write a preview of each failure and read it in `dukovo preview`.

## More

- [Forms](page:guides/forms)
- [info_bar](reference:info_bar)
- [status_page](reference:status_page)
