// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The trial of a change of the screens (windowd.json(5), SCREENS): what is
//! tried, how it is kept and how it goes back.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use input::abi::{
    BTN_LEFT, KEY_A, KEY_ENTER, KEY_EQUAL, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_R, KEY_TAB,
};
use window_frame::consent::Spot;
use window_test::Screen;

use super::laid::settings;
use super::screens::set;
use super::{Program, World};
use crate::places;
use crate::session::kept;
use crate::settings::{Files, OwnScreens};

const SECOND: u64 = 1_000_000_000;

/// How programs are told a turn of 90 degrees.
const QUARTER: u32 = 3;

/// What puts the screens back with [`KEY_R`].
const AID: [u16; 3] = [KEY_LEFTCTRL, KEY_LEFTALT, KEY_LEFTSHIFT];

const TURNED: &str = r#"{"screens": {"virtio0/0": {"turn": 90}}}"#;

/// Two screens, with a program that hears of them.
fn two() -> (World, Program) {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = world.program();
    world.settle();
    (world, program)
}

/// The watched file comes to say `text`.
fn changes(world: &mut World, text: &str) {
    let now = world.now();
    world.desktop.set_changed(&settings(text), OwnScreens::default(), now).unwrap();
    world.settle();
}

fn pass(world: &mut World, ns: u64) {
    world.kernel.borrow_mut().pass(ns);
    world.settle();
}

/// The screens, by their names.
fn screens(world: &mut World, program: &Program) -> Vec<Screen> {
    let mut screens = world.ask(program, |client| {
        client.caught_up().unwrap();
        client.screens()
    });
    screens.sort_by(|one, other| one.name.cmp(&other.name));
    screens
}

/// How far the first screen is turned.
fn turned(world: &mut World, program: &Program) -> u32 {
    screens(world, program)[0].turned
}

/// The words of the card that shows, if one does.
fn card(world: &mut World) -> Vec<String> {
    let reads = world.desktop.cards().reads();
    reads.into_iter().flat_map(|reads| reads.pieces).map(|piece| piece.words).collect()
}

fn says(seconds: u32) -> [String; 4] {
    [
        "Keep these screens?".to_owned(),
        format!("They go back in {seconds} seconds."),
        "Keep them".to_owned(),
        "Put them back".to_owned(),
    ]
}

/// Holds `modifiers` and taps `code`.
fn taps(world: &mut World, modifiers: &[u16], code: u16) {
    for &modifier in modifiers {
        world.key(modifier, true);
    }
    world.key(code, true);
    world.key(code, false);
    for &modifier in modifiers {
        world.key(modifier, false);
    }
    world.settle();
}

#[test]
fn what_the_files_hold_at_the_start_is_not_tried() {
    let (mut world, program) = two();
    set(&mut world, TURNED);
    assert_eq!(card(&mut world), Vec::<String>::new());
    pass(&mut world, 20 * SECOND);
    assert_eq!(turned(&mut world, &program), QUARTER);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn a_change_that_nobody_keeps_goes_back_after_fifteen_seconds() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    assert_eq!(card(&mut world), says(15));
    assert_eq!(turned(&mut world, &program), QUARTER);
    pass(&mut world, 9 * SECOND);
    assert_eq!(card(&mut world), says(6));
    pass(&mut world, 7 * SECOND);
    assert_eq!(card(&mut world), Vec::<String>::new());
    assert_eq!(turned(&mut world, &program), 0);
    assert_eq!(world.desktop.screens_put_back(), Some(OwnScreens::default()));
    assert_eq!(world.desktop.screens_put_back(), None, "once");
}

#[test]
fn a_person_who_asked_for_more_time_has_three_times_as_long_to_keep_it() {
    let (mut world, program) = two();
    set(&mut world, r#"{"look": {"time": "longer"}}"#);
    let turned_and_longer = r#"{"look": {"time": "longer"},
        "screens": {"virtio0/0": {"turn": 90}}}"#;
    changes(&mut world, turned_and_longer);
    assert_eq!(card(&mut world), says(45));
    pass(&mut world, 44 * SECOND);
    assert_eq!(turned(&mut world, &program), QUARTER);
    pass(&mut world, 2 * SECOND);
    assert_eq!(turned(&mut world, &program), 0);
}

#[test]
fn a_change_of_a_scale_or_of_a_layout_is_not_tried() {
    let (mut world, _program) = two();
    changes(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    assert_eq!(card(&mut world), Vec::<String>::new());
    let layout = r#"{"screens": {"virtio0/0": {"scale": 2}},
        "layouts": [{"screens": {"virtio0/0": [800, 0], "virtio0/1": [0, 0]}}]}"#;
    changes(&mut world, layout);
    assert_eq!(card(&mut world), Vec::<String>::new());
    pass(&mut world, 20 * SECOND);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn the_card_shows_on_every_screen_that_is_in_use() {
    let (mut world, _program) = two();
    changes(&mut world, TURNED);
    assert_eq!(world.desktop.cards().over_elsewhere().count(), 1);
}

#[test]
fn one_press_of_keep_them_keeps_the_change_and_the_countdown_does_not_hold_the_card_again() {
    let mut world = World::one_screen();
    let program = world.program();
    changes(&mut world, TURNED);
    // The turned screen is 768 across: the pointer's device spans it.
    let at = world.desktop.cards().middle_of(Spot::Button(0)).to_i32_floor();
    let go = |world: &mut World, x: i32, y: i32| {
        let now = world.now();
        let (x, y) = ((f64::from(x) + 0.5) / 767.0, (f64::from(y) + 0.5) / 1023.0);
        world.desktop.pointed(now, Some(x), Some(y));
    };
    go(&mut world, 0, 0);
    go(&mut world, at.x, at.y);
    pass(&mut world, SECOND);
    pass(&mut world, SECOND);
    assert_eq!(card(&mut world), says(13));
    world.button(BTN_LEFT, true);
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(card(&mut world), Vec::<String>::new());
    pass(&mut world, 20 * SECOND);
    assert_eq!(turned(&mut world, &program), QUARTER);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn the_keyboard_keeps_it_only_once_it_was_sent_to_the_card() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    pass(&mut world, SECOND);
    // A key pressed by chance is a window's.
    taps(&mut world, &[], KEY_ENTER);
    assert_eq!(card(&mut world)[0], "Keep these screens?");
    taps(&mut world, &[KEY_LEFTMETA], KEY_A);
    // The keyboard starts on the button that says no.
    taps(&mut world, &[KEY_LEFTSHIFT], KEY_TAB);
    pass(&mut world, SECOND);
    taps(&mut world, &[], KEY_ENTER);
    assert_eq!(card(&mut world), Vec::<String>::new());
    assert_eq!(turned(&mut world, &program), QUARTER);
}

#[test]
fn escape_and_put_them_back_undo_at_once() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    taps(&mut world, &[], KEY_ESC);
    assert_eq!(card(&mut world), Vec::<String>::new());
    assert_eq!(turned(&mut world, &program), 0);
    changes(&mut world, TURNED);
    taps(&mut world, &[KEY_LEFTMETA], KEY_A);
    pass(&mut world, SECOND);
    // The keyboard is on the button that puts them back.
    taps(&mut world, &[], KEY_ENTER);
    assert_eq!(turned(&mut world, &program), 0);
}

#[test]
fn a_second_change_starts_the_time_again_and_the_first_state_is_what_comes_back() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    pass(&mut world, 10 * SECOND);
    changes(&mut world, r#"{"screens": {"virtio0/0": {"turn": 180, "scale": 2}}}"#);
    assert_eq!(card(&mut world), says(15));
    pass(&mut world, 10 * SECOND);
    assert_eq!(turned(&mut world, &program), 2);
    pass(&mut world, 6 * SECOND);
    let first = &screens(&mut world, &program)[0];
    assert_eq!((first.turned, first.scale), (0, 1));
}

#[test]
fn going_back_to_the_first_state_by_hand_ends_the_trial() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    changes(&mut world, "{}");
    assert_eq!(card(&mut world), Vec::<String>::new());
    pass(&mut world, 20 * SECOND);
    assert_eq!(world.desktop.screens_put_back(), None);
    // There is nothing to undo: the key does not bring the change back that
    // the person undid.
    taps(&mut world, &AID, KEY_R);
    assert_eq!(turned(&mut world, &program), 0);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn a_screen_unplugged_while_the_trial_runs_leaves_the_rest_to_go_back() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    world.kernel.borrow_mut().found(1, None);
    world.settle();
    assert_eq!(world.desktop.cards().over_elsewhere().count(), 0);
    assert_eq!(card(&mut world)[0], "Keep these screens?");
    pass(&mut world, 16 * SECOND);
    assert_eq!(turned(&mut world, &program), 0);
}

#[test]
fn the_key_puts_the_screens_back_as_they_were_before_the_last_change_without_a_trial_too() {
    let (mut world, program) = two();
    changes(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    assert_eq!(screens(&mut world, &program)[0].scale, 2);
    taps(&mut world, &AID, KEY_R);
    assert_eq!(screens(&mut world, &program)[0].scale, 1);
    assert_eq!(world.desktop.screens_put_back(), Some(OwnScreens::default()));
    // There is nothing further back, so it does not turn the change on again.
    taps(&mut world, &AID, KEY_R);
    assert_eq!(screens(&mut world, &program)[0].scale, 1);
    assert_eq!(world.desktop.screens_put_back(), None);
    assert_eq!(world.desktop.screens_as_built(), None, "they are as they are built");
}

#[test]
fn the_keys_pressed_again_before_the_monitor_shows_take_nothing_that_was_kept() {
    for goes_back_by_itself in [false, true] {
        let (mut world, program) = two();
        set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
        changes(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2, "turn": 90}}}"#);
        if goes_back_by_itself {
            pass(&mut world, 15 * SECOND);
        } else {
            taps(&mut world, &AID, KEY_R);
        }
        let first = |world: &mut World| {
            let first = &screens(world, &program)[0];
            (first.turned, first.scale)
        };
        assert_eq!(first(&mut world), (0, 2));
        pass(&mut world, SECOND);
        taps(&mut world, &AID, KEY_R);
        assert_eq!(first(&mut world), (0, 2));
        assert_eq!(world.desktop.screens_as_built(), None);
        // One who still sees nothing after a while means it.
        pass(&mut world, 5 * SECOND);
        taps(&mut world, &AID, KEY_R);
        assert_eq!(first(&mut world), (0, 1));
        assert!(world.desktop.screens_as_built().is_some());
    }
}

#[test]
fn the_key_has_the_screens_as_built_where_there_is_no_change_to_undo() {
    let (mut world, program) = two();
    // As a desktop that starts finds it, with a screen that is not there.
    let text = r#"{"screens": {"virtio0/0": {"turn": 90, "scale": 2}, "virtio0/1": {"use": false},
            "Other": {"scale": 2}},
        "layouts": [{"screens": {"virtio0/0": [0, 0]}}, {"screens": {"Other": [0, 0]}}]}"#;
    set(&mut world, text);
    assert_eq!(turned(&mut world, &program), QUARTER);
    taps(&mut world, &AID, KEY_R);
    let shown = screens(&mut world, &program);
    assert_eq!(shown.iter().map(|its| (its.turned, its.scale)).collect::<Vec<_>>(), [(0, 1); 2]);
    assert_eq!(card(&mut world), Vec::<String>::new());
    let built = world.desktop.screens_as_built().unwrap();
    let built: Vec<_> = built.iter().map(|(name, at)| (&**name, &**at)).collect();
    let own = OwnScreens::from_text("", text).unwrap().without(&built);
    let other = r#"{"screens": {"Other": {"scale": 2}},
        "layouts": [{"screens": {"Other": [0, 0]}}]}"#;
    assert_eq!(own, OwnScreens::from_text("", other).unwrap());
    assert_eq!(own.without(&[("Other", "")]), OwnScreens::default());
}

#[test]
fn the_reader_hears_the_card_as_it_appears_and_at_five_seconds() {
    let (mut world, _program) = two();
    changes(&mut world, TURNED);
    let heard = |world: &mut World| world.desktop.cards().reads().unwrap().sheet;
    let first = heard(&mut world);
    pass(&mut world, 2 * SECOND);
    assert_eq!(heard(&mut world), first, "the numbers in between are not said");
    pass(&mut world, 8 * SECOND);
    assert_eq!(card(&mut world), says(5));
    let at_five = heard(&mut world);
    assert_ne!(at_five, first);
    pass(&mut world, SECOND);
    assert_eq!(heard(&mut world), at_five);
}

/// The computer of a person whose files are laid as a window server that
/// runs lays them, gone with the test.
struct Computer(PathBuf);

impl Computer {
    fn new(name: &str) -> Computer {
        let home =
            std::env::temp_dir().join(format!("windowd-trial-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".config")).unwrap();
        Computer(home)
    }

    fn system(&self) -> PathBuf {
        self.0.join("system.json")
    }

    fn own(&self) -> PathBuf {
        self.0.join(settings_file::windows::PERSONAL)
    }

    fn note(&self) -> PathBuf {
        self.0.join(places::TRIAL)
    }

    /// Has a window server before the first have left `text` as the note.
    fn leaves(&self, text: &str) {
        fs::create_dir_all(self.note().parent().unwrap()).unwrap();
        fs::write(self.note(), text).unwrap();
    }

    /// Keeps the person's file from being written, or no longer: a writer
    /// follows no link in the place of the lock's file.
    fn takes_no_change(&self, takes_none: bool) {
        let lock = self.own().with_file_name(settings_file::locked_by("windowd.json"));
        let _ = fs::remove_file(&lock);
        if takes_none {
            symlink("nowhere", lock).unwrap();
        }
    }

    /// What the person's file has, as JSON.
    fn has(&self) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(self.own()).unwrap()).unwrap()
    }

    /// A window server that starts here.
    fn starts(&self) -> Running<'_> {
        let [localtime, zones] = ["localtime", "zones"].map(|name| self.0.join(name));
        let mut files = Files::at(self.system(), Some(self.own()), localtime, zones);
        let (mut world, program) = two();
        world.desktop.keep_trial(self.note());
        kept::put_left_trial_back(&mut world.desktop, &mut files);
        let settings = files.read(None, &|_| None).0;
        world.desktop.set(&settings).unwrap();
        world.settle();
        Running { computer: self, files, world, program }
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A window server that runs with a person's files. One that is dropped
/// ended there, with nothing more done.
struct Running<'a> {
    computer: &'a Computer,
    files: Files,
    world: World,
    program: Program,
}

impl Running<'_> {
    /// Another program writes `text` in `file`, and it is laid.
    fn writes(&mut self, file: PathBuf, text: &str) {
        fs::write(file, text).unwrap();
        let before = self.files.own_screens();
        let settings = self.files.read(None, &|_| None).0;
        let now = self.world.now();
        kept::lay_changed(&mut self.world.desktop, &self.files, &settings, before, now).unwrap();
        self.world.settle();
    }

    /// What was chosen, and the screens that went back, are in the file.
    fn keeps(&mut self) {
        kept::finish(&mut self.world.desktop, &mut self.files);
    }

    fn turned(&mut self) -> u32 {
        turned(&mut self.world, &self.program)
    }

    fn tries(&mut self) -> bool {
        !card(&mut self.world).is_empty()
    }

    fn is_noted(&self) -> bool {
        self.computer.note().exists()
    }
}

const PLAIN: &str = r#"{"pointer": {"speed": 0.5}}"#;
const PLAIN_TURNED: &str = r#"{"pointer": {"speed": 0.5}, "screens": {"virtio0/0": {"turn": 90}}}"#;

#[test]
fn a_window_server_that_ends_while_a_trial_runs_leaves_the_screens_to_be_put_back() {
    let computer = Computer::new("ends");
    fs::write(computer.own(), PLAIN).unwrap();
    let mut first = computer.starts();
    assert!(!first.is_noted());
    first.writes(computer.own(), PLAIN_TURNED);
    assert!(first.tries() && first.is_noted());
    // A second change leaves what the first was before.
    let text = r#"{"pointer": {"speed": 0.5}, "screens": {"virtio0/0": {"turn": 180}}}"#;
    first.writes(computer.own(), text);
    drop(first);
    let mut next = computer.starts();
    assert_eq!((next.turned(), next.tries(), next.is_noted()), (0, false, false));
    let plain: serde_json::Value = serde_json::from_str(PLAIN).unwrap();
    assert_eq!(computer.has(), plain, "and nothing else of the file");
}

#[test]
fn the_note_is_in_a_folder_of_windowds_own_that_is_the_persons_alone() {
    let computer = Computer::new("folder");
    fs::write(computer.own(), PLAIN).unwrap();
    let mut running = computer.starts();
    let folder = computer.0.join(".local/state/windowd");
    assert!(!folder.exists(), "a home has none before the first trial");
    running.writes(computer.own(), PLAIN_TURNED);
    assert_eq!(fs::read_to_string(folder.join("screens.json")).unwrap(), "{}");
    let mode = |folder: &str| fs::metadata(computer.0.join(folder)).unwrap().permissions().mode();
    for made in [".local", ".local/state", ".local/state/windowd"] {
        assert_eq!(mode(made) & 0o777, 0o700, "{made}");
    }
}

#[test]
fn a_window_server_that_ends_between_the_two_writes_of_the_end_leaves_the_same_to_the_next() {
    let computer = Computer::new("between");
    fs::write(computer.own(), PLAIN).unwrap();
    let mut first = computer.starts();
    first.writes(computer.own(), PLAIN_TURNED);
    pass(&mut first.world, 16 * SECOND);
    // The screens went back, and the person's file is not written yet.
    assert_eq!(first.turned(), 0);
    assert!(first.is_noted());
    drop(first);
    let note = fs::read_to_string(computer.note()).unwrap();
    let mut second = computer.starts();
    assert_eq!((second.turned(), second.is_noted()), (0, false));
    drop(second);
    // It is written, and the note is there yet.
    computer.leaves(&note);
    let mut third = computer.starts();
    assert_eq!((third.turned(), third.is_noted()), (0, false));
    assert_eq!(computer.has(), serde_json::from_str::<serde_json::Value>(PLAIN).unwrap());
}

#[test]
fn a_trial_that_ended_leaves_no_note_however_it_did() {
    let computer = Computer::new("ended");
    fs::write(computer.own(), PLAIN).unwrap();
    let mut running = computer.starts();
    // In its time.
    running.writes(computer.own(), PLAIN_TURNED);
    pass(&mut running.world, 16 * SECOND);
    running.keeps();
    assert!(!running.is_noted());
    // By hand.
    running.writes(computer.own(), PLAIN_TURNED);
    assert!(running.is_noted());
    running.writes(computer.own(), PLAIN);
    assert!(!running.is_noted());
    // Kept: the next window server starts with it.
    running.writes(computer.own(), PLAIN_TURNED);
    taps(&mut running.world, &[KEY_LEFTMETA], KEY_A);
    taps(&mut running.world, &[KEY_LEFTSHIFT], KEY_TAB);
    pass(&mut running.world, SECOND);
    taps(&mut running.world, &[], KEY_ENTER);
    running.keeps();
    assert_eq!((running.tries(), running.is_noted(), running.turned()), (false, false, QUARTER));
    drop(running);
    assert_eq!(computer.starts().turned(), QUARTER);
}

#[test]
fn a_note_that_cannot_be_read_is_said_and_leaves_the_screens_as_they_are() {
    let computer = Computer::new("garbled");
    fs::write(computer.own(), PLAIN_TURNED).unwrap();
    computer.leaves("[");
    let mut running = computer.starts();
    assert_eq!((running.turned(), running.is_noted()), (QUARTER, false));
    let said = running.world.desktop.said();
    assert!(said.iter().any(|said| said.contains("windowd/screens.json: not JSON")), "{said:?}");
}

#[test]
fn a_note_stays_until_the_persons_file_can_be_written() {
    let computer = Computer::new("unwritten");
    fs::write(computer.own(), PLAIN_TURNED).unwrap();
    computer.leaves("{}");
    // A file that is no settings file is not written over.
    fs::write(computer.own(), "[]").unwrap();
    assert!(computer.starts().is_noted());
    fs::write(computer.own(), PLAIN_TURNED).unwrap();
    let mut next = computer.starts();
    assert_eq!((next.turned(), next.is_noted()), (0, false));
}

#[test]
fn a_trial_that_is_left_over_is_not_laid_though_the_persons_file_cannot_be_written() {
    let computer = Computer::new("refuses");
    fs::write(computer.own(), PLAIN_TURNED).unwrap();
    computer.leaves(r#"{"screens": {"virtio0/0": {"turn": 180}}}"#);
    computer.takes_no_change(true);
    let mut running = computer.starts();
    let state = |running: &mut Running| (running.turned(), running.tries(), running.is_noted());
    assert_eq!(state(&mut running), (2, false, true));
    assert_eq!(computer.has()["screens"]["virtio0/0"]["turn"], 90);
    // Neither the files laid anew nor another key of one brings it back.
    let settings = running.files.read(None, &|_| None).0;
    running.world.desktop.set(&settings).unwrap();
    running.world.settle();
    assert_eq!(state(&mut running), (2, false, true));
    running.writes(computer.system(), PLAIN);
    assert_eq!(state(&mut running), (2, false, true));
    drop(running);
    // The next start has the file hold what the note says.
    computer.takes_no_change(false);
    let mut next = computer.starts();
    assert_eq!(state(&mut next), (2, false, false));
    assert_eq!(computer.has()["screens"]["virtio0/0"]["turn"], 180);
}

#[test]
fn a_person_who_puts_the_file_right_by_hand_leaves_nothing_to_the_next_start() {
    let computer = Computer::new("right");
    fs::write(computer.own(), PLAIN_TURNED).unwrap();
    computer.leaves("{}");
    computer.takes_no_change(true);
    let mut running = computer.starts();
    running.writes(computer.own(), PLAIN);
    assert_eq!((running.turned(), running.tries(), running.is_noted()), (0, false, false));
}

#[test]
fn a_change_after_one_that_the_persons_file_still_has_goes_back_to_what_was_before_both() {
    let turned_over = r#"{"pointer": {"speed": 0.5}, "screens": {"virtio0/0": {"turn": 180}}}"#;
    for left_over in [true, false] {
        let computer = Computer::new(&format!("both-{left_over}"));
        fs::write(computer.own(), PLAIN).unwrap();
        let mut running = computer.starts();
        running.writes(computer.own(), PLAIN_TURNED);
        computer.takes_no_change(true);
        if left_over {
            drop(running);
            running = computer.starts();
        } else {
            taps(&mut running.world, &[], KEY_ESC);
            running.keeps();
        }
        assert_eq!((running.turned(), running.tries(), running.is_noted()), (0, false, true));
        computer.takes_no_change(false);
        running.writes(computer.own(), turned_over);
        assert_eq!((running.turned(), running.tries()), (2, true));
        pass(&mut running.world, 16 * SECOND);
        running.keeps();
        assert_eq!((running.turned(), running.is_noted()), (0, false));
        let plain: serde_json::Value = serde_json::from_str(PLAIN).unwrap();
        assert_eq!(computer.has(), plain, "left over: {left_over}");
    }
}

#[test]
fn a_change_in_the_systems_file_that_went_back_is_not_tried_again_until_it_is_another() {
    let computer = Computer::new("system");
    let mut running = computer.starts();
    running.writes(computer.system(), TURNED);
    assert!(running.tries());
    pass(&mut running.world, 16 * SECOND);
    running.keeps();
    assert_eq!(running.turned(), 0);
    // Another key of either file has the files laid anew.
    running.writes(computer.own(), PLAIN);
    running.writes(computer.system(), PLAIN_TURNED);
    assert_eq!((running.tries(), running.turned()), (false, 0));
    // So has the person's own scale, which holds.
    taps(&mut running.world, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_EQUAL);
    running.keeps();
    assert_eq!(computer.has()["screens"], serde_json::json!({"virtio0/0": {"scale": 1.25}}));
    running.writes(computer.system(), TURNED);
    assert_eq!((running.tries(), running.turned()), (false, 0));
    // Another change is tried, and so is the same one from there.
    running.writes(computer.system(), r#"{"screens": {"virtio0/0": {"turn": 180}}}"#);
    assert_eq!((running.tries(), running.turned()), (true, 2));
    taps(&mut running.world, &[], KEY_ESC);
    running.keeps();
    running.writes(computer.system(), TURNED);
    assert_eq!((running.tries(), running.turned()), (true, QUARTER));
}

#[test]
fn a_change_of_the_persons_own_is_tried_though_the_systems_file_has_it_already() {
    let computer = Computer::new("own");
    let mut running = computer.starts();
    running.writes(computer.system(), TURNED);
    taps(&mut running.world, &[], KEY_ESC);
    running.keeps();
    assert_eq!((running.tries(), running.turned()), (false, 0));
    running.writes(computer.own(), TURNED);
    assert_eq!((running.tries(), running.turned()), (true, QUARTER));
    pass(&mut running.world, 16 * SECOND);
    running.keeps();
    // The file is the person's to choose in again.
    running.writes(computer.own(), TURNED);
    assert!(running.tries());
}
