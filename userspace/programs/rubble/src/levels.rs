// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 20 levels, read from the text files in `levels/` when the game is
//! built.
//!
//! A file starts with the level's name, then a line with its two colors,
//! then up to [`ROWS`] rows of [`COLUMNS`] characters: `.` for nothing,
//! `1` for a plain brick, `2` tough, `3` hard, `#` steel and `*` a plain
//! brick that always drops a capsule. The tests at the bottom hold every
//! level to the rules the design sets: it reads, it has bricks to break,
//! it has at most 120 bricks, and the ball can reach every brick that
//! breaks. When a level misbehaves, read its file first.

use std::sync::OnceLock;

use crate::physics::{COLUMNS, Cell, Grid, ROWS};

/// The most bricks, steel included, that a level may have.
pub const MOST_BRICKS: usize = 120;

/// A color of the palette a level's wall blends between.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hue {
    /// A warm red.
    Coral,
    /// A yellow.
    Amber,
    /// A yellow green.
    Lime,
    /// A blue green.
    Teal,
    /// A light blue.
    Sky,
    /// A blue purple.
    Violet,
}

impl Hue {
    /// The color `name` spells, in lower case.
    fn named(name: &str) -> Option<Hue> {
        Some(match name {
            "coral" => Hue::Coral,
            "amber" => Hue::Amber,
            "lime" => Hue::Lime,
            "teal" => Hue::Teal,
            "sky" => Hue::Sky,
            "violet" => Hue::Violet,
            _ => return None,
        })
    }
}

/// One level.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Level {
    /// The level's name, as the status strip and the reader say it.
    pub name: String,
    /// The two colors the wall blends from left to right.
    pub hues: (Hue, Hue),
    rows: Vec<[Cell; COLUMNS]>,
}

impl Level {
    /// Reads a level from the text of its file.
    ///
    /// # Errors
    ///
    /// A message saying which line of the text is wrong and why.
    pub fn parse(text: &str) -> Result<Level, String> {
        let mut lines = text.lines();
        let name = lines.next().filter(|name| !name.is_empty()).ok_or("the name is missing")?;
        let colors = lines.next().ok_or("the line of colors is missing")?;
        let mut names = colors.split_whitespace();
        let mut hue = || {
            let word = names.next().ok_or("the line of colors needs two colors")?;
            Hue::named(word).ok_or_else(|| format!("`{word}` is not a color of the palette"))
        };
        let hues = (hue()?, hue()?);
        let rows = lines
            .enumerate()
            .map(|(number, line)| {
                parse_row(line).map_err(|why| format!("row {}: {why}", number + 1))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if rows.len() > ROWS {
            return Err(format!("{} rows where {ROWS} are the most", rows.len()));
        }
        Ok(Level { name: name.to_owned(), hues, rows })
    }

    /// The wall of bricks the level starts with.
    pub fn grid(&self) -> Grid {
        Grid::from_rows(&self.rows)
    }
}

fn parse_row(line: &str) -> Result<[Cell; COLUMNS], String> {
    let mut row = [Cell::Empty; COLUMNS];
    if line.chars().count() != COLUMNS {
        return Err(format!("{line:?} is not {COLUMNS} characters"));
    }
    for (cell, letter) in row.iter_mut().zip(line.chars()) {
        let brick = |strength: u8, drops: bool| Cell::Brick { strength, left: strength, drops };
        *cell = match letter {
            '.' => Cell::Empty,
            '1' => brick(1, false),
            '2' => brick(2, false),
            '3' => brick(3, false),
            '*' => brick(1, true),
            '#' => Cell::Steel,
            other => return Err(format!("`{other}` is not a brick")),
        };
    }
    Ok(row)
}

/// The text of each level's file, in order.
const FILES: [&str; 20] = [
    include_str!("levels/01-arch.txt"),
    include_str!("levels/02-diamond.txt"),
    include_str!("levels/03-steps.txt"),
    include_str!("levels/04-wave.txt"),
    include_str!("levels/05-ring.txt"),
    include_str!("levels/06-footing.txt"),
    include_str!("levels/07-keystone.txt"),
    include_str!("levels/08-lintel.txt"),
    include_str!("levels/09-hearth.txt"),
    include_str!("levels/10-buttress.txt"),
    include_str!("levels/11-rivets.txt"),
    include_str!("levels/12-gates.txt"),
    include_str!("levels/13-anvil.txt"),
    include_str!("levels/14-lattice.txt"),
    include_str!("levels/15-spire.txt"),
    include_str!("levels/16-quarry.txt"),
    include_str!("levels/17-collapse.txt"),
    include_str!("levels/18-cairn.txt"),
    include_str!("levels/19-landslide.txt"),
    include_str!("levels/20-keep.txt"),
];

/// The levels, first to last. A level that does not read is a mistake in
/// the file that the tests catch before a build ships.
///
/// # Panics
///
/// If one of the embedded files does not read.
pub fn all() -> &'static [Level] {
    static LEVELS: OnceLock<Vec<Level>> = OnceLock::new();
    LEVELS.get_or_init(|| {
        FILES
            .iter()
            .enumerate()
            .map(|(index, text)| {
                Level::parse(text).unwrap_or_else(|why| panic!("level {}: {why}", index + 1))
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bricks(level: &Level) -> impl Iterator<Item = ((usize, usize), Cell)> + '_ {
        level.rows.iter().enumerate().flat_map(|(row, cells)| {
            cells.iter().enumerate().map(move |(column, &cell)| ((column, row), cell))
        })
    }

    #[test]
    fn there_are_twenty_levels() {
        assert_eq!(all().len(), 20);
    }

    #[test]
    fn every_level_reads_and_is_named() {
        for (number, text) in FILES.iter().enumerate() {
            let level =
                Level::parse(text).unwrap_or_else(|why| panic!("level {}: {why}", number + 1));
            assert!(!level.name.is_empty());
        }
    }

    #[test]
    fn the_levels_the_mockups_name_keep_their_names() {
        let names: Vec<&str> = all().iter().map(|level| level.name.as_str()).collect();
        assert_eq!(names[0], "Arch");
        assert_eq!(names[1], "Diamond");
        assert_eq!(names[2], "Steps");
        assert_eq!(names[3], "Wave");
        assert_eq!(names[4], "Ring");
        assert_eq!(names[6], "Keystone");
        assert_eq!(names[11], "Gates");
    }

    #[test]
    fn no_two_levels_share_a_name() {
        let mut names: Vec<&str> = all().iter().map(|level| level.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 20);
    }

    #[test]
    fn the_mockups_levels_are_drawn_as_the_mockup_page_has_them() {
        let keystone = all()[6].grid();
        let top: String = (0..COLUMNS)
            .map(|column| match keystone.cell(column, 0) {
                Cell::Brick { strength: 3, .. } => '3',
                _ => '.',
            })
            .collect();
        assert_eq!(top, ".....333.....");
        let gates = all()[11].grid();
        assert_eq!(gates.cell(4, 3), Cell::Empty);
        assert_eq!(gates.cell(6, 3), Cell::Steel);
        assert_eq!(gates.cell(0, 3), Cell::Steel);
    }

    #[test]
    fn every_level_has_bricks_to_break() {
        for level in all() {
            assert!(level.grid().breakable() > 0, "{} has nothing to break", level.name);
        }
    }

    #[test]
    fn every_level_has_at_most_120_bricks() {
        for level in all() {
            let count = bricks(level).filter(|(_, cell)| cell.is_solid()).count();
            assert!(count <= MOST_BRICKS, "{} has {count} bricks", level.name);
        }
    }

    #[test]
    fn the_four_sets_bring_in_their_ideas() {
        let kinds = |level: &Level| {
            let mut found = [false; 3];
            for (_, cell) in bricks(level) {
                if let Cell::Brick { strength, .. } = cell {
                    found[usize::from(strength) - 1] = true;
                }
            }
            found
        };
        let has_steel = |level: &Level| bricks(level).any(|(_, cell)| cell == Cell::Steel);
        let has_capsule_brick = |level: &Level| {
            bricks(level).any(|(_, cell)| matches!(cell, Cell::Brick { drops: true, .. }))
        };
        for level in &all()[..5] {
            assert_eq!(kinds(level), [true, false, false], "{} is plain bricks", level.name);
            assert!(!has_steel(level));
        }
        for level in &all()[5..10] {
            let found = kinds(level);
            assert!(found[1] || found[2], "{} has no tough or hard brick", level.name);
            assert!(!has_steel(level));
        }
        for level in &all()[10..15] {
            assert!(has_steel(level), "{} has no steel", level.name);
        }
        for level in &all()[15..] {
            assert!(has_steel(level) && has_capsule_brick(level), "{} lacks a part", level.name);
        }
    }

    #[test]
    fn every_breakable_brick_can_be_reached_from_below_the_wall() {
        for level in all() {
            let rows = level.rows.len();
            let open =
                |column: usize, row: usize| row >= rows || level.rows[row][column] != Cell::Steel;
            let mut seen = vec![[false; COLUMNS]; rows + 1];
            let mut stack: Vec<(usize, usize)> =
                (0..COLUMNS).map(|column| (column, rows)).collect();
            for &(column, row) in &stack {
                seen[row][column] = true;
            }
            while let Some((column, row)) = stack.pop() {
                let neighbors = [
                    column.checked_sub(1).map(|left| (left, row)),
                    (column + 1 < COLUMNS).then_some((column + 1, row)),
                    row.checked_sub(1).map(|above| (column, above)),
                    (row < rows).then_some((column, row + 1)),
                ];
                for (next_column, next_row) in neighbors.into_iter().flatten() {
                    if !seen[next_row][next_column] && open(next_column, next_row) {
                        seen[next_row][next_column] = true;
                        stack.push((next_column, next_row));
                    }
                }
            }
            for ((column, row), cell) in bricks(level) {
                if matches!(cell, Cell::Brick { .. }) {
                    assert!(
                        seen[row][column],
                        "{}: the brick at {column}, {row} is walled in",
                        level.name
                    );
                }
            }
        }
    }

    #[test]
    fn a_file_with_a_wrong_row_says_which() {
        let error = Level::parse("Odd\ncoral amber\n.............\n...\n").unwrap_err();
        assert!(error.starts_with("row 2:"), "{error}");
    }

    #[test]
    fn a_file_with_an_unknown_color_or_brick_is_refused() {
        assert!(Level::parse("Odd\ncoral mauve\n.............\n").unwrap_err().contains("mauve"));
        assert!(Level::parse("Odd\ncoral amber\n....x........\n").unwrap_err().contains('x'));
        assert!(Level::parse("Odd\ncoral\n").is_err());
    }

    #[test]
    fn a_file_with_too_many_rows_is_refused() {
        let text = format!("Tall\ncoral amber\n{}", ".............\n".repeat(15));
        assert!(Level::parse(&text).unwrap_err().contains("15 rows"));
    }
}
