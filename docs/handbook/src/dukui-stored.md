<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# What a DukUI app keeps

Settings, results, a game under way: `#[derive(Stored)]` gives a type a file of
its own in the app's data folder, and DukUI keeps it whole. This page is about
values that the app reads and writes when it says so, with a window or in a
terminal. For a model that DukUI reads at the start and writes after each
change, all by itself, see [Settings pages](dukui-settings.md).

Its example counts the points of a card evening, in a window or as `tally 12`
in a terminal. The whole of it is
[`examples/tally.rs`](../../../userspace/programs/dukui/dukui/examples/tally.rs).

## The value

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/tally.rs:value}}
```

The value is in `tally.toml`. `#[stored(..)]` says what the file is held to:

| Attribute | What it asks for |
| --- | --- |
| `name = "tally"` | The file's name. It stays when the type is renamed. |
| `at_most = 64 << 10` | The most bytes. A longer file is not read, and a value that would make one is not written. Without it, 64 MiB. |
| `yesterday` | A copy of the file as it was before the day's first change, in `tally.yesterday.toml`. It takes the place of a file that is damaged or gone. |
| `check = Tally::is_sound` | Whether a value is one the app could have written, since a person can edit the file. |
| `version = 2, migrate = ..` | A new shape, and the way to it from an old one. A field that is only added needs neither. |

An app that keeps several values of one type, such as a file for each
document, gives each a folder of its own in its data folder.

## In a terminal

`stored::read` and `stored::write` need no window. `app::data_folder_of(ID)`
gives the folder.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/tally.rs:terminal}}
```

| What is on the disk | What `read` gives |
| --- | --- |
| No file yet | `value` is `None` |
| A damaged file | It is renamed to `tally.damaged.toml`, or `tally.damaged-2.toml` where there is one, and `set_aside` has the name, once. `value` is yesterday's, with `yesterday` set, or `None` |
| A file that may not be read, or of a newer version of the app | An error. The file stays as it is, and `write` gives the same error |

`write` writes a new file beside the old one, syncs it and renames it over the
old one. After a power cut the file is the old one or the new one. An error,
such as a full disk, leaves the old one, and `error.reason()` has the words for
the person.

The example's `main` opens the window, or prints what the command says in the
person's language:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/tally.rs:main}}
```

## In a window

Disks can be slow, so a window reads in `cx.spawn_blocking` and writes with
`cx.write_stored`, whose end is a command. The app does not quit before it is
written, and a value that waits for the disk gives way to a newer one.

`stored::Folder` is the app's folder for one of its programs. `Folder::open`
takes the turn, of which the next section tells, and `folder.read()` gives the
value of a file. From then on the folder has what the window tells the person:

- `folder.set_aside()` lists the files that were damaged, each with the name it
  is kept under and whether the copy of the day before took its place.
- `folder.refused()` is why nothing can be kept: the system refused it, or a
  newer version of the app wrote a file. The app still runs with what it has.
- `folder.elsewhere()` names the other program that has the folder.
  `folder.ask()` asks that one for it, and `folder.hand_over(&who)` gives it to
  the one that asks here.
- `folder.writable()` is where to write, and none while another program has the
  folder.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/tally.rs:window}}
```

## One program at a time

Two programs that write one file lose each other's changes. A `Turn` is a lock
on the app's folder, and the program that has it is the one that reads and
writes:

- `Turn::take(folder, "window")` gives it, or says who has it.
- `Turn::ask(folder, "window")` asks that program for it.
- `Turn::asked(folder)` says who asks. In a window,
  `watch(FileRef::at(folder), ..)` tells when to look. A program in a terminal
  looks once a second or so.
- `turn.let_go()` hands it over, once everything is written. In a window
  `cx.let_go(turn)` waits for that.

A program that ends, in whatever way, has let go. Read the files after you
have the turn: what was read before may be old. `Folder` does both in that
order, and a preview shows the window of a folder that another program has with
`Folder::held_by("terminal")`.

A model of `App::stored` needs no turn. DukUI looks as soon as the system says
that the file changed, before each write, and when the person comes back to the
app, and takes what is new in it. What the person changed in Settings is one
such change ([Settings pages](dukui-settings.md)). Of a field that both changed,
the app's own value stays. After `Turn::take`, `cx.read_stored_again()` has it
look at once.

## Tests

A test's app has a data folder of its own, and the terminal's part runs in the
same test:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/tally.rs:test}}
```

A value that grows as the app is used, such as a list of results, needs a test
of its own. From the day it is longer than `at_most`, no write works again, and
nobody meets that day in development. DukUI can't fill the value for you, since
how many entries there may be is a rule of your app's. So the test takes the
value there by the app's own functions, with the most of everything, and writes
and reads it once:

```rust,ignore
#[test]
fn the_most_results_with_the_longest_names_can_be_written() {
    let mut results = Results::default();
    for number in 0..MOST_GAMES {
        results.record(&"👩🏽‍👩🏽‍👧🏽‍👦🏽".repeat(MOST_LETTERS), u32::MAX - number);
    }
    let app = TestApp::new(app());
    let folder = app.data_folder();
    stored::write(&folder, &results).expect("the largest value is written");
    assert_eq!(stored::read(&folder).expect("it is read").value, Some(results));
}
```

A name counts in bytes here. One letter that a person sees may have 40 of them,
and a quote or a backslash is written with one more. Give numbers their most
digits, and fill an `Option` too. Where the test fails, keep fewer entries or
raise `at_most`.

## When something does not come back

Look in the app's data folder for a name with `damaged` in it, and in the app's
log, which says of each file that was set aside or left alone, and why.
