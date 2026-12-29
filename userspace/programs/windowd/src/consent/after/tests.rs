// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use serde_json::{Value, json};
use settings_file::lately::{Changed, PutBack, Stays};
use window_frame::theme::{Scheme, Size};

use super::*;
use crate::cards::golden::{are_as_their_pictures_in, dress, dress_of};
use crate::cards::{Cards, Part};
use crate::settings::Looks;

fn since(key: &str, name: &str, began: u64) -> Since {
    Since { key: key.to_owned(), name: name.to_owned(), began }
}

#[test]
fn a_client_s_work_goes_over_a_short_pause_and_begins_anew_after_a_long_one() {
    let mut after = After::default();
    after.works(1, ("a", "Notes"), 1000);
    after.rests(1, 1010);
    // Another number, as actionsd started anew, and the same client.
    after.works(2, ("a", "Notes"), 1010 + PAUSE);
    assert_eq!(after.at_work(5000), [since("a", "Notes", 1000 - EARLIER)]);
    after.rests(2, 5000);
    after.rests(2, 5001);
    assert_eq!(after.at_work(5000 + PAUSE).len(), 1);
    assert_eq!(after.at_work(5001 + PAUSE), []);
    after.works(2, ("a", "Notes"), 5001 + PAUSE);
    assert_eq!(after.at_work(9000), [since("a", "Notes", 5001 + PAUSE - EARLIER)]);
    after.all_rest(9000);
    assert_eq!(after.at_work(9001 + PAUSE), []);
}

#[test]
fn one_that_rested_the_longest_makes_room_and_none_that_works() {
    let mut after = After::default();
    let keys: Vec<String> = (0..=WORKED_MOST).map(|at| format!("key {at}")).collect();
    for (at, key) in (0..).zip(&keys[..WORKED_MOST]) {
        after.works(at, (key, "Notes"), 1000);
    }
    after.works(900, (&keys[WORKED_MOST], "Late"), 1000);
    assert!(after.at_work(1000).iter().all(|since| since.name == "Notes"));
    after.rests(5, 1002);
    after.rests(6, 1001);
    after.works(900, (&keys[WORKED_MOST], "Late"), 1003);
    let left: Vec<String> = after.at_work(1003).into_iter().map(|since| since.key).collect();
    assert!(left.contains(&keys[5]) && !left.contains(&keys[6]), "{left:?}");
    assert_eq!(left.len(), WORKED_MOST);
}

#[test]
fn an_answer_that_comes_as_the_screen_locks_is_nobody_s_and_the_question_comes_again() {
    let mut cards = Cards::new(0);
    let sheet = words::question(&found(), 0);
    let id = cards.ask(0, Owner::Desktop, Place::Next, sheet);
    let button = |button| Told::Answered(Answer { button, picked: 0, ticked: false });
    for (at, chose) in [(words::GO_ON, Chose::GoOn), (words::PUT_BACK, Chose::PutBack)] {
        let asks = || Stage::Asks { found: found(), card: Some(id), due: false };
        let mut after = After { stage: asks(), ..After::default() };
        assert_eq!(after.told(id, button(at), true), Some(Chose::Nothing));
        assert!(matches!(after.stage, Stage::Asks { card: None, due: true, .. }), "{after:?}");
        assert!(after.take_says().is_empty());
        after.stage = asks();
        assert_eq!(after.told(id, button(at), false), Some(chose));
        after.stage = asks();
        assert_eq!(after.told(id, Told::Unanswered, false), Some(Chose::Nothing));
        assert!(matches!(after.stage, Stage::Asks { card: None, due: false, .. }), "{after:?}");
    }
}

fn back(key: &str, from: Option<Value>, to: Option<Value>) -> Back {
    Back { key: key.split('.').map(str::to_owned).collect(), from, to }
}

fn found() -> Vec<Changes> {
    let assistant = vec![
        back("look.theme", Some(json!("light")), Some(json!("dark"))),
        back("look.night_light", Some(json!(true)), None),
    ];
    let notes = vec![back("input.double_click", Some(json!(300)), Some(json!(500)))];
    vec![
        Changes { name: "Assistant".to_owned(), backs: assistant },
        Changes { name: "What you type in Terminal window 1".to_owned(), backs: notes },
    ]
}

fn details(sheet: &Sheet) -> Vec<(String, String)> {
    let its = sheet.parts.iter().find_map(|part| match part {
        Part::Details(details) => Some(details.clone()),
        _ => None,
    });
    its.unwrap_or_default()
}

#[test]
fn the_question_names_who_changed_how_much_and_offers_what_can_be_done() {
    let sheet = words::question(&found(), 1);
    let said: Vec<String> = sheet
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Sentence(words) | Part::Text(words) | Part::Quiet(words) => Some(words.plain()),
            _ => None,
        })
        .collect();
    assert_eq!(
        said,
        [
            "AI clients are stopped. What becomes of their work?",
            "Assistant changed 2 settings since it began.",
            "What you type in Terminal window 1 changed 1 setting since it began.",
            "Work with an administrator's rights that they began waits before its next step.",
            "What they did in apps and files is not put back.",
        ]
    );
    let lines = details(&sheet);
    assert_eq!(lines[0].1, "look.theme: light, was dark");
    assert_eq!(lines[1].1, "look.night_light: on, was as the system has it");
    assert_eq!(sheet.buttons[words::GO_ON].words, "Go on");
    assert_eq!(sheet.buttons[words::PUT_BACK].words, "Stop and put back");
    assert!(sheet.default == 2 && !sheet.buttons[2].gives);
    // With nothing to put back, the button does not say so.
    assert_eq!(words::question(&[], 1).buttons[words::PUT_BACK].words, "End it");
}

#[test]
fn a_file_s_words_are_no_label_and_are_cut_and_counted() {
    let key = format!("look.\u{202e}{}", "k".repeat(500));
    let backs = vec![back(&key, Some(json!("Allow\nthis")), None); 60];
    let sheet = words::question(&[Changes { name: "Notes".to_owned(), backs }], 0);
    let lines = details(&sheet);
    assert_eq!(lines.len(), 41);
    assert_eq!(lines[40], ("More".to_owned(), "20 settings".to_owned()));
    assert!(lines[..40].iter().all(|(label, value)| {
        label == "Setting" && value.chars().count() < 400 && !value.contains(['\n', '\u{202e}'])
    }));
}

/// What became of three settings.
fn mixed() -> Result<PutBack, String> {
    let key = |key: &str| vec!["look".to_owned(), key.to_owned()];
    Ok(PutBack {
        back: vec![("windowd.json", key("theme"))],
        stayed: vec![
            ("windowd.json", key("night_light"), Stays::ChangedSince),
            ("windowd.json", key("wallpaper"), Stays::NotNoted),
        ],
    })
}

/// What a client changed in its last go.
fn last() -> Vec<Changed> {
    let key = |key: &str| vec!["look".to_owned(), key.to_owned()];
    let theme = Some((Some(json!("dark")), Some(json!("light"))));
    vec![
        Changed { key: key("theme"), values: theme },
        Changed { key: key("wallpaper"), values: None },
    ]
}

#[test]
fn a_setting_of_the_whole_computer_stays_and_the_card_says_where_it_goes_back() {
    let stayed = vec![("computer", vec!["time.zone".to_owned()], Stays::OfComputer)];
    let sheet = words::went_back(&Ok(PutBack { back: Vec::new(), stayed }));
    let [Part::Sentence(said), Part::Flag { words: why, .. }, ..] = &sheet.parts[..] else {
        panic!("{:?}", sheet.parts)
    };
    assert_eq!(said.plain(), "Nothing was put back.");
    let whole = "1 setting stays as it is: it is the whole computer's, and an administrator \
                 changes it in Settings.";
    assert_eq!(why.plain(), whole);
    assert_eq!(details(&sheet), [("Setting".to_owned(), "time.zone: stays".to_owned())]);
}

#[test]
fn what_a_client_did_is_said_also_where_there_is_nothing_or_no_note_can_be_read() {
    let says = |sheet: &Sheet| match &sheet.parts[0] {
        Part::Sentence(words) => words.plain(),
        part => panic!("{part:?}"),
    };
    let sheet = words::did("Assistant", &Ok(last()));
    assert_eq!(says(&sheet), "Assistant changed 2 settings last.");
    let lines: Vec<String> = details(&sheet).into_iter().map(|(_, line)| line).collect();
    assert_eq!(lines, ["look.theme: light, was dark", "look.wallpaper: too long to show"]);
    let none = words::did("Assistant", &Ok(Vec::new()));
    assert_eq!(says(&none), "Assistant changed no setting in the last 30 days.");
    assert_eq!(details(&none), []);
    let wrong = words::did("Assistant", &Err("it is no file".to_owned()));
    assert!(says(&wrong).ends_with("the notes of that cannot be read."));
    assert_eq!(details(&wrong)[0].1, "it is no file");
    assert_eq!(sheet.buttons[words::LOG].words, "Open the actions log");
}

#[test]
fn the_cards_look_as_drawn_in_both_themes_with_contrast_and_at_the_largest_size() {
    let sheets = |name: &str| {
        [
            (format!("stopped{name}"), words::question(&found(), 1)),
            (format!("went-back{name}"), words::went_back(&mixed())),
            (format!("client-did{name}"), words::did("Assistant", &Ok(last()))),
        ]
    };
    let looks = [
        ("", dress(Scheme::Dark)),
        ("-light", dress(Scheme::Light)),
        ("-contrast", dress(Scheme::HighContrast)),
        ("-largest", dress_of(&Looks { size: Size::Largest, ..Looks::default() })),
    ];
    for (name, dress) in looks {
        let sheets = sheets(name);
        let named = sheets.each_ref().map(|(name, sheet)| (&**name, sheet.clone()));
        are_as_their_pictures_in(&dress, &named);
    }
}
