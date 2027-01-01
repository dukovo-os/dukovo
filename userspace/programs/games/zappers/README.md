<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Zenith Zappers

Fly under the night sky and shoot down drones that hang in the shape of a
constellation. With the last of them gone its lines join up. There are twenty
stages with a boss on every fifth, and Endless after them. The home page is the
person's own sky, with every figure that is joined up.

```
dukovo preview
dukovo run
dukovo test
```

| Folder | What it has |
|---|---|
| `src/rules` | The game itself, with no clock and no picture |
| `src/stages.rs` | The reader of the stages, and how their files are written |
| `src/draw` | The sky, the figures and all that flies, from the colors in `look.toml` |
| `src/world` | The canvas: the steps of a game under way, what steers the ship, and the lights that pass |
| `src/app` | The pages, plates, windows and commands |
| `src/kept` | The files, and the lock that lets one window play at a time |
| `stages` | The stages, one text file each |
| `i18n` | The words |

The pictures in `tests/golden` are drawn anew with `DUKUI_BLESS=1 cargo test`; look at
each beside the one before. Some tests are run by hand, in a release build:

```
cargo test --release -- --ignored --nocapture how_    # how hard and how busy each stage is, and how far players come
cargo test --release -- --ignored sheet               # a picture of all twenty figures
ZAPPERS_BLESS=1 cargo test --release recorded         # the recorded games anew, once the rules changed
```
