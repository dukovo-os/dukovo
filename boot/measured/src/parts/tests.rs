// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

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

#[test]
fn only_the_listed_words_are_ordinary() {
    let ordinary = "fallback=a fallback=b essentials no-desktop firmware-from=a \
                    firmware-from=b root=UUID=0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11 slot=a \
                    slot=b panic=10 quiet console=tty0 console=ttyS1,57600n8 loader=dukovo \
                    image=1.2.0";
    assert_eq!(odd_words(ordinary), "");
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
        "--",
        "Quiet",
    ] {
        assert_eq!(odd_words(word), word);
    }
    assert_eq!(odd_words("  quiet  a   slot=a b "), "a b");
}
