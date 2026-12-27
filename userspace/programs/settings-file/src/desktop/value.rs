// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A setting as its file has it, by its key: what a program shows that
//! changes any of them, as Settings does.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::{Desktop, IconScreens, Item, KEYS, Picture, ScreenWallpaper};

/// The word of `value` among `words`.
fn word<T: PartialEq>(words: &[(&'static str, T)], value: &T) -> Value {
    words.iter().find(|(_, its)| its == value).map_or(Value::Null, |(word, _)| json!(word))
}

/// What a screen has of its own.
fn screen(own: &ScreenWallpaper) -> Value {
    let desktops = own.desktops.iter();
    let desktops: Map<_, _> =
        desktops.map(|(number, its)| (number.to_string(), json!(its.word()))).collect();
    let parts = [
        ("picture", own.picture.as_ref().map(|picture| json!(picture.word()))),
        ("fit", own.fit.map(|fit| word(&super::Fit::WORDS, &fit))),
        ("desktops", (!desktops.is_empty()).then(|| desktops.into())),
    ];
    let parts = parts.into_iter().filter_map(|(key, value)| Some((key.to_owned(), value?)));
    parts.collect::<Map<_, _>>().into()
}

/// The desktops of each screen, one without a name as an empty object.
fn names(desktops: &BTreeMap<String, Vec<String>>) -> Value {
    let desktop = |name: &String| {
        if name.is_empty() { json!({}) } else { json!({ "name": name }) }
    };
    let screens = desktops.iter();
    let screens = screens.map(|(key, row)| (key.clone(), row.iter().map(desktop).collect()));
    screens.collect::<Map<_, Value>>().into()
}

impl Desktop {
    /// The names of the keys, such as `taskbar.size`, but `fixed`.
    pub fn keys() -> impl Iterator<Item = &'static str> {
        KEYS.iter().map(|(name, _)| *name)
    }

    /// The setting `key` as the file would have it. Nothing for no key of
    /// the file's.
    #[must_use]
    pub fn value(&self, key: &str) -> Option<Value> {
        use super::{
            BarScreens, BarWindows, DesktopsButton, Edge, Fit, Labels, PowerButton, PreviewSize,
            Reach, Sort,
        };
        let (bar, menu, wallpaper) = (&self.taskbar, &self.super_menu, &self.wallpaper);
        Some(match key {
            "main_screen" => json!(self.main_screen),
            "taskbar.edge" => word(&Edge::WORDS, &bar.edge),
            "taskbar.size" => json!(bar.size),
            "taskbar.transparency" => json!(bar.transparency),
            "taskbar.locked" => json!(bar.locked),
            "taskbar.hide" => json!(bar.hide),
            "taskbar.labels" => word(&Labels::WORDS, &bar.labels),
            "taskbar.screens" => word(&BarScreens::WORDS, &bar.screens),
            "taskbar.windows" => word(&BarWindows::WORDS, &bar.windows),
            "taskbar.date" => json!(bar.date),
            "taskbar.seconds" => json!(bar.seconds),
            "taskbar.battery_percent" => json!(bar.battery_percent),
            "taskbar.pinned" => json!(bar.pinned),
            "taskbar.hidden_icons" => json!(bar.hidden_icons),
            "taskbar.desktops_button" => word(&DesktopsButton::WORDS, &bar.desktops_button),
            "taskbar.show_desktop" => json!(bar.show_desktop),
            "taskbar.look_through" => json!(bar.look_through),
            "previews.show" => json!(self.previews.show),
            "previews.size" => word(&PreviewSize::WORDS, &self.previews.size),
            "previews.wait_ms" => json!(self.previews.wait_ms),
            "previews.peek" => json!(self.previews.peek),
            "switcher.desktops" => word(&Reach::WORDS, &self.switcher.desktops),
            "switcher.screens" => word(&Reach::WORDS, &self.switcher.screens),
            "switcher.minimized" => json!(self.switcher.minimized),
            "spread.minimized" => json!(self.spread.minimized),
            "spread.titles" => json!(self.spread.titles),
            "super_menu.pinned" => json!(menu.pinned),
            "super_menu.show_pinned" => json!(menu.show_pinned),
            "super_menu.show_recent" => json!(menu.show_recent),
            "super_menu.show_all" => json!(menu.show_all),
            "super_menu.show_person" => json!(menu.show_person),
            "super_menu.power_button" => word(&PowerButton::WORDS, &menu.power_button),
            "super_menu.places" => menu.places.value(),
            "wallpaper.picture" => json!(wallpaper.picture.word()),
            "wallpaper.fit" => word(&Fit::WORDS, &wallpaper.fit),
            "wallpaper.span" => json!(wallpaper.span),
            "wallpaper.match_theme" => json!(wallpaper.match_theme),
            "wallpaper.slide_minutes" => json!(wallpaper.slide_minutes),
            "wallpaper.slide_folder" => {
                let folder = wallpaper.slide_folder.clone().map(Picture::File);
                json!(folder.map(|folder| folder.word()))
            }
            "wallpaper.screens" => {
                let screens = wallpaper.screens.iter();
                screens.map(|(key, own)| (key.clone(), screen(own))).collect::<Map<_, _>>().into()
            }
            "center.tiles" => json!(self.center.tiles),
            "clock.week_numbers" => json!(self.clock.week_numbers),
            "icons.show" => json!(self.icons.show),
            "icons.items" => self.icons.items.iter().map(Item::value).collect(),
            "icons.size" => json!(self.icons.size),
            "icons.grid" => json!(self.icons.grid),
            "icons.arrange" => json!(self.icons.arrange),
            "icons.sort" => word(&Sort::WORDS, &self.icons.sort),
            "icons.one_press" => json!(self.icons.one_press),
            "icons.screens" => word(&IconScreens::WORDS, &self.icons.screens),
            "icons.files" => json!(self.icons.files),
            "icons.home" => json!(self.icons.home),
            "icons.computer" => json!(self.icons.computer),
            "icons.trash" => json!(self.icons.trash),
            "icons.drives" => json!(self.icons.drives),
            "desktops" => names(&self.desktops),
            "menus.hidden" => json!(self.hidden_lines),
            "clipboard.history" => json!(self.clipboard.history),
            "clipboard.hours" => json!(self.clipboard.hours),
            "session.open_again" => json!(self.session.open_again),
            "session.startup" => json!(self.session.startup),
            "session.startup_off" => json!(self.session.startup_off),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Whose;
    use super::*;

    /// A file that has every key, each other than as built.
    const EVERY: &str = r##"{
        "main_screen": "DEL U2720Q",
        "taskbar": {"edge": "left", "size": 56, "transparency": 60, "locked": false, "hide": true,
            "labels": "when-room", "screens": "main", "windows": "every", "date": false,
            "seconds": true, "battery_percent": true, "pinned": ["help"],
            "hidden_icons": ["volume", "notifications"], "desktops_button": "never",
            "show_desktop": false, "look_through": true},
        "previews": {"show": false, "size": "large", "wait_ms": 100, "peek": false},
        "switcher": {"desktops": "all", "screens": "this", "minimized": false},
        "spread": {"minimized": true, "titles": false},
        "super_menu": {"pinned": ["org.dukovo.suits/main"], "show_pinned": false,
            "show_recent": false, "show_all": false, "show_person": false,
            "power_button": "sleep",
            "places": {"order": ["help", "/data"], "hidden": ["settings"], "added": ["/data"]}},
        "wallpaper": {"picture": "#1b3a5c", "fit": "tile", "span": true, "match_theme": false,
            "slide_minutes": 30, "slide_folder": "/users/ada/Pictures",
            "screens": {"virtio0/0": {"picture": "fog", "fit": "fit",
                "desktops": {"2": "/users/ada/sea.jpg"}}}},
        "menus": {"hidden": {"app": ["details", "task:daily"]}},
        "clipboard": {"history": true, "hours": 24},
        "session": {"open_again": false, "startup": ["terminal", "help"],
            "startup_off": ["help"]},
        "center": {"tiles": ["network"]},
        "clock": {"week_numbers": true},
        "icons": {"show": false, "items": [{"launcher": "help", "name": "Aid", "at": [1, 2.5]}],
            "size": 96, "grid": false, "arrange": true, "sort": "kind", "one_press": true,
            "screens": "all", "files": false, "home": true, "computer": true, "trash": false,
            "drives": true},
        "desktops": {"DP-1": [{"name": "Work"}, {}]}
    }"##;

    #[test]
    fn what_a_key_is_said_to_be_reads_as_the_same_setting() {
        let mut every = Desktop::default();
        assert_eq!(every.lay("every", EVERY, Whose::Person), [""; 0]);
        for from in [Desktop::default(), every.clone()] {
            let mut read = every.clone();
            for key in Desktop::keys() {
                let value = from.value(key).unwrap_or_else(|| panic!("{key} has no value"));
                // A key without a value is as if it were not in the file.
                if value.is_null() {
                    continue;
                }
                assert!(from != every || Desktop::default().value(key) != Some(value.clone()));
                let file = match key.split_once('.') {
                    Some((group, within)) => json!({ group: { within: value } }),
                    None => json!({ key: value }),
                };
                let mut alone = Desktop::default();
                assert_eq!(alone.lay("said", &file.to_string(), Whose::Person), [""; 0], "{key}");
                assert_eq!(alone.value(key), from.value(key), "{key}");
                read.lay("said", &file.to_string(), Whose::Person);
            }
            assert!(from != every || read == every);
        }
        assert_eq!(Desktop::default().value("taskbar.color"), None);
    }
}
