// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What leads to a Terminal in an app's window: the permission, and one thing
//! that the person did for each.

use manifest::bundle::permissions::at_use::{Kind as Permission, State as Stands};
use window_frame::consent::Spot;
use window_protocols::client::PaneTold;
use window_protocols::terminal_pane::{Answer, State};

use super::super::permissions::state;
use super::Stage;

#[test]
fn what_a_screen_reader_does_in_the_app_counts_once_as_a_press_does() {
    let mut stage = Stage::that(Stands::Granted);
    let surface = stage.surface();
    stage.meeting.world.desktop.shell_mut().brought_to(&surface);
    assert_eq!(stage.opens(0), [PaneTold::State(State::Opening)]);
    let start = stage.starts().remove(0);
    let terminal = stage.starts_as(start);
    stage.shows(&terminal);
    assert_eq!(stage.told(), [PaneTold::State(State::Shown)]);
    stage.pane.line(1, "git status", 0).unwrap();
    assert_eq!(stage.told(), [PaneTold::Answer(1, Answer::NotNow)]);
    stage.meeting.world.desktop.shell_mut().brought_to(&surface);
    stage.pane.line(2, "git status", 0).unwrap();
    assert_eq!(stage.told(), []);
}

#[test]
fn what_a_program_presses_in_the_app_opens_none() {
    let mut stage = Stage::that(Stands::Granted);
    let surface = stage.surface();
    let drives = |stage: &mut Stage, on| {
        stage.meeting.world.desktop.shell_mut().clipboard.inputs.driven = on;
    };
    drives(&mut stage, true);
    let serial = stage.meeting.press();
    stage.meeting.world.desktop.shell_mut().brought_to(&surface);
    drives(&mut stage, false);
    for serial in [0, serial] {
        assert_eq!(stage.opens(serial), [PaneTold::State(State::NotNow)]);
    }
}

#[test]
fn the_person_s_yes_to_the_question_opens_one_terminal() {
    let mut stage = Stage::that(Stands::NotAsked);
    let serial = stage.meeting.press();
    stage.meeting.asks("terminal", serial);
    stage.meeting.world.answers(Spot::Button(0));
    stage.meeting.bundled_says(state(Permission::Terminal, Stands::Granted));
    stage.meeting.world.desktop.take_says();
    assert_eq!(stage.opens(0), [PaneTold::State(State::Opening)]);
    let start = stage.starts().remove(0);
    stage.meeting.world.desktop.app_started(start, Err("there is no terminal"));
    assert_eq!(stage.told(), [PaneTold::State(State::Failed)]);
    assert_eq!(stage.opens(0), [PaneTold::State(State::NotNow)]);
}

#[test]
fn none_opens_without_the_permission_or_something_the_person_did() {
    for stands in [Stands::Undeclared, Stands::NotAsked, Stands::Denied] {
        let mut stage = Stage::that(stands);
        let serial = stage.meeting.press();
        assert_eq!(stage.opens(serial), [PaneTold::State(State::NotAllowed)], "{stands:?}");
        assert!(stage.starts().is_empty());
    }
    let mut stage = Stage::that(Stands::Granted);
    let serial = stage.meeting.press();
    for wrong in [0, serial.wrapping_add(1000)] {
        assert_eq!(stage.opens(wrong), [PaneTold::State(State::NotNow)]);
    }
    // On a busy computer a press may be a second old before it is named.
    let in_time = (0..50).find_map(|_| {
        let serial = stage.meeting.press();
        (stage.opens(serial) == [PaneTold::State(State::Opening)]).then_some(serial)
    });
    let serial = in_time.expect("a press opens one");
    let start = stage.starts().remove(0);
    stage.meeting.world.desktop.app_started(start, Err("there is no terminal"));
    assert_eq!(stage.told(), [PaneTold::State(State::Failed)]);
    // One press is one Terminal, though that one never came.
    assert_eq!(stage.opens(serial), [PaneTold::State(State::NotNow)]);
    assert!(stage.starts().is_empty());
}
