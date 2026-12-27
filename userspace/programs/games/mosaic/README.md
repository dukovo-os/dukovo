<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Mine Mosaic

Clear a board of mines, and the picture under it is yours. A board that is
never a guess can be cleared by reasoning from the first press, and after a
loss the game shows what could have been known.

```
cargo run
cargo test
cargo test --release
cargo test --release sheets -- --ignored
```

The third runs the solver's tests on many more boards, and the fourth writes
the pictures into sheets to look at. With `DUKUI_BLESS=1`, `cargo test` draws
the pictures of the window in `tests/golden` anew: look at each beside the one
before.

| Folder | What it has |
|---|---|
| `src/rules` | The game itself, with no clock and no picture |
| `src/solver` | Proofs about closed tiles, and how likely each is a mine |
| `src/pictures` | The reader of the pictures, and the colors of their small tiles |
| `src/draw` | The board on its canvas, and what moves on it |
| `src/app` | The windows, and what goes between them |
| `src/say` | What a tile, a press and a reason are in words |
| `src/kept` | The boards under way, the results and the pictures on the disk |
| `src/preferences.rs` | The person's choices and keys |
| `pictures` | The pictures, one text file each |
| `look.toml` | The game's own colors and sizes, in every scheme |
