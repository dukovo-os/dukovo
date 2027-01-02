// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a recording keeps of secrets and names, which is nothing.

use super::*;

const TOKEN_SENT: &str = "s3nt-5eca3e\"/é";

fn cleaned(exchange: Exchange, secrets: &[&str], hidden: &[&str]) -> io::Result<String> {
    let secrets: Vec<Secret> = secrets.iter().map(|&secret| Secret::new(secret)).collect();
    text_of(vec![exchange], &secrets, &hidden.iter().map(|&name| name.to_owned()).collect())
}

/// `text` as it would be in a file.
fn text_by_itself(text: &str) -> String {
    Cleaner::new(Found::default()).text(text, DEEP)
}

#[test]
fn accounts_get_other_names_everywhere_and_the_same_ones() {
    let exchange = Exchange::get("https://api.example/repos/ada-l/soup?author=Ada-L")
        .header("link", "<https://api.example/repos/ada-l/soup?page=2>; rel=next")
        .json(
            r#"{"name":"soup","owner":{"login":"ada-l","name":"Ada Lovelace",
                "email":"ada@lovelace.example"},"text":"By @ada-l and Ada Lovelace, harbor-crew",
                "url":"https://a.example/ada-l","maiden":"ada-lot"}"#,
        );
    let text = cleaned(exchange, &[], &["Harbor-Crew"]).unwrap();
    for name in ["ada-l/", "ada-l\"", "Ada", "Lovelace", "lovelace", "harbor", "Harbor"] {
        assert!(!text.contains(name), "{name} is in {text}");
    }
    assert!(text.contains("\"name\":\"soup\""), "what is no account keeps its name: {text}");
    assert!(text.contains("ada-lot"), "a part of a word is none: {text}");
    let other = text.split("repos/").nth(1).unwrap().split('/').next().unwrap();
    assert!(other.starts_with("account-"));
    assert!(text.contains(&format!("https://a.example/{other}")), "{text}");
    assert!(text.contains("@example.org"));
}

#[test]
fn secrets_are_hidden_by_their_name_their_look_and_where_they_were_sent() {
    let exchange = Exchange::get("https://api.example/a?access_token=5eca3e&page=2&code=77")
        .header("location", "https://b.example/c?X-Amz-Signature=beef&v=1")
        .json(
            r#"{"access_token":"s3cret","expires_in":7,"device_code":"dev1ce","user_code":"AB-CD",
                "tokens":["s3cret"],"note":"uses ghp_abcdefghijklmnop and s1gned-with"}"#,
        );
    let text = cleaned(exchange, &["s1gned-with"], &[]).unwrap();
    for secret in ["5eca3e", "s3cret", "77", "beef", "ghp_", "s1gned", "AB-CD"] {
        assert!(!text.contains(secret), "{secret} is in {text}");
    }
    assert!(text.contains("page=2") && text.contains("expires_in\":7"), "{text}");
}

#[test]
fn a_secret_in_an_address_is_hidden_wherever_the_address_stands() {
    for (text, clean) in [
        ("/in?token=ab%2Fc?d&page=2", "/in?token=hidden&page=2"),
        ("<?page=2&access%5Ftoken=abc>; rel=next", "<?page=2&access%5Ftoken=hidden>; rel=next"),
        ("/back#access_token=abc&state=on", "/back#access_token=hidden&state=on"),
        ("access_token=abc&scope=read", "access_token=hidden&scope=read"),
        (
            "see https://a.example/raw?token=abc \"now\"",
            "see https://a.example/raw?token=hidden \"now\"",
        ),
        ("https://a.example/tokens?page=2", "https://a.example/tokens?page=2"),
        ("/in?next=/x?token=abc&page=2", "/in?next=/x?token=hidden&page=2"),
        ("/in?next=%2Fx%3Fpage%3D2%26token%3Dabc", "/in?next=hidden"),
        ("/in?next=%2Fx%3Fpage%3D2", "/in?next=%2Fx%3Fpage%3D2"),
        ("a == b = é", "a == b = é"),
    ] {
        assert_eq!(text_by_itself(text), clean);
    }
    let exchange = Exchange::get("https://api.example/a")
        .header("location", "/in?token=5eca3e")
        .header("link", "<?page=2&session=5eca3e>; rel=next")
        .json(r#"{"raw":"https://a.example/raw?token=5eca3e","text":"a\nkey?token=5eca3e\nb"}"#);
    let text = cleaned(exchange, &[], &[]).unwrap();
    assert!(!text.contains("5eca3e") && text.contains("page=2"), "{text}");
}

#[test]
fn nothing_is_saved_while_a_name_would_be_in_it() {
    // `account` is what every other name begins with.
    let exchange = Exchange::get("https://api.example/a").json(r#"{"login":"account"}"#);
    let error = cleaned(exchange, &[], &[]).unwrap_err().to_string();
    assert!(error.contains("\"account\""), "{error}");
}

/// What a server may make of a secret, each as JSON and as text.
fn written_by_servers(secret: &str) -> Vec<String> {
    let in_json = Value::from(secret).to_string();
    let units = secret.encode_utf16().map(|unit| format!("\\u{unit:04x}"));
    let escaped = units.collect::<Vec<_>>().concat();
    let in_address: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
    let nested = format!(r#"{{"text":{in_json}}}"#);
    let twice = Value::from(&*nested).to_string();
    let mut all = vec![
        format!(r#"{{"text":"{escaped}"}}"#),
        format!(r#"{{"{escaped}":1}}"#),
        format!(r#"{{"text":{twice}}}"#),
        // In the middle of a text that is no JSON itself.
        format!("it sent {nested}, which is wrong"),
        format!("it sent {twice}, which is wrong"),
        format!("see https://a.example/in?next={in_address}&page=2"),
        format!("see https://a.example/{in_address}/2"),
        format!(r#"{{"url":"https://a.example/in?next={in_address}"}}"#),
        nested,
    ];
    for before in ["", "a", "ab", "abc: "] {
        let packed = STANDARD.encode(format!("{before}{secret} and more"));
        all.push(format!("it was {packed}."));
        all.push(format!(r#"{{"content":"{}\n{}\n"}}"#, &packed[..12], &packed[12..]));
        all.push(format!("it was {}", packed.replace('+', "-").replace('/', "_")));
    }
    all
}

#[test]
fn a_secret_that_was_sent_is_hidden_however_the_server_writes_it() {
    for body in written_by_servers(TOKEN_SENT) {
        let exchange = Exchange::get("https://a.example/").body(&body);
        let text = cleaned(exchange, &[TOKEN_SENT], &[]).unwrap();
        for part in ["s3nt", "5eca3e", "czNudC", "NudC01ZWNh", "zbnQtNWVj", "\\u0073"] {
            assert!(!text.contains(part), "{part} of {body} is in {text}");
        }
    }
}

#[test]
fn a_secret_that_a_server_gave_is_hidden_in_all_its_answers() {
    let first = Exchange::post("https://a.example/token").json(
        r#"{"access_token":"acc3ss-of-ada","token_type":"bearer","keys":{"secret":["d33per-one"]}}"#,
    );
    let second = Exchange::get("https://a.example/me").header("etag", "\"acc3ss-of-ada\"");
    let second = second.body("you are acc3ss-of-ada with d33per-one");
    let text = text_of(vec![first, second], &[], &BTreeSet::new()).unwrap();
    assert!(!text.contains("acc3ss") && !text.contains("d33per"), "{text}");
    assert!(text.contains(r#""token_type":"bearer""#), "an app reads what kind it is: {text}");
}

#[test]
fn what_has_the_look_of_a_secret_is_hidden_though_nothing_names_it() {
    let chance = "8Kd72hVbQz0pLmN4xTyR";
    for (text, clean) in [
        ("https://ada:pw@a.example/x.git", "https://hidden@a.example/x.git"),
        ("https://x-access@a.example:80/", "https://hidden@a.example:80/"),
        ("git@a.example:soup.git", "git@a.example:soup.git"),
        ("x-access-token.ghp_abcdefghijklmnop now", "hidden now"),
        ("password: hunter2\nport: 80", "password: hidden\nport: 80"),
        ("DB_PASSWORD = \"a b\"", "DB_PASSWORD = hidden"),
        ("password:", "password:"),
        ("see: a token of thanks", "see: a token of thanks"),
        ("https://a.example/hooks/8Kd72hVbQz0pLmN4xTyR", "https://a.example/hooks/hidden"),
        // Neither the digest of a commit nor text in base64 is drawn by chance.
        ("0123456789abcdef0123456789abcdef01234567", "0123456789abcdef0123456789abcdef01234567"),
        ("MDEwOlJlcG9zaXRvcnkxMjk2MjY5", "MDEwOlJlcG9zaXRvcnkxMjk2MjY5"),
        ("YmFybGV5IHNvdXAgYW5kIGJyZWFkIGZvciAy", "YmFybGV5IHNvdXAgYW5kIGJyZWFkIGZvciAy"),
    ] {
        assert_eq!(text_by_itself(text), clean);
    }
    // Two of them are still told apart.
    let other = chance.replace('8', "9");
    let exchange = Exchange::get("https://a.example/")
        .json(&format!(r#"[{{"id":"{chance}"}},{{"id":"{other}"}},{{"id":"{chance}"}}]"#));
    let text = cleaned(exchange, &[], &[]).unwrap();
    assert!(text.contains(r#"[{"id":"hidden-1"},{"id":"hidden-2"},{"id":"hidden-1"}]"#), "{text}");
}

#[test]
fn an_address_for_mail_is_a_name_wherever_it_stands() {
    let exchange = Exchange::get("https://a.example/")
        .json(r#"{"message":"Soup\n\nSigned-off-by: Ada <ada@lovelace.example>","author_email":"a@b.example","author_name":"Ada"}"#);
    let text = cleaned(exchange, &[], &[]).unwrap();
    assert!(!text.contains("lovelace") && !text.contains("Ada") && !text.contains("a@b"), "{text}");
    assert!(text.contains("Signed-off-by: account-"), "{text}");
}

#[test]
fn names_in_a_packed_file_are_replaced_and_it_still_unpacks() {
    let content = STANDARD.encode("By ada-l, for two");
    let json = format!(r#"{{"login":"ada-l","content":"{}\n{}"}}"#, &content[..8], &content[8..]);
    let text = cleaned(Exchange::get("https://a.example/").json(&json), &[], &[]).unwrap();
    assert!(text.contains(&STANDARD.encode("By account-1, for two")), "{text}");
}

#[test]
fn an_answer_that_cannot_be_looked_through_is_refused() {
    let get = || Exchange::get("https://a.example/x");
    let deep = format!("{}\"5eca3e\"{}", "[".repeat(500), "]".repeat(500));
    for (exchange, why) in [
        (get().json(r#"{"token":"5eca3e""#), "JSON"),
        (get().json(&deep), "JSON"),
        (get().body("<input name='csrf-token' value='5eca3e'>"), "csrf-token"),
        (get().header("content-type", "text/html").body("Your session: 5eca3e"), "session"),
        (get().body("-----BEGIN PRIVATE KEY-----\n5eca3e"), "private key"),
    ] {
        let error = cleaned(exchange, &[], &[]).unwrap_err().to_string();
        assert!(error.contains(why) && error.contains("GET https://a.example/x"), "{error}");
        assert!(!error.contains("5eca3e"), "{error}");
    }
    for exchange in [
        get().header("content-type", "application/json"),
        get().json("{\"a\":1}\n{\"a\":2}\n"),
        get().body("<p>Soup</p>"),
    ] {
        assert!(cleaned(exchange, &[], &[]).is_ok());
    }
}
