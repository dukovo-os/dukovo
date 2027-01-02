// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::Cursor;

use super::*;

const MAIL: &str = "org.example.mail";

fn permission(name: &str, stands: Stands) -> Permission {
    Permission {
        name: name.into(),
        stands,
        words: Vec::new(),
        why: None,
        since: None,
        used: None,
        closes: false,
        keeps: false,
        fixed: None,
    }
}

fn app(id: &str, permissions: Vec<Permission>) -> App {
    App { id: id.into(), name: "Mail".into(), runs: true, opened: None, permissions }
}

fn permitted() -> Permitted {
    let folder = Permission {
        words: vec!["documents=read-write".into(), "music=read".into()],
        why: Some("To put \"letters\" in order.".into()),
        since: Some("2026-12-03".into()),
        closes: true,
        ..permission("files.folder", Stands::Allowed)
    };
    let screen = Permission {
        used: Some("2026-12-29".into()),
        ..permission("screen.capture", Stands::Once)
    };
    let debug = Permission {
        fixed: Some("this version of Dukovo cannot give it yet".into()),
        ..permission("processes.debug", Stands::NotAsked)
    };
    let kept = Permission { keeps: true, ..permission("network.outbound", Stands::Refused) };
    let all = vec![folder, screen, debug, kept, permission("display", Stands::Installed)];
    let mail = App { opened: Some("2026-12-28".into()), ..app(MAIL, all) };
    Permitted { apps: vec![mail, app("org.example.notes@2", Vec::new())], takes_back_idle: true }
}

fn read(text: &str) -> io::Result<Permitted> {
    let answer = format!("document {}\n{text}ok all of it\n", text.len());
    next(&mut Cursor::new(answer))
}

#[test]
fn what_the_apps_may_is_read_as_it_was_written() {
    let (text, left_out) = permitted().document();
    assert_eq!(left_out, 0);
    assert_eq!(read(&text).unwrap(), permitted());
}

#[test]
fn what_does_not_read_is_left_out_and_the_rest_stays() {
    let (text, _) = permitted().document();
    let names = |text: &str| -> Vec<String> {
        let mail = read(text).unwrap().apps.remove(0);
        mail.permissions.into_iter().map(|its| its.name).collect()
    };
    assert_eq!(names(&text).len(), 5);
    for wrong in [
        text.replace("processes.debug", "of.a.newer.version"),
        text.replace("not-asked", "perhaps"),
    ] {
        assert_eq!(names(&wrong).len(), 4);
    }
    // A folder that is none would be shown to the person as one.
    assert_eq!(names(&text.replace("music=read", "../etc=read")).len(), 4);
    let of_no_day = text.replace("2026-12-29", "2026-12-29T09:41:07Z");
    let read = read(&of_no_day).unwrap().apps.remove(0);
    let screen = read.permissions.iter().find(|its| its.name == "screen.capture").unwrap();
    assert_eq!(screen.used, None, "no more than the day is taken");
    assert!(super::next(&mut Cursor::new("document 2\n{}ok\n")).is_err());
}

#[test]
fn an_answer_that_is_an_error_says_why() {
    let refused = "error only Settings, opened from the desktop, reads it\n";
    let why = next(&mut Cursor::new(refused)).unwrap_err();
    assert!(why.to_string().starts_with("only Settings"), "{why}");
    for wrong in ["", "ok nothing\n", "document 99999999\n", "document 5\n{}"] {
        assert!(next(&mut Cursor::new(wrong)).is_err(), "{wrong:?}");
    }
}

#[test]
fn a_document_has_room_for_so_many_apps_and_says_how_many_it_left_out() {
    let long = Permission {
        why: Some("x".repeat(200)),
        ..permission("network.outbound", Stands::Installed)
    };
    let many = |count: usize, each: usize| {
        let apps = (0..count).map(|n| app(&format!("org.example.n{n}"), vec![long.clone(); each]));
        Permitted { apps: apps.collect(), takes_back_idle: false }.document()
    };
    let (text, left_out) = many(APPS_MAX + 3, 1);
    assert_eq!((left_out, read(&text).unwrap().apps.len()), (3, APPS_MAX));
    let (text, left_out) = many(APPS_MAX, 40);
    assert!(left_out > 0 && text.len() <= DOCUMENT_MAX);
    assert_eq!(read(&text).unwrap().apps.len(), APPS_MAX - left_out);
}

/// The words of `request` after its first.
fn words(request: &str) -> Vec<&str> {
    request.trim_end_matches('\n').split('\t').skip(1).collect()
}

#[test]
fn each_request_reads_as_it_was_written() {
    let folders = vec!["documents=read".to_owned(), "music=read-write".to_owned()];
    for given in [folders, vec!["org.example.tea".to_owned()], Vec::new()] {
        let permission = "files.folder".to_owned();
        let give = Give { id: MAIL.into(), permission, words: given, serial: 31 };
        assert_eq!(Give::read(&words(&give.request())), Ok(give));
    }
    for when in [When::Now, When::AsItCloses] {
        for id in [None, Some(MAIL.to_owned())] {
            let take = Take { permission: "network.outbound".into(), when, id };
            assert_eq!(Take::read(&words(&take.request())), Ok(take));
        }
    }
    for on in [true, false] {
        assert_eq!(idle_words(&words(&idle_request(on, 7))), Ok((on, 7)));
    }
}

#[test]
fn a_request_with_a_word_that_is_none_of_its_kind_is_refused() {
    for wrong in [
        &[MAIL, "files.folder", "documents=read"][..],
        &["../mail", "files.folder", "-", "31"],
        &[MAIL, "files.everything", "-", "31"],
        &[MAIL, "files.folder", "documents=write", "31"],
        &[MAIL, "files.folder", "a/b=read", "31"],
        &[MAIL, "files.folder", "", "31"],
        &[MAIL, "files.folder", "-", "now"],
    ] {
        assert!(Give::read(wrong).is_err(), "{wrong:?}");
    }
    for wrong in [
        &["network.outbound", "now"][..],
        &["network.outbound", "later", MAIL],
        &["network", "now", MAIL],
        &["network.outbound", "now", ""],
        &["network.outbound", "now", "all of them"],
    ] {
        assert!(Take::read(wrong).is_err(), "{wrong:?}");
    }
    for wrong in [&["on"][..], &["yes", "7"], &["off", "-7"], &["off", "7", "8"]] {
        assert!(idle_words(wrong).is_err(), "{wrong:?}");
    }
}
