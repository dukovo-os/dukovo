// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::time::Duration;

use super::*;
use crate::scratch::Folder;

fn with_tag(more: &[(&'static str, &str)]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("etag", HeaderValue::from_static("\"1\""));
    for (name, value) in more {
        headers.append(*name, HeaderValue::from_str(value).unwrap());
    }
    headers
}

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_718_400 + seconds)
}

/// All that the files of the store hold, and their names.
fn everything(folder: &Path) -> String {
    let mut all = String::new();
    for (path, _) in files(folder).unwrap() {
        all.push_str(&path.display().to_string());
        all.push_str(&String::from_utf8_lossy(&fs::read(path).unwrap()));
    }
    all
}

#[tokio::test]
async fn an_answer_comes_back_with_its_headers_and_when_it_was_checked() {
    let folder = Folder::new();
    let store = Store::new(folder.path().join("answers"), 1_000_000);
    let key = store.key(Some("ada"), "https://a.example/", &HeaderMap::new());
    assert!(store.read(&key).await.is_none());
    let headers = with_tag(&[("link", "<?page=2>; rel=next"), ("link", "<?page=9>; rel=last")]);
    store.write(&key, &headers, "soup".into(), at(0)).await;
    let kept = store.read(&key).await.unwrap();
    assert_eq!((&kept.body[..], kept.checked), (&b"soup"[..], at(0)));
    assert_eq!(kept.headers, headers);
    store.still_holds(&key, at(60)).await;
    assert_eq!(store.read(&key).await.unwrap().checked, at(60));
    assert_eq!(conditions(&kept.headers)[0].0, "if-none-match");
}

#[tokio::test]
async fn no_secret_header_account_or_address_is_in_the_store() {
    let folder = Folder::new();
    let store = Store::new(folder.path().join("answers"), 1_000_000);
    let key =
        store.key(Some("ada.lovelace"), "https://a.example/?q=hidden-words", &HeaderMap::new());
    let headers = with_tag(&[("set-cookie", "id=5eca3e"), ("x-csrf-token", "5eca3e")]);
    store.write(&key, &headers, "soup".into(), at(0)).await;
    let all = everything(&store.folder);
    assert!(all.contains("soup"));
    for secret in ["5eca3e", "ada", "lovelace", "hidden", "a.example"] {
        assert!(!all.contains(secret), "{secret} is in {all}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn nobody_else_can_read_the_store() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let store = Store::new(folder.path().join("answers"), 1_000_000);
    let key = store.key(None, "https://a.example/", &HeaderMap::new());
    store.write(&key, &with_tag(&[]), "soup".into(), at(0)).await;
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&store.folder), mode(&key.0)), (0o700, 0o600));
}

#[tokio::test]
async fn an_account_s_answers_are_its_own_and_are_forgotten_together() {
    let folder = Folder::new();
    let store = Store::new(folder.path().join("answers"), 1_000_000);
    let key = |account| store.key(account, "https://a.example/", &HeaderMap::new());
    for account in [None, Some(""), Some("ada"), Some("grace")] {
        store.write(&key(account), &with_tag(&[]), format!("{account:?}").into(), at(0)).await;
    }
    for account in [None, Some(""), Some("ada"), Some("grace")] {
        let kept = store.read(&key(account)).await.unwrap();
        assert_eq!(kept.body, format!("{account:?}"));
    }
    store.forget("ada").await.unwrap();
    assert!(store.read(&key(Some("ada"))).await.is_none());
    assert!(store.read(&key(Some("grace"))).await.is_some());
    assert!(store.read(&key(None)).await.is_some());
}

#[tokio::test]
async fn what_may_not_be_kept_or_could_not_be_checked_is_not_kept() {
    let folder = Folder::new();
    let store = Store::new(folder.path().join("answers"), 1_000);
    let key = store.key(None, "https://a.example/", &HeaderMap::new());
    store.write(&key, &with_tag(&[]), "soup".into(), at(0)).await;
    store
        .write(&key, &with_tag(&[("cache-control", "private, No-Store")]), "new".into(), at(1))
        .await;
    assert!(store.read(&key).await.is_none(), "what was there is out of date too");
    store.write(&key, &HeaderMap::new(), "soup".into(), at(0)).await;
    assert!(store.read(&key).await.is_none());
    store.write(&key, &with_tag(&[]), vec![b'a'; 251].into(), at(0)).await;
    assert!(store.read(&key).await.is_none(), "a quarter of the store is the most");
}

#[tokio::test]
async fn an_answer_for_one_request_alone_is_not_kept() {
    let folder = Folder::new();
    let store = Store::new(folder.path().join("answers"), 1_000);
    let key = store.key(None, "https://a.example/", &HeaderMap::new());
    store.write(&key, &with_tag(&[("vary", "accept, *")]), "soup".into(), at(0)).await;
    assert!(store.read(&key).await.is_none());
}

#[test]
fn a_question_is_told_by_its_headers_in_any_order_and_not_by_its_secrets() {
    let store = Store::new("answers", 1_000);
    let key = |all: &[(&'static str, &'static str)]| {
        let mut headers = HeaderMap::new();
        for (name, value) in all {
            let mut value = HeaderValue::from_static(value);
            value.set_sensitive(is_secret(name));
            headers.insert(*name, value);
        }
        store.key(None, "https://a.example/", &headers).0
    };
    let one = key(&[("accept", "a/b"), ("x-version", "1"), ("authorization", "old")]);
    assert_eq!(key(&[("x-version", "1"), ("authorization", "new"), ("accept", "a/b")]), one);
    assert_ne!(key(&[("accept", "a/b"), ("x-version", "2")]), one);
    assert_ne!(key(&[("accept", "a/bx-version1")]), one);
}

#[tokio::test]
async fn the_oldest_go_when_the_store_is_full() {
    let folder = Folder::new();
    let store = Store::new(folder.path().join("answers"), 3_500);
    let key =
        |number: u64| store.key(None, &format!("https://a.example/{number}"), &HeaderMap::new());
    for number in 0..4 {
        store.write(&key(number), &with_tag(&[]), vec![b'a'; 600].into(), at(number)).await;
    }
    // The first is the newest once the server said that it holds.
    store.still_holds(&key(0), at(9)).await;
    store.write(&key(4), &with_tag(&[]), vec![b'a'; 600].into(), at(10)).await;
    assert!(store.read(&key(1)).await.is_none());
    assert!(store.read(&key(0)).await.is_some());
    assert!(store.read(&key(4)).await.is_some());
    let size: u64 = files(&store.folder).unwrap().iter().map(|(_, about)| about.len()).sum();
    assert!(size <= 3_500);
}

#[tokio::test]
async fn a_file_that_is_not_as_it_was_written_is_removed() {
    let folder = Folder::new();
    let store = Store::new(folder.path().join("answers"), 1_000_000);
    let key = store.key(None, "https://a.example/", &HeaderMap::new());
    store.write(&key, &with_tag(&[]), "soup and bread".into(), at(0)).await;
    let whole = fs::read(&key.0).unwrap();
    let mut changed = whole.clone();
    *changed.last_mut().unwrap() = b'!';
    let cut = (0..whole.len()).map(|end| whole[..end].to_vec());
    for bytes in cut.chain([changed, b"\n\n".to_vec()]) {
        fs::write(&key.0, &bytes).unwrap();
        assert!(store.read(&key).await.is_none(), "{}", bytes.len());
        assert!(!key.0.exists());
    }
    fs::write(&key.0, &whole).unwrap();
    assert!(store.read(&key).await.is_some());
}
