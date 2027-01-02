<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Two versions of a text

`diff_editor(&versions)` shows what changed between two versions of a text:
in one column, or side by side where each side has room for some 40 letters.
It colors and folds the lines, marks the words that changed in them, and can
have a box at each changed line and notes between them. The gallery's page
"Editor of code" has it both ways.

`Versions` compares two documents once. An app keeps it in its state and
gives it to each view, which costs nothing:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/versions.rs:versions}}
```

It knows the changes, the parts, which are changes that stand close together
with some lines around them, and how many lines were added and removed.
`VersionOptions` says which spaces count and how many lines stand around a
part. A large text is compared on a thread of its own, as `Versions` can be
sent between threads.

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/versions.rs:view}}
```

| Method | What it adds |
| --- | --- |
| `.inline(true)` | One column, however wide the view is |
| `.wrapped(true)` | Long lines wrapped; without it both sides scroll across together |
| `.whole(true)` | Every line, and no folds |
| `.colors(side, &decorations)` | The colors of the code of a side, as an [editor](dukui-code.md) takes them; the task `colors` of `dukui-code` finds them |
| `.headings(make)` | Words over each part, how many lines are left out above it, which a press shows, and a command at the end |
| `.ticks(&lines, words, make)` | A box at each changed line, and one at each heading for the whole part |
| `.note(side, line, element)` | Any element under a line, as wide as its side |
| `.on_choose(make)` | A command for the lines whose numbers the person presses or drags over, as to write a note on them |
| `.past_end(make)` | A command for F7 after the last change, and Shift+F7 before the first, as to go to the next text |

Lines are counted from 0, as in `Versions`, and shown from 1.

Without headings a bar stands for the lines left out between two parts, and
offers the next 20 from either end or all of them. With headings only the
lines after the last part have such a bar. What the person opened stays open
when the app gives other versions, and so does a selection whose text is the
same.

A heading's command that cannot run is dim and says why. In a text with more
than 500 parts all of them are lit, as the app would be asked about each in
every view. It is asked when one is pressed, and the person is told why it
does not run.

## Ticked lines

Which lines are ticked is the app's to keep, in a `VersionLines`. A press on a
box, a drag over several, Space on the lines that are selected and the box of
a part each send one command with the lines and whether to tick them:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/versions.rs:take}}
```

`VersionLines::all_changed(&versions)` is every line with a box, and
`lines.of_part(&versions, part)` says whether none, some or all of a part's
lines are in the set. When `command_state` says that the command cannot run,
the boxes are dim, and who tries hears why. To find that out, the command is
also made with no lines and asked about, but never sent so.

## The keyboard and the screen reader

F7 and Shift+F7 go from change to change. The arrows, Page Up, Page Down, Home
and End move as in an editor, with Shift they select, and Left and Right cross
from one side to the other at the edge of a line. On a heading or a fold, Left
and Right choose among what it offers, such as the box, the lines left out and
the command of a heading, and Enter or Space presses it.

Ctrl+C copies the text of one side alone, without signs and numbers, and
Ctrl+A selects all of a side, also what is folded.

Ctrl+F opens the find bar that an [editor of code](dukui-code.md) has, and F3
and Shift+F3 go from match to match through both versions: what is the same in
both counts once, and of a change the old lines come before the new ones. With
"In changes only" the lines that are the same are left out. A match in lines
that are folded away unfolds them. The app does nothing for any of it.

The screen reader says of each line its number, what became of it, its words,
and whether it is ticked, in the words that the app gave. A line that was
moved says where to. A line with letters that do not show, which can make code
look like other code, says how many they are, and they are drawn as in an
editor. Notes are read after their lines.

Code reads from left to right in every language, so the numbers and signs stand
on its left also where the window reads from right to left, as in an editor.

## A merge of two versions

`merge_editor(&draft, make)` shows two sides that both changed one text, and
the result of them, which the person makes. The one side and the other stand
above it and scroll as one. Under them is the row of answers for the place that
the person is at, and then the result, which is an
[editor of code](dukui-code.md) and follows the sides.

A `MergeDraft` holds all of it: the three texts, what became of each place, the
text so far, and the place that the person is at. It is a value that costs
nothing to clone, and the app keeps it in its state:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/merging.rs:draft}}
```

`Rules` say which places are filled in without the person, who looks them over
afterward. With `Rules::NONE` every place waits for an answer.

`MergeDraft::new` refuses texts that are no UTF-8 with `NotText`, which names the
side. An editor could not show such bytes as they are, so the app says so and
offers a whole side instead.

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/merging.rs:view}}
```

For code, `dukui_code::merged` is a task that ends with the merge of three
texts, by the rules that need a grammar too: both sides added to a list whose
order has no meaning, such as the `use` lines of Rust, and one side moved what
the other changed. What a rule filled in is open again if it brought an error
into the result:

```rust
// texts: [&[u8]; 3], from before, of the one side and of the other
cx.spawn(merged("src/main.rs", texts, &Rules::ALL), Command::Merged);
```

The command carries the `Merge` for `MergeDraft::new`. A text in no language
that has a grammar, or where there is no coded(8), is merged by the rules that
need none. Lines that go together may still not fit together: one side renames a
function and the other uses it in a new place. `dukui_code::names` gives the
names of a text, and `names_after` finds those in the result that a side took
away, or that both added.

Everything that the person does is one `MergeEdit`. `apply` makes it and gives
back the edit that undoes it:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/merging.rs:run}}
```

An app makes an edit itself for a button of its own or for a client's answer,
as with `MergeEdit::answer(region, Answer::Other)`. What is typed in the result
is the answer of its place, and lines that only one side changed become a place
once the person presses "Change it".

| Method | What it adds |
| --- | --- |
| `.side(side, name, head)` | What a side is called in every sentence, and what stands over its lines |
| `.colors(side, &decorations)` | The colors of the code of a side |
| `.settled_by(words)` | Who settled what needed no person, as in "Settled by the server: only harbors changed it" |
| `.result(dress)` | Colors, what a checker found and the like for the editor of the result |
| `.past_end(make)` | A command for F7 after the last place, and Shift+F7 before the first |

`draft.open()` and `draft.to_look_over()` count what is left, and
`draft.result()` is the finished text, or says how many places are open.

Ctrl+1, Ctrl+2, Ctrl+3 and Ctrl+0 take the one side, the other, both and
neither. F7 and Shift+F7 go to the next place that is open, then to those to
look over. F6 goes from the sides to the answers and to the result. In the
sides the arrows go through the lines, and Space takes a line into the result or
out of it, in the order in which the lines are ticked.
