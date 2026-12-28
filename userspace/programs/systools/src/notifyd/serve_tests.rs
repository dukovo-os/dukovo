// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use notifications::{Group, Notification, Urgency};

use super::super::senders::tests::{app, program};
use super::super::testing::{Scratch, after, clock, png};
use super::*;
use crate::bundles::minisign::SecretKey;

const ANN: u32 = 1000;
const BOB: u32 = 1001;

fn noon() -> Clock {
    clock("2026-12-23T12:00")
}

/// notifyd without its sockets, and the folder it keeps things in.
struct Bench {
    notifyd: Notifyd,
    _scratch: Scratch,
}

impl Bench {
    fn new(name: &str) -> Bench {
        let scratch = Scratch::new(&format!("serve-{name}"));
        let (state, live) = (scratch.0.join("state"), scratch.0.join("live"));
        let accounts =
            Accounts::open(&state, &live, |_| true, noon(), jiff::tz::TimeZone::UTC).unwrap();
        Bench { notifyd: Notifyd::new(Vec::new(), accounts, noon()), _scratch: scratch }
    }

    /// A connection of `sender`'s: its other end.
    fn connect(&mut self, sender: Sender) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        theirs.set_nonblocking(true).unwrap();
        self.notifyd.admit(ours, sender, noon());
        theirs
    }

    /// Does what a turn of the loop does for every connection.
    fn turn(&mut self, clock: Clock) {
        for i in 0..self.notifyd.clients.len() {
            self.notifyd.serve(i, libc::POLLOUT, clock);
            if self.notifyd.clients[i].is_read() {
                self.notifyd.serve(i, libc::POLLIN, clock);
            }
        }
        self.notifyd.keep_house(clock);
    }

    /// Sends `bytes` on `stream`, and returns what comes back.
    fn say(&mut self, mut stream: &UnixStream, bytes: &[u8]) -> String {
        stream.write_all(bytes).unwrap();
        self.turn(noon());
        self.hear(stream)
    }

    /// What `stream` is told, as notifyd writes it.
    fn hear(&mut self, stream: &UnixStream) -> String {
        String::from_utf8(self.hear_bytes(stream)).unwrap()
    }

    fn hear_bytes(&mut self, stream: &UnixStream) -> Vec<u8> {
        let mut heard = Vec::new();
        loop {
            let before = heard.len();
            read_all(stream, &mut heard);
            self.turn(noon());
            read_all(stream, &mut heard);
            if heard.len() == before {
                return heard;
            }
        }
    }

    /// Ann's desktop, once it was told all there is.
    fn desktop(&mut self, account: u32, session: u64) -> UnixStream {
        let stream = self.connect(program(1, "authd", ROOT));
        let ask = format!("{{\"ask\":\"desktop\",\"account\":{account},\"session\":{session}}}\n");
        let told = self.say(&stream, ask.as_bytes());
        assert!(told.ends_with("\"ready\"\n"), "{told}");
        stream
    }
}

fn read_all(mut stream: &UnixStream, heard: &mut Vec<u8>) {
    let mut buffer = [0; 4096];
    while let Ok(read @ 1..) = stream.read(&mut buffer) {
        heard.extend_from_slice(&buffer[..read]);
    }
}

/// Whether notifyd ended the connection.
fn ended(mut stream: &UnixStream) -> bool {
    matches!(stream.read(&mut [0; 16]), Ok(0))
}

fn titles(lines: &str) -> Vec<String> {
    lines.lines().map(|l| serde_json::from_str::<Notification>(l).unwrap().title).collect()
}

const FOLLOW: &[u8] = b"{\"ask\":\"list\",\"follow\":true}\n";
const HELLO: &[u8] = b"{\"ask\":\"send\",\"title\":\"Hello\"}\n";

#[test]
fn lists_and_follows_no_other_accounts() {
    let mut bench = Bench::new("follow");
    let (alice, bob) = (bench.connect(program(11, "x", ANN)), bench.connect(program(12, "x", BOB)));
    assert_eq!(
        (bench.say(&alice, FOLLOW), bench.say(&bob, FOLLOW)),
        (String::new(), String::new())
    );
    for (process, user, title) in [(21, ANN, "Alice's"), (22, BOB, "Bob's"), (23, ROOT, "All")] {
        let sender = bench.connect(program(process, "x", user));
        let send = format!("{{\"ask\":\"send\",\"title\":\"{title}\"}}\n");
        assert!(bench.say(&sender, send.as_bytes()).starts_with("{\"id\":"));
        assert!(ended(&sender));
    }
    assert_eq!(titles(&bench.hear(&alice)), ["Alice's", "All"]);
    assert_eq!(titles(&bench.hear(&bob)), ["Bob's", "All"]);
    // The count is of those the reader has.
    let late = bench.connect(program(13, "x", ANN));
    let newest = bench.say(&late, b"{\"ask\":\"list\",\"count\":2}\n");
    assert_eq!(titles(&newest), ["Alice's", "All"]);
    assert!(ended(&late));
    let root = bench.connect(program(14, "x", ROOT));
    assert_eq!(titles(&bench.say(&root, b"{\"ask\":\"list\"}\n")), ["Alice's", "Bob's", "All"]);
}

#[test]
fn an_app_in_a_sandbox_sends_and_neither_reads_nor_changes_anything() {
    let mut bench = Bench::new("sandbox");
    let mail = || app(31, "org.example.mail", ANN);
    let sent = bench.connect(mail());
    assert_eq!(bench.say(&sent, HELLO), "{\"id\":1}\n");
    for ask in [
        r#"{"ask":"list"}"#,
        r#"{"ask":"list","count":0,"follow":true}"#,
        r#"{"ask":"settings"}"#,
        r#"{"ask":"follow-settings"}"#,
        r#"{"ask":"set","change":{"full-screen":false}}"#,
        r#"{"ask":"desktop","account":1000,"session":3}"#,
        r#"{"ask":"forget","account":1001}"#,
        r#"{"ask":"clear-all"}"#,
        r#"{"ask":"picture","id":1}"#,
    ] {
        let stream = bench.connect(mail());
        let answer = bench.say(&stream, format!("{ask}\n").as_bytes());
        assert!(answer.starts_with("{\"error\":") && answer.contains("sandbox"), "{answer}");
        assert!(ended(&stream), "{ask}");
    }
    let root = Sender { user: Some(ROOT), ..mail() };
    let stream = bench.connect(root);
    let answer = bench.say(&stream, b"{\"ask\":\"desktop\",\"account\":1000,\"session\":3}\n");
    assert!(answer.contains("error"), "an app that root runs is an app");
}

#[test]
fn what_is_no_request_and_a_line_without_an_end_are_refused() {
    let mut bench = Bench::new("garbage");
    for wrong in
        [&b"\n"[..], b"[]\n", b"{\"ask\":\"dance\"}\n", b"\xff\xfe\n", b"{\"ask\":\"send\"}\n"]
    {
        let stream = bench.connect(program(7, "x", ANN));
        assert!(bench.say(&stream, wrong).starts_with("{\"error\":"));
        assert!(ended(&stream));
    }
    let stream = bench.connect(program(7, "x", ANN));
    assert!(bench.say(&stream, &vec![b'x'; 33 * 1024]).contains("too long"));
    assert!(ended(&stream));
    // One that begins a request and never ends it is dropped in time.
    let stream = bench.connect(program(7, "x", ANN));
    assert_eq!(bench.say(&stream, b"{\"ask\""), "");
    bench.turn(after(noon(), 4));
    assert_eq!(bench.notifyd.clients.len(), 1);
    assert_eq!(bench.notifyd.wakes(after(noon(), 4)), Some(after(noon(), 5).now));
    bench.turn(after(noon(), 5));
    assert!(bench.notifyd.clients.is_empty() && ended(&stream));
}

#[test]
fn a_flood_is_refused_and_so_is_its_next_connection() {
    let mut bench = Bench::new("flood");
    let kept_open = bench.connect(app(31, "org.example.evil", ANN));
    assert_eq!(bench.say(&kept_open, b"{\"ask\":\"answers\"}\n"), "\"done\"\n");
    let answers = bench.say(&kept_open, &HELLO.repeat(BURST + 5));
    assert_eq!(answers.matches("\"id\"").count(), BURST);
    assert_eq!(answers.matches("too many notifications").count(), 5);
    // Another process of the same app is the same sender.
    let other = bench.connect(app(32, "org.example.evil", ANN));
    assert!(bench.say(&other, HELLO).contains("too many"));
    let good = bench.connect(app(33, "org.example.good", ANN));
    assert!(bench.say(&good, HELLO).contains("\"id\""));
}

#[test]
fn a_desktop_is_told_all_there_is_and_then_what_happens() {
    let mut bench = Bench::new("desktop");
    for title in ["First", "Second"] {
        let sender = bench.connect(app(31, "org.example.mail", ANN));
        bench.say(&sender, format!("{{\"ask\":\"send\",\"title\":\"{title}\"}}\n").as_bytes());
    }
    let mail = bench.connect(app(31, "org.example.mail", ANN));
    bench.say(&mail, b"{\"ask\":\"answers\"}\n");
    let desktop = bench.connect(program(1, "authd", ROOT));
    let told = bench.say(&desktop, b"{\"ask\":\"desktop\",\"account\":1000,\"session\":3}\n");
    let told: Vec<Told> = told.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(matches!(&told[..], [
        Told::Settings(_), Told::Listening(apps), Told::Notification(first),
        Told::Notification(second), Told::Ready,
    ] if apps[..] == ["org.example.mail"] && first.title == "First" && second.title == "Second"
        && !first.banner));

    // What it asks is answered in order, and it is told of what comes of it.
    let told = bench.say(
        &desktop,
        b"{\"ask\":\"set\",\"change\":{\"full-screen\":false}}\n{\"ask\":\"clear\",\"ids\":[1]}\n",
    );
    let told: Vec<Told> = told.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(
        matches!(&told[..], [Told::Done, Told::Settings(_), Told::Done, Told::Gone(ids)]
        if ids[..] == [1]),
        "{told:?}"
    );
    assert!(bench.hear(&mail).starts_with("{\"closed\":{\"id\":1"));
    // What is asked wrongly is answered too, and the connection stays.
    assert!(bench.say(&desktop, b"{\"ask\":\"press\",\"id\":99}\n").contains("error"));
    drop(mail);
    assert_eq!(bench.hear(&desktop), "{\"listening\":[]}\n");

    // A second one for the same session ends the first.
    let second = bench.desktop(ANN, 3);
    assert!(ended(&desktop));
    let other_session = bench.desktop(ANN, 4);
    assert!(!ended(&second));
    let sender = bench.connect(app(31, "org.example.mail", ANN));
    bench.say(&sender, HELLO);
    for stream in [&second, &other_session] {
        assert!(bench.hear(stream).contains("\"title\":\"Hello\""));
    }
}

#[test]
fn only_root_s_programs_speak_for_a_desktop() {
    let mut bench = Bench::new("not-a-desktop");
    for ask in [
        r#"{"ask":"desktop","account":1000,"session":3}"#,
        r#"{"ask":"forget","account":1001}"#,
        r#"{"ask":"clear-all"}"#,
        r#"{"ask":"seen"}"#,
        r#"{"ask":"full-screen","on":true}"#,
        r#"{"ask":"press","id":1}"#,
        r#"{"ask":"reply","id":1,"text":"x"}"#,
        r#"{"ask":"picture","id":1}"#,
    ] {
        let stream = bench.connect(program(7, "authd", ANN));
        let answer = bench.say(&stream, format!("{ask}\n").as_bytes());
        assert!(answer.starts_with("{\"error\":"), "{ask}: {answer}");
    }
}

#[test]
fn a_desktop_tells_its_own_person_alone_of_the_system_s_work() {
    let mut bench = Bench::new("desktop-rights");
    let bobs = bench.connect(program(7, "x", BOB));
    bench.say(&bobs, HELLO);
    let system = bench.connect(program(1, "authd", ROOT));
    bench.say(&system, b"{\"ask\":\"send\",\"title\":\"Update\",\"key\":\"k\"}\n");
    let desktop = bench.desktop(ANN, 3);
    let other = bench.desktop(BOB, 4);
    let ask = r#"{"ask":"send","title":"Copied","to":[1001],"urgency":"critical","key":"k","actions":[{"id":"open","label":"Open","does":{"open-folder":"/a"}}]}"#;
    let told = bench.say(&desktop, format!("{ask}\n").as_bytes());
    let told: Vec<Told> = told.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let [Told::Id(id), Told::Notification(note)] = &told[..] else { panic!("{told:?}") };
    assert_eq!((note.id, note.group(), note.urgency), (*id, Group::System, Urgency::Normal));
    assert_eq!(bench.hear(&other), "");
    // The same key is another one's of the system's, and of the other desktop.
    for (desktop, gone) in [(&other, false), (&desktop, true)] {
        let told = bench.say(desktop, b"{\"ask\":\"withdraw\",\"key\":\"k\"}\n");
        assert_eq!(told.contains("gone"), gone, "{told}");
    }
    for ask in [
        r#"{"ask":"send","title":"x","picture":{"kind":"png","bytes":9}}"#,
        r#"{"ask":"forget","account":1001}"#,
        r#"{"ask":"desktop","account":1001,"session":4}"#,
        r#"{"ask":"list"}"#,
        r#"{"ask":"answers"}"#,
    ] {
        let answer = bench.say(&desktop, format!("{ask}\n").as_bytes());
        assert!(answer.starts_with("{\"error\":"), "{ask}: {answer}");
        assert!(!ended(&desktop), "{ask}");
    }
    let root = bench.connect(program(7, "x", ROOT));
    assert_eq!(titles(&bench.say(&root, b"{\"ask\":\"list\"}\n")), ["Hello", "Update"]);
}

#[test]
fn a_desktop_that_asks_for_pictures_and_reads_none_holds_one_file_open() {
    let mut bench = Bench::new("asked");
    let desktop = bench.desktop(ANN, 3);
    let sender = bench.connect(program(7, "camera", ANN));
    let picture = png(900_000);
    let line =
        b"{\"ask\":\"send\",\"title\":\"P\",\"picture\":{\"kind\":\"png\",\"bytes\":900000}}\n";
    for part in [&line[..], &picture].concat().chunks(60_000) {
        bench.say(&sender, part);
    }
    bench.hear(&desktop);
    let asks = b"{\"ask\":\"picture\",\"id\":1}\n".repeat(ASKED_MAX + 40);
    let mut unread = &desktop;
    unread.write_all(&asks).unwrap();
    bench.turn(noon());
    let client = bench.notifyd.clients.iter().find(|client| client.desktop().is_some()).unwrap();
    let open = client.out.pieces.iter().filter(|piece| matches!(piece, Piece::Rest(..))).count();
    let waits = client.out.pieces.iter().filter(|piece| matches!(piece, Piece::Picture(..)));
    assert_eq!((open, waits.count()), (1, ASKED_MAX));
}

#[test]
fn one_that_reads_no_answer_is_cut_off_however_many_requests_come_at_once() {
    let mut bench = Bench::new("unread");
    // One that listens for answers may ask any number of things.
    let listens = b"{\"ask\":\"answers\"}\n";
    let set = bench.connect(program(7, "notifications", ANN));
    bench.say(&set, listens);
    for number in 0..200 {
        let app = format!("program/a-name-{number}");
        let change = format!(
            "{{\"ask\":\"set\",\"change\":{{\"show\":{{\"app\":\"{app}\",\"show\":\"off\"}}}}}}\n"
        );
        assert_eq!(bench.say(&set, change.as_bytes()), "\"done\"\n");
    }
    let mut unread = bench.connect(program(8, "x", ANN));
    bench.say(&unread, listens);
    let last = bench.notifyd.clients.len() - 1;
    unread.write_all(&b"{\"ask\":\"settings\"}\n".repeat(1000)).unwrap();
    bench.notifyd.serve(last, libc::POLLIN, noon());
    let client = &bench.notifyd.clients[last];
    let more = notifications::LINE_MAX;
    assert!(client.done && client.out.queued <= BEHIND_MAX + more, "{}", client.out.queued);
}

#[test]
fn a_second_desktop_of_an_account_takes_no_news_from_the_first() {
    let mut bench = Bench::new("two-desktops");
    let first = bench.desktop(ANN, 3);
    let set = b"{\"ask\":\"set\",\"change\":{\"do-not-disturb\":\"hour\"}}\n";
    bench.say(&first, set);
    bench.hear(&first);
    // It is over at the moment at which the second comes.
    let mut second = bench.connect(program(1, "authd", ROOT));
    second.write_all(b"{\"ask\":\"desktop\",\"account\":1000,\"session\":4}\n").unwrap();
    let last = bench.notifyd.clients.len() - 1;
    bench.notifyd.serve(last, libc::POLLIN, after(noon(), 3601));
    bench.turn(after(noon(), 3601));
    let mut told = Vec::new();
    read_all(&first, &mut told);
    let told = String::from_utf8(told).unwrap();
    assert!(told.contains("{\"settings\":"), "{told}");
}

#[test]
fn the_settings_are_an_account_s_own() {
    let mut bench = Bench::new("settings");
    let set = bench.connect(program(7, "notifications", ANN));
    let change = b"{\"ask\":\"set\",\"change\":{\"history\":\"session\"}}\n";
    assert_eq!(bench.say(&set, change), "\"done\"\n");
    let mut history = |user| {
        let stream = bench.connect(program(7, "notifications", user));
        let told = bench.say(&stream, b"{\"ask\":\"settings\"}\n");
        told.contains("\"history\":\"session\"")
    };
    assert!(history(ANN) && !history(BOB));
}

#[test]
fn who_follows_the_settings_hears_of_its_own_account_s_and_of_nothing_else() {
    let mut bench = Bench::new("follows-settings");
    let follow = b"{\"ask\":\"follow-settings\"}\n";
    let [anns, bobs] = [ANN, BOB].map(|user| bench.connect(program(7, "settings", user)));
    for stream in [&anns, &bobs] {
        assert!(bench.say(stream, follow).starts_with("{\"settings\":"));
    }
    let set = bench.connect(program(8, "notifications", ANN));
    let change = b"{\"ask\":\"set\",\"change\":{\"history\":\"session\"}}\n";
    assert_eq!(bench.say(&set, change), "\"done\"\n");
    let told = bench.hear(&anns);
    assert!(told.contains("\"history\":\"session\"") && told.lines().count() == 1, "{told}");
    assert_eq!(bench.hear(&bobs), "");
    // A notification is not for it.
    let sender = bench.connect(program(7, "x", ANN));
    bench.say(&sender, HELLO);
    let told = bench.hear(&anns);
    assert!(told.lines().all(|line| line.starts_with("{\"settings\":")), "{told}");
    // It asks for no more, and one that asked for something else cannot.
    assert_eq!(bench.say(&bobs, change), "");
    let desktop = bench.desktop(ANN, 3);
    assert!(bench.say(&desktop, follow).starts_with("{\"error\":"));
}

#[test]
fn an_answer_goes_to_who_sent_it_and_waits_for_an_app_that_is_not_there() {
    let mut bench = Bench::new("answers");
    let desktop = bench.desktop(ANN, 3);
    let listener = |bench: &mut Bench, sender| {
        let stream = bench.connect(sender);
        (bench.say(&stream, b"{\"ask\":\"answers\"}\n"), stream)
    };
    let mail = |user| app(31, "org.example.mail", user);
    let (_, bobs) = listener(&mut bench, mail(BOB));
    let (_, evil) = listener(&mut bench, app(32, "org.example.evil", ANN));
    let send = b"{\"ask\":\"send\",\"title\":\"Mail\",\"open\":\"show\"}\n";
    let press = |bench: &mut Bench| {
        let sender = bench.connect(mail(ANN));
        let sent = bench.say(&sender, send);
        let id = sent.trim().trim_start_matches("{\"id\":").trim_end_matches('}').to_owned();
        bench.hear(&desktop);
        let press = format!("{{\"ask\":\"press\",\"id\":{id}}}\n");
        assert!(bench.say(&desktop, press.as_bytes()).starts_with("\"done\"\n"));
        format!("{{\"answer\":{{\"id\":{id},\"action\":\"show\"}}}}\n")
    };
    let answer = press(&mut bench);
    let (told, app) = listener(&mut bench, mail(ANN));
    assert_eq!(told, format!("\"done\"\n{answer}"));
    let answer = press(&mut bench);
    assert_eq!(bench.hear(&app), answer);
    assert_eq!((bench.hear(&bobs), bench.hear(&evil)), (String::new(), String::new()));
}

#[test]
fn a_picture_comes_after_its_line_and_the_desktop_gets_it_whole() {
    let mut bench = Bench::new("picture");
    let desktop = bench.desktop(ANN, 3);
    let picture = png(100_000);
    let line = |kind: &str, bytes: usize| {
        let picture = format!("{{\"kind\":\"{kind}\",\"bytes\":{bytes}}}");
        format!("{{\"ask\":\"send\",\"title\":\"Photo\",\"picture\":{picture}}}\n").into_bytes()
    };
    let sender = bench.connect(app(31, "org.example.camera", ANN));
    bench.say(&sender, b"{\"ask\":\"answers\"}\n");
    // Each picture is taken off the connection, also a refused one's, so
    // that the next line is read as one.
    let mut sent = Vec::new();
    for (kind, title) in [("png", "Photo"), ("jpeg", "Photo"), ("png", ""), ("png", "Photo")] {
        let line = String::from_utf8(line(kind, picture.len())).unwrap();
        sent.extend(line.replace("Photo", title).into_bytes());
        sent.extend(&picture);
    }
    let mut answers = String::new();
    for part in sent.chunks(60_000) {
        answers += &bench.say(&sender, part);
    }
    let kinds: Vec<&str> = answers.lines().map(|line| &line[2..4]).collect();
    assert_eq!(kinds, ["id", "er", "er", "id"], "{answers}");

    bench.hear(&desktop);
    (&desktop).write_all(b"{\"ask\":\"picture\",\"id\":1}\n").unwrap();
    let mut told =
        format!("{{\"picture\":{{\"id\":1,\"bytes\":{}}}}}\n", picture.len()).into_bytes();
    told.extend(&picture);
    assert!(bench.hear_bytes(&desktop) == told);
    let none = bench.say(&desktop, b"{\"ask\":\"picture\",\"id\":77}\n");
    assert_eq!(none, "{\"picture\":{\"id\":77,\"bytes\":0}}\n");
    // One that is too large is not waited for.
    let greedy = bench.connect(app(32, "org.example.greedy", ANN));
    assert!(bench.say(&greedy, &line("png", 2 << 20)).contains("error"));
    assert!(ended(&greedy));
}

#[test]
fn one_picture_of_an_account_comes_at_a_time_and_one_that_never_does_ends_its_connection() {
    let mut bench = Bench::new("picture-turns");
    let line = b"{\"ask\":\"send\",\"title\":\"P\",\"picture\":{\"kind\":\"png\",\"bytes\":64}}\n";
    let connect = |bench: &mut Bench, process, user| {
        let stream = bench.connect(app(process, &format!("org.example.a{process}"), user));
        (&stream).write_all(line).unwrap();
        bench.turn(noon());
        stream
    };
    let never = connect(&mut bench, 1, ANN);
    let next = connect(&mut bench, 2, ANN);
    let bobs = connect(&mut bench, 3, BOB);
    assert!(bench.say(&bobs, &png(64)).contains("\"id\""));
    // Its bytes stay in the socket until it is its turn.
    assert_eq!(bench.say(&next, &png(64)), "");
    bench.turn(after(noon(), 4));
    assert_eq!(bench.hear(&next), "");
    bench.turn(after(noon(), 5));
    assert!(ended(&never));
    bench.turn(after(noon(), 6));
    assert!(bench.hear(&next).contains("\"id\""));

    // Eight of them in all.
    let many: Vec<_> = (0..10).map(|user| connect(&mut bench, 10, 2000 + user)).collect();
    let receives = |bench: &Bench| {
        let clients = bench.notifyd.clients.iter();
        clients.filter(|client| client.incoming.is_some() && client.is_read()).count()
    };
    assert_eq!((many.len(), receives(&bench)), (10, PICTURES_MAX));
}

#[test]
fn an_app_that_sends_no_picture_again_and_again_holds_up_another_s_for_one_turn() {
    let mut bench = Bench::new("fair-turns");
    let line = b"{\"ask\":\"send\",\"title\":\"P\",\"picture\":{\"kind\":\"png\",\"bytes\":64}}\n";
    let connect = |bench: &mut Bench, process, id: &str| {
        let stream = bench.connect(app(process, id, ANN));
        (&stream).write_all(line).unwrap();
        bench.turn(noon());
        stream
    };
    let never: Vec<_> =
        (0..5).map(|process| connect(&mut bench, process, "org.example.evil")).collect();
    let good = connect(&mut bench, 9, "org.example.camera");
    (&good).write_all(&png(64)).unwrap();
    bench.turn(after(noon(), 5));
    bench.turn(after(noon(), 5));
    assert!(ended(&never[0]) && !ended(&never[1]));
    assert!(bench.hear(&good).contains("\"id\""));
}

#[test]
fn one_app_does_not_take_all_of_its_account_s_places() {
    let mut bench = Bench::new("one-app");
    let mut named = |process, id: &str| {
        let sender = Sender { app: None, ..app(process, "", ANN) };
        let stream = bench.connect(sender);
        let last = bench.notifyd.clients.len() - 1;
        let app = App { id: id.into(), may_be_critical: false };
        bench.notifyd.named(last, Some(app), noon());
        let refused = bench.say(&stream, b"{\"ask\":\"answers\"}\n").contains("from one app");
        (refused, stream)
    };
    let mut open = Vec::new();
    for number in 0..CLIENTS_PER_APP as u64 {
        let (refused, stream) = named(number, "org.example.evil");
        assert!(!refused, "{number}");
        open.push(stream);
    }
    assert!(named(100, "org.example.evil").0);
    assert!(!named(101, "org.example.mail").0);
}

#[test]
fn one_process_and_one_account_have_so_many_connections_and_root_s_places_are_kept() {
    let mut bench = Bench::new("limits");
    let mut open = Vec::new();
    let refused = |bench: &mut Bench, sender| {
        let stream = bench.connect(sender);
        let refused = bench.hear(&stream).contains("error");
        (refused, stream)
    };
    for number in 0..CLIENTS_PER_ACCOUNT as u64 {
        let (no, stream) = refused(&mut bench, program(number / 8, "x", ANN));
        assert!(!no, "{number}");
        open.push(stream);
        if number == 7 {
            assert!(refused(&mut bench, program(0, "x", ANN)).0, "a ninth of one process");
        }
    }
    assert!(refused(&mut bench, program(99, "x", ANN)).0, "of one account");
    for number in open.len() as u64..(CLIENTS_MAX - ROOTS_CLIENTS) as u64 {
        let user = 2000 + u32::try_from(number / 8).unwrap();
        let (no, stream) = refused(&mut bench, program(1000 + number / 8, "x", user));
        assert!(!no, "{number}");
        open.push(stream);
    }
    assert!(refused(&mut bench, program(5000, "x", BOB)).0);
    let (no, stream) = refused(&mut bench, program(6000, "authd", ROOT));
    assert!(!no);
    open.push(stream);
}

#[test]
fn a_follower_that_does_not_read_is_cut_off_and_a_desktop_s_list_waits_for_it() {
    let mut bench = Bench::new("behind");
    let body = "x".repeat(1000);
    let send = format!("{{\"ask\":\"send\",\"title\":\"t\",\"body\":\"{body}\"}}\n");
    let follower = bench.connect(program(7, "x", ANN));
    bench.say(&follower, FOLLOW);
    // The sockets take some, and notifyd holds so much and no more.
    let mut most = 0;
    for number in 0..640 {
        let sender = bench.connect(program(100 + number, &format!("s{}", number % 64), ANN));
        bench.say(&sender, send.as_bytes());
        let queued = bench.notifyd.clients.iter().map(|client| client.out.queued).max();
        most = most.max(queued.unwrap_or(0));
    }
    assert!(most > BEHIND_MAX / 2 && most <= BEHIND_MAX, "{most}");
    assert!(bench.notifyd.clients.is_empty(), "it was cut off");

    // A desktop's list is rendered as it reads.
    let desktop = bench.connect(program(1, "authd", ROOT));
    (&desktop).write_all(b"{\"ask\":\"desktop\",\"account\":1000,\"session\":3}\n").unwrap();
    bench.turn(noon());
    let client = &bench.notifyd.clients[0];
    assert!(client.out.queued < 4096 && !client.out.pieces.is_empty());
    let told = bench.hear(&desktop);
    assert_eq!(told.matches("\"title\":\"t\"").count(), notifications::KEPT);
    assert!(told.ends_with("\"ready\"\n"));
    // One that reads nothing for five seconds is dropped.
    let stuck = bench.connect(program(1, "authd", ROOT));
    (&stuck).write_all(b"{\"ask\":\"desktop\",\"account\":1000,\"session\":4}\n").unwrap();
    bench.turn(noon());
    bench.turn(after(noon(), 5));
    assert_eq!(bench.notifyd.clients.len(), 1);
}

/// A connection of an app's that bundled is being asked about, and bundled's
/// end.
fn unnamed(bench: &mut Bench) -> (UnixStream, UnixStream) {
    let sender = Sender { app: None, ..app(31, "", ANN) };
    let stream = bench.connect(sender);
    let (link, bundled) = UnixStream::pair().unwrap();
    link.set_nonblocking(true).unwrap();
    let naming = Naming { link, came: Vec::new(), left: 2, by: noon().now + NAMING_TIME };
    let client = bench.notifyd.clients.last_mut().unwrap();
    (client.stage, client.send_by) = (Stage::Unnamed(naming), None);
    (stream, bundled)
}

#[test]
fn an_app_goes_by_the_name_that_bundled_gives_it_and_waits_for_it_unread() {
    let mut bench = Bench::new("named");
    let root = bench.connect(program(1, "consoled", ROOT));
    bench.say(&root, FOLLOW);
    let critical = b"{\"ask\":\"send\",\"title\":\"Alarm\",\"urgency\":\"critical\"}\n";
    let mut sent = |answers: &str| {
        let (stream, mut bundled) = unnamed(&mut bench);
        assert_eq!(bench.say(&stream, critical), "", "it is not read yet");
        bundled.write_all(answers.as_bytes()).unwrap();
        bench.notifyd.serve(1, libc::POLLIN, noon());
        assert!(bench.hear(&stream).contains("\"id\""), "{answers}");
        let note: Notification = serde_json::from_str(bench.hear(&root).trim()).unwrap();
        (note.bundle, note.urgency)
    };
    let key = SecretKey::generate(&[7; 40]).unwrap().public().encoded();
    let no = Answer::Error("process 31 is no app that authd started".into()).bytes();
    let no = String::from_utf8(no).unwrap();
    let run = format!("{no}run\torg.example.clock@2\t{key}\tlaunched\t2.0\tcritical\n");
    assert_eq!(sent(&run), (Some("org.example.clock".into()), Urgency::Critical));
    let run = format!("run\torg.example.clock\t{key}\tlaunched\t2.0\n");
    assert_eq!(sent(&run), (Some("org.example.clock".into()), Urgency::Normal));
    // The app of another maker that has the ID of a removed one is its own.
    let run = format!("run\torg.example.clock@2\t{key}\tlaunched\t2.0\tmaker-1\n");
    assert_eq!(sent(&run), (Some("org.example.clock~2".into()), Urgency::Normal));
    // The first process of the lineage is no app, nor is the one that
    // started it.
    assert_eq!(sent(&no.repeat(2)), (None, Urgency::Normal));
    assert_eq!(sent("what is this\n"), (None, Urgency::Normal));
}

#[test]
fn an_app_that_bundled_does_not_name_in_time_is_a_program() {
    let mut bench = Bench::new("unnamed");
    let (stream, _bundled) = unnamed(&mut bench);
    assert_eq!(bench.say(&stream, HELLO), "");
    assert_eq!(bench.notifyd.wakes(noon()), Some(noon().now + NAMING_TIME));
    bench.turn(after(noon(), 2));
    bench.turn(after(noon(), 2));
    assert!(bench.hear(&stream).contains("\"id\""));
    let list = bench.connect(program(7, "x", ANN));
    let kept = bench.say(&list, b"{\"ask\":\"list\"}\n");
    let kept: Notification = serde_json::from_str(kept.trim()).unwrap();
    assert_eq!((kept.bundle.as_deref(), kept.from().as_str()), (None, "unknown app (main)"));
}

#[test]
fn an_account_that_is_forgotten_has_no_connection_left() {
    let mut bench = Bench::new("forget");
    let anns = bench.connect(program(7, "x", ANN));
    bench.say(&anns, FOLLOW);
    let desktop = bench.desktop(ANN, 3);
    let bobs = bench.connect(program(8, "x", BOB));
    bench.say(&bobs, FOLLOW);
    let sender = bench.connect(program(9, "x", ANN));
    bench.say(&sender, HELLO);
    let authd = bench.connect(program(1, "authd", ROOT));
    assert_eq!(bench.say(&authd, b"{\"ask\":\"forget\",\"account\":1000}\n"), "\"done\"\n");
    bench.hear(&anns);
    bench.hear(&desktop);
    assert!(ended(&anns) && ended(&desktop) && !ended(&bobs));
    let root = bench.connect(program(1, "x", ROOT));
    assert_eq!(bench.say(&root, b"{\"ask\":\"list\"}\n"), "");
}
