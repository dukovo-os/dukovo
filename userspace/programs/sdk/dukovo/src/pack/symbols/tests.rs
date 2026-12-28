// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The symbols of a program that this computer's rustc builds.

use std::process::Command;

use dkv::zip::Archive;

use super::of;
use crate::outside::Scratch;

#[test]
fn an_address_of_a_function_has_its_name_and_line() {
    let scratch = Scratch::new("symbols");
    let source = scratch.0.join("main.rs");
    let text = "fn main() {\n    marked(std::env::args().count());\n}\n\n#[inline(never)]\n\
                fn marked(count: usize) {\n    println!(\"{count}\");\n}\n";
    std::fs::write(&source, text).unwrap();
    let program = scratch.0.join("program");
    let built = Command::new("rustc")
        .args(["--edition=2024", "-Cdebuginfo=line-tables-only", "-o"])
        .args([&program, &source])
        .status()
        .unwrap();
    assert!(built.success());
    let bytes = of(&program, &program, "bin/program").unwrap();
    assert_eq!(of(&program, &program, "bin/program").unwrap(), bytes, "the same every time");
    let archive = Archive::read(&bytes[..]).unwrap();
    let file = |name| archive.read_small(archive.file(name).unwrap(), 1 << 26).unwrap();
    assert!(String::from_utf8(file("program")).unwrap().ends_with("  bin/program\n"));
    let names = function_names::unpack(&file("names"), 1 << 26).unwrap();
    let marked = names.iter().find(|(_, _, name)| name.contains("marked")).unwrap();
    let lines = function_names::lines::unpack(&file("lines"), 1 << 26).unwrap();
    let (path, line) = lines.at(marked.0).unwrap();
    assert!(path.ends_with("main.rs"), "{path}");
    assert!((6..=8).contains(&line), "{line}");
}

#[test]
fn what_is_shipped_has_no_lines_and_its_functions_where_they_were() {
    let scratch = Scratch::new("symbols-strip");
    let source = scratch.0.join("main.rs");
    std::fs::write(&source, "fn main() {\n    println!(\"here\");\n}\n").unwrap();
    let program = scratch.0.join("program");
    let built = Command::new("rustc")
        .args(["--edition=2024", "-Cdebuginfo=line-tables-only", "-o"])
        .args([&program, &source])
        .status()
        .unwrap();
    assert!(built.success());
    let said = Command::new("rustc").args(["--print", "sysroot"]).output().unwrap();
    let toolchain = String::from_utf8(said.stdout).unwrap();
    let shipped = super::strip(toolchain.trim().as_ref(), &program).unwrap();
    let read = |file| std::fs::read(file).unwrap();
    let (whole, less) = (read(&program), read(&shipped));
    assert!(less.len() < whole.len());
    let whole = object::File::parse(&*whole).unwrap();
    let less = object::File::parse(&*less).unwrap();
    let main = |elf: &object::File<'_>| {
        let found = super::functions(elf).into_iter().find(|(_, _, name)| name.contains("main"));
        found.unwrap().0
    };
    assert_eq!(main(&whole), main(&less), "its symbol table stays");
    assert!(super::lines(&less).unwrap().rows.is_empty());
    assert!(!super::lines(&whole).unwrap().rows.is_empty());
}
