<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Suit Yourself

Five solitaires and one good deck: Klondike, Spider, FreeCell, TriPeaks and
Pyramid. A deal that can be won is found before the cards are dealt, a game
that can't be won any more says so, and shows the last moment to win from.

```
dukovo preview
dukovo run
dukovo test
```

| Folder | What it has |
|---|---|
| `src/rules` | The five games, with no clock and no picture, and all that a person may see of a table |
| `src/solver` | The search that knows whether a game can still be won, for hints, deals and the way back |
| `src/draw` | The deck: its faces, backs and cloths, from the colors in `look.toml` and the shapes in `deck.txt` |
| `src/app` | The table, the pages, plates, windows and commands |
| `src/say.rs` | The words for a card, a pile and a move |
| `src/kept` | The files: results and the games under way |
| `i18n` | The words |

The pictures in `tests/golden` are drawn anew with `DUKUI_BLESS=1 cargo test`; look at
each beside the one before. Some tests are run by hand, in a release build:

```
cargo test --release -- --ignored --nocapture measure  # how long the search takes
```
