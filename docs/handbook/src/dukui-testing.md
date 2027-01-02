<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Testing

`TestApp` runs an app with no display. A test finds what a person sees by
role and name and acts as they would, so it also tests what a screen reader
is told. It is in `dukui::testing`, behind the `testing` feature, which a new
project turns on for its tests.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/testing.rs:app}}
```

## A whole test

`TestApp::showing(component)` shows one component, and `TestApp::new(app)`
starts a whole `App` with its models and windows. `find` and `expect` take a
role and a name. A name that is not found fails with a list of what is there. A search for a row of a long
list scrolls to it first, by its `.row_name` or by reading through the list; `expect_none` does
not scroll.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/testing.rs:test}}
```

`click`, `double_click`, `right_click`, `press` and `type_text` act as the
person does. `within` looks inside one element, `find_nth` gives one of several
with the same name, and `run(command)` sends a command without a control.
`tap`, `double_tap` and `long_press` do it with a finger.
`has` says whether an element is there, for a test that waits for something
from outside, and `names` gives the names of all elements of a role, for a test
that holds each of them to a rule.

`app.run(command)` runs a command in the window's component or in the app's one
model of its group. Where a window has a model of its own, or there are several
documents, `app.run_in(&model, command)` runs it in that one.

## A repository to test with

An app that reads Git repositories makes the ones its tests need with
`Repository`. Its commits have made-up authors and fixed times, and `git` runs
without the person's settings, so the hashes in a golden image are the same on
every computer. The tests need `git` on the path and fail without it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:repository}}
```

## Time and waiting

Acting does not wait for tasks or streams: `settle()` does. The clock is the
test's own, so `set_now(..)` sets it and `advance(duration)` moves it, firing
the timers on the way. What the person does comes at that clock's time too, so
`double_click` is a double click however slow the machine is, and two `click`s
with `advance(Duration::from_secs(1))` between them are two. A test of a model
alone needs no window: `testing::run` returns what the command asked for.

What a stored model holds is written half a second after its last change, in a
test as on a computer. `app.stored::<M>()` waits for it and reads the file. A test
that reads the folder itself lets the time go by first, with
`advance(Duration::from_millis(500))` and `settle()`.

```rust
{{#include ../../../userspace/programs/dukui/dukui-notes/src/tests.rs:test}}
```

## The machine and the person

Try what a computer does with `set_power`, `sleep`, `set_network` and `trim`,
and what a person sets with `set_text_size`, `set_scheme`, `set_languages`
and `resize`, which gives the window its size from its first picture on when it
comes before all else. `test_folder()` gives a folder that is removed when the test
ends, for [files](dukui-files.md).

A test also answers what the system would ask or tell, in a line each:

| What | How a test says it |
| --- | --- |
| A permission the person gave or refused | `set_permission(kind, state)` |
| What the person answers when the app asks | `when_asked(kind, state)` |
| The questions the app asked, with their reasons | `permissions_asked()` |
| A question that waits for its answer | `permission_question()`, `answer_permission(state)` |
| The network | `set_network(TestNetwork::metered())` |
| Confirming the person | `answer_verify(Verified::Yes)` |
| Mains, battery and heat | `set_power(TestPower::battery(0.2).thermal(Thermal::Serious))` |
| The clock and its time zone | `set_now(when)`, `set_time_zone(zone)` |
| Units | `set_units(measurement, temperature)` |

The person of a test reads English and has the formats of the United States, whose
week begins on Sunday, with a clock of 24 hours. `set_languages(&["de"], "de-DE")`
makes them another person.

`end_window_server()` ends the window server, as when it crashes, and
`start_window_server()` has another one there: the app's windows open again with
all they held. A game pauses meanwhile, as it does when its window loses the
keyboard, and a test that ends the server while one goes on says so.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/testing.rs:machine}}
```

What a client changes under the person's hand takes no press and no key for a
moment, so that nobody does what they did not mean. In a test a press right
after `mcp_call` may therefore do nothing. The failing test's output says so,
and `advance(Duration::from_millis(500))` before the press gives the person
the time to see the change.

## Where the keyboard goes

A test fails by itself when `cx.focus(name)` finds nothing of that name, since
the keyboard then stays where it was and only a person without a mouse would
notice. The name is one that `.id(..)` gives in the view of the component that
calls it, and it must show by then: a plate that comes after an animation has
its button focused when the animation ends. A part names its own elements, so
its holder sends it a command.

## What a command uses

A test fails by itself when a command uses a permission that its
`#[command(uses(..))]` leaves out. You need no assertion. `mcp_call` calls a
command as an AI client would; see
[For AI clients](dukui-ai-clients.md).

The tests also write `commands/.tests/`, which the bundle build reads. Keep
that folder out of version control.

## Golden images

`snapshot("name")` compares the window with a stored image, and
`snapshot_in("name", Variants::SCHEMES)` does so in each color scheme. A
preview marked `#[dukui::preview(golden)]` is compared in the same way with
`tests/pictures/`. The images are the same on every computer, since the
tests draw with letters of their own. One marked `#[dukui::preview(page)]`
is on the page that `dukovo publish` makes of the app, in the order of the
code: mark the one or two that show best what the app is for.

A new or different image fails the test and names the old image, the new one
and one with the differences framed. When the change is what you meant, look
at it and take it:

```sh
dukovo test --accept editor
```

That takes the images whose names begin with `editor`. Where `CI` is set
none is taken.

Version control keeps every image that was ever there, so keep few and small
ones. Two ways help, and neither lets a pixel slip:

- **Keep a checksum in place of an image** for the further looks of a window
  that has an image, as below. It is one line of text for each look, in
  `tests/golden/editor.sums`. A test that fails still leaves the image as it is
  drawn now; only the old one is not there to look at.
- **Keep an image of the part that is new**, as
  `app.find(Role::Group, "Paused").snapshot("paused-part")` does. With
  `app.snapshot_in("paused", Variants::DEFAULT.as_checksums())` beside it, the
  window around the part is compared too.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/testing/running.rs:Variants}}
```

A test draws all letters with one weight, so a bold word looks like the ones
beside it in an image. Look at the app itself for those.

## Random use

`explore` uses the app at random, as a person and a client could, and checks
it after each step. It fails on a panic, on an accessibility rule, on an
offered command that is refused, and on an Undo and Redo that change the
window.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:random}}
```

A client knows the commands of the files in `commands/`. A component that a
test makes for itself has none there, as it is no part of the app. Where a
client is to use such a component too, make an empty file with the name of its
commands' prefix, and `DUKUI_BLESS=1 cargo test` fills it.

A failure prints its seed and a test with `.replay([..])` to paste into your
tests. `Explore` also takes `.fresh(app)`, to shrink a failure, `.skip(id)`
and `.check(..)`. To try many seeds, give the tests time:

```sh
dukovo test --explore 10m
```

## Recordings

A recording is what entered an app: what the person did, what its tasks
brought, and the times and random numbers that `cx` gave. Played, the same
app comes to the same state, with nothing done outside of it.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:recording}}
```

`Recording::save` writes one into a file and `Recording::read` reads it, so a
person's way to a fault can be a test. **Make a Test of This** in the
[inspector](dukui-inspector.md) writes such a test for the step you stand at,
and its recording, into the project of an app that `dukovo` runs. The test
goes into the module `tests` beside the function that makes the app, one like
`fn notes() -> App`, and fails until you write its last line.

An app also plays what a test or a preview recorded of one component by
itself. It plays the steps from its own beginning, so a component that was
given other data there can end in another state in the app.

`is_whole()` is false when the recording no longer fits the app, and `played`
says why. Four things keep a recording from fitting:

- a command that carries a type which cannot be written down. DukUI's own
  types can, and so can a type of yours with `#[derive(CommandArg)]` or with
  serde's derives, as below. A `Secret` is written as an empty one;
- a document of more than 4 MB, or one that is a folder of files;
- an app that asks the clock or chance by itself and not through `cx`;
- a command that was removed or takes something else since.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/testing.rs:brings}}
```

That a type is missing the derives is said when a recording is played, not
when the app is compiled. So a test like the one above is worth having in each
app whose tasks bring values of its own: `dukovo preview` and `dukovo run
--watch` keep the app's place by the same recording.

## Troubleshooting

- A result is not there yet: call `settle()` before the check.
- "leaves out of its `uses`": add the permission the failure names to that
  command.
- A name is not found: names are the English messages unless the test sets
  other languages.
- A golden image differs: open the three files the failure names.
