// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is asked again, when, and how often.

use std::io::Write;
use std::thread;
use std::time::{Duration, SystemTime};

use super::server::{Server, answer, client, client_of, named, short};
use crate::recorded::{Exchange, Recorded};
use crate::{Client, Limits, Problem};

const ADDRESS: &str = "https://a.example/things";

fn url() -> dukui::Url {
    dukui::Url::parse(ADDRESS).unwrap()
}

#[tokio::test]
async fn reading_is_tried_four_times_more_and_a_post_never() {
    // A close in the middle of the body.
    let broken = b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nsoup".to_vec();
    let server = Server::giving(vec![broken]);
    let (client, url) = (client(), server.url("/"));
    let broken_off = Problem::BrokenOff { host: "127.0.0.1".into() };
    assert_eq!(client.get(&url).send().await.unwrap_err(), broken_off);
    assert_eq!(server.lines().len(), 5);
    assert_eq!(client.post(&url).send().await.unwrap_err(), broken_off);
    assert_eq!(client.patch(&url).send().await.unwrap_err(), broken_off);
    assert_eq!(server.lines().len(), 7);
    assert_eq!(client.post(&url).repeatable().send().await.unwrap_err(), broken_off);
    assert_eq!(server.lines().len(), 12);
}

#[tokio::test]
async fn a_server_that_is_well_again_is_answered_with_the_same_request() {
    let server = Server::giving(vec![
        answer("502 Bad", &[], ""),
        answer("503 Busy", &[], ""),
        answer("200 OK", &[], "soup"),
    ]);
    let put = client().put(&server.url("/")).body("bread", "text/plain").send().await.unwrap();
    assert_eq!(put.text().unwrap(), "soup");
    assert!(server.asked().iter().all(|asked| asked.body == b"bread"));
    // What will not change is asked once.
    let server = Server::giving(vec![answer("404 No", &[], "")]);
    assert_eq!(client().get(&server.url("/")).send().await.unwrap_err().status(), Some(404));
    assert_eq!(server.lines().len(), 1);
}

#[tokio::test]
async fn the_waits_grow_and_are_short_together() {
    let server = Recorded::new().answer(Exchange::get(ADDRESS).status(502));
    let client = server.client(Client::builder("tests/1"));
    let began = client.shared.clock.now();
    client.get(&url()).send().await.unwrap_err();
    let waited = client.shared.clock.now().duration_since(began).unwrap();
    assert_eq!(server.asked().len(), 5);
    assert!(waited > Duration::from_millis(3_700) && waited < Duration::from_secs(8), "{waited:?}");
}

#[tokio::test]
async fn a_server_that_says_when_is_asked_then() {
    let server = Recorded::new()
        .answer(Exchange::get(ADDRESS).status(429).header("retry-after", "20"))
        .answer(Exchange::get(ADDRESS).body("soup"));
    let client = server.client(Client::builder("tests/1"));
    let began = client.shared.clock.now();
    assert_eq!(client.get(&url()).send().await.unwrap().text().unwrap(), "soup");
    let waited = client.shared.clock.now().duration_since(began).unwrap().as_secs();
    assert!((20..=22).contains(&waited), "{waited}");
}

#[tokio::test]
async fn a_server_that_says_much_later_is_not_asked_until_then() {
    let limit = |exchange: Exchange| {
        exchange.header("x-ratelimit-remaining", "0").header("x-ratelimit-reset", "9000")
    };
    let server = Recorded::new()
        .answer(limit(Exchange::get(ADDRESS).status(403)))
        .answer(Exchange::post("https://a.example/others/1"));
    let client = server.client(Client::builder("tests/1"));
    for _ in 0..3 {
        let problem = client.get(&url()).send().await.unwrap_err();
        let Problem::Busy { host, until: Some(until) } = problem.clone() else {
            panic!("{problem:?}")
        };
        assert_eq!(host, "a.example");
        let left = until.duration_since(SystemTime::now()).unwrap().as_secs();
        assert!((8_990..=9_000).contains(&left), "{left}");
        let said = problem.to_string().replace(['\u{2068}', '\u{2069}'], "");
        assert!(said.contains("Try again in 2 hours 30 minutes"), "{said}");
    }
    assert_eq!(server.asked().len(), 1);
    // What the server counts apart goes on, and so does another account.
    let others = dukui::Url::parse("https://a.example/others/1").unwrap();
    client.post(&others).send().await.unwrap();
    client.get(&url()).account("grace").send().await.unwrap_err();
    assert_eq!(server.asked().len(), 3);
}

#[tokio::test]
async fn the_last_request_that_is_allowed_is_the_last() {
    let last = Exchange::get(ADDRESS).header("ratelimit", "\"default\";r=0;t=600").body("soup");
    let server = Recorded::new().answer(last);
    let client = server.client(Client::builder("tests/1"));
    client.get(&url()).send().await.unwrap();
    let problem = client.get(&url()).send().await.unwrap_err();
    assert!(matches!(problem, Problem::Busy { .. }), "{problem:?}");
    assert_eq!(server.asked().len(), 1);
}

/// A server that answers after a while, so that others ask meanwhile.
fn slow() -> Server {
    Server::new(|stream, number, _| {
        thread::sleep(Duration::from_millis(200));
        let _ = stream.write_all(&answer("200 OK", &[], number.to_string()));
    })
}

/// A client that waits for [`slow`] on a busy computer as well.
fn unhurried() -> Client {
    let limits = Limits { quiet: Duration::from_secs(30), ..short() };
    client_of(Client::builder("tests/1").limits(limits), named(&[]), false)
}

#[tokio::test]
async fn who_asks_for_the_same_at_once_gets_the_same_answer() {
    let server = slow();
    let (client, url) = (unhurried(), server.url("/"));
    let get = || client.get(&url).send();
    let (a, b, c, other) =
        tokio::join!(get(), get(), get(), client.get(&url).header("accept", "text/plain").send());
    let text = |answer: Result<crate::Answer, Problem>| answer.unwrap().text().unwrap().to_owned();
    let a = text(a);
    assert_eq!((text(b), text(c)), (a.clone(), a.clone()));
    assert_ne!(text(other), a, "another header is another question");
    assert_eq!(server.lines().len(), 2);
    assert_eq!(text(get().await), "2", "later the server is asked again");
}

#[tokio::test]
async fn an_answer_is_shared_by_nobody_with_another_token() {
    let server = slow();
    let (client, url) = (unhurried(), server.url("/"));
    let get = |token: &str| client.get(&url).bearer(&dukui::Secret::new(token)).send();
    let (a, b) = tokio::join!(get("one"), get("two"));
    assert_ne!(a.unwrap().bytes(), b.unwrap().bytes());
    assert_eq!(server.lines().len(), 2);
}

#[tokio::test]
async fn who_waits_asks_when_the_first_gives_up() {
    let server = slow();
    let (client, url) = (unhurried(), server.url("/"));
    let was_asked = async {
        while server.lines().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    let first = async {
        tokio::select! {
            _ = client.get(&url).send() => panic!("the server is slower than that"),
            () = was_asked => {}
        }
    };
    let ((), second) = tokio::join!(first, client.get(&url).send());
    assert_eq!(second.unwrap().text().unwrap(), "1");
}

#[tokio::test]
async fn a_server_that_was_led_to_says_when_for_itself_alone() {
    let other = "https://b.example/things";
    let server = Recorded::new()
        .answer(Exchange::get(ADDRESS).status(302).header("location", other))
        .answer(Exchange::get(other).status(429).header("retry-after", "9000"))
        .answer(Exchange::get(ADDRESS).body("soup"));
    let client = server.client(Client::builder("tests/1"));
    let problem = client.get(&url()).send().await.unwrap_err();
    assert!(matches!(&problem, Problem::Busy { host, .. } if host == "b.example"), "{problem:?}");
    assert_eq!(client.get(&url()).send().await.unwrap().text().unwrap(), "soup");
    let other = dukui::Url::parse(other).unwrap();
    client.get(&other).send().await.unwrap_err();
    assert_eq!(server.asked().len(), 3, "the other one is left alone");
}
