// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

const HEADER: &str =
    "sbat,1,SBAT Version,sbat,1,https://github.com/rhboot/shim/blob/main/SBAT.md\n";

fn text(lines: &str) -> Vec<u8> {
    format!("{HEADER}{lines}").into_bytes()
}

#[test]
fn a_stub_line_is_read_with_its_six_fields() {
    let entries =
        parse(&text("dukovo-stub,3,Dukovo,dukovo-stub,1.2.0,https://dukovo.org\n")).unwrap();
    assert_eq!(
        entries,
        [Entry {
            component: "dukovo-stub".into(),
            generation: 3,
            vendor: "Dukovo".into(),
            package: "dukovo-stub".into(),
            version: "1.2.0".into(),
            url: "https://dukovo.org".into(),
        }]
    );
    assert_eq!(generation(&entries, STUB_COMPONENT), Some(3));
    assert_eq!(generation(&entries, "grub"), None);
}

#[test]
fn a_header_alone_names_no_component() {
    assert_eq!(parse(HEADER.as_bytes()), Ok(Vec::new()));
}

#[test]
fn the_padding_of_a_section_and_blank_lines_are_passed_over() {
    let mut bytes = text("\na,2,v,p,1,u\n\n");
    bytes.extend_from_slice(&[0; 40]);
    let entries = parse(&bytes).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(generation(&entries, "a"), Some(2));
}

#[test]
fn the_highest_generation_of_a_repeated_component_counts() {
    let entries = parse(&text("a,1,v,p,1,u\na,4,v,p,1,u\na,2,v,p,1,u\n")).unwrap();
    assert_eq!(generation(&entries, "a"), Some(4));
}

#[test]
fn a_section_without_the_header_is_refused() {
    assert_eq!(parse(b""), Err(SbatError::MissingHeader));
    assert_eq!(parse(b"a,1,v,p,1,u\n"), Err(SbatError::MissingHeader));
    assert_eq!(parse(b"sbat,2,SBAT Version,sbat,1,u\n"), Err(SbatError::MissingHeader));
    assert_eq!(parse(b"sbat\n"), Err(SbatError::MissingHeader));
}

#[test]
fn a_line_without_six_fields_is_refused_with_its_number() {
    for line in ["a,1,v,p,1\n", "a,1,v,p,1,u,extra\n", "a\n"] {
        assert_eq!(parse(&text(line)), Err(SbatError::BadLine(2)), "{line:?}");
    }
    assert_eq!(parse(&text("a,1,v,p,1,u\nb,1,v\n")), Err(SbatError::BadLine(3)));
}

#[test]
fn a_generation_that_is_not_a_number_is_refused_with_its_line() {
    for generation in ["", "x", "-1", "1.5", "4294967296"] {
        let line = format!("a,{generation},v,p,1,u\n");
        assert_eq!(parse(&text(&line)), Err(SbatError::BadGeneration(2)), "{generation:?}");
    }
}

#[test]
fn text_that_is_not_utf8_is_refused() {
    assert_eq!(parse(&[0xff, 0xfe, b'\n']), Err(SbatError::NotUtf8));
}
