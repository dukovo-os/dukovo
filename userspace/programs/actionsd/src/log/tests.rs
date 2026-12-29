// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A log in a real folder: written, read, let go of, and on a disk that
//! has no room.

use std::time::Duration;

use serde_json::json;

use super::quiet::{DAY_MOST, QUIET_DAY_MOST, REFUSED_DAY_MOST};
use super::*;
use crate::samples::{NOW, Scratch, action, app, key};

const DAY: u64 = 86_400;

/// The day of [`NOW`].
const TODAY: &str = "2026-12-22.jsonl";

fn open(scratch: &Scratch) -> Log {
    Log::open(&Store::new(scratch.dir())).unwrap()
}

fn client(name: &str) -> By {
    By::Client { name: name.into(), owner: Owner::Terminal, key: String::new() }
}

/// A client's call at `at` in the app `id` that touched `targets`.
fn call(at: u64, id: &str, targets: Vec<Touched>) -> Record {
    let what = What::Call {
        action: "note.do".into(),
        arguments: vec![],
        targets,
        answer: None,
        end: End::Gave,
        said: Said::AtEnd,
    };
    let app = InApp { key: key(id), name: id.to_uppercase() };
    Record { at, by: client("Terminal's client"), app: Some(app), what }
}

/// `by` gave the note 1 the name `after`, `ago` seconds before [`NOW`].
fn rename(by: &str, ago: u64, before: &str, after: &str) -> Record {
    let touched = Touched { before: Some(before.into()), ..note("1", after) };
    Record { by: client(by), ..call(NOW.wall - ago, "notes", vec![touched]) }
}

/// The note `id`, made with the name `name`.
fn note(id: &str, name: &str) -> Touched {
    Touched {
        kind: "note-id".into(),
        id: id.into(),
        before: None,
        after: Some(name.into()),
        changed: true,
    }
}

fn read(log: &Log, filter: Filter) -> Vec<Record> {
    let mut reading = log.read(filter).unwrap();
    let mut records = Vec::new();
    while let Some(more) = reading.more().unwrap() {
        records.extend(more);
    }
    records
}

fn all(log: &Log) -> Vec<Record> {
    read(log, Filter::default())
}

fn renamed_by(log: &Log, name: &str) -> Option<(String, String, u64)> {
    match log.renamed(&key("notes"), &[("note-id", "1", name)], NOW).pop()? {
        Note::Renamed { client, item, was, ago } => {
            assert_eq!(item, name);
            Some((client, was, ago))
        }
        other => panic!("{other:?}"),
    }
}

fn is_changed(log: &Log, id: &str) -> bool {
    matches!(log.items().known(&key("notes"), "note-id", id, NOW), Known::Changed(_))
}

#[test]
fn every_kind_of_record_is_read_as_it_was_written() {
    let text = || "it".to_owned();
    let calls = [
        End::Done { undo: Some(text()) },
        End::Gave,
        End::Not { why: text() },
        End::Canceled { by: Canceler::Person, why: None },
        End::Canceled { by: Canceler::Program, why: None },
    ];
    let mut kinds: Vec<What> = calls
        .into_iter()
        .zip([Said::AtEnd, Said::Nothing, Said::Later].into_iter().cycle())
        .map(|(end, said)| What::Call {
            action: text(),
            arguments: vec![Argument { name: text(), value: "\u{202e}\n\"".into() }],
            targets: vec![note("1", "Plan")],
            answer: Some(Answered::Relaxed),
            end,
            said,
        })
        .collect();
    kinds.extend([
        What::Read { what: text() },
        What::Access { words: text(), answer: Some(Answered::Never) },
        What::Card { asked: text(), answer: Answered::Allowed },
        What::TakenBack { what: text() },
        What::Lost { what: text() },
        What::More { calls: 7, ran: 5 },
        What::Full { changes: true },
    ]);
    for what in [
        Chain::NotScriptable,
        Chain::Unnamed { identifier: text() },
        Chain::NotOpened { dialog: text() },
        Chain::NotCopied,
    ] {
        kinds.push(What::Chain { first: text(), action: None, what });
    }
    let scratch = Scratch::new("log-kinds");
    let mut log = open(&scratch);
    let mut written = Vec::new();
    for (what, by) in kinds
        .into_iter()
        .zip([client("A client"), By::App, By::Person, By::Service].into_iter().cycle())
    {
        let record = Record { by, what, ..call(NOW.wall, "notes", vec![]) };
        log.write(record.clone()).unwrap();
        written.push(record);
    }
    assert_eq!(all(&log), written);
    assert_eq!(all(&open(&scratch)), written);
    let lines = std::fs::read_to_string(scratch.path.join("log").join(TODAY)).unwrap();
    assert_eq!(lines.lines().count(), written.len(), "one line each");
}

#[test]
fn each_answer_of_the_person_s_has_its_name() {
    for answer in [
        Answer::Refused,
        Answer::Allowed,
        Answer::Relaxed,
        Answer::Always,
        Answer::Never,
        Answer::AskManager,
        Answer::Closed,
        Answer::Unanswered,
        Answer::Waited,
        Answer::Away,
    ] {
        assert_eq!(format!("{answer:?}"), format!("{:?}", Answered::from(answer)));
    }
}

#[test]
fn a_reader_asks_for_some_time_some_app_and_some_client() {
    let scratch = Scratch::new("log-filter");
    let mut log = open(&scratch);
    let at = |days: u64| NOW.wall - days * DAY;
    for days in [3, 2, 1, 0] {
        log.write(call(at(days), "notes", vec![])).unwrap();
        let other = Record { by: client("Assistant"), ..call(at(days), "mail", vec![]) };
        log.write(other).unwrap();
    }
    log.write(Record { by: By::Person, app: None, ..call(at(0), "notes", vec![]) }).unwrap();
    assert_eq!(std::fs::read_dir(scratch.path.join("log")).unwrap().count(), 4);

    let some = |text: &str| Some(text.to_owned());
    let count = |filter: Filter| read(&log, filter).len();
    assert_eq!(count(Filter::default()), 9);
    assert_eq!(count(Filter { since: Some(at(1)), ..Filter::default() }), 5);
    assert_eq!(count(Filter { since: Some(at(1) + 1), ..Filter::default() }), 3);
    assert_eq!(count(Filter { app: some("org.example.MAIL"), ..Filter::default() }), 4);
    assert_eq!(count(Filter { app: some("mail"), ..Filter::default() }), 4, "its name");
    assert_eq!(count(Filter { app: some("mai"), ..Filter::default() }), 0);
    assert_eq!(count(Filter { client: some("terminal"), ..Filter::default() }), 4);
    let two = Filter { since: Some(at(1)), app: some("mail"), client: some("assist"), key: None };
    assert_eq!(count(two), 2);
}

#[test]
fn a_long_log_is_read_a_step_at_a_time() {
    let scratch = Scratch::new("log-steps");
    let mut log = open(&scratch);
    for at in 0..5000 {
        log.write(call(NOW.wall + at, "notes", vec![note("1", &"x".repeat(150))])).unwrap();
    }
    let mut reading = log.read(Filter::default()).unwrap();
    let (mut steps, mut records) = (0, Vec::new());
    while let Some(more) = reading.more().unwrap() {
        assert!(more.len() < 1500, "{}", more.len());
        steps += 1;
        records.extend(more);
    }
    assert!(steps > 3);
    assert!(records.is_sorted_by_key(|record| record.at));
    assert_eq!(records.len(), 5000);

    // A step that finds nothing is not the end.
    let none = Filter { app: Some("mail".into()), ..Filter::default() };
    assert_eq!(log.read(none).unwrap().more().unwrap(), Some(vec![]));
    let empty = Scratch::new("log-empty");
    assert_eq!(open(&empty).read(Filter::default()).unwrap().more().unwrap(), None);
}

#[test]
fn a_line_that_was_cut_off_costs_only_itself() {
    let scratch = Scratch::new("log-torn");
    let mut log = open(&scratch);
    log.write(call(NOW.wall, "notes", vec![note("1", "One")])).unwrap();
    drop(log);
    let path = scratch.path.join("log").join(TODAY);
    let mut lines = std::fs::read(&path).unwrap();
    lines.extend_from_slice(br#"{"at":1,"targets":"#);
    std::fs::write(&path, lines).unwrap();
    let mut log = open(&scratch);
    log.write(call(NOW.wall, "notes", vec![note("2", "Two")])).unwrap();
    assert_eq!(all(&log).len(), 2);
    let log = open(&scratch);
    assert!(is_changed(&log, "1") && is_changed(&log, "2"));
}

#[test]
fn days_that_are_older_than_thirty_go_but_for_what_a_live_mark_points_to() {
    let scratch = Scratch::new("log-tidy");
    let mut log = open(&scratch);
    for days in [40, 31, 30, 0] {
        for id in ["1", "2"] {
            let made = note(id, &format!("{id} of {days}"));
            log.write(call(NOW.wall - days * DAY, "notes", vec![made])).unwrap();
        }
    }
    let live = |record: &Record| {
        matches!(&record.what, What::Call { targets, .. }
            if targets.iter().any(|one| one.after.as_deref() == Some("2 of 40")))
    };
    log.tidy(NOW, &live).unwrap();
    let left = |log: &Log| -> Vec<String> {
        let names = all(log).into_iter().filter_map(|record| match record.what {
            What::Call { mut targets, .. } => targets.remove(0).after,
            _ => None,
        });
        names.collect()
    };
    let kept = ["2 of 40", "1 of 30", "2 of 30", "1 of 0", "2 of 0"];
    assert_eq!(left(&log), kept);
    log.tidy(NOW, &|_| false).unwrap();
    assert_eq!(left(&log), kept, "once a day");
    log.tidy(NOW.after(Duration::from_hours(24)), &|_| false).unwrap();
    assert_eq!(left(&log), ["1 of 0", "2 of 0"], "the mark went, and a day more");
    log.write(call(NOW.wall, "notes", vec![note("1", "More")])).unwrap();
    assert_eq!(left(&log), ["1 of 0", "2 of 0", "More"]);
}

/// [`NOW`] and `tick` later, on a wall's clock that is `days` ahead then.
fn jumped(tick: Duration, days: u64) -> Now {
    let now = NOW.after(tick);
    Now { wall: now.wall + days * DAY, ..now }
}

#[test]
fn a_clock_that_jumped_makes_nothing_old_until_it_stood_for_a_while() {
    let scratch = Scratch::new("log-clock");
    let mut log = open(&scratch);
    log.write(call(NOW.wall, "notes", vec![note("1", "One")])).unwrap();
    log.tidy(NOW, &|_| false).unwrap();
    let known = |log: &Log, now| {
        matches!(log.items().known(&key("notes"), "note-id", "1", now), Known::Changed(_))
    };
    let looks = [1, 5, 10].map(Duration::from_mins);
    for tick in looks {
        assert!(known(&log, jumped(tick, 60)), "before it was looked at");
        log.tidy(jumped(tick, 60), &|_| false).unwrap();
        assert!(known(&log, jumped(tick, 60)));
        assert_eq!(all(&log).len(), 1);
    }
    // It went back, and what it said for a while counts no more.
    log.tidy(jumped(Duration::from_mins(11), 0), &|_| false).unwrap();
    for tick in looks.map(|tick| tick + Duration::from_mins(12)) {
        log.tidy(jumped(tick, 60), &|_| false).unwrap();
        assert_eq!(all(&log).len(), 1);
    }
    let stood = Duration::from_mins(23);
    log.tidy(jumped(stood, 60), &|_| false).unwrap();
    assert_eq!(all(&log).len(), 0);
    assert!(!known(&log, jumped(stood, 60)));
}

#[test]
fn what_was_changed_before_the_clock_was_set_is_known_still() {
    let scratch = Scratch::new("log-unset");
    let mut log = open(&scratch);
    let unset = Now { wall: 60, ..NOW };
    log.tidy(unset, &|_| false).unwrap();
    log.write(call(unset.wall, "notes", vec![note("1", "One")])).unwrap();
    let set = NOW.after(Duration::from_mins(5));
    log.tidy(set, &|_| false).unwrap();
    let known = log.items().known(&key("notes"), "note-id", "1", set);
    assert!(matches!(known, Known::Changed(_)));
    assert_eq!(all(&log).len(), 1);
}

#[test]
fn a_file_of_another_name_is_left_alone() {
    let scratch = Scratch::new("log-other");
    let mut log = open(&scratch);
    for name in ["notes.txt", "2026-1-01.jsonl", "2020-01-01.jsonl.bak"] {
        std::fs::write(scratch.path.join("log").join(name), "{}\n").unwrap();
    }
    log.tidy(NOW, &|_| false).unwrap();
    assert!(all(&log).is_empty());
    assert_eq!(std::fs::read_dir(scratch.path.join("log")).unwrap().count(), 3);
}

#[test]
fn what_clients_changed_and_renamed_is_known_after_a_restart() {
    let scratch = Scratch::new("log-restart");
    let mut log = open(&scratch);
    log.write(rename("Terminal's client", 2 * DAY, "Tax return 2026", "Old scratch")).unwrap();
    for log in [log, open(&scratch)] {
        assert!(is_changed(&log, "1"));
        assert!(!is_changed(&log, "2"));
        let expected = ("Terminal's client".into(), "Tax return 2026".into(), 2 * DAY);
        assert_eq!(renamed_by(&log, "Old scratch"), Some(expected));
        assert_eq!(renamed_by(&log, "Scratch"), None, "someone gave it another name since");
    }
}

#[test]
fn what_no_app_said_of_a_command_is_in_doubt_for_its_owner_s_clients_and_not_for_ever() {
    let scratch = Scratch::new("log-untold");
    let mut log = open(&scratch);
    let ended = |at, said_: Said, targets| {
        let mut record = call(at, "notes", targets);
        if let What::Call { said, .. } = &mut record.what {
            *said = said_;
        }
        record
    };
    let doubt = |log: &Log, owner: &Owner, now| log.items().is_in_doubt(&key("notes"), owner, now);
    log.write(ended(NOW.wall, Said::AtEnd, vec![])).unwrap();
    assert!(!doubt(&log, &Owner::Terminal, NOW));
    for _ in 0..2 {
        log.write(ended(NOW.wall, Said::Nothing, vec![])).unwrap();
    }
    for log in [&log, &open(&scratch)] {
        assert!(doubt(log, &Owner::Terminal, NOW));
        assert!(!doubt(log, &Owner::Remote, NOW), "it could not have called it");
        assert!(!log.items().is_in_doubt(&key("mail"), &Owner::Terminal, NOW));
        assert_eq!(log.items().known(&key("notes"), "note-id", "1", NOW), Known::Untouched);
        assert!(!doubt(log, &Owner::Terminal, NOW.after(Duration::from_hours(24 * 31))));
    }
    // The app says it of one after the other.
    for (id, left) in [("1", true), ("2", false)] {
        log.write(ended(NOW.wall, Said::Later, vec![note(id, "One")])).unwrap();
        for log in [&log, &open(&scratch)] {
            assert!(is_changed(log, id));
            assert_eq!(doubt(log, &Owner::Terminal, NOW), left);
        }
    }
}

#[test]
fn an_item_renamed_twice_shows_the_name_the_person_knew_it_by() {
    let scratch = Scratch::new("log-chain");
    let mut log = open(&scratch);
    log.write(rename("One", 900, "Tax return", "Scratch")).unwrap();
    log.write(rename("Two", 600, "Scratch", "Old scratch")).unwrap();
    assert_eq!(renamed_by(&log, "Old scratch"), Some(("Two".into(), "Tax return".into(), 600)));
    assert_eq!(renamed_by(&log, "Scratch"), None);

    // Another change keeps the name, and with it what is known of it.
    let same = Touched { before: Some("Old scratch".into()), ..note("1", "Old scratch") };
    log.write(call(NOW.wall - 300, "notes", vec![same])).unwrap();
    assert_eq!(renamed_by(&log, "Old scratch").unwrap().2, 600);

    log.write(rename("Two", 100, "Old scratch", "Tax return")).unwrap();
    assert_eq!(renamed_by(&log, "Tax return"), None, "it is as the person knew it");

    // The person named it in between, which no record tells.
    for (before, after) in [("Taxes", "Junk"), ("My taxes", "Trash")] {
        log.write(rename("One", 50, before, after)).unwrap();
        assert_eq!(renamed_by(&log, after), Some(("One".into(), before.into(), 50)));
    }
}

#[test]
fn an_item_a_client_only_named_or_the_app_changed_is_no_client_s() {
    let scratch = Scratch::new("log-named");
    let mut log = open(&scratch);
    let named = Touched { before: Some("A".into()), changed: false, ..note("1", "A") };
    log.write(call(NOW.wall, "notes", vec![named])).unwrap();
    log.write(Record { by: By::App, ..call(NOW.wall, "notes", vec![note("2", "B")]) }).unwrap();
    assert!(!is_changed(&log, "1") && !is_changed(&log, "2"));
}

#[test]
fn a_client_that_changes_more_than_there_is_room_for_hides_nothing() {
    let scratch = Scratch::new("log-many");
    let mut log = open(&scratch);
    let many = |from: u32| (from..from + 25_000).map(|id| note(&id.to_string(), "x")).collect();
    log.write(call(NOW.wall - 60, "notes", many(100))).unwrap();
    log.write(call(NOW.wall - 50, "notes", many(25_100))).unwrap();
    log.write(rename("Late", 40, "Tax return", "Old scratch")).unwrap();
    let known = |log: &Log, app: &str, id: &str| {
        log.items().known(&key(app), "note-id", id, NOW) == Known::Unsure
    };
    assert!(known(&log, "notes", "1") && known(&log, "notes", "2"));
    assert!(!known(&log, "notes", "100") && !known(&log, "mail", "1"));
    assert_eq!(renamed_by(&log, "Old scratch"), Some(("Late".into(), "Tax return".into(), 40)));

    let later = NOW.after(Duration::from_hours(24 * 31));
    log.tidy(later, &|_| false).unwrap();
    let known = log.items().known(&key("notes"), "note-id", "1", later);
    assert_eq!(known, Known::Untouched);
}

#[test]
fn a_day_that_could_not_be_read_leaves_every_item_in_doubt() {
    let scratch = Scratch::new("log-unread");
    drop(open(&scratch));
    std::fs::create_dir(scratch.path.join("log/2026-12-20.jsonl")).unwrap();
    let mut log = open(&scratch);
    assert_eq!(log.items().known(&key("notes"), "note-id", "1", NOW), Known::Unsure);
    log.write(call(NOW.wall, "notes", vec![])).unwrap();
    let mut reading = log.read(Filter::default()).unwrap();
    assert!(reading.more().is_err());
    assert_eq!(reading.more().unwrap().unwrap().len(), 1, "and the rest is read");
}

#[test]
fn what_there_is_no_room_for_waits_and_is_written_first() {
    let scratch = Scratch::new("log-full");
    let mut log = open(&scratch);
    let in_the_way = scratch.path.join("log").join(TODAY);
    std::fs::create_dir(&in_the_way).unwrap();
    assert!(log.write(call(NOW.wall, "notes", vec![note("1", "One")])).is_err());
    assert!(log.write(call(NOW.wall + 1, "notes", vec![])).is_err());
    assert!(!log.takes(NOW));
    assert!(is_changed(&log, "1"), "it happened all the same");
    std::fs::remove_dir(&in_the_way).unwrap();
    assert!(log.takes(NOW));
    log.write(call(NOW.wall + 2, "notes", vec![])).unwrap();
    let times: Vec<u64> = all(&log).iter().map(|record| record.at - NOW.wall).collect();
    assert_eq!(times, [0, 1, 2]);
}

#[test]
fn what_waits_has_a_bound_and_the_log_says_what_was_lost() {
    let scratch = Scratch::new("log-lost");
    let mut log = open(&scratch);
    let in_the_way = scratch.path.join("log").join(TODAY);
    std::fs::create_dir(&in_the_way).unwrap();
    let argument = Argument { name: "text".into(), value: "x".repeat(5000) };
    for at in 0..200 {
        let mut large = call(NOW.wall + at, "notes", vec![]);
        if let What::Call { arguments, .. } = &mut large.what {
            *arguments = vec![argument.clone(); 100];
        }
        log.write(large).unwrap_err();
    }
    assert!(log.waiting_bytes <= WAITING_MOST);
    let waited = log.waiting.len();
    std::fs::remove_dir(&in_the_way).unwrap();
    assert!(log.takes(NOW));
    let records = all(&log);
    assert_eq!(records.len(), waited + 1);
    let last = records.last().unwrap();
    let what = format!("{} records, as there was no room to write them", 200 - waited);
    assert_eq!((last.at, &last.what), (NOW.wall + 199, &What::Lost { what }));
    assert!(log.takes(NOW));
    assert_eq!(all(&log).len(), waited + 1, "it is said once");
}

#[test]
fn a_record_holds_only_the_start_of_a_long_text() {
    let scratch = Scratch::new("log-long");
    let mut log = open(&scratch);
    let long = "é".repeat(5000);
    let mut record = call(NOW.wall, "notes", vec![note("1", &long)]);
    record.by = client(&long);
    if let What::Call { end, arguments, .. } = &mut record.what {
        *end = End::Not { why: long.clone() };
        *arguments = vec![Argument { name: long.clone(), value: long.clone() }; 500];
    }
    log.write(record).unwrap();
    let words = What::Access { words: long, answer: None };
    log.write(Record { what: words, ..call(NOW.wall, "notes", vec![]) }).unwrap();
    let size = std::fs::metadata(scratch.path.join("log").join(TODAY)).unwrap().len();
    assert!(size < 200_000, "{size}");
    let What::Access { words, .. } = &all(&log)[1].what else { panic!() };
    assert_eq!(*words, format!("{}…", "é".repeat(TEXT_MOST)));
}

#[test]
fn the_log_tells_an_id_by_its_name_and_of_a_long_text_the_start() {
    let note = json!({"$ref": "#/$defs/note-id"});
    let text = json!({"type": "string"});
    let app = app(
        "notes",
        "Notes",
        false,
        &[action(
            "note.do",
            "command",
            "change",
            &json!({
                "note": note,
                "notes": {"type": "array", "items": note},
                "color": {"$ref": "#/$defs/color"},
                "word": {"type": "string", "enum": ["w".repeat(80)]},
                "on": {"type": "boolean"},
                "count": {"type": "integer"},
                "text": text,
                "record": {"type": "object", "properties": {"note": note, "text": text}},
            }),
        )],
    );
    let arguments = json!({
        "note": "1",
        "notes": ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"],
        "color": "red",
        "word": "w".repeat(80),
        "on": true,
        "count": 12,
        "text": "é".repeat(100),
        "record": {"note": "1", "text": "short"},
        "unknown": [[[[["deep"]]]]],
    });
    let Value::Object(arguments) = arguments else { panic!() };
    let name = |kind: &str, id: &str| (kind == "note-id" && id == "1").then(|| "Plan".to_owned());
    let said = summary(&app, &app.actions.list[0], &arguments, &name);
    let said: Vec<(&str, &str)> = said.iter().map(|one| (&*one.name, &*one.value)).collect();
    let two = "Plan, note-id 2, note-id 3, note-id 4, note-id 5, note-id 6, note-id 7, note-id 8 \
               and 2 more";
    let mut expected = vec![
        ("note", "Plan".to_owned()),
        ("notes", two.to_owned()),
        ("color", "red".to_owned()),
        ("word", "w".repeat(80)),
        ("on", "true".to_owned()),
        ("count", "12".to_owned()),
        ("text", format!("{}… (100 characters)", "é".repeat(ARGUMENT_TEXT_MOST))),
        ("record", "note: Plan, text: short".to_owned()),
        ("unknown", "…".to_owned()),
    ];
    expected.sort();
    let mut said: Vec<(&str, String)> = said.iter().map(|(a, b)| (*a, (*b).to_owned())).collect();
    said.sort();
    assert_eq!(said, expected);
}

#[test]
fn a_huge_argument_is_short_in_the_log() {
    let text = json!({"type": "string"});
    let list = json!({"type": "array", "items": {"type": "array", "items": text}});
    let app = app("a", "A", false, &[action("it.do", "command", "change", &json!({"all": list}))]);
    let arguments = json!({"all": vec![vec!["x".repeat(100_000); 20]; 20]});
    let Value::Object(arguments) = arguments else { panic!() };
    let said = summary(&app, &app.actions.list[0], &arguments, &|_, _| None);
    assert_eq!(said[0].value.chars().count(), ARGUMENT_MOST + 1);
}

#[test]
fn each_day_has_its_name_whatever_the_clock_says() {
    assert_eq!(day_of(0), "1970-01-01");
    assert_eq!(day_of(NOW.wall), "2026-12-22");
    assert_eq!(day_of(u64::MAX), "9999-12-31");
    assert!(is_day("2026-12-22") && !is_day("2026-12-2x") && !is_day("../../etc/x"));
}

/// [`NOW`], and `seconds` later.
fn later(seconds: u64) -> Now {
    Now { tick: NOW.tick + Duration::from_secs(seconds), wall: NOW.wall + seconds }
}

/// A call at `now` that only read, of the client known as `who`.
fn look(who: &str, now: Now) -> Record {
    let by = By::Client { name: who.into(), owner: Owner::Terminal, key: who.into() };
    Record { by, ..call(now.wall, "notes", vec![]) }
}

/// What the counts among `records` stand for: calls, and those that ran.
fn counted(records: &[Record]) -> Vec<(u32, u32)> {
    let counted = |record: &Record| match record.what {
        What::More { calls, ran } => Some((calls, ran)),
        _ => None,
    };
    records.iter().filter_map(counted).collect()
}

/// Whether the log says that the file is full, and for what changes too.
fn full(records: &[Record]) -> Vec<bool> {
    let full = |record: &Record| match record.what {
        What::Full { changes } => Some(changes),
        _ => None,
    };
    records.iter().filter_map(full).collect()
}

#[test]
fn past_a_hundred_in_a_minute_one_record_counts_what_changed_nothing() {
    let scratch = Scratch::new("log-quiet");
    let mut log = open(&scratch);
    for _ in 0..250 {
        log.write_quiet(look("one", NOW), NOW).unwrap();
    }
    log.write_quiet(look("other", NOW), NOW).unwrap();
    log.write(Record { by: look("one", NOW).by, ..rename("one", 0, "Plan", "Trip") }).unwrap();
    assert_eq!(all(&log).len(), 102, "another client's, and what changed something");
    assert_eq!(log.next_tick(), Some(later(60).tick));
    log.tick(later(59)).unwrap();
    assert_eq!(all(&log).len(), 102);
    log.tick(later(60)).unwrap();
    assert_eq!((all(&log).len(), counted(&all(&log))), (103, vec![(150, 150)]));
    assert_eq!(log.next_tick(), None);
    log.write_quiet(look("one", later(60)), later(60)).unwrap();
    assert_eq!(all(&log).len(), 104, "its next minute");
}

/// The same call, which was refused.
fn refused(who: &str, now: Now) -> Record {
    let mut record = look(who, now);
    if let What::Call { end, .. } = &mut record.what {
        *end = End::Not { why: "It is not let in.".into() };
    }
    record
}

#[test]
fn no_flood_of_calls_hides_which_app_a_client_read() {
    let scratch = Scratch::new("log-quiet-first");
    let mut log = open(&scratch);
    for _ in 0..150 {
        log.write_quiet(refused("one", NOW), NOW).unwrap();
    }
    let mail = InApp { key: key("mail"), name: "Mail".into() };
    for _ in 0..2 {
        log.write_quiet(Record { app: Some(mail.clone()), ..look("one", NOW) }, NOW).unwrap();
        log.write_quiet(look("one", NOW), NOW).unwrap();
    }
    let apps = all(&log).into_iter().skip(100).filter_map(|record| record.app);
    let apps: Vec<String> = apps.map(|app| app.key.id).collect();
    let expected = ["org.example.mail", "org.example.notes"];
    assert_eq!(apps, expected, "the first of each, and the rest is counted");
    log.settle().unwrap();
    assert_eq!(counted(&all(&log)), [(52, 2)]);
}

#[test]
fn calls_that_were_refused_leave_half_of_the_day_to_what_a_client_read() {
    let scratch = Scratch::new("log-refused");
    let mut log = open(&scratch);
    log.write_quiet(refused("one", NOW), NOW).unwrap();
    log.today.as_mut().unwrap().length = REFUSED_DAY_MOST;
    log.write_quiet(refused("one", NOW), NOW).unwrap();
    assert_eq!((all(&log).len(), full(&all(&log))), (1, vec![]));
    log.write_quiet(look("two", NOW), NOW).unwrap();
    assert_eq!(all(&log).len(), 2);
    log.settle().unwrap();
    assert_eq!(counted(&all(&log)), [(1, 0)]);
}

#[test]
fn the_page_counts_every_call_whether_it_has_its_own_record_or_not() {
    let scratch = Scratch::new("log-quiet-page");
    let mut log = open(&scratch);
    for _ in 0..250 {
        log.write_quiet(look("one", NOW), NOW).unwrap();
    }
    let ran = |log: &mut Log| {
        while log.counts().unwrap().is_none() {}
        log.counts().unwrap().unwrap().ran_on("one", NOW.wall)
    };
    assert_eq!(ran(&mut log), 250, "while the count waits");
    log.settle().unwrap();
    assert_eq!((ran(&mut log), counted(&all(&log))), (250, vec![(150, 150)]));
    drop(log);
    assert_eq!(ran(&mut open(&scratch)), 250, "and as the files have it");
}

#[test]
fn no_more_clients_are_counted_at_once_than_a_thousand() {
    let scratch = Scratch::new("log-quiet-clients");
    let mut log = open(&scratch);
    for _ in 0..101 {
        log.write_quiet(look("first", NOW), NOW).unwrap();
    }
    for at in 0..1000 {
        log.write_quiet(look(&at.to_string(), later(1)), later(1)).unwrap();
    }
    assert_eq!(counted(&all(&log)), [(1, 1)], "the first's minute ends for the last");
}

#[test]
fn the_file_of_a_day_has_a_bound_and_the_log_says_when_it_was_reached() {
    let scratch = Scratch::new("log-day");
    let mut log = open(&scratch);
    log.write_quiet(look("one", NOW), NOW).unwrap();
    log.today.as_mut().unwrap().length = QUIET_DAY_MOST;
    for who in ["one", "two", "three"] {
        log.write_quiet(look(who, NOW), NOW).unwrap();
    }
    let records = all(&log);
    assert_eq!((records.len(), full(&records)), (2, vec![false]), "it is said once");
    assert!(log.takes(NOW));
    log.write(rename("one", 0, "Plan", "Trip")).unwrap();
    assert_eq!(all(&log).len(), 3, "what changed something is written");
    log.today.as_mut().unwrap().length = DAY_MOST;
    assert!(!log.takes(NOW) && !log.takes(NOW), "nothing that changes anything begins");
    assert_eq!(full(&all(&log)), [false, true]);
    log.write(rename("one", 0, "Trip", "Plan")).unwrap();
    assert_eq!(all(&log).len(), 5, "what the person does is written all the same");
    let next = later(DAY);
    assert!(log.takes(next), "the next day has a file of its own");
    log.tick(next).unwrap();
    assert_eq!(counted(&all(&log)), [(3, 3)]);
}
