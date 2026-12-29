// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;

use super::*;

const WINDOWS: &str = "windowd.json";
const DAY: u64 = 24 * 60 * 60;

/// A home of the test `name`, whose settings are written and noted.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let home = std::env::temp_dir().join(format!("lately-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        Home(home)
    }

    fn path(&self) -> PathBuf {
        self.0.join(".config").join(WINDOWS)
    }

    /// `who` sets `look.KEY` to `value` at `at`.
    fn sets(&self, who: &Who, at: u64, key: &str, value: impl Into<Value>) -> u64 {
        let value = value.into();
        let made = change(&self.path(), |text| with(text, &["look"], key, &value).map(Some));
        let made = made.unwrap().unwrap();
        note(&self.0, WINDOWS, who, at, made.before.as_deref(), &made.after).unwrap().unwrap()
    }

    fn has(&self, key: &str) -> Option<Value> {
        value_of(read(&self.path()).unwrap().as_deref(), &look(key))
    }

    fn lately(&self) -> Lately {
        Lately::read(&self.0).unwrap()
    }

    fn put_back(&self, numbers: &[u64], who: &Who) -> Result<PutBack, String> {
        put_back(&self.0, numbers, who, 5000)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn look(key: &str) -> Vec<String> {
    vec!["look".to_owned(), key.to_owned()]
}

fn client(key: &str, name: &str) -> Who {
    Who::Client { key: key.to_owned(), name: name.to_owned(), call: None }
}

fn stays(key: &str, why: Stays) -> PutBack {
    PutBack { back: Vec::new(), stayed: vec![(WINDOWS, look(key), why)] }
}

#[test]
fn a_value_that_somebody_changed_since_stays() {
    let home = Home::new("since");
    let notes = client("a", "Notes");
    let number = home.sets(&notes, 10, "theme", "light");
    // One who noted it, one who came to the same value again, and one who
    // noted nothing, as an editor.
    home.sets(&Who::Person, 20, "theme", "dark");
    assert_eq!(home.put_back(&[number], &Who::Person), Ok(stays("theme", Stays::ChangedSince)));
    home.sets(&Who::Person, 200, "theme", "light");
    assert_eq!(home.put_back(&[number], &Who::Person), Ok(stays("theme", Stays::ChangedSince)));
    assert_eq!(home.has("theme"), Some("light".into()));

    let number = home.sets(&notes, 300, "size", "large");
    fs::write(home.path(), r#"{"look": {"size": "larger"}}"#).unwrap();
    assert_eq!(home.put_back(&[number], &Who::Person), Ok(stays("size", Stays::ChangedSince)));
    assert_eq!(home.has("size"), Some("larger".into()));
}

#[test]
fn a_client_puts_back_its_own_changes_alone_and_hears_nothing_of_others() {
    let home = Home::new("own");
    let (notes, other) = (client("a", "Notes"), client("b", "Notes"));
    let persons = home.sets(&Who::Person, 10, "theme", "light");
    let others = home.sets(&other, 20, "size", "large");
    let own = home.sets(&notes, 30, "accent", "green");
    let never = 77;
    for number in [persons, others, never] {
        // The same words for what is another's and what is not there, and
        // nothing of the rest is put back.
        let refused = home.put_back(&[own, number], &notes);
        assert_eq!(refused, Err(format!("no change {number}")));
    }
    assert_eq!(home.has("accent"), Some("green".into()));
    // By another name it is the same client.
    let done = home.put_back(&[own], &client("a", "Notes 2")).unwrap();
    assert_eq!(done.back, [(WINDOWS, look("accent"))]);
    assert_eq!(home.has("accent"), None);
}

#[test]
fn putting_back_twice_changes_nothing_the_second_time() {
    let home = Home::new("twice");
    home.sets(&Who::Person, 1, "theme", "dark");
    let number = home.sets(&client("a", "Notes"), 10, "theme", "light");
    assert_eq!(home.put_back(&[number], &Who::Person).unwrap().back.len(), 1);
    assert_eq!(home.has("theme"), Some("dark".into()));
    assert_eq!(home.put_back(&[number], &Who::Person), Ok(stays("theme", Stays::ChangedSince)));
    assert_eq!(home.has("theme"), Some("dark".into()));
    // What put it back is a change too, by who did it.
    let last = home.lately().notes().last().unwrap().clone();
    assert_eq!((last.who, last.at), (Who::Person, 5000));
}

#[test]
fn all_that_one_client_did_in_one_go_goes_back_together() {
    let home = Home::new("go");
    let (notes, other) = (client("a", "Notes"), client("b", "Terminal's client"));
    home.sets(&Who::Person, 1, "theme", "dark");
    let earlier = home.sets(&notes, 10, "motion", "less");
    let first = home.sets(&notes, 2000, "theme", "light");
    let between = home.sets(&other, 2001, "size", "large");
    let second = home.sets(&notes, 2100, "theme", "contrast");
    let third = home.sets(&notes, 2600, "accent", "green");
    let lately = home.lately();
    for number in [first, second, third] {
        assert_eq!(lately.go_of(number), [first, second, third]);
    }
    assert_eq!(lately.go_of(earlier), [earlier]);
    assert_eq!(lately.go_of(between), [between]);
    assert_eq!(lately.go_of(99), [0_u64; 0]);

    let done = home.put_back(&lately.go_of(second), &Who::Person).unwrap();
    assert_eq!(done.stayed, []);
    // As it was before the first of them, not between two.
    assert_eq!(home.has("theme"), Some("dark".into()));
    assert_eq!(home.has("accent"), None);
    assert_eq!((home.has("motion"), home.has("size")), (Some("less".into()), Some("large".into())));
}

#[test]
fn what_a_client_did_since_a_moment_is_found_by_its_key() {
    let home = Home::new("client");
    let (notes, other) = (client("a", "Notes"), client("b", "Notes"));
    home.sets(&Who::Person, 1, "theme", "dark");
    let earlier = home.sets(&notes, 10, "motion", "less");
    let first = home.sets(&notes, 2000, "theme", "light");
    home.sets(&other, 2001, "size", "large");
    let last = home.sets(&notes, 2002, "theme", "contrast");
    let lately = home.lately();
    assert_eq!(lately.of_client("a", 2000), [first, last]);
    assert_eq!(lately.of_client("a", 0), [earlier, first, last]);
    assert_eq!(lately.of_client("c", 0), [0_u64; 0]);
    // From what it is to what it was before the first of them.
    let (from, to) = (Some("contrast".into()), Some("dark".into()));
    assert_eq!(lately.would_go_back(&[first, last]), [Back { key: look("theme"), from, to }]);
    home.sets(&Who::Person, 3000, "theme", "dark");
    assert_eq!(home.lately().would_go_back(&[first, last]), []);
}

#[test]
fn going_back_ends_at_what_somebody_else_chose_between() {
    let home = Home::new("between");
    let notes = client("a", "Notes");
    let first = home.sets(&notes, 10, "theme", "light");
    home.sets(&Who::Person, 20, "theme", "dark");
    let second = home.sets(&notes, 30, "theme", "contrast");
    home.put_back(&[first, second], &Who::Person).unwrap();
    assert_eq!(home.has("theme"), Some("dark".into()));

    // The same where the one between was not noted.
    let first = home.sets(&notes, 40, "size", "large");
    change(&home.path(), |text| with(text, &["look"], "size", &"larger".into()).map(Some)).unwrap();
    let second = home.sets(&notes, 50, "size", "normal");
    home.put_back(&[first, second], &Who::Person).unwrap();
    assert_eq!(home.has("size"), Some("larger".into()));
}

#[test]
fn a_slider_on_its_way_is_one_change_of_the_person_and_not_of_a_client() {
    let home = Home::new("slider");
    let notes = client("a", "Notes");
    let numbers = [10, 11, 12].map(|at| home.sets(&Who::Person, at, "scale", at));
    assert_eq!(numbers, [1, 1, 1]);
    assert_eq!(home.sets(&Who::Person, 100, "scale", 5), 2, "a minute later");
    assert_eq!(home.sets(&Who::Person, 101, "theme", "dark"), 3, "another key");
    assert_ne!(home.sets(&notes, 102, "scale", 6), home.sets(&notes, 103, "scale", 7));
    let first = home.lately().notes()[0].keys[0].clone();
    assert_eq!(first.values, Some((None, Some(12.into()))));
}

#[test]
fn notes_end_after_thirty_days_and_no_number_comes_again() {
    let home = Home::new("days");
    let old = home.sets(&Who::Person, 10, "theme", "light");
    home.sets(&Who::Unknown, 10 + 30 * DAY, "size", "large");
    assert_eq!(home.lately().notes().len(), 2);
    home.sets(&Who::Administrator { is_person: false }, 11 + 30 * DAY, "accent", "green");
    assert_eq!(home.lately().notes().len(), 2);
    assert!(home.put_back(&[old], &Who::Person).is_err());

    let mut lately = home.lately();
    for _ in 0..2 * NOTES_MOST {
        lately.add(WINDOWS, &Who::App("org.example.a".to_owned()), 40 * DAY, Vec::new());
    }
    assert_eq!(lately.notes().len(), NOTES_MOST);
    assert_eq!(lately.notes().last().unwrap().number, 3 + 2 * NOTES_MOST as u64);
    assert_eq!(Lately::of(Some(&lately.text())), lately);
}

#[test]
fn a_client_that_changes_settings_over_and_over_has_nothing_of_the_person_s_forgotten() {
    let home = Home::new("over-and-over");
    let person_s = home.sets(&Who::Person, 10, "theme", "dark");
    let mut many = home.lately();
    let mut long = many.clone();
    let value: Value = "x".repeat(VALUE_MOST - 2).into();
    for _ in 0..2 * NOTES_MOST {
        let values = Some((None, Some(1.into())));
        let keys = vec![Changed { key: look("scale"), values }];
        many.add(WINDOWS, &client("a", "Notes"), 20, keys);
    }
    for _ in 0..200 {
        let values = Some((None, Some(value.clone())));
        let keys = vec![Changed { key: look("scale"), values }];
        long.add(WINDOWS, &client("a", "Notes"), 20, keys);
    }
    assert!(long.text().len() as u64 <= FILE_MOST);
    for lately in [&many, &long] {
        assert_eq!(lately.notes()[0].number, person_s);
        assert_eq!(lately.notes().last().unwrap().number, lately.last);
    }
    assert_eq!(many.notes().len(), NOTES_MOST);

    // Of a client's own, too, half stay however much others change.
    for _ in 0..2 * NOTES_MOST {
        many.add(WINDOWS, &Who::App("org.example.a".to_owned()), 30, Vec::new());
    }
    let its = many.notes().iter().filter(|note| note.who == client("a", "Notes")).count();
    assert_eq!((its, many.notes().len()), (NOTES_MOST / 2, NOTES_MOST));
}

#[test]
fn long_values_are_noted_as_changed_and_not_put_back() {
    let home = Home::new("long");
    let number = home.sets(&client("a", "Notes"), 10, "theme", "x".repeat(VALUE_MOST));
    assert_eq!(home.lately().notes()[0].keys[0].values, None);
    assert_eq!(home.put_back(&[number], &Who::Person), Ok(stays("theme", Stays::NotNoted)));

    // Many that are each short enough leave the file as large as one may be.
    let mut lately = Lately::default();
    let value: Value = "x".repeat(VALUE_MOST - 2).into();
    for _ in 0..200 {
        let values = Some((Some(value.clone()), None));
        lately.add(WINDOWS, &Who::Unknown, 10, vec![Changed { key: look("theme"), values }]);
    }
    assert!(lately.text().len() as u64 <= FILE_MOST);
    assert!(lately.notes().len() > 30);
    assert_eq!(lately.notes().last().unwrap().number, 200);
}

#[test]
fn a_note_that_names_another_file_is_none() {
    let text = |file: &str| {
        let keys = json!([{"key": ["a"], "noted": true, "from": 1}]);
        let who = json!({"is": "person"});
        json!({"notes": [{"number": 1, "at": 1, "who": who, "file": file, "keys": keys}]})
            .to_string()
    };
    assert_eq!(Lately::of(Some(&text(WINDOWS))).notes().len(), 1);
    for file in ["../.profile", "/etc/passwd", "windowd.json/../a", ""] {
        assert_eq!(Lately::of(Some(&text(file))), Lately::default(), "{file}");
    }
    for text in ["", "[]", "{", r#"{"notes": 4}"#, r#"{"notes": [{"number": 1}]}"#] {
        assert_eq!(Lately::of(Some(text)), Lately::default(), "{text}");
    }
}

#[test]
fn a_change_has_each_key_of_a_group_and_what_is_in_none_as_a_whole() {
    let before = r#"{"look": {"theme": "dark", "size": "large"}, "layouts": [1], "a": {"b": 1}}"#;
    let after = r#"{"look": {"theme": "light", "size": "large"}, "layouts": [2], "a": 4}"#;
    let keys: Vec<Vec<String>> =
        difference(Some(before), after).into_iter().map(|changed| changed.key).collect();
    assert_eq!(keys, [vec!["a".to_owned()], vec!["layouts".to_owned()], look("theme")]);
    assert_eq!(difference(Some(before), before), []);
    assert_eq!(difference(None, "{}"), []);
}

/// What an editor or a program that notes nothing changed has no name: it is
/// not given to whoever changed the key last.
#[test]
fn what_nobody_noted_is_found_and_has_no_name() {
    let home = Home::new("found");
    home.sets(&client("7f", "Desk"), 100, "size", "larger");
    let before = read(&home.path()).unwrap();
    assert_eq!(note_found(&home.0, WINDOWS, 200, before.as_deref(), before.as_deref()), Ok(None));
    let after = with(before.as_deref(), &["look"], "size", &json!("largest")).unwrap();
    let after = with(Some(&after), &["look"], "motion", &json!("reduced")).unwrap();
    fs::write(home.path(), &after).unwrap();
    let number = note_found(&home.0, WINDOWS, 200, before.as_deref(), Some(&after)).unwrap();
    let lately = home.lately();
    let last = lately.notes().last().unwrap();
    assert_eq!((Some(last.number), &last.who, last.at), (number, &Who::Unknown, 200));
    let changed = |key, from: Option<&str>, to: &str| Changed {
        key: look(key),
        values: Some((from.map(Value::from), Some(to.into()))),
    };
    let mut keys = last.keys.clone();
    keys.sort_by(|one, other| one.key.cmp(&other.key));
    assert_eq!(
        keys,
        [changed("motion", None, "reduced"), changed("size", Some("larger"), "largest")]
    );
    // Once.
    assert_eq!(note_found(&home.0, WINDOWS, 300, before.as_deref(), Some(&after)), Ok(None));
}

/// A change from while nobody followed the files is found by the note of the
/// key, and one that somebody noted meanwhile is theirs.
#[test]
fn a_noted_key_with_another_value_was_changed_by_somebody_since() {
    let home = Home::new("meanwhile");
    home.sets(&Who::Person, 100, "size", "larger");
    let after = with(None, &["look"], "size", &json!("normal")).unwrap();
    let found = home.lately().unnoted(WINDOWS, Some(&after), Some(&after));
    let values = Some((Some("larger".into()), Some("normal".into())));
    assert_eq!(found, [Changed { key: look("size"), values }]);
    let before = read(&home.path()).unwrap();
    home.sets(&client("7f", "Desk"), 200, "size", "largest");
    let after = read(&home.path()).unwrap();
    assert_eq!(home.lately().unnoted(WINDOWS, before.as_deref(), after.as_deref()), []);
}

#[test]
fn two_notes_are_of_one_call_only_where_both_say_its_number() {
    let by = |key: &str, call| Who::Client { key: key.into(), name: "Test".into(), call };
    assert!(by("k", Some(1)).is_same_call(&by("k", Some(1))));
    assert!(!by("k", Some(1)).is_same_call(&by("k", Some(2))));
    assert!(!by("k", Some(1)).is_same_call(&by("other", Some(1))));
    assert!(!by("k", None).is_same_call(&by("k", None)));
}

#[test]
fn a_change_of_the_computer_is_noted_with_the_administrator_and_is_not_put_back() {
    let home = Home::new("computer");
    let of = |key: &str, from: Option<&str>, to: &str| OfComputer {
        key: key.into(),
        from: from.map(Into::into),
        to: to.into(),
    };
    let you = Who::Administrator { is_person: true };
    let zone = of("time.zone", Some("Europe/Berlin"), "America/Denver");
    let same = of("time.automatic", Some("true"), "true");
    let number = note_computer(&home.0, &you, 10, &[zone, same.clone()]).unwrap().unwrap();
    assert_eq!(note_computer(&home.0, &you, 11, &[same]), Ok(None));
    let another = Who::Administrator { is_person: false };
    note_computer(&home.0, &another, 12, &[of("power.sleep", None, "off")]).unwrap().unwrap();
    let lately = home.lately();
    let [first, second] = lately.notes() else { panic!("{lately:?}") };
    let values = Some((Some(json!("Europe/Berlin")), Some(json!("America/Denver"))));
    let changed = Changed { key: vec!["time.zone".into()], values };
    assert_eq!((&first.who, first.file, &first.keys[..]), (&you, COMPUTER, &[changed][..]));
    assert_eq!((&second.who, &second.keys[0].values), (&another, &None));
    assert_eq!(lately.would_go_back(&[number]), []);
    let stays = (COMPUTER, vec!["time.zone".to_owned()], Stays::OfComputer);
    let done = home.put_back(&[number], &Who::Person).unwrap();
    assert_eq!((done.back, done.stayed), (vec![], vec![stays]));
}
