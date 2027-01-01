// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus: that each line has words, a picture that is there and a key
//! of its own, and what a line allows where.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dukui::Text;
use file_work::ask::Doing;
use file_work::drives::{Drive as Said, Kind, State, Whose};
use file_work::network::{self, Computer, Place, Typed};
use file_work::phones::{self, Phone};
use file_work::plan::{Act, Moment};
use file_work::shared::Off;
use finding::order::{Rank, Why};
use launchers::openers::Opener;
use settings_file::desktop::Hidden;
use settings_file::files::Look;

use super::edited::EDITED;
use super::{Around, Does, Goal, Line, Menu, Part, Template};
use crate::drives::Drive;
use crate::list::{Facts, Found, FoundIn, Item, Leads, There, What};
use crate::order::{Column, Groups};
use crate::paste::Pasting;
use crate::places::{Places, Where};
use crate::scratch::{facts, item, said};
use crate::search::Search;
use crate::settings::Favorite;
use crate::views::{View, first};

/// The pictures of the system's set.
const PICTURES: &str = include_str!("../../../dukui/dukui-render/icons/index.toml");

/// A window of dana's at a place, for an [`Around`] to borrow from.
struct Window {
    places: Places,
    at: Where,
    view: View,
    chosen: Vec<Arc<Item>>,
}

impl Window {
    fn at(at: Where, chosen: impl IntoIterator<Item = Item>) -> Window {
        let places = Places::new("/users/dana");
        let view = first(&at, &crate::settings::Files::default(), &places);
        Window { places, at, view, chosen: chosen.into_iter().map(Arc::new).collect() }
    }

    fn in_folder(path: &str, chosen: impl IntoIterator<Item = Item>) -> Window {
        Window::at(Where::Folder(path.into()), chosen)
    }

    fn around(&self) -> Around<'_> {
        let rows = self.chosen.len() + 3;
        Around { chosen: &self.chosen, rows, ..Around::new(&self.places, &self.at, &self.view) }
    }
}

fn file(name: &str) -> Item {
    item(name, What::File).with_facts(facts(5, 0))
}

fn folder(name: &str) -> Item {
    item(name, What::Folder).with_facts(facts(0, 0))
}

fn line(menu: &Menu, does: &Does) -> Line {
    menu.lines().find(|line| line.does == *does).unwrap_or_else(|| panic!("no {does:?}")).clone()
}

fn has(menu: &Menu, does: &Does) -> bool {
    menu.lines().any(|line| line.does == *does)
}

fn app(launcher: &str, name: &str) -> Opener {
    Opener {
        launcher: launcher.into(),
        key: Some("0a".into()),
        name: name.into(),
        change: false,
        terminal: false,
        step: None,
        related: Vec::new(),
    }
}

fn drive(name: &str, kind: Kind, state: State) -> Drive {
    let is_open = !matches!(state, State::Locked | State::Unreadable);
    let said = Said {
        name: Some(name.into()),
        device: "sdb1".into(),
        place: is_open.then(|| format!("/volumes/{name}")),
        kind,
        state,
        format: None,
        size: 1,
        maker: None,
        number: None,
        whose: Whose::Files,
    };
    Drive { said, room: None, other: None }
}

#[test]
fn every_line_has_words_and_a_picture_that_is_in_the_set() {
    let window = Window::in_folder("/users/dana", [file("a.txt")]);
    let around = window.around();
    for does in Does::PLAIN {
        let line = around.line(does.clone());
        assert!(!said(&line.words).is_empty(), "{does:?} has no words");
        if let Some(icon) = line.icon {
            assert!(PICTURES.contains(&format!("\nname = \"{icon}\"\n")), "{does:?}: {icon}");
        }
    }
}

#[test]
fn a_key_does_one_thing_and_a_command_has_one_name() {
    let looks = Look::WORDS.map(|(_, look)| Does::Look(look));
    let mut keys = HashMap::new();
    let mut commands = HashSet::new();
    for does in Does::PLAIN.iter().chain(&looks) {
        assert!(commands.insert(does.command()), "{} is there twice", does.command());
        assert!(does.command().starts_with("files."));
        for key in does.keys() {
            let other = keys.insert(*key, does);
            assert!(other.is_none(), "{key} does {does:?} and {other:?}");
        }
    }
    assert_eq!(Does::NewTab.command(), "files.new-tab");
    assert_eq!(Does::Look(Look::Details).command(), "files.view-details");
}

#[test]
fn the_empty_part_offers_what_can_be_made_there_and_says_why_not() {
    let own = Template {
        path: "/users/dana/.local/share/templates/Letter.odt".into(),
        name: "Letter.odt".into(),
    };
    let mut templates = Template::of_the_system().to_vec();
    templates.push(own.clone());
    let window = Window::in_folder("/users/dana/documents", []);
    let around = Around { templates: &templates, ..window.around() };
    let menu = around.menu();
    assert_eq!(menu.name, "folder-empty-part");
    assert_eq!(line(&menu, &Does::NewFolder).refusal, None);
    let letter = line(&menu, &Does::NewFrom(own.path));
    assert_eq!((&*said(&letter.words), letter.icon), ("Letter", Some("folder-templates")));
    let text = line(&menu, &Does::NewFrom(templates[0].path.clone()));
    assert_eq!((&*said(&text.words), text.icon), ("Text document", Some("text-x-generic")));
    assert!(line(&menu, &Does::Paste).refusal.is_some(), "the clipboard is empty");
    let menu = Around { pasting: Pasting::Files, ..around }.menu();
    assert_eq!(line(&menu, &Does::Paste).refusal, None);
    // Nobody puts something into Dukovo's own folders by hand, nor beside
    // what another computer shares.
    for shut in ["/system/commands", "/network/nas"] {
        let window = Window::in_folder(shut, []);
        let around = Around { pasting: Pasting::Files, ..window.around() };
        for does in [Does::Paste, Does::NewFolder, Does::PasteLink] {
            assert!(around.refusal(&does).is_some(), "{does:?} in {shut}");
        }
        let bar = Menu { name: "", row: Vec::new(), parts: around.bar() };
        let offers_new = shut == "/system/commands";
        for menu in [bar, around.menu()] {
            assert_eq!(has(&menu, &Does::NewFolder), offers_new, "{shut}");
        }
    }
}

#[test]
fn undo_says_what_it_undoes() {
    let window = Window::in_folder("/users/dana", []);
    let undo = Doing {
        id: 1,
        act: Act::Move,
        count: 3,
        first: "a".into(),
        from: None,
        to: None,
        client: None,
    };
    let around = window.around();
    assert!(line(&around.menu(), &Does::Undo).refusal.is_some());
    let menu = Around { undo: Some(&undo), ..around }.menu();
    let undo = line(&menu, &Does::Undo);
    assert_eq!(said(&undo.words), "Undo moving 3 items");
    assert_eq!(undo.refusal, None);
    assert_eq!(undo.key(), Some("Ctrl+Z"));
}

#[test]
fn a_file_and_a_folder_have_the_lines_that_make_sense_for_them() {
    let menu = |chosen: Vec<Item>| Window::in_folder("/users/dana", chosen).around().menu();
    let of_file = menu(vec![file("a.txt")]);
    let of_folder = menu(vec![folder("work")]);
    let of_several = menu(vec![file("a.txt"), folder("work")]);
    assert_eq!(
        [of_file.name, of_folder.name, of_several.name],
        ["file", "folder", "several-files"]
    );
    for does in [Does::OpenInTab, Does::PasteInto, Does::OpenInTerminal] {
        assert!(has(&of_folder, &does) && !has(&of_file, &does), "{does:?}");
    }
    assert!(has(&of_file, &Does::UseAsTemplate) && !has(&of_folder, &Does::UseAsTemplate));
    assert!(has(&of_several, &Does::NewFolderWithThese));
    assert_eq!(said(&line(&of_file, &Does::Rename).words), "Rename");
    assert_eq!(said(&line(&of_several, &Does::Rename).words), "Rename 2 items…");
    let row = |menu: &Menu| menu.row.iter().map(|line| line.does.clone()).collect::<Vec<_>>();
    assert_eq!(row(&of_file), [Does::Cut, Does::Copy, Does::Rename, Does::Trash]);
    assert_eq!(row(&of_folder), [Does::Cut, Does::Copy, Does::Rename, Does::Share, Does::Trash]);
}

#[test]
fn a_folder_is_shared_unless_it_is_of_the_system_or_from_elsewhere() {
    let refused =
        |window: &Window, does: Does| window.around().line(does).refusal.map(|why| said(&why));
    let shares = [Does::Share, Does::ShareWithPeople, Does::ShareOnNetwork];
    for does in shares {
        let shown = Window::in_folder("/users/dana/work", []);
        assert_eq!(refused(&shown, does.clone()), None, "the folder that is shown");
        let chosen = Window::in_folder("/users/dana", [folder("work")]);
        assert_eq!(refused(&chosen, does.clone()), None);
        let file = Window::in_folder("/users/dana", [file("a.txt")]);
        assert_eq!(refused(&file, does.clone()).unwrap(), "Choose one folder to share");
        let two = Window::in_folder("/users/dana", [folder("a"), folder("b")]);
        assert!(refused(&two, does.clone()).is_some());
        for elsewhere in ["/network/nas/media", "/phones/pixel", "/system/settings"] {
            let shown = Window::in_folder(elsewhere, []);
            assert!(refused(&shown, does.clone()).is_some(), "{elsewhere}");
        }
        assert!(refused(&Window::at(Where::Trash, [folder("a")]), does).is_some());
    }
    let off = [Off::Sharing];
    let window = Window::in_folder("/users/dana", [folder("work")]);
    let managed = Around { off: &off, ..window.around() };
    assert!(managed.line(Does::ShareWithPeople).refusal.is_some());
    assert_eq!(
        managed.line(Does::ShareOnNetwork).refusal,
        None,
        "the network asks an administrator"
    );
}

#[test]
fn a_program_is_run_and_a_link_shows_where_it_leads() {
    let mut program = facts(5, 0);
    program.mode = 0o100_755;
    let window = Window::in_folder("/users/dana", [item("tool", What::File).with_facts(program)]);
    let menu = window.around().menu();
    assert_eq!(menu.name, "program");
    assert!(has(&menu, &Does::Run) && !has(&menu, &Does::Open));
    let link = |there| {
        let mut facts = facts(0, 0);
        facts.leads = Some(Leads { to: "b".into(), there });
        let window = Window::in_folder("/users/dana", [item("a", What::Link).with_facts(facts)]);
        window.around().menu()
    };
    assert!(has(&link(There::Is(What::File)), &Does::ShowTarget));
    assert!(has(&link(There::Is(What::Folder)), &Does::OpenInTab), "it opens as a folder");
    let broken = link(There::Nothing);
    assert!(has(&broken, &Does::PointElsewhere) && !has(&broken, &Does::ShowTarget));
}

#[test]
fn what_dukovo_or_an_app_keeps_is_copied_but_not_moved() {
    let window = Window::in_folder("/users/dana", [folder("documents")]);
    let menu = window.around().menu();
    for does in [Does::Cut, Does::Trash, Does::DeleteForGood, Does::MoveTo] {
        assert!(line(&menu, &does).refusal.is_some(), "{does:?}");
    }
    assert_eq!(line(&menu, &Does::Copy).refusal, None);
    assert_eq!(line(&menu, &Does::Rename).refusal, None, "after a question");
    assert_eq!(line(&menu, &Does::Open).refusal, None);
    let window = Window::in_folder("/applications", [folder("notes")]);
    let menu = window.around().menu();
    assert_eq!(menu.name, "app-folder");
    assert!(has(&menu, &Does::Uninstall) && has(&menu, &Does::LookInside));
    // Its key asks whether to uninstall it.
    assert_eq!(window.around().refusal(&Does::Trash), None);
    assert!(window.around().refusal(&Does::Cut).is_some());
    let menu = Window::in_folder("/applications", [folder("commands")]).around().menu();
    assert_eq!(menu.name, "folder", "it is bundled's own");
}

#[test]
fn an_administrators_look_changes_nothing() {
    let at = Where::Administrator("/users/eva".into());
    let menu = Window::at(at, [file("a.txt")]).around().menu();
    for does in [Does::Cut, Does::Copy, Does::Rename, Does::Trash, Does::Duplicate] {
        assert!(line(&menu, &does).refusal.is_some(), "{does:?}");
    }
    assert_eq!(line(&menu, &Does::CopyPath).refusal, None);
}

#[test]
fn a_favorite_is_offered_once() {
    let window = Window::in_folder("/users/dana", [folder("work")]);
    let around = window.around();
    assert!(has(&around.menu(), &Does::AddFavorite));
    let favorites = [Favorite { path: "/users/dana/work".into(), name: None }];
    let menu = Around { favorites: &favorites, ..around }.menu();
    assert!(has(&menu, &Does::RemoveFavorite) && !has(&menu, &Does::AddFavorite));
    let full = vec![Favorite { path: "/a".into(), name: None }; crate::settings::PLACES_MOST];
    let menu = Around { favorites: &full, ..around }.menu();
    assert!(!has(&menu, &Does::AddFavorite), "the sidebar holds no more");
}

#[test]
fn copy_to_offers_the_goals_and_another() {
    let goals = [Goal { path: "/volumes/SANDISK".into(), words: "SANDISK".to_owned().into() }];
    let window = Window::in_folder("/users/dana", [file("a.txt")]);
    let menu = Around { goals: &goals, ..window.around() }.menu();
    let to = line(&menu, &Does::CopyInto("/volumes/SANDISK".into()));
    assert_eq!(said(&to.words), "SANDISK");
    assert!(has(&menu, &Does::CopyTo) && has(&menu, &Does::MoveTo));
}

#[test]
fn a_menu_of_goals_says_what_it_does_and_its_last_line_how() {
    let mut parts = Window::in_folder("/users/dana", [file("a.txt")]).around().menu().parts;
    let mut named = Vec::new();
    while let Some(part) = parts.pop() {
        if let Part::More { id, words, parts: inner, .. } = part {
            if let ("copy-to" | "move-to", Some(Part::Line(last))) = (id, inner.last()) {
                named.push((said(&words), said(&last.words)));
            }
            parts.extend(inner);
        }
    }
    let choose = || "Choose a folder…".to_owned();
    assert_eq!(named, [("Move to".to_owned(), choose()), ("Copy to".to_owned(), choose())]);
}

#[test]
fn the_trash_puts_back_and_empties() {
    let mut item = file("a.txt");
    item.key = "/users/dana/.local/share/Trash/files/a.txt".into();
    let window = Window::at(Where::Trash, [item]);
    let menu = window.around().menu();
    assert_eq!(menu.name, "trashed");
    for does in [Does::PutBack, Does::PutBackTo, Does::DeleteForGood] {
        assert_eq!(line(&menu, &does).refusal, None, "{does:?}");
    }
    assert!(!has(&menu, &Does::Trash) && !has(&menu, &Does::Rename));
    // The keys know it as the menu does.
    for does in [Does::Rename, Does::Duplicate, Does::MakeLink, Does::Compress] {
        assert!(window.around().refusal(&does).is_some(), "{does:?}");
    }
    let window = Window::at(Where::Trash, []);
    assert_eq!(line(&window.around().menu(), &Does::EmptyTrash).refusal, None);
    let empty = Around { rows: 0, ..window.around() }.menu();
    assert!(line(&empty, &Does::EmptyTrash).refusal.is_some());
    let sorts: Vec<_> = empty.lines().map(|line| line.does.clone()).collect();
    assert!(sorts.contains(&Does::Sort(Column::Deleted)));
    assert!(!sorts.contains(&Does::Sort(Column::Changed)));
}

#[test]
fn a_recent_file_is_worked_with_where_it_lies_or_leaves_the_list() {
    let used = |path: &str| {
        let (_, name) = file_work::split(path).unwrap();
        Item { key: path.into(), opened: Some(Box::new(Moment(5, 0))), ..file(name) }
    };
    let window = Window::at(Where::Recent, [used("/users/dana/documents/list.txt")]);
    let menu = window.around().menu();
    for does in [Does::TakeOffList, Does::OpenItsFolder, Does::Rename, Does::Trash, Does::Copy] {
        assert_eq!(line(&menu, &does).refusal, None, "{does:?}");
    }
    let bar = window.around().bar();
    let words = bar.iter().filter_map(|part| match part {
        Part::Line(line) => Some(said(&line.words)),
        _ => None,
    });
    let words: Vec<_> = words.collect();
    assert!(words.ends_with(&["Show in its folder".into(), "Take out of this list".into()]));

    // Files of two folders have none that is theirs, and leave it together.
    let two = [used("/users/dana/documents/list.txt"), used("/users/dana/downloads/map.png")];
    let menu = Window::at(Where::Recent, two).around().menu();
    assert_eq!(line(&menu, &Does::TakeOffList).refusal, None);

    let window = Window::at(Where::Recent, []);
    let menu = window.around().menu();
    assert_eq!(line(&menu, &Does::ClearList).refusal, None);
    assert!(!has(&menu, &Does::Paste) && !has(&menu, &Does::NewFolder));
    let empty = Around { rows: 0, ..window.around() }.menu();
    let refusal = line(&empty, &Does::ClearList).refusal.as_ref().map(said);
    assert_eq!(refusal.as_deref(), Some("Nothing is in this list"));
}

#[test]
fn what_was_found_is_worked_with_where_it_lies() {
    let found = |path: &str| {
        let (_, name) = file_work::split(path).unwrap();
        let rank = Rank::new(false, Why::Begins, 0, 0);
        let found = Found { at: FoundIn::Names, rank, line: None };
        Item { key: path.into(), found: Some(Arc::new(found)), ..file(name) }
    };
    let at = || Where::Search(Arc::new(Search::from("/users/dana")));
    let window = Window::at(at(), [found("/users/dana/documents/list.txt")]);
    let menu = window.around().menu();
    for does in [Does::OpenItsFolder, Does::Rename, Does::Trash, Does::Duplicate, Does::Copy] {
        assert_eq!(line(&menu, &does).refusal, None, "{does:?}");
    }
    let show = &window.around().bar()[1];
    let Part::Line(show) = show else { panic!("{show:?} is no line") };
    assert_eq!((said(&show.words).as_str(), &show.refusal), ("Show in its folder", &None));

    // One that Dukovo keeps is among several.
    let kept = found("/system/commands/ls");
    let window = Window::at(at(), [found("/users/dana/documents/list.txt"), kept]);
    let menu = window.around().menu();
    assert!(line(&menu, &Does::Trash).refusal.is_some());
    assert_eq!(line(&menu, &Does::Copy).refusal, None);
    let several = window.around().refusal(&Does::OpenItsFolder);
    assert_eq!(several.map(|why| said(&why)).as_deref(), Some("Choose one file alone"));

    // Nothing is made or put where files of many folders are.
    let window = Window::at(at(), []);
    let around = window.around();
    assert!(!has(&around.menu(), &Does::Paste) && !has(&around.menu(), &Does::NewFolder));
    assert!(around.refusal(&Does::NewFolder).is_some());
    assert!(has(&around.menu(), &Does::Sort(Column::Best)));
    assert!(has(&around.menu(), &Does::Group(Groups::Found)));
}

#[test]
fn a_file_that_the_super_menu_found_shows_its_folder_first_and_makes_nothing_there() {
    let at = Where::Search(Arc::new(Search::from("/users/dana")));
    let goals = [Goal { path: "/users/dana/music".into(), words: Text::data("Music") }];
    for one in [file("/users/dana/a.zip"), folder("/users/dana/work")] {
        let window = Window::at(at.clone(), [one]);
        let menu = Around { goals: &goals, ..window.around() }.in_super_menu();
        assert!(matches!(&menu.parts[0], Part::Line(line) if line.does == Does::OpenItsFolder));
        assert_eq!(menu.lines().filter(|line| line.does == Does::OpenItsFolder).count(), 1);
        for does in [Does::Open, Does::CopyPath, Does::CopyTo, Does::Trash, Does::Properties] {
            assert_eq!(line(&menu, &does).refusal, None, "{does:?}");
        }
        let into = Does::CopyInto(goals[0].path.clone());
        for does in [Does::ExtractHere, Does::Duplicate, Does::MakeLink, Does::PasteInto, into] {
            assert!(!has(&menu, &does), "{does:?}");
        }
    }
}

#[test]
fn a_drives_lines_go_by_how_it_is() {
    let window = Window::at(Where::Computer, []);
    let menu = |drive: &Drive| Around { drive: Some(drive), ..window.around() }.menu();
    let stick = menu(&drive("SANDISK", Kind::Usb, State::Open));
    assert_eq!(stick.name, "drive");
    for does in [Does::Open, Does::Eject, Does::RenameDrive, Does::WhatUsesSpace] {
        assert_eq!(line(&stick, &does).refusal, None, "{does:?}");
    }
    let locked = menu(&drive("SANDISK", Kind::Usb, State::Locked));
    assert!(has(&locked, &Does::Unlock) && has(&locked, &Does::Eject));
    assert!(!has(&locked, &Does::Open) && !has(&locked, &Does::RenameDrive));
    let inside = menu(&drive("sdb1", Kind::Inside, State::Open));
    assert!(!has(&inside, &Does::Eject) && !has(&inside, &Does::RenameDrive));
    let unreadable = menu(&drive("sdc", Kind::Usb, State::Unreadable));
    assert!(!has(&unreadable, &Does::Open) && has(&unreadable, &Does::Eject));
    let disc = menu(&drive("FILM", Kind::Disc, State::ReadOnly));
    assert!(line(&disc, &Does::RenameDrive).refusal.is_some());
    // The bar of Computer goes by it too, and has nothing of it before one
    // is chosen.
    let stick = drive("SANDISK", Kind::Usb, State::Open);
    let in_bar = |around: Around<'_>| {
        let menu = Menu { name: "", row: Vec::new(), parts: around.bar() };
        [Does::Open, Does::Eject].map(|does| has(&menu, &does))
    };
    assert_eq!(in_bar(window.around()), [false; 2]);
    assert_eq!(in_bar(Around { drive: Some(&stick), ..window.around() }), [true; 2]);
}

#[test]
fn a_phone_is_let_go_of_and_renames_once_nothing_is_copied() {
    let phone = |kind| Phone {
        path: "/phones/Pixel 9".into(),
        name: "Pixel 9".into(),
        kind,
        known_by: "1".into(),
        is_open: true,
    };
    let computer = Window::at(Where::Computer, []);
    let pixel = phone(phones::Kind::Phone);
    let menu = Around { phone: Some(&pixel), ..computer.around() }.menu();
    assert!(has(&menu, &Does::Open) && has(&menu, &Does::BringIn));
    assert_eq!(line(&menu, &Does::Disconnect).refusal, None);
    let player = phone(phones::Kind::Player);
    let menu = Around { phone: Some(&player), ..computer.around() }.menu();
    assert!(!has(&menu, &Does::BringIn), "it plays music");

    let window = Window::in_folder("/phones/Pixel 9/DCIM", [file("a.jpg")]);
    let around = Around { phone: Some(&pixel), ..window.around() };
    let refused = |works: bool| {
        let around = Around { phone_works: works, ..around.clone() };
        [Does::Rename, Does::Disconnect, Does::Copy].map(|does| around.refusal(&does).is_some())
    };
    assert_eq!(refused(false), [false; 3]);
    assert_eq!(refused(true), [true, true, false]);
    // It has no Trash.
    assert_eq!(said(&around.line(Does::Trash).words), "Delete…");
    assert_eq!(around.line(Does::Trash).icon, Does::DeleteForGood.icon());
    let bar = Menu { name: "", row: Vec::new(), parts: Around { chosen: &[], ..around }.bar() };
    assert!(has(&bar, &Does::BringIn));
}

#[test]
fn a_terminal_signs_in_only_to_a_computer_with_ssh() {
    let network = Window::at(Where::Network, []);
    let offers = |offers: &[network::Kind]| Computer {
        name: "Studio".into(),
        host: "studio".into(),
        at: None,
        is_windows: false,
        offers: offers.iter().map(|kind| (*kind, None)).collect(),
    };
    let both = offers(&[network::Kind::Smb, network::Kind::Sftp]);
    let menu = Around { computer: Some(&both), ..network.around() }.menu();
    assert_eq!(line(&menu, &Does::OpenInTerminal).refusal, None);
    let shares = offers(&[network::Kind::Smb, network::Kind::Nfs]);
    let menu = Around { computer: Some(&shares), ..network.around() }.menu();
    assert!(!has(&menu, &Does::OpenInTerminal));

    for (typed, signs_in) in [("sftp://dana@studio", true), ("smb://studio/media", false)] {
        let Typed::Folder(address) = Typed::read(typed) else { panic!("{typed}") };
        let place = Place {
            path: "/network/studio".into(),
            address,
            name: None,
            is_kept: true,
            state: network::State::Waiting,
            protocol: None,
            is_encrypted: false,
        };
        let menu = Around { place: Some(&place), ..network.around() }.menu();
        assert_eq!(has(&menu, &Does::OpenInTerminal), signs_in, "{typed}");
    }
}

#[test]
fn a_tab_can_be_pinned_and_the_only_one_closes_no_others() {
    let window = Window::in_folder("/users/dana", []);
    let around = window.around();
    assert_eq!(said(&line(&around.tab(), &Does::PinTab).words), "Pin");
    let tab = Around { pinned: true, alone: true, ..around.clone() }.tab();
    assert_eq!(said(&line(&tab, &Does::PinTab).words), "Unpin");
    assert!(line(&tab, &Does::CloseOthers).refusal.is_some());
    assert!(line(&tab, &Does::TabBeside).refusal.is_some());
    assert!(line(&tab, &Does::Reopen).refusal.is_some());
    let split = Around { two_sides: true, closed_tabs: true, ..around }.tab();
    assert!(has(&split, &Does::SidesToTabs) && !has(&split, &Does::TabBeside));
    assert_eq!(line(&split, &Does::Reopen).refusal, None);
}

#[test]
fn menus_of_the_sidebar_do_not_go_by_the_rows() {
    let window = Window::in_folder("/system", []);
    let around = window.around();
    for menu in [around.favorite(), around.sidebar_folder(), around.sidebar_trash()] {
        assert_eq!(line(&menu, &Does::Open).refusal, None, "{}", menu.name);
    }
    let step = around.step();
    assert_eq!(line(&step, &Does::CopyPath).refusal, None);
    assert_eq!(said(&line(&step, &Does::CopyPath).words), "Copy path");
}

#[test]
fn the_view_that_is_shown_has_its_dot() {
    let window = Window::in_folder("/users/dana/documents", []);
    let views = window.around().views();
    let dots = views.lines().filter(|line| line.ticked == Some(super::Ticked::Dot(true)));
    let on: Vec<_> = dots.map(|line| line.does.clone()).collect();
    let expected = [
        Does::Look(window.view.look),
        Does::Sort(Column::Name),
        Does::Down(false),
        Does::Group(Groups::No),
    ];
    assert_eq!(on, expected);
}

/// The menus that can be edited, each as it is on one thing and another.
fn menus_to_edit() -> Vec<Menu> {
    let lines = [app("org.pen/main@file-count", "Count words")];
    let chosen = |chosen: Vec<Item>| {
        let window = Window::in_folder("/users/dana", chosen);
        let is_file = window.chosen.iter().any(|item| item.what == What::File);
        let openers = if is_file { &lines[..] } else { &[] };
        Around { openers, ..window.around() }.menu()
    };
    let link = |there| {
        let leads = Some(Leads { to: "b".into(), there });
        item("a", What::Link).with_facts(Facts { leads, ..facts(0, 0) })
    };
    let program = item("tool", What::File).with_facts(Facts { mode: 0o100_755, ..facts(5, 0) });
    let computer = Window::at(Where::Computer, []);
    let on = |drive: &Drive| Around { drive: Some(drive), ..computer.around() }.menu();
    vec![
        chosen(vec![file("a.txt")]),
        chosen(vec![file("a.dkv")]),
        chosen(vec![file("a.zip")]),
        chosen(vec![file("a.jpg")]),
        chosen(vec![link(There::Is(What::File))]),
        chosen(vec![link(There::Nothing)]),
        chosen(vec![folder("work")]),
        chosen(vec![link(There::Is(What::Folder))]),
        chosen(vec![program]),
        chosen(vec![file("a.txt"), file("b.txt")]),
        chosen(vec![file("a.zip"), file("b.tar.gz")]),
        chosen(vec![]),
        on(&drive("SANDISK", Kind::Usb, State::Open)),
        on(&drive("SANDISK", Kind::Usb, State::Locked)),
    ]
}

/// The names of the lines of `menu`, but those in menus of their own.
fn ids(menu: &Menu) -> Vec<&'static str> {
    let parts = menu.parts.iter().filter_map(|part| match part {
        Part::Line(line) => Some(line.does.id()),
        Part::More { id, .. } => Some(*id),
        Part::Rule => None,
    });
    menu.row.iter().map(|line| line.does.id()).chain(parts).collect()
}

#[test]
fn every_line_can_be_taken_out_but_the_few_that_a_menu_needs() {
    let menus = menus_to_edit();
    for edited in &EDITED {
        let choices: Vec<_> = edited.choices().collect();
        let mut listed: HashSet<_> = choices.iter().flat_map(|choice| choice.ids.clone()).collect();
        assert!(choices.iter().all(|choice| !said(&choice.words).is_empty()));
        assert!(!said(&edited.words()).is_empty());
        let its: Vec<_> = menus.iter().filter(|menu| menu.name == edited.name).collect();
        let all: HashSet<_> = its.iter().flat_map(|menu| ids(menu)).collect();
        for id in all.iter().filter(|id| !listed.remove(**id)) {
            let needed = ["properties", "folder-properties", "edit-menu", "unlock"];
            assert!(needed.contains(id), "{id} of {} is not listed", edited.name);
        }
        // A favorite has this one in place of "Add to Favorites".
        listed.remove("remove-favorite");
        assert!(listed.is_empty(), "{} never has {listed:?}", edited.name);
        assert!(all.contains("edit-menu"), "{} says nothing of the list", edited.name);
    }
}

#[test]
fn the_manual_names_the_lines_that_can_be_taken_out() {
    let manual = include_str!("../../../../../docs/man/desktop.json.5.scd");
    for menu in &EDITED {
        assert!(manual.contains(&format!("*\"{}\"*", menu.name)), "{}", menu.name);
        for id in menu.choices().flat_map(|choice| choice.ids) {
            assert!(manual.contains(&format!("*\"{id}\"*")), "{id}");
        }
    }
}

#[test]
fn only_archives_are_extracted_and_what_is_in_one_folder_is_compressed() {
    let menu = |names: &[&str]| {
        let chosen: Vec<_> = names.iter().map(|name| file(name)).collect();
        ids(&Window::in_folder("/users/dana", chosen).around().menu())
    };
    let extracts = |ids: Vec<&str>| ids.contains(&"extract-here") && ids.contains(&"extract-to");
    assert!(extracts(menu(&["a.zip"])) && extracts(menu(&["a.zip", "b.tar.gz"])));
    assert!(!extracts(menu(&["a.txt"])) && !extracts(menu(&["a.zip", "b.txt"])));
    let found = |names: [&str; 2]| {
        let search = Where::Search(Arc::new(Search::from("/users/dana")));
        let window = Window::at(search, names.map(file));
        window.around().refusal(&Does::Compress).as_ref().map(said)
    };
    assert_eq!(found(["/users/dana/a", "/users/dana/b"]), None);
    let why = found(["/users/dana/a", "/users/dana/work/a"]);
    assert_eq!(why.as_deref(), Some("These are in several folders. Choose those of one"));
}

#[test]
fn the_lines_of_apps_stand_by_themselves_and_not_under_open_with() {
    let openers = [
        app("org.pen/main", "Pen"),
        app("org.pen/main@file-count", "Count words"),
        app("org.pen/main@file-print", "Print"),
    ];
    for chosen in [vec![file("a.txt")], vec![file("a.txt"), file("b.txt")]] {
        let window = Window::in_folder("/users/dana", chosen);
        let menu = Around { openers: &openers, ..window.around() }.menu();
        let at = menu.parts.iter().position(|part| match part {
            Part::Line(line) => line.does.id() == "from-apps",
            _ => false,
        });
        let at = at.unwrap();
        let [before, Part::Line(count), Part::Line(print), after] = &menu.parts[at - 1..at + 3]
        else {
            panic!("{menu:?}")
        };
        assert_eq!((before, after), (&Part::Rule, &Part::Rule));
        assert_eq!([&count.words, &print.words].map(said), ["Count words", "Print"]);
        assert_eq!((count.ticked, &count.refusal), (None, &None));
        assert_eq!(count.does, Does::OpenWith("org.pen/main@file-count".into()));
        let under = menu.parts.iter().find_map(|part| match part {
            Part::More { id: "open-with", parts, .. } => Some(parts),
            _ => None,
        });
        let under = under.unwrap().iter().filter(|part| matches!(part, Part::Line(_)));
        assert_eq!(under.count(), 2, "Pen, and another app");
        let hidden = Hidden::from([(menu.name.to_owned(), vec!["from-apps".to_owned()])]);
        assert!(!ids(&menu.without(&hidden)).contains(&"from-apps"));
    }
}

#[test]
fn a_menu_has_no_line_that_was_taken_out_and_no_loose_rules() {
    let window = Window::in_folder("/users/dana", [file("a.txt")]);
    let menu = window.around().menu();
    let hidden = |lines: &[&str]| {
        let lines = lines.iter().map(|&line| line.to_owned()).collect();
        Hidden::from([("file".to_owned(), lines), ("folder".to_owned(), vec!["open".to_owned()])])
    };
    let few = menu.clone().without(&hidden(&["cut", "more", "preview", "compress", "later-one"]));
    assert_eq!(
        ids(&few)[..7],
        ["copy", "rename", "trash", "open", "open-with", "copy-path", "add-favorite"]
    );
    let every = EDITED[0].choices().flat_map(|choice| choice.ids);
    let every: Vec<_> = every.chain(["properties", "edit-menu"]).collect();
    let least = menu.clone().without(&hidden(&every));
    assert_eq!(ids(&least), ["properties", "edit-menu"], "the way back stays");
    assert_eq!(least.parts.len(), 2, "{:?}", least.parts);
    assert_eq!(menu.clone().without(&Hidden::new()), menu);
}

#[test]
fn the_quick_list_has_only_what_there_is() {
    let window = Window::in_folder("/users/dana", []);
    let around = window.around();
    let bare = around.quick_list(&[], &[]);
    assert!(bare.parts.iter().all(|part| matches!(part, Part::Line(_))));
    let list = around.quick_list(&["/users/dana/downloads".into()], &["/shared/x".into()]);
    let go = |path: &str| said(&line(&list, &Does::Go(path.into())).words);
    assert_eq!(go("/users/dana/downloads"), "Downloads");
    assert_eq!(go("/shared/x"), "x");
}

#[test]
fn one_file_tells_for_all_that_are_chosen_what_may_be_done() {
    // The bar asks for one of the chosen files; this asks for each.
    let home = "/users/dana";
    let of_a_home = file_work::places::HOME_FOLDERS;
    let names = ["a", "users", "dana", "system", "settings", "sshd", "volumes"];
    let names: Vec<&str> = names.into_iter().chain(of_a_home).collect();
    let folders = [
        "/",
        "/users",
        home,
        "/users/dana/documents",
        "/users/dana/applications",
        "/users/dana/applications/game",
        "/users/kim",
        "/system",
        "/system/settings",
        "/system/settings/ssh",
        "/applications",
        "/applications/meander",
        "/volumes",
        "/volumes/SANDISK",
        "/shared",
        "/processes/1",
        "/network/nas",
        "/network/nas/media",
        "/network/nas:",
        "/phones/Pixel 9",
    ];
    for folder in folders {
        let at = Where::Folder(folder.to_owned());
        for pair in names.windows(2) {
            let window = Window::at(at.clone(), pair.iter().map(|name| item(name, What::Folder)));
            for (does, act) in
                [(Does::Trash, Act::Move), (Does::Rename, Act::Rename), (Does::Copy, Act::Copy)]
            {
                let kept = pair.iter().any(|name| {
                    let item = file_work::plan::Item::new(file_work::join(folder, name));
                    file_work::places::in_the_way(&act, &item, home).is_some()
                });
                let refusal = window.around().refusal(&does);
                assert_eq!(refusal.is_some(), kept, "{does:?} of {pair:?} in {folder}");
            }
        }
    }
}

/// A standard line keeps the keys that it has here where a program names
/// the standard command, whose keys the desktop's style gives.
#[test]
fn a_standard_line_has_the_keys_of_the_standard_command() {
    let style = include_str!("../../../dukui/interface/keymap.toml");
    for does in Does::PLAIN {
        let Some(standard) = does.standard() else { continue };
        let named = format!("\"{}\" = ", dukui::Commands::id(&standard));
        let keys = style.lines().find_map(|line| line.strip_prefix(&named));
        let ours = does.keys().first().map(|key| format!("\"{key}\""));
        assert_eq!(keys, ours.as_deref(), "{does:?}");
    }
}

#[test]
fn a_chooser_has_the_lines_that_find_and_order_files_and_no_others() {
    let window = Window::at(Where::Folder("/users/dana".into()), [item("a.txt", What::File)]);
    let ids = |menu: Menu| menu.lines().map(|line| line.does.id()).collect::<HashSet<_>>();
    let of_file = ids(window.around().menu().for_chooser());
    for id in ["open", "cut", "rename", "trash", "properties"] {
        assert!(of_file.contains(id), "{id} is there");
    }
    for id in ["open-with", "open-with-other", "copy-to", "edit-menu", "open-in-terminal"] {
        assert!(!of_file.contains(id), "{id} is not");
    }
    let empty = Window::at(Where::Folder("/users/dana".into()), []);
    let of_folder = empty.around().empty_part().for_chooser();
    assert!(of_folder.lines().any(|line| line.does == Does::NewFolder));
    assert_ne!(of_folder.parts.first(), Some(&Part::Rule));
    assert_ne!(of_folder.parts.last(), Some(&Part::Rule));
}
