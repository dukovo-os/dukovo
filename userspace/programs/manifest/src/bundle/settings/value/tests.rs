// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use serde_json::json;

use super::*;

fn row(json: serde_json::Value) -> SettingsRow {
    serde_json::from_value(json).unwrap()
}

fn size() -> SettingsRow {
    row(json!({"kind": "number", "id": "size", "label": "Size", "min": 5, "max": 40,
               "step": 5, "decimals": 1, "default": 10}))
}

fn look() -> SettingsRow {
    row(json!({"kind": "choice", "id": "look", "label": "Look", "default": "plain",
               "choices": [{"id": "plain", "label": "Plain"}, {"id": "bold", "label": "Bold"}]}))
}

fn name() -> SettingsRow {
    row(json!({"kind": "text", "id": "name", "label": "Name", "max": 5, "default": ""}))
}

#[test]
fn a_value_that_the_row_does_not_take_is_refused_wherever_it_comes_from() {
    let on = row(json!({"kind": "switch", "id": "bar", "label": "Bar", "default": true}));
    for (row, line) in [
        (&on, "1"),
        (&on, "\"true\""),
        (&on, "null"),
        (&on, "true false"),
        (&size(), "4"),
        (&size(), "41"),
        (&size(), "10.5"),
        (&size(), "1e400"),
        (&size(), "99999999999999999999"),
        (&size(), "true"),
        (&look(), "\"gone\""),
        (&look(), "\"plain\\u0000\""),
        (&name(), "\"longer\""),
        (&name(), "\"a\\nb\""),
        (&name(), "\"a\\u202eb\""),
        (&name(), "{\"a\": 1}"),
        (&row(json!({"kind": "heading", "id": "h", "title": "H"})), "true"),
        (&row(json!({"kind": "button", "id": "b", "label": "B", "command": "a.b"})), "true"),
    ] {
        assert!(row.value_of_line(line).is_err(), "{} took {line}", row.id());
    }
    use toml::Value;
    for (row, stored) in [
        (&on, Value::Integer(1)),
        (&size(), Value::Float(0.4)),
        (&size(), Value::Float(f64::NAN)),
        (&size(), Value::Float(f64::INFINITY)),
        (&size(), Value::Integer(i64::MAX)),
        (&size(), Value::String("10".into())),
        (&look(), Value::String("gone".into())),
        (&name(), Value::String("longer".into())),
    ] {
        assert!(row.value_of_stored(&stored).is_err(), "{} took {stored:?}", row.id());
    }
}

#[test]
fn a_value_goes_through_the_line_and_the_file_and_is_the_same() {
    let on = row(json!({"kind": "switch", "id": "bar", "label": "Bar", "default": true}));
    let whole = row(json!({"kind": "number", "id": "goal", "label": "Goal", "min": -3, "max": 20,
                           "step": 1, "default": 8}));
    for (row, value, stored) in [
        (&on, SettingValue::Switch(false), toml::Value::Boolean(false)),
        (&size(), SettingValue::Number(25), toml::Value::Float(2.5)),
        (&size(), SettingValue::Number(40), toml::Value::Float(4.0)),
        (&whole, SettingValue::Number(-2), toml::Value::Integer(-2)),
        (&look(), SettingValue::Choice("bold".into()), toml::Value::String("bold".into())),
        (&name(), SettingValue::Text("\"é\\".into()), toml::Value::String("\"é\\".into())),
    ] {
        assert_eq!(row.value_of_line(&value.to_line()).as_ref(), Ok(&value));
        assert_eq!(row.stored_value(&value), stored);
        assert_eq!(row.value_of_stored(&stored), Ok(value));
    }
    // A hand may write a number of the file without its point.
    assert_eq!(size().value_of_stored(&toml::Value::Integer(3)), Ok(SettingValue::Number(30)));
    assert_eq!(shown(-5, 2), "-0.05");
}

#[test]
fn the_longest_text_fits_the_line_that_asks_for_it() {
    // bundled(8) reads lines of 4096 bytes, with the app's ID and two words
    // before the value. A character has 4 bytes at the most, and a quote or a
    // backslash 2 as the line has it.
    let before = 255 + 2 * 33 + 32;
    for c in ["\u{1f600}", "\""] {
        let text = SettingValue::Text(c.repeat(TEXT_MAX as usize));
        assert!(before + text.to_line().len() < 4096);
    }
}

#[test]
fn a_page_is_in_the_persons_language_as_far_as_the_app_has_it() {
    let page: SettingsPage = serde_json::from_value(json!({
        "id": "general", "title": "General", "model": "prefs", "search": ["water"],
        "rows": [
            {"kind": "heading", "id": "h", "title": "Look"},
            {"kind": "switch", "id": "bar", "label": "Bar", "detail": "Over all.", "default": true},
            {"kind": "choice", "id": "look", "label": "Look", "default": "plain",
             "choices": [{"id": "plain", "label": "Plain"}]},
        ],
    }))
    .unwrap();
    let all: Map<Language, Translation> = serde_json::from_value(json!({
        "de": {"settings": {"general": "Allgemein", "general:search": "Wasser, trinken",
                            "general.bar": "Leiste", "general.h": "Aussehen",
                            "general.bar:detail": "Über allem."}},
        "de-AT": {"settings": {"general.bar": "Balken", "general.look.plain": "Schlicht"}},
        "fr": {"settings": {"general": "Général"}},
    }))
    .unwrap();
    let said = |languages: &[&str]| page.said_in(&translations_for(&all, languages));
    let austrian = said(&["de-AT", "fr"]);
    assert_eq!(austrian.title.0, "Allgemein");
    assert_eq!(
        austrian.search.iter().map(|w| &*w.0).collect::<Vec<_>>(),
        ["water", "Wasser", "trinken"]
    );
    let labels: Vec<_> = austrian
        .rows
        .iter()
        .map(|row| match row {
            SettingsRow::Heading { title, .. } => title.0.clone(),
            SettingsRow::Switch { label, detail, .. } => {
                format!("{label}: {}", detail.as_ref().unwrap())
            }
            SettingsRow::Choice { label, choices, .. } => format!("{label}: {}", choices[0].label),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(labels, ["Aussehen", "Balken: Über allem.", "Look: Schlicht"]);
    // Who reads English best sees the manifest's own words, whatever comes after.
    assert_eq!(said(&["en-US", "de"]), page);
    assert_eq!(said(&["ja"]), page);
}
