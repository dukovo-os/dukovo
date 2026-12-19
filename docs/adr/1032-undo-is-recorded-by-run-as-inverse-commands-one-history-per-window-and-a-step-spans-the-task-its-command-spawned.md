<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1032. Undo is recorded by `run` as inverse commands, whoever sent the command, one history per window; a step is named by its first labeled command, and stays open across the task its command spawned until the task's result command records into it; a task that fails or is canceled adds nothing, and a step left empty is dropped

- Status: Accepted
- Date: 2026-12-19

## Context

An app is easiest to trust when every change can be taken back. If each
control recorded its own undo, a value a script or a client set would not
be undone as the person's own edit is, and an app would have to wire up
Undo again for each way a change can arrive. The command is the one
place every change passes through (ADR 1022). Some changes are also made
in tasks, such as moving files to the trash, where only the task's
result knows how to undo the work.

## Decision

- **`run` records, and controls do not.** When `run` changes something a
  person would want to undo, it calls `cx.undo(inverse)` with the command
  that changes it back, whoever sent the command. An inverse names what
  it changes, so Undo does the right thing whatever is selected or open
  when it is pressed.
- **Redo needs no code.** Running an inverse records its own inverse,
  which becomes the redo step.
- **One command, one step.** Everything recorded while one command runs,
  with the commands it sends by `cx.run_next` and `cx.send`, is one step.
  Undo runs a step's inverses in the reverse of the order they were
  recorded. The step is named by the first command's `.undo` attribute,
  or else by the first labeled command in it, so the standard Undo and
  Redo read "Undo Move Task".
- **Typing is one step.** Steps that one value control sent while the
  person kept editing it, whose commands differ only in their value
  field, merge into one that keeps the first step's inverse. A run ends
  at a pause of a second, a change of focus, or a step another command
  recorded. A command that records no step (a `changes` or `view`
  command, a selection change, a task's result that records nothing)
  does not end a run. `#[command(no_merge)]` keeps each step apart.
  Steps sent any other way never merge.
- **Steps that change nothing are dropped**, merged ones included, as
  when a title is typed and erased within one run.
- **A step stays open across the task its command spawned.** Its name and
  place in the history are kept, and what the task's result records joins
  it, so one Undo takes back the whole job. Undo passes over a step that
  holds nothing yet. A task that fails or is canceled adds nothing to the
  step, and a step left holding nothing is dropped.
- **One history for each window**, holding the steps of the component
  commands and the model commands made in it. A model's step made while
  no window is open waits and joins the first window that opens, and
  when a window closes its model steps join the most recently used one.
- **A step that can no longer run never jams a history.** When the
  inverse of the top step is refused as `gone`, Undo drops the step and
  says so; any other refusal dims Undo with its reason.

## Alternatives

- **Each control records its own undo.** Misses a script's or a client's
  change, and puts the work in every control.
- **Snapshots of the app's state.** Costs memory in proportion to the
  state, cannot undo one window's change and not another's, and loses
  changes other windows or a client made meanwhile.
- **One history for the app.** Ctrl+Z in one window undoes work done in
  another, which the person is not looking at.

## Consequences

- A value set by a client is undone exactly as one the person typed.
- A command whose work is done in a task records nothing itself and lets
  the task's result record, so a job that fails leaves no step.
- An app writes the inverse beside the change, once, in `run`. A command
  whose effect cannot be undone records nothing and asks beforehand.
- Merging is by value, so typing into one note's title and into
  another's are two steps. The runs of a text editor, which end at a
  cursor move or a word boundary, come with the editors in 3b.
