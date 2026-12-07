// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fmt::Write as _;

use super::*;

/// 64 hex digits that are `digit` over and over.
fn hex(digit: char) -> String {
    digit.to_string().repeat(64)
}

fn file(digit: u8, name: &str) -> FileRef {
    FileRef { sha256: [digit; 32], name: name.into() }
}

fn module(word: &str, digit: u8, name: &str) -> Module {
    Module { word: word.into(), file: file(digit, name) }
}

#[test]
fn modules_parse() {
    // A slot's image: the kernel and the startup archive.
    let slot = format!("kernel {} radix\nmodule bootfs {} archive\n", hex('1'), hex('2'));
    assert_eq!(
        parse(slot.as_bytes()),
        Ok(Modules {
            kernel: FileRef { sha256: [0x11; 32], name: "radix".into() },
            modules: vec![module("bootfs", 0x22, "archive")],
        })
    );
    // Rescue's: the archive is named `system`.
    let live = format!("kernel {} radix\nmodule bootfs {} system\n", hex('a'), hex('b'));
    assert_eq!(parse(live.as_bytes()).unwrap().modules, [module("bootfs", 0xbb, "system")]);
    // A test image's: modules as the boot menu used to load them, with names
    // in a folder, a dot, an underscore and a hyphen.
    let tests = format!(
        "kernel {} boot/radix\nmodule bootfs {} boot/usertests.2\nmodule microcode {} \
         firmware/intel-ucode_1\n",
        hex('0'),
        hex('c'),
        hex('d')
    );
    let parsed = parse(tests.as_bytes()).unwrap();
    assert_eq!(parsed.kernel.name, "boot/radix");
    assert_eq!(parsed.modules.len(), 2);
    assert_eq!(parsed.modules[1], module("microcode", 0xdd, "firmware/intel-ucode_1"));
    // No final line feed is needed.
    assert!(parse(slot.trim_end().as_bytes()).is_ok());
}

#[test]
fn modules_refuse_what_the_rules_refuse() {
    let kernel = format!("kernel {} radix\n", hex('1'));
    let line = |text: &str| parse(format!("{kernel}{text}\n").as_bytes());
    let module_line =
        |word: &str, digest: &str, name: &str| line(&format!("module {word} {digest} {name}"));
    let sound = hex('2');
    assert_eq!(parse(b""), Err(ModulesError::NoKernel));
    assert_eq!(
        parse(format!("module bootfs {sound} a\n{kernel}").as_bytes()),
        Err(ModulesError::KernelNotFirst)
    );
    assert_eq!(line(&format!("kernel {sound} other")), Err(ModulesError::TwoKernels));
    let many = |count: usize| {
        let mut text = kernel.clone();
        for n in 0..count {
            writeln!(text, "module m{n} {sound} f{n}").unwrap();
        }
        parse(text.as_bytes())
    };
    assert_eq!(many(9), Err(ModulesError::TooManyModules));
    assert_eq!(many(8).unwrap().modules.len(), 8);

    assert_eq!(module_line("bootfs", &sound, "a/../b"), Err(ModulesError::BadName(2)));
    assert_eq!(module_line("bootfs", &sound, ".."), Err(ModulesError::BadName(2)));
    assert_eq!(module_line("bootfs", &sound, "/abs"), Err(ModulesError::BadName(2)));
    assert_eq!(module_line("bootfs", &sound, "a//b"), Err(ModulesError::BadName(2)));
    assert_eq!(module_line("bootfs", &sound, "a/"), Err(ModulesError::BadName(2)));
    assert_eq!(module_line("bootfs", &sound, "./a"), Err(ModulesError::BadName(2)));
    assert_eq!(module_line("bootfs", &sound, "a\\b"), Err(ModulesError::BadName(2)));
    assert_eq!(module_line("bootfs", &sound, "caf\u{e9}"), Err(ModulesError::BadName(2)));
    assert!(module_line("bootfs", &sound, &"n".repeat(128)).is_ok());
    assert_eq!(module_line("bootfs", &sound, &"n".repeat(129)), Err(ModulesError::BadName(2)));
    assert_eq!(module_line("bootfs", &sound[..63], "a"), Err(ModulesError::BadHash(2)));
    assert_eq!(module_line("bootfs", &format!("{sound}2"), "a"), Err(ModulesError::BadHash(2)));
    assert_eq!(module_line("bootfs", &hex('A'), "a"), Err(ModulesError::BadHash(2)));
    assert_eq!(module_line("bootfs", &hex('g'), "a"), Err(ModulesError::BadHash(2)));
    assert_eq!(module_line("a-word-of-17-chrs", &sound, "a"), Err(ModulesError::BadWord(2)));
    assert!(module_line("a-word-of-16-chr", &sound, "a").is_ok());
    assert_eq!(module_line("Upper", &sound, "a"), Err(ModulesError::BadWord(2)));
    assert_eq!(module_line("under_score", &sound, "a"), Err(ModulesError::BadWord(2)));
    assert_eq!(module_line("", &sound, "a"), Err(ModulesError::BadWord(2)));
}

#[test]
fn modules_refuse_lines_of_the_wrong_shape() {
    let sound = hex('3');
    let text = |body: &str| parse(body.as_bytes());
    assert_eq!(text(&format!("kernel {sound}\n")), Err(ModulesError::BadLine(1)));
    assert_eq!(text(&format!("kernel {sound} radix extra\n")), Err(ModulesError::BadLine(1)));
    assert_eq!(text(&format!("kernel  {sound} radix\n")), Err(ModulesError::BadLine(1)));
    assert_eq!(text(&format!("kernel {sound} radix\n\n")), Err(ModulesError::BadLine(2)));
    assert_eq!(
        text(&format!("kernel {sound} radix\nmodule bootfs {sound}\n")),
        Err(ModulesError::BadLine(2))
    );
    assert_eq!(
        text(&format!("kernel {sound} radix\nfile bootfs {sound} a\n")),
        Err(ModulesError::BadLine(2))
    );
    assert_eq!(text(&format!("kernel {sound} radix\r\n")), Err(ModulesError::BadName(1)));
    assert_eq!(parse(b"kernel \xff\n"), Err(ModulesError::NotUtf8));
}

#[test]
fn modules_write_what_parse_reads_and_refuse_what_it_refuses() {
    let modules = Modules {
        kernel: file(0xab, "radix"),
        modules: vec![module("bootfs", 0x01, "archive"), module("microcode", 0xfe, "a/b.c")],
    };
    let text = write(&modules).unwrap();
    assert_eq!(
        text,
        format!(
            "kernel {} radix\nmodule bootfs {} archive\nmodule microcode {} a/b.c\n",
            "ab".repeat(32),
            "01".repeat(32),
            "fe".repeat(32),
        )
    );
    assert_eq!(parse(text.as_bytes()), Ok(modules.clone()));

    let mut too_many = modules.clone();
    too_many.modules = (0..9).map(|n| module(&format!("m{n}"), 0, "f")).collect();
    assert_eq!(write(&too_many), Err(ModulesError::TooManyModules));
    let mut bad_kernel = modules.clone();
    bad_kernel.kernel.name = "../radix".into();
    assert_eq!(write(&bad_kernel), Err(ModulesError::BadName(1)));
    let mut bad_word = modules.clone();
    bad_word.modules[1].word = "Microcode".into();
    assert_eq!(write(&bad_word), Err(ModulesError::BadWord(3)));
    let mut bad_name = modules;
    bad_name.modules[0].file.name = "a b".into();
    assert_eq!(write(&bad_name), Err(ModulesError::BadName(2)));
}

/// A startup image of the test stub whose `.modules` is `text`.
fn image(text: &str) -> Vec<u8> {
    crate::pe::with_sections(
        &crate::pe::test_stub(),
        &[(".about", b"format=1\n"), (".modules", text.as_bytes()), (".sbat", b"sbat,1\n")],
    )
    .unwrap()
}

#[test]
fn a_module_named_anew_changes_its_hash_alone() {
    let live = format!("kernel {} radix\nmodule bootfs {} system\n", hex('a'), hex('b'));
    let before = image(&live);
    let after = with_hash(&before, "bootfs", &[0xcd; 32]).unwrap();
    assert_eq!(after.len(), before.len());
    let sections = crate::pe::sections(&after, crate::pe::Layout::File).unwrap();
    let modules = parse(sections.get(".modules").unwrap().data).unwrap();
    assert_eq!(modules.kernel, file(0xaa, "radix"));
    assert_eq!(modules.modules, [module("bootfs", 0xcd, "system")]);
    // Only the archive's 64 hex digits and the checksum's 4 bytes differ.
    let at = before.windows(live.len()).position(|bytes| bytes == live.as_bytes()).unwrap();
    let digits = at + live.find(&hex('b')).unwrap();
    let checksum = crate::pe::file_layout(&after).unwrap().checksum;
    for (offset, (old, new)) in before.iter().zip(&after).enumerate() {
        let allowed =
            (digits..digits + 64).contains(&offset) || (checksum..checksum + 4).contains(&offset);
        assert!(old == new || allowed, "byte {offset:#x} changed");
    }
    // The checksum is the one the image's bytes give, as `with_sections`
    // makes it: naming the archive back gives the first image's bytes.
    assert_eq!(with_hash(&after, "bootfs", &[0xbb; 32]).unwrap(), before);
}

#[test]
fn naming_anew_refuses_a_signed_image_and_a_word_it_does_not_have() {
    let slot = format!("kernel {} radix\nmodule bootfs {} archive\n", hex('1'), hex('2'));
    let unsigned = image(&slot);
    assert_eq!(with_hash(&unsigned, "microcode", &[0; 32]), Err(RenameError::NoModule));
    let mut signed = unsigned;
    let entry = crate::pe::file_layout(&signed).unwrap().certificate_entry.unwrap();
    let end = u32::try_from(signed.len()).unwrap();
    signed[entry..entry + 4].copy_from_slice(&end.to_le_bytes());
    signed[entry + 4..entry + 8].copy_from_slice(&8u32.to_le_bytes());
    signed.extend_from_slice(&[0; 8]);
    assert_eq!(
        with_hash(&signed, "bootfs", &[0; 32]),
        Err(RenameError::Pe(crate::pe::PeError::Signed))
    );
}
