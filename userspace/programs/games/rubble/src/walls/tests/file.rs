// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reader and the writer of a wall's file.

use super::*;

const HEAD: &str = "rubble 1\nname: Test\nplace: Old Town\n\n";
const ROW: &str = "cstmgi..........";

fn wrong(file: impl AsRef<[u8]>) -> (usize, Wrong) {
    let WallError { line, what } = read(file.as_ref()).expect_err("an error");
    (line, what)
}

#[test]
fn a_file_gives_its_name_its_place_and_its_bricks() {
    let wall = read(format!("{HEAD}{ROW}\n").as_bytes()).expect("a wall");
    assert_eq!((wall.name(), wall.place()), ("Test", Place::OldTown));
    let bricks: Vec<_> = wall.bricks().collect();
    let first_row: Vec<_> = (0..).map(|column| at(column, 0)).zip(Material::ALL).collect();
    assert_eq!(bricks, first_row);
    assert_eq!(wall.brick(at(6, 0)), None);
    assert_eq!(wall.brick(at(COLUMNS, 0)), None);
}

#[test]
fn each_refusal_names_its_line() {
    assert_eq!(wrong(""), (1, Wrong::NotAWall));
    assert_eq!(wrong("name: Test\n"), (1, Wrong::NotAWall));
    assert_eq!(wrong("rubble\n"), (1, Wrong::NotAWall));
    assert_eq!(wrong("rubble 2\nmore\n"), (1, Wrong::Version));
    assert_eq!(wrong("rubble 1\n"), (2, Wrong::Name));
    assert_eq!(wrong("rubble 1\nTest\n"), (2, Wrong::Name));
    assert_eq!(wrong("rubble 1\nname: \n"), (2, Wrong::Name));
    assert_eq!(wrong("rubble 1\nname: Test\n"), (3, Wrong::Place));
    assert_eq!(wrong("rubble 1\nname: Test\nplace: Moon\n"), (3, Wrong::Place));
    assert_eq!(wrong(format!("{}{ROW}\n", HEAD.trim_end())), (3, Wrong::Place));
    assert_eq!(wrong(format!("{}\n{ROW}\n", HEAD.trim_end())), (4, Wrong::NotEmpty));
    assert_eq!(wrong(format!("{HEAD}{ROW}\nccc\n")), (6, Wrong::RowLength { letters: 3 }));
    assert_eq!(wrong(format!("{HEAD}{ROW}.\n")), (5, Wrong::RowLength { letters: 17 }));
    assert_eq!(wrong(format!("{HEAD}{ROW}\n\n")), (6, Wrong::RowLength { letters: 0 }));
    let capital = ROW.replace('t', "T");
    assert_eq!(wrong(format!("{HEAD}{ROW}\n{capital}\n")), (6, Wrong::Letter { column: 3 }));
    let accent = ROW.replacen('.', "é", 1);
    assert_eq!(wrong(format!("{HEAD}{accent}\n")), (5, Wrong::Letter { column: 7 }));
    let tower = format!("{HEAD}{}", format!("{ROW}\n").repeat(41));
    assert_eq!(wrong(&tower), (19, Wrong::TooManyRows { rows: 41 }));
    let mut bytes = format!("{HEAD}{ROW}\n").into_bytes();
    bytes.extend(b"cc\xffcc");
    assert_eq!(wrong(bytes), (6, Wrong::NotText));
    for what in [Wrong::TooLarge, Wrong::NotText, Wrong::Letter { column: 3 }] {
        let words = WallError { line: 7, what }.to_string();
        assert!(words.starts_with("line 7: "), "{words}");
    }
}

#[test]
fn the_size_is_looked_at_before_anything_else() {
    let mut file = vec![b'x'; MOST_BYTES + 1];
    file[10] = b'\n';
    file[MOST_BYTES] = 0xff;
    assert_eq!(wrong(&file), (2, Wrong::TooLarge));
    file.truncate(MOST_BYTES);
    assert_eq!(wrong(&file), (1, Wrong::NotAWall));
}

#[test]
fn a_file_may_end_its_lines_as_windows_does_and_have_no_last_line_end() {
    let text = format!("{HEAD}{ROW}\n{ROW}");
    assert_eq!(read(text.replace('\n', "\r\n").as_bytes()), read(text.as_bytes()));
    assert!(read(text.as_bytes()).is_ok());
}

#[test]
fn a_name_is_what_can_be_shown_of_it() {
    let named = |name: &str| Wall::new(name, Place::Quarry).map(|wall| wall.name().to_owned());
    assert_eq!(named(" My \u{202e}castle\u{7} ").as_deref(), Some("My castle"));
    assert_eq!(named(&"ß".repeat(90)), Some("ß".repeat(NAME_LETTERS)));
    assert_eq!(named("\u{202e}\u{200b}"), None);
}

/// Reads back what the wall writes.
fn comes_back(wall: &Wall) {
    let text = wall.text();
    assert_eq!(read(text.as_bytes()).as_ref(), Ok(wall), "{text}");
}

#[test]
fn a_wall_that_is_written_reads_as_the_same_wall() {
    let mut random = Random::from_seed(1);
    comes_back(&Wall::new("Nothing yet", Place::Glassworks).expect("a name"));
    for number in 0..500 {
        comes_back(&any_wall(&mut random, number % 17));
    }
}

#[test]
fn the_largest_wall_is_far_under_the_limit() {
    let family = "👩🏽\u{200d}👩🏽\u{200d}👧🏽\u{200d}👦🏽";
    let mut largest = Wall::new(&family.repeat(99), Place::Glassworks).expect("a name");
    for cell in (0..CELLS).map(Cell::at) {
        largest.set(cell, Some(Material::Clay));
    }
    comes_back(&largest);
    assert_eq!(largest.bricks().count(), CELLS);
    assert!(largest.text().len() < 3 * 1024, "{}", largest.text().len());
}

#[test]
fn serde_keeps_a_wall_as_its_text() {
    let wall = any_wall(&mut Random::from_seed(3), 8);
    let kept = serde_json::to_string(&wall).expect("kept");
    assert_eq!(serde_json::from_str::<Wall>(&kept).expect("read back"), wall);
    assert_eq!(serde_json::from_str::<String>(&kept).expect("a text"), wall.text());
    assert!(serde_json::from_str::<Wall>("\"rubble 1\"").is_err());
}

#[test]
fn a_file_cut_off_anywhere_is_an_error_or_a_wall() {
    let text = any_wall(&mut Random::from_seed(5), 12).text().replace("Any", "Zinnenkränze");
    let mut walls = 0;
    for end in 0..=text.len() {
        if let Ok(wall) = read(&text.as_bytes()[..end]) {
            comes_back(&wall);
            walls += 1;
        }
    }
    // The end of the place, two empty lines, and each row with its line end
    // or without.
    assert_eq!(walls, 3 + 2 * usize::from(ROWS));
}

#[test]
fn a_thousand_random_texts_are_errors_or_walls() {
    const LETTERS: &[u8] = b"cstmgi.cstmgi.T \n\r:rubble1nameplaceQuarry\xc3\xa9\x00";
    let mut random = Random::from_seed(7);
    let mut walls = 0;
    for number in 0..1000 {
        let mut text = any_wall(&mut random, 9).text().into_bytes();
        match number % 4 {
            // A letter of a good file changed.
            0 => {
                let place = random.below(text.len() as u32) as usize;
                text[place] = *random.pick(LETTERS).expect("letters");
            }
            // A few changed, cut out or put in.
            1 => {
                for _ in 0..=random.below(3) {
                    let place = random.below(text.len() as u32) as usize;
                    let letter = *random.pick(LETTERS).expect("letters");
                    match random.below(3) {
                        0 => text[place] = letter,
                        1 => text.insert(place, letter),
                        _ => drop(text.remove(place)),
                    }
                }
            }
            2 => {
                let count = random.below(600);
                text = (0..count).filter_map(|_| random.pick(LETTERS).copied()).collect();
            }
            _ => text = (0..random.below(9000)).map(|_| random.below(256) as u8).collect(),
        }
        if let Ok(wall) = read(&text) {
            comes_back(&wall);
            let _ = faults(&wall);
            walls += 1;
        }
    }
    assert!(walls > 50, "{walls}");
}
