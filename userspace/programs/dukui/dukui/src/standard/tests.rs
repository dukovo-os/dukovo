// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeSet;
use std::path::Path;

use super::*;

/// `CamelCase` as the kebab case of a command's ID.
fn kebab(name: &str) -> String {
    let mut kebab = String::new();
    for (position, letter) in name.chars().enumerate() {
        if letter.is_uppercase() && position > 0 {
            kebab.push('-');
        }
        kebab.extend(letter.to_lowercase());
    }
    kebab
}

fn group_name(group: StandardGroup) -> String {
    format!("{group:?}").to_lowercase()
}

/// The reserved table's `[standard]` names, each as `group.kebab-name`.
fn reserved() -> BTreeSet<String> {
    let text = include_str!("../../../interface/reserved.toml");
    let file: toml::Table = toml::from_str(text).unwrap();
    let standard = file["standard"].as_table().unwrap();
    standard
        .iter()
        .flat_map(|(group, names)| {
            names
                .as_array()
                .unwrap()
                .iter()
                .map(move |name| format!("{group}.{}", kebab(name.as_str().unwrap())))
        })
        .collect()
}

#[test]
fn the_variants_are_the_names_of_the_reserved_table_both_ways() {
    let ours: BTreeSet<String> = Standard::all()
        .iter()
        .map(|standard| {
            format!("{}.{}", group_name(standard.group()), kebab(&format!("{standard:?}")))
        })
        .collect();
    let reserved = reserved();
    let missing: Vec<_> = reserved.difference(&ours).collect();
    let extra: Vec<_> = ours.difference(&reserved).collect();
    assert!(missing.is_empty(), "reserved names with no variant: {missing:?}");
    assert!(extra.is_empty(), "variants with no reserved name: {extra:?}");
}

#[test]
fn an_id_is_its_group_and_its_name_in_kebab_case() {
    for standard in Standard::all() {
        let expected =
            format!("{}.{}", group_name(standard.group()), kebab(&format!("{standard:?}")));
        assert_eq!(standard.id(), expected);
        assert_eq!(standard.attributes().standard, Some(standard.id()));
    }
    assert_eq!(Standard::SelectAll.id(), "edit.select-all");
    assert_eq!(Standard::EmojiAndSymbols.id(), "edit.emoji-and-symbols");
}

#[test]
fn all_lists_each_command_once_in_the_order_of_the_table() {
    let all = Standard::all();
    assert_eq!(all.len(), ENTRIES.len());
    for (position, standard) in all.iter().enumerate() {
        assert_eq!(*standard as usize, position);
        assert_eq!(ENTRIES[position].standard, *standard);
    }
}

#[test]
fn from_id_finds_each_command_and_only_those() {
    for standard in Standard::all() {
        assert_eq!(Standard::from_id(standard.id()), Some(*standard));
    }
    assert_eq!(Standard::from_id("edit.select-all"), Some(Standard::SelectAll));
    assert_eq!(Standard::from_id("edit.SelectAll"), None);
    assert_eq!(Standard::from_id("dukui.palette"), None);
    assert_eq!(Standard::from_id(""), None);
}

#[test]
fn every_command_has_its_english_label() {
    assert_eq!(Standard::SelectAll.message().unwrap().in_english(), "Select All");
    assert_eq!(Standard::PasteAsText.message().unwrap().in_english(), "Paste as Text");
    assert_eq!(Standard::EmojiAndSymbols.message().unwrap().in_english(), "Emoji & Symbols");
    assert_eq!(Standard::ShowShortcuts.message().unwrap().in_english(), "Show Keyboard Shortcuts");
    for standard in Standard::all() {
        let label = standard.message().unwrap().in_english();
        assert!(!label.is_empty() && !label.starts_with("dukui-"), "{}: {label}", standard.id());
    }
}

#[test]
fn every_icon_is_in_the_system_icon_set() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dukui-render/icons/index.toml");
    let file: toml::Table = toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let names: BTreeSet<&str> = file["icon"]
        .as_array()
        .unwrap()
        .iter()
        .map(|icon| icon["name"].as_str().unwrap())
        .collect();
    let mut with_icon = 0;
    for standard in Standard::all() {
        if let Some(icon) = standard.attributes().icon {
            assert!(names.contains(icon), "{}: no icon named {icon}", standard.id());
            with_icon += 1;
        }
    }
    assert!(with_icon > 0);
    assert_eq!(Standard::Undo.attributes().icon, Some("edit-undo"));
    assert_eq!(Standard::Quit.attributes().icon, None);
}

#[test]
fn a_standard_command_has_no_shortcut_of_its_own() {
    for standard in Standard::all() {
        assert!(standard.attributes().shortcuts.is_empty(), "{}", standard.id());
    }
    assert!(Standard::keyed().is_empty(), "the keymap gives their keys");
}
