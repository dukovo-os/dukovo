<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# DukUI's speed gate

This page is for people who change DukUI, the window server or what they
stand on. CI counts what DukUI's apps cost, step by step, and fails a
change that costs more than the budget in the tree
([ADR 1050](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/1050-dukui-s-speed-is-held-to-counts-of-instructions-in-a-file-and-times-are-reported.md)).

## Running it

```sh
./ob bench --dukui              # every counted row against its budget
./ob bench --dukui typing hover # only these rows
./ob bench --dukui --gate       # fail as CI does
```

`./ob bench --dukui --timed` measures the rows by the clock instead, under
KVM on 4 CPUs at two screen sizes, and gates nothing. `./ob bench --dukui
--since TAG` says how each budget moved since that release, with the
reasons given for raising them, and boots nothing. It also says how the
lab's times moved, from the files of
[`docs/dukui/speed`](https://github.com/dukovo-os/dukovo/blob/main/docs/dukui/speed/README.md):
for a release, `./ob bench --dukui --keep office-desktop LOG...` writes one
from the logs of the lab's runs on that class of machine.

Counting needs QEMU and no KVM: the counts are of instructions, the same on any
machine with the same QEMU. A counted run writes the report to `out/bench/dukui.md`
and what this build costs, in the budgets' form, to
`out/bench/dukui-counts.toml`. The rows and what each one does are listed
by `dukui-speed list`, the program that plays them
(`userspace/programs/dukui/dukui-speed`).

## Reading a failed gate

The command names each thing that broke:

| What it says | What it means |
| --- | --- |
| `ROW NAME: N instructions, +3.0% over its budget` | The count is more than 2 percent over the budget, in both of two runs. For a row at rest, which counts none, one wake-up is over. The counts of `clocks` may be 10 percent over |
| `ROW could not be measured: WHY` | A step found no window or control, or the app or window server still ran 35 seconds after the last step. The latter is work that never ends: a timer that is armed again and again |
| `ROW NAME has no budget` | A new row or number: bless it |
| `ROW NAME was not measured` | A budget whose row or number is gone: bless the whole file |

In the report's table, `window` is the app with the window server and
`machine` is the whole machine, each for one step. A `machine` that grew
while `window` did not points at the kernel or a service. "Over since
main, not by this change" means that main's newest counts are already
over the budget and the change adds under half a percent. It passes, and
main is what needs the fix. "Lower its budget" means that a count fell by
over 2 percent: bless it, so that the gain is kept.

## The rows with the desktop

Most rows have no desktop, so that an app's count is the app's. The rows of
the taskbar, the Super menu and the other panels start the real
desktop(1) over the window server, for a person with 500 apps and 200
notifications kept, and end it after them: `desktop_start`,
`desktop_rest`, `super_menu_first`, `super_menu`, `search`, `center`,
`alt_tab`, `spread`, `previews`, `desktop_title` and `desktop_window`.

- `window` then has the desktop in it, and `desktop` is its part.
- The desktop is never done: its clock changes each minute, and it looks
  at the battery. These rows are read a whole number of minutes apart, so
  each count has the same work of those minutes in it, and
  `super_menu_first` and `desktop_start`, which are one step, have most of
  it.
- By the clock, `complete` is the time from a key to the last frame that the
  desktop drew for it. What the window server moves by itself, such as
  windows on their way into an overview, no program draws. Of that
  `screen_late` is how many of the screen's frames showed a refresh or more
  after they could have, and `screen_longest` how long the longest took to
  draw.

The desktop's program is `speed-desktop`: the system's desktopd(8), told
where the apps and the notifications of the rows are.

## Finding what grew

1. **Which thread.** Under the table the report names the threads that
   took the most of each step. Run the row on main and on your change and
   compare. The kernel's log of the run,
   `out/bench/boot-dukui-speed.log`, also has the other processes that ran,
   as `SPEED-OTHER` lines beside the `SPEED-THREAD` lines.
2. **Whether it is real.** `./ob bench --dukui --runs 5 ROW` boots five
   times and prints how far each count spreads. A spread near the limit is
   a fault to fix in the row or in what it measures, not a budget to raise.
3. **What was done.** `./ob bench --dukui --frames ROW` writes every frame
   of the row's steps to `out/bench/dukui-frames.txt`, from the measuring
   build. Each line is one frame: when its input came, when it was built,
   drawn, committed and shown, the pixels it drew, and counters that only
   grow (views called, elements compared, nodes laid out, paragraphs
   shaped, glyphs rasterized, pixels drawn, bytes copied, allocations,
   waiting for the pools' locks, the pools' jobs, pictures that came to a
   widget). The difference between two lines of a counter says what a step
   did that it did not before. A step that draws two frames where it drew one is the
   usual find.

## Raising a budget

A change that costs more for a reason says what the reason is:

```sh
./ob bench --dukui --bless --why "the list tells screen readers each row's place" typing
```

This writes the counts into
`userspace/programs/dukui/dukui-speed/budgets.toml` with the reason
beside each raised row. Name the rows to raise: the others keep their
counts. Without rows named, the whole file is written from this run.
Never edit the file by hand. Settle a conflict in it by blessing again on
the merged tree. A new QEMU or toolchain moves many counts and blesses the
file in a change of its own.

## The measuring build

An app built with DukUI's feature `measure` and started with
`DUKUI_MEASURE=PATH` sends a line for each frame to the Unix stream
socket at `PATH`: the frame's times, damage, buffers and layers, and the
counters above. A line that does not fit into the socket is dropped, and
the next says how many were lost (`lost=N`). `DUKUI_POOL_CPUS=N` makes
the pools and the renderer behave as on `N` CPUs. With
`DUKUI_CALLED_BY_OWN` set, the app takes a connection of its own user's
programs for the service that brings the calls of AI clients, so that a
row can call it. None of these does anything in an app as it ships. The
times come from the clock, so they
differ from machine to machine, and no timed row gates.

## Atlas's rows

`start_atlas`, `window_atlas`, the three `folder_` rows, `sort_date`,
`scroll_details`, `scroll_icons`, `rest_atlas` and `memory_atlas` play
Atlas, the file manager, over files that each row makes. Nobody is signed
in on the machine that counts, so docd(8) has no authd(8) to start it:
`speed-docd` is docd with the little played that it asks of authd, and
`speed-atlas` is Atlas with that docd.

A folder of 100,000 files is timed and not counted, and `sort_date` counts
10,000: without KVM the files take longer to make than the row to play.
`memory_atlas` makes them once, and says what Atlas holds while that folder
is open and after it was left.
`first_screen` ends at the frame that laid out a full screen of files. One
with the place alone lays out less than half as much, which is how the two
are told apart (`SCREEN` in `dukui-speed/src/rows/atlas.rs`). A test there
says when Atlas's window has changed so much that the number is wrong.

`pictures_atlas` opens a folder of 60 photos of 12 megapixels with large
icons on the whole screen. `first_picture` and `all_pictures` are the times
to its small pictures when the photos are new, and `first_kept` and
`all_kept` those in an Atlas started anew, which has them from docd.
`preview_atlas` shows one photo after the other with Space: `small` ends
at the frame with the small picture, and `sharp` at the one with the photo.

`search_atlas` types a word in the search of a home with 200,000 files and
takes it back. `found` is the time from a letter to the last frame that came
of it. `speed-findd` is findd(8) with an index of that home, which has the
names of the files alone: nothing is inside them. `rest_findd` says how
large that index is (`index`), what memory findd has right after a question
(`_asked`) and once it let the names go again, and how often it wakes in a
minute. By the clock it has 200,000 files, and 20,000 when it is counted.

## The rows of games

`game` and `game_full` play the busiest frame a game is expected to have
([Games](dukui-games.md)) for ten seconds: 26 drones, 40 shots, a bolt of light
and seven glows that add their light, over a sky. `game` is in a window of 944 by
640 pixels and `game_full` on the whole screen. The picture follows from the
frame's number alone, so each run draws the same.

Counted, a step is ten frames that a key asks for. A second of the game would
not do: on the counting machine an instruction is a nanosecond, so a frame that
takes a little more than a refresh has every second one left out, and the count
of a second falls as the drawing gets slower.

By the clock, `draw` is the loop and the drawing of its frame. It is to stay under
3 ms in the window and 6 ms at 1920 by 1080, and `missed` is to be 0. Those
limits are for a real machine: a virtual one draws more slowly.

## Beside other toolkits

`./ob twins` boots Linux with the same small apps written in GTK 4, Qt 6
Widgets and Electron, and plays the rows on them. A number that has the
same name in two reports is of the same steps, so they are read side by
side. The counted rows' `window` is of steps of their own (smaller files,
fewer steps) and has no partner.

What answers a step is read off the wire for all of them, by a relay
between the app and its window server (`wire-times`), and no toolkit's own
word is taken for it. `wire` is the time from the moment an input went to
the app to the last frame it committed before 300 ms without one, or from
a new size to the frame that acknowledged it. `--timed` gives DukUI's rows
the same number, from its apps as they ship. It stands beside `response`,
which an app of the measuring build tells itself and which starts earlier,
at the input's stamp in the window server.

`wire_first` ends at the first frame of the answer instead. The two are one
where a step is drawn at once. They are far apart for Electron's wheel,
which glides to the new place over many frames: `wire_first` says when the
person sees it move, `wire` when it stands still.

`cpu` is the CPU time of a step in the app and its window server together,
which is windowd here and labwc there. `private` is the memory that one more
app of the kind takes: pages with no file behind them, and those of a file
that were written. `program` is its share of the pages of its files, and
`windows` the pictures of its windows and what else its processes share.

`answered`, `unanswered` and `dropped` say how many of the steps had an
answer, how many had none within 2 seconds, and how many came while a
frame was still under way. A comparison with many in the last two says
little.

On a real machine the lab runs both: `./ob lab run dukui/speed --machine M`
times DukUI's rows, and `./ob lab run dukui/toolkits --machine M` boots Linux
on it with the other toolkits. That one takes an hour and runs by name only,
and `./ob lab` makes its kit once `./ob twins` was run there.

After a change to a twin, run `tools/twins/check.sh` on a machine that has
the toolkits, which starts every app of all three and looks for warnings. No
CI job does.

## Adding a row

A row is in `dukui-speed/src/rows/`: its name, what it is, and either
steps (which are counted, timed or both) or a measurement of its own. It
finds windows and controls before it measures, waits for what it can see
rather than for a time, and leaves no step's work to run into the next.
Then bless it.

## Troubleshooting

- "the budgets were counted by QEMU X and this is QEMU Y": use the
  version the file names, or bless it in a change of its own.
- "the app's program is not shared": the program's file has write bits, so
  each copy of it counts as private memory.
- A row that fails only in CI: take `dukui-frames.txt` of the row on both
  builds and compare the frames of one step.
- The boot does not end: `out/bench/boot-dukui-speed.log` shows the last
  row that reported.
