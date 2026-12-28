// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The symbols that `dukovo pack` keeps beside an app: the names and lines
//! by which an address in a crash report is read (ADR 1280).
//!
//! The release build has the lines of its code. The program that is shipped
//! is a copy without them ([`strip`]), with the same code at the same
//! addresses, and `NAME.symbols` keeps what was taken out: a zip of
//! `program` (the program's path in the bundle and the SHA-256 of what is
//! shipped), `names` (packed as `function-names` packs them, which is how
//! reportd(8) reads a program's own) and `lines`
//! ([`function_names::lines`]). The paths in it are those of the build,
//! which name no folder of this computer. It is never in the `.dkv`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use app_build::{Context, Error, Result};
use dkv::zip;
use function_names::Function;
use function_names::lines::{Lines, Row};
use gimli::{Dwarf, EndianSlice, LittleEndian, SectionId};
use object::{Object, ObjectSection, ObjectSymbol, SymbolKind};

/// The extension of the file of the symbols.
pub const EXTENSION: &str = "symbols";

/// A copy of `program` beside it without the lines of its code, made by the
/// `rust-objcopy` of `toolchain`: what is shipped.
///
/// # Errors
///
/// If the toolchain has no `rust-objcopy`, or it fails.
pub fn strip(toolchain: &Path, program: &Path) -> Result<PathBuf> {
    let objcopy = objcopy(toolchain).ok_or_else(|| {
        Error::new(format!("{} has no rust-objcopy", toolchain.display()))
            .hint("It comes with Rust: `rustup update` and pack again.")
    })?;
    let shipped = program.with_extension("shipped");
    let said = Command::new(&objcopy)
        .arg("--strip-debug")
        .args([program, shipped.as_path()])
        .output()
        .context(|| format!("running {}", objcopy.display()))?;
    if !said.status.success() {
        let why = String::from_utf8_lossy(&said.stderr);
        return Err(Error::new(format!("taking the lines out of the program: {why}")));
    }
    Ok(shipped)
}

/// The toolchain's `rust-objcopy`, in the folder of the computer it is for.
fn objcopy(toolchain: &Path) -> Option<PathBuf> {
    let name = format!("rust-objcopy{}", std::env::consts::EXE_SUFFIX);
    let hosts = std::fs::read_dir(toolchain.join("lib").join("rustlib")).ok()?;
    hosts.flatten().map(|host| host.path().join("bin").join(&name)).find(|path| path.is_file())
}

/// The file of symbols of `program`, built with its lines, which is shipped
/// as `installed`, the bundle's file at `path`.
///
/// # Errors
///
/// If a file cannot be read, or the program is not one.
pub fn of(program: &Path, installed: &Path, path: &str) -> Result<Vec<u8>> {
    let read = |file: &Path| std::fs::read(file).context(|| format!("reading {}", file.display()));
    let bytes = read(program)?;
    let wrong = || Error::new(format!("{} cannot be read as a program", program.display()));
    let elf = object::File::parse(&*bytes).map_err(|_| wrong())?;
    let shipped = dkv::sums::hex(&dkv::sums::sha256(&read(installed)?));
    let about = format!("{shipped}  {path}\n");
    let names = function_names::pack(functions(&elf)).map_err(|_| wrong())?;
    let lines =
        function_names::lines::pack(lines(&elf).map_err(|_| wrong())?).map_err(|_| wrong())?;
    let mut writer = zip::Writer::new(Vec::new());
    for (path, data) in [("program", about.as_bytes()), ("names", &names), ("lines", &lines)] {
        writer
            .add(&zip::Input { path, executable: false, data })
            .context(|| "writing the symbols".to_string())?;
    }
    writer.finish().context(|| "writing the symbols".to_string())
}

/// The functions that the program's symbol table names.
fn functions(elf: &object::File<'_>) -> Vec<Function> {
    let here =
        elf.symbols().filter(|symbol| symbol.kind() == SymbolKind::Text && symbol.address() != 0);
    here.filter_map(|symbol| {
        Some((symbol.address(), symbol.size(), symbol.name().ok()?.to_owned()))
    })
    .collect()
}

/// Where code of each line begins, as the program's debug information says.
fn lines(elf: &object::File<'_>) -> gimli::Result<Lines> {
    let dwarf = Dwarf::load(|id: SectionId| {
        let section = elf.section_by_name(id.name());
        let bytes = section.and_then(|section| section.uncompressed_data().ok());
        Ok::<_, gimli::Error>(match bytes {
            Some(std::borrow::Cow::Borrowed(bytes)) => EndianSlice::new(bytes, LittleEndian),
            _ => EndianSlice::new(&[], LittleEndian),
        })
    })?;
    let mut lines = Lines::default();
    let mut numbers: HashMap<String, u32> = HashMap::new();
    let mut units = dwarf.units();
    while let Some(header) = units.next()? {
        let unit = dwarf.unit(header)?;
        let Some(program) = unit.line_program.clone() else { continue };
        let mut rows = program.rows();
        // The files of this unit, by their number in it.
        let mut files: HashMap<u64, Option<u32>> = HashMap::new();
        // Code that the linker left out begins at 0, where none is.
        let (mut begins, mut left_out) = (true, false);
        while let Some((header, row)) = rows.next_row()? {
            if begins {
                left_out = row.address() == 0;
            }
            begins = row.end_sequence();
            if left_out {
                continue;
            }
            let address = row.address();
            let line = row.line().map_or(0, std::num::NonZeroU64::get);
            let file = if row.end_sequence() {
                None
            } else {
                *files.entry(row.file_index()).or_insert_with(|| {
                    let path = crate::run::frames::path(&dwarf, &unit, header, row.file_index())?;
                    let next = u32::try_from(lines.files.len()).ok()?;
                    Some(*numbers.entry(path).or_insert_with_key(|path| {
                        lines.files.push(path.clone());
                        next
                    }))
                })
            };
            let row = match file {
                Some(file) => Row { address, file, line: u32::try_from(line).unwrap_or(0) },
                None => Row { address, file: 0, line: 0 },
            };
            lines.rows.push(row);
        }
    }
    // A row of no line still names a file.
    if lines.files.is_empty() && !lines.rows.is_empty() {
        lines.files.push(String::new());
    }
    Ok(lines)
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
