// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What holds every row to a class, and each class to what it costs the
//! person.

use std::collections::BTreeSet;

use serde_json::json;

use super::*;

/// Each row's settings with their classes, a line each.
fn classes() -> String {
    let mut all = String::new();
    for page in PAGES {
        for its in page.settings() {
            let (name, ai) = (&its.name, its.ai);
            let whole = if its.whole { ", for everyone" } else { "" };
            let reads = if its.reads { ", read when asked" } else { "" };
            all.push_str(&format!("{}: {name}: {ai:?}{whole}{reads}\n", page.id));
        }
    }
    all
}

fn named(name: &str) -> Setting {
    settings().into_iter().find(|its| its.name == name).unwrap_or_else(|| panic!("{name}"))
}

#[test]
fn every_row_says_what_an_ai_client_may_do_with_it() {
    for page in PAGES {
        for (at, row) in (page.rows)().iter().enumerate() {
            assert!(row.has_class(), "{}: row {at}, {:?}, has no class", page.id, row.name());
        }
    }
}

/// A new row, and one that gets another class, is a line that somebody reads
/// here and thinks about.
#[test]
fn the_classes_of_all_rows_are_those_of_the_list() {
    let text = include_str!("classes.txt");
    let list: String =
        text.lines().filter(|line| !line.starts_with('#')).flat_map(|line| [line, "\n"]).collect();
    let (is, listed) = (classes(), list.trim_start());
    let of = |text: &str| text.lines().map(str::to_owned).collect::<BTreeSet<_>>();
    let (new, gone): (Vec<_>, Vec<_>) = (
        of(&is).difference(&of(listed)).cloned().collect(),
        of(listed).difference(&of(&is)).cloned().collect(),
    );
    assert!(new.is_empty() && gone.is_empty(), "new: {new:#?}\ngone: {gone:#?}");
    assert_eq!(is, listed, "in another order");
}

#[test]
fn a_name_is_that_of_one_setting() {
    let all = settings();
    let names: BTreeSet<&str> = all.iter().map(|its| &*its.name).collect();
    assert_eq!(names.len(), all.len());
}

/// A key that two pages have, one of which gives it to nobody, is not
/// reached by the other.
#[test]
fn a_key_on_two_pages_has_the_stricter_class() {
    let all = settings();
    for page in PAGES {
        for its in page.settings() {
            let Some(key) = its.key else { continue };
            let one = all.iter().find(|one| one.key == Some(key)).unwrap();
            assert!(one.ai >= its.ai && one.reads >= its.reads, "{}: {}", page.id, its.name);
        }
    }
    assert!(named("look.theme").reads, "the aids of Accessibility are read when asked");
}

#[test]
fn what_keeps_others_out_or_starts_by_itself_is_not_there_for_a_client() {
    let all = settings();
    for name in ["session.lock_after", "session.lock_on_lid", "session.open_again"] {
        assert_eq!(named(name).ai, Ai::Never, "{name}");
    }
    for page in ["startup-apps", "added-by-you", "developers"] {
        let its: Vec<_> = all.iter().filter(|its| its.page == page).collect();
        assert!(!its.is_empty(), "{page}");
        for its in its {
            assert_eq!(its.ai, Ai::Never, "{page}: {}", its.name);
        }
    }
}

#[test]
fn an_aid_goes_on_as_any_change_and_off_only_after_a_question() {
    for (name, off, on) in [
        ("look.theme", "dark", "high-contrast"),
        ("look.motion", "full", "reduced"),
        ("look.transparency", "full", "reduced"),
        ("look.time", "usual", "longer"),
        ("look.size", "normal", "largest"),
        ("colors.filter", "none", "grayscale"),
    ] {
        let its = named(name);
        assert_eq!(its.class(&json!(off), &json!(on)), Ai::Change, "{name} on");
        assert_eq!(its.class(&json!(on), &json!(off)), Ai::Ask, "{name} off");
    }
    let its = named("magnifier.on");
    assert_eq!(its.class(&json!(false), &json!(true)), Ai::Change);
    assert_eq!(its.class(&json!(true), &json!(false)), Ai::Ask);
    // What the keys do changes under the person's hands.
    for name in ["keyboard.sticky_keys", "keyboard.slow_keys", "keyboard.mouse_keys"] {
        assert_eq!(named(name).class(&json!(false), &json!(true)), Ai::Ask, "{name}");
    }
}

#[test]
fn what_loses_files_or_keeps_more_of_the_person_is_asked_about() {
    for (name, from, to, class) in [
        ("trash.days", json!(30), json!(7), Ai::Ask),
        ("trash.days", json!("never"), json!(90), Ai::Ask),
        ("trash.days", json!(30), json!("never"), Ai::Change),
        ("versions.keep", json!(true), json!(false), Ai::Ask),
        ("versions.percent", json!(20), json!(10), Ai::Ask),
        ("versions.percent", json!(10), json!(20), Ai::Change),
        ("saving.how", json!("by-itself"), json!("when-asked"), Ai::Ask),
        ("clipboard.history", json!(false), json!(true), Ai::Ask),
        ("clipboard.history", json!(true), json!(false), Ai::Change),
        ("clipboard.hours", json!(1), json!(24), Ai::Ask),
        ("search.remember", json!(false), json!(true), Ai::Ask),
        ("touchpad.enabled", json!("on"), json!("off"), Ai::Ask),
    ] {
        assert_eq!(named(name).class(&from, &to), class, "{name} from {from} to {to}");
    }
}

/// What no setting takes, but one that is a name.
const WRONG: [&str; 6] = ["", "maybe", "-5", "1000000", "24:00", "on "];

/// What a client is told that a setting takes is what is taken of it, and
/// what it hears that a setting is can be given back.
#[test]
fn every_value_reads_back_as_it_is_written() {
    for its in settings() {
        let words: Vec<String> = match &its.can {
            Can::OnOff(_) => vec!["on".into(), "off".into()],
            Can::One { of, .. } => of.iter().map(|(word, _)| (*word).to_owned()).collect(),
            Can::Whole(range, _) => vec![range.start().to_string(), range.end().to_string()],
            Can::Number(range) => vec![range.start().to_string(), range.end().to_string()],
            Can::Time(_) => vec!["00:00".into(), "23:59".into()],
            Can::After => vec!["off".into(), "1".into(), "86400".into()],
            Can::Name { .. } => vec!["us".into(), "Europe/Berlin".into(), "Etc/GMT+3".into()],
            Can::ByHand => continue,
        };
        for word in words {
            let value =
                its.can.read(its.key, &word).unwrap_or_else(|| panic!("{}: {word}", its.name));
            assert_eq!(its.can.plain(&value), word, "{}", its.name);
            assert_ne!(its.can.said(&value), Text::verbatim(""), "{}: {word}", its.name);
        }
        let is_name = matches!(its.can, Can::Name { .. });
        let wrong = if is_name { ["", "-5", "../x", "/x", "a b", ":"] } else { WRONG };
        for wrong in wrong {
            assert_eq!(its.can.read(its.key, wrong), None, "{}: {wrong:?}", its.name);
        }
    }
}
