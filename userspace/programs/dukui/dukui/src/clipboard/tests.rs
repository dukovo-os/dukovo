// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is copied, how it is told and read back, and what the clipboard
//! says of itself.

use std::io::Write;
use std::time::Duration;

use super::*;
use crate::chain::Chain;
use crate::{Attributes, DateTime, FileRef, Origin};

fn mimes(held: &[&str]) -> Vec<String> {
    held.iter().map(|mime| (*mime).to_owned()).collect()
}

#[test]
fn text_is_offered_in_each_of_its_types_and_reads_back() {
    let data = ClipboardData::text("héllo");
    let offer = data.offer();
    assert_eq!(offer.kinds(), DataKind::Text.mimes());
    assert_eq!(&*offer.bytes("text/plain").unwrap().get(), "héllo".as_bytes());
    assert_eq!(ClipboardData::from_offer(&offer).as_text(), Some("héllo"));
    assert!(!offer.sensitive);
}

#[test]
fn rich_text_carries_its_plain_text_beside_the_html() {
    let data = ClipboardData::rich("<b>bold</b>", "bold");
    assert_eq!(data.kinds(), [DataKind::Rich, DataKind::Text]);
    assert_eq!(data.as_rich(), Some("<b>bold</b>"));
    assert_eq!(data.as_text(), Some("bold"));
}

#[test]
fn files_are_a_uri_list_that_reads_back_to_the_same_paths() {
    let paths = ["/home/a/My Photos/été.png", "/tmp/100%/x#y"];
    let data = ClipboardData::files(paths.map(FileRef::at));
    let offer = data.offer();
    let bytes = offer.bytes("text/uri-list").unwrap().get();
    let list = std::str::from_utf8(&bytes).unwrap();
    assert_eq!(
        list,
        "file:///home/a/My%20Photos/%C3%A9t%C3%A9.png\r\nfile:///tmp/100%25/x%23y\r\n"
    );
    let expected: Vec<FileRef> = paths.into_iter().map(FileRef::at).collect();
    assert_eq!(data.as_files(), Some(expected));
}

#[test]
fn a_uri_list_skips_comments_and_what_is_not_a_file() {
    let read = ClipboardData::read(
        DataKind::Files,
        "text/uri-list".to_owned(),
        b"# a comment\r\nhttps://example.org/\r\nfile:///a%2\r\nfile:///b\r\n".to_vec(),
    )
    .unwrap();
    assert_eq!(read.as_files(), Some(vec![FileRef::at("/b")]));
}

#[test]
fn text_that_is_not_utf8_is_not_read() {
    let read = ClipboardData::read(DataKind::Text, "text/plain".to_owned(), vec![0xff, 0xfe]);
    assert_eq!(read, Err(PasteError::Unreadable));
    let image = ClipboardData::read(DataKind::Image, "image/png".to_owned(), vec![0xff, 0xfe]);
    assert!(image.is_ok());
}

#[test]
fn a_secret_is_sensitive_and_expires_after_ninety_seconds() {
    let data = ClipboardData::secret("hunter2");
    assert!(data.is_sensitive());
    assert_eq!(data.expiry(), Some(Duration::from_secs(90)));
    assert!(data.offer().sensitive);
    assert!(!ClipboardData::text("a").is_sensitive());
    assert_eq!(ClipboardData::text("a").expiry(), None);
}

#[test]
fn sensitive_and_the_shorter_expiry_hold_when_kinds_are_put_together() {
    let both = ClipboardData::text("a")
        .expires(Duration::from_secs(30))
        .and(ClipboardData::image(vec![1]).sensitive().expires(Duration::from_secs(10)));
    assert!(both.is_sensitive());
    assert_eq!(both.expiry(), Some(Duration::from_secs(10)));
    assert_eq!(both.kinds(), [DataKind::Text, DataKind::Image]);
}

#[test]
fn what_it_prints_leaves_out_the_bytes() {
    let printed = format!("{:?}", ClipboardData::secret("hunter2"));
    assert!(!printed.contains("hunter2"), "{printed}");
    assert!(printed.contains("Text"), "{printed}");
}

#[test]
fn the_kind_picked_is_the_first_asked_that_the_clipboard_holds() {
    let held = mimes(&["image/png", "text/plain;charset=utf-8"]);
    let text = Some((DataKind::Text, "text/plain;charset=utf-8".to_owned()));
    let image = Some((DataKind::Image, "image/png".to_owned()));
    assert_eq!(pick(&held, &[DataKind::Text, DataKind::Image]), text);
    assert_eq!(pick(&held, &[DataKind::Image, DataKind::Text]), image);
    assert_eq!(pick(&held, &[DataKind::Files, DataKind::Rich]), None);
    assert_eq!(pick(&[], &[DataKind::Text]), None);
}

#[test]
fn a_type_is_found_whatever_its_case_and_spacing_and_read_as_the_holder_spells_it() {
    let held = mimes(&["Text/Plain; charset=UTF-8"]);
    assert_eq!(
        pick(&held, &[DataKind::Text]),
        Some((DataKind::Text, "Text/Plain; charset=UTF-8".to_owned()))
    );
    assert!(!same_mime("text/plain", "text/plain;charset=utf-8"));
}

#[test]
fn the_clipboard_tells_its_kinds_without_their_bytes() {
    hold(mimes(&["text/plain", "image/png", "application/x-other"]));
    let clipboard = current();
    assert_eq!(clipboard.kinds(), [DataKind::Text, DataKind::Image]);
    assert!(clipboard.has(DataKind::Image));
    assert!(!clipboard.has(DataKind::Files));
    hold(Vec::new());
    assert!(current().kinds().is_empty());
}

#[test]
fn paste_is_available_when_one_of_its_kinds_is_held_and_else_gives_dukuis_reason() {
    hold(mimes(&["image/png"]));
    let clipboard = current();
    assert!(clipboard.paste_state(&[DataKind::Text, DataKind::Image]).is_available());
    let refused = clipboard.paste_state(&[DataKind::Text]);
    assert!(!refused.is_available());
    assert_eq!(
        refused.reason().map(Text::in_english).as_deref(),
        Some("There is nothing on the clipboard that can be pasted here.")
    );
    hold(Vec::new());
}

#[test]
fn a_paste_error_says_what_went_wrong_in_a_sentence() {
    assert_eq!(PasteError::NotAsked.to_string(), "the person did not ask to paste");
    assert_eq!(
        PasteError::NothingFits.to_string(),
        "the clipboard holds nothing of the kinds asked for"
    );
}

#[test]
fn bytes_in_a_mime_type_read_as_the_kind_it_names() {
    let read = ClipboardData::from_mime("TEXT/PLAIN; charset=utf-8", b"hi".to_vec());
    assert_eq!(read.expect("text reads").as_text(), Some("hi"));
    let html = ClipboardData::from_mime("text/html", b"<p>a</p>".to_vec()).expect("html reads");
    assert_eq!(html.as_rich(), Some("<p>a</p>"));
    let png = ClipboardData::from_mime("image/png", vec![0x89, b'P', 0xff]).expect("a picture");
    assert_eq!(png.as_image(), Some(&[0x89, b'P', 0xff][..]), "a picture is not text");
}

#[test]
fn a_type_no_kind_is_read_from_and_text_that_is_not_utf_8_are_refused() {
    let unknown = ClipboardData::from_mime("application/octet-stream", b"x".to_vec());
    assert_eq!(unknown.err(), Some(PasteError::NothingFits));
    let torn = ClipboardData::from_mime("text/plain", vec![0xff, 0xfe]);
    assert_eq!(torn.err(), Some(PasteError::Unreadable));
}

#[test]
fn a_list_of_files_gives_the_paths_of_its_file_lines_and_no_escape_is_lost() {
    let list = b"# files\nfile:///home/a%20b.txt\nhttps://example.org/x\nfile:///tmp/%FF%00x\nfile:///tmp/%4\n";
    let read = ClipboardData::from_mime("text/uri-list", list.to_vec()).expect("a list reads");
    let paths = read.as_files().expect("it holds files");
    assert_eq!(paths.len(), 2, "the web address and the torn escape are left out: {paths:?}");
    assert_eq!(paths[0], FileRef::at("/home/a b.txt"));
    let again = ClipboardData::files(&paths);
    assert_eq!(again.as_files(), Some(paths), "put into a list again, the same paths come back");
}

#[test]
fn every_byte_pattern_in_every_type_reads_or_fails_with_its_reason() {
    // A stand-in for the fuzz target `dukui-clipboard`, which libFuzzer
    // runs: bytes from a fixed generator, in each MIME type it picks from.
    let mimes = ["text/plain", "text/html", "image/png", "text/uri-list", "x/unknown", ""];
    let mut state = 0x9e37_79b9_u32;
    for round in 0..600_usize {
        let bytes: Vec<u8> = (0..round % 48)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Escapes and line breaks are common in a list of files.
                [b'%', b'\n', b'/', b'f', b':', 0xff][(state >> 24) as usize % 6]
                    .max(if state & 1 == 0 { 0 } else { (state >> 16) as u8 })
            })
            .collect();
        let mime = mimes[round % mimes.len()];
        match ClipboardData::from_mime(mime, bytes.clone()) {
            Ok(read) => {
                assert!(read.kinds().iter().all(|kind| read.has(*kind)));
                if let Some(paths) = read.as_files() {
                    assert!(paths.len() <= bytes.split(|byte| *byte == b'\n').count());
                    assert_eq!(ClipboardData::files(&paths).as_files(), Some(paths));
                }
            }
            Err(error) => {
                assert!(matches!(error, PasteError::NothingFits | PasteError::Unreadable));
            }
        }
    }
}

#[test]
fn a_chain_a_client_set_going_never_copies_even_as_the_person_types() {
    let copied = |chain: &Chain| {
        let mut calls = Calls { recent_input: true, ..Calls::default() };
        calls.copy(chain, "note.copy", ClipboardData::text("words"));
        calls.copies.len()
    };
    assert_eq!(copied(&Chain::of_app("tick")), 1);
    let client = Chain::new(Origin::client("Terminal"), "note.add", &Attributes::new());
    assert_eq!(copied(&client), 0);
    let apart = client.opened("tick", &Attributes::new(), DateTime::UNIX_EPOCH);
    assert_eq!(copied(&apart), 0);
}

#[test]
fn a_paste_waits_only_so_long_for_a_program_that_writes_nothing_more() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    writer.write_all(b"half").unwrap();
    let read = exchange::read_within(reader.into(), Duration::from_millis(20));
    assert_eq!(read.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    let (reader, mut writer) = std::io::pipe().unwrap();
    writer.write_all(b"all of it").unwrap();
    drop(writer);
    let read = exchange::read_within(reader.into(), Duration::from_millis(20));
    assert_eq!(read.unwrap(), b"all of it");
}
