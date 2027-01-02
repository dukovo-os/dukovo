// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signing in with a code, and the renewal of tokens.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use dukui::{Reason, Secret, Url};

use super::server::{Server, answer, patient};
use crate::recorded::{Exchange, Recorded};
use crate::{Client, CodeSignIn, CodeToEnter, Problem, SignInProblem, SignedIn, Tokens};

const CODES: &str = "https://a.example/device";
const TOKENS: &str = "https://a.example/token";
const PENDING: &str = r#"{"error":"authorization_pending"}"#;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn server() -> CodeSignIn {
    CodeSignIn::new("recipes-app", &url(CODES), &url(TOKENS)).rights(&["read", "profile"])
}

fn code() -> Exchange {
    Exchange::post(CODES).json(
        r#"{"device_code":"d3v1ce","user_code":"WDJB-MJHT",
            "verification_uri":"https://a.example/enter","expires_in":900,"interval":5}"#,
    )
}

fn token(json: &str) -> Exchange {
    Exchange::post(TOKENS).asked_with("accept", "application/json").json(json)
}

const GOOD: &str = r#"{"access_token":"acc3ss","token_type":"bearer","refresh_token":"r3fresh",
                       "scope":"read,profile","expires_in":28800}"#;

/// What comes of a sign-in to which a server gives `answers`, and how many
/// seconds it took.
async fn signed_in(answers: Vec<Exchange>) -> (Result<Tokens, SignInProblem>, u64) {
    let recorded = answers.into_iter().fold(Recorded::new().answer(code()), Recorded::answer);
    let client = recorded.client(Client::builder("tests/1"));
    let code = server().start(&client).await.unwrap();
    let began = client.shared.clock.now();
    let tokens = server().wait(&client, &code).await;
    (tokens, client.shared.clock.now().duration_since(began).unwrap().as_secs())
}

async fn started(json: &str) -> Result<CodeToEnter, SignInProblem> {
    let recorded = Recorded::new().answer(Exchange::post(CODES).json(json));
    server().start(&recorded.client(Client::builder("tests/1"))).await
}

#[tokio::test]
async fn a_code_says_what_to_enter_where_and_for_how_long() {
    let recorded = Recorded::new().answer(code());
    let client = recorded.client(Client::builder("tests/1"));
    let code = server().start(&client).await.unwrap();
    assert_eq!(code.code(), "WDJB-MJHT");
    assert_eq!(code.address().as_str(), "https://a.example/enter");
    let left = code.ends().duration_since(client.shared.clock.now()).unwrap();
    assert!(left > Duration::from_secs(890) && left <= Duration::from_mins(15));
    let shown = format!("{code:?}");
    assert!(!shown.contains("d3v1ce") && !shown.contains("WDJB"), "{shown}");
}

#[tokio::test]
async fn a_code_that_leads_to_no_page_or_cannot_be_typed_is_none() {
    let with = |code: &str, page: &str| {
        format!(
            r#"{{"device_code":"d","user_code":"{code}","verification_uri":"{page}","expires_in":9}}"#
        )
    };
    for json in [
        with("AB", "file:///etc/passwd"),
        with("AB", "javascript:alert(1)"),
        with("AB", "http://a.example/"),
        with("AB", "https://ada:b@a.example/"),
        with("AB", &format!("https://a.example/{}", "a".repeat(200))),
        with("", "https://a.example/"),
        with("A\u{202e}B", "https://a.example/"),
        with(&"A".repeat(33), "https://a.example/"),
        "{}".into(),
        "soup".into(),
    ] {
        let problem = started(&json).await.unwrap_err();
        assert_eq!(problem, SignInProblem::Unclear { says: None }, "{json}");
    }
    let refused = r#"{"error":"unauthorized_client","error_description":"This app is unknown"}"#;
    let says = Some("This app is unknown".to_owned());
    assert_eq!(started(refused).await.unwrap_err(), SignInProblem::Unclear { says });
    let long = with("AB", "https://a.example/").replace(":9}", ":99999999}");
    let left = started(&long).await.unwrap().ends().elapsed().unwrap_err().duration();
    assert!(left <= Duration::from_hours(1));
}

#[tokio::test]
async fn the_server_is_asked_by_its_own_interval_until_the_code_is_entered() {
    let (tokens, took) = signed_in(vec![token(PENDING), token(PENDING), token(GOOD)]).await;
    let tokens = tokens.unwrap();
    assert_eq!(took, 15);
    assert_eq!(tokens.access(), &Secret::new("acc3ss"));
    assert_eq!(tokens.rights(), ["read", "profile"]);
    assert!(tokens.ends().is_some());
    assert!(!format!("{tokens:?}").contains("acc3ss"));
}

#[tokio::test]
async fn a_server_that_is_asked_too_often_is_asked_five_seconds_later_each_time() {
    let slow = r#"{"error":"slow_down"}"#;
    let (tokens, took) =
        signed_in(vec![token(slow), token(slow).status(400), token(PENDING), token(GOOD)]).await;
    assert!(tokens.is_ok());
    assert_eq!(took, 5 + 10 + 15 + 15);
    let named = r#"{"error":"slow_down","interval":30}"#;
    assert_eq!(signed_in(vec![token(named), token(GOOD)]).await.1, 5 + 30);
}

#[tokio::test]
async fn waiting_ends_when_it_is_refused_or_runs_out() {
    let (tokens, took) = signed_in(vec![token(r#"{"error":"access_denied"}"#).status(400)]).await;
    assert_eq!((tokens.unwrap_err(), took), (SignInProblem::Refused, 5));
    let (tokens, _) = signed_in(vec![token(r#"{"error":"expired_token"}"#).status(400)]).await;
    assert_eq!(tokens.unwrap_err(), SignInProblem::RanOut);
    // The server never says so itself.
    let (tokens, took) = signed_in(vec![token(PENDING)]).await;
    assert_eq!((tokens.unwrap_err(), took), (SignInProblem::RanOut, 899));
    let (tokens, _) = signed_in(vec![token(r#"{"access_token":"a","token_type":"mac"}"#)]).await;
    assert_eq!(tokens.unwrap_err(), SignInProblem::Unclear { says: None });
}

#[tokio::test]
async fn a_server_that_cannot_be_reached_for_a_while_ends_nothing() {
    let gone = || Exchange::post(TOKENS).without_network();
    let busy = Exchange::post(TOKENS).status(503);
    let (tokens, took) = signed_in(vec![gone(), gone(), busy, token(GOOD)]).await;
    assert!(tokens.is_ok());
    assert_eq!(took, 5 + 10 + 20 + 40);
}

#[tokio::test]
async fn a_token_s_server_is_never_left_for_another() {
    let onward = Exchange::post(TOKENS).status(307).header("location", "/other");
    let (tokens, _) = signed_in(vec![onward]).await;
    assert!(matches!(tokens, Err(SignInProblem::Web(Problem::SentOn { .. }))), "{tokens:?}");
}

#[tokio::test]
async fn waiting_stops_when_its_task_does() {
    let server_ = Server::giving(vec![answer("200 OK", &[], PENDING)]);
    let signing_in = CodeSignIn::new("a", &server_.url("/c"), &server_.url("/t"));
    let client = patient();
    let recorded = Recorded::new().answer(code());
    let code = server().start(&recorded.client(Client::builder("tests/1"))).await.unwrap();
    let waiting = tokio::spawn(async move { signing_in.wait(&client, &code).await });
    waiting.abort();
    assert!(waiting.await.unwrap_err().is_cancelled());
    thread::sleep(Duration::from_millis(50));
    assert!(server_.lines().is_empty());
}

#[test]
fn tokens_come_back_from_the_keyring_as_they_were() {
    let given = Tokens::given(Secret::new("acc3ss"));
    assert_eq!(Tokens::from_secret(&given.to_secret()), Some(given));
    assert_eq!(Tokens::from_secret(&Secret::new("soup")), None);
}

/// Somebody who signed in, and the tokens that were stored since.
async fn someone(answers: Vec<Exchange>) -> (Recorded, Client, SignedIn, Arc<Mutex<Vec<Tokens>>>) {
    let recorded = Recorded::new().answer(code()).answer(token(GOOD));
    let recorded = answers.into_iter().fold(recorded, Recorded::answer);
    let client = recorded.client(Client::builder("tests/1"));
    let code = server().start(&client).await.unwrap();
    let tokens = server().wait(&client, &code).await.unwrap();
    assert_eq!(Tokens::from_secret(&tokens.to_secret()).unwrap().rights(), tokens.rights());
    let stored = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&stored);
    let signed_in = SignedIn::new(server(), &client, tokens, move |tokens: &Tokens| {
        kept.lock().unwrap().push(tokens.clone());
    });
    (recorded, client, signed_in, stored)
}

const NEXT: &str = r#"{"access_token":"n3xt","token_type":"Bearer","expires_in":28800}"#;

#[tokio::test]
async fn tokens_are_renewed_before_they_end_and_stored_before_they_are_used() {
    let (recorded, client, signed_in, stored) = someone(vec![token(NEXT)]).await;
    assert_eq!(signed_in.token().await.unwrap(), Secret::new("acc3ss"));
    client.shared.clock.sleep(Duration::from_mins(8 * 60 - 5)).await;
    let asked = recorded.asked().len();
    let (a, b, c) = tokio::join!(signed_in.token(), signed_in.token(), signed_in.token());
    for token in [a, b, c] {
        assert_eq!(token.unwrap(), Secret::new("n3xt"));
    }
    assert_eq!(recorded.asked().len(), asked + 1, "one renewal for all");
    let stored = stored.lock().unwrap();
    assert_eq!(stored.len(), 1);
    // The server named neither other rights nor another refresh token.
    assert_eq!(stored[0].rights(), ["read", "profile"]);
    assert!(stored[0].to_secret().expose_secret().contains("r3fresh"));
}

#[tokio::test]
async fn a_sign_in_that_is_over_is_told_from_a_server_that_is_away() {
    let gone = Exchange::post(TOKENS).without_network();
    let over = token(r#"{"error":"invalid_grant"}"#).status(400);
    let (_recorded, client, signed_in, stored) = someone(vec![gone.clone(), gone, over]).await;
    client.shared.clock.sleep(Duration::from_mins(8 * 60 - 5)).await;
    let token = signed_in.token().await;
    assert_eq!(token.unwrap(), Secret::new("acc3ss"), "it still is good");
    client.shared.clock.sleep(Duration::from_mins(5)).await;
    assert_eq!(signed_in.token().await.unwrap_err(), SignInProblem::Web(Problem::NoNetwork));
    let over = signed_in.token().await.unwrap_err();
    assert_eq!(over, SignInProblem::Over);
    assert_eq!(over.reason().in_english(), "The sign-in is no longer valid. Sign in again.");
    assert!(stored.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_goes_on_when_the_one_who_wanted_it_gives_up() {
    let at = Server::new(|stream, _, _| {
        thread::sleep(Duration::from_millis(200));
        let _ = stream.write_all(&answer("200 OK", &[], NEXT));
    });
    let signing_in = CodeSignIn::new("a", &at.url("/c"), &at.url("/t"));
    // They end at once, and are renewed for the first who asks.
    let ended = r#"{"access":"old","refresh":"r3fresh","rights":[],"ends":1,"renew_from":1}"#;
    let tokens = Tokens::from_secret(&Secret::new(ended)).unwrap();
    let stored = Arc::new(Mutex::new(0));
    let count = Arc::clone(&stored);
    let signed_in = SignedIn::new(signing_in, &patient(), tokens, move |_: &Tokens| {
        *count.lock().unwrap() += 1;
    });
    let given_up = tokio::time::timeout(Duration::from_millis(50), signed_in.token()).await;
    assert!(given_up.is_err());
    assert_eq!(signed_in.token().await.unwrap(), Secret::new("n3xt"));
    assert_eq!((*stored.lock().unwrap(), at.lines().len()), (1, 1));
    assert!(String::from_utf8_lossy(&at.asked()[0].body).contains("refresh_token=r3fresh"));
}

#[tokio::test]
async fn a_server_that_cannot_renew_is_left_alone_while_the_token_is_good() {
    let broken = Exchange::post(TOKENS).status(502).body("<h1>Bad gateway</h1>");
    let other = token(r#"{"error":"temporarily_unavailable"}"#).status(400);
    let empty = NEXT.replace('}', r#","refresh_token":""}"#);
    let (recorded, client, signed_in, stored) = someone(vec![broken, other, token(&empty)]).await;
    client.shared.clock.sleep(Duration::from_mins(8 * 60 - 4)).await;
    let asked = recorded.asked().len();
    for more in [1, 2] {
        for _ in 0..3 {
            assert_eq!(signed_in.token().await.unwrap(), Secret::new("acc3ss"), "it still is good");
        }
        assert_eq!(recorded.asked().len(), asked + more);
        client.shared.clock.sleep(Duration::from_secs(30)).await;
    }
    assert_eq!(signed_in.token().await.unwrap(), Secret::new("n3xt"));
    let stored = stored.lock().unwrap();
    assert!(stored[0].to_secret().expose_secret().contains("r3fresh"), "an empty one is none");
}
