// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Archives: the sheet that packs files, what opening one shows, unpacking
//! it, and what is said of one that would write outside its folder.

use file_kit::menus::Does;
use file_kit::work::Docd;
use file_work::apps::Manage;
use file_work::archive::{Format, Pack, Password, Trouble};
use file_work::ask::{Answer, Ask, Work};
use file_work::inside::{self, Nothing};
use file_work::plan::{Act, Item};
use file_work::said::{Left as LeftOut, Why};
use file_work::testing::done;

use super::*;
use crate::commands::AtlasCommand;

/// A home with some papers and an archive of fonts.
fn papers() -> Scratch {
    let home = Scratch::new();
    home.write("papers/Taxes 2026/w2.txt", "1");
    home.write("papers/budget.txt", "2");
    home.write("papers/fonts.zip", "zip");
    home.write("papers/notes.txt", "3");
    home
}

/// Atlas at the papers in `home`, with a docd that answers work so.
fn at_papers(
    home: &Scratch,
    answer: impl Fn(&Work) -> Vec<Answer> + Send + 'static,
) -> (TestApp, Played) {
    let docd = Played::new(home, move |ask| match ask {
        Ask::Do(work) => answer(work),
        Ask::Inside(_) => vec![Answer::Inside(inside::Answer::Nothing(Nothing::Damaged))],
        Ask::Manage(Manage::Open(open)) => vec![in_preview(open)],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    (atlas_of(common, Where::Folder(home.path("papers"))), docd)
}

/// Chooses the files `names`, and does `does` with them.
fn does(app: &mut TestApp, names: &[&str], does: Does) {
    let (first, others) = names.split_first().unwrap();
    app.click(Role::Row, first);
    for name in others {
        app.click_with(Role::Row, name, Modifiers::CTRL);
    }
    app.run(AtlasCommand::Key(does));
    app.settle();
}

/// The work that docd is asked for next.
fn work(docd: &Played) -> (Act, Vec<Item>) {
    loop {
        if let Ask::Do(Work { act, items, .. }) = docd.asked() {
            return (act, items.items);
        }
    }
}

#[test]
fn files_are_packed_as_the_sheet_says() {
    let home = papers();
    let (mut app, docd) = at_papers(&home, |_| vec![done(None, Vec::new())]);
    does(&mut app, &["Taxes 2026", "budget.txt", "notes.txt"], Does::Compress);
    app.expect(Role::Heading, "Compress 3 items");
    app.check_accessibility();
    app.find(Role::Dialog, "Compress 3 items").snapshot("packing");
    assert_eq!(app.focused().unwrap().value(), "Taxes 2026 and more.zip");
    // What is typed takes the place of the name and leaves the ending.
    app.type_text("Taxes");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Name").value(), "Taxes.zip");
    app.click(Role::RadioButton, "TAR.ZST");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Name").value(), "Taxes.tar.zst");
    assert!(!app.find(Role::PasswordField, "Password").is_enabled());
    app.click(Role::RadioButton, "7Z");
    app.settle();
    app.click(Role::PasswordField, "Password");
    app.type_text("rosebud");
    app.click(Role::CheckBox, "Move the originals to the Trash after");
    app.settle();
    app.click(Role::Button, "Compress");
    let password = Some(Password("rosebud".into()));
    let pack = Pack { format: Format::SevenZ, locked: true, password, throw: true };
    let (act, items) = work(&docd);
    assert_eq!(act, Act::Pack(pack));
    let paths: Vec<_> = items.iter().map(|item| item.path.clone()).collect();
    assert_eq!(
        paths,
        ["Taxes 2026", "budget.txt", "notes.txt"].map(|name| home.path(&format!("papers/{name}")))
    );
    let to = home.path("papers/Taxes.7z");
    assert!(items.iter().all(|item| item.free && item.to.as_ref() == Some(&to)), "{items:?}");
    app.settle();
    app.expect_none(Role::Heading, "Compress 3 items");
}

#[test]
fn an_archive_gets_a_name_that_is_free_and_right() {
    let home = papers();
    home.write("papers/notes.zip", "zip");
    let (mut app, docd) = at_papers(&home, |_| vec![done(None, Vec::new())]);
    does(&mut app, &["notes.txt"], Does::Compress);
    app.expect(Role::Heading, "Compress notes.txt");
    assert_eq!(app.focused().unwrap().value(), "notes (2).zip");
    app.press("ctrl+a");
    // The ending chooses the kind, and a name without one gets that kind's.
    app.type_text("old.tar.zst");
    app.settle();
    assert!(app.find(Role::RadioButton, "TAR.ZST").is_checked());
    app.press("ctrl+a");
    app.type_text("fonts.zip");
    app.settle();
    assert!(!app.find(Role::Button, "Compress").is_enabled());
    app.press("ctrl+a");
    app.type_text("v1.2");
    app.press("Enter");
    let (_, items) = work(&docd);
    assert_eq!(items[0].to, Some(home.path("papers/v1.2.zip")));
}

#[test]
fn an_archive_shows_what_is_in_it_and_is_unpacked_from_there() {
    let home = papers();
    let (mut app, docd) = at_papers(&home, |_| vec![done(None, Vec::new())]);
    app.double_click(Role::Row, "fonts.zip");
    app.settle();
    assert_eq!(app.window(1).title(), "fonts.zip");
    app.expect(Role::Button, "Extract to…");
    app.click(Role::Button, "Extract here");
    app.settle();
    let (act, items) = work(&docd);
    assert!(matches!(act, Act::Unpack(_)), "{act:?}");
    let (from, to) = (home.path("papers/fonts.zip"), home.path("papers/fonts"));
    assert_eq!(items, [Item::going(from, to)]);
    assert_eq!(app.windows(), 1);
}

/// These are the keys that the boot test atlas-inside presses.
#[test]
fn the_menu_of_an_archive_begins_with_what_unpacks_it_here() {
    let home = papers();
    let (mut app, docd) = at_papers(&home, |_| vec![done(None, Vec::new())]);
    app.type_text("fonts.zip");
    app.press("shift+f10");
    app.press("enter");
    app.settle();
    let (act, items) = work(&docd);
    assert!(matches!(act, Act::Unpack(_)), "{act:?}");
    assert_eq!(items, [Item::going(home.path("papers/fonts.zip"), home.path("papers/fonts"))]);
}

#[test]
fn an_archive_that_would_write_outside_is_told_of_and_can_go() {
    for below in ["papers/fonts", "papers"] {
        left_outside(below);
    }
}

/// An archive that was unpacked in the folder `below` the home, and made the
/// folder "fonts" of the papers.
fn left_outside(below: &str) {
    let home = papers();
    let fonts = home.path("papers/fonts");
    let (made, into) = (fonts.clone(), home.path(below));
    let (mut app, docd) = at_papers(&home, move |work| {
        let Act::Unpack(_) = work.act else { return Vec::new() };
        let Answer::Ended(mut end) = done(Some(1), vec![made.clone()]) else { return Vec::new() };
        let outside = |name: &str| LeftOut {
            path: format!("{into}/{name}"),
            to: None,
            why: Why::Archive(Trouble::Outside),
            entry: None,
        };
        end.left = vec![outside("../../.profile"), outside("/etc/passwd")];
        (end.ended.done, end.ended.of, end.ended.left) = (38, 40, 2);
        vec![Answer::Ended(end)]
    });
    does(&mut app, &["fonts.zip"], Does::ExtractHere);
    assert!(matches!(work(&docd).0, Act::Unpack(_)));
    wait_for(&mut app, "the notice", |app| app.has(Role::Button, "Close"));
    app.expect(Role::Heading, "2 things were left out");
    app.find_containing(Role::Label, "“../../.profile” and one more would have gone outside");
    app.find_containing(Role::Label, "The other 38 are in fonts.");
    app.click(Role::Button, "Move all of it to the Trash");
    assert_eq!(work(&docd), (Act::Trash, vec![Item::new(fonts)]));
}

#[test]
fn files_that_no_app_opens_show_in_one_preview_as_they_were_chosen() {
    let home = papers();
    let (mut app, _docd) = at_papers(&home, |_| Vec::new());
    does(&mut app, &["budget.txt", "notes.txt"], Does::Open);
    app.settle();
    assert_eq!((app.windows(), app.window(1).title()), (2, "budget.txt".into()));
    app.find_containing(Role::Label, "1 of 2");
    app.press("Right");
    app.settle();
    assert_eq!(app.window(1).title(), "notes.txt");
    // One that is opened alone goes on through the whole folder.
    app.window(0);
    app.double_click(Role::Row, "fonts.zip");
    app.settle();
    assert_eq!((app.windows(), app.window(1).title()), (2, "fonts.zip".into()));
    app.press("Left");
    app.settle();
    assert_eq!(app.window(1).title(), "budget.txt");
}
