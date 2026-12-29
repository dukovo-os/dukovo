// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The design's checks of every level: the reader's, and the player's.

use super::{COUNT, FILES, level};
use crate::walls::{Cells, Material, Place, Wall, faults, held};

mod play;
mod sheet;

/// Every level with its number.
fn all() -> impl Iterator<Item = (u8, Wall)> {
    (1..=COUNT).map(|number| (number, level(number).unwrap_or_else(|| panic!("no {number}"))))
}

/// The bricks of `wall` for which `wanted` holds.
fn which(wall: &Wall, wanted: impl Fn(Material) -> bool) -> Cells {
    wall.bricks().filter(|(_, material)| wanted(*material)).map(|(cell, _)| cell).collect()
}

/// The bricks that fall when `first` is broken.
fn fall(wall: &Wall, first: Cells) -> Cells {
    let stand = which(wall, |_| true).without(first);
    let iron = which(wall, |material| material == Material::Iron);
    stand.without(held(stand, iron))
}

#[test]
fn there_are_24_levels_with_the_names_and_places_of_the_drawing() {
    let names = [
        (
            Place::Quarry,
            ["First Arch", "Steps", "The Lintel", "Twin Piers", "Viaduct", "Bell Frame"],
        ),
        (
            Place::OldTown,
            ["City Gate", "Keystone", "Row Houses", "Towers", "Market Hall", "Ramparts"],
        ),
        (
            Place::Glassworks,
            ["Shopfront", "Hothouse", "Bottle Rack", "The Kiln", "Skylight", "Chandelier"],
        ),
        (
            Place::Summit,
            ["Cable Car", "The Lodge", "Icefall", "Radio Mast", "The Dome", "The Cross"],
        ),
    ];
    let mut names = names.into_iter().flat_map(|(place, names)| names.map(|name| (place, name)));
    for (_, wall) in all() {
        assert_eq!(names.next(), Some((wall.place(), wall.name())));
    }
    assert_eq!(names.next(), None);
    assert_eq!((level(0), level(COUNT + 1)), (None, None));
}

#[test]
fn a_level_s_file_is_as_the_builder_writes_it() {
    for ((_, wall), file) in all().zip(FILES) {
        assert_eq!(wall.text(), file, "{}", wall.name());
    }
}

#[test]
fn every_level_can_be_played_to_its_end() {
    for (number, wall) in all() {
        assert_eq!(faults(&wall), [], "{number} {}", wall.name());
    }
}

#[test]
fn a_place_brings_its_materials_and_none_of_a_later_place() {
    use Material::{Clay, Glass, Iron, MossyStone, Sandstone, Stone};
    let mut known = Vec::new();
    for place in Place::ALL {
        let new = match place {
            Place::Quarry => vec![Clay, Sandstone],
            Place::OldTown => vec![Stone, MossyStone],
            Place::Glassworks => vec![Glass],
            Place::Summit => vec![Iron],
        };
        known.extend(&new);
        let walls = || all().filter(|(_, wall)| wall.place() == place);
        for (number, wall) in walls() {
            assert!(wall.bricks().all(|(_, material)| known.contains(&material)), "{number}");
        }
        for material in new {
            let has = |wall: &Wall| !which(wall, |other| other == material).is_empty();
            assert!(walls().any(|(_, wall)| has(&wall)), "{place:?} without {material:?}");
        }
    }
}

#[test]
fn no_level_hangs_on_a_single_brick() {
    for (number, wall) in all() {
        let breaks = which(&wall, Material::breaks);
        let largest = breaks.iter().map(|cell| fall(&wall, [cell].into_iter().collect()).len());
        let largest = largest.max().unwrap_or(0);
        assert!(largest * 2 <= breaks.len(), "{number}: one brick brings down {largest}");
    }
}
