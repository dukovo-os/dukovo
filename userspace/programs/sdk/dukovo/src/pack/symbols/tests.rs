// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The symbols of a program that this computer's rustc builds, and what is
//! left of them in the one that is shipped.

use std::path::{Path, PathBuf};
use std::process::Command;

use dkv::zip::Archive;
use function_names::SECTION;
use object::{Object, ObjectSection, ObjectSymbol};

use super::of;
use crate::outside::Scratch;

#[test]
fn an_address_of_a_function_has_its_name_and_line() {
    let scratch = Scratch::new("symbols");
    let (program, _) = built(&scratch, "/app");
    let bytes = of(&program, &program, "bin/program").unwrap();
    assert_eq!(of(&program, &program, "bin/program").unwrap(), bytes, "the same every time");
    let archive = Archive::read(&bytes[..]).unwrap();
    let file = |name| archive.read_small(archive.file(name).unwrap(), 1 << 26).unwrap();
    let about = String::from_utf8(file("program")).unwrap();
    let mut lines = about.lines();
    assert!(lines.next().unwrap().ends_with("  bin/program"), "{about}");
    assert!(lines.next().unwrap().starts_with("build "), "{about}");
    let names = function_names::unpack(&file("names"), 1 << 26).unwrap();
    let deep = names.iter().find(|(_, _, name)| name.ends_with("deep")).unwrap();
    let lines = function_names::lines::unpack(&file("lines"), 1 << 26).unwrap();
    let (path, line) = lines.at(deep.0).unwrap();
    assert_eq!(path, "/app/main.rs");
    assert!((4..=6).contains(&line), "{line}");
}

/// A program that this computer's rustc builds in `scratch` with its lines,
/// which say that its source is in `folder`, and the toolchain of that rustc.
fn built(scratch: &Scratch, folder: &str) -> (PathBuf, PathBuf) {
    let source = scratch.0.join("main.rs");
    // The part of `near` and that of `marked` come to share `deep`.
    let text = r#"
mod part {
    #[inline(never)]
    fn deep(count: usize) {
        println!("{count}");
    }

    pub fn near(count: usize) {
        deep(count);
    }
}

fn main() {
    marked(std::env::args().count());
}

#[inline(never)]
fn marked(count: usize) {
    part::near(count);
}
"#;
    std::fs::write(&source, text).unwrap();
    let program = scratch.0.join("program");
    let built = Command::new("rustc")
        .args(["--edition=2024", "-Copt-level=3", "-Ccodegen-units=16"])
        .args(["-Cdebuginfo=line-tables-only", "-Clink-arg=-Wl,--build-id=sha1"])
        .args(app_build::cargo::SAME_EVERYWHERE)
        .arg(format!("--remap-path-prefix={}={folder}", scratch.0.display()))
        .arg("-o")
        .args([&program, &source])
        .status()
        .unwrap();
    assert!(built.success());
    let said = Command::new("rustc").args(["--print", "sysroot"]).output().unwrap();
    (program, String::from_utf8(said.stdout).unwrap().trim().into())
}

#[test]
fn what_is_shipped_has_packed_names_at_most_and_runs_as_what_was_built() {
    let scratch = Scratch::new("symbols-strip");
    let (program, toolchain) = built(&scratch, "/app");
    let read = |file: &Path| std::fs::read(file).unwrap();
    let whole = read(&program);
    let whole = object::File::parse(&*whole).unwrap();
    assert!(!super::lines(&whole).unwrap().rows.is_empty());
    for ships_names in [true, false] {
        let shipped = super::strip(&toolchain, &program, ships_names).unwrap();
        let bytes = read(&shipped);
        assert!(!bytes.windows(4).any(|part| part == b"main.") || ships_names);
        let less = object::File::parse(&*bytes).unwrap();
        assert!(less.section_by_name(".symtab").is_none(), "no symbol table");
        assert!(super::lines(&less).unwrap().rows.is_empty(), "no lines");
        // As reportd(8) reads them.
        let names = less
            .section_by_name(SECTION)
            .map(|section| function_names::unpack(section.data().unwrap(), 1 << 26).unwrap());
        let of_whole = function_names::sorted(super::functions(&whole));
        assert_eq!(names, ships_names.then_some(of_whole));
        // The code is where it was.
        let text = |elf: &object::File<'_>| {
            let text = elf.section_by_name(".text").unwrap();
            (text.address(), text.data().unwrap().to_vec())
        };
        let is_where_it_was = text(&less) == text(&whole);
        assert!(is_where_it_was, "the code differs");
        let ran = Command::new(&shipped).arg("one").output().unwrap();
        assert_eq!(ran.stdout, b"2\n");
        let files = std::fs::read_dir(&scratch.0).unwrap().count();
        assert_eq!(files, 3, "the source, the program and what is shipped");
    }
}

/// As they do on Windows, where rustc puts a `\` in some of them.
#[test]
fn the_same_code_is_shipped_as_the_same_bytes_whatever_its_lines_call_its_files() {
    let scratch = Scratch::new("symbols-same");
    let made = ["/app", "/app\\src"].map(|folder| {
        let (program, toolchain) = built(&scratch, folder);
        let shipped = super::strip(&toolchain, &program, true).unwrap();
        let about = of(&program, &shipped, "bin/program").unwrap();
        let about = Archive::read(&about[..]).unwrap();
        let about = about.read_small(about.file("program").unwrap(), 1 << 10).unwrap();
        (std::fs::read(program).unwrap(), std::fs::read(shipped).unwrap(), about)
    });
    let [(built, shipped, about), (built_there, shipped_there, about_there)] = made;
    let id = |bytes: &[u8]| {
        let elf = object::File::parse(bytes).unwrap();
        elf.build_id().unwrap().expect("a build ID").to_vec()
    };
    assert_ne!(id(&built), id(&built_there));
    let shared = |bytes: &[u8]| {
        let elf = object::File::parse(bytes).unwrap();
        elf.symbols().any(|symbol| symbol.name().is_ok_and(|name| name.contains("deep.llvm.")))
    };
    assert!(shared(&built), "no function that two parts share");
    assert!(shipped == shipped_there, "what is shipped differs");
    // A report names the program by the ID that it was shipped with.
    assert_eq!(about, about_there);
    let told = format!("\nbuild {}\n", dkv::sums::hex(&id(&shipped)));
    assert!(String::from_utf8(about).unwrap().ends_with(&told));
}

#[test]
fn a_project_that_strips_its_symbols_ships_no_names() {
    for (says, ships) in [
        ("", true),
        ("[package]\nname = \"notes\"\n", true),
        ("[profile.release]\nlto = true\n", true),
        ("[profile.release]\nstrip = false\n", true),
        ("[profile.release]\nstrip = \"debuginfo\"\n", true),
        ("[profile.release]\nstrip = true\n", false),
        ("[profile.release]\nstrip = \"symbols\"\n", false),
        ("[profile.dev]\nstrip = true\n", true),
    ] {
        assert_eq!(super::ships_names(says), ships, "{says}");
    }
}
