// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a token goes, and where it never does.

use std::fs;
use std::sync::Mutex;

use dukui::{Reason, Secret, Url};

use super::server::{Server, answer, client, client_of, named};
use crate::scratch::Folder;
use crate::{Client, Detour, Problem, Store};

const TOKEN: &str = "t0k3n-5eca3e";

fn token() -> Secret {
    Secret::new(TOKEN)
}

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

/// A client of two servers in the clear, `a.example` and `b.example`.
fn client_of_two(a: &Server, b: &Server) -> Client {
    let only = named(&[("a.example", a), ("b.example", b)]);
    let builder =
        Client::builder("tests/1").in_the_clear_to("a.example").in_the_clear_to("b.example");
    client_of(builder, only, true)
}

fn to(location: &str) -> Vec<u8> {
    answer("302 Found", &[&format!("location: {location}")], "")
}

#[tokio::test]
async fn a_token_goes_along_on_the_same_server_and_never_to_another() {
    let b = Server::giving(vec![answer("200 OK", &[], "b")]);
    let back = format!("http://a.example:{}", b.address().port());
    let a = Server::new(move |stream, number, asked| {
        use std::io::Write;
        let location = match (number, asked.line()) {
            (0, _) => "/second".to_owned(),
            _ => format!("http://b.example:{}/", back.rsplit(':').next().unwrap()),
        };
        let _ = stream.write_all(&to(&location));
    });
    let client = client_of_two(&a, &b);
    let request = client
        .get(&url(&format!("http://a.example:{}/first", a.address().port())))
        .bearer(&token())
        .secret_header("private-token", &token())
        .header("x-api-key", TOKEN)
        .header("accept", "text/plain");
    request.send().await.unwrap();
    for asked in a.asked() {
        assert_eq!(asked.header("authorization"), Some(&*format!("Bearer {TOKEN}")));
        assert_eq!(asked.header("private-token"), Some(TOKEN));
    }
    assert_eq!(a.lines(), ["GET /first", "GET /second"]);
    let asked = b.asked();
    assert!(!asked[0].head.contains(TOKEN), "{}", asked[0].head);
    assert_eq!(asked[0].header("accept"), Some("text/plain"), "what is no secret goes along");
}

#[tokio::test]
async fn a_token_stays_away_when_another_server_sends_the_request_back() {
    let a = Server::new(|stream, number, asked| {
        use std::io::Write;
        let port = asked.header("x-other").unwrap_or_default();
        let first = to(&format!("http://b.example:{port}/"));
        let _ = stream.write_all(&if number == 0 { first } else { answer("200 OK", &[], "") });
    });
    let port = a.address().port();
    let b = Server::giving(vec![to(&format!("http://a.example:{port}/chosen-by-b"))]);
    let client = client_of_two(&a, &b);
    let request = client.get(&url(&format!("http://a.example:{port}/")));
    let request = request.bearer(&token()).header("x-other", &b.address().port().to_string());
    request.send().await.unwrap();
    assert_eq!(a.lines(), ["GET /", "GET /chosen-by-b"]);
    assert!(!a.asked()[1].head.contains(TOKEN));
}

#[tokio::test]
async fn a_body_is_not_sent_on_to_another_server() {
    let b = Server::giving(vec![answer("200 OK", &[], "")]);
    let location = format!("location: http://b.example:{}/", b.address().port());
    let a = Server::giving(vec![answer("307 Temporary", &[&location], "")]);
    let client = client_of_two(&a, &b);
    let address = url(&format!("http://a.example:{}/", a.address().port()));
    let problem = client.post(&address).form(&[("token", TOKEN)]).send().await.unwrap_err();
    assert_eq!(problem, Problem::SentOn { host: "a.example".into(), why: Detour::Elsewhere });
    assert!(b.lines().is_empty());
}

#[tokio::test]
async fn a_token_is_in_no_error_debug_form_or_log() {
    let says = format!(r#"{{"message":"{TOKEN} is no good for ?key={TOKEN}"}}"#);
    let server = Server::giving(vec![answer("401 No", &["content-type: application/json"], says)]);
    let client = client();
    let request = client.get(&server.url("/?q=private-words")).bearer(&token());
    let shown = format!("{request:?}{client:?}");
    assert!(!shown.contains(TOKEN) && !shown.contains("private-words"), "{shown}");
    let problem = request.send().await.unwrap_err();
    let shown = format!("{problem:?}{problem}{}", problem.reason().in_english());
    assert!(shown.contains("is no good"), "{shown}");
    assert!(!shown.contains(TOKEN) && !shown.contains("private-words"), "{shown}");
    // A name and a password go out packed, and some servers repeat that.
    let packed = "YWRhOnQwazNuLTVlY2EzZQ==";
    let says = format!(r#"{{"message":"Bad: {packed}"}}"#);
    let server = Server::giving(vec![answer("401 No", &["content-type: application/json"], says)]);
    let problem = client.get(&server.url("/")).basic("ada", &token()).send().await.unwrap_err();
    assert_eq!(server.asked()[0].header("authorization"), Some(&*format!("Basic {packed}")));
    assert!(!format!("{problem:?}").contains(packed));
}

#[tokio::test]
async fn a_token_is_in_no_kept_answer_and_without_an_account_none_is_kept() {
    let folder = Folder::new();
    let kept = folder.path().join("answers");
    let store = Store::new(&kept, 1_000_000);
    let with = ["etag: \"1\"", &format!("set-cookie: id={TOKEN}")];
    let server = Server::giving(vec![answer("200 OK", &with, "soup")]);
    let builder = Client::builder("tests/1").store(store);
    let client = client_of(builder, named(&[]), true);
    let request = || client.get(&server.url("/")).bearer(&token());
    request().send().await.unwrap();
    assert!(!kept.exists(), "nobody said whose answer it is");
    request().account("ada").send().await.unwrap();
    let files: Vec<_> = fs::read_dir(&kept).unwrap().map(|entry| entry.unwrap().path()).collect();
    assert_eq!(files.len(), 1);
    let all = format!("{}{}", files[0].display(), fs::read_to_string(&files[0]).unwrap());
    assert!(all.contains("soup") && !all.contains(TOKEN), "{all}");
}

#[tokio::test]
async fn what_an_app_made_for_one_server_goes_to_no_other_whatever_it_is_called() {
    let b = Server::giving(vec![answer("200 OK", &[], "b")]);
    let port = b.address().port();
    let a = Server::giving(vec![to(&format!("http://b.example:{port}/"))]);
    let address = url(&format!("http://a.example:{}/", a.address().port()));
    let request = client_of_two(&a, &b).get(&address).header("x-team", TOKEN);
    request.header("accept-language", "de").send().await.unwrap();
    assert!(a.asked()[0].head.contains(TOKEN));
    let asked = b.asked();
    assert!(!asked[0].head.contains(TOKEN), "{}", asked[0].head);
    assert_eq!(asked[0].header("accept-language"), Some("de"));
}

#[tokio::test]
async fn a_server_that_was_led_to_names_no_page_that_the_token_is_sent_to() {
    let a = Server::new(|stream, number, asked| {
        use std::io::Write;
        let other = asked.header("accept").unwrap_or_default();
        let first = to(&format!("http://b.example:{other}/"));
        let _ = stream.write_all(&if number == 0 { first } else { answer("200 OK", &[], "") });
    });
    let port = a.address().port();
    let next = format!("link: <http://a.example:{port}/chosen-by-b>; rel=next");
    let b = Server::giving(vec![answer("200 OK", &[&next], "b")]);
    let request = client_of_two(&a, &b).get(&url(&format!("http://a.example:{port}/")));
    let request = request.bearer(&token()).header("accept", &b.address().port().to_string());
    let mut pages = request.pages(5);
    while pages.next().await.unwrap().is_some() {}
    assert_eq!(a.lines(), ["GET /", "GET /chosen-by-b"]);
    assert!(!a.asked()[1].head.contains(TOKEN));
}

#[tokio::test]
async fn what_a_request_carries_goes_to_no_page_on_another_server() {
    let b = Server::giving(vec![answer("200 OK", &[], "b")]);
    let next = format!("link: <http://b.example:{}/>; rel=next", b.address().port());
    let a = Server::giving(vec![answer("200 OK", &[&next], "a")]);
    let address = url(&format!("http://a.example:{}/", a.address().port()));
    let mut pages = client_of_two(&a, &b).post(&address).form(&[("q", TOKEN)]).pages(5);
    assert_eq!(pages.next().await.unwrap().unwrap().text().unwrap(), "a");
    let problem = pages.next().await.unwrap_err();
    assert_eq!(problem, Problem::SentOn { host: "a.example".into(), why: Detour::Elsewhere });
    assert!(b.lines().is_empty());
}

#[tokio::test]
async fn a_secret_in_an_address_counts_as_one_in_a_header() {
    let folder = Folder::new();
    let kept = folder.path().join("answers");
    let says = format!("{TOKEN} is no good");
    let server = Server::giving(vec![
        answer("200 OK", &["etag: \"1\""], "soup"),
        answer("401 No", &["content-type: text/plain"], says),
    ]);
    let builder = Client::builder("tests/1").store(Store::new(&kept, 1_000_000));
    let client = client_of(builder, named(&[]), true);
    let get = || client.get(&server.url(&format!("/?private_token={TOKEN}"))).send();
    get().await.unwrap();
    assert!(!kept.exists(), "nobody said whose answer it is");
    let problem = get().await.unwrap_err();
    assert!(!format!("{problem:?}{problem}").contains(TOKEN), "{problem:?}");
}

#[tokio::test]
async fn an_answer_that_repeats_the_token_is_not_kept() {
    let folder = Folder::new();
    let kept = folder.path().join("answers");
    let server = Server::giving(vec![
        answer("200 OK", &["etag: \"1\""], format!("you sent {TOKEN}")),
        answer("200 OK", &["etag: \"2\"", &format!("x-you-sent: {TOKEN}")], "soup"),
    ]);
    let builder = Client::builder("tests/1").store(Store::new(&kept, 1_000_000));
    let client = client_of(builder, named(&[]), true);
    for _ in 0..2 {
        client.get(&server.url("/")).bearer(&token()).account("ada").send().await.unwrap();
    }
    assert!(!kept.exists() || fs::read_dir(&kept).unwrap().next().is_none());
}

/// What the crates below say while they work, for who listens.
struct Heard(Mutex<String>);

impl log::Log for Heard {
    fn enabled(&self, _about: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let mut all = self.0.lock().unwrap();
        all.push_str(&format!("{}: {}\n", record.target(), record.args()));
    }

    fn flush(&self) {}
}

#[tokio::test]
async fn no_crate_below_writes_a_token_to_the_log() {
    static HEARD: Heard = Heard(Mutex::new(String::new()));
    log::set_logger(&HEARD).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    // One that no other test says.
    let secret = "l0gg3d-5eca3e";
    let server = Server::giving(vec![
        answer("302 Found", &[&format!("location: /?token={secret}")], ""),
        answer("200 OK", &[&format!("set-cookie: id={secret}")], secret),
        b"HTTP/1.1 l0gg3d-5eca3e\r\n\r\n".to_vec(),
    ]);
    let client = client();
    for _ in 0..2 {
        let request = client.post(&server.url(&format!("/?token={secret}")));
        let request = request.basic("ada", &Secret::new(secret)).form(&[("password", secret)]);
        let _ = request.secret_header("x-api-key", &Secret::new(secret)).send().await;
    }
    log::set_max_level(log::LevelFilter::Off);
    let heard = HEARD.0.lock().unwrap();
    assert!(heard.contains("127.0.0.1"), "the crates below say nothing: {heard}");
    assert!(!heard.contains(secret), "{heard}");
}
