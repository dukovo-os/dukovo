<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Meander

Lead a snake through a garden at night: eat, grow, and don't bite yourself.
Classic is one garden for as long as you last, Mazes are twenty in four
gardens, Today's garden is the same one for everybody, and two can play at
one keyboard. It plays in a window, or with `--text` in a terminal.

```
dukovo preview
dukovo run
dukovo test
```

| Folder | What it has |
|---|---|
| `src/rules` | The game itself, with no clock and no picture |
| `src/mazes.rs` | The reader of the mazes, and what they must keep to |
| `src/draw` | The garden and what is in it, from the colors in `look.toml` |
| `src/world` | The canvas: the steps of a game under way, and the glide between them |
| `src/app` | The pages, plates, windows and commands |
| `src/text` | The game in a terminal, in cells or in lines |
| `src/say` | The words for a screen reader, AI clients and the terminal |
| `src/kept` | The files of the window and the terminal, and the lock that lets one play at a time |
| `mazes` | The mazes, one text file each |
| `i18n` | The words |

The pictures in `tests/golden` are drawn anew with `DUKUI_BLESS=1 cargo test`; look at
each beside the one before. Some tests are run by hand, in a release build:

```
cargo test --release -- --ignored --nocapture the_busiest_frame  # what the busiest frame costs
MEANDER_BLESS=1 cargo test text    # the terminal's screens anew, to be read
```
