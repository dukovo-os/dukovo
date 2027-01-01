# Comet

A small game: comets fall out of a night sky, and a ship at the bottom breaks
them before they land. The arrows or A and D move the ship, Space fires and P
pauses.

```
dukovo run
dukovo test
```

## Where to look

| File | What it holds |
|---|---|
| `src/rules.rs` | What happens, with no window in it |
| `src/world.rs` | The loop: it plays the game and draws it |
| `src/look.rs` | The colors, and the shapes drawn in them |
| `src/main.rs` | The window: its pages, its commands and what is kept |
| `src/tests.rs` | A thousand games, the loop, the colors, the app and two pictures |
| `stages.toml` | How fast the comets come, stage by stage |

Start with `stages.toml`: change a number and run the game again.
