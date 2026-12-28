// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From return addresses to lines of the app's code.
//!
//! The machine an app runs on sends addresses alone. The program is on this
//! computer, with the table of its lines (`.debug_line`) and the record of
//! which functions the compiler put into others (`.debug_info`), which
//! `dukovo run` builds with (`line-tables-only`). The builds give every
//! folder a name in place of its path ([`app_build::cargo`]), so the app's
//! own code is what lies below [`APP`]: the system's and the crates' code
//! between a refused call and the line that wanted it is passed over.

use std::collections::HashMap;
use std::fs::File;
use std::num::NonZeroU64;
use std::path::Path;

use app_build::cargo::APP;
use gimli::{AttributeValue, Dwarf, EndianSlice, LineProgramHeader, LittleEndian, SectionId, Unit};
use object::read::{Object, ObjectSection, ReadCache};

use crate::advice::{Place, WORDS_MOST};
use crate::say::printable;

type Bytes<'a> = EndianSlice<'a, LittleEndian>;

/// Functions the compiler put into one another go this deep at most: more
/// than any program has, and a file that says more is not read further.
const DEEP_MOST: usize = 256;

/// The lines of the app's own code among `frames`, addresses in the file of
/// `program`, innermost first: for each address the line it is at and those
/// that a function was called from which is part of another there. Empty
/// for a program that cannot be read or has no lines, as one with its lines
/// taken out runs all the same.
#[must_use]
pub fn own(program: &Path, frames: &[u64]) -> Vec<Place> {
    let frames = &frames[..frames.len().min(dkv::develop::FRAMES_MOST)];
    let found = each(program, frames);
    let mut places: Vec<Place> =
        frames.iter().filter_map(|frame| found.get(frame)).flatten().cloned().collect();
    // A function that calls itself is one place.
    places.dedup();
    places
}

/// The lines of the app's own code at each of `frames`, as [`own`] has
/// them: only for those that have some. The program is gone through once,
/// however many there are.
#[must_use]
pub fn each(program: &Path, frames: &[u64]) -> HashMap<u64, Vec<Place>> {
    // A return address is behind its call, which may be the last code of
    // its line, so the byte before it is looked up.
    let mut calls: Vec<u64> = frames.iter().filter_map(|at| at.checked_sub(1)).collect();
    calls.sort_unstable();
    calls.dedup();
    if calls.is_empty() {
        return HashMap::new();
    }
    let found = lines(program, &calls).unwrap_or_default();
    let known = calls.iter().map(|call| call + 1).zip(found);
    known.filter(|(_, places)| !places.is_empty()).collect()
}

/// The app's own lines at each of `addresses` of `program`, which are in
/// order; none if it does not read as a program with lines.
fn lines(program: &Path, addresses: &[u64]) -> Option<Vec<Vec<Place>>> {
    // Only what is asked for is read of the file, not its code.
    let data = ReadCache::new(File::open(program).ok()?);
    let elf = object::File::parse(&data).ok()?;
    let dwarf = Dwarf::load(|id: SectionId| {
        let section = elf.section_by_name(id.name());
        // A section that a linker was told to compress reads as none.
        let bytes = section.and_then(|section| section.uncompressed_data().ok());
        Ok::<_, gimli::Error>(match bytes {
            Some(std::borrow::Cow::Borrowed(bytes)) => EndianSlice::new(bytes, LittleEndian),
            _ => EndianSlice::new(&[], LittleEndian),
        })
    })
    .ok()?;
    let mut found = vec![Vec::new(); addresses.len()];
    let mut units = dwarf.units();
    while let Some(header) = units.next().ok()? {
        let Ok(unit) = dwarf.unit(header) else { continue };
        let Ok(mut within) = within(&dwarf, &unit, addresses) else { continue };
        // The first unit to cover an address has it.
        within.retain(|&at| found[at].is_empty());
        if within.is_empty() {
            continue;
        }
        let of_unit: Vec<u64> = within.iter().map(|&at| addresses[at]).collect();
        let places = own_in(&dwarf, &unit, &of_unit).unwrap_or_default();
        for (at, places) in within.into_iter().zip(places) {
            found[at] = places;
        }
    }
    Some(found)
}

/// The places of those of `addresses`, which are in order, that are in the
/// code of `unit`: in order too.
fn within(
    dwarf: &Dwarf<Bytes<'_>>,
    unit: &Unit<Bytes<'_>>,
    addresses: &[u64],
) -> gimli::Result<Vec<usize>> {
    let mut within = Vec::new();
    let mut ranges = dwarf.unit_ranges(unit)?;
    while let Some(range) = ranges.next()? {
        within.extend(covered(range, addresses));
        // A file may say the same range again and again.
        if within.len() > addresses.len() {
            within.sort_unstable();
            within.dedup();
        }
    }
    within.sort_unstable();
    within.dedup();
    Ok(within)
}

/// The places of those of `addresses`, which are in order, that are in
/// `range`. Code that the linker left out has its range at 0, where no
/// program has code.
fn covered(range: gimli::Range, addresses: &[u64]) -> std::ops::Range<usize> {
    if range.begin == 0 || range.end <= range.begin {
        return 0..0;
    }
    let from = |start: u64| addresses.partition_point(|&address| address < start);
    from(range.begin)..from(range.end)
}

/// The number of a file in the table of its unit, and a line of it.
type Line = (u64, u64);

/// The app's own lines at each of `addresses`, which are in order and all of
/// `unit`: those of one address innermost first.
fn own_in(
    dwarf: &Dwarf<Bytes<'_>>,
    unit: &Unit<Bytes<'_>>,
    addresses: &[u64],
) -> gimli::Result<Vec<Vec<Place>>> {
    let Some(program) = &unit.line_program else { return Ok(Vec::new()) };
    let header = program.header();
    // The lines functions are called from, the outermost first, as each
    // stands within the one before.
    let mut lines: Vec<Vec<Line>> = vec![Vec::new(); addresses.len()];
    let mut entries = unit.entries();
    while let Some((_, entry)) = entries.next_dfs()? {
        if entry.tag() != gimli::DW_TAG_inlined_subroutine {
            continue;
        }
        let mut called = None;
        let mut ranges = dwarf.die_ranges(unit, entry)?;
        while let Some(range) = ranges.next()? {
            let here = covered(range, addresses);
            if here.is_empty() {
                continue;
            }
            let call = match called {
                Some(call) => call,
                None => *called.insert(called_from(entry)?),
            };
            let Some(call) = call else { break };
            for lines in &mut lines[here] {
                if lines.len() < DEEP_MOST {
                    lines.push(call);
                }
            }
        }
    }
    for (lines, line) in lines.iter_mut().zip(lines_at(unit, addresses)?) {
        lines.extend(line);
    }
    let mut paths: HashMap<u64, Option<String>> = HashMap::new();
    let mut own = |&(file, line): &Line| {
        let line = u32::try_from(line).ok().filter(|&line| line != 0)?;
        let path =
            paths.entry(file).or_insert_with(|| of_the_app(&path(dwarf, unit, header, file)?));
        Some(Place { file: path.clone()?, line })
    };
    Ok(lines.iter().map(|lines| lines.iter().rev().filter_map(&mut own).collect()).collect())
}

/// The line that a function was called from whose code is part of another,
/// as `entry` says.
fn called_from(
    entry: &gimli::DebuggingInformationEntry<'_, '_, Bytes<'_>>,
) -> gimli::Result<Option<Line>> {
    let Some(AttributeValue::FileIndex(file)) = entry.attr_value(gimli::DW_AT_call_file)? else {
        return Ok(None);
    };
    let line = entry.attr_value(gimli::DW_AT_call_line)?.and_then(|line| line.udata_value());
    Ok(Some((file, line.unwrap_or(0))))
}

/// The line of the code at each of `addresses`, which are in order.
fn lines_at(unit: &Unit<Bytes<'_>>, addresses: &[u64]) -> gimli::Result<Vec<Option<Line>>> {
    let mut found = vec![None; addresses.len()];
    let Some(program) = unit.line_program.clone() else { return Ok(found) };
    let mut rows = program.rows();
    // The row before, which holds up to the next, and where the run of rows
    // it is in begins: at 0 for code that the linker left out.
    let mut before: Option<(u64, Line)> = None;
    let mut begin = None;
    while let Some((_, row)) = rows.next_row()? {
        if let Some((from, line)) = before
            && begin != Some(0)
        {
            let range = gimli::Range { begin: from, end: row.address() };
            for at in &mut found[covered(range, addresses)] {
                // The first to have an address keeps it.
                *at = at.or(Some(line));
            }
        }
        begin = begin.or(Some(row.address()));
        let line = (row.file_index(), row.line().map_or(0, NonZeroU64::get));
        before = Some((row.address(), line));
        if row.end_sequence() {
            (before, begin) = (None, None);
        }
    }
    Ok(found)
}

/// The path of the file with the number `file` of the table `header`, as
/// the build wrote it.
/// The path of the file that `unit` numbers `file`, as the build wrote it.
pub(crate) fn path(
    dwarf: &Dwarf<Bytes<'_>>,
    unit: &Unit<Bytes<'_>>,
    header: &LineProgramHeader<Bytes<'_>>,
    file: u64,
) -> Option<String> {
    let file = header.file(file)?;
    let text = |value| Some(dwarf.attr_string(unit, value).ok()?.to_string_lossy().into_owned());
    let mut path = unit.comp_dir.map(|folder| folder.to_string_lossy().into_owned());
    for part in [file.directory(header).and_then(text), Some(text(file.path_name())?)] {
        let Some(part) = part else { continue };
        path = Some(match path {
            Some(folder) if !is_whole(&part) => format!("{folder}/{part}"),
            _ => part,
        });
    }
    path
}

/// Whether `path` starts at a root or, as on Windows, at a drive.
fn is_whole(path: &str) -> bool {
    path.starts_with('/') || path.as_bytes().get(1) == Some(&b':')
}

/// The part of `path`, as a build wrote it, below the app's folder, with
/// `/` between its parts: a build on Windows writes some of them with `\`.
/// None for a file that is not the app's own. A project from elsewhere may
/// name a file as it likes, so it is as a terminal may show it.
fn of_the_app(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    Some(printable(path.strip_prefix(APP)?.strip_prefix('/')?, WORDS_MOST))
}

#[cfg(all(test, target_os = "linux"))]
pub mod tests {
    use std::process::Command;

    use super::*;
    use crate::outside::Scratch;

    /// A program that writes where it is: the standard library says the
    /// address, the function, the file and the line of each frame of a
    /// backtrace, by a reader of its own.
    const PROGRAM: &str = r"mod sync;

fn main() {
    sync::start(std::env::args().count());
}
";
    const SYNC: &str = r#"use std::backtrace::Backtrace;

#[inline(always)]
fn connect() {
    println!("{:#}", Backtrace::force_capture());
}

#[inline(always)]
fn upload(count: usize) {
    if count > 0 {
        connect();
    }
}

#[inline(never)]
pub fn start(count: usize) {
    let each = |n: usize| upload(n);
    Some(count).map(each).unwrap();
}
"#;

    /// The program, built as a run builds an app: the lines alone, some
    /// functions put into others, and the project's folder named. `flags`
    /// come on top.
    pub fn build(folder: &Scratch, flags: &[&str]) -> std::path::PathBuf {
        folder.write("src/main.rs", PROGRAM);
        folder.write("src/sync.rs", SYNC);
        let program = folder.0.join("notes");
        let status = Command::new("rustc")
            .current_dir(&folder.0)
            .args([
                "--edition=2024",
                "src/main.rs",
                "-Copt-level=1",
                "-Cdebuginfo=line-tables-only",
            ])
            // Its addresses in memory are then those of its file.
            .arg("-Crelocation-model=static")
            .arg(format!("--remap-path-prefix={}={APP}", folder.0.display()))
            .args(flags)
            .arg("-o")
            .arg(&program)
            .status()
            .unwrap();
        assert!(status.success());
        program
    }

    /// The addresses of the frames `program` writes, and the lines of the
    /// app the standard library finds for them.
    pub fn said(program: &Path) -> (Vec<u64>, Vec<Place>) {
        let output = Command::new(program).output().unwrap();
        let output = String::from_utf8(output.stdout).unwrap();
        let (mut frames, mut places) = (Vec::new(), Vec::new());
        for line in output.lines().map(str::trim) {
            if let Some(place) = line.strip_prefix("at /app/") {
                let mut parts = place.split(':');
                let file = parts.next().unwrap().to_string();
                places.push(Place { file, line: parts.next().unwrap().parse().unwrap() });
            } else if let Some((_, frame)) = line.split_once(": ")
                && let Some(address) = frame.trim().strip_prefix("0x")
            {
                let address = address.split(' ').next().unwrap();
                frames.push(u64::from_str_radix(address, 16).unwrap());
            }
        }
        // It has a line for each function, and one address for those that
        // are part of another.
        frames.dedup();
        (frames, places)
    }

    fn place(file: &str, line: u32) -> Place {
        Place { file: file.into(), line }
    }

    #[test]
    fn frames_give_the_lines_of_the_app_with_those_of_the_functions_put_into_others() {
        let folder = Scratch::new("frames");
        let program = build(&folder, &[]);
        let (frames, expected) = said(&program);
        assert!(frames.len() > 5, "the frames of the standard library come with them");
        let own = own(&program, &frames);
        assert_eq!(own.first(), Some(&place("src/sync.rs", 5)));
        assert_eq!(own.last(), Some(&place("src/main.rs", 4)));
        for line in [11, 17] {
            assert!(own.contains(&place("src/sync.rs", line)), "{own:?}");
        }
        assert_eq!(own, expected);
    }

    #[test]
    fn many_addresses_have_the_lines_that_each_has_alone() {
        let folder = Scratch::new("frames-many");
        let program = build(&folder, &[]);
        let (frames, _) = said(&program);
        // What lies around them, in any order and some twice.
        let near = frames.iter().rev().flat_map(|frame| (0..200).map(move |by| frame + by));
        let near: Vec<u64> = near.chain(frames.iter().copied()).collect();
        let found = each(&program, &near);
        assert!(found.len() > frames.len());
        for frame in near.iter().step_by(37).chain(&frames) {
            let alone = each(&program, &[*frame]);
            assert_eq!(found.get(frame), alone.get(frame), "{frame:#x}");
        }
    }

    #[test]
    fn the_lines_are_found_with_older_debug_information_too() {
        let folder = Scratch::new("frames-dwarf4");
        let program = build(&folder, &["-Cdwarf-version=4", "-Clink-arg=-Wl,--gc-sections"]);
        let (frames, expected) = said(&program);
        assert_eq!(own(&program, &frames), expected);
        assert_eq!(expected.first(), Some(&place("src/sync.rs", 5)));
    }

    #[test]
    fn only_what_is_below_the_apps_folder_is_its_own_however_a_build_writes_it() {
        assert_eq!(of_the_app("/app/src/main.rs").as_deref(), Some("src/main.rs"));
        assert_eq!(of_the_app("/app\\src\\main.rs").as_deref(), Some("src/main.rs"));
        for path in ["/app-target/out/made.rs", "/cargo/registry/src/a/lib.rs", "src/main.rs"] {
            assert_eq!(of_the_app(path), None, "{path}");
        }
        assert!(is_whole("/app") && is_whole("C:\\work") && !is_whole("src"));
        assert_eq!(of_the_app("/app/src/\u{1b}[2J.rs").as_deref(), Some("src/ [2J.rs"));
    }

    #[test]
    fn a_program_without_lines_and_an_address_outside_it_have_none() {
        let folder = Scratch::new("frames-none");
        let program = build(&folder, &["-Cstrip=debuginfo"]);
        let (frames, _) = said(&program);
        assert!(own(&program, &frames).is_empty());
        folder.write("text", "no program");
        assert!(own(&folder.0.join("text"), &[0x1000]).is_empty());
        assert!(own(&folder.0.join("nothing"), &[0x1000]).is_empty());
        let program = build(&folder, &[]);
        assert!(own(&program, &[0, 1, 0x40, u64::MAX]).is_empty());
        assert!(own(&program, &[]).is_empty());
    }

    #[test]
    fn a_program_that_is_cut_short_or_wrong_in_places_is_read_without_harm() {
        let folder = Scratch::new("frames-cut");
        let program = build(&folder, &[]);
        let (frames, _) = said(&program);
        let whole = std::fs::read(&program).unwrap();
        let wrong = folder.0.join("wrong");
        std::fs::write(&wrong, &whole[..whole.len() / 2]).unwrap();
        assert!(own(&wrong, &frames).is_empty());
        // Every so many bytes one is another, in its lines as elsewhere.
        for step in [997, 4099] {
            let mut bytes = whole.clone();
            for byte in bytes.iter_mut().skip(4096).step_by(step) {
                *byte ^= 0x55;
            }
            std::fs::write(&wrong, &bytes).unwrap();
            let _ = own(&wrong, &frames);
        }
    }
}
