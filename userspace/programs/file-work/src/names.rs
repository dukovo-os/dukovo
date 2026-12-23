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

/// The names Windows keeps for devices, with or without an ending.
const DEVICES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    DEVICES.iter().any(|device| device.eq_ignore_ascii_case(stem))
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
        if self.check(name).is_ok() {
            return None;
        }
        let refuses =
            |c: char| matches!(c, '/' | '\0') || self == Names::Windows && windows_refuses(c);
        let mut instead: String = name.chars().map(|c| if refuses(c) { '_' } else { c }).collect();
        if matches!(self.check(&instead), Err(Refused::End | Refused::Dots)) {
            instead.pop();
            instead.push('_');
        }
        if self.check(&instead) == Err(Refused::Device) {
            let at = instead.find('.').unwrap_or(instead.len());
            instead.insert(at, '_');
        }
        if instead.is_empty() {
            instead.push('_');
        }
        Some(fitted(&instead, "", "", NAME_MAX))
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
    fitted(stem, &format!(" ({})", number.saturating_add(1)), ending, max)
}

/// The stem before the number that [`next`] gave it, and that number: 1
/// where it has none.
fn numbered(stem: &str) -> (&str, u32) {
    let parted = stem.strip_suffix(')').and_then(|rest| {
        let (before, number) = rest.rsplit_once(" (")?;
        let plain = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        let number: u32 = number.parse().ok().filter(|_| plain)?;
        (number >= 2 && !before.is_empty()).then_some((before, number))
    });
    parted.unwrap_or((stem, 1))
}

/// What a file is called while another gets its name, where two change
/// theirs with each other: `report (k3f9).txt`, with four letters or digits
/// of `random`. A person finds it if the power is cut right then.
#[must_use]
pub fn aside(name: &str, random: u32) -> String {
    let (stem, ending) = stem_and_ending(name);
    fitted(stem, &format!(" ({})", letters(random)), ending, NAME_MAX)
}

/// What a file is called while it is not yet whole: `.report.txt.part-k3f9`,
/// with four letters or digits of `random`.
#[must_use]
pub fn part(name: &str, random: u32) -> String {
    fitted(&format!(".{name}"), &format!("{PART}{}", letters(random)), "", NAME_MAX)
}

fn letters(random: u32) -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let letter = |at| char::from(LETTERS[(random >> (5 * at)) as usize % LETTERS.len()]);
    (0..4).map(letter).collect()
}

/// Whether `name` is one that [`part`] gives.
#[must_use]
pub fn is_part(name: &str) -> bool {
    let Some((before, letters)) = name.rsplit_once(PART) else { return false };
    before.len() > 1
        && before.starts_with('.')
        && letters.len() == 4
        && letters.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// Whether `part` is what [`part`] gives for `name`, or for a name that
/// [`next`] gave in its place.
#[must_use]
pub fn is_part_of(part: &str, name: &str) -> bool {
    let whole = part.rsplit_once(PART).and_then(|(before, _)| before.strip_prefix('.'));
    let Some(whole) = whole.filter(|_| is_part(part)) else { return false };
    let plain = |name: &str| {
        let (stem, ending) = stem_and_ending(name);
        (numbered(stem).0.to_owned(), ending.to_owned())
    };
    // One of a long name has only its beginning.
    let is_cut = part.len() + char::MAX.len_utf8() > NAME_MAX;
    plain(whole) == plain(name) || is_cut && name.starts_with(whole)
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
        NAME_MAX, Names, Refused, aside, is_part, is_part_of, next, part, stem_and_ending,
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
            ("report (4294967295)", false, "report (4294967295)"),
        ] {
            assert_eq!(next(name, folder), then, "{name}");
        }
    }

    #[test]
    fn a_long_name_is_cut_between_two_characters() {
        let long = format!("{}.txt", "é".repeat(125));
        let numbered = next(&long, false);
        assert!(numbered.len() <= NAME_MAX && numbered.ends_with("é (2).txt"), "{numbered}");
        let part = part(&"€".repeat(85), 7);
        assert!(part.len() <= NAME_MAX && is_part(&part), "{part}");
        let all_ending = format!("a.{}", "b".repeat(253));
        assert!(next(&all_ending, false).len() <= NAME_MAX);
    }

    #[test]
    fn a_part_is_told_from_other_names() {
        assert!(is_part(&part("a", 0)));
        assert_ne!(part("a", 1), part("a", 2));
        for other in ["a", ".a.part-", ".a.part-ABCD", "a.part-abcd", "..part-abcde", ".part-abcd"]
        {
            assert!(!is_part(other), "{other}");
        }
    }

    #[test]
    fn a_part_is_known_by_the_name_it_was_to_get() {
        let long = "€".repeat(85);
        for (whole, name) in [
            ("a.txt", "a.txt"),
            ("a (2).txt", "a.txt"),
            ("a.txt", "a (3).txt"),
            (long.as_str(), long.as_str()),
        ] {
            assert!(is_part_of(&part(whole, 9), name), "{whole} {name}");
        }
        for (part, name) in [
            (part("b.txt", 9), "a.txt"),
            (part("a.txt", 9), "a"),
            (part("a", 9), "a.txt"),
            ("a.txt".into(), "a.txt"),
            (aside("a.txt", 9), "a.txt"),
        ] {
            assert!(!is_part_of(&part, name), "{part} {name}");
        }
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
    }
}
