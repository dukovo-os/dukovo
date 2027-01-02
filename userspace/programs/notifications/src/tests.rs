// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use super::*;
use crate::settings::Switch;

fn send_of(json: &str) -> Send {
    match serde_json::from_str(json).unwrap() {
        Request::Send(send) => *send,
        other => panic!("{other:?} is no send"),
    }
}

/// `value` as its line, and read back from it as the same.
fn round<T>(value: &T) -> String
where
    T: serde::Serialize + for<'a> serde::Deserialize<'a> + PartialEq + std::fmt::Debug,
{
    let line = serde_json::to_string(value).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&line).unwrap(), value, "{line}");
    line
}

#[test]
fn text_is_cut_and_holds_nothing_unseen() {
    assert_eq!(clean("  Backup done \t", 120, false), "Backup done");
    assert_eq!(clean("a\tb\nc\r\n\x1b[2Jd", 120, false), "a b c ?[2Jd");
    assert_eq!(clean("one\r\ntwo\x07", 120, true), "one\ntwo?");
    assert_eq!(clean("abcdefghij", 8, false), "abcde...");
    assert_eq!(clean("abcdefgh", 8, false), "abcdefgh");
    assert_eq!(clean("é".repeat(10).as_str(), 10, false), "é".repeat(10));
    // A mark that turns the words after it round, and one of no width.
    assert_eq!(clean("Paid\u{202e}  evil\u{200b}", 120, false), "Paid  evil");
    // They stay where they have a use: a family is one picture.
    let family = "👨\u{200d}👩\u{200d}👧";
    assert_eq!(clean(family, 120, false), family);
}

#[test]
fn requests_read_as_people_write_them() {
    assert_eq!(
        send_of(r#"{"ask":"send","title":"t","urgency":"critical"}"#),
        Send { title: "t".into(), urgency: Some(Urgency::Critical), ..Send::default() }
    );
    assert!(serde_json::from_str::<Request>(r#"{"ask":"send","urgency":"loud"}"#).is_err());
    assert!(serde_json::from_str::<Request>(r#"{"ask":"shout","title":"t"}"#).is_err());
    let list = Request::List(List { count: Some(0), follow: true });
    assert_eq!(round(&list), r#"{"ask":"list","count":0,"follow":true}"#);
    assert_eq!(round(&Request::List(List::default())), r#"{"ask":"list"}"#);
    let whole = send_of(
        r#"{"ask":"send","title":"Lisa","key":"lisa","thread":"chat/7","open":"show",
            "actions":[{"id":"later","label":"Later"}],"reply":"Write to Lisa",
            "progress":{"percent":40},"picture":{"kind":"png","bytes":812},
            "at":{"local":"2026-12-24T08:00"},"repeat":{"weekly":[1,5]}}"#,
    );
    assert_eq!(whole.progress, Some(Progress::Percent(40)));
    assert_eq!(whole.picture, Some(Picture { kind: Kind::Png, bytes: 812 }));
    assert_eq!(whole.repeat, Some(Repeat::Weekly(vec![1, 5])));
    whole.check().unwrap();
    round(&Request::Send(Box::new(whole)));
    let press = Request::Press { id: 4, action: Some("later".into()), activation: None };
    assert_eq!(round(&press), r#"{"ask":"press","id":4,"action":"later"}"#);
    let set = Request::Set { change: Change::DoNotDisturb(Switch::Hour) };
    assert_eq!(round(&set), r#"{"ask":"set","change":{"do-not-disturb":"hour"}}"#);
    round(&Request::Set { change: Change::Schedule(None) });
    let asked = Change::DoNotDisturbFor { to: Switch::On, client: Asker::new("0f", "Helper") };
    assert_eq!(
        round(&Request::Set { change: asked }),
        r#"{"ask":"set","change":{"do-not-disturb-for":{"to":"on","client":{"key":"0f","name":"Helper"}}}}"#
    );
    round(&Request::Set { change: Change::DoNotDisturbBack });
    let listening = Told::Listening(vec!["org.dukovo.mosaic".into()]);
    assert_eq!(round(&listening), r#"{"listening":["org.dukovo.mosaic"]}"#);
}

#[test]
fn what_would_be_another_s_name_when_cut_is_refused() {
    let send = Send { title: "t".into(), ..Send::default() };
    let action = |id: &str| Action { id: id.into(), label: "Later".into(), does: None };
    let long = "k".repeat(KEY_MAX + 1);
    let refused = [
        Send { key: Some(long.clone()), ..send.clone() },
        Send { key: Some(String::new()), ..send.clone() },
        Send { thread: Some("a\nb".into()), ..send.clone() },
        Send { open: Some(long.clone()), ..send.clone() },
        Send { actions: vec![action(&long)], ..send.clone() },
        Send { actions: vec![action("a"), action("a")], ..send.clone() },
        Send { actions: ["a", "b", "c", "d", "e"].map(action).to_vec(), ..send.clone() },
        Send { actions: vec![Action { label: " ".into(), ..action("a") }], ..send.clone() },
        Send { picture: Some(Picture { kind: Kind::Png, bytes: 0 }), ..send.clone() },
        Send { picture: Some(Picture { kind: Kind::Png, bytes: PICTURE_MAX + 1 }), ..send.clone() },
        Send { repeat: Some(Repeat::Daily), ..send.clone() },
        Send { repeat: Some(Repeat::Weekly(vec![0])), at: Some(When::Instant(1)), ..send.clone() },
        Send { repeat: Some(Repeat::Every(59)), at: Some(When::Instant(1)), ..send.clone() },
    ];
    for refused in refused {
        assert!(refused.check().is_err(), "{refused:?}");
    }
    let taken = Send {
        key: Some("k".repeat(KEY_MAX)),
        actions: ["a", "b", "c", "d"].map(action).to_vec(),
        picture: Some(Picture { kind: Kind::Jpeg, bytes: PICTURE_MAX }),
        at: Some(When::Instant(1)),
        repeat: Some(Repeat::Every(60)),
        ..send
    };
    taken.check().unwrap();
}

#[test]
fn a_sender_is_named_by_what_the_system_knows_of_it_first() {
    let from = |bundle: Option<&str>, user, app: Option<&str>| Notification {
        name: "mosaic".into(),
        user,
        bundle: bundle.map(Into::into),
        app: app.map(Into::into),
        ..Notification::default()
    };
    let app = from(Some("org.dukovo.mosaic"), Some(1000), Some("Bank"));
    assert_eq!(app.group(), Group::App("org.dukovo.mosaic".into()));
    assert_eq!(app.from(), "org.dukovo.mosaic (Bank)");
    let program = from(None, Some(1000), Some("mosaic"));
    assert_eq!(program.group(), Group::Program("mosaic".into()));
    assert_eq!(program.from(), "mosaic");
    assert_eq!(from(None, Some(ROOT), None).group(), Group::System);
    // One the kernel named no account for does not speak for the system.
    assert_eq!(from(None, None, None).group(), Group::Program("mosaic".into()));
    // A bundle that root runs neither.
    assert!(matches!(from(Some("org.dukovo.mosaic"), Some(ROOT), None).group(), Group::App(_)));
}

#[test]
fn a_group_s_name_is_read_back_and_no_program_passes_for_an_app() {
    let all = [
        Group::System,
        Group::App("org.dukovo.mosaic".into()),
        Group::Program("backup".into()),
        Group::Program("system".into()),
        Group::Program("org.dukovo.mosaic".into()),
    ];
    for group in all {
        assert_eq!(group.to_string().parse::<Group>().unwrap(), group);
        round(&group);
    }
    for none in ["", "program/", "Mosaic", "../etc"] {
        assert!(none.parse::<Group>().is_err(), "{none:?}");
    }
}

#[test]
fn an_account_reads_its_own_and_the_system_s_and_what_is_addressed_to_it() {
    let of = |user, to: &[u32]| Notification { user, to: to.to_vec(), ..Notification::default() };
    let own = of(Some(1000), &[]);
    assert!(own.is_for(Some(1000)) && own.is_for(Some(ROOT)));
    assert!(!own.is_for(Some(1001)) && !own.is_for(None));
    let system = of(Some(ROOT), &[]);
    assert!(system.is_for(Some(1000)) && system.is_for(Some(100)) && !system.is_for(None));
    let addressed = of(Some(ROOT), &[1001, 1000]);
    assert!(addressed.is_for(Some(1000)) && addressed.is_for(Some(ROOT)));
    assert!(!addressed.is_for(Some(1002)) && !addressed.is_for(None));
    assert_eq!(addressed.clone().told_to(1000).to, Vec::<u32>::new());
    assert_eq!(addressed.told_to(ROOT).to, [1001, 1000]);
    let nobody_s = of(None, &[]);
    assert!(nobody_s.is_for(Some(ROOT)) && !nobody_s.is_for(Some(1000)));
}

#[test]
fn a_line_of_an_older_notifyd_still_reads() {
    let line = r#"{"id":4,"time":"t","process":57,"name":"notify-send","user":1000,"app":"backup",
        "urgency":"normal","title":"Backup done","body":"3 disks","seconds":8}"#;
    let read: Notification = serde_json::from_str(line).unwrap();
    assert_eq!((read.from().as_str(), read.seconds), ("notify-send (backup)", 8));
    assert_eq!((read.banner, read.asks, read.seen), (false, false, false));
}

#[test]
fn settings_round_trip_and_name_times_as_people_do() {
    let mut settings = Settings::default();
    assert!(settings.do_not_disturb.full_screen);
    settings.do_not_disturb.now = Some(Quiet { why: Why::FullScreen, until: None });
    settings.do_not_disturb.schedule = Some(Schedule {
        days: vec![1, 2],
        from: Minute::new(22, 0).unwrap(),
        to: Minute::new(7, 5).unwrap(),
    });
    settings.apps.insert(Group::Program("backup".into()), App::default());
    let line = round(&settings);
    assert!(line.contains(r#""from":"22:00","to":"07:05""#), "{line}");
    assert!(line.contains(r#""program/backup":{"critical":true}"#), "{line}");
    for wrong in ["24:00", "7:00", "07:60", "0700", "+7:00", ""] {
        assert!(Minute::try_from(wrong.to_owned()).is_err(), "{wrong:?}");
    }
    assert!(Minute::new(24, 0).is_none());
    let same = Schedule {
        days: vec![1],
        from: Minute::new(7, 0).unwrap(),
        to: Minute::new(7, 0).unwrap(),
    };
    assert!(same.check().is_err());
}

#[test]
fn a_stream_in_pieces_is_the_same_lines_and_pictures() {
    let stream = b"{\"a\":1}\n\x01\n\x02{\"b\":2}\nrest";
    for piece in 1..stream.len() {
        let mut lines = Lines::default();
        let mut items = Vec::new();
        for bytes in stream.chunks(piece) {
            lines.push(bytes);
            while let Some(item) = lines.take_next().unwrap() {
                if item == Item::Line(b"{\"a\":1}".to_vec()) {
                    lines.expect(3);
                }
                items.push(item);
            }
        }
        let whole = [
            Item::Line(b"{\"a\":1}".to_vec()),
            Item::Picture(b"\x01\n\x02".to_vec()),
            Item::Line(b"{\"b\":2}".to_vec()),
        ];
        assert_eq!(items, whole, "in pieces of {piece}");
    }
}

#[test]
fn a_line_without_an_end_is_refused() {
    let mut lines = Lines::default();
    lines.push(&vec![b'x'; LINE_MAX]);
    assert_eq!(lines.take_next().unwrap(), None);
    lines.push(b"\n");
    assert_eq!(lines.take_next().unwrap(), Some(Item::Line(vec![b'x'; LINE_MAX])));
    lines.push(&vec![b'x'; LINE_MAX + 1]);
    assert!(lines.take_next().is_err());
}

#[test]
fn a_client_reads_what_it_is_told_with_its_picture_and_waits_no_longer_than_it_says() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let mut client = Client::new(ours).unwrap();
    assert_eq!(client.read(Some(Duration::from_millis(1))).unwrap(), None);
    theirs.write_all(b"{\"id\":4}\n\"done\"\n{\"picture\":{\"id\":4,\"bytes\":3}}\nab").unwrap();
    let mut told = || client.read(Some(Duration::from_millis(20))).unwrap();
    assert_eq!(told().unwrap().told, Told::Id(4));
    assert_eq!(told().unwrap().told, Told::Done);
    // The picture's end is late: nothing is lost of what came.
    assert_eq!(told(), None);
    theirs.write_all(b"c{\"gone\":[4]}\n").unwrap();
    let picture = told().unwrap();
    assert_eq!((picture.told, picture.picture), (Told::Picture { id: 4, bytes: 3 }, b"abc".into()));
    assert_eq!(told().unwrap().told, Told::Gone(vec![4]));

    client.ask(&Request::Picture { id: 4 }, &[]).unwrap();
    let mut asked = [0; 64];
    let read = theirs.read(&mut asked).unwrap();
    assert_eq!(&asked[..read], b"{\"ask\":\"picture\",\"id\":4}\n");
    drop(theirs);
    assert_eq!(client.read(None).unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
}

#[test]
fn a_picture_s_kind_is_told_by_its_bytes() {
    assert_eq!(Kind::of(b"\x89PNG\r\n\x1a\n...."), Some(Kind::Png));
    assert_eq!(Kind::of(b"\xff\xd8\xff\xe0"), Some(Kind::Jpeg));
    assert_eq!(Kind::of(b"<svg"), None);
    assert_eq!(Kind::of(b""), None);
}
