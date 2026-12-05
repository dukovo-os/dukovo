// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The text of `/proc/<n>/uid_map`, `gid_map` and `setgroups` (ADR 0639):
//! what a Linux program writes to set the ids of a user namespace it made,
//! and the rules Linux's `map_write` and `proc_setgroups_write` apply to
//! the write.
//!
//! [`parse`] reads the lines `inside outside count` of one write exactly as
//! `map_write` does, with the same EINVAL for each fault. [`within_parent`]
//! and [`permitted`] are its EPERM rules: the outside ids must be ids of the
//! parent map, and a writer without the setid capability in the parent maps
//! one line of one id, its own. [`text`] gives what a read shows, as Linux's
//! `map_show` writes it. The kernel's map files (`crate::fs::map_file`)
//! call these, and the user map's `set_ranges` takes what they accept.

use core::fmt;

use crate::errno::{EINVAL, EPERM};

/// The most lines a map has: Linux's `UID_GID_MAP_MAX_EXTENTS`.
pub const EXTENTS_MAX: usize = 340;

/// The most bytes one write to a map file may have: a page less one, as
/// `map_write` refuses a write of a page or more.
pub const WRITE_MAX: usize = 4095;

/// The most bytes a write to `setgroups` may have: `allow` or `deny`, a
/// newline and a NUL, as `proc_setgroups_write`'s buffer holds them.
pub const SETGROUPS_WRITE_MAX: usize = 7;

/// A line of a map: `count` ids from `inside`, which stand for as many from
/// `outside`, an id of the map's parent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    /// The first id inside.
    pub inside: u32,
    /// The first id outside, in the parent's ids.
    pub outside: u32,
    /// How many.
    pub count: u32,
}

impl Extent {
    /// The last id of `first` and `count`, counting in 64 bits: none if the
    /// range is empty or reaches past the largest id, which Linux's invalid
    /// id, `(u32)-1`, is.
    fn last(first: u32, count: u32) -> Option<u64> {
        let last = u64::from(first) + u64::from(count);
        (count != 0 && last < 1 << 32).then(|| last - 1)
    }

    /// Whether the ranges of `a` and `b` that `first` picks overlap.
    fn overlap(a: &Extent, b: &Extent, first: fn(&Extent) -> u32) -> bool {
        let (a_first, b_first) = (u64::from(first(a)), u64::from(first(b)));
        a_first < b_first + u64::from(b.count) && b_first < a_first + u64::from(a.count)
    }
}

/// How far a number of a line reads: the digits at the start of `bytes`,
/// as `simple_strtoul` takes them, wrapping as an `unsigned long` does and
/// cut to the 32 bits of the field it is stored in, and where they end.
fn number(bytes: &[u8]) -> (u32, usize) {
    let digits = bytes.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let value = bytes[..digits]
        .iter()
        .fold(0u64, |value, &digit| value.wrapping_mul(10).wrapping_add(u64::from(digit - b'0')));
    (value as u32, digits)
}

/// Whether `byte` is one of the kernel's `isspace` characters: C's, and the
/// no-break space 0xA0, which `lib/ctype.c` marks as one.
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | 0xa0)
}

/// `text` up to its first NUL: the writes of a map file are read as C
/// strings, as `memdup_user_nul` makes them.
fn c_string(text: &[u8]) -> &[u8] {
    let end = text.iter().position(|&byte| byte == 0).unwrap_or(text.len());
    &text[..end]
}

/// `bytes` past its leading spaces.
fn skip_spaces(bytes: &[u8]) -> &[u8] {
    let spaces = bytes.iter().take_while(|&&byte| is_space(byte)).count();
    &bytes[spaces..]
}

/// The line `inside outside count` at the start of `line`: three numbers
/// with spaces between them and nothing after.
fn line(line: &[u8]) -> Option<Extent> {
    let mut rest = skip_spaces(line);
    let mut fields = [0u32; 3];
    for (n, field) in fields.iter_mut().enumerate() {
        let (value, len) = number(rest);
        rest = &rest[len..];
        // A space follows each number but the last, which may end the line.
        if rest.first().is_some_and(|&byte| !is_space(byte)) || (n < 2 && rest.is_empty()) {
            return None;
        }
        *field = value;
        rest = skip_spaces(rest);
    }
    rest.is_empty().then_some(Extent { inside: fields[0], outside: fields[1], count: fields[2] })
}

/// Reads the lines of a write to `uid_map` or `gid_map` into `out`, and
/// returns how many there are, as Linux's `map_write` reads them: each
/// `inside outside count` with decimal numbers, spaces between them and
/// nothing after, a newline ending each line but possibly the last. The
/// text ends at its first NUL, and a space is any the kernel's `isspace`
/// takes, 0xA0 too.
///
/// # Errors
///
/// EINVAL, as `map_write` gives it, for text that is not whole lines of
/// three numbers; an id of 4294967295, which no map holds; a count of 0 or
/// one that takes a range past the largest id, inside or outside; ranges
/// that overlap inside or outside; more than [`EXTENTS_MAX`] lines; and no
/// line at all.
pub fn parse(text: &[u8], out: &mut [Extent; EXTENTS_MAX]) -> Result<usize, i32> {
    let mut count = 0;
    let mut rest = c_string(text);
    loop {
        // As `map_write` cuts its buffer: a line ends at its newline, and
        // another follows only if text does.
        let (this, next) = match rest.iter().position(|&byte| byte == b'\n') {
            Some(end) => (&rest[..end], &rest[end + 1..]),
            None => (rest, &rest[rest.len()..]),
        };
        let more = !next.is_empty();
        let Some(extent) = line(this) else { return Err(EINVAL) };
        let ends = Extent::last(extent.inside, extent.count)
            .and(Extent::last(extent.outside, extent.count));
        if ends.is_none() || extent.inside == u32::MAX || extent.outside == u32::MAX {
            return Err(EINVAL);
        }
        let overlaps = |known: &Extent| {
            Extent::overlap(known, &extent, |e| e.inside)
                || Extent::overlap(known, &extent, |e| e.outside)
        };
        if out[..count].iter().any(overlaps) || (count + 1 == EXTENTS_MAX && more) {
            return Err(EINVAL);
        }
        out[count] = extent;
        count += 1;
        if !more {
            return Ok(count);
        }
        rest = next;
    }
}

/// Whether `lines`, which did not come from [`parse`], are lines it would
/// have given: at least one and at most [`EXTENTS_MAX`], each with a count
/// of 1 or more, ids that are not the invalid id and ranges that stay
/// below it, and no two overlapping inside or outside.
pub fn valid(lines: &[Extent]) -> bool {
    if lines.is_empty() || lines.len() > EXTENTS_MAX {
        return false;
    }
    let each = lines.iter().all(|line| {
        Extent::last(line.inside, line.count).is_some()
            && Extent::last(line.outside, line.count).is_some()
    });
    let apart = lines.iter().enumerate().all(|(n, line)| {
        lines[..n].iter().all(|known| {
            !Extent::overlap(known, line, |e| e.inside)
                && !Extent::overlap(known, line, |e| e.outside)
        })
    });
    each && apart
}

/// Whether the outside range of `extent` lies within the `count` ids of
/// the parent map from `first`: one line of the parent's, as
/// `map_id_range_down` takes it.
pub fn lies_within(extent: &Extent, first: u32, count: u32) -> bool {
    let end = u64::from(extent.outside) + u64::from(extent.count);
    extent.outside >= first && end <= u64::from(first) + u64::from(count)
}

/// Whether the outside range of `extent` lies within the ids of the parent
/// map, whose lines are `parent` (every id for none): the whole range must
/// be one of its lines' ([`lies_within`]).
pub fn within_parent(parent: Option<&[Extent]>, extent: &Extent) -> bool {
    let Some(parent) = parent else { return true };
    parent.iter().any(|line| lies_within(extent, line.inside, line.count))
}

/// The first machine id that stands for the ids of `extent`'s outside
/// range, which are ids of the parent map whose lines are `parent`, each
/// with its outside ids in machine ids already: the whole range must lie
/// in one line `r` of the parent's, and its machine id is
/// `r.outside + (outside - r.inside)`. A map made below the machine's has
/// its lines as written. `None` if no one line holds the range.
pub fn compose(parent: impl IntoIterator<Item = Extent>, extent: &Extent) -> Option<u32> {
    parent.into_iter().find(|line| lies_within(extent, line.inside, line.count)).map(|line| {
        // The range lies within the line, so this stays below 2^32.
        line.outside + (extent.outside - line.inside)
    })
}

/// The id that machine ids `machine` to `machine + count - 1` have in the
/// map whose lines are `reader`: the inside id of the line whose outside
/// range, in machine ids, holds all of them. `None` if no one line does,
/// which a map shows as `(u32)-1`, as `from_kuid` gives.
pub fn lift(reader: impl IntoIterator<Item = Extent>, machine: u32, count: u32) -> Option<u32> {
    let end = u64::from(machine) + u64::from(count);
    reader
        .into_iter()
        .find(|line| {
            machine >= line.outside && end <= u64::from(line.outside) + u64::from(line.count)
        })
        .map(|line| line.inside + (machine - line.outside))
}

/// Who writes a map, as [`permitted`] asks of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Writer {
    /// Whether it has CAP_SETUID (CAP_SETGID for `gid_map`) in the map's
    /// parent, which lets it map any ids of the parent's.
    pub privileged: bool,
    /// Whether its effective user is the one who made the map.
    pub maker: bool,
    /// The writer's own effective id, in the parent's ids: the only id a
    /// writer without the capability may map. It is the writer's, as
    /// `new_idmap_permitted` compares the line with `cred->euid` of the
    /// process that opened the file.
    pub own_id: u32,
    /// For `gid_map`, whether `setgroups` has been given up by writing
    /// `deny`.
    pub groups_denied: bool,
}

/// Linux's `new_idmap_permitted` for the lines `lines`, once each is within
/// the parent ([`within_parent`]): any lines if the writer is privileged;
/// otherwise one line of one id, the writer's own (`own_id`), by the maker,
/// and for `gid_map` only after `setgroups` is given up.
///
/// # Errors
///
/// EPERM.
pub fn permitted(lines: &[Extent], group: bool, writer: &Writer) -> Result<(), i32> {
    if writer.privileged {
        return Ok(());
    }
    let own = match lines {
        [line] => line.count == 1 && line.outside == writer.own_id,
        _ => false,
    };
    if own && writer.maker && (!group || writer.groups_denied) { Ok(()) } else { Err(EPERM) }
}

/// What `setgroups` holds after a write, which `proc_setgroups_write`
/// reads: `true` for `allow`, `false` for `deny`, each followed by spaces
/// only.
///
/// # Errors
///
/// EINVAL for any other text, and for one of [`SETGROUPS_WRITE_MAX`] bytes
/// or more.
pub fn parse_setgroups(text: &[u8]) -> Result<bool, i32> {
    if text.len() > SETGROUPS_WRITE_MAX {
        return Err(EINVAL);
    }
    let text = c_string(text);
    let (allow, rest) = if let Some(rest) = text.strip_prefix(b"allow") {
        (true, rest)
    } else if let Some(rest) = text.strip_prefix(b"deny") {
        (false, rest)
    } else {
        return Err(EINVAL);
    };
    if skip_spaces(rest).is_empty() { Ok(allow) } else { Err(EINVAL) }
}

/// The text a read of a map file shows for `lines`, as Linux's `map_show`
/// writes each: three numbers in fields of 10 columns.
///
/// # Errors
///
/// The error of `out`.
pub fn text(lines: &[Extent], out: &mut dyn fmt::Write) -> fmt::Result {
    for line in lines {
        writeln!(out, "{:>10} {:>10} {:>10}", line.inside, line.outside, line.count)?;
    }
    Ok(())
}

/// The text a read of `setgroups` shows.
pub fn setgroups_text(allowed: bool) -> &'static str {
    if allowed { "allow\n" } else { "deny\n" }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Result<Vec<Extent>, i32> {
        let mut out = [Extent::default(); EXTENTS_MAX];
        parse(text.as_bytes(), &mut out).map(|count| out[..count].to_vec())
    }

    fn one(inside: u32, outside: u32, count: u32) -> Extent {
        Extent { inside, outside, count }
    }

    #[test]
    fn lines_of_three_numbers_are_ranges() {
        assert_eq!(parsed("0 1000 1"), Ok(vec![one(0, 1000, 1)]));
        assert_eq!(parsed("0 1000 1\n"), Ok(vec![one(0, 1000, 1)]));
        assert_eq!(
            parsed("  0\t1000   1 \n1 100000 65536\n"),
            Ok(vec![one(0, 1000, 1), one(1, 100_000, 65536)])
        );
        // The largest id a line may hold is 4294967294.
        assert_eq!(parsed("4294967294 4294967294 1"), Ok(vec![one(u32::MAX - 1, u32::MAX - 1, 1)]));
    }

    #[test]
    fn text_that_is_not_lines_of_three_numbers_is_einval() {
        for text in [
            "",
            "\n",
            "0 0",
            "0 0 ",
            "0 0\n",
            "0",
            "0 0 x",
            "0 0 1x",
            "0 0 1 1",
            "0 0 1 x",
            "a 0 1",
            "0a 0 1",
            "-1 0 1",
            "0 -1 1",
            "0 0 -1",
            "+0 0 1",
            "0,0,1",
            "0 0 1\n\n",
            "0 0 1\n0 5",
            "\n0 0 1",
        ] {
            assert_eq!(parsed(text), Err(EINVAL), "{text:?}");
        }
    }

    #[test]
    fn the_id_that_means_none_is_einval() {
        assert_eq!(parsed("4294967295 0 1"), Err(EINVAL));
        assert_eq!(parsed("0 4294967295 1"), Err(EINVAL));
        assert_eq!(parsed("4294967295 4294967295 1"), Err(EINVAL));
    }

    #[test]
    fn a_count_of_nothing_or_one_that_wraps_is_einval() {
        assert_eq!(parsed("0 0 0"), Err(EINVAL));
        assert_eq!(parsed("1 0 4294967295"), Err(EINVAL));
        assert_eq!(parsed("0 1 4294967295"), Err(EINVAL));
        assert_eq!(parsed("4294967294 0 2"), Err(EINVAL));
        assert_eq!(parsed("0 4294967294 2"), Err(EINVAL));
        // The last id may be the largest but one.
        assert_eq!(parsed("0 0 4294967295"), Ok(vec![one(0, 0, u32::MAX)]));
        assert_eq!(parsed("1 0 4294967295"), Err(EINVAL));
    }

    #[test]
    fn ranges_that_overlap_inside_or_outside_are_einval() {
        assert_eq!(parsed("0 100 10\n5 200 10"), Err(EINVAL));
        assert_eq!(parsed("0 100 10\n20 105 10"), Err(EINVAL));
        assert_eq!(parsed("5 100 1\n5 200 1"), Err(EINVAL));
        assert_eq!(parsed("0 100 10\n10 110 10"), Ok(vec![one(0, 100, 10), one(10, 110, 10)]));
    }

    fn lines(count: usize) -> String {
        use core::fmt::Write;
        let mut text = String::new();
        for n in 0..count {
            let _ = writeln!(text, "{n} {n} 1");
        }
        text
    }

    #[test]
    fn a_map_has_at_most_340_lines() {
        assert_eq!(parsed(&lines(EXTENTS_MAX)).map(|all| all.len()), Ok(EXTENTS_MAX));
        assert_eq!(parsed(&lines(EXTENTS_MAX + 1)), Err(EINVAL));
        let mut without_newline = lines(EXTENTS_MAX);
        without_newline.pop();
        assert_eq!(parsed(&without_newline).map(|all| all.len()), Ok(EXTENTS_MAX));
        assert_eq!(parsed(&format!("{}\n", lines(EXTENTS_MAX + 1))), Err(EINVAL));
    }

    #[test]
    fn lines_made_by_hand_are_checked_as_parsed_ones_are() {
        assert!(valid(&[one(0, 1000, 1), one(1, 100_000, 65536)]));
        assert!(!valid(&[]));
        assert!(!valid(&[one(0, 1000, 0)]));
        assert!(!valid(&[one(u32::MAX, 0, 1)]));
        assert!(!valid(&[one(0, u32::MAX, 1)]));
        assert!(!valid(&[one(1, 0, u32::MAX)]));
        assert!(valid(&[one(0, 0, u32::MAX)]));
        assert!(!valid(&[one(0, 10, 5), one(4, 20, 5)]));
        assert!(!valid(&[one(0, 10, 5), one(20, 14, 5)]));
        assert!(valid(&[one(0, 10, 5), one(5, 15, 5)]));
        let many: Vec<Extent> = (0..=EXTENTS_MAX as u32).map(|n| one(n, n, 1)).collect();
        assert!(valid(&many[..EXTENTS_MAX]));
        assert!(!valid(&many));
    }

    #[test]
    fn ranges_must_lie_in_one_line_of_the_parent() {
        let parent = [one(0, 1000, 1), one(1, 100_000, 65536)];
        assert!(within_parent(None, &one(0, 4_000_000_000, 5)));
        assert!(within_parent(Some(&parent), &one(0, 0, 1)));
        assert!(within_parent(Some(&parent), &one(7, 1, 65536)));
        assert!(!within_parent(Some(&parent), &one(0, 65537, 1)));
        // Two lines of the parent are not one: the range must fit in either.
        assert!(!within_parent(Some(&parent), &one(0, 0, 2)));
        assert!(!within_parent(Some(&parent), &one(0, 1, 65537)));
        assert!(!within_parent(Some(&[]), &one(0, 0, 1)));
    }

    fn writer(privileged: bool) -> Writer {
        Writer { privileged, maker: true, own_id: 1000, groups_denied: false }
    }

    #[test]
    fn a_writer_with_the_capability_maps_what_it_likes() {
        let many = [one(0, 0, 1), one(1, 100, 5000)];
        assert_eq!(permitted(&many, false, &writer(true)), Ok(()));
        assert_eq!(permitted(&many, true, &writer(true)), Ok(()));
    }

    #[test]
    fn a_writer_without_it_maps_its_own_id_alone() {
        let own = [one(0, 1000, 1)];
        assert_eq!(permitted(&own, false, &writer(false)), Ok(()));
        assert_eq!(permitted(&[one(1000, 1000, 1)], false, &writer(false)), Ok(()));
        assert_eq!(permitted(&[one(0, 1001, 1)], false, &writer(false)), Err(EPERM));
        assert_eq!(permitted(&[one(0, 1000, 2)], false, &writer(false)), Err(EPERM));
        assert_eq!(
            permitted(&[one(0, 1000, 1), one(5, 1005, 1)], false, &writer(false)),
            Err(EPERM)
        );
        let other = Writer { maker: false, ..writer(false) };
        assert_eq!(permitted(&own, false, &other), Err(EPERM));
    }

    #[test]
    fn a_group_map_waits_for_setgroups_to_be_denied() {
        let own = [one(0, 1000, 1)];
        assert_eq!(permitted(&own, true, &writer(false)), Err(EPERM));
        let denied = Writer { groups_denied: true, ..writer(false) };
        assert_eq!(permitted(&own, true, &denied), Ok(()));
        assert_eq!(permitted(&[one(0, 1001, 1)], true, &denied), Err(EPERM));
    }

    #[test]
    fn setgroups_takes_allow_or_deny() {
        assert_eq!(parse_setgroups(b"allow"), Ok(true));
        assert_eq!(parse_setgroups(b"deny"), Ok(false));
        assert_eq!(parse_setgroups(b"deny\n"), Ok(false));
        assert_eq!(parse_setgroups(b"allow  "), Ok(true));
        for text in [&b""[..], b"den", b"denyx", b"deny x", b"Allow", b" deny", b"allow\n\n\n\n"] {
            assert_eq!(parse_setgroups(text), Err(EINVAL), "{text:?}");
        }
        assert_eq!(setgroups_text(true), "allow\n");
        assert_eq!(setgroups_text(false), "deny\n");
    }

    #[test]
    fn the_writers_own_id_is_the_one_it_may_map() {
        // The id is the writer's, not the maker's: a writer whose id in the
        // parent is 7 maps 7 and no other.
        let seven = Writer { own_id: 7, ..writer(false) };
        assert_eq!(permitted(&[one(0, 7, 1)], false, &seven), Ok(()));
        assert_eq!(permitted(&[one(0, 1000, 1)], false, &seven), Err(EPERM));
        let denied = Writer { groups_denied: true, ..seven };
        assert_eq!(permitted(&[one(0, 7, 1)], true, &denied), Ok(()));
        assert_eq!(permitted(&[one(0, 1000, 1)], true, &denied), Err(EPERM));
    }

    #[test]
    fn a_write_is_a_c_string_that_ends_at_its_first_nul() {
        assert_eq!(parsed("0 0 1\0junk"), Ok(vec![one(0, 0, 1)]));
        assert_eq!(parsed("0 0 1\n\0 5 5 5"), Ok(vec![one(0, 0, 1)]));
        assert_eq!(parsed("0 0 1\n1 1 1\0"), Ok(vec![one(0, 0, 1), one(1, 1, 1)]));
        // Nothing before the NUL is no line.
        assert_eq!(parsed("\x000 0 1"), Err(EINVAL));
        assert_eq!(parsed("0 0\0 1"), Err(EINVAL));
        assert_eq!(parse_setgroups(b"deny\0xy"), Ok(false));
        assert_eq!(parse_setgroups(b"allow\0"), Ok(true));
        assert_eq!(parse_setgroups(b"\0deny"), Err(EINVAL));
    }

    #[test]
    fn the_kernels_space_holds_the_no_break_space_too() {
        assert_eq!(parsed("0\u{a0}0\u{a0}1"), Err(EINVAL), "UTF-8 is two bytes, 0xC2 0xA0");
        let mut out = [Extent::default(); EXTENTS_MAX];
        let count = parse(b"0\xa00\xa01", &mut out).unwrap();
        assert_eq!(&out[..count], &[one(0, 0, 1)]);
        let count = parse(b"\xa0 0 \xa0 5\xa0 1\xa0\n", &mut out).unwrap();
        assert_eq!(&out[..count], &[one(0, 5, 1)]);
        assert_eq!(parse_setgroups(b"deny\xa0"), Ok(false));
    }

    #[test]
    fn a_line_is_composed_through_the_parents_lines_into_machine_ids() {
        // A container's map, as a runtime makes it: machine ids outside.
        let container = [one(0, 1000, 1), one(1, 100_000, 65536)];
        // `unshare -U` inside it, mapping its root to the container's.
        assert_eq!(compose(container, &one(0, 0, 1)), Some(1000));
        // One id of the second line, and the edges of it.
        assert_eq!(compose(container, &one(0, 5, 1)), Some(100_004));
        assert_eq!(compose(container, &one(0, 1, 1)), Some(100_000));
        assert_eq!(compose(container, &one(0, 65536, 1)), Some(165_535));
        assert_eq!(compose(container, &one(0, 1, 65536)), Some(100_000));
        // Past the line, across two lines, or in none: no one line holds it.
        assert_eq!(compose(container, &one(0, 65537, 1)), None);
        assert_eq!(compose(container, &one(0, 65536, 2)), None);
        assert_eq!(compose(container, &one(0, 0, 2)), None);
        assert_eq!(compose(container, &one(0, 70_000, 1)), None);
        assert_eq!(compose([], &one(0, 0, 1)), None);
    }

    #[test]
    fn composing_through_three_levels_gives_the_machines_ids() {
        // The machine's ids 1000 and 100000.. are the first map's 0 and 1..,
        // the second map makes the first's 1.. its 10.., and the third the
        // second's 12 its 0.
        let first = [one(0, 1000, 1), one(1, 100_000, 65536)];
        let second_written = one(10, 1, 100);
        let second =
            [Extent { outside: compose(first, &second_written).unwrap(), ..second_written }];
        assert_eq!(second, [one(10, 100_000, 100)]);
        let third_written = one(0, 12, 1);
        let third = [Extent { outside: compose(second, &third_written).unwrap(), ..third_written }];
        assert_eq!(third, [one(0, 100_002, 1)]);
        // A line past the second's 10..109 is no id of its parent.
        assert_eq!(compose(second, &one(0, 110, 1)), None);
        assert_eq!(compose(second, &one(0, 109, 1)), Some(100_099));
    }

    #[test]
    fn a_machine_id_is_lifted_into_the_readers_ids() {
        let reader = [one(0, 1000, 1), one(1, 100_000, 65536)];
        assert_eq!(lift(reader, 1000, 1), Some(0));
        assert_eq!(lift(reader, 100_000, 1), Some(1));
        assert_eq!(lift(reader, 100_004, 3), Some(5));
        assert_eq!(lift(reader, 165_535, 1), Some(65536));
        // Past the line, across two, or in none: shown as (u32)-1.
        assert_eq!(lift(reader, 165_535, 2), None);
        assert_eq!(lift(reader, 999, 1), None);
        assert_eq!(lift(reader, 1000, 2), None);
        assert_eq!(lift([], 0, 1), None);
        // What composing made, lifting gives back.
        let written = one(3, 5, 7);
        let machine = compose(reader, &written).unwrap();
        assert_eq!(lift(reader, machine, 7), Some(written.outside));
    }

    #[test]
    fn a_read_shows_the_lines_in_fields_of_ten() {
        let mut out = String::new();
        text(&[one(0, 1000, 1), one(1, 100_000, 65536)], &mut out).unwrap();
        assert_eq!(out, "         0       1000          1\n         1     100000      65536\n");
    }
}
