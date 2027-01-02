// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet that connects, against a remote-files that is played.

use dukui::access::Role;
use file_work::network::Secret as Typed_;

use super::*;
use crate::network::tests::{Stage, computer, place};
use crate::scratch::Scratch;

/// A window at the home, which has a folder that every place leads to.
fn stage() -> Stage {
    let home = Scratch::of_alex();
    home.write("films/heat.mkv", "");
    let at = Where::Folder(home.path(""));
    Stage::at(home, at)
}

/// The sheet with `typed` in its field.
fn typed(stage: &mut Stage, typed: &str) {
    stage.app.press("ctrl+shift+k");
    stage.app.settle();
    stage.app.type_text(typed);
    stage.app.settle();
}

fn waits_for(stage: &mut Stage, role: Role, name: &str) {
    stage.wait(name, |stage| stage.app.has(role, name));
}

/// remote-files says that the folder with the films is there.
fn connected(stage: &mut Stage) {
    let films = stage.home.path("films");
    stage.other.says(Say::Connected(films));
}

#[test]
fn an_address_leads_to_a_folder_once_the_computer_knows_who_it_is() {
    let mut stage = stage();
    typed(&mut stage, r"\\nas\family");
    stage.app.expect(Role::Label, "The shared folder family on nas, by Windows file sharing");
    stage.app.check_accessibility();
    stage.pictures(Role::Dialog, "Connect to another computer", "connect");

    let asks = |is_wrong| Say::SignIn { name: "alex".into(), is_wrong, guests: true };
    stage.other.says(asks(false));
    stage.app.press("enter");
    waits_for(&mut stage, Role::Heading, "nas asks who you are");
    stage.app.type_text("wrong horse");
    stage.app.check_accessibility();
    stage.pictures(Role::Dialog, "nas asks who you are", "connect-who");
    stage.other.says(asks(true));
    stage.app.press("enter");
    stage.wait("not asked", |stage| stage.other.asked().len() == 2);
    stage.wait("not said", |stage| {
        let field = stage.app.find(Role::PasswordField, "Password");
        field.description().contains("The name or the password is not right")
    });
    stage.pictures(Role::Dialog, "nas asks who you are", "connect-wrong");
    let connect = stage.other.connects();
    let password = Typed_("wrong horse".into());
    let sign_in = SignIn::Name { name: "alex".into(), password, keep: true };
    assert_eq!((connect.sign_in, connect.keep), (Some(sign_in), true));

    stage.app.type_text("right horse");
    connected(&mut stage);
    stage.app.click(Role::Button, "Sign in");
    stage.wait("not there", |stage| stage.title() == "films");
    stage.app.expect(Role::Row, "heat.mkv");
    stage.app.expect_none(Role::Heading, "nas asks who you are");
}

/// What is said of the computer "studio" or "nas", which has shown its key.
fn new_key(has_another: bool) -> Say {
    let (fingerprint, kind) = ("SHA256:q7Xv9dKe".into(), "ED25519".into());
    Say::HostKey { fingerprint, kind, has_another }
}

/// The keys of the boot test atlas-network: from the page Network to a
/// computer that asks who somebody is, and by an address to one that is new.
#[test]
fn keys_alone_lead_to_a_computer() {
    let mut stage = stage();
    stage.app.press("ctrl+l");
    stage.app.type_text("network\n");
    stage.wait("not on the page", |stage| stage.title() == "Network");
    stage.computers(&[computer("nas", Kind::Smb, false)]);
    stage.app.type_text("nas");
    let asks =
        |name: &str| Say::SignIn { name: name.into(), is_wrong: name == "dana", guests: false };
    stage.other.says(asks("alex"));
    stage.app.press("enter");
    waits_for(&mut stage, Role::Heading, "nas asks who you are");
    stage.app.press("shift+tab");
    stage.app.press("ctrl+a");
    stage.app.type_text("dana\tnot the password");
    stage.other.says(asks("dana"));
    stage.app.press("enter");
    stage.wait("not asked", |stage| stage.other.asked().len() == 2);
    stage.wait("not said", |stage| {
        let field = stage.app.find(Role::PasswordField, "Password");
        field.description().contains("The name or the password is not right")
    });
    stage.app.type_text("beyond the mirror");
    connected(&mut stage);
    stage.app.press("enter");
    stage.wait("not there", |stage| stage.title() == "films");
    let password = Typed_("beyond the mirror".into());
    let sign_in = SignIn::Name { name: "dana".into(), password, keep: true };
    assert_eq!(stage.other.connects().sign_in, Some(sign_in));

    stage.app.press("ctrl+l");
    stage.app.type_text("sftp://dana@nas\n");
    stage.other.says(new_key(false));
    waits_for(&mut stage, Role::Heading, "You have not met nas before");
    stage.app.press("tab");
    stage.other.says(asks("dana"));
    stage.app.press("enter");
    waits_for(&mut stage, Role::Heading, "nas asks who you are");
    assert_eq!(stage.other.connects().host_key.as_deref(), Some("SHA256:q7Xv9dKe"));
    stage.app.type_text("painted roses");
    connected(&mut stage);
    stage.app.press("enter");
    stage.wait("not there", |stage| !stage.app.has(Role::Heading, "nas asks who you are"));
}

#[test]
fn a_question_that_comes_late_has_the_keyboard_as_one_that_comes_at_once() {
    let mut stage = stage();
    stage.app.press("ctrl+l");
    stage.app.type_text("network\n");
    stage.wait("not on the page", |stage| stage.title() == "Network");
    stage.computers(&[computer("nas", Kind::Smb, false)]);
    stage.app.type_text("nas");
    stage.app.press("enter");
    stage.wait("not asked", |stage| stage.other.asked().len() == 1);
    stage.app.run(AtlasCommand::Connecting(OnConnecting::Waits));
    stage.app.expect(Role::Heading, "Connecting to nas…");
    stage.other.says(Say::SignIn { name: "alex".into(), is_wrong: false, guests: false });
    waits_for(&mut stage, Role::Heading, "nas asks who you are");
    assert!(stage.app.find(Role::PasswordField, "Password").has_focus());
    stage.app.press("shift+tab");
    stage.app.press("ctrl+a");
    stage.app.type_text("dana\tbeyond the mirror");
    connected(&mut stage);
    stage.app.press("enter");
    stage.wait("not there", |stage| stage.title() == "films");
    let password = Typed_("beyond the mirror".into());
    let sign_in = SignIn::Name { name: "dana".into(), password, keep: true };
    assert_eq!(stage.other.connects().sign_in, Some(sign_in));
}

#[test]
fn a_new_computer_is_connected_to_once_its_key_was_compared() {
    let mut stage = stage();
    typed(&mut stage, "sftp://dana@studio");
    stage.other.says(new_key(false));
    stage.app.press("enter");
    waits_for(&mut stage, Role::Heading, "You have not met studio before");
    stage.app.check_accessibility();
    stage.pictures(Role::Dialog, "You have not met studio before", "connect-new");
    stage.app.press("enter");
    stage.app.settle();
    stage.app.expect_none(Role::Heading, "You have not met studio before");
    assert_eq!(stage.other.asked().len(), 1, "Enter is no yes to a key that nobody compared");

    typed(&mut stage, "sftp://dana@studio");
    stage.other.says(new_key(false));
    stage.app.press("enter");
    waits_for(&mut stage, Role::Heading, "You have not met studio before");
    connected(&mut stage);
    stage.app.click(Role::Button, "It is the same, connect");
    stage.wait("not there", |stage| stage.title() == "films");
    assert_eq!(stage.other.connects().host_key.as_deref(), Some("SHA256:q7Xv9dKe"));
}

#[test]
fn a_computer_that_was_met_by_another_key_is_not_called_new() {
    let mut stage = stage();
    typed(&mut stage, "sftp://dana@studio");
    stage.other.says(new_key(true));
    stage.app.press("enter");
    waits_for(&mut stage, Role::Heading, "studio shows a key you do not know");
    stage.app.expect_none(Role::Heading, "You have not met studio before");
    stage.app.check_accessibility();
    stage.pictures(Role::Dialog, "studio shows a key you do not know", "connect-another-key");
}

#[test]
fn what_went_wrong_stands_under_the_address_that_is_still_there() {
    let mut stage = stage();
    typed(&mut stage, "smb://nas/media");
    stage.other.says(Say::Failed(Why::NoAnswer));
    stage.app.press("enter");
    waits_for(&mut stage, Role::Label, "nas does not answer");
    stage.app.type_text("s");
    stage.app.settle();
    stage.app.expect(Role::Label, "The shared folder medias on nas, by Windows file sharing");
    stage.app.expect_none(Role::Label, "nas does not answer");
}

#[test]
fn a_computer_alone_is_tried_in_each_way() {
    let mut stage = stage();
    typed(&mut stage, "attic");
    stage.other.says(Say::Failed(Why::NotOffered));
    connected(&mut stage);
    stage.app.press("enter");
    stage.wait("not there", |stage| stage.title() == "films");
    let kinds = stage.other.asked().into_iter().map(|ask| match ask {
        Ask::Shares(connect) => (connect.to.kind, true, connect.keep),
        Ask::Connect(connect) => (connect.to.kind, false, connect.keep),
        other => panic!("{other:?}"),
    });
    assert_eq!(kinds.collect::<Vec<_>>(), [(Kind::Smb, true, false), (Kind::Sftp, false, false)]);
}

/// SMB never says a password itself. SSH does, to whoever answers.
#[test]
fn a_password_typed_for_one_way_is_not_said_on_the_next() {
    let mut stage = stage();
    typed(&mut stage, "attic");
    stage.other.says(Say::SignIn { name: "alex".into(), is_wrong: false, guests: false });
    stage.app.press("enter");
    waits_for(&mut stage, Role::Heading, "attic asks who you are");
    stage.app.type_text("painted roses");
    stage.other.says(Say::Failed(Why::NotOffered));
    connected(&mut stage);
    stage.app.click(Role::Button, "Sign in");
    stage.wait("not there", |stage| stage.title() == "films");
    let connect = stage.other.connects();
    assert_eq!((connect.to.kind, connect.sign_in), (Kind::Sftp, None));
}

#[test]
fn an_answer_to_an_earlier_question_is_not_heard() {
    let mut stage = stage();
    typed(&mut stage, "smb://nas/media");
    let earlier = next_question();
    stage.other.says(Say::Failed(Why::NoAnswer));
    stage.app.press("enter");
    waits_for(&mut stage, Role::Label, "nas does not answer");
    let say = Say::Connected(stage.home.path("films"));
    let said = AtlasCommand::Connecting(OnConnecting::Said(earlier, say));
    stage.app.run_unasked(said.clone());
    stage.app.expect(Role::Label, "nas does not answer");
    stage.app.press("escape");
    stage.app.run_unasked(said);
    assert_ne!(stage.title(), "films");
}

#[test]
fn a_place_that_waits_is_connected_to_before_the_pane_goes_there() {
    let mut stage = stage();
    stage.keeps(&[place("smb://nas/media", State::Waiting)]);
    let before = stage.title();
    stage.wait("no place", |stage| stage.app.has(Role::TreeItem, "media on nas"));
    stage.other.says(Say::Failed(Why::NoAnswer));
    stage.app.click(Role::TreeItem, "media on nas");
    waits_for(&mut stage, Role::Heading, "nas could not be connected to");
    assert_eq!(stage.title(), before);
    stage.app.check_accessibility();
    stage.other.says(Say::Connected("/network/nas/media".into()));
    stage.app.click(Role::Button, "Try again");
    stage.wait("not there", |stage| stage.title() == "media on nas");
}

#[test]
fn it_shows_only_after_a_while_that_a_pressed_place_is_connected_to() {
    let Typed::Folder(to) = Typed::read("smb://nas/media") else { panic!() };
    let mut sheet = Connecting::to(PaneId(1), to, None, None);
    sheet.waits = Waits::Quietly;
    assert!(sheet.waits().is_some());
    assert!(sheet.dialog().is_none());
    assert!(!sheet.state(&OnConnecting::TryAgain).is_available(), "it is asked for already");
    sheet.still_waits();
    assert!(sheet.dialog().is_some());
    assert!(sheet.waits().is_none(), "it says so once");
}

#[test]
fn an_address_of_another_computer_in_the_field_of_the_window_leads_to_the_sheet() {
    let mut stage = stage();
    stage.app.press("ctrl+l");
    stage.app.type_text("smb://nas/media");
    connected(&mut stage);
    stage.app.press("enter");
    stage.wait("not there", |stage| stage.title() == "films");
    let connect = stage.other.connects();
    assert_eq!(connect.to.to_string(), "smb://nas/media");
}

#[test]
fn a_box_and_a_button_say_why_they_cannot_be_used() {
    let mut sheet = Connecting::asking(PaneId(1), "nas".into());
    assert!(sheet.state(&OnConnecting::Go).is_available());
    assert!(!sheet.state(&OnConnecting::Keep(true)).is_available(), "which folder is not known");
    sheet.fill(OnConnecting::Typed("ftp://nas".into()));
    assert!(!sheet.state(&OnConnecting::Go).is_available());
    sheet.fill(OnConnecting::Typed("nfs://nas/srv".into()));
    assert!(sheet.state(&OnConnecting::Keep(true)).is_available());
}
