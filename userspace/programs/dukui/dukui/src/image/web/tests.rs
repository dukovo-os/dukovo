// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

#[cfg(unix)]
use std::process::Command;
#[cfg(unix)]
use std::sync::atomic::AtomicBool;
#[cfg(unix)]
use std::time::{Duration, Instant};

use super::{
    BYTES_MAX, Failure, ImageError, WebFailure, checked, heard, in_the_log, is_a_picture, may_reach,
};

const ADDRESS: Failure = Failure::Web(WebFailure::Address);
const UNREACHABLE: Failure = Failure::Web(WebFailure::Unreachable);
const TOO_LARGE: Failure = Failure::Image(ImageError::TooLarge);

#[test]
fn the_stand_in_refuses_what_the_program_refuses() {
    let long = format!("https://example.org/{}", "a".repeat(3000));
    for address in [
        "http://example.org/a.png",
        "file:///etc/passwd",
        "data:image/png;base64,AA",
        "a.png",
        "",
        "https://",
        "https://user@example.org/a.png",
        "https://example.org/a\r\nCookie: 1",
        "https://example.org/a b",
        &long,
    ] {
        assert_eq!(checked(address).err(), Some(ADDRESS), "{address:?}");
    }
    assert!(checked("https://example.org/a.png?size=2").is_ok());
    assert!(checked("HTTPS://example.org/a.png").is_ok());
}

#[test]
fn an_answer_is_its_line_and_as_many_bytes_as_it_says() {
    assert_eq!(heard(b"ok 3\na\nb".to_vec()), Ok(b"a\nb".to_vec()));
    assert_eq!(heard(b"address\n".to_vec()), Err(ADDRESS));
    assert_eq!(heard(b"local\n".to_vec()), Err(Failure::Web(WebFailure::Local)));
    assert_eq!(heard(b"unreachable\n".to_vec()), Err(UNREACHABLE));
    assert_eq!(heard(b"too-large\n".to_vec()), Err(TOO_LARGE));
}

#[test]
fn an_answer_that_is_not_so_is_no_picture() {
    for answer in [
        &b""[..],
        b"ok 3",
        b"ok 3\nab",
        b"ok 3\nabcd",
        b"ok -1\n",
        b"ok \n",
        b"ok 18446744073709551616\n",
        b"permission\n",
        &[b'a'; 4000],
    ] {
        assert_eq!(heard(answer.to_vec()), Err(UNREACHABLE), "{answer:?}");
    }
    let more = format!("ok {}\n", BYTES_MAX + 1).into_bytes();
    assert_eq!(heard(more), Err(TOO_LARGE));
}

/// What a program that runs `script` gives for a fetch that may take
/// `patience`.
#[cfg(unix)]
fn played(script: &str, stop: bool, patience: Duration) -> Result<Vec<u8>, Failure> {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]);
    super::sent_for(Some(command), "https://example.org/a", &AtomicBool::new(stop), patience)
}

#[test]
#[cfg(unix)]
fn the_program_gets_the_address_as_one_line() {
    let echo = "read line; printf 'ok %s\\n%s' ${#line} \"$line\"";
    let got = played(echo, false, Duration::from_secs(20));
    assert_eq!(got, Ok(b"https://example.org/a".to_vec()));
}

#[test]
#[cfg(unix)]
fn a_program_that_says_nothing_or_no_end_is_ended() {
    let start = Instant::now();
    assert_eq!(played("exec sleep 60", false, Duration::from_millis(300)), Err(UNREACHABLE));
    assert_eq!(played("exec sleep 60", true, Duration::from_secs(60)), Err(UNREACHABLE));
    assert!(start.elapsed() < Duration::from_secs(30));
    let endless = played("exec cat /dev/zero", false, Duration::from_secs(20));
    assert_eq!(endless, Err(UNREACHABLE));
}

#[test]
#[cfg(unix)]
fn without_a_program_there_is_no_picture() {
    let got =
        super::sent_for(None, "https://example.org/a", &AtomicBool::new(false), Duration::ZERO);
    assert_eq!(got, Err(UNREACHABLE));
}

#[test]
fn the_log_says_no_more_of_an_address_than_its_place() {
    let address = "https://example.org/a.png?reader=ada#token";
    assert_eq!(in_the_log(address), "https://example.org/a.png");
    assert_eq!(in_the_log(&"a".repeat(3000)).len(), 200);
}

#[test]
fn a_decoder_that_does_not_start_is_no_fault_of_the_picture() {
    use super::apart::undecoded;
    use file_work::inside::Nothing;
    assert_eq!(undecoded(Nothing::Busy), Failure::Unreadable);
    assert_eq!(undecoded(Nothing::Damaged), Failure::Image(ImageError::Damaged));
    assert_eq!(undecoded(Nothing::TooLarge), Failure::Image(ImageError::TooLarge));
}

#[test]
fn an_app_without_the_permission_for_the_network_fetches_nothing() {
    let folder = std::env::temp_dir().join(format!("dukui-web-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // No manifest that reads: nothing.
    assert!(!may_reach(Some(&folder)));
    assert!(may_reach(None));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn only_pictures_are_taken() {
    assert!(is_a_picture(b"\x89PNG\r\n\x1a\n..."));
    assert!(is_a_picture(b"RIFF....WEBPVP8 "));
    assert!(!is_a_picture(b"<svg xmlns='http://www.w3.org/2000/svg'/>"));
    assert!(!is_a_picture(b"<!DOCTYPE html>"));
}
