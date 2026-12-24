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
    // A return address is behind its call, which may be the last code of
    // its line, so the byte before it is looked up.
    let calls: Vec<u64> = frames
        .iter()
        .take(dkv::develop::FRAMES_MOST)
        .filter_map(|address| address.checked_sub(1))
        .collect();
    if calls.is_empty() {
        return Vec::new();
    }
    let mut places: Vec<Place> =
        lines(program, &calls).unwrap_or_default().into_iter().flatten().collect();
    // A function that calls itself is one place.
    places.dedup();
    places
}

/// The app's own lines at each of `addresses` of `program`; none if it does
/// not read as a program with lines.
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
        let Ok(within) = within(&dwarf, &unit, addresses) else { continue };
        for (at, places) in within.into_iter().zip(&mut found) {
            // The first unit to cover an address has it.
            if let Some(address) = at.filter(|_| places.is_empty()) {
                *places = own_at(&dwarf, &unit, address).unwrap_or_default();
            }
        }
    }
    Some(found)
}

/// Those of `addresses` that are in the code of `unit`.
fn within(
    dwarf: &Dwarf<Bytes<'_>>,
    unit: &Unit<Bytes<'_>>,
    addresses: &[u64],
) -> gimli::Result<Vec<Option<u64>>> {
    let mut within = vec![None; addresses.len()];
    let mut ranges = dwarf.unit_ranges(unit)?;
    while let Some(range) = ranges.next()? {
        for (at, &address) in within.iter_mut().zip(addresses) {
            if covers(range, address) {
                *at = Some(address);
            }
        }
    }
    Ok(within)
}

/// Whether `address` is in `range`. Code that the linker left out has its
/// range at 0, where no program has code.
fn covers(range: gimli::Range, address: u64) -> bool {
    range.begin != 0 && range.begin <= address && address < range.end
}

/// The app's own lines at `address` of `unit`, innermost first.
fn own_at(
    dwarf: &Dwarf<Bytes<'_>>,
    unit: &Unit<Bytes<'_>>,
    address: u64,
) -> gimli::Result<Vec<Place>> {
    let Some(program) = &unit.line_program else { return Ok(Vec::new()) };
    let header = program.header();
    // The lines functions are called from, the outermost first, as each
    // stands within the one before.
    let mut lines: Vec<(u64, u64)> = Vec::new();
    let mut entries = unit.entries();
    while let Some((_, entry)) = entries.next_dfs()? {
        if entry.tag() != gimli::DW_TAG_inlined_subroutine {
            continue;
        }
        let mut ranges = dwarf.die_ranges(unit, entry)?;
        let mut here = false;
        while let Some(range) = ranges.next()? {
            here |= covers(range, address);
        }
        if !here {
            continue;
        }
        let Some(AttributeValue::FileIndex(file)) = entry.attr_value(gimli::DW_AT_call_file)?
        else {
            continue;
        };
        let line = entry.attr_value(gimli::DW_AT_call_line)?.and_then(|line| line.udata_value());
        lines.push((file, line.unwrap_or(0)));
        if lines.len() == DEEP_MOST {
            break;
        }
    }
    lines.extend(line_at(unit, address)?);
    let own = |&(file, line): &(u64, u64)| {
        let line = u32::try_from(line).ok().filter(|&line| line != 0)?;
        Some(Place { file: of_the_app(&path(dwarf, unit, header, file)?)?, line })
    };
    Ok(lines.iter().rev().filter_map(own).collect())
}

/// The file, by its number in the table of `unit`, and the line of the
/// code at `address`.
fn line_at(unit: &Unit<Bytes<'_>>, address: u64) -> gimli::Result<Option<(u64, u64)>> {
    let Some(program) = unit.line_program.clone() else { return Ok(None) };
    let mut rows = program.rows();
    // The row before, which holds up to the next, and where the run of rows
    // it is in begins: at 0 for code that the linker left out.
    let mut before: Option<(u64, u64, u64)> = None;
    let mut begin = None;
    while let Some((_, row)) = rows.next_row()? {
        if let Some((from, file, line)) = before
            && begin != Some(0)
            && from <= address
            && address < row.address()
        {
            return Ok(Some((file, line)));
        }
        begin = begin.or(Some(row.address()));
        before = Some((row.address(), row.file_index(), row.line().map_or(0, NonZeroU64::get)));
        if row.end_sequence() {
            (before, begin) = (None, None);
        }
    }
    Ok(None)
}

/// The path of the file with the number `file` of the table `header`, as
/// the build wrote it.
fn path(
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
mod tests {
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
    fn build(folder: &Scratch, flags: &[&str]) -> std::path::PathBuf {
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
    fn said(program: &Path) -> (Vec<u64>, Vec<Place>) {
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
