// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What goes to notifyd, read back by its own types, and what comes from it
//! while it goes away and comes back.

use std::io::Write as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use notifications::{
    BURST, Item, KEY_MAX, Kind, Lines, PICTURE_MAX, Picture, Progress, Repeat, Request, WINDOW,
    When,
};

use super::{Heard, MOST_WAITING, Next, Outbox, Posting, Queue, Words};
use crate::notification::{Notification, NotificationKey, NotificationPicture, Recurrence};
use crate::text::Parts;
use crate::time::{Date, Time, Weekday};
use crate::{Attributes, Commands, Text, Urgency};

#[derive(Clone, Debug, PartialEq)]
enum Chat {
    Show,
    Answer(String),
}

impl Commands for Chat {
    fn id(&self) -> &'static str {
        match self {
            Chat::Show => "chat.show",
            Chat::Answer(_) => "chat.answer",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data("Show"))
    }
}

fn posting(notification: Notification<Chat>) -> Posting {
    let notice = notification.notice;
    // Without translations, DukUI's own message stands for itself.
    let text = |text: &Text| match text.parts() {
        Parts::Words(words) => words.to_owned(),
        Parts::Message { .. } => "Reply".to_owned(),
    };
    let key = notice.key.as_ref().map(NotificationKey::wire);
    Posting::new(key, &notice, &Words { text: &text, asked: None }, |picture| match picture {
        NotificationPicture::Bytes(bytes) => {
            let bytes = bytes.clone();
            Box::new(move || Ok(bytes.to_vec()))
        }
        NotificationPicture::Source(_) => unreachable!("the tests give bytes"),
    })
}

fn keyed(key: &str, title: &str) -> Posting {
    posting(Notification::new(Text::data(title)).id(key))
}

/// A notifyd for one test, on a socket of its own.
struct Notifyd {
    listener: UnixListener,
    folder: PathBuf,
}

impl Notifyd {
    fn at(name: &str) -> Notifyd {
        let folder = std::env::temp_dir().join(format!("dukui-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let _ = std::fs::remove_file(folder.join("socket"));
        let listener = UnixListener::bind(folder.join("socket")).unwrap();
        listener.set_nonblocking(true).unwrap();
        Notifyd { listener, folder }
    }

    fn outbox(&self) -> Outbox {
        Outbox::to(self.folder.join("socket"))
    }

    /// The next connection, its request and the picture after it.
    fn take(&self) -> (UnixStream, Request, Vec<u8>) {
        let until = Instant::now() + Duration::from_secs(20);
        let mut stream = loop {
            match self.listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) => assert!(Instant::now() < until, "nothing connected: {error}"),
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        stream.set_nonblocking(false).unwrap();
        let mut lines = Lines::default();
        let mut request = None;
        loop {
            match lines.take_next().unwrap() {
                Some(Item::Line(line)) => {
                    let read: Request = serde_json::from_slice(&line).unwrap();
                    let picture = match &read {
                        Request::Send(send) => send.picture,
                        _ => None,
                    };
                    let Some(Picture { bytes, .. }) = picture else {
                        return (stream, read, Vec::new());
                    };
                    lines.expect(bytes);
                    request = Some(read);
                }
                Some(Item::Picture(picture)) => return (stream, request.unwrap(), picture),
                None => {
                    let mut buffer = [0; 4096];
                    let read = std::io::Read::read(&mut stream, &mut buffer).unwrap();
                    assert!(read > 0, "the request ended early");
                    lines.push(&buffer[..read]);
                }
            }
        }
    }

    fn answer(stream: &mut UnixStream, line: &str) {
        stream.write_all(format!("{line}\n").as_bytes()).unwrap();
    }
}

impl Drop for Notifyd {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn heard(outbox: &Outbox) -> Vec<Heard> {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let heard = outbox.heard();
        if !heard.is_empty() {
            return heard;
        }
        assert!(Instant::now() < until, "nothing was heard");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn each_field_of_a_notification_reaches_notifyd() {
    let notifyd = Notifyd::at("fields");
    let outbox = notifyd.outbox();
    let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
    outbox.post(posting(
        Notification::new(Text::data("Lisa"))
            .body(Text::data("Lunch?"))
            .id(("chat", 7_u32))
            .thread("lisa")
            .kind("message")
            .urgency(Urgency::TimeSensitive)
            .action(Chat::Show)
            .action(Chat::Show)
            .default_action(Chat::Show)
            .reply(Chat::Answer)
            .progress(0.405)
            .image_bytes(png.clone())
            .at_local(Date::new(2026, 12, 24).unwrap(), Time::new(8, 5))
            .repeat(Recurrence::Weekly(vec![Weekday::Monday, Weekday::Sunday])),
    ));
    let (mut stream, request, picture) = notifyd.take();
    Notifyd::answer(&mut stream, r#"{"id":1}"#);
    let Request::Send(send) = request else { panic!("a send") };
    send.check().unwrap();
    assert_eq!((&*send.title, &*send.body), ("Lisa", "Lunch?"));
    assert_eq!(send.key.as_deref(), Some("chat\u{241f}7"));
    assert_eq!(send.thread.as_deref(), Some("lisa"));
    assert_eq!(send.kind.as_deref(), Some("message"));
    assert_eq!(send.urgency, Some(notifications::Urgency::Critical));
    let ids: Vec<_> = send.actions.iter().map(|action| &*action.id).collect();
    assert_eq!(ids, ["chat.show", "chat.show#2"]);
    assert_eq!(send.open.as_deref(), Some("open"));
    assert_eq!(send.reply.as_deref(), Some("Reply"));
    assert_eq!(send.progress, Some(Progress::Percent(41)));
    assert_eq!(send.picture.map(|picture| picture.kind), Some(Kind::Png));
    assert_eq!(picture, png);
    assert_eq!(send.at, Some(When::Local("2026-12-24T08:05".into())));
    assert_eq!(send.repeat, Some(Repeat::Weekly(vec![1, 7])));

    outbox.post(posting(
        Notification::new(Text::data("Soon"))
            .progress(None)
            .at("2026-12-24T08:00:00Z".parse().unwrap())
            .repeat(Recurrence::Every(Duration::from_secs(90))),
    ));
    let (mut stream, request, _) = notifyd.take();
    Notifyd::answer(&mut stream, r#"{"id":2}"#);
    let Request::Send(send) = request else { panic!("a send") };
    assert_eq!(send.progress, Some(Progress::Unknown));
    assert_eq!(send.at, Some(When::Instant(1_798_099_200)));
    assert_eq!(send.repeat, Some(Repeat::Every(90)));

    outbox.withdraw("chat\u{241f}7".into());
    let (mut stream, request, _) = notifyd.take();
    Notifyd::answer(&mut stream, r#""done""#);
    assert_eq!(request, Request::Withdraw { key: "chat\u{241f}7".into() });
}

#[test]
fn what_notifyd_would_not_take_is_an_error_for_the_app() {
    let notifyd = Notifyd::at("limits");
    let outbox = notifyd.outbox();
    let large = vec![0xff; usize::try_from(PICTURE_MAX).unwrap() + 1];
    for bytes in [large, b"GIF89a".to_vec()] {
        outbox.post(posting(Notification::new(Text::data("Pictured")).image_bytes(bytes)));
        // It goes without its picture.
        let (mut stream, request, picture) = notifyd.take();
        Notifyd::answer(&mut stream, r#"{"id":1}"#);
        assert!(matches!(request, Request::Send(send) if send.picture.is_none()));
        assert!(picture.is_empty());
        assert!(matches!(&heard(&outbox)[..], [Heard::Refused(None, _)]));
    }
    // A key that is too long is not sent, and nor is one notifyd refuses.
    outbox.post(keyed(&"k".repeat(KEY_MAX + 1), "Long"));
    let [Heard::Refused(Some(_), error)] = &heard(&outbox)[..] else { panic!("refused") };
    assert!(error.cause().contains("128"), "{}", error.cause());
    outbox.post(keyed("a", "One too many"));
    let (mut stream, ..) = notifyd.take();
    Notifyd::answer(&mut stream, r#"{"error":"too many"}"#);
    let [Heard::Refused(Some(key), error)] = &heard(&outbox)[..] else { panic!("refused") };
    assert_eq!((&**key, error.cause()), ("a", "too many"));
}

#[test]
fn a_notifyd_that_goes_away_and_comes_back_is_asked_again() {
    let notifyd = Notifyd::at("away");
    let outbox = notifyd.outbox();
    outbox.listen();
    let (mut answers, request, _) = notifyd.take();
    assert_eq!(request, Request::Answers);
    Notifyd::answer(
        &mut answers,
        r#"{"answer":{"id":1,"key":"a","action":"chat.show","activation":"b1"}}"#,
    );
    assert_eq!(
        heard(&outbox),
        [Heard::Answer {
            key: Some("a".into()),
            action: Some("chat.show".into()),
            activation: Some("b1".into()),
            reply: None,
        }]
    );
    outbox.post(keyed("a", "first"));
    outbox.post(keyed("b", "second"));
    // The first is taken and never answered: notifyd is gone.
    drop(notifyd.take());
    drop(answers);
    let mut answers = None;
    let mut titles = Vec::new();
    while answers.is_none() || titles.is_empty() {
        let (mut stream, request, _) = notifyd.take();
        match request {
            Request::Answers => answers = Some(stream),
            Request::Send(send) => {
                titles.push(send.title);
                Notifyd::answer(&mut stream, r#"{"id":2}"#);
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(titles, ["second"], "what waited behind the lost one goes");
    let mut answers = answers.unwrap();
    Notifyd::answer(&mut answers, r#"{"closed":{"id":2,"key":"b"}}"#);
    let mut all = heard(&outbox);
    while !all.contains(&Heard::Closed(Some("b".into()))) {
        all.extend(heard(&outbox));
    }
}

#[test]
fn replacing_keeps_the_order_and_a_withdrawal_takes_the_waiting_one_out() {
    let mut queue = Queue::default();
    queue.push(keyed("a", "first"));
    queue.push(keyed("b", "second"));
    queue.push(keyed("a", "third"));
    let titles = |queue: &Queue| {
        queue.waiting.iter().map(|waiting| waiting.send.title.clone()).collect::<Vec<_>>()
    };
    assert_eq!(titles(&queue), ["third", "second"]);
    queue.withdraw("a".into());
    assert_eq!(titles(&queue), ["second"]);
    assert!(matches!(queue.next(Instant::now()), Some(Next::Withdraw(key)) if key == "a"));
}

#[test]
fn a_flood_waits_for_room_and_never_grows_past_its_ceiling() {
    let mut queue = Queue::default();
    for number in 0..MOST_WAITING + 5 {
        queue.push(posting(Notification::new(Text::data(&number.to_string()))));
    }
    assert_eq!(queue.waiting.len(), MOST_WAITING);
    let start = Instant::now();
    for _ in 0..BURST {
        assert!(matches!(queue.next(start), Some(Next::Post(_))));
    }
    let later = start + Duration::from_secs(4);
    let wait = WINDOW - Duration::from_secs(4);
    assert!(matches!(queue.next(later), Some(Next::Room(room)) if room == wait));
    assert!(matches!(queue.next(start + WINDOW), Some(Next::Post(_))));
}
