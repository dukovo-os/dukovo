// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The limits, against servers that are broken or mean harm.

use std::io::Write;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dukui::Url;
use serde::{Deserialize, Serialize};

use super::server::{Server, answer, client, client_of, named, patient, short};
use crate::clock::Clock;
use crate::recorded::{Exchange, Recorded};
use crate::transport::Transport;
use crate::unpack::tests::packed;
use crate::web::Web;
use crate::{Client, Detour, Limits, Problem};

const HOST: &str = "127.0.0.1";

fn host() -> String {
    HOST.to_owned()
}

#[tokio::test]
async fn each_method_goes_out_as_it_is_and_json_goes_both_ways() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Recipe {
        name: String,
    }
    let server = Server::giving(vec![answer("200 OK", &["x-number: 7"], r#"{"name":"Soup"}"#)]);
    let (client, url) = (client(), server.url("/a?b=c"));
    let soup = Recipe { name: "Soup".into() };
    let requests = [
        client.get(&url).header("accept", "application/json"),
        client.post(&url).json(&soup),
        client.patch(&url).json(&soup),
        client.put(&url).body("raw", "text/plain"),
        client.delete(&url),
        client.post(&url).form(&[("a", "1 2"), ("b", "&")]),
    ];
    for request in requests {
        let answer = request.send().await.unwrap();
        assert_eq!((answer.status(), answer.header("X-Number")), (200, Some("7")));
        assert_eq!(answer.json::<Recipe>().unwrap(), soup);
        assert_eq!(answer.text().unwrap(), r#"{"name":"Soup"}"#);
    }
    let lines = ["GET", "POST", "PATCH", "PUT", "DELETE", "POST"].map(|m| format!("{m} /a?b=c"));
    assert_eq!(server.lines(), lines);
    let asked = server.asked();
    assert_eq!(asked[0].header("accept"), Some("application/json"));
    assert_eq!(asked[0].header("user-agent"), Some("tests/1"));
    assert_eq!(asked[1].body, br#"{"name":"Soup"}"#);
    assert_eq!(asked[1].header("content-type"), Some("application/json"));
    assert_eq!(asked[3].body, b"raw");
    assert_eq!(asked[5].body, b"a=1+2&b=%26");
}

#[tokio::test]
async fn a_body_that_goes_out_says_how_far_it_is() {
    let server = Server::giving(vec![answer("204 No Content", &[], "")]);
    let most = Arc::new(AtomicUsize::new(0));
    let heard = Arc::clone(&most);
    let request = client().post(&server.url("/")).body(vec![b'a'; 300_000], "text/plain");
    let request = request.on_sent(move |sent, of| {
        assert!(sent <= of && of == 300_000);
        heard.fetch_max(usize::try_from(sent).unwrap(), Ordering::Relaxed);
    });
    request.send().await.unwrap();
    assert_eq!(server.asked()[0].body.len(), 300_000);
    assert_eq!(most.load(Ordering::Relaxed), 300_000);
}

#[tokio::test]
async fn a_redirect_loop_ends_after_ten() {
    let server = Server::giving(vec![answer("302 Found", &["location: /again"], "")]);
    let problem = client().get(&server.url("/")).send().await.unwrap_err();
    assert_eq!(problem, Problem::SentOn { host: host(), why: Detour::TooOften });
    assert_eq!(server.lines().len(), 11);
}

#[tokio::test]
async fn endless_headers_end() {
    for line in ["x-a: b\r\n".to_owned(), format!("x-long: {}\r\n", "a".repeat(9_000))] {
        let sent = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&sent);
        let server = Server::new(move |stream, _, _| {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n");
            while stream.write_all(line.as_bytes()).is_ok() {
                count.fetch_add(line.len(), Ordering::Relaxed);
            }
        });
        let problem = client().get(&server.url("/")).send().await.unwrap_err();
        assert!(matches!(problem, Problem::Unreadable { .. }), "{problem:?}");
        // What the two kernels hold between the programs counts too.
        assert!(sent.load(Ordering::Relaxed) < 12_000_000);
    }
}

#[tokio::test]
async fn headers_that_are_many_kilobytes_are_too_large() {
    let long = format!("x-long: {}", "a".repeat(70_000));
    let server = Server::giving(vec![answer("200 OK", &[&long], "")]);
    let problem = client().get(&server.url("/")).send().await.unwrap_err();
    assert!(matches!(problem, Problem::Unreadable { .. }), "{problem:?}");
}

#[tokio::test]
async fn an_endless_body_ends_at_the_limit_however_it_is_framed() {
    let too_large = Problem::TooLarge { host: host(), most: 1_000_000 };
    for (framing, piece) in [
        ("", "a".repeat(1_000)),
        ("transfer-encoding: chunked\r\n", format!("3e8\r\n{}\r\n", "a".repeat(1_000))),
    ] {
        let server = Server::new(move |stream, _, _| {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\n{framing}\r\n");
            while stream.write_all(piece.as_bytes()).is_ok() {}
        });
        let problem = client().get(&server.url("/")).send().await.unwrap_err();
        assert_eq!(problem, too_large);
        let mut incoming = client().get(&server.url("/")).stream().await.unwrap();
        let problem = loop {
            match incoming.piece().await {
                Ok(piece) => assert!(piece.is_some()),
                Err(problem) => break problem,
            }
        };
        assert_eq!(problem, too_large);
        assert!(incoming.got() <= 1_000_000);
    }
}

#[tokio::test]
async fn an_answer_may_be_as_large_as_its_request_says() {
    let server = Server::giving(vec![answer("200 OK", &[], vec![b'a'; 1_500_000])]);
    let (client, url) = (client(), server.url("/"));
    let problem = client.get(&url).send().await.unwrap_err();
    assert_eq!(problem, Problem::TooLarge { host: host(), most: 1_000_000 });
    let answer = client.get(&url).at_most(1_500_000).send().await.unwrap();
    assert_eq!(answer.bytes().len(), 1_500_000);
    assert!(client.get(&url).at_most(1_499_999).send().await.is_err());
}

#[tokio::test]
async fn a_small_answer_that_unpacks_to_much_stops_at_the_limit() {
    let bomb = packed(&vec![0; 200_000_000]);
    assert!(bomb.len() < 250_000);
    let server = Server::giving(vec![answer("200 OK", &["content-encoding: gzip"], bomb)]);
    let problem = client().get(&server.url("/")).send().await.unwrap_err();
    assert_eq!(problem, Problem::TooLarge { host: host(), most: 1_000_000 });
}

#[tokio::test]
async fn a_packed_answer_that_goes_on_and_holds_nothing_stops_at_the_limit() {
    // The head of a gzip, and blocks of no bytes, none of which is the last.
    let head = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    let server = Server::new(move |stream, _, _| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-encoding: gzip\r\n\r\n");
        let _ = stream.write_all(&head);
        for _ in 0..300 {
            let _ = stream.write_all(&[0, 0, 0, 0xff, 0xff].repeat(1_000));
        }
    });
    let problem = client().get(&server.url("/")).send().await.unwrap_err();
    assert_eq!(problem, Problem::TooLarge { host: host(), most: 1_000_000 });
}

#[tokio::test]
async fn an_answer_that_comes_drop_by_drop_is_given_up_after_ten_minutes() {
    let waited = Arc::<Mutex<Duration>>::default();
    let clock = Arc::clone(&waited);
    let server = Server::new(move |stream, _, _| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\n");
        for drop in b"soup" {
            let _ = stream.write_all(&[*drop]);
            thread::sleep(Duration::from_millis(50));
            // Less than the server may be quiet.
            *clock.lock().unwrap() += Duration::from_mins(4);
        }
    });
    let limits = Limits { quiet: Duration::from_mins(9), ..short() };
    let client = Client::builder("tests/1").limits(limits);
    let web = Transport::Web(Web::for_tests(limits, named(&[])));
    let client = client.over(web, Clock::Counted(waited), true);
    let problem = client.get(&server.url("/")).send().await.unwrap_err();
    assert_eq!(problem, Problem::TooSlow { host: host() });
}

#[tokio::test]
async fn an_answer_has_a_hundred_headers_at_most_however_they_came() {
    let url = Url::parse("https://a.example/").unwrap();
    for (count, is_too_many) in [(100, false), (101, true)] {
        let headers = 0..count;
        let many = headers.fold(Exchange::get(url.as_str()), |exchange, number| {
            exchange.header(&format!("x-{number}"), "1")
        });
        let client = Recorded::new().answer(many).client(Client::builder("tests/1"));
        let answer = client.get(&url).send().await;
        assert_eq!(matches!(answer, Err(Problem::Unreadable { .. })), is_too_many, "{count}");
    }
}

#[tokio::test]
async fn a_packed_answer_is_unpacked_and_another_packing_is_refused() {
    let soup = packed(b"soup");
    let server = Server::giving(vec![
        answer("200 OK", &["content-encoding: gzip"], &soup),
        answer("200 OK", &["content-encoding: br"], "soup"),
        answer("200 OK", &["content-encoding: gzip, gzip"], &soup),
        answer("200 OK", &["content-encoding: gzip"], &soup[..soup.len() - 2]),
        answer("404 Not Found", &["content-encoding: br"], "soup"),
    ]);
    let (client, url) = (client(), server.url("/"));
    assert_eq!(client.get(&url).send().await.unwrap().text().unwrap(), "soup");
    assert_eq!(server.asked()[0].header("accept-encoding"), Some("gzip"));
    for _ in 0..3 {
        let problem = client.get(&url).send().await.unwrap_err();
        assert!(matches!(problem, Problem::Unreadable { .. }), "{problem:?}");
    }
    assert_eq!(client.get(&url).send().await.unwrap_err().status(), Some(404));
}

#[tokio::test]
async fn a_length_that_lies_is_found_out() {
    let with_length =
        |length: &str| format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\nsoup");
    let asked = |length| {
        let server = Server::giving(vec![with_length(length).into_bytes()]);
        async move { client().post(&server.url("/")).send().await }
    };
    assert_eq!(asked("400").await.unwrap_err(), Problem::BrokenOff { host: host() });
    assert_eq!(asked("2").await.unwrap().text().unwrap(), "so");
    let most = 1_000_000;
    assert_eq!(asked("99999999999").await.unwrap_err(), Problem::TooLarge { host: host(), most });
    assert!(asked("-4").await.is_err());
}

#[tokio::test]
async fn a_server_that_is_quiet_is_given_up() {
    let slow = |before: &'static str, piece: &'static str| {
        Server::new(move |stream, _, _| {
            let _ = stream.write_all(before.as_bytes());
            while piece.is_empty() || stream.write_all(piece.as_bytes()).is_ok() {
                thread::sleep(Duration::from_millis(100));
            }
        })
    };
    let head = "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\n";
    for server in [
        slow("", ""),
        // A head that never ends is no answer, however often a byte comes.
        slow("HTTP/1.1 200 OK\r\n", "a: b\r\n"),
        slow(head, ""),
    ] {
        let began = Instant::now();
        let problem = patient().get(&server.url("/")).send().await.unwrap_err();
        assert_eq!(problem, Problem::TooSlow { host: host() });
        let took = began.elapsed();
        assert!(took >= short().quiet && took < Duration::from_secs(4), "{took:?}");
    }
    // One that is slow and not quiet comes to its end.
    let steady = slow(head, "a");
    let answer = patient().get(&steady.url("/")).send().await.unwrap();
    assert_eq!(answer.text().unwrap(), "aaaaaaaaa");
}

#[tokio::test]
async fn a_server_that_is_not_there_is_said_to_be_so() {
    let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let url = Url::parse(&format!("http://{gone}/")).unwrap();
    let problem = client().post(&url).send().await.unwrap_err();
    assert_eq!(problem, Problem::NotReached { host: host() });
    let url = Url::parse("https://nowhere.example/").unwrap();
    let problem = client().get(&url).send().await.unwrap_err();
    assert_eq!(problem, Problem::NameNotFound { host: "nowhere.example".into() });
}

#[tokio::test]
async fn nothing_goes_in_the_clear_to_a_host_the_app_did_not_name() {
    let server = Server::giving(vec![answer("200 OK", &[], "soup")]);
    let only = named(&[("a.example", &server), ("b.example", &server)]);
    let client = client_of(Client::builder("tests/1").in_the_clear_to("A.example"), only, true);
    let get = |host: &str| client.get(&Url::parse(&format!("http://{host}/")).unwrap()).send();
    assert_eq!(get("a.example").await.unwrap().text().unwrap(), "soup");
    let problem = get("b.example").await.unwrap_err();
    assert_eq!(problem, Problem::InTheClear { host: "b.example".into() });
    assert_eq!(server.lines().len(), 1);
}

#[tokio::test]
async fn a_refusal_says_the_server_s_own_words() {
    let json = "content-type: application/json";
    let server = Server::giving(vec![
        answer("422 No", &[json], r#"{"message":"Name is taken"}"#),
        answer("404 No", &["content-type: text/html"], "<h1>No</h1>"),
        answer("500 No", &[], vec![b'a'; 2_000_000]),
    ]);
    let (client, url) = (client(), server.url("/"));
    let refused = |status, says: Option<&str>| Problem::Refused {
        host: host(),
        status,
        says: says.map(str::to_owned),
    };
    let post = || client.post(&url).send();
    let problem = post().await.unwrap_err();
    assert_eq!(problem, refused(422, Some("Name is taken")));
    assert_eq!(
        problem.to_string().replace(['\u{2068}', '\u{2069}'], ""),
        "127.0.0.1 did not take the request (error 422). It says: “Name is taken”"
    );
    assert_eq!(post().await.unwrap_err(), refused(404, None));
    assert_eq!(post().await.unwrap_err(), refused(500, None), "not that its page is too large");
}

#[tokio::test]
async fn what_cannot_be_sent_is_not_sent() {
    let server = Server::giving(vec![answer("200 OK", &[], "")]);
    let (client, url) = (client(), server.url("/"));
    for request in [
        client.get(&url).header("x-a", "b\r\nx-injected: c"),
        client.get(&url).header("x a", "b"),
        client.get(&url).header("x-a\r\nx-injected", "c"),
    ] {
        let problem = request.send().await.unwrap_err();
        assert!(matches!(problem, Problem::Unsendable { .. }), "{problem:?}");
    }
    for address in ["ftp://a.example/", "https://ada:secret@a.example/"] {
        let request = client.get(&Url::parse(address).unwrap());
        assert_eq!(request.send().await.unwrap_err(), Problem::BadAddress);
    }
    assert!(server.lines().is_empty());
}

#[tokio::test]
async fn a_refusal_is_told_though_its_words_never_end() {
    let server = Server::new(|stream, _, _| {
        let _ = stream.write_all(b"HTTP/1.1 404 No\r\ncontent-type: text/plain\r\n\r\n");
        while stream.write_all(b"a").is_ok() {
            thread::sleep(Duration::from_millis(50));
        }
    });
    let began = Instant::now();
    let problem = patient().get(&server.url("/")).send().await.unwrap_err();
    assert_eq!(problem, Problem::Refused { host: host(), status: 404, says: None });
    assert!(began.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn json_that_is_nested_without_end_is_unreadable() {
    let deep = "[".repeat(200_000);
    let json = "content-type: application/json";
    let server =
        Server::giving(vec![answer("200 OK", &[json], &deep), answer("422 No", &[json], &deep)]);
    let (client, url) = (client(), server.url("/"));
    let answer = client.get(&url).send().await.unwrap();
    let problem = answer.json::<serde_json::Value>().unwrap_err();
    assert!(matches!(problem, Problem::Unreadable { .. }), "{problem:?}");
    assert_eq!(client.get(&url).send().await.unwrap_err().status(), Some(422));
}

#[tokio::test]
async fn an_app_that_wants_to_wait_for_ever_waits_for_ten_minutes() {
    let server = Server::giving(vec![answer("200 OK", &[], "soup")]);
    let limits = crate::Limits { connect: Duration::MAX, quiet: Duration::MAX, size: u64::MAX };
    let client = client_of(Client::builder("tests/1").limits(limits), named(&[]), false);
    assert_eq!(client.shared.limits.quiet, Duration::from_mins(10));
    assert_eq!(client.get(&server.url("/")).send().await.unwrap().text().unwrap(), "soup");
}
