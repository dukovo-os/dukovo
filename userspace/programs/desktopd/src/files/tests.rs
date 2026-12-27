// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;

use super::*;
use crate::text::english;

/// Each entry of `menu` in a few words: a heading, or a line with its icon.
fn said(menu: &[Entry]) -> Vec<String> {
    let entry = |entry: &Entry| match entry {
        Entry::Heading(words) => format!("[{}]", english(words)),
        Entry::Line(Line { words, icon: Some(Icon::Set(icon)), .. }) => {
            format!("{} ({icon})", english(words))
        }
        other => format!("{other:?}"),
    };
    menu.iter().map(entry).collect()
}

#[test]
fn the_list_has_the_favorites_the_last_folders_that_are_there_and_the_tasks() {
    let home = std::env::temp_dir().join(format!("desktopd-files-{}", std::process::id()));
    let of = |name: &str| home.join(name).to_str().unwrap().to_owned();
    for folder in ["documents", "Taxes", "At the lake", "Old/Letters", ".config"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    fs::create_dir_all(home.join(lately::FILE).parent().unwrap()).unwrap();
    assert_eq!(said(&list(&Folders::read(&home)))[..1], ["[Tasks]"]);

    let favorites = [
        serde_json::json!({ "path": of("Taxes"), "name": "Taxes 2026" }),
        serde_json::json!({ "path": of("gone") }),
        serde_json::json!({ "path": of("documents") }),
    ];
    let settings = serde_json::json!({ "sidebar": { "favorites": favorites } });
    let recent = ["At the lake", "Taxes", "gone", "Old/Letters"].map(of);
    let state = serde_json::json!({ "folders": recent });
    let [settings_at, state_at] = kept_in(&home);
    fs::write(settings_at, settings.to_string()).unwrap();
    fs::write(state_at, state.to_string()).unwrap();

    let menu = list(&Folders::read(&home));
    assert_eq!(
        said(&menu),
        [
            "[Pinned]",
            "Taxes 2026 (folder)",
            "Documents (folder-documents)",
            "[Recent folders]",
            "At the lake (folder)",
            "Letters (folder)",
            "[Tasks]",
            "Show running work (folder-copy)",
            "Empty the Trash... (user-trash-full)",
        ]
    );
    let opens = |at: usize| match &menu[at] {
        Entry::Line(line) => line.action.clone(),
        _ => None,
    };
    assert_eq!(opens(1), Some(Opens::Folder(home.join("Taxes")).into()));
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn the_launcher_of_atlas_has_all_that_it_is_opened_for() {
    let folder = || PathBuf::from("/volumes/SANDISK");
    let all = [
        Opens::Folder(folder()),
        Opens::BySize(folder()),
        Opens::Computer,
        Opens::Trash,
        Opens::Recent,
        Opens::BringIn(folder()),
        Opens::Work,
        Opens::Following(7),
        Opens::Names(7, 3),
        Opens::Password(7),
        Opens::EmptyTrash,
    ];
    let launchers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let atlas = launchers::system_launcher(&launchers, ATLAS).unwrap();
    for opens in all {
        let (task, _) = opens.clone().start();
        assert!(atlas.command(task.as_deref()).is_some(), "{opens:?}");
    }
}

#[test]
fn atlas_is_started_with_a_task_and_in_the_folder() {
    let here = Some("here".to_owned());
    let stick = PathBuf::from("/volumes/SANDISK");
    assert_eq!(Opens::Folder(stick.clone()).start(), (here, Some(stick)));
    assert_eq!(Opens::Work.start(), (Some("work".to_owned()), None));
    assert!(is_in_menus("work") && !is_in_menus(HERE));
    assert!(is_about_a_folder(HERE) && !is_about_a_folder("work"));
}
