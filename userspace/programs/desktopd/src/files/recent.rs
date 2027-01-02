// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that were opened or saved last: with each app, which the menu of
//! its button on the taskbar has over its tasks ([`list`]), and with any, of
//! which the Super menu has a few ([`RecentFiles::last`]).
//!
//! docd(8) keeps them, and keeps none for a person who turned
//! `super_menu.show_recent` off. It says when they are others, and the desk
//! reads them again then ([`RecentFiles::read`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use dukui::format;
use dukui::{Text, t};
use file_kit::list::{self, Item, What};
use file_kit::{kinds, names};
use file_work::apps::Recent;
use file_work::split;
use settings_file::files::{self, Files};
use uninstall::bundle_of;

use crate::menus::{Entry, Icon, Line, line};

/// How many files the menu of an app has.
const MOST: usize = 8;

/// How many of all are kept for the Super menu.
const LAST_MOST: usize = 4;

/// What a line of such a file asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileAct {
    /// Open the file at this path with the app that has this launcher.
    Open(String, String),
    /// Take the file at this path off the list of recent files.
    Forget(String),
}

/// A file as the menus show it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RecentFile {
    path: String,
    /// Its name, safe to show.
    name: String,
    /// The name of the folder it is in, for one of two with the same name.
    folder: String,
    icon: &'static str,
}

/// The files of each app, the last used first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecentFiles {
    /// By the launcher of the app, or by its bundle where an app chose or
    /// saved the file by itself: docd does not know its launcher then.
    /// Each has its place among all files, by when it was used.
    of: HashMap<String, Vec<(usize, RecentFile)>>,
    /// The last of all, whatever app they were used with, with the second
    /// from 1970 when that was.
    last: Vec<(Arc<Item>, u64)>,
}

impl RecentFiles {
    /// Those of `recent` that are there, the last used first, for the person
    /// whose home folder is `home`. It waits for the drives they are on.
    #[must_use]
    pub fn read(recent: Vec<Recent>, home: &Path) -> RecentFiles {
        let own = home.join(files::PERSONAL);
        let (settings, _) = Files::read(Path::new(files::SYSTEM), Some(&own));
        let last = last(&recent);
        let mut of: HashMap<String, Vec<(usize, RecentFile)>> = HashMap::new();
        for (place, Recent { path, app, .. }) in recent.into_iter().enumerate() {
            let (Some(app), Some((folder, name))) = (app, split(&path)) else { continue };
            let files = of.entry(app).or_default();
            if files.len() < MOST && Path::new(&path).is_file() {
                let file = RecentFile {
                    name: names::of_file(name, settings.endings).into_owned(),
                    folder: format::file_name(split(folder).map_or(folder, |(_, own)| own))
                        .into_owned(),
                    icon: kinds::of(name, What::File, None).icon(),
                    path,
                };
                files.push((place, file));
            }
        }
        RecentFiles { of, last }
    }

    /// The last files of all, the last used first, each with the second from
    /// 1970 when that was.
    #[must_use]
    pub fn last(&self) -> &[(Arc<Item>, u64)] {
        &self.last
    }

    /// Those of the app `launcher`.
    fn of(&self, launcher: &str) -> Vec<&RecentFile> {
        let apps = [Some(launcher), bundle_of(launcher)];
        let files = apps.into_iter().flatten().filter_map(|app| self.of.get(app));
        let mut files: Vec<&(usize, RecentFile)> = files.flatten().collect();
        files.sort_unstable_by_key(|(place, _)| *place);
        files.into_iter().take(MOST).map(|(_, file)| file).collect()
    }
}

/// The first of `recent` that are there. An app can have a whole folder too,
/// which is no file.
fn last(recent: &[Recent]) -> Vec<(Arc<Item>, u64)> {
    let files = recent.iter().filter_map(|used| {
        let item = list::at(std::slice::from_ref(&used.path)).pop()?;
        let at = u64::try_from(used.at.0).unwrap_or(0);
        (item.what != What::Folder).then(|| (Arc::new(item), at))
    });
    files.take(LAST_MOST).collect()
}

/// The files of the app `launcher` under their heading, each with a menu of
/// its own that takes it out. Empty for one that has none.
#[must_use]
pub fn list(launcher: &str, recent: &RecentFiles) -> Vec<Entry> {
    let files = recent.of(launcher);
    let is_one_of_two =
        |file: &RecentFile| files.iter().filter(|other| other.name == file.name).count() > 1;
    let lines = files.iter().map(|file| {
        let words = if is_one_of_two(file) {
            t!("recent-file-in", file = file.name.as_str(), folder = file.folder.as_str())
        } else {
            Text::data(&file.name)
        };
        let open = FileAct::Open(file.path.clone(), launcher.to_owned());
        let forget = line("forget-file", t!("forget"), FileAct::Forget(file.path.clone()).into());
        Line {
            icon: Some(Icon::Set(file.icon)),
            submenu: vec![forget.into()],
            ..line(&format!("recent:{}", file.path), words, open.into())
        }
        .into()
    });
    let lines: Vec<Entry> = lines.collect();
    let heading = (!lines.is_empty()).then(|| Entry::Heading(t!("recent")));
    heading.into_iter().chain(lines).collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use file_work::plan::Moment;

    use super::*;
    use crate::scratch;
    use crate::text::english;

    #[test]
    fn the_last_files_are_those_of_every_app_that_are_there() {
        let home = scratch::folder("recent-files-of-all");
        let of = |name: &str| home.join(name).to_str().unwrap().to_owned();
        fs::create_dir_all(home.join("work")).unwrap();
        for number in 0..6 {
            fs::write(home.join(format!("{number}.txt")), "").unwrap();
        }
        let used = |(at, name): (i64, &str)| Recent {
            path: of(name),
            at: Moment(at, 0),
            times: 1,
            app: (name != "1.txt").then(|| "org.notes".to_owned()),
        };
        let names = ["gone.txt", "0.txt", "work", "1.txt", "2.txt", "3.txt", "4.txt"];
        let recent = (0..7).rev().zip(names).map(used).collect();
        let recent = RecentFiles::read(recent, &home);
        let last: Vec<_> = recent.last().iter().map(|(item, at)| (&*item.name, *at)).collect();
        assert_eq!(last, [("0.txt", 5), ("1.txt", 3), ("2.txt", 2), ("3.txt", 1)]);
    }

    #[test]
    fn an_app_has_its_last_files_that_are_there_with_the_folder_where_two_have_one_name() {
        let home = scratch::folder("recent-files");
        let of = |name: &str| home.join(name).to_str().unwrap().to_owned();
        fs::create_dir_all(home.join("work")).unwrap();
        for name in ["plan.txt", "work/plan.txt", "coast.jpg", "a\u{202e}b.txt"] {
            fs::write(home.join(name), "").unwrap();
        }
        let used = |name: &str, app: Option<&str>| Recent {
            path: of(name),
            at: <_>::default(),
            times: 1,
            app: app.map(str::to_owned),
        };
        let (notes, bundle) = (Some("org.notes/main"), Some("org.notes"));
        let recent = vec![
            used("plan.txt", bundle),
            used("gone.txt", notes),
            used("coast.jpg", notes),
            used("work/plan.txt", notes),
            used("a\u{202e}b.txt", Some("editor")),
            used("work", notes),
            used("plan.txt", None),
        ];
        let recent = RecentFiles::read(recent, &home);
        let said = |app: &str| -> Vec<String> {
            let menu = list(app, &recent).into_iter().map(|entry| match entry {
                Entry::Heading(words) => format!("[{}]", english(&words)),
                Entry::Line(line) => {
                    assert_eq!(line.submenu.len(), 1);
                    format!("{} {:?}", english(&line.words), line.icon.unwrap())
                }
                other => format!("{other:?}"),
            });
            menu.collect()
        };
        let home_name = home.file_name().unwrap().to_str().unwrap();
        let expected = [
            "[Recent]".to_owned(),
            format!("plan.txt in {home_name} Set(\"text-x-generic\")"),
            "coast.jpg Set(\"image-x-generic\")".to_owned(),
            "plan.txt in work Set(\"text-x-generic\")".to_owned(),
        ];
        assert_eq!(said("org.notes/main"), expected);
        assert_eq!(said("editor")[1], "a\u{25a1}b.txt Set(\"text-x-generic\")");
        assert!(said("terminal").is_empty());
    }

    #[test]
    fn no_app_has_more_than_a_person_picks_from() {
        let home = scratch::folder("recent-files-many");
        let recent = (0..20).map(|number| {
            let path = home.join(format!("{number}.txt"));
            fs::write(&path, "").unwrap();
            let app = Some(if number % 2 == 0 { "org.notes" } else { "org.notes/main" }.into());
            Recent { path: path.to_str().unwrap().into(), at: <_>::default(), times: 1, app }
        });
        let recent = RecentFiles::read(recent.collect(), &home);
        let names: Vec<&str> = recent.of("org.notes/main").iter().map(|its| &*its.name).collect();
        assert_eq!(names[..3], ["0.txt", "1.txt", "2.txt"]);
        assert_eq!(names.len(), MOST);
    }
}
