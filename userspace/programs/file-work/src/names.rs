// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Names of files: which a drive takes, what a name becomes when another
//! file has it, and how a file is named while it is not yet whole.

use serde::{Deserialize, Serialize};

/// The longest name, in bytes, on every filesystem Dukovo has. FAT, exFAT
/// and NTFS count 255 units of UTF-16, never more than a name's bytes.
pub const NAME_MAX: usize = 255;

/// What ends the name of a file that is not yet whole, before the four
/// letters that make it one of its own.
const PART: &str = ".part-";

/// Which names a drive takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Names {
    /// Any without a `/`: Btrfs, ext4 and the like.
    #[default]
    Any,
    /// Those Windows can open: FAT, exFAT and NTFS.
    Windows,
}

/// Why a drive refuses a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refused {
    /// There is no name.
    Empty,
    /// `.` and `..` name folders already.
    Dots,
    /// It is over [`NAME_MAX`].
    Long,
    /// This character.
    Character(char),
    /// It ends in a full stop or a space.
    End,
    /// Windows keeps the name for a device.
    Device,
}

/// The names Windows keeps for devices, with or without an ending. After
/// `COM` and `LPT` comes the number of one.
const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let is_port = || {
        let mut letters = stem.chars();
        // To Windows a raised digit is one too.
        let has_number = letters.next_back().is_some_and(|last| "123456789¹²³".contains(last));
        has_number && ["COM", "LPT"].iter().any(|port| port.eq_ignore_ascii_case(letters.as_str()))
    };
    DEVICES.iter().any(|device| device.eq_ignore_ascii_case(stem)) || is_port()
}

fn windows_refuses(c: char) -> bool {
    c < ' ' || c == '\u{7f}' || "\\/:*?\"<>|".contains(c)
}

impl Names {
    /// Whether a drive with these names takes `name`.
    ///
    /// # Errors
    ///
    /// Why it does not.
    pub fn check(self, name: &str) -> Result<(), Refused> {
        if name.is_empty() {
            return Err(Refused::Empty);
        }
        if name == "." || name == ".." {
            return Err(Refused::Dots);
        }
        if let Some(c) = name.chars().find(|c| matches!(c, '/' | '\0')) {
            return Err(Refused::Character(c));
        }
        if self == Names::Windows {
            if let Some(c) = name.chars().find(|&c| windows_refuses(c)) {
                return Err(Refused::Character(c));
            }
            if name.ends_with(['.', ' ']) {
                return Err(Refused::End);
            }
            if is_device(name) {
                return Err(Refused::Device);
            }
        }
        if name.len() > NAME_MAX { Err(Refused::Long) } else { Ok(()) }
    }

    /// `name` as this drive takes it: each character it refuses becomes a
    /// `_`, as does the full stop or space at the end, and a device's name
    /// gets one behind its first part. None when it takes `name` as it is.
    #[must_use]
    pub fn instead(self, name: &str) -> Option<String> {
        let mut why = self.check(name).err()?;
        let mut instead = name.to_owned();
        // One change can call for another: a name that is cut may end in a
        // space.
        loop {
            match why {
                Refused::Character(c) => instead = instead.replace(c, "_"),
                Refused::Long => instead = fitted(&instead, "", "", NAME_MAX),
                Refused::Empty => instead.push('_'),
                Refused::Dots | Refused::End => {
                    instead.pop();
                    instead.push('_');
                }
                Refused::Device => {
                    let at = instead.find('.').unwrap_or(instead.len());
                    instead.insert(at, '_');
                }
            }
            match self.check(&instead) {
                Ok(()) => return Some(instead),
                Err(another) => why = another,
            }
        }
    }
}

/// `name` parted before its ending: `report` and `.txt`, `src` and
/// `.tar.gz`. A name with a full stop only at its start has no ending.
#[must_use]
pub fn stem_and_ending(name: &str) -> (&str, &str) {
    let Some(at) = name.rfind('.').filter(|&at| at > 0) else { return (name, "") };
    let (stem, ending) = name.split_at(at);
    // An ending has no space: "Mr. Smith" is a name without one.
    if ending.len() == 1 || ending.contains(' ') {
        return (name, "");
    }
    match stem.strip_suffix(".tar") {
        Some(stem) if !stem.is_empty() => name.split_at(stem.len()),
        _ => (stem, ending),
    }
}

/// The name to try after `name` was found taken: `report (2).txt` for
/// `report.txt`, `report (3).txt` for that. A folder's name has no ending.
#[must_use]
pub fn next(name: &str, folder: bool) -> String {
    next_within(name, folder, NAME_MAX)
}

/// [`next`] for a place where a name has no more than `max` bytes.
#[must_use]
pub fn next_within(name: &str, folder: bool, max: usize) -> String {
    let (stem, ending) = if folder { (name, "") } else { stem_and_ending(name) };
    let (stem, number) = numbered(stem);
    fitted(stem, &format!(" ({})", number + 1), ending, max)
}

/// The stem before the number that [`next`] gave it, and that number: 1
/// where it has none.
fn numbered(stem: &str) -> (&str, u32) {
    let parted = stem.strip_suffix(')').and_then(|rest| {
        let (before, number) = rest.rsplit_once(" (")?;
        let plain = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        let number: u32 = number.parse().ok().filter(|_| plain)?;
        // The largest number has no next one: it is part of the name.
        let is_ours = (2..u32::MAX).contains(&number) && !before.is_empty();
        is_ours.then_some((before, number))
    });
    parted.unwrap_or((stem, 1))
}

/// How many bytes of a name are the same in all that [`next`] makes of it.
const KEPT: usize = 100;

/// Whether a drive that takes capital letters for small ones has one file by
/// both names.
#[must_use]
pub fn is_same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
        || !(one.is_ascii() && other.is_ascii()) && small(one) == small(other)
}

/// Whether what is to be called `one` may be called `other` in the end:
/// with the number that a name gets which was taken ([`next`]), or as a
/// drive takes it ([`Names::instead`], [`is_same`]). It says so rather too
/// often: of a long name only the start counts.
#[must_use]
pub fn may_become(one: &str, other: &str) -> bool {
    is_same(&bare(one), &bare(other))
}

fn small(name: &str) -> String {
    // A few small letters have one capital letter.
    name.to_uppercase().to_lowercase()
}

/// `name` without the numbers that [`next`] gives, as Windows takes it.
fn bare(name: &str) -> String {
    let mut bare = name.to_owned();
    loop {
        let (stem, ending) = stem_and_ending(&bare);
        // A folder's number is behind its whole name.
        let without = match (numbered(stem), numbered(&bare)) {
            ((stem, 2..), _) => format!("{stem}{ending}"),
            (_, (stem, 2..)) => stem.to_owned(),
            _ => break,
        };
        bare = without;
    }
    let bare = Names::Windows.instead(&bare).unwrap_or(bare);
    let (stem, ending) = stem_and_ending(&bare);
    let whole = if ending.len() > KEPT { stem } else { &bare };
    whole[..whole.floor_char_boundary(KEPT)].to_owned()
}

/// What a file is called while another gets its name, where two change
/// theirs with each other: `report (k3f9).txt`, with four letters or digits
/// of `random`. A person finds it if the power is cut right then.
#[must_use]
pub fn aside(name: &str, random: u32) -> String {
    let (stem, ending) = stem_and_ending(name);
    fitted(stem, &format!(" ({})", letters(random)), ending, NAME_MAX)
}

/// What a file is called while it is not yet whole:
/// `.report.txt.part-k3f9ab7c2m`, with six letters or digits of the job's
/// `mark` and four of `random`.
#[must_use]
pub fn part(name: &str, mark: u32, random: u32) -> String {
    let letters = marked(mark) + &letters(random);
    fitted(&format!(".{name}"), &format!("{PART}{letters}"), "", NAME_MAX)
}

fn marked(mark: u32) -> String {
    letters(mark) + &letters(mark >> 20)[..2]
}

fn letters(random: u32) -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let letter = |at| char::from(LETTERS[(random >> (5 * at)) as usize % LETTERS.len()]);
    (0..4).map(letter).collect()
}

/// The letters at the end of a name that [`part`] gives.
fn part_letters(name: &str) -> Option<&str> {
    let (before, letters) = name.rsplit_once(PART)?;
    let is_part = before.len() > 1
        && before.starts_with('.')
        && letters.len() == 10
        && letters.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    is_part.then_some(letters)
}

/// Whether `name` is one that [`part`] gives.
#[must_use]
pub fn is_part(name: &str) -> bool {
    part_letters(name).is_some()
}

/// Whether `name` is one that a folder's list has for a file whose own name
/// is no text, if there is nothing by that name: U+FFFD stands in it for what
/// cannot be read.
#[must_use]
pub fn is_unread(name: &str) -> bool {
    name.contains(char::REPLACEMENT_CHARACTER)
}

/// Whether [`part`] gave `name` to a job with this `mark`.
#[must_use]
pub fn is_part_of(name: &str, mark: u32) -> bool {
    part_letters(name).is_some_and(|letters| letters.starts_with(&marked(mark)))
}

/// `stem`, `middle` and `ending` as one name of at most [`NAME_MAX`]
/// bytes: `stem` is cut where it is too long, between two characters.
fn fitted(stem: &str, middle: &str, ending: &str, max: usize) -> String {
    // An ending so long that it leaves no room is no ending.
    let ending = if middle.len() + ending.len() < max / 2 { ending } else { "" };
    let room = max.saturating_sub(middle.len() + ending.len());
    format!("{}{middle}{ending}", &stem[..stem.floor_char_boundary(room)])
}

#[cfg(test)]
mod tests {
    use super::{
        NAME_MAX, Names, Refused, aside, is_part, is_part_of, is_same, may_become, next, part,
        stem_and_ending,
    };

    #[test]
    fn a_name_is_parted_before_its_ending() {
        for (name, stem, ending) in [
            ("report.txt", "report", ".txt"),
            ("src.tar.gz", "src", ".tar.gz"),
            (".tar.gz", ".tar", ".gz"),
            (".profile", ".profile", ""),
            ("Mr. Smith", "Mr. Smith", ""),
            ("ends.", "ends.", ""),
            ("plain", "plain", ""),
        ] {
            assert_eq!(stem_and_ending(name), (stem, ending), "{name}");
        }
    }

    #[test]
    fn a_taken_name_gets_the_next_number() {
        for (name, folder, then) in [
            ("report.txt", false, "report (2).txt"),
            ("report (2).txt", false, "report (3).txt"),
            ("report (1).txt", false, "report (1) (2).txt"),
            ("report (x).txt", false, "report (x) (2).txt"),
            ("report (+3).txt", false, "report (+3) (2).txt"),
            ("(2)", false, "(2) (2)"),
            ("v1.2", true, "v1.2 (2)"),
            ("report (4294967295)", false, "report (4294967295) (2)"),
        ] {
            assert_eq!(next(name, folder), then, "{name}");
        }
    }

    #[test]
    fn a_long_name_is_cut_between_two_characters() {
        let long = format!("{}.txt", "é".repeat(125));
        let numbered = next(&long, false);
        assert!(numbered.len() <= NAME_MAX && numbered.ends_with("é (2).txt"), "{numbered}");
        let part = part(&"€".repeat(85), 7, 7);
        assert!(part.len() <= NAME_MAX && is_part(&part), "{part}");
        let all_ending = format!("a.{}", "b".repeat(253));
        assert!(next(&all_ending, false).len() <= NAME_MAX);
    }

    #[test]
    fn a_name_is_told_from_those_that_it_cannot_become() {
        let endless = format!("a.{}", "b".repeat(150));
        for name in [
            "report.txt",
            "report (2).txt",
            "report (1).txt",
            "v1 (2).2",
            "v1 (2).2 (3)",
            "who?.txt",
            "con.txt",
            "ends.",
            ".profile",
            &format!("{}.txt", "é".repeat(125)),
            &endless,
        ] {
            for folder in [false, true] {
                let mut taken = name.to_owned();
                for _ in 0..12 {
                    taken = next(&taken, folder);
                    assert!(may_become(name, &taken), "{name:?} {taken:?}");
                    assert!(may_become(&taken, name), "{name:?} {taken:?}");
                }
                let there = Names::Windows.instead(&taken).unwrap_or(taken);
                assert!(may_become(name, &there.to_uppercase()), "{name:?} {there:?}");
            }
        }
        assert!(may_become("report.txt", "REPORT.txt") && may_become("ÄÖ", "äö"));
        for (one, other) in [
            ("report.txt", "report.txt.zip"),
            ("report.txt", "report"),
            ("report (x).txt", "report.txt"),
            ("a", "b"),
            ("a", ""),
        ] {
            assert!(!may_become(one, other) && !may_become(other, one), "{one} {other}");
        }
        assert!(is_same("ÄÖ.txt", "äö.TXT") && !is_same("a (2)", "a"));
    }

    #[test]
    fn a_part_is_told_from_other_names() {
        assert_eq!(part("a", 0, 0), ".a.part-aaaaaaaaaa");
        assert!(is_part(&part("a", 0, 0)));
        assert_ne!(part("a", 0, 1), part("a", 0, 2));
        for other in [
            "a",
            ".a.part-",
            ".a.part-abcd",
            ".a.part-ABCDabcdab",
            "a.part-abcdabcdab",
            ".part-abcdabcdab",
        ] {
            assert!(!is_part(other), "{other}");
        }
    }

    #[test]
    fn a_part_is_one_jobs() {
        for mark in [0, 1, 1 << 19, 1 << 20, 1 << 29] {
            let name = part("a.txt", mark, 9);
            assert!(is_part_of(&name, mark), "{name}");
            assert!(!is_part_of(&name, mark ^ 1 << 25), "{name}");
            assert!(!is_part_of(&name, mark ^ 1 << 3), "{name}");
        }
        assert!(!is_part_of(".a.part-aaaa", 0));
        assert_eq!(aside("a.txt", 0), "a (aaaa).txt");
    }

    #[test]
    fn a_drive_says_why_it_refuses_a_name() {
        let why = |names: Names, name: &str| names.check(name).unwrap_err();
        assert_eq!(why(Names::Any, ""), Refused::Empty);
        assert_eq!(why(Names::Any, ".."), Refused::Dots);
        assert_eq!(why(Names::Any, "a/b"), Refused::Character('/'));
        assert_eq!(why(Names::Any, &"a".repeat(256)), Refused::Long);
        assert_eq!(why(Names::Windows, "a:b"), Refused::Character(':'));
        assert_eq!(why(Names::Windows, "a."), Refused::End);
        assert_eq!(why(Names::Windows, "nul.txt"), Refused::Device);
        assert!(Names::Any.check("a:b?").is_ok());
        assert!(Names::Windows.check("console.txt").is_ok());
    }

    #[test]
    fn a_refused_name_becomes_one_that_is_taken() {
        for (name, instead) in [
            ("What? 12:30.txt", "What_ 12_30.txt"),
            ("Wait...", "Wait.._"),
            ("con", "con_"),
            ("lpt³.txt", "lpt³_.txt"),
            ("CONIN$", "CONIN$_"),
            ("aux.h", "aux_.h"),
            (" ", "_"),
        ] {
            assert_eq!(Names::Windows.instead(name).as_deref(), Some(instead), "{name}");
        }
        for name in ["a", "", "..", ".", "a:", ":", "nul", "nul .", "a\u{1}"] {
            if let Some(instead) = Names::Windows.instead(name) {
                assert_eq!(Names::Windows.check(&instead), Ok(()), "{name:?} as {instead:?}");
            }
        }
        assert_eq!(Names::Any.instead("a:b"), None);
        // One that is cut where a space is, and one that a device's name is
        // the start of.
        let cut = format!("{} and more", "x".repeat(NAME_MAX - 1));
        assert_eq!(Names::Windows.instead(&cut), Some("x".repeat(NAME_MAX - 1) + "_"));
        let device = format!("con.{}", "x".repeat(NAME_MAX));
        let instead = Names::Windows.instead(&device).unwrap();
        assert!(instead.starts_with("con_.x") && instead.len() == NAME_MAX, "{instead}");
    }
}
