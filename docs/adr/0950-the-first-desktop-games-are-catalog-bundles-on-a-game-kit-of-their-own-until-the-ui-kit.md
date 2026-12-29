<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0950. The first desktop games are catalog bundles on a game kit of their own, until the UI kit

- Status: Superseded by [1320](1320-the-five-games-are-projects-outside-the-workspace-built-with-the-released-sdk-alone.md); its folders were named by the app's name since [0930](0930-an-app-s-folders-are-named-by-the-last-part-of-its-id-bound-to-it-for-good-on-the-machine.md)
- Date: 2026-12-02

## Context

The 1.1 desktop has a window server, a terminal and the desktop's own
programs, and nothing to play. Two small games show what a window of
the desktop can do, from the keys by their place to the screen reader,
and give people something of their own to do in it: Meander, a snake
game with classic boards and ten mazes, and Rubble Rebound, a
brick-breaker with capsules that change the paddle and the ball.

The UI kit and the SDK that apps are meant to be written on come with
release 1.5. Until then a program that shows a window speaks the
window server's protocols itself, as the terminal does (ADR 0860).
Both games need the same things from the desktop: a window, its
pictures, the keys, the pointer, the scheme, the screen reader, and a
way back after the window server starts again (ADRs 0865, 0866).

## Decision

- **Each game is a bundle of the catalog, built from this
  repository's tree** (ADR 0860): `ports/meander` and `ports/rubble`,
  with the crates `userspace/programs/meander` and
  `userspace/programs/rubble`. Each asks for the `display` permission
  alone (ADR 0841): no network, and no files but its own folder,
  `~/app-data/org.dukovo.meander` and `~/app-data/org.dukovo.rubble`.
  Its command runs in the bundle's sandbox: a recipe's commands run
  with the caller's access unless the recipe says `runs_with =
  "sandbox"`, which these are the first to say.
  Each has its manual page in section 6.
- **They share one crate, `game-kit`, and nothing else uses it.** It
  holds what must behave the same in both: PCG32 random numbers
  seeded from the system or from `--seed`, so that a seed replays a
  game on every machine; best scores in a JSON file that every save
  reads again and merges, keeping the higher of each, before it is
  written beside and renamed over the old one, so that two copies of
  a game lose nothing, and a file that cannot be read is kept as
  `.bad`; keys named by their place on the keyboard (evdev codes), so
  that W A S D sit under the same fingers on any layout; and the
  window.
- **The window part of `game-kit` is a small trait.** A game hears
  what happens (`Heard`), says when it next has something due, paints
  into a `window_frame::Canvas` and says which rectangles changed, and
  describes itself as a tree for the screen reader. `game-kit` keeps
  the rest: the `xdg_toplevel` with the frame the window server draws,
  a few shared-memory buffers (ADR 0851) so that a game never waits for
  one, the damaged rectangles alone copied and told, frames asked for
  only while something moves, the fractional scale, the scheme told by
  the title bar, the pointer held to the window with the mouse's own
  motion while a game wants it (ADR 0728), the tree built and sent
  only while a reader listens (ADR 0880), the session's name for the
  window (ADR 0729), SIGINT and SIGTERM taken as a close, and the
  search for a window server that started again: every 250 ms for 30
  seconds, then the game saves and ends.
- **The rules know nothing of screens.** Each game keeps its rules
  apart from its drawing, and the rules are tested on the host.
  Rubble Rebound's run 240 steps a second in whole numbers, 256ths of
  a unit, with no floating point in anything that decides where a
  ball goes, and each step sweeps a ball along its path, so that a
  ball never passes through a brick at any speed and a seed gives the
  same game at any screen rate. Meander moves on a clock of its own
  and glides from cell to cell at the screen's rate.
- **The games take the desktop's look.** They follow its scheme,
  dark, light or high contrast, with the colors of its token set, and
  write in its fonts, or in the consoles' letters where those are not
  installed. High contrast uses whole colors only, and nothing is told
  apart by color alone.
- **They pause whenever the person is not there:** when the keyboard
  goes to another window, the window is minimized, or the window
  server is gone.
- **Both are stopgaps.** They are written again on the UI kit and the
  SDK after release 1.5, and `game-kit` goes with them. It is not an
  SDK: it makes no promise to any other program, and its interfaces
  change with the two games.

## Alternatives

- **Waiting for the UI kit.** The desktop would have nothing to play
  until 1.5, and the window server's protocols would have no program
  of the catalog besides the terminal to use them as an app does.
- **Each game with its own window code.** About 3,000 lines twice,
  which would drift apart: one game would come back after a restart
  of the window server and the other not.
- **Porting SDL and writing the games on it.** A large C library and
  the Wayland libraries it needs, none of them ported, for two games
  that last until 1.5; and SDL's windows would not tell the desktop's
  screen reader anything.
- **A text version of Meander in the same program.** Designed, then
  left out: a second front end with its own tests, for a game that is
  written again after 1.5.
- **Rules on floating point and the time between frames.** A ball
  then goes through a thin row of bricks when a frame comes late, and
  a seed no longer replays a game.

## Consequences

- The catalog has its first two games, each a sandboxed bundle with
  only the `display` permission, and the desktop has programs that use
  the held pointer, the reader's tree and the window server's restart
  as an app of the catalog would.
- `game-kit` is a second client of the window server's protocols
  beside the terminal. A change to those protocols is checked against
  both, by the games' boot test, `desktop-games`.
- When a record goes missing, its `.bad` file is beside it in the
  game's folder. When a game is not where it should be on the screen,
  its standard error and the boot test say why.
- Nothing is promised past 1.5: the games' rewrite on the UI kit may
  change their look, their files and their keys.
