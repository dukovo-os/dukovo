// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Recorded answers, and the recording of a server of the test's own.

use std::fs;
use std::panic::AssertUnwindSafe;
use std::time::Duration;

use dukui::{Secret, Url};

use super::server::{Server, answer, named};
use crate::recorded::{Exchange, Recorded, Recorder};
use crate::scratch::Folder;
use crate::web::Web;
use crate::{Client, Limits, Problem};

const ADDRESS: &str = "https://a.example/things";

fn url() -> Url {
    Url::parse(ADDRESS).unwrap()
}

fn host() -> String {
    "a.example".to_owned()
}

#[tokio::test]
async fn answers_are_played_from_a_file_in_their_order() {
    let folder = Folder::new();
    let file = folder.path().join("things.toml");
    fs::write(
        &file,
        r#"
        [[exchange]]
        method = "GET"
        address = "https://a.example/things"
        [exchange.answer]
        status = 200
        headers = { etag = '"1"' }
        body = "first"

        [[exchange]]
        method = "GET"
        address = "https://a.example/things"
        [exchange.asked]
        accept = "image/png"
        [exchange.answer]
        status = 200
        body-base64 = "/9j/"

        [[exchange]]
        method = "GET"
        address = "https://a.example/things"
        [exchange.answer]
        status = 200
        body = "second"
        "#,
    )
    .unwrap();
    let server = Recorded::read(&file).unwrap();
    let client = server.client(Client::builder("tests/1"));
    let get = || client.get(&url()).send();
    assert_eq!(get().await.unwrap().text().unwrap(), "first");
    let picture = client.get(&url()).header("accept", "image/png").send().await.unwrap();
    assert_eq!(picture.bytes(), [0xff, 0xd8, 0xff]);
    assert_eq!(server.not_asked(), ["GET https://a.example/things"]);
    for _ in 0..3 {
        assert_eq!(get().await.unwrap().text().unwrap(), "second");
    }
    assert!(server.not_asked().is_empty());
    assert_eq!(server.asked().len(), 5);
}

#[tokio::test]
async fn a_recorded_server_can_be_slow_break_off_be_busy_and_be_gone() {
    let limits = Limits { quiet: Duration::from_secs(20), ..Limits::default() };
    let answered = async |exchange: Exchange| {
        let server = Recorded::new().answer(exchange);
        server.client(Client::builder("tests/1").limits(limits)).post(&url()).send().await
    };
    let post = || Exchange::post(ADDRESS);
    assert!(answered(post().slow(Duration::from_secs(20))).await.is_ok());
    let slow = answered(post().slow(Duration::from_secs(21))).await;
    assert_eq!(slow.unwrap_err(), Problem::TooSlow { host: host() });
    let broken = answered(post().body("soup").breaking_off_after(2)).await;
    assert_eq!(broken.unwrap_err(), Problem::BrokenOff { host: host() });
    let busy = answered(post().status(429)).await;
    assert_eq!(busy.unwrap_err(), Problem::Busy { host: host(), until: None });
    assert_eq!(answered(post().without_network()).await.unwrap_err(), Problem::NoNetwork);
}

#[test]
fn a_request_without_an_answer_fails_the_test_and_says_which() {
    let server = Recorded::new().answer(Exchange::get(ADDRESS).asked_with("accept", "a/b"));
    let client = server.client(Client::builder("tests/1"));
    let said = |panic: Box<dyn std::any::Any + Send>| panic.downcast_ref::<String>().cloned();
    let asked = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(client.delete(&url()).send())
    }));
    let why = said(asked.unwrap_err()).unwrap();
    assert!(why.contains("no answer is recorded for DELETE https://a.example/things"), "{why}");
    assert!(why.contains("GET https://a.example/things, with accept: a/b"), "{why}");
    // Also where the app takes the panic for an error of its own.
    let dropped = std::panic::catch_unwind(AssertUnwindSafe(|| drop(server)));
    let why = said(dropped.unwrap_err()).unwrap();
    assert!(why.contains("DELETE https://a.example/things"), "{why}");
}

#[test]
fn a_file_with_a_word_that_means_nothing_is_refused() {
    let folder = Folder::new();
    let file = folder.path().join("things.toml");
    let begin = "[[exchange]]\nmethod = \"GET\"\naddress = \"https://a.example/\"\n";
    for wrong in [
        "[exchange.answer]\nstatus = 200\nbodi = \"\"\n",
        "",
        "[exchange.answer]\nstatus = 200\nbody-base64 = \"?\"\n",
    ] {
        fs::write(&file, format!("{begin}{wrong}")).unwrap();
        assert!(Recorded::read(&file).is_err(), "{wrong}");
    }
}

#[tokio::test]
async fn what_is_recorded_from_a_server_plays_and_tells_nothing_of_who_recorded_it() {
    let folder = Folder::new();
    let file = folder.path().join("things.toml");
    let json = "content-type: application/json";
    let server = Server::new(move |stream, number, _| {
        use std::io::Write;
        let headers = [json, "set-cookie: id=c00kie", "etag: \"1\"", "x-user: ada-l"];
        let answer = match number {
            0 => answer("200 OK", &headers, r#"{"login":"ada-l","access_token":"n3w-t0ken"}"#),
            1 => answer("200 OK", &[json], r#"[{"name":"soup","text":"t0k3n-5eca3e of ada-l"}]"#),
            _ => answer("404 No", &["content-type: text/plain"], "ada-l has none"),
        };
        let _ = stream.write_all(&answer);
    });
    let recorder = Recorder::new();
    let builder = Client::builder("tests/1");
    let web = Web::for_tests(Limits::default(), named(&[]));
    let client = recorder.over(builder, web);
    let token = Secret::new("t0k3n-5eca3e");
    let me = server.url("/me?session=abc");
    client.post(&me).bearer(&token).form(&[("password", "pa55")]).send().await.unwrap();
    let soups = server.url("/of/ada-l/soups");
    client.get(&soups).bearer(&token).send().await.unwrap();
    client.get(&server.url("/of/ada-l/bread")).bearer(&token).send().await.unwrap_err();
    recorder.save(&file).unwrap();

    let text = fs::read_to_string(&file).unwrap();
    for secret in ["t0k3n", "5eca3e", "c00kie", "n3w-t0ken", "pa55", "ada-l", "abc", "authoriz"] {
        assert!(!text.contains(secret), "{secret} is in {text}");
    }
    let played = Recorded::read(&file).unwrap();
    let client = played.client(Client::builder("tests/1"));
    let soups = Url::parse(&soups.as_str().replace("ada-l", "account-1")).unwrap();
    let answer = client.get(&soups).send().await.unwrap();
    assert_eq!(answer.text().unwrap(), r#"[{"name":"soup","text":"hidden of account-1"}]"#);
    let me = server.url("/me?session=hidden");
    assert_eq!(client.post(&me).send().await.unwrap().header("etag"), Some("\"1\""));
    let bread = server.url("/of/account-1/bread");
    let problem = client.get(&bread).send().await.unwrap_err();
    let Problem::Refused { status: 404, says: Some(says), .. } = problem else {
        panic!("{problem:?}")
    };
    assert_eq!(says, "account-1 has none");
}

#[tokio::test]
async fn a_sign_in_that_was_recorded_plays_and_gives_nobody_a_token() {
    let folder = Folder::new();
    let file = folder.path().join("sign-in.toml");
    let json = "content-type: application/json";
    let server = Server::giving(vec![
        answer(
            "200 OK",
            &[json],
            r#"{"device_code":"d3v1ce-5eca3e","user_code":"WDJB-MJHT","interval":1,
                "verification_uri":"https://a.example/enter","expires_in":900}"#,
        ),
        answer(
            "200 OK",
            &[json, "x-trace: d3v1ce-5eca3e"],
            r#"{"access_token":"acc3ss-5eca3e","refresh_token":"r3fresh-5eca3e",
                "token_type":"bearer","expires_in":28800,"trace":"d3v1ce-5eca3e"}"#,
        ),
        answer("200 OK", &[json], r#"{"you":"acc3ss-5eca3e","packed":"YWNjM3NzLTVlY2EzZQ=="}"#),
    ]);
    let signing_in = crate::CodeSignIn::new("a", &server.url("/c"), &server.url("/t"));
    let me = server.url("/me");
    let signed_in = async |client: &Client| {
        let code = signing_in.start(client).await.unwrap();
        let tokens = signing_in.wait(client, &code).await.unwrap();
        client.get(&me).bearer(tokens.access()).send().await.unwrap();
        tokens
    };
    let recorder = Recorder::new();
    let web = Web::for_tests(Limits::default(), named(&[]));
    signed_in(&recorder.over(Client::builder("tests/1"), web)).await;
    recorder.save(&file).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    for secret in ["5eca3e", "WDJB", "YWNjM3Nz"] {
        assert!(!text.contains(secret), "{secret} is in {text}");
    }
    let played = Recorded::read(&file).unwrap();
    let tokens = signed_in(&played.client(Client::builder("tests/1"))).await;
    assert_eq!(tokens.access(), &Secret::new("hidden"));
}
