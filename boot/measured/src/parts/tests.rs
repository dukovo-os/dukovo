// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use startup_image::cmdline::{SlotStart, rescue_start, slot_start, stick_start, trial_start};
use startup_image::pe::{self, Layout};

use super::*;

fn image_with(parts: &[(&str, &[u8])]) -> Vec<u8> {
    pe::with_sections(&pe::test_stub(), parts).unwrap()
}

#[test]
fn the_image_is_measured_part_by_part() {
    let bytes = image_with(&[(".about", b"a"), (".flags", b"f"), (".modules", b"m")]);
    let sections = pe::sections(&bytes, Layout::File).unwrap();
    let list: Vec<Measurement<'_>> = image(&sections, "x=1").collect();
    // No `.sbat` here, so none is measured.
    let names: Vec<&[u8]> = list.iter().map(|m| m.event.as_slice()).collect();
    assert_eq!(names, [&b".about\0"[..], b".flags\0", b".modules\0", b"words\0"]);
    assert_eq!(&*list[0].hashed, b".about\0a");
    assert_eq!(&*list[3].hashed, b"words\0x=1");
    assert!(list.iter().all(|m| m.pcr == PCR_IMAGE));

    let mut value = [0; 32];
    for hashed in [&b".about\0a"[..], b".flags\0f", b".modules\0m", b"words\0"] {
        value = extend(&value, &sha256(hashed));
    }
    assert_eq!(expected(&sections, ""), value);
    assert_ne!(expected(&sections, "startup-trouble"), value);
}

#[test]
fn files_and_the_command_line() {
    let measured = file("\\boot\\radix", b"kernel");
    assert_eq!((measured.pcr, &*measured.hashed), (PCR_FILES, &b"kernel"[..]));
    assert_eq!(measured.event, b"\\boot\\radix\0");
    let measured = command_line("quiet");
    assert_eq!((measured.pcr, &*measured.hashed), (PCR_COMMAND_LINE, &b"quiet"[..]));
}

fn odd(before: &str, after: &str) -> String {
    odd_words(&Request { before: before.into(), after: after.into(), ..Request::default() })
}

#[test]
fn only_the_listed_words_are_ordinary() {
    let ordinary = "fallback=a essentials no-desktop firmware-from=b \
                    root=UUID=0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11 slot=a panic=10 quiet \
                    console=tty0";
    assert_eq!(odd(ordinary, "console=ttyS1,57600n8"), "");
    for word in [
        "startup-trouble",
        "fallback=c",
        "slot=ab",
        "panic=0",
        "quiet=1",
        "root=UUID=0d6b1f1a",
        "root=UUID=0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a1g",
        "root=/devices/sda1",
        "console=lp0",
        "console=ttyS0;x",
        // The stub's own words, which no request has.
        "loader=dukovo",
        "image=1.2.0",
        "--",
        "Quiet",
    ] {
        assert_eq!(odd(word, ""), word);
        assert_eq!(odd("", word), word);
    }
    assert_eq!(odd("  quiet  a ", "  slot=a b "), "a b");
}

/// The kernel takes one of two words with the same key, so a second one may
/// undo what the first says.
#[test]
fn a_repeated_word_is_odd() {
    let root = "root=UUID=0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11";
    assert_eq!(odd(&format!("{root} slot=a"), "slot=b"), "slot=b");
    assert_eq!(odd(root, root), root);
    assert_eq!(odd("slot=x slot=a", ""), "slot=x slot=a");
}

/// PCR 11 holds the image's flags whether or not they were used, so a start
/// without them has to show in the words.
#[test]
fn leaving_out_the_images_flags_is_odd() {
    let mut request = Request { before: "quiet trial=3".into(), ..Request::default() };
    request.image_flags = false;
    assert_eq!(odd_words(&request), "image-flags=no trial=3");
}

/// What PCR 11 measures of each kind of start. A word a builder gains must be
/// added here, as ordinary or as odd, on purpose: an odd word changes the
/// register, and what is sealed to it no longer opens by itself.
#[test]
fn odd_words_of_every_builder() {
    const ROOT: &str = "0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11";
    let start = |word, slot, quiet, console, machine_flags| {
        odd_words(&slot_start(&SlotStart { word, root: ROOT, slot, quiet, console, machine_flags }))
    };
    // A slot's start as the boot manager makes it, with each entry's word:
    // ordinary but for startup trouble.
    for (word, measured) in [
        ("", ""),
        ("fallback=b", ""),
        ("essentials", ""),
        ("no-desktop", ""),
        ("firmware-from=a", ""),
        ("startup-trouble", "startup-trouble"),
    ] {
        assert_eq!(start(word, "a", true, " console=ttyS0", ""), measured, "{word}");
        assert_eq!(start(word, "b", false, "", ""), measured, "{word}");
    }
    // The machine's flags are the ESP's, so they are measured.
    assert_eq!(start("", "a", true, "", "nokaslr -- -v"), "nokaslr -- -v");

    assert_eq!(
        odd_words(&trial_start("7", ROOT, "b", "loglevel=7")),
        "image-flags=no trial=7 loglevel=7"
    );
    assert_eq!(
        odd_words(&rescue_start(ROOT, " console=ttyS0", "x=1")),
        format!("rescue={ROOT} x=1")
    );
    assert_eq!(
        odd_words(&stick_start("install edition=desktop", "y=2")),
        "install edition=desktop console-sign-in=off y=2"
    );
}
