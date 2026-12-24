// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that goes on from a recording outside a test: the next version of
//! the app that left it, and one that is started from a recording's file.

use super::*;
use crate::app::stored_status;
use crate::network::Network;
use crate::recording::Played;
use crate::recording::around::{Around, Changes};
use crate::recording::play::GoesOn;
use crate::system::network;
use crate::testing::{TestNetwork, TestPower};
use crate::time::TimeZone;
use crate::{StoredFile as _, StoredStatus};

/// The app that starts in the place of `app`, which was ended by force, as
/// `goes_on` says of it, and how far it plays what `app` recorded, which
/// `edit` changes.
fn after(mut app: TestApp, goes_on: GoesOn, edit: impl Fn(String) -> String) -> (TestApp, Played) {
    let recording = edited(&app.recording(), edit);
    let mut next = app.restarted(Ending::Crash, ledger());
    next.goes_on = goes_on;
    let played = next.replay(&recording);
    (next, played)
}

/// What the entries in the ledger's file of `app` say.
fn entries(app: &mut TestApp) -> Vec<String> {
    app.stored::<Ledger>().entries.into_iter().map(|entry| entry.what).collect()
}

/// An app that has "Old" in its file, and one note more that it has not
/// written yet.
fn with_unwritten() -> TestApp {
    let mut app = TestApp::new(ledger());
    app.set_stored(old());
    app.run(DeskCommand::Type("Rent".to_owned()));
    app.run(DeskCommand::Add);
    app
}

fn old() -> Ledger {
    Ledger { entries: vec![Entry { id: 1, what: "Old".to_owned(), at: DateTime::UNIX_EPOCH }] }
}

#[test]
fn the_next_version_writes_what_the_last_had_not() {
    let (mut next, played) = after(with_unwritten(), GoesOn::AsNext, |text| text);
    assert!(played.is_whole(), "{played}");
    assert_eq!(entries(&mut next), ["Old", "Rent"]);
}

#[test]
fn what_came_after_the_part_that_was_played_stays_in_the_file_until_a_change() {
    let mut app = with_unwritten();
    assert_eq!(entries(&mut app), ["Old", "Rent"], "it is written");
    let gone = |text: String| text.replace("recorded-desk.add", "recorded-desk.put");
    let (mut next, played) = after(app, GoesOn::AsNext, gone);
    assert_eq!(played.to_string(), "Kept up to step 1 of 3: there is no `Put` any more");
    assert_eq!(entries(&mut next), ["Old", "Rent"]);
    next.run(DeskCommand::Add);
    assert_eq!(entries(&mut next), ["Old", "Rent"], "the note typed before is added");
}

#[test]
fn an_app_started_from_a_file_never_writes_what_is_stored() {
    let (mut apart, _) = after(with_unwritten(), GoesOn::Apart, |text| text);
    apart.run(DeskCommand::Add);
    assert!(state(&mut apart)[0].contains("Rent"));
    assert_eq!(entries(&mut apart), ["Old"]);
    assert_eq!(stored_status::<Ledger>(), StoredStatus::Saved);
}

#[test]
fn a_file_of_a_newer_version_stays_as_it_is_through_the_next_version() {
    let newer = "stored-version = 9\nentries = []\n";
    let mut app = TestApp::new(ledger());
    let file = app.data_folder().join(format!("{}.toml", Ledger::NAME));
    std::fs::write(&file, newer).unwrap();
    app.run(DeskCommand::Add);
    let (mut next, _) = after(app, GoesOn::AsNext, |text| text);
    next.run(DeskCommand::Add);
    next.advance(Duration::from_secs(20));
    next.settle();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
}

#[test]
fn the_start_of_a_past_that_was_too_long_is_no_whole_one() {
    let mut app = with_unwritten();
    assert_eq!(entries(&mut app), ["Old", "Rent"], "it is written");
    app.run(DeskCommand::Draw);
    let start = |text: String| {
        let kept = text.lines().filter(|line| !line.contains("recorded-desk.add"));
        let kept = kept.filter(|line| !line.starts_with("{\"left\":"));
        kept.chain(["{\"left\":{},\"more\":true}"]).collect::<Vec<_>>().join("\n")
    };
    let (mut next, played) = after(app, GoesOn::AsNext, start);
    assert_eq!(
        played.to_string(),
        "Kept up to step 2 of 2: the recording had no room for what came after"
    );
    // The file has what the start of the past knows nothing of.
    assert_eq!(entries(&mut next), ["Old", "Rent"]);
}

/// A window that shows and does what the system says.
#[derive(Default)]
struct Outside {
    heard: Vec<bool>,
}

#[derive(Commands)]
#[commands(prefix = "recorded-outside")]
enum OutsideCommand {
    #[command(internal)]
    Hear,
}

impl Component for Outside {
    type Command = OutsideCommand;

    fn view(&self) -> Element<OutsideCommand> {
        text(Text::data(&format!("{:?}, now {}", self.heard, network().online()))).into_element()
    }

    fn run(&mut self, command: OutsideCommand, _: &mut Cx<Outside>) {
        match command {
            OutsideCommand::Hear => self.heard.push(network().online()),
        }
    }
}

fn outside() -> TestApp {
    TestApp::new(App::new("org.example.outside").window(Outside::default))
}

/// What an app recorded that ran on another machine than this one, in all
/// that a test can set, and what the system said to it.
fn elsewhere() -> (Recording, Around) {
    let mut app = outside();
    app.set_languages(&["sv-SE"], "sv-SE");
    app.set_time_zone(TimeZone::named("Asia/Tokyo").unwrap());
    app.set_network(TestNetwork::offline());
    app.set_power(TestPower::battery(0.4));
    app.run(OutsideCommand::Hear);
    (saved(&app.recording()), Around::now())
}

#[test]
fn an_app_that_goes_on_hears_the_machine_it_runs_on() {
    let mut app = outside();
    app.show();
    let here = Around::now();
    drop(app);
    let (recording, there) = elsewhere();
    let differs = there.since(Some(&here));
    let named: Vec<&str> = differs.keys().map(String::as_str).collect();
    assert_eq!(named, ["language", "network", "power", "time"]);

    for goes_on in [GoesOn::AsNext, GoesOn::Apart] {
        let mut next = outside();
        next.goes_on = goes_on;
        // The app hears of the machine as it starts, before it plays.
        next.ready = Some(Box::new(|host| host.network_is(Network::default())));
        assert!(next.replay(&recording).is_whole());
        assert_eq!(Around::now().since(Some(&here)), Changes::new(), "{goes_on:?}");
        next.expect(Role::Label, "[false], now true");

        // That it changed is a part of what entered the app.
        next.run(OutsideCommand::Hear);
        let recording = saved(&next.recording());
        drop(next);
        let mut again = outside();
        assert!(again.replay(&recording).is_whole());
        again.expect(Role::Label, "[false, true], now true");
    }
}

#[test]
fn a_test_s_app_stays_in_the_surroundings_of_the_recording() {
    let (recording, there) = elsewhere();
    let mut again = outside();
    assert!(again.replay(&recording).is_whole());
    assert_eq!(Around::now().since(Some(&there)), Changes::new());
    again.expect(Role::Label, "[false], now false");
}

#[test]
fn an_app_with_none_of_the_recorded_windows_opens_its_first() {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Draw);
    let no_window = |text: String| {
        text.replace(r#"{"open":{"own":"first"}}"#, r#"{"open":{"own":"preferences"}}"#)
    };
    let (mut next, played) = after(app, GoesOn::AsNext, no_window);
    assert_eq!(played.to_string(), "Kept up to step 0 of 1: there is no such window any more");
    assert_eq!(next.windows(), 1);
    next.run(DeskCommand::Draw);
    plays_as_it_was(next);
}
