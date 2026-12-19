// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is copied, how it is told and read back, and what the clipboard
//! says of itself.

use std::path::PathBuf;
use std::time::Duration;

use super::*;

fn mimes(held: &[&str]) -> Vec<String> {
    held.iter().map(|mime| (*mime).to_owned()).collect()
}

#[test]
fn text_is_offered_in_each_of_its_types_and_reads_back() {
    let data = ClipboardData::text("héllo");
    let offer = data.offer();
    assert_eq!(offer.kinds(), DataKind::Text.mimes());
    assert_eq!(offer.bytes("text/plain"), Some("héllo".as_bytes()));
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
    let data = ClipboardData::files(paths);
    let offer = data.offer();
    let list = std::str::from_utf8(offer.bytes("text/uri-list").unwrap()).unwrap();
    assert_eq!(
        list,
        "file:///home/a/My%20Photos/%C3%A9t%C3%A9.png\r\nfile:///tmp/100%25/x%23y\r\n"
    );
    let expected: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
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
    assert_eq!(read.as_files(), Some(vec![PathBuf::from("/b")]));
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
