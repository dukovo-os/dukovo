<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1249. A trace joins what the kernel saw of an app with what the app says it did

- Status: Accepted
- Date: 2026-12-24

## Context

An app that stutters shows its developer a late frame and nothing of why.
The kernel can tell every call that a process makes and how long each took
(ADR 0095), which `rtrace` prints a line each: thousands of lines a second,
none of which says for which command, or for which picture, the app asked.
DukUI knows the commands, the views and the frames, and nothing of the
calls that were made for them.

A trace also changes what it measures. The kernel makes a traced process
wait while its trace is full, and a call that is written down takes longer
than one that is not. And it holds what a person typed and read, unless
somebody leaves it out.

## Decision

- **A trace is a row of parts from three hands.** The kernel gives each
  call with its time, its answer and the return addresses that led to it.
  DukUI gives marks: a stretch for each turn, command, view, layout and
  picture, and for each `dukui::span!` of the app's own, and a frame with
  when it was due and when it showed. `dukovo` adds the lines of the app's
  code, which only the developer's computer has. All times are of one clock,
  and `dkv::trace` has the one form they are written in, on the way and in
  a file: a version, then parts that say their length, so that a later one
  may add to both.
- **Only an app that runs from its developer's folder is traced.** It is
  `bundle develop --trace` that asks, in the session of the person whose
  app it is (ADR 1244), and the runner refuses an installed app. There is
  no way to trace what another person runs, or what the person has from
  the catalog.
- **What was read and written is left out where it is first seen.** The
  runner on the computer the app runs on drops it before anything is sent
  or kept. `--data` keeps the first of each. Paths and addresses stay, as a
  trace without them says nothing, and the window and the manual say so.
- **The app is waited for by nobody.** A thread of the runner does nothing
  but empty the kernel's trace into memory, up to a bound. What comes past
  that is dropped and counted, and the counts are in the trace: a window
  that says "none lost" has been told so. A mark is written to memory that
  its thread has, and handed over in a pipe that refuses rather than waits.
- **A release holds no mark.** They are in debug builds and in those of
  `--profile trace`, which is a release's in all else. In every other build
  the calls compile to nothing, and neither the marks' names nor those of
  the app's spans are in its program.
- **The trace says what it cost.** Its end has how long the app ran and how
  much of that the kernel spent on writing the trace, and what is shown is
  the part of the one in the other.
- **One model, and three that show it.** `trace-model` reads a trace,
  which may be anybody's file, within bounds, and answers in the time it
  takes to draw the answer: every row is sorted by time and has a tree of
  how far its things reach, so that a picture of an hour costs what one of
  a second does. The window, `--summary` and `--export chrome` are made
  from it, and say the same.
- **What can be better is a short list of rules**, each of which looks for
  one thing that has one remedy: a file or a service that `run` or `view`
  waited for, work that held up the window, a file read in small pieces,
  one opened again and again. A rule that would often be wrong is not in
  the list.
- **The window is a program of its own**, `dukovo-trace`, as the preview's
  is (ADR 1246), made with DukUI. The lanes and the flame graph are widgets
  that the keyboard goes through thing by thing and that a screen reader is
  told of, and the table has the same in rows. Time runs from left to right
  in every language, and all else as the language is read.

## Alternatives

- **Samples of where the processor is**, as `perf` takes them. They show
  what computes, and a late frame mostly waits. They need a timer
  interrupt that walks stacks, which the kernel does not have yet; a later
  phase adds them to the same file.
- **The kernel's trace alone, with the frames guessed from the calls.** A
  frame would be a send to the desktop. Which command it was for, and what
  the app was laying out meanwhile, nobody could tell.
- **Marks in every build, turned on by a variable.** An app from the
  catalog could then be looked into by whoever starts it, and each release
  would carry the names of its developer's spans.
- **A file in Perfetto's own format, shown in its page.** Its form is
  protocol buffers of a hundred kinds, its page is a web app on another's
  server, and it knows nothing of commands and of a refusal's reason.
  `--export chrome` serves who wants it.
- **Slowing the app until all is written.** Nothing would be lost, and a
  slow wire to the developer's computer would be measured as a slow app.

## Consequences

- An app runs slower while it is watched, most of all one that makes many
  small calls. The status line says by how much.
- The kernel remembers what the stacks of an app's threads held at their
  last calls, 16 KiB for each of 16 threads, for as long as the trace
  lasts. A call then costs what changed on its stack, not all there is.
- A process has one trace. While `dukovo trace` runs, `rtrace` cannot look
  at the app, and the app's refusals are not explained as `dukovo run`
  explains them (ADR 1245).
- An app that does not use DukUI has its calls and no commands or frames.
  `sysapi::marks` is small enough for another toolkit to write.
- A trace has the paths of the app's files and the names of the computers
  it spoke to. Who sends one on sends those.
- A thing added to DukUI's turn, such as another step before a frame shows,
  needs its mark, or its time is seen as time in which nothing was done.
