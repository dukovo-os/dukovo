<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Meander

Lead a snake through a garden at night: eat, grow, and don't bite yourself.
Classic is one garden for as long as you last, Mazes are twenty in four
gardens, Today's garden is the same one for everybody, and two can play at
one keyboard.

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
| `src/kept` | The files of both, and the lock that lets one play at a time |
| `mazes` | The mazes, one text file each |
| `i18n` | The words |
