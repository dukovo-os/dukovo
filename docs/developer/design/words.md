<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Words

A person reads a window to decide what to do next. Say it in the words they would use, and as few of them as will do.

![Right: A dialog that asks to import 24 new photos, with an Import photos button](picture:userspace/programs/sdk/examples/src/design/words.rs#words_right "The question, the fact that matters, and a button that says what it does.")
![Wrong: A dialog titled Media Ingestion Operation Required, with a Proceed button](picture:userspace/programs/sdk/examples/src/design/words.rs#words_wrong "It names the program's work, not the person's.")

## Write as you speak to someone

- Use sentence case: "Move to trash", not "Move To Trash".
- Use the person's nouns: "photos", not "objects" or "items".
- Begin a button or menu item with a verb: "Import photos", "Send", "Delete album".
- Write "you" for the person, and never blame them.
- Leave out "please", "successfully" and exclamation marks.

## End with … when more is asked

A command that needs something else before it acts, such as a file name, ends with "…": "Export…". One that acts at once has none.

## Keep it short

A title fits on one line. A button is one to three words. A description under a title is one or two sentences.

## Plan for other languages

Every message goes in a Fluent file, and `t!` reads it. Write whole sentences with arguments, never pieces joined in code, because word order differs between languages. Wrap the person's own words in `Text::data`, so that they are never translated. A translation may be two letters in five longer than the English.

## What dukovo check looks for

- `words`: the app shows words that are in no Fluent file, a message is missing from a language, or a translation asks for an argument that the English message does not get.
- `cut-words`: words do not show whole in the longer variant or with large text.
- `labels`: a control's name does not begin with the label it shows.

Nothing checks tone. Read the windows in `dukovo preview` as someone who has never seen the app.

## More

- [Words and languages](page:guides/words)
- [Text](reference:Text)
- [task_dialog](reference:task_dialog)
