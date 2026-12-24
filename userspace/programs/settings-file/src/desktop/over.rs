// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lists of desktop.json(5) as they are written over what a file has:
//! a key the desktop does not know, and an entry with a mistake, stay in
//! the file for the person who wrote them.

use serde_json::{Map, Value};

use super::Item;
use crate::Reading;

/// The list `icons.items` that says `now`, written over the file's list
/// `old`. `was` are the icons the list had: one of them that is not in
/// `now` goes, with every entry of its launcher.
#[must_use]
pub fn items_over(old: Option<&Value>, was: &[Item], now: &[Item]) -> Value {
    let old = old.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    // What is wrong in the list is said when it is read for the desktop.
    let mut reading = Reading::new("");
    let read: Vec<Option<Item>> = old.iter().map(|entry| reading.icon_item("", entry)).collect();
    let has = |items: &[Item], id: &str| items.iter().any(|item| item.launcher == id);
    let first = |id: &str| {
        read.iter().position(|item| item.as_ref().is_some_and(|item| item.launcher == id))
    };
    // Each entry that is no icon of the list goes after the one of those
    // that it follows in the file, or before them all.
    let mut after: Vec<(Option<&str>, &Value)> = Vec::new();
    let mut last = None;
    for (at, (entry, item)) in old.iter().zip(&read).enumerate() {
        match item {
            Some(item) if has(now, &item.launcher) && first(&item.launcher) == Some(at) => {
                last = Some(item.launcher.as_str());
            }
            Some(item) if has(was, &item.launcher) && !has(now, &item.launcher) => {}
            _ => after.push((last, entry)),
        }
    }
    let mut list: Vec<Value> = following(&after, None);
    for item in now {
        let found = first(&item.launcher).and_then(|at| Some((&old[at], read[at].as_ref()?)));
        list.push(match found {
            Some((entry, read)) => item_over(entry, read, item),
            None => item.value(),
        });
        list.extend(following(&after, Some(&item.launcher)));
    }
    Value::Array(list)
}

/// The entries of `after` that go after the icon `id`, or before them all.
fn following(after: &[(Option<&str>, &Value)], id: Option<&str>) -> Vec<Value> {
    let here = after.iter().filter(|(follows, _)| *follows == id);
    here.map(|(_, entry)| (*entry).clone()).collect()
}

/// The icon `item` written over `entry`, which was read as `read`.
fn item_over(entry: &Value, read: &Item, item: &Item) -> Value {
    // A launcher written alone holds nothing but what the item says.
    let Some(entry) = entry.as_object() else { return item.value() };
    let mut entry = entry.clone();
    let new = item.value();
    for (key, changed) in [("name", read.name != item.name), ("at", read.at != item.at)] {
        if !changed {
            continue;
        }
        match new.get(key) {
            Some(value) => entry.insert(key.to_owned(), value.clone()),
            None => entry.remove(key),
        };
    }
    Value::Object(entry)
}

/// The list of a screen's desktops that has the names `names`, empty for a
/// desktop without one, written over the file's list `old`.
#[must_use]
pub fn desktops_over(old: Option<&Value>, names: &[String]) -> Value {
    let old = old.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let mut reading = Reading::new("");
    let mut list: Vec<Value> = (0..names.len().max(old.len()))
        .map(|at| {
            let name = names.get(at).map_or("", String::as_str);
            let entry = old.get(at);
            let read = entry.map_or_default(|entry| reading.desktop("", entry));
            match entry {
                Some(entry) if read == name => entry.clone(),
                _ => {
                    let object = entry.and_then(Value::as_object).cloned();
                    let mut object: Map<String, Value> = object.unwrap_or_default();
                    if name.is_empty() {
                        object.remove("name");
                    } else {
                        object.insert("name".to_owned(), name.into());
                    }
                    Value::Object(object)
                }
            }
        })
        .collect();
    // The desktops at the end that hold nothing need no entry.
    let nothing = |entry: &Value| entry.as_object().is_some_and(Map::is_empty);
    while list.len() > names.len() && list.last().is_some_and(nothing) {
        list.pop();
    }
    Value::Array(list)
}

/// Where the desktop at `place` of a row is, from 0, once the desktops went
/// as `goes` says: each is at the place there now, or was closed. One that
/// was not there is still to come, and keeps its place.
#[must_use]
pub fn place_now(goes: &[Option<u32>], place: u32) -> Option<u32> {
    let went = usize::try_from(place).ok().and_then(|at| goes.get(at));
    went.copied().unwrap_or(Some(place))
}

/// The object `wallpaper.screens` with the picture of each desktop of
/// `screen` where [`place_now`] has the desktop, written over the file's
/// `old`.
#[must_use]
pub fn screens_over(old: Option<&Value>, screen: &str, goes: &[Option<u32>]) -> Value {
    let mut screens = old.cloned().unwrap_or_else(|| Value::Object(Map::new()));
    let its = screens.get_mut(screen).and_then(|its| its.get_mut("desktops"));
    let Some(desktops) = its.and_then(Value::as_object_mut) else { return screens };
    let went = std::mem::take(desktops).into_iter().filter_map(|(key, its)| {
        // The file counts from 1. An entry whose key is no such number is a
        // mistake, and stays.
        let Some(place) = key.parse::<u32>().ok().and_then(|number| number.checked_sub(1)) else {
            return Some((key, its));
        };
        Some(((place_now(goes, place)? + 1).to_string(), its))
    });
    desktops.extend(went);
    screens
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::At;
    use super::*;

    fn item(launcher: &str) -> Item {
        Item::new(launcher)
    }

    #[test]
    fn keys_and_entries_the_desktop_does_not_understand_stay_in_the_icons() {
        let old = json!([
            {"note": "first"},
            {"launcher": "a", "color": "red", "name": 7},
            "b",
            {"launcher": "a", "name": "twice"},
            {"launcher": "c", "at": [1, 1], "color": "blue"}
        ]);
        let was = [item("a"), item("b"), Item { at: Some(At::new(1.0, 1.0)), ..item("c") }];
        let moved = Item { at: Some(At::new(2.0, 0.0)), ..item("a") };
        let now = [was[2].clone(), moved, item("d")];
        let written = items_over(Some(&old), &was, &now);
        let expected = json!([
            {"note": "first"},
            {"launcher": "c", "at": [1, 1], "color": "blue"},
            {"launcher": "a", "color": "red", "name": 7, "at": [2, 0]},
            {"launcher": "a", "name": "twice"},
            {"launcher": "d"}
        ]);
        assert_eq!(written, expected);
        // One that is taken off goes with every entry of it.
        let written = items_over(Some(&old), &was, &was[1..]);
        let expected = json!([
            {"note": "first"},
            {"launcher": "b"},
            {"launcher": "c", "at": [1, 1], "color": "blue"}
        ]);
        assert_eq!(written, expected);
        assert_eq!(items_over(None, &[], &[item("a")]), json!([{"launcher": "a"}]));
    }

    #[test]
    fn keys_and_entries_the_desktop_does_not_understand_stay_in_the_desktops() {
        let old = json!([{"name": "Work", "color": "red"}, "Play", {"name": 7}, {"tint": 1}, {}]);
        let names = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
        let written = desktops_over(Some(&old), &names(&["Mail", "", "", "Music"]));
        let expected = json!([
            {"name": "Mail", "color": "red"}, "Play", {"name": 7}, {"tint": 1, "name": "Music"}
        ]);
        assert_eq!(written, expected);
        let written = desktops_over(Some(&old), &[]);
        assert_eq!(written, json!([{"color": "red"}, "Play", {"name": 7}, {"tint": 1}]));
        assert_eq!(desktops_over(None, &names(&["", "a"])), json!([{}, {"name": "a"}]));
    }

    #[test]
    fn a_picture_goes_with_its_desktop_and_one_that_waits_stays() {
        let old = json!({
            "a/0": {"fit": "tile", "desktops": {"1": "tide", "3": "ember", "7": "aurora", "x": 1}},
            "b/0": {"picture": "tide"}
        });
        // The third of three went first, and the second was closed.
        let goes = [Some(1), None, Some(0)];
        let expected = json!({
            "a/0": {"fit": "tile", "desktops": {"2": "tide", "1": "ember", "7": "aurora", "x": 1}},
            "b/0": {"picture": "tide"}
        });
        assert_eq!(screens_over(Some(&old), "a/0", &goes), expected);
        assert_eq!(screens_over(Some(&old), "b/0", &goes), old);
        assert_eq!(screens_over(Some(&old), "c/0", &goes), old);
        assert_eq!(screens_over(None, "a/0", &goes), json!({}));
        assert_eq!([1, 2, 3].map(|place| place_now(&goes, place)), [None, Some(0), Some(3)]);
    }
}
