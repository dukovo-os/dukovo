// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person is asked once they stopped the AI clients (ADR 1271), and
//! what goes back. The notes and the settings are files of a home of the
//! test's own, which the thread reads and writes.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use accounts::request::ClientsWork;
use display::screen_link::Says;
use serde_json::{Value, json};
use settings_file::lately::{Lately, PAUSE, Who, note};
use settings_file::read;
use sysapi::time::monotonic_ns;
use window_frame::consent::Spot;

use super::PATIENCE;
use super::for_client::{CLIENT, Stage};
use crate::cards::Part;

const FILE: &str = "windowd.json";

/// The buttons of the question.
const GO_ON: Spot = Spot::Button(0);
const PUT_BACK: Spot = Spot::Button(1);
const STAY: Spot = Spot::Button(2);

/// A desktop for the person whose home this is, with a client whose changes
/// are noted by `key`.
struct Kept {
    stage: Stage,
    home: PathBuf,
}

impl Kept {
    fn new(name: &str) -> Kept {
        let home = std::env::temp_dir().join(format!("after-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".config")).unwrap();
        let mut stage = Stage::new();
        stage.world.desktop.keep_changes(home.clone());
        stage.actionsd.consent.client_key(CLIENT, "key").unwrap();
        stage.actionsd.told(&mut stage.world);
        Kept { stage, home }
    }

    /// `who` has the settings go from `before` to `after`.
    fn sets(&self, who: &Who, before: &Value, after: &Value) {
        self.set(who, before, after, 0);
    }

    /// As [`Kept::sets`], and it was `ago` seconds ago.
    fn set(&self, who: &Who, before: &Value, after: &Value, ago: u64) {
        let (before, after) = (before.to_string(), after.to_string());
        fs::write(self.home.join(".config").join(FILE), &after).unwrap();
        let at = crate::consent::after::now() - ago;
        note(&self.home, FILE, who, at, Some(&before), &after).unwrap().unwrap();
    }

    fn theme(&self) -> Option<Value> {
        let text = read(&self.home.join(".config").join(FILE)).unwrap();
        let set: Value = serde_json::from_str(&text?).unwrap();
        Some(set["look"]["theme"].clone())
    }

    /// The sentence and the lines of the card that shows.
    fn says(&self) -> Option<Vec<String>> {
        let sheet = self.stage.world.desktop.cards().sheet()?;
        let words = sheet.parts.iter().filter_map(|part| match part {
            Part::Sentence(words) | Part::Text(words) | Part::Flag { words, .. } => {
                Some(words.plain())
            }
            _ => None,
        });
        Some(words.collect())
    }

    /// What the next card says, which a thread has shown.
    fn comes(&mut self) -> Vec<String> {
        let until = Instant::now() + PATIENCE;
        loop {
            self.stage.world.settle();
            if let Some(says) = self.says() {
                return says;
            }
            assert!(Instant::now() < until, "no card came");
        }
    }

    /// Whether no card comes though the thread has answered.
    fn nothing_comes(&mut self) -> bool {
        std::thread::sleep(std::time::Duration::from_millis(300));
        self.stage.world.settle();
        self.says().is_none()
    }

    fn work(&mut self) -> Vec<ClientsWork> {
        self.stage.world.desktop.take_clients_work()
    }

    fn is_stopped(&mut self) -> bool {
        self.stage.world.super_a();
        let rows = self.stage.world.desktop.clients_listed();
        self.stage.world.super_a();
        rows.iter().any(|(words, _)| words == "Let AI clients go on")
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn client() -> Who {
    Who::Client { key: "key".to_owned(), name: "Assistant".to_owned(), call: None }
}

fn theme(name: &str) -> Value {
    json!({ "look": { "theme": name } })
}

const ASKS: [&str; 2] = [
    "AI clients are stopped. What becomes of their work?",
    "Assistant changed 1 setting since it began.",
];

#[test]
fn what_the_stopped_clients_changed_goes_back_when_the_person_says_so_and_nothing_else() {
    let mut kept = Kept::new("back");
    let of = |theme: &str, tint: bool| json!({ "look": { "theme": theme, "tint": tint } });
    kept.sets(&Who::Person, &of("dark", false), &of("dark", true));
    let other = Who::Client { key: "other".to_owned(), name: "Assistant".to_owned(), call: None };
    // Its work was over long before the Stop.
    kept.set(&other, &of("dark", true), &of("dark", false), PAUSE + 60);
    kept.sets(&client(), &of("dark", false), &of("light", false));
    kept.stage.stops();
    assert_eq!(kept.comes(), ASKS);
    assert_eq!(kept.work(), [ClientsWork::Waits]);
    assert_eq!(kept.theme(), Some(json!("light")), "nothing goes back unasked");
    kept.stage.world.answers(PUT_BACK);
    assert_eq!(kept.comes(), ["1 setting is as it was."]);
    assert_eq!(kept.work(), [ClientsWork::Ends]);
    let text = read(&kept.home.join(".config").join(FILE)).unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), of("dark", false));
    kept.stage.world.answers(Spot::Button(0));
    assert!(kept.nothing_comes() && kept.is_stopped());
    // It is noted as the person's, who can have it back in Settings.
    let last = Lately::read(&kept.home).unwrap().notes().last().unwrap().who.clone();
    assert_eq!(last, Who::Person);
}

#[test]
fn a_stop_finds_the_work_of_a_client_from_before_windowd_was_started_again() {
    let mut kept = Kept::new("before");
    let of = |theme: &str, tint: bool| json!({ "look": { "theme": theme, "tint": tint } });
    // windowd has not seen this one act since it runs. Its go began before.
    let other = Who::Client { key: "other".to_owned(), name: "Scribe".to_owned(), call: None };
    kept.set(&other, &of("dark", true), &of("dark", false), PAUSE + 60);
    kept.set(&other, &of("dark", false), &of("light", false), PAUSE / 2);
    kept.stage.stops();
    assert_eq!(kept.comes()[1..], ["Scribe changed 2 settings since it began."]);
    kept.stage.world.answers(PUT_BACK);
    assert_eq!(kept.comes(), ["2 settings are as they were."]);
    let text = read(&kept.home.join(".config").join(FILE)).unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), of("dark", true));
}

/// A program that drives the desktop presses each of the rows that only the
/// person chooses, and the buttons of the question.
#[cfg(feature = "test-input")]
#[test]
fn no_program_that_drives_the_desktop_puts_back_or_lets_the_clients_go_on() {
    use super::screen_pictures::drives_keys;
    use input::abi::{KEY_DOWN, KEY_ENTER, KEY_TAB};

    let mut kept = Kept::new("driven");
    kept.sets(&client(), &theme("dark"), &theme("light"));
    let tester = super::test_input::start(&mut kept.stage.world);
    // The row of the list, with the keyboard on it.
    kept.stage.world.super_a();
    let rows = kept.stage.world.desktop.clients_listed();
    let at = rows.iter().position(|(words, _)| words == "Put back its last changes").unwrap();
    for _ in 0..rows.len() {
        drives_keys(&mut kept.stage.world, &tester, &[KEY_ENTER, KEY_DOWN]);
    }
    assert!(at > 0 && kept.nothing_comes());
    assert_eq!(kept.theme(), Some(json!("light")));
    if !kept.stage.world.desktop.clients_listed().is_empty() {
        kept.stage.world.super_a();
    }
    // The question: neither "Go on" nor "Stop and put back", by a key or a
    // press.
    kept.stage.stops();
    assert_eq!(kept.comes(), ASKS);
    kept.stage.world.super_a();
    kept.stage.world.kernel.borrow_mut().pass(2_000_000_000);
    kept.stage.world.settle();
    for _ in 0..4 {
        drives_keys(&mut kept.stage.world, &tester, &[KEY_TAB, KEY_ENTER]);
    }
    for spot in [Spot::Button(0), PUT_BACK] {
        let (x, y) = kept.stage.world.spot(spot);
        let done = super::test_input::send(&mut kept.stage.world, &tester, move |driver| {
            driver.input().pointer_to(1.0, 1.0).unwrap();
            driver.input().pointer_to(f64::from(x), f64::from(y)).unwrap();
            driver.input().button(input::abi::BTN_LEFT.into(), true).unwrap();
            driver.input().button(input::abi::BTN_LEFT.into(), false).unwrap();
        });
        done.unwrap();
        kept.stage.world.settle();
        assert_eq!(kept.comes(), ASKS, "the question still stands");
    }
    assert_eq!(kept.work(), [ClientsWork::Waits]);
    assert_eq!(kept.theme(), Some(json!("light")));
}

#[test]
fn a_person_who_lets_the_clients_go_on_keeps_what_they_changed() {
    let mut kept = Kept::new("on");
    kept.sets(&client(), &theme("dark"), &theme("light"));
    kept.stage.stops();
    kept.comes();
    kept.stage.world.answers(GO_ON);
    assert_eq!(kept.work(), [ClientsWork::Waits, ClientsWork::GoesOn]);
    assert!(kept.nothing_comes() && !kept.is_stopped());
    assert_eq!(kept.theme(), Some(json!("light")));
}

#[test]
fn what_somebody_changed_since_is_not_offered_and_with_nothing_else_nobody_asks() {
    let mut kept = Kept::new("since");
    kept.stage.stops();
    assert!(kept.nothing_comes());
    kept.stage.lets_go_on();
    kept.sets(&client(), &theme("dark"), &theme("light"));
    kept.sets(&Who::Person, &theme("light"), &theme("contrast"));
    kept.stage.stops();
    assert!(kept.nothing_comes());
    assert_eq!(kept.theme(), Some(json!("contrast")));
}

#[test]
fn work_of_an_administrators_is_asked_about_though_no_setting_changed() {
    let mut kept = Kept::new("work");
    kept.stage.stops();
    assert!(kept.nothing_comes());
    kept.stage.world.desktop.work_waits(2);
    let says = kept.comes();
    assert!(says[1].starts_with("Work with an administrator's rights"), "{says:?}");
    // It ended by itself, and the question with it.
    kept.stage.world.desktop.work_waits(0);
    assert!(kept.nothing_comes());
    kept.stage.stops();
    kept.stage.world.desktop.work_waits(1);
    kept.comes();
    kept.work();
    kept.stage.world.answers(PUT_BACK);
    assert_eq!(kept.work(), [ClientsWork::Ends]);
}

#[test]
fn the_list_shows_what_a_client_changed_last_and_puts_it_back() {
    let mut kept = Kept::new("last");
    kept.stage.chooses("What it did");
    assert_eq!(kept.comes(), ["Assistant changed no setting in the last 30 days."]);
    kept.stage.world.answers(Spot::Button(1));
    kept.stage.chooses("Put back its last changes");
    let nothing = "Assistant changed no setting in the last 30 days, so nothing was put back.";
    assert_eq!(kept.comes(), [nothing]);
    kept.stage.world.answers(Spot::Button(0));
    kept.sets(&client(), &theme("dark"), &theme("light"));
    kept.stage.chooses("What it did");
    assert_eq!(kept.comes(), ["Assistant changed 1 setting last."]);
    kept.stage.world.answers(Spot::Button(0));
    let its_log = Says::ActionsLog(Some("Assistant".into()));
    assert!(kept.stage.world.desktop.take_says().contains(&its_log));
    kept.stage.chooses("Put back its last changes");
    assert_eq!(kept.comes(), ["1 setting is as it was."]);
    assert_eq!(kept.theme(), Some(json!("dark")));
    // The client is not stopped by that.
    kept.stage.world.answers(Spot::Button(0));
    assert!(!kept.is_stopped() && kept.work().is_empty());
}

#[test]
fn a_client_without_a_key_has_neither_row() {
    let mut stage = Stage::new();
    stage.world.super_a();
    let rows = stage.world.desktop.clients_listed();
    assert!(rows.len() == 4 && !rows.iter().any(|(words, _)| words == "What it did"), "{rows:?}");
}

#[test]
fn a_locked_screen_shows_nothing_of_it_and_no_answer_counts_there() {
    let mut kept = Kept::new("locked");
    kept.sets(&client(), &theme("dark"), &theme("light"));
    kept.stage.stops();
    kept.comes();
    let at = kept.stage.world.spot(PUT_BACK);
    kept.stage.world.desktop.lock(true, monotonic_ns());
    assert!(kept.nothing_comes());
    kept.stage.world.click(at.0, at.1);
    kept.stage.world.settle();
    assert_eq!(kept.theme(), Some(json!("light")));
    kept.stage.world.desktop.lock(false, monotonic_ns());
    assert_eq!(kept.comes(), ASKS);
}

#[test]
fn a_person_who_decides_nothing_leaves_them_stopped_and_can_be_asked_again() {
    let mut kept = Kept::new("again");
    kept.sets(&client(), &theme("dark"), &theme("light"));
    kept.stage.stops();
    kept.comes();
    kept.stage.world.answers(STAY);
    assert!(kept.nothing_comes() && kept.is_stopped());
    assert_eq!(kept.theme(), Some(json!("light")));
    kept.stage.stops();
    assert_eq!(kept.comes(), ASKS);
    kept.stage.world.answers(STAY);
    kept.stage.chooses("Put back what they changed…");
    assert_eq!(kept.comes(), ASKS);
    // The clients go on without an answer, and the question goes with that.
    kept.stage.actionsd.consent.is_stopped(2, false).unwrap();
    kept.stage.actionsd.told(&mut kept.stage.world);
    assert!(kept.nothing_comes() && !kept.is_stopped());
}
