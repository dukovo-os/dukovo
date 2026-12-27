// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of the functions of the image's programs, packed (ADR 1359).
//!
//! A program is linked with a symbol table, by which reportd(8) names the
//! functions in a crash. It takes a quarter of a large program, and the
//! boot archive holds nearly two hundred, which a machine that starts from
//! it keeps in its memory. So the archive's programs have the names in a
//! section of their own (`function-names`), a twentieth as large, and no
//! symbol table.

use std::num::NonZero;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use function_names::{Function, SECTION};

use crate::elf::{Elf, c_string, read_u16, read_u32, read_u64};
use crate::process::step;
use crate::{Context, Ctx, Error, Result, ports, process};

/// The programs that keep their symbol table: std-test reads its own, as it
/// checks the backtraces of Rust's standard library, which know no packed
/// names.
const KEEP_SYMBOLS: &[&str] = &["system/tests/posix/std-test"];

/// ELF's kinds of files that a system loads: programs and shared libraries.
const LOADED: [u16; 2] = [2, 3];
/// A symbol's size in the file, and the kind of a function's.
const SYMBOL: usize = 24;
const STT_FUNC: u8 = 2;

/// Puts a copy with packed names in the place of each of `files`, which are
/// the boot archive's as (path in the archive, file on the host) pairs, that
/// has a symbol table. The files themselves stay as they were built.
///
/// # Errors
///
/// If a file cannot be read, or llvm-objcopy fails.
pub fn pack(
    ctx: &Ctx,
    toolchain: &ports::Toolchain,
    files: &mut [(String, PathBuf)],
) -> Result<()> {
    let objcopy = toolchain.bin().join(format!("{}-objcopy", ports::TRIPLE));
    let folder = ctx.out.join("packed-names");
    let next = AtomicUsize::new(0);
    let all = &*files;
    let work = || -> Result<Vec<(usize, PathBuf, u64)>> {
        let mut packed = Vec::new();
        while let Some((at, (path, file))) =
            Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|at| Some((at, all.get(at)?)))
        {
            if KEEP_SYMBOLS.contains(&path.as_str()) || file.is_symlink() {
                continue;
            }
            let bytes = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
            let Some(functions) = functions(&bytes) else { continue };
            let to = folder.join(path);
            copy(&objcopy, file, functions, &to)?;
            let size = |file: &Path| std::fs::metadata(file).map_or(0, |metadata| metadata.len());
            packed.push((at, to.clone(), size(file).saturating_sub(size(&to))));
        }
        Ok(packed)
    };
    let workers = thread::available_parallelism().map_or(1, NonZero::get);
    let packed = thread::scope(|scope| {
        let workers: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        let done = workers.into_iter().map(|worker| worker.join().expect("no worker panics"));
        done.collect::<Result<Vec<_>>>()
    })?;
    let (mut count, mut saved) = (0, 0);
    for (at, file, less) in packed.into_iter().flatten() {
        files[at].1 = file;
        count += 1;
        saved += less;
    }
    step(&format!("Packed the functions' names of {count} programs ({} KiB less)", saved / 1024));
    Ok(())
}

/// Writes `file` as `to`, with `functions` packed and no symbol table.
fn copy(objcopy: &Path, file: &Path, functions: Vec<Function>, to: &Path) -> Result<()> {
    process::create_dir(to.parent().expect("a file in a folder"))?;
    let names = to.with_added_extension("names");
    let section =
        function_names::pack(functions).context(|| format!("packing {}", file.display()))?;
    std::fs::write(&names, section).context(|| format!("writing {}", names.display()))?;
    let output = Command::new(objcopy)
        .arg("--strip-all")
        .arg(format!("--add-section={SECTION}={}", names.display()))
        .args([file, to])
        .output()
        .context(|| format!("running {}", objcopy.display()))?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return Err(Error::new(format!("packing the names of {}: {why}", file.display())));
    }
    std::fs::remove_file(&names).context(|| format!("removing {}", names.display()))?;
    // As the file may be run by, whoever built it.
    let mode = std::fs::metadata(file).context(|| format!("reading {}", file.display()))?;
    let mode = std::fs::Permissions::from_mode(mode.permissions().mode());
    std::fs::set_permissions(to, mode).context(|| format!("setting {}", to.display()))
}

/// The functions that the symbol table of the file `bytes` names; none for a
/// file with no such table, or one that a debugger is to read.
fn functions(bytes: &[u8]) -> Option<Vec<Function>> {
    if !bytes.starts_with(b"\x7fELF") || !LOADED.contains(&read_u16(bytes, 16)?) {
        return None;
    }
    let elf = Elf::parse(bytes)?;
    if elf.section(".debug_info").is_some() {
        return None;
    }
    let table = elf.section(".symtab")?;
    let strings = elf.sections.get(usize::try_from(table.link).ok()?)?;
    let strings = elf.data(strings)?;
    let symbols = elf.data(table)?.as_chunks::<SYMBOL>().0;
    let functions = symbols.iter().filter_map(|symbol| {
        let is_here = read_u16(symbol, 6)? != 0;
        let (start, size) = (read_u64(symbol, 8)?, read_u64(symbol, 16)?);
        if symbol[4] & 0xf != STT_FUNC || !is_here || start == 0 {
            return None;
        }
        let name = c_string(strings, usize::try_from(read_u32(symbol, 0)?).ok()?)?;
        Some((start, size, name.to_owned()))
    });
    Some(functions.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test's own program: the host links it with its symbols, and with
    /// what a debugger reads, which is taken out first.
    fn program(folder: &Path) -> PathBuf {
        let program = folder.join("program");
        let mut strip = Command::new("objcopy");
        strip.arg("--strip-debug").arg(std::env::current_exe().unwrap()).arg(&program);
        assert!(strip.status().unwrap().success());
        program
    }

    #[test]
    fn a_program_with_packed_names_has_no_symbol_table_and_names_its_functions() {
        let folder = std::env::temp_dir().join(format!("ob-names-{}", std::process::id()));
        process::create_dir(&folder).unwrap();
        let program = program(&folder);
        let bytes = std::fs::read(&program).unwrap();
        let named = functions(&bytes).unwrap();
        assert!(named.iter().any(|(_, _, name)| name.contains("function_names")));
        let to = folder.join("system/commands/program");
        copy(Path::new("objcopy"), &program, named.clone(), &to).unwrap();
        let packed = std::fs::read(&to).unwrap();
        assert!(functions(&packed).is_none(), "no symbol table is left");
        let elf = Elf::parse(&packed).unwrap();
        let section = elf.data(elf.section(SECTION).unwrap()).unwrap();
        let unpacked = function_names::unpack(section, usize::MAX);
        assert_eq!(unpacked, Some(function_names::sorted(named)));
        assert!(packed.len() * 10 < bytes.len() * 9, "{} of {}", packed.len(), bytes.len());
        // It runs as before.
        let runs = Command::new(&to).arg("--list").output().unwrap();
        assert!(runs.status.success());
        assert_eq!(std::fs::metadata(&to).unwrap().permissions().mode() & 0o111, 0o111);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_is_no_program_is_left_as_it_is() {
        assert!(functions(b"#!/bin/sh\n").is_none());
        assert!(functions(b"\x7fELF").is_none());
        // One with what a debugger reads.
        let own = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let has_it = Elf::parse(&own).unwrap().section(".debug_info").is_some();
        assert_eq!(functions(&own).is_none(), has_it);
    }
}
