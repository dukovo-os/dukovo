// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

#[test]
fn lengths_are_written_in_their_shortest_form_and_read_back() {
    for (size, header) in [
        (0, vec![0x04, 0x00]),
        (127, vec![0x04, 0x7f]),
        (128, vec![0x04, 0x81, 0x80]),
        (255, vec![0x04, 0x81, 0xff]),
        (256, vec![0x04, 0x82, 0x01, 0x00]),
        (65_536, vec![0x04, 0x83, 0x01, 0x00, 0x00]),
    ] {
        let content = vec![0x5a; size];
        let written = octet_string(&content);
        assert_eq!(written[..header.len()], header[..], "{size}");
        let read = one(&written, OCTET_STRING, "a test").unwrap();
        assert_eq!((read.content, read.whole), (&content[..], &written[..]));
    }
}

#[test]
fn only_the_strict_form_is_read() {
    for bytes in [
        &[0x04, 0x80, 0x00, 0x00][..],
        &[0x04, 0x81, 0x05, 1, 2, 3, 4, 5],
        &[0x04, 0x82, 0x00, 0x80],
        &[0x04, 0x85, 0, 0, 0, 0, 1, 0],
        &[0x1f, 0x22, 0x00],
        &[0x04, 0x03, 1, 2],
        &[0x04],
        &[],
    ] {
        assert_eq!(
            one(bytes, OCTET_STRING, "a test").unwrap_err(),
            Error::Der("a test"),
            "{bytes:02x?}"
        );
    }
    // Bytes after the one element.
    assert!(one(&[0x05, 0x00, 0x00], NULL, "a test").is_err());
    // The wrong tag.
    assert!(one(&[0x05, 0x00], OCTET_STRING, "a test").is_err());
}

#[test]
fn integers_are_read_in_their_shortest_form() {
    fn read(bytes: &[u8]) -> Result<&[u8], Error> {
        Reader::new(bytes, "a test").integer()
    }
    assert_eq!(read(&[0x02, 0x01, 0x00]), Ok(&[0x00][..]));
    assert_eq!(read(&[0x02, 0x02, 0x00, 0x80]), Ok(&[0x00, 0x80][..]));
    assert!(read(&[0x02, 0x02, 0x00, 0x7f]).is_err());
    assert!(read(&[0x02, 0x02, 0xff, 0x80]).is_err());
    assert!(read(&[0x02, 0x00]).is_err());
}

#[test]
fn unsigned_integers_take_a_zero_byte_only_where_the_top_bit_is_set() {
    assert_eq!(unsigned(&[]), [0x02, 0x01, 0x00]);
    assert_eq!(unsigned(&[0, 0, 0x7f]), [0x02, 0x01, 0x7f]);
    assert_eq!(unsigned(&[0, 0x80, 0x01]), [0x02, 0x03, 0x00, 0x80, 0x01]);
    assert_eq!(unsigned(&[1]), [0x02, 0x01, 0x01]);
}

#[test]
fn a_set_s_elements_are_in_ascending_order() {
    let (a, b, c) = (octet_string(&[2]), octet_string(&[1, 0]), octet_string(&[1]));
    let set = set_of(SET, &[&a, &b, &c]);
    assert_eq!(set, [&[SET, 10][..], &c, &a, &b].concat());
    // A shorter element that equals a longer one padded with zeros comes
    // first.
    let set = set_of(SET, &[&[1, 0][..], &[1]]);
    assert_eq!(set, [SET, 3, 1, 1, 0]);
}

#[test]
fn a_reader_walks_a_sequence_and_its_optional_parts() {
    let encoded = sequence(&[&unsigned(&[5]), &element(context(1), &null()), &oid(&[0x2a, 0x03])]);
    let mut outer = Reader::new(&encoded, "a test");
    let mut fields = outer.inside(SEQUENCE).unwrap();
    outer.finish().unwrap();
    assert_eq!(fields.integer(), Ok(&[5][..]));
    assert!(fields.optional(context(0)).unwrap().is_none());
    assert_eq!(fields.optional(context(1)).unwrap().unwrap().content, [NULL, 0]);
    assert_eq!(fields.oid(), Ok(&[0x2a, 0x03][..]));
    fields.finish().unwrap();
    assert!(fields.any().is_err());
}

fn null() -> Vec<u8> {
    vec![NULL, 0]
}
