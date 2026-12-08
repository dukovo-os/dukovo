// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 20 stages of Zenith Zappers, read from the text files in
//! `stages/` when the game is built.
//!
//! A file starts with the stage's name. A boss stage follows it with one
//! line, `boss` and the boss's word (`lantern`, `loom`, `orrery` or
//! `zenith`). Any other stage follows it with the formation, from one to
//! [`ROWS`] rows of [`COLUMNS`] characters (`D` Dart, `K` Kite, `S` Seed,
//! `P` Prism, `.` empty), a blank line, and from one to [`MOST_WAVES`]
//! entry waves, one to a line:
//!
//! ```text
//! swoop plain 03 06 12
//! ```
//!
//! The line names a path from [`crate::flight::PATHS`], says whether the
//! wave flies it `plain` or `mirror`ed, and lists the formation slots its
//! drones fill, in the order they fly in, each as the row and the column in
//! two digits. Every drone of the formation is brought in by exactly one
//! wave. The tests at the bottom hold every stage to the rules the design
//! sets; when a stage misbehaves, read its file first.

use std::sync::OnceLock;

use crate::bosses::Kind as BossKind;
use crate::flight::{PathDef, path_named};
use crate::world::Kind;

/// How many rows a formation has at most.
pub const ROWS: usize = 5;
/// How many columns a formation has.
pub const COLUMNS: usize = 10;
/// How many drones a stage may have.
pub const MOST_DRONES: usize = 40;
/// How many entry waves a stage may have.
pub const MOST_WAVES: usize = 6;
/// The units between two columns of the formation.
pub const COLUMN_SPACING: i32 = 36;
/// The units between two rows of the formation.
pub const ROW_SPACING: i32 = 30;

/// The formation's drones, row by row from the top.
pub type Formation = [[Option<Kind>; COLUMNS]; ROWS];

/// Where a formation's slot is while the formation is still, in units.
pub fn slot_position(row: usize, column: usize) -> (i32, i32) {
    (48 + COLUMN_SPACING * column as i32, 64 + ROW_SPACING * row as i32)
}

/// A group of drones that fly in along one path.
#[derive(Clone, Debug)]
pub struct Wave {
    /// The path they follow.
    pub path: &'static PathDef,
    /// Whether they fly its mirror.
    pub mirrored: bool,
    /// The slots they fill, as a row and a column, in order.
    pub slots: Vec<(usize, usize)>,
}

/// One stage.
#[derive(Clone, Debug)]
pub struct Stage {
    /// The name the strip and the reader say.
    pub name: String,
    /// The drones' places; empty for a boss stage.
    pub formation: Formation,
    /// The waves that bring the drones in; none for a boss stage.
    pub waves: Vec<Wave>,
    /// The boss, for a boss stage.
    pub boss: Option<BossKind>,
}

impl Stage {
    /// Reads a stage from the text of its file.
    ///
    /// # Errors
    ///
    /// A message saying which line of the text is wrong and why.
    pub fn parse(text: &str) -> Result<Stage, String> {
        let mut lines = text.lines().enumerate().map(|(number, line)| (number + 1, line));
        let (_, name) = lines.next().filter(|(_, name)| !name.is_empty()).ok_or("no name")?;
        let mut stage = Stage {
            name: name.to_owned(),
            formation: [[None; COLUMNS]; ROWS],
            waves: Vec::new(),
            boss: None,
        };
        let rest: Vec<(usize, &str)> = lines.collect();
        if let Some(&(number, line)) = rest.first().filter(|(_, line)| line.starts_with("boss")) {
            let word = line.strip_prefix("boss").map_or("", str::trim);
            let boss = BossKind::from_word(word)
                .ok_or_else(|| format!("line {number}: `{word}` is not a boss"))?;
            stage.boss = Some(boss);
            return Ok(stage);
        }
        let split = rest.iter().position(|(_, line)| line.is_empty());
        let split = split.ok_or("the formation needs a blank line after it")?;
        if split == 0 || split > ROWS {
            return Err(format!("{split} rows of drones where 1 to {ROWS} are allowed"));
        }
        for (row, &(number, line)) in rest[..split].iter().enumerate() {
            if line.chars().count() != COLUMNS {
                return Err(format!("line {number}: {line:?} is not {COLUMNS} characters"));
            }
            for (column, letter) in line.chars().enumerate() {
                if letter != '.' {
                    let kind = Kind::from_letter(letter)
                        .ok_or_else(|| format!("line {number}: `{letter}` is not a drone"))?;
                    stage.formation[row][column] = Some(kind);
                }
            }
        }
        for &(number, line) in &rest[split + 1..] {
            stage.waves.push(parse_wave(line).map_err(|why| format!("line {number}: {why}"))?);
        }
        stage.check()?;
        Ok(stage)
    }

    /// How many drones the formation holds.
    pub fn drone_count(&self) -> usize {
        self.formation.iter().flatten().flatten().count()
    }

    /// Whether the stage has a drone of `kind`.
    pub fn has(&self, kind: Kind) -> bool {
        self.formation.iter().flatten().flatten().any(|&found| found == kind)
    }

    /// Holds the stage to the rules of the design: few enough drones and
    /// waves, and every drone brought in by exactly one wave.
    fn check(&self) -> Result<(), String> {
        let count = self.drone_count();
        if count == 0 || count > MOST_DRONES {
            return Err(format!("{count} drones where 1 to {MOST_DRONES} are allowed"));
        }
        if self.waves.is_empty() || self.waves.len() > MOST_WAVES {
            return Err(format!("{} waves where 1 to {MOST_WAVES} are allowed", self.waves.len()));
        }
        let mut brought = [[0_u8; COLUMNS]; ROWS];
        for wave in &self.waves {
            for &(row, column) in &wave.slots {
                if self.formation[row][column].is_none() {
                    return Err(format!("a wave flies to the empty slot {row}{column}"));
                }
                brought[row][column] += 1;
            }
        }
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                let wanted = u8::from(self.formation[row][column].is_some());
                if brought[row][column] != wanted {
                    return Err(format!(
                        "slot {row}{column} is brought in {} times, not {wanted}",
                        brought[row][column]
                    ));
                }
            }
        }
        Ok(())
    }
}

fn parse_wave(line: &str) -> Result<Wave, String> {
    let mut words = line.split_whitespace();
    let name = words.next().ok_or("an empty wave")?;
    let path = path_named(name).ok_or_else(|| format!("`{name}` is not a path"))?;
    let mirrored = match words.next() {
        Some("plain") => false,
        Some("mirror") => true,
        other => return Err(format!("{other:?} is not `plain` or `mirror`")),
    };
    let slots = words
        .map(|word| {
            let digits: Vec<usize> =
                word.chars().filter_map(|digit| digit.to_digit(10)).map(|d| d as usize).collect();
            match digits[..] {
                [row, column] if word.len() == 2 && row < ROWS => Ok((row, column)),
                _ => Err(format!("`{word}` is not a slot of a row and a column")),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    if slots.is_empty() {
        return Err("a wave with no slots".to_owned());
    }
    Ok(Wave { path, mirrored, slots })
}

/// The text of each stage's file, in order.
const FILES: [&str; 20] = [
    include_str!("stages/01-first-light.txt"),
    include_str!("stages/02-wings.txt"),
    include_str!("stages/03-arch.txt"),
    include_str!("stages/04-diamond.txt"),
    include_str!("stages/05-the-lantern.txt"),
    include_str!("stages/06-pairs.txt"),
    include_str!("stages/07-gate.txt"),
    include_str!("stages/08-ladder.txt"),
    include_str!("stages/09-crown.txt"),
    include_str!("stages/10-the-loom.txt"),
    include_str!("stages/11-pods.txt"),
    include_str!("stages/12-chevron.txt"),
    include_str!("stages/13-loops.txt"),
    include_str!("stages/14-honeycomb.txt"),
    include_str!("stages/15-the-orrery.txt"),
    include_str!("stages/16-fortress.txt"),
    include_str!("stages/17-pincer.txt"),
    include_str!("stages/18-cascade.txt"),
    include_str!("stages/19-spires.txt"),
    include_str!("stages/20-the-zenith.txt"),
];

/// The stages, first to twentieth. A stage that does not read is a mistake
/// in the file that the tests catch before a build ships.
///
/// # Panics
///
/// If one of the embedded files does not read.
pub fn all() -> &'static [Stage] {
    static STAGES: OnceLock<Vec<Stage>> = OnceLock::new();
    STAGES.get_or_init(|| {
        FILES
            .iter()
            .enumerate()
            .map(|(index, text)| {
                Stage::parse(text).unwrap_or_else(|why| panic!("stage {}: {why}", index + 1))
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_twenty_stages_and_every_one_reads() {
        assert_eq!(all().len(), 20);
        for (number, text) in FILES.iter().enumerate() {
            let stage =
                Stage::parse(text).unwrap_or_else(|why| panic!("stage {}: {why}", number + 1));
            assert!(!stage.name.is_empty());
        }
    }

    #[test]
    fn the_boss_stages_are_5_10_15_and_20() {
        for (index, stage) in all().iter().enumerate() {
            let number = index as u32 + 1;
            match stage.boss {
                Some(boss) => {
                    assert_eq!(boss.stage(), number);
                    assert_eq!(stage.name, boss.name());
                    assert!(stage.waves.is_empty() && stage.drone_count() == 0);
                }
                None => assert!(![5, 10, 15, 20].contains(&number), "stage {number}"),
            }
        }
        let bosses: Vec<_> = all().iter().filter_map(|stage| stage.boss).collect();
        assert_eq!(bosses, BossKind::ALL);
    }

    #[test]
    fn stage_12_is_chevron_as_the_mockup_draws_it() {
        let stage = &all()[11];
        assert_eq!(stage.name, "Chevron");
        let rows: Vec<String> = stage
            .formation
            .iter()
            .map(|row| row.iter().map(|cell| cell.map_or('.', Kind::letter)).collect())
            .collect();
        assert_eq!(rows, ["...P..P...", "..KKKKKK..", ".KK.SS.KK.", "DD.DDDD.DD", "D...DD...D"]);
    }

    #[test]
    fn every_drone_is_brought_in_by_exactly_one_wave() {
        for stage in all().iter().filter(|stage| stage.boss.is_none()) {
            let mut brought = Vec::new();
            for wave in &stage.waves {
                brought.extend(wave.slots.iter().copied());
            }
            let mut wanted = Vec::new();
            for (row, cells) in stage.formation.iter().enumerate() {
                for (column, cell) in cells.iter().enumerate() {
                    if cell.is_some() {
                        wanted.push((row, column));
                    }
                }
            }
            brought.sort_unstable();
            assert_eq!(brought, wanted, "{}", stage.name);
        }
    }

    #[test]
    fn no_stage_has_more_than_40_drones_or_6_waves() {
        for stage in all() {
            assert!(stage.drone_count() <= MOST_DRONES, "{}", stage.name);
            assert!(stage.waves.len() <= MOST_WAVES, "{}", stage.name);
            for wave in &stage.waves {
                assert!(wave.slots.len() <= 8, "{} has a wave of {}", stage.name, wave.slots.len());
            }
        }
    }

    #[test]
    fn every_wave_names_a_known_path() {
        for stage in all() {
            for wave in &stage.waves {
                assert!(path_named(wave.path.name).is_some(), "{}", stage.name);
            }
        }
    }

    #[test]
    fn seeds_come_from_stage_11_and_the_stages_rise() {
        let mut least_of_later = 0;
        for (index, stage) in all().iter().enumerate() {
            assert_eq!(
                stage.has(Kind::Seed),
                index >= 10 && stage.boss.is_none(),
                "{}",
                stage.name
            );
            assert_eq!(
                stage.has(Kind::Prism),
                index >= 5 && stage.boss.is_none(),
                "{}",
                stage.name
            );
            if index == 5 {
                least_of_later = stage.drone_count();
            }
        }
        assert!(least_of_later >= 20);
        let counts: Vec<usize> = all().iter().map(Stage::drone_count).collect();
        assert!(counts[0] <= 12 && counts[18] >= 36, "{counts:?}");
        assert!(counts[..4].windows(2).all(|pair| pair[0] <= pair[1]), "{counts:?}");
    }

    #[test]
    fn no_two_stages_share_a_name_or_a_formation() {
        let mut names: Vec<&str> = all().iter().map(|stage| stage.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 20);
        let mut shapes: Vec<_> = all().iter().map(|stage| stage.formation).collect();
        shapes.sort_by_key(|shape| format!("{shape:?}"));
        shapes.dedup();
        assert_eq!(shapes.len(), 17);
    }

    #[test]
    fn every_slot_is_inside_the_field_with_room_to_sway() {
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                let (x, y) = slot_position(row, column);
                assert!(x - 22 - crate::game::SWAY_AMPLITUDE >= 0);
                assert!(x + 22 + crate::game::SWAY_AMPLITUDE <= crate::world::FIELD_WIDTH);
                assert!(y < 300);
            }
        }
    }

    #[test]
    fn a_file_with_a_wrong_line_says_which() {
        let error = Stage::parse("Odd\n...\n\nswoop plain 00\n").unwrap_err();
        assert!(error.contains("line 2"), "{error}");
        let error = Stage::parse("Odd\nD.........\n\nswoop sideways 00\n").unwrap_err();
        assert!(error.contains("line 4") && error.contains("sideways"), "{error}");
        assert!(
            Stage::parse("Odd\nD.........\n\nnowhere plain 00\n").unwrap_err().contains("nowhere")
        );
        assert!(Stage::parse("Odd\nx.........\n\nswoop plain 00\n").unwrap_err().contains('x'));
        assert!(Stage::parse("Odd\nboss giant\n").unwrap_err().contains("giant"));
    }

    #[test]
    fn a_stage_with_a_drone_left_out_or_brought_twice_is_refused() {
        let missing = Stage::parse("Odd\nDD........\n\nswoop plain 00\n").unwrap_err();
        assert!(missing.contains("slot 01"), "{missing}");
        let twice = Stage::parse("Odd\nD.........\n\nswoop plain 00\nfall plain 00\n").unwrap_err();
        assert!(twice.contains("2 times"), "{twice}");
        let empty = Stage::parse("Odd\nD.........\n\nswoop plain 05\n").unwrap_err();
        assert!(empty.contains("empty slot"), "{empty}");
    }

    #[test]
    fn a_stage_with_too_many_drones_or_waves_is_refused() {
        let full = "DDDDDDDDDD\n".repeat(5);
        let slots: Vec<String> =
            (0..5).flat_map(|r| (0..10).map(move |c| format!("{r}{c}"))).collect();
        let text = format!("Odd\n{full}\nswoop plain {}\n", slots.join(" "));
        assert!(Stage::parse(&text).unwrap_err().contains("50 drones"));
        let waves = (0..7).map(|c| format!("swoop plain 0{c}\n")).collect::<Vec<_>>().concat();
        let text = format!("Odd\nDDDDDDD...\n\n{waves}");
        assert!(Stage::parse(&text).unwrap_err().contains("7 waves"));
    }
}
