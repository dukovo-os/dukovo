<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Rubble Rebound

Break a wall with a ball, and find what holds it up: what nothing holds any
more comes down by itself. The journey is 24 walls in four places. The person
builds walls of their own, and gives them away as small text files.

```
dukovo preview
dukovo run
dukovo test
```

| Folder | What it has |
|---|---|
| `src/rules` | The game itself, with no clock and no picture |
| `src/walls` | A wall: its file, its faults, and the draft that the builder changes |
| `src/levels.rs` | The walls of the journey, and what they must keep to |
| `src/draw` | Bricks, places and all that moves, from the colors in `look.toml` |
| `src/world` | The canvas: the steps of a game under way, and the glide between them |
| `src/app` | The pages, the builder, the windows and the commands |
| `src/kept` | The files: results, the game under way, and the person's walls |
| `levels` | The journey's walls, one `.rubble` file each |
| `i18n` | The words |

The pictures in `tests/golden` are drawn anew with `DUKUI_BLESS=1 cargo test`; look at
each beside the one before. Some tests are run by hand, in a release build:

```
cargo test --release -- --ignored --nocapture the_busiest_frame  # what the busiest frame costs
cargo test --release -- --ignored sheet              # a picture of the journey's walls
RUBBLE_BLESS=1 cargo test --release recorded         # the recorded games anew, once the rules changed
```
