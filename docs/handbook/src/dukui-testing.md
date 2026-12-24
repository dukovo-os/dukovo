<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Testing DukUI apps

`TestApp`, in `dukui::testing` with the `testing` feature, runs an app with
no display. A test finds what a person sees by role and name and acts as
they would, so it also tests what a screen reader is told.

## A whole test

The clock's tests set the zone, the hour cycle and the time, then use the
button:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:test}}
```

`TestApp::showing(component)` shows one component. `TestApp::new(app)`
starts a whole `App`, with its models and windows.

## Finding and acting

- `find(role, name)` gives an element, with `value()`, `description()`,
  `items()`, `is_enabled()`, `reason()` and `is_checked()`.
- `expect(role, name)` and `expect_none(role, name)` assert.
- `within(role, name)` looks inside one element.
- `click`, `double_click`, `right_click`, `press("Ctrl+S")` and
  `type_text("..")` act as the person does.
- `run(command)` sends a command without a control.

## Time and waiting

Acting does not wait for tasks or streams: `settle()` does. The clock is
the test's own: `set_now(..)` sets it and `advance(duration)` moves it,
firing the timers on the way.

A test of a model alone needs no window. `testing::run(&mut model,
command)` returns the effects the command asked for:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/notes/tests.rs:test}}
```

## Files, power, network and memory

`test_folder()` gives a folder removed at the end of the test (see
[Files in DukUI apps](dukui-files.md)). `set_power(TestPower::battery(0.1)
.saving(true))`, `sleep(duration)`, `set_network(TestNetwork::offline())`
and `trim(level)` try what a machine does. `set_text_size`, `set_scheme`,
`set_languages` and `resize` try what a person sets.

## AI clients

`mcp_call(id, json!(..))` calls a command or a query as an AI client does
that the person let use the app, and `card()`, `answer_card(..)` and
`relax_for_client(..)` play the person. See
[Letting AI clients use your app](dukui-ai-clients.md).

## What a command uses

A test fails by itself when a command's work uses an app permission that
the command leaves out of `#[command(uses(..))]`, or when the chain of a
command that scripts and AI clients can send does. No assertion is needed.

`chains()` gives a record of each chain: its commands, the `permissions`
it used, the `marks` it met and the `stricter` commands it reached, which a
client's chain is refused because the person is asked about them apart from
the first. Those that a chain reaches which it set going with
`cx.run_apart` are among them. `testing::run_as(origin, ..)` runs one command as a client or a
web page sends it, and its effects have `chain()` and `permissions()`.

The tests leave what they saw in `commands/.tests/`, where the bundle build
reads it (dukui-commands(5)). Keep that folder out of version control.
With `CI` set, `DUKUI_RECORD=1` writes it too.

## Golden images and accessibility

`snapshot("name")` compares the window with a stored image, and
`snapshot_in("name", Variants::SCHEMES)` does so in each color scheme. A
preview marked `#[dukui::preview(golden)]` is compared in the same way with
`tests/pictures/`. The images are the same on every computer, since the
tests draw with letters of their own.

An image that differs, or is not there yet, fails its test. The failure
names three files: the image as it was, the window as it is now, and the
window with every place that differs framed in orange. When the change is
what you meant, take it:

```
$ dukovo test --accept editor
taken    editor-dark: 2 places, 0.4 percent
```

That takes the images whose names begin with `editor`. Without a name,
`dukovo test --accept` lists every image that differs and asks before it
takes them all. Look at each one before you commit it. Where the `CI`
variable is set none is taken, so a test never passes by writing its own
image. Without `dukovo`, run the test with `DUKUI_BLESS=1`.

`check_accessibility()` fails on what
[Accessibility](dukui-accessibility.md) lists. Call it in each state of
a window that a test reaches.

## Random commands

`app.explore(Explore::steps(1_000))` uses the app at random, as a person
and a client could, and checks it after each step. The clock's test:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:random}}
```

A step is chosen from the seed alone among what can be done now: what the
views offer, a shortcut, typed text, a gesture, or a client's command with
arguments of its own types and IDs that the app's commands have carried
or its queries list. Now and then the command is one that is unavailable,
which must be refused. A client also asks the app's queries, with values
the app offers for their arguments, and a card that is open is answered at
random before anything else happens.

A run fails on a panic or a debug build's warning, on what
`check_accessibility()` fails on, on a command offered as available that
is refused, on an Undo and Redo that change the window, on undone steps
that do not bring it back, on a chain that uses what its `uses` leaves out
or that a client began and that reaches a stricter mark, and on your own
`check`. Windows are compared as the screen reader reads them, without the
focus and the selection.

After each client's command the run also fires the timers due within a
day, takes the network away and back and puts the machine to sleep and
wakes it, so what the app sends later is checked too. With `fresh` it
restarts the app after every 25 client commands and at the end.

`Explore` sets the rest:

- `.seed(n)` picks the run. `DUKUI_EXPLORE_SEED=n` replaces it, to run a
  failure from CI again.
- `.fresh(app)` takes the function that makes the app. A failure then
  shrinks to the fewest steps that still fail, and the run can restart the
  app.
- `.skip("note.delete")` leaves a command out, by its ID in the commands
  folder or the ID of one of DukUI's standard commands. An ID that names
  neither fails the test.
- `.check(..)`, `.windows(n)` and `.client(percent)` add your own rules,
  allow more windows and set how often a step is a client's.

A failure prints the seed and its steps as a test with `.replay([..])`.
Paste it into the app's tests, with `.fresh(..)` and `.check(..)` as the
failing test has them. It also leaves a recording of the steps in
`target/dukovo/recordings/`, and says how to play it:

```
$ dukovo replay target/dukovo/recordings/clock/tests-random-318.recording
played   6 steps
```

The app opens as it stood when it failed, and goes on from there. `--to 5`
stops one step before.

One seed tries one way through the app. To try many, give the tests time:

```
$ dukovo test --explore 10m
```

After the other tests, each test that calls `explore` runs again and again
with another seed, on every core, until the time is over. The tests share
the time evenly, and one that fails is not run again. A run that does not
end long after the others did is a failure too. The line `explored` says
how many runs there were and with which seeds.

## Recordings

A debug build of an app writes down what enters it: each command, the
answers and results of its tasks, and the time. Played in another process,
the app runs the same commands and stands where it stood, with no task
started and no file written. `dukovo run --watch` and `dukovo preview` have
each new version go on so.

A test plays one with `replay`:

```rust
let recording = Recording::read("tests/recordings/step-118.jsonl").unwrap();
let mut app = TestApp::new(notes());
let played = app.replay(&recording);
assert!(played.is_whole(), "{played}");
app.expect(Role::Button, "Undo");
```

**Make a Test of This** in the [inspector](dukui-inspector.md) writes such a
test and its recording into the project of an app that `dukovo` runs. It
goes into the module `tests` beside the function that makes the app, one
like `fn notes() -> App`, and fails until you write its last line.
`app.recording().save(..)` writes a recording from a test.

What an internal command carries is in the recording when its type derives
serde's `Serialize` and `Deserialize`, also inside a `Carried`. Playing ends
at a command that carries anything else, and `played` names the type. A
`Secret` is written down as an empty one.

## Troubleshooting

- A result is not there yet: call `settle()` before the check.
- "leaves out of its `uses`": add the permission the failure names to that
  command's `#[command(uses(..))]`.
- A name is not found: the failure names what was there; names are the
  English messages unless the test sets other languages.
