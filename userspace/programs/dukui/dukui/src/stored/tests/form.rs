// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a value looks like in a file, and that it reads back as it was.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Debug;

use serde::{Deserialize, Serialize};
use toml::{Table, Value};

use crate::stored::decode::{self, Unread};
use crate::stored::encode::{NoForm, Tree, Unknown};
use crate::{CommandArg, Stored};

/// The text of the file that holds `value`.
fn text<T: Serialize>(value: &T) -> String {
    let table = Tree::of(value).expect("the value has a form").into_table();
    toml::to_string_pretty(&table.expect("the value is a table")).expect("a table is text")
}

fn read<T: Stored>(text: &str) -> Result<T, Unread> {
    decode::read(Value::Table(text.parse::<Table>().expect("the text is TOML")))
}

#[track_caller]
fn reads_back<T: Stored + PartialEq + Debug>(value: &T) {
    let text = text(value);
    assert_eq!(read::<T>(&text).as_ref(), Ok(value), "{text}");
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
enum Sort {
    #[default]
    Name,
    DateAdded,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum Paper {
    #[default]
    Letter,
    Named(String),
    Size(u32, u32),
    Custom {
        width: f32,
        margin: Option<u64>,
    },
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Note {
    id: u64,
    title: String,
    pinned: bool,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Everything {
    small: i8,
    wide: u64,
    widest: u128,
    below: i64,
    lowest: i128,
    scale: f32,
    exact: f64,
    letter: char,
    unit: (),
    pair: (u8, String),
    paper: Paper,
    papers: Vec<Paper>,
    maybe: Option<u32>,
    maybe_text: Option<String>,
    maybes: Vec<Option<bool>>,
    notes: Vec<Note>,
    by_id: BTreeMap<u64, Note>,
    by_sort: BTreeMap<Sort, bool>,
    by_letter: HashMap<char, i8>,
    inner: Note,
}

fn everything() -> Everything {
    let note = |id, title: &str| Note { id, title: title.to_owned(), pinned: id == 2 };
    Everything {
        small: -8,
        wide: u64::MAX,
        widest: u128::MAX,
        below: i64::MIN,
        lowest: i128::MIN,
        scale: 0.1,
        exact: std::f64::consts::PI,
        letter: 'é',
        unit: (),
        pair: (7, "seven".to_owned()),
        paper: Paper::Custom { width: 8.5, margin: Some(3) },
        papers: vec![Paper::Letter, Paper::Named("A4".to_owned()), Paper::Size(210, 297)],
        maybe: None,
        maybe_text: Some(String::new()),
        maybes: vec![None, Some(false)],
        notes: vec![note(1, "Groceries"), note(2, "\"Quoted\"\nlines")],
        by_id: BTreeMap::from([(u64::MAX, note(u64::MAX, "Last"))]),
        by_sort: BTreeMap::from([(Sort::DateAdded, true)]),
        by_letter: HashMap::from([('"', 1), ('.', 2)]),
        inner: note(3, "Inner"),
    }
}

#[test]
fn a_value_of_every_shape_reads_back_as_it_was() {
    reads_back(&everything());
    reads_back(&Everything::default());
}

#[test]
fn a_file_is_what_a_person_would_write() {
    let value = everything();
    let text = text(&value);
    for line in [
        "scale = 0.1",
        "wide = \"18446744073709551615\"",
        "maybe-text = \"\"",
        "date-added = true",
        "title = \"Inner\"",
    ] {
        assert!(text.lines().any(|found| found == line), "no line `{line}` in\n{text}");
    }
    assert!(text.contains("[maybe]\nnone = true"), "{text}");
}

#[test]
fn an_integer_a_person_wrote_without_quotes_reads() {
    let note = read::<Note>("id = 12").expect("the file reads");
    assert_eq!(note.id, 12);
    assert!(matches!(read::<Note>("id = -1"), Err(Unread::Damaged(why)) if why.contains("`id`")));
}

#[derive(Stored, Clone, Debug, PartialEq)]
struct Prefs {
    size: u16,
    #[stored(default)]
    sort: Sort,
    #[stored(skip)]
    open: bool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { size: 12, sort: Sort::DateAdded, open: true }
    }
}

#[test]
fn a_field_a_file_lacks_takes_the_type_s_default_or_its_own() {
    assert_eq!(read("").as_ref(), Ok(&Prefs { size: 12, sort: Sort::Name, open: true }));
    let given = Prefs { size: 14, sort: Sort::DateAdded, open: false };
    assert_eq!(text(&given), "size = 14\nsort = \"date-added\"\n");
    assert_eq!(read(&text(&given)).as_ref(), Ok(&Prefs { open: true, ..given }));
}

#[test]
fn a_key_nothing_knows_is_passed_over() {
    let read = read::<Prefs>("size = 9\nzoom = { x = 1 }").expect("the file reads");
    assert_eq!(read.size, 9);
}

#[test]
fn a_value_that_does_not_fit_names_its_field() {
    let error = read::<Everything>("[inner]\npinned = 3").unwrap_err();
    let Unread::Damaged(why) = error else { panic!("the file is damaged, not newer") };
    assert!(why.contains("`inner`") && why.contains("`pinned`"), "{why}");
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct SizeV1 {
    points: u16,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(version = 2, migrate = SizeV2::from_v1)]
struct SizeV2 {
    tenths: u16,
}

impl SizeV2 {
    #[expect(clippy::needless_pass_by_value, reason = "`migrate` hands the old value over")]
    fn from_v1(old: SizeV1) -> Result<SizeV2, &'static str> {
        let tenths = old.points.checked_mul(10).ok_or("the size is too large")?;
        Ok(SizeV2 { tenths })
    }
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(version = 3, migrate = |old: SizeV2| Size { tenths: old.tenths, bold: true })]
struct Size {
    tenths: u16,
    bold: bool,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Holder {
    sizes: Vec<Size>,
}

#[test]
fn a_file_of_any_older_version_comes_forward_step_by_step() {
    assert_eq!(read("points = 12"), Ok(Size { tenths: 120, bold: true }));
    assert_eq!(read("tenths = 7\nstored-version = 2"), Ok(Size { tenths: 7, bold: true }));
    let now = Size { tenths: 5, bold: false };
    assert_eq!(text(&now), "bold = false\nstored-version = 3\ntenths = 5\n");
    reads_back(&now);
}

#[test]
fn a_value_inside_another_has_a_version_of_its_own() {
    let held = read::<Holder>("sizes = [{ points = 1 }, { tenths = 3, stored-version = 3 }]");
    let sizes = vec![Size { tenths: 10, bold: true }, Size { tenths: 3, bold: false }];
    assert_eq!(held, Ok(Holder { sizes }));
}

#[test]
fn a_migration_that_fails_says_why() {
    let error = read::<Size>("points = 60000").unwrap_err();
    assert_eq!(error, Unread::Damaged("the size is too large".to_owned()));
}

#[test]
fn a_newer_version_is_told_from_damage_however_deep_it_is() {
    assert_eq!(read::<Size>("stored-version = 4"), Err(Unread::Newer));
    let deep = read::<Holder>("sizes = [{ stored-version = 4 }]");
    assert_eq!(deep, Err(Unread::Newer));
}

#[test]
fn what_cannot_be_told_apart_in_a_file_is_refused() {
    let twice: Option<Option<u8>> = Some(None);
    assert!(matches!(Tree::of(&twice), Err(NoForm(why)) if why.contains("`Some`")));
    let keyed = BTreeMap::from([((1, 2), 3)]);
    assert!(matches!(Tree::of(&keyed), Err(NoForm(why)) if why.contains("key")));
}

/// `new` written over the file `old`.
fn over<T: Stored>(old: &str, new: &T) -> Table {
    let read = Tree::of(&read::<T>(old).expect("the old file reads")).expect("it has a form");
    let old = Value::Table(old.parse().expect("the old file is TOML"));
    let mut tree = Tree::of(new).expect("the value has a form");
    if let Some(unknown) = Unknown::of(old, read) {
        tree.keep_unknown(&unknown);
    }
    tree.into_table().expect("the value is a table")
}

/// A type that serde reads through a buffer of its own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind")]
enum Filter {
    Size { min: u64 },
    Name { text: Option<String> },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(untagged)]
enum Id {
    Number(u64),
    Name(String),
}

/// The key of a row, as an app's code has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
struct RowId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
struct Places(u32);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
enum NameFirst {
    Name(String),
    Row(RowId),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
enum RowFirst {
    Row(RowId),
    Places(Places),
    Name(String),
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Search {
    name_first: Option<NameFirst>,
    row_first: Option<RowFirst>,
    filter: Option<Filter>,
    id: Option<Id>,
    ids: HashSet<u64>,
    zoom: f64,
}

#[test]
fn a_value_that_would_not_read_back_is_refused_by_its_field() {
    let search = Search::default;
    let refused = |search: &Search| Tree::that_reads_back(search).unwrap_err().0;
    let size = refused(&Search { filter: Some(Filter::Size { min: 5 }), ..search() });
    assert!(size.contains("`filter`"), "{size}");
    let name = refused(&Search { filter: Some(Filter::Name { text: None }), ..search() });
    assert!(name.contains("`filter`"), "{name}");
    let id = refused(&Search { id: Some(Id::Number(5)), ..search() });
    assert!(id.contains("`id`"), "{id}");
    // An app's own type for a key is told from text as its number is.
    let row = refused(&Search { name_first: Some(NameFirst::Row(RowId(5))), ..search() });
    assert!(row.contains("`name-first`"), "{row}");
    let name = RowFirst::Name("5".to_owned());
    for other in [name, RowFirst::Places(Places(5))] {
        let other = refused(&Search { row_first: Some(other), ..search() });
        assert!(other.contains("`row-first`"), "{other}");
    }
}

#[test]
fn a_value_that_reads_back_is_written() {
    let name = Some(Filter::Name { text: Some("5".to_owned()) });
    let id = Some(Id::Name("5".to_owned()));
    // A set has another order each time, and no number equals this one.
    let search = Search {
        name_first: Some(NameFirst::Name("5".to_owned())),
        row_first: Some(RowFirst::Row(RowId(u64::MAX))),
        filter: name,
        id,
        ids: (0..50).collect(),
        zoom: f64::NAN,
    };
    let tree = Tree::that_reads_back(&search).unwrap().into_value();
    assert_eq!(tree["row-first"].as_str(), Some("18446744073709551615"));
    let name = RowFirst::Name("Ada".to_owned());
    let search = Search { row_first: Some(name), ..Search::default() };
    assert!(Tree::that_reads_back(&search).is_ok());
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct View {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filter: Option<String>,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Shown {
    view: View,
    views: Vec<View>,
}

#[test]
fn a_field_that_is_left_out_once_it_is_cleared_does_not_come_back() {
    let old = "views = [{ filter = 'x', ink = 'red' }]\n[view]\nfilter = 'x'\nink = 'blue'";
    let filter = |filter: &str| View { filter: Some(filter.to_owned()) };
    let written = over(old, &Shown { view: View::default(), views: vec![filter("x")] });
    let expected = "views = [{ filter = 'x', ink = 'red' }]\n[view]\nink = 'blue'";
    assert_eq!(written, expected.parse().unwrap());
}

#[test]
fn the_keys_of_an_older_version_go_as_it_comes_forward() {
    let now = Size { tenths: 5, bold: false };
    let expected = "bold = false\nstored-version = 3\ntenths = 5\n";
    assert_eq!(over("points = 12", &now), expected.parse().unwrap());
    let same = "bold = true\nstored-version = 3\ntenths = 5\nink = 'red'";
    assert_eq!(over(same, &now)["ink"].as_str(), Some("red"));
    let held = over("sizes = [{ points = 1 }]", &Holder { sizes: vec![now] });
    assert_eq!(held["sizes"][0].get("points"), None);
}

#[test]
fn what_a_newer_app_wrote_stays_in_the_file() {
    let written = over("size = 9\nzoom = 3\n[theme]\ndark = true", &Prefs::default());
    let expected = "size = 12\nsort = 'date-added'\nzoom = 3\n[theme]\ndark = true";
    assert_eq!(written, expected.parse().unwrap());
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Notes {
    notes: Vec<Note>,
    names: BTreeMap<String, Note>,
}

#[test]
fn an_item_keeps_its_unknown_keys_where_it_moved_to() {
    let old = r#"
        notes = [
            { id = "1", title = "One", pinned = false, color = "red" },
            { id = "2", title = "Two", pinned = false, color = "blue" },
            { id = "3", title = "Three", pinned = false },
        ]
        [names]
        kept = { id = "4", title = "Four", pinned = false, color = "green" }
        removed = { id = "5", title = "Five", pinned = false, color = "gray" }
    "#;
    let note = |id, title: &str| Note { id, title: title.to_owned(), pinned: false };
    let new = Notes {
        // The second moved up, the first has another title, the third went.
        notes: vec![note(2, "Two"), note(1, "Uno"), note(6, "Six")],
        names: BTreeMap::from([("kept".to_owned(), note(4, "Four"))]),
    };
    let written = over(old, &new);
    let colors: Vec<_> = written["notes"]
        .as_array()
        .expect("the notes are a list")
        .iter()
        .map(|note| note.get("color").and_then(Value::as_str))
        .collect();
    assert_eq!(colors, [Some("blue"), Some("red"), None]);
    let names = written["names"].as_table().expect("the names are a table");
    assert_eq!(names.keys().collect::<Vec<_>>(), ["kept"]);
    assert_eq!(names["kept"]["color"].as_str(), Some("green"));
}

#[test]
fn two_items_that_are_equal_keep_one_s_unknown_keys_each() {
    let old = r#"notes = [
        { id = "1", title = "Same", pinned = false, color = "red" },
        { id = "1", title = "Same", pinned = false, color = "blue" },
    ]"#;
    let same = Note { id: 1, title: "Same".to_owned(), pinned: false };
    let written = over(old, &Notes { notes: vec![same.clone(), same], names: BTreeMap::new() });
    let mut colors: Vec<_> = written["notes"]
        .as_array()
        .expect("the notes are a list")
        .iter()
        .map(|note| note["color"].as_str().expect("each has a color").to_owned())
        .collect();
    colors.sort();
    assert_eq!(colors, ["blue", "red"]);
}
