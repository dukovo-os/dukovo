// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Kept answers: when they are given, and for whom.

use std::time::Duration;

use dukui::{Secret, Url};

use crate::recorded::{Exchange, Recorded};
use crate::scratch::Folder;
use crate::{Client, Freshness, Problem, Store};

const ADDRESS: &str = "https://a.example/things";

fn url() -> Url {
    Url::parse(ADDRESS).unwrap()
}

fn client(server: &Recorded, folder: &Folder) -> Client {
    let store = Store::new(folder.path().join("answers"), 1_000_000);
    server.client(Client::builder("tests/1").store(store))
}

fn first() -> Exchange {
    Exchange::get(ADDRESS)
        .header("etag", "\"1\"")
        .header("last-modified", "Thu, 31 Dec 2026 12:00:00 GMT")
        .header("link", "<?page=2>; rel=next")
        .body("soup")
}

fn unchanged() -> Exchange {
    Exchange::get(ADDRESS).asked_with("if-none-match", "\"1\"").status(304)
}

#[tokio::test]
async fn the_server_is_asked_whether_what_is_kept_still_holds() {
    let folder = Folder::new();
    let server = Recorded::new()
        .answer(first())
        .answer(unchanged().asked_with("if-modified-since", "Thu, 31 Dec 2026 12:00:00 GMT"))
        .answer(Exchange::get(ADDRESS).header("etag", "\"2\"").body("bread"))
        .answer(Exchange::get(ADDRESS).asked_with("if-none-match", "\"2\"").status(304));
    let mut seen = Vec::new();
    for _ in 0..4 {
        // Another client each time, as after a new start of the app.
        let answer = client(&server, &folder).get(&url()).send().await.unwrap();
        assert_eq!(answer.status(), 200);
        seen.push((answer.text().unwrap().to_owned(), answer.freshness().clone()));
    }
    let expected = [
        ("soup", Freshness::New),
        ("soup", Freshness::Unchanged),
        ("bread", Freshness::New),
        ("bread", Freshness::Unchanged),
    ];
    assert_eq!(seen, expected.map(|(text, freshness)| (text.to_owned(), freshness)));
}

#[tokio::test]
async fn without_a_network_there_is_the_answer_from_last_time() {
    let folder = Folder::new();
    let server = Recorded::new().answer(first()).answer(Exchange::get(ADDRESS).without_network());
    let client = client(&server, &folder);
    client.get(&url()).send().await.unwrap();
    let kept = client.get(&url()).send().await.unwrap();
    assert_eq!(kept.text().unwrap(), "soup");
    assert_eq!(kept.header("link"), Some("<?page=2>; rel=next"));
    let Freshness::Kept { because: Some(Problem::NoNetwork), .. } = kept.freshness() else {
        panic!("{:?}", kept.freshness())
    };
    assert!(kept.freshness().age() < Duration::from_mins(1));
}

#[tokio::test]
async fn a_server_that_says_no_is_heard_though_an_answer_is_kept() {
    let folder = Folder::new();
    let server = Recorded::new().answer(first()).answer(Exchange::get(ADDRESS).status(404));
    let client = client(&server, &folder);
    client.get(&url()).send().await.unwrap();
    assert_eq!(client.get(&url()).send().await.unwrap_err().status(), Some(404));
}

#[tokio::test]
async fn an_answer_that_is_new_enough_is_given_without_asking() {
    let folder = Folder::new();
    let server = Recorded::new().answer(first()).answer(unchanged());
    let client = client(&server, &folder);
    client.get(&url()).send().await.unwrap();
    let hour = Duration::from_hours(1);
    let kept = client.get(&url()).not_older_than(hour).send().await.unwrap();
    assert!(matches!(kept.freshness(), Freshness::Kept { because: None, .. }));
    assert_eq!(server.asked().len(), 1);
    client.shared.clock.sleep(hour).await;
    let asked = client.get(&url()).not_older_than(hour).send().await.unwrap();
    assert_eq!(asked.freshness(), &Freshness::Unchanged);
    let kept = client.get(&url()).not_older_than(hour).send().await.unwrap();
    assert!(matches!(kept.freshness(), Freshness::Kept { .. }), "it was just checked");
}

#[tokio::test]
async fn an_account_never_sees_what_was_kept_for_another() {
    let folder = Folder::new();
    let server = Recorded::new().answer(first()).answer(Exchange::get(ADDRESS).without_network());
    let client = client(&server, &folder);
    let get =
        |account: &str| client.get(&url()).bearer(&Secret::new(account)).account(account).send();
    get("ada").await.unwrap();
    assert_eq!(get("grace").await.unwrap_err(), Problem::NoNetwork);
    assert_eq!(client.get(&url()).send().await.unwrap_err(), Problem::NoNetwork);
    assert_eq!(get("ada").await.unwrap().text().unwrap(), "soup");
}

#[tokio::test]
async fn a_kept_answer_is_not_larger_than_the_request_allows() {
    let folder = Folder::new();
    let server = Recorded::new().answer(first());
    let client = client(&server, &folder);
    client.get(&url()).send().await.unwrap();
    let hour = Duration::from_hours(1);
    let problem = client.get(&url()).not_older_than(hour).at_most(3).send().await.unwrap_err();
    assert!(matches!(problem, Problem::TooLarge { most: 3, .. }), "{problem:?}");
}

#[tokio::test]
async fn an_answer_is_kept_for_a_request_with_the_same_headers_alone() {
    let folder = Folder::new();
    let in_german = || Exchange::get(ADDRESS).asked_with("accept-language", "de");
    let server = Recorded::new()
        .answer(in_german().header("etag", "\"1\"").header("vary", "accept-language").body("Suppe"))
        .answer(Exchange::get(ADDRESS).without_network());
    let client = client(&server, &folder);
    let get = |language: &str| client.get(&url()).header("accept-language", language).send();
    get("de").await.unwrap();
    assert_eq!(get("en").await.unwrap_err(), Problem::NoNetwork);
}

#[tokio::test]
async fn what_the_server_says_of_an_unchanged_answer_takes_the_place_of_what_it_said() {
    let folder = Folder::new();
    let server = Recorded::new()
        .answer(first())
        .answer(unchanged().header("link", "<?page=3>; rel=next").header("content-type", "a/b"))
        .answer(Exchange::get(ADDRESS).without_network());
    let client = client(&server, &folder);
    client.get(&url()).send().await.unwrap();
    for _ in 0..2 {
        let answer = client.get(&url()).send().await.unwrap();
        assert_eq!(answer.text().unwrap(), "soup");
        assert_eq!(answer.header("link"), Some("<?page=3>; rel=next"));
        assert_eq!(answer.header("etag"), Some("\"1\""));
        assert_eq!(answer.header("content-type"), None, "that is the kept body's");
    }
}

#[tokio::test]
async fn what_the_server_no_longer_shows_is_not_shown_without_a_network_either() {
    for status in [403, 404, 410] {
        let folder = Folder::new();
        let server = Recorded::new()
            .answer(first())
            .answer(Exchange::get(ADDRESS).status(status))
            .answer(Exchange::get(ADDRESS).without_network());
        let client = client(&server, &folder);
        client.get(&url()).send().await.unwrap();
        assert_eq!(client.get(&url()).send().await.unwrap_err().status(), Some(status));
        assert_eq!(client.get(&url()).send().await.unwrap_err(), Problem::NoNetwork);
    }
}

#[tokio::test]
async fn an_answer_from_another_address_is_not_kept() {
    let folder = Folder::new();
    let server = Recorded::new()
        .answer(Exchange::get(ADDRESS).status(302).header("location", "https://b.example/x"))
        .answer(Exchange::get("https://b.example/x").header("etag", "\"1\"").body("soup"));
    let client = client(&server, &folder);
    client.get(&url()).send().await.unwrap();
    assert!(!folder.path().join("answers").exists());
}

#[tokio::test]
async fn an_answer_that_was_checked_by_a_wrong_clock_is_checked_again() {
    let folder = Folder::new();
    let server = Recorded::new().answer(first()).answer(unchanged());
    let client = client(&server, &folder);
    client.get(&url()).send().await.unwrap();
    let day = Duration::from_hours(24);
    let file = std::fs::read_dir(folder.path().join("answers")).unwrap().next().unwrap().unwrap();
    let file = std::fs::File::options().write(true).open(file.path()).unwrap();
    file.set_modified(std::time::SystemTime::now() + day * 365).unwrap();
    let answer = client.get(&url()).not_older_than(day).send().await.unwrap();
    assert_eq!(answer.freshness(), &Freshness::Unchanged);
}
