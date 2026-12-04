// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

/// UTF-16LE bytes of `text`, as the firmware holds `LoadOptions`.
fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn full_request() -> Request {
    Request {
        before: "fallback=b root=UUID=1234 slot=a panic=10 quiet console=ttyS0".into(),
        after: "nokaslr -- /system/commands/spark".into(),
        image_flags: false,
        files: BTreeMap::from([
            ("bootfs".into(), "\\EFI\\Dukovo\\a\\archive".into()),
            ("kernel".into(), "\\EFI\\Dukovo\\a\\radix".into()),
        ]),
        microcode: Some("\\EFI\\Dukovo\\a\\microcode".into()),
        manager: Some("1.2.0".into()),
    }
}

#[test]
fn request_round_trip_utf16() {
    let request = full_request();
    let bytes = encode(&request).unwrap();
    // The text, as UTF-16LE, with one line feed between the lines.
    let text = "dukovo-start=1\nbefore=fallback=b root=UUID=1234 slot=a panic=10 quiet console=ttyS0\n\
                after=nokaslr -- /system/commands/spark\nimage-flags=no\n\
                file.bootfs=\\EFI\\Dukovo\\a\\archive\nfile.kernel=\\EFI\\Dukovo\\a\\radix\n\
                microcode=\\EFI\\Dukovo\\a\\microcode\nmanager=1.2.0";
    assert_eq!(bytes, utf16(text));
    assert_eq!(decode(&bytes), Ok(request));

    // Characters outside the basic plane are surrogate pairs.
    let mut unusual = Request { after: "name=Dukov\u{f3} \u{1f4a1}".into(), ..Request::default() };
    unusual.files.insert("a-b".into(), "\\caf\u{e9}\\\u{10348}".into());
    let bytes = encode(&unusual).unwrap();
    assert_eq!(bytes.len() % 2, 0);
    assert_eq!(decode(&bytes), Ok(unusual));

    // The default request is the first line alone, and reads back as
    // itself.
    assert_eq!(encode(&Request::default()).unwrap(), utf16("dukovo-start=1"));
    assert_eq!(decode(&utf16("dukovo-start=1")), Ok(Request::default()));
}

#[test]
fn request_unknown_keys_ignored() {
    let bytes =
        utf16("dukovo-start=1\nfuture=yes\nbefore=a b\nfile.=nothing\nafter=c\nfuture.two=2");
    let request = decode(&bytes).unwrap();
    assert_eq!((request.before.as_str(), request.after.as_str()), ("a b", "c"));
    assert!(request.image_flags);
    assert!(request.files.is_empty());
    assert_eq!(request.microcode, None);
    // Only the value `no` leaves the flags out.
    assert!(decode(&utf16("dukovo-start=1\nimage-flags=yes")).unwrap().image_flags);
    // A repeated key takes its last value; a second first line is no key.
    let repeated = decode(&utf16("dukovo-start=1\nbefore=a\nbefore=b\ndukovo-start=9")).unwrap();
    assert_eq!(repeated.before, "b");
}

#[test]
fn request_needs_first_line() {
    for text in ["before=a", "before=a\ndukovo-start=1", "dukovo-start", "x\ndukovo-start=1", "\n"]
    {
        assert_eq!(decode(&utf16(text)), Err(RequestError::MissingFirstLine), "{text:?}");
    }
    for text in
        ["dukovo-start=2\nbefore=a", "dukovo-start=\n", "dukovo-start=1.0", "dukovo-start= 1"]
    {
        assert_eq!(decode(&utf16(text)), Err(RequestError::UnknownFormat), "{text:?}");
    }
    assert_eq!(decode(&utf16("dukovo-start=1\nno equals")), Err(RequestError::BadLine(2)));
    assert_eq!(decode(&utf16("dukovo-start=1\n\nbefore")), Err(RequestError::BadLine(3)));
}

#[test]
fn request_empty_is_allowed() {
    assert_eq!(decode(&[]), Ok(Request::default()));
    // A firmware shell counts the NUL that ends the command line it gives.
    assert_eq!(decode(&[0, 0]), Ok(Request::default()));
    let mut with_nul = utf16("dukovo-start=1\nbefore=a");
    with_nul.extend_from_slice(&[0, 0]);
    assert_eq!(decode(&with_nul).unwrap().before, "a");
    // A line feed at the end is not a line.
    assert_eq!(decode(&utf16("dukovo-start=1\nbefore=a\n")).unwrap().before, "a");
}

#[test]
fn request_refuses_bytes_that_are_not_text() {
    assert_eq!(decode(b"d"), Err(RequestError::OddLength));
    assert_eq!(decode(&[0x00, 0xd8]), Err(RequestError::NotUtf16));
    // A low surrogate first, and a high one with no low after it.
    assert_eq!(decode(&[0x00, 0xdc, 0x41, 0x00]), Err(RequestError::NotUtf16));
    assert_eq!(decode(&[0x00, 0xd8, 0x41, 0x00]), Err(RequestError::NotUtf16));
}

#[test]
fn request_refuses_to_write_a_second_line_into_a_value() {
    // A line feed in a value would start a line of its own: `file.kernel=`
    // among them.
    let request = Request { before: "quiet\nfile.kernel=\\evil".into(), ..Request::default() };
    assert_eq!(encode(&request), Err(RequestError::Unwritable("before".into())));
    let mut request = Request::default();
    request.files.insert("bootfs".into(), "a\nb".into());
    assert_eq!(encode(&request), Err(RequestError::Unwritable("file.bootfs".into())));
    for word in ["", "a=b", "a\nb"] {
        let mut request = Request::default();
        request.files.insert(word.into(), "x".into());
        assert!(encode(&request).is_err(), "{word:?}");
    }
    let request = Request { manager: Some("1\n2".into()), ..Request::default() };
    assert_eq!(encode(&request), Err(RequestError::Unwritable("manager".into())));
}

#[test]
fn load_options_that_are_not_a_request_are_a_start_by_hand() {
    let mut shell = utf16("fs0:\\EFI\\Dukovo\\a\\startup.efi");
    shell.extend_from_slice(&[0, 0]);
    for options in [Vec::new(), vec![0, 0], shell, vec![1, 2, 3], vec![0x00, 0xd8]] {
        assert_eq!(from_load_options(&options), Ok(None), "{options:?}");
    }
    let request = from_load_options(&utf16("dukovo-start=1\nbefore=a")).unwrap().unwrap();
    assert_eq!(request.before, "a");
    assert_eq!(from_load_options(&utf16("dukovo-start=1")), Ok(Some(Request::default())));
    assert_eq!(
        from_load_options(&utf16("dukovo-start=2\nbefore=a")),
        Err(RequestError::UnknownFormat)
    );
    assert_eq!(
        from_load_options(&utf16("dukovo-start=1\nno equals")),
        Err(RequestError::BadLine(2))
    );
}
