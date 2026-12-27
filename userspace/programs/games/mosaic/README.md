<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Mine Mosaic

Clear a board of mines, and the picture under it is yours. A board that is
never a guess can be cleared by reasoning from the first press, and after a
loss the game shows what could have been known.

```
dukovo preview
dukovo run
dukovo test
```

| Folder | What it has |
|---|---|
| `src/rules` | The game itself, with no clock and no picture |
| `src/solver` | Proofs about closed tiles, and how likely each is a mine |
| `src/pictures` | The reader of the pictures, and the colors of their small tiles |
| `src/draw` | The board on its canvas and what moves on it, from the colors in `look.toml` |
| `src/app` | The pages, plates, windows and commands |
| `src/say` | What a tile, a press and a reason are in words |
| `src/kept` | The files: results with the pictures found, and the board under way |
| `pictures` | The pictures, one text file each |
| `i18n` | The words |

The pictures in `tests/golden` are drawn anew with `DUKUI_BLESS=1 cargo test`; look at
each beside the one before. Some tests are run by hand, in a release build:

```
cargo test --release -- --ignored --nocapture times   # how long boards take to lay and explain
cargo test --release -- --ignored sheets              # the pictures as sheets to look at
```
