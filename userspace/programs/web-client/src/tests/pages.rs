// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lists in pages, and answers that go into files.

use std::fs;
use std::future::poll_fn;
use std::io::Write;
use std::pin::pin;
use std::sync::Mutex;

use dukui::{Secret, Url};
use futures_core::Stream;

use super::server::{Server, answer, client, client_of, named};
use crate::recorded::{Exchange, Recorded};
use crate::scratch::Folder;
use crate::unpack::tests::packed;
use crate::{Client, Problem};

fn page(number: u32, next: &str) -> Exchange {
    Exchange::get(&format!("https://a.example/things?page={number}"))
        .header("link", next)
        .body(&number.to_string())
}

fn url() -> Url {
    Url::parse("https://a.example/things?page=1").unwrap()
}

#[tokio::test]
async fn pages_come_until_there_is_none_or_enough() {
    let server = Recorded::new()
        .answer(page(1, "<?page=2>; rel=next"))
        .answer(page(2, "<https://a.example/things?page=3>; rel=\"next\""))
        .answer(page(3, "<?page=1>; rel=first"));
    let client = server.client(Client::builder("tests/1"));
    for (most, count, has_more) in [(9, 3, false), (3, 3, false), (2, 2, true), (0, 0, true)] {
        let mut pages = client.get(&url()).pages(most);
        let mut seen = 0;
        while let Some(page) = pages.next().await.unwrap() {
            seen += 1;
            assert_eq!(page.text().unwrap(), seen.to_string());
        }
        assert_eq!((seen, pages.has_more()), (count, has_more), "{most}");
    }
}

#[tokio::test]
async fn pages_are_a_stream_that_ends_after_an_error() {
    let server =
        Recorded::new().answer(page(1, "<?page=2>; rel=next")).answer(page(2, "").status(404));
    let client = server.client(Client::builder("tests/1"));
    let mut pages = pin!(client.get(&url()).pages(9).stream());
    let mut next = async || poll_fn(|cx| pages.as_mut().poll_next(cx)).await;
    assert_eq!(next().await.unwrap().unwrap().text().unwrap(), "1");
    assert_eq!(next().await.unwrap().unwrap_err().status(), Some(404));
    assert!(next().await.is_none());
    assert!(next().await.is_none());
}

#[tokio::test]
async fn a_page_on_another_server_is_asked_for_without_the_token() {
    let b = Server::giving(vec![answer("200 OK", &[], "b")]);
    let next = format!("link: <http://b.example:{}/>; rel=next", b.address().port());
    let a = Server::giving(vec![answer("200 OK", &[&next], "a")]);
    let builder =
        Client::builder("tests/1").in_the_clear_to("a.example").in_the_clear_to("b.example");
    let client = client_of(builder, named(&[("a.example", &a), ("b.example", &b)]), true);
    let first = Url::parse(&format!("http://a.example:{}/", a.address().port())).unwrap();
    let mut pages = client.get(&first).bearer(&Secret::new("5eca3e")).pages(5);
    while pages.next().await.unwrap().is_some() {}
    assert!(a.asked()[0].head.contains("5eca3e"));
    assert!(!b.asked()[0].head.contains("5eca3e"));
}

/// A file of 300,000 bytes that are not all alike.
fn file() -> Vec<u8> {
    (0..300_000_u32).map(|number| u8::try_from(number * 7 % 251).unwrap()).collect()
}

/// A server of [`file`] that breaks off after 100,000 bytes of each answer,
/// and knows the state `tags[n]` at its request `n`.
fn breaking(tags: &'static [&'static str]) -> Server {
    Server::new(move |stream, number, asked| {
        let tag = tags[number.min(tags.len() - 1)];
        let all = file();
        let from = asked.header("range").filter(|_| asked.header("if-range") == Some(tag));
        let from = from.map(|range| {
            range.strip_prefix("bytes=").unwrap().strip_suffix('-').unwrap().parse().unwrap()
        });
        let (status, start) = from.map_or(("200 OK", 0), |from| ("206 Part", from));
        let range = format!("content-range: bytes {start}-{}/{}", all.len() - 1, all.len());
        let headers = [&*format!("etag: {tag}"), &range];
        let answer = answer(status, &headers, &all[start..]);
        let head = answer.len() - (all.len() - start);
        let _ = stream.write_all(&answer[..(head + 100_000).min(answer.len())]);
    })
}

#[tokio::test]
async fn a_download_goes_on_where_it_broke_off() {
    let folder = Folder::new();
    let to = folder.path().join("book.pdf");
    let server = breaking(&["\"1\""]);
    let heard = Mutex::new(Vec::new());
    let progress = |there, of| heard.lock().unwrap().push((there, of));
    client().get(&server.url("/book")).download(&to, progress).await.unwrap();
    assert_eq!(fs::read(&to).unwrap(), file());
    let ranges: Vec<_> =
        server.asked().iter().map(|asked| asked.header("range").map(str::to_owned)).collect();
    assert_eq!(ranges, [None, Some("bytes=100000-".into()), Some("bytes=200000-".into())]);
    assert_eq!(server.asked()[0].header("accept-encoding"), Some("identity"));
    let heard = heard.into_inner().unwrap();
    assert!(heard.is_sorted() && heard.iter().all(|(_, of)| *of == Some(300_000)));
    assert_eq!(heard.last().unwrap().0, 300_000);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1, "nothing else is left");
}

#[tokio::test]
async fn two_states_of_a_file_are_never_put_together() {
    let folder = Folder::new();
    let to = folder.path().join("book.pdf");
    // The file changes after the first break, so the whole comes again.
    let server = breaking(&["\"1\"", "\"2\""]);
    client().get(&server.url("/book")).download(&to, |_, _| {}).await.unwrap();
    assert_eq!(fs::read(&to).unwrap(), file());
    assert_eq!(server.lines().len(), 4);
    assert_eq!(server.asked()[2].header("if-range"), Some("\"2\""));
}

#[tokio::test]
async fn a_download_goes_on_after_the_app_was_ended() {
    let folder = Folder::new();
    let to = folder.path().join("book.pdf");
    fs::write(&to, "the book from last year").unwrap();
    // Without repeats, as if the app had ended at the break.
    let server = breaking(&["\"1\""]);
    for left in (0..3).rev() {
        let request = client().post(&server.url("/book"));
        let done = request.download(&to, |_, _| {}).await;
        assert_eq!(done.is_err(), left > 0);
        if left > 0 {
            assert_eq!(fs::read_to_string(&to).unwrap(), "the book from last year");
        }
    }
    assert_eq!(fs::read(&to).unwrap(), file());
    assert_eq!(server.lines().len(), 3);
}

#[tokio::test]
async fn what_came_from_another_address_is_not_gone_on_with() {
    let folder = Folder::new();
    let to = folder.path().join("book.pdf");
    let server = breaking(&["\"1\""]);
    for path in ["/one", "/two"] {
        client().post(&server.url(path)).download(&to, |_, _| {}).await.unwrap_err();
    }
    assert!(server.asked().iter().all(|asked| asked.header("range").is_none()));
}

#[tokio::test]
async fn a_download_that_is_too_large_leaves_the_file_as_it_was() {
    let folder = Folder::new();
    let to = folder.path().join("book.pdf");
    fs::write(&to, "old").unwrap();
    for framed in [true, false] {
        let server = Server::new(move |stream, _, _| {
            let length = if framed { "content-length: 5000000\r\n" } else { "" };
            let _ = write!(stream, "HTTP/1.1 200 OK\r\n{length}\r\n");
            while stream.write_all(&[b'a'; 1_000]).is_ok() {}
        });
        let problem = client().get(&server.url("/")).download(&to, |_, _| {}).await.unwrap_err();
        assert!(matches!(problem, Problem::TooLarge { most: 1_000_000, .. }), "{problem:?}");
        assert_eq!(fs::read_to_string(&to).unwrap(), "old");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1, "no part of it is left");
    }
}

#[tokio::test]
async fn two_downloads_never_write_one_file() {
    let folder = Folder::new();
    let to = folder.path().join("book.pdf");
    let server = Server::giving(vec![answer("200 OK", &[], "soup")]);
    let client = client();
    let download = || client.get(&server.url("/")).download(&to, |_, _| {});
    let (first, second) = tokio::join!(download(), download());
    first.unwrap();
    assert!(matches!(second, Err(Problem::File(_))));
    download().await.unwrap();
}

#[tokio::test]
async fn a_file_that_comes_packed_though_nobody_asked_is_not_written() {
    let folder = Folder::new();
    let to = folder.path().join("book.pdf");
    let server =
        Server::giving(vec![answer("200 OK", &["content-encoding: gzip"], packed(b"soup"))]);
    let problem = client().get(&server.url("/book")).download(&to, |_, _| {}).await.unwrap_err();
    assert!(matches!(problem, Problem::Unreadable { .. }), "{problem:?}");
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_part_of_another_state_is_not_put_behind_what_is_there() {
    let folder = Folder::new();
    let to = folder.path().join("book.pdf");
    // It gives the part that is asked for, whatever state it is asked of.
    let server = Server::new(|stream, number, asked| {
        let tag = format!("etag: \"{}\"", number.min(1));
        let all = if number == 0 { file() } else { vec![b'a'; 300_000] };
        let from = asked.header("range").map_or(0, |_| 100_000);
        let status = if from == 0 { "200 OK" } else { "206 Part" };
        let range = format!("content-range: bytes {from}-299999/300000");
        let mut bytes = answer(status, &[&tag, &range], &all[from..]);
        if number == 0 {
            bytes.truncate(bytes.len() - 200_000);
        }
        let _ = stream.write_all(&bytes);
    });
    client().get(&server.url("/book")).download(&to, |_, _| {}).await.unwrap();
    assert_eq!(fs::read(&to).unwrap(), vec![b'a'; 300_000]);
    assert_eq!(server.lines().len(), 3);
}
