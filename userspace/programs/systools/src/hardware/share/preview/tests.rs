// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;

use serde_json::json;

use super::super::tests::{line_of, reportd};
use super::*;
use crate::reports::preview::LINE_WIDTH;

/// A person who presses `keys` and types `lines`, and what they were shown
/// and told.
#[derive(Default)]
struct Script {
    keys: VecDeque<Key>,
    lines: VecDeque<String>,
    screens: Vec<String>,
    questions: Vec<String>,
    said: Vec<String>,
}

impl Script {
    fn new(keys: &[Key], lines: &[&str]) -> Script {
        Script {
            keys: keys.iter().copied().collect(),
            lines: lines.iter().map(|line| (*line).to_string()).collect(),
            ..Script::default()
        }
    }
}

impl Person for Script {
    fn read(&mut self, screen: &str) -> Result<(), Fail> {
        self.screens.push(screen.to_string());
        Ok(())
    }

    fn key(&mut self) -> Result<Key, Fail> {
        Ok(self.keys.pop_front().expect("another key was asked for"))
    }

    fn line(&mut self, question: &str) -> Result<String, Fail> {
        self.questions.push(question.to_string());
        Ok(self.lines.pop_front().expect("another line was asked for"))
    }

    fn say(&mut self, words: &str) {
        self.said.push(words.to_string());
    }
}

fn part(number: u32, group: Group, name: &str) -> Part {
    Part {
        number,
        group,
        name: name.into(),
        class: None,
        count: 1,
        id: None,
        driver: None,
        state: None,
        error: None,
        included: true,
        problems: false,
    }
}

fn device(number: u32, group: Group, name: &str, id: &str, state: &str) -> Part {
    Part {
        class: Some("Ethernet controller".into()),
        id: Some(id.into()),
        state: Some(state.into()),
        ..part(number, group, name)
    }
}

/// A draft whose text is `text`, with the hash `sha256`.
fn drafted(sha256: &str, text: &str) -> Drafted {
    Drafted {
        draft: "d1".into(),
        sha256: sha256.into(),
        server: "reports.dukovo.org".into(),
        text: text.into(),
        parts: vec![device(1, Group::Device, "A card", "8086:15b7", "working")],
        ..Drafted::default()
    }
}

/// A draft with parts of every group and everything that is left out.
fn whole_machine() -> Drafted {
    let card = Part {
        count: 2,
        driver: Some("e1000e".into()),
        problems: true,
        ..device(1, Group::Device, "Intel Corporation I219-LM", "8086:15b7", "working")
    };
    let radio = Part {
        driver: Some("iwl".into()),
        error: Some("no firmware file\x1b]0;x\x07".into()),
        ..device(2, Group::Device, "Evil\x1b[2J\nradio", "14c3:7961", "failed")
    };
    let bridge = device(3, Group::Device, "A bridge", "8086:a0b0", "not-told");
    let display = device(4, Group::Device, "A display", "8086:9a49", "basic");
    let key = Part {
        included: false,
        ..device(5, Group::PluggedIn, "A stick", "0781:5581", "no-driver")
    };
    let disk = Part { count: 3, ..part(6, Group::Disk, "Samsung SSD 990") };
    let monitor = part(7, Group::Monitor, "DELL U2723QE");
    Drafted {
        parts: vec![card, radio, bridge, display, key, disk, monitor],
        matched: vec!["board name".into(), "disk model".into()],
        health: 1,
        past_limits: 2,
        ..drafted("h1", "{\n  \"format\": \"dukovo-hardware-profile 1\"\n}\n")
    }
}

#[test]
fn the_screen_lists_each_part_what_was_left_out_and_the_exact_text() {
    assert_eq!(
        screen(&whole_machine()),
        "\
This is everything that will be sent to reports.dukovo.org.

Devices
   1  Intel Corporation I219-LM (2 of them), has problems
      Ethernet controller, 8086:15b7, driver e1000e, working
   2  Evil?[2J radio
      Ethernet controller, 14c3:7961, driver iwl, failed (no firmware file?]0;x?)
   3  A bridge
      Ethernet controller, 8086:a0b0
   4  A display
      Ethernet controller, 8086:9a49, the screen as the firmware set it up

Plugged-in USB devices
Plugged-in devices can say something about you, such as a medical or assistive
device. Leave out any you'd rather not share.
   5  A stick, left out
      Ethernet controller, 0781:5581, no driver

Disks
   6  Samsung SSD 990 (3 of them)

Monitors
   7  DELL U2723QE

Left out because it matched a serial number or a name on this machine: board
name, disk model.
One device for personal health is left out.
2 parts are left out, as a profile holds no more.

Never sent: your name or this machine's, network or MAC addresses, Wi-Fi
networks, serial numbers, files, logs, or anything you type.
Nothing ties this profile to you or to this machine. It gets a new random ID,
the server doesn't keep your address, and you can delete it here at any time.
It counts toward dukovo.org/hardware with the next count.

The exact text that would be sent, 44 bytes:

{
  \"format\": \"dukovo-hardware-profile 1\"
}
"
    );
}

#[test]
fn a_screen_names_no_group_and_nothing_left_out_that_is_not_there() {
    let shown = screen(&Drafted { health: 0, ..drafted("h1", "{}\n") });
    assert!(!shown.contains("Plugged-in") && !shown.contains("Disks"), "{shown}");
    assert!(!shown.contains("left out") && !shown.contains("Left out"), "{shown}");
    let more = screen(&Drafted { health: 3, past_limits: 1, ..drafted("h1", "{}\n") });
    assert!(more.contains("3 devices for personal health are left out.\n"), "{more}");
    assert!(more.contains("One part is left out, as a profile holds no more.\n"), "{more}");
}

#[test]
fn the_keys_are_read_in_either_case_and_named_in_lines_that_fit() {
    for (byte, key) in [
        (b'S', Key::Send),
        (b'L', Key::LeaveOut),
        (b'P', Key::Problems),
        (b'W', Key::Write),
        (b'Q', Key::Quit),
    ] {
        assert_eq!(Key::of(byte), Some(key));
        assert_eq!(Key::of(byte.to_ascii_lowercase()), Some(key));
    }
    assert_eq!(Key::of(b'\n'), None);
    assert_eq!(Key::of(b'C'), None);
    let lines = key_lines();
    assert_eq!(
        lines.concat(),
        "Press S to send it, L to leave out or put back a part, P to mark or unmark one \
         that has problems, W to write it to a file, or Q to quit: "
    );
    assert!(lines.iter().all(|line| line.trim_end().len() <= LINE_WIDTH));
}

#[test]
fn nothing_is_sent_before_s() {
    let (client, served) = reportd("quit", vec![line_of(&drafted("h1", "one\n"))]);
    let mut person = Script::new(&[Key::Quit], &[]);
    assert_eq!(share(&client, Choice::default(), None, &mut person).unwrap(), 0);
    assert_eq!(person.said, ["Nothing was sent or saved."]);
    assert_eq!(served.join().unwrap(), [json!({"ask": "profile"})]);
}

#[test]
fn each_change_sends_the_whole_choice_and_s_the_hash_of_the_text_on_the_screen() {
    let shared = Shared {
        id: "4f3a9c0e1122334455667788990011aa".into(),
        counted_from: Some("2026-12-02".into()),
        waiting: None,
    };
    let answers = vec![
        line_of(&drafted("h1", "one\n")),
        line_of(&drafted("h2", "two\n")),
        line_of(&drafted("h3", "three\n")),
        line_of(&drafted("h4", "four\n")),
        line_of(&shared),
    ];
    let (client, served) = reportd("change", answers);
    let keys = [Key::LeaveOut, Key::Problems, Key::LeaveOut, Key::Send];
    let mut person = Script::new(&keys, &["2, 3", "1", "2"]);
    assert_eq!(share(&client, Choice::default(), None, &mut person).unwrap(), 0);
    let change = |sha256: &str, leave_out: &[u32], problems: &[u32]| {
        json!({"ask": "profile-change", "draft": "d1", "sha256": sha256,
               "choice": {"leave_out": leave_out, "problems": problems}})
    };
    assert_eq!(
        served.join().unwrap(),
        [
            json!({"ask": "profile"}),
            change("h1", &[2, 3], &[]),
            change("h2", &[2, 3], &[1]),
            change("h3", &[3], &[1]),
            json!({"ask": "profile-send", "draft": "d1", "sha256": "h4"}),
        ]
    );
    assert_eq!(person.screens.len(), 4);
    assert!(person.screens[3].ends_with("\n\nfour\n"), "{}", person.screens[3]);
    assert_eq!(
        person.questions,
        [
            "Part to leave out or put back (a number): ",
            "Device to mark or unmark (a number): ",
            "Part to leave out or put back (a number): ",
        ]
    );
    assert_eq!(
        person.said,
        ["Sent profile 4f3a9c0e. It counts on dukovo.org/hardware from 2026-12-02; \
          \"hardware share delete 4f3a9c0e\" removes it."]
    );
}

#[test]
fn a_number_that_is_not_there_keeps_the_text_and_the_choice() {
    let answers = vec![
        line_of(&drafted("h1", "one\n")),
        r#"{"error":"there is no part 9 in this profile"}"#.into(),
        line_of(&Shared {
            id: "0011".into(),
            counted_from: None,
            waiting: Some("the server did not answer".into()),
        }),
    ];
    let (client, served) = reportd("no-part", answers);
    let keys = [Key::LeaveOut, Key::Problems, Key::LeaveOut, Key::Send];
    let mut person = Script::new(&keys, &["9", "", "x"]);
    assert_eq!(share(&client, Choice::default(), None, &mut person).unwrap(), 0);
    let requests = served.join().unwrap();
    assert_eq!(requests[2], json!({"ask": "profile-send", "draft": "d1", "sha256": "h1"}));
    assert_eq!(person.screens.len(), 1);
    assert_eq!(
        person.said,
        [
            "there is no part 9 in this profile",
            "'x' is not a number",
            "The profile waits to be sent: the server did not answer. reportd sends it later by \
             itself, within a few hours of when the server can be reached; \"hardware share \
             list\" shows it.",
        ]
    );
}

#[test]
fn a_send_reportd_refuses_ends_with_its_words() {
    let refusal = "This machine's reports server does not take hardware profiles (RPT-106)";
    let answers = vec![line_of(&drafted("h1", "one\n")), format!("{{\"error\":\"{refusal}\"}}")];
    let (client, served) = reportd("not-taken", answers);
    let mut person = Script::new(&[Key::Send], &[]);
    let fail = share(&client, Choice::default(), None, &mut person).unwrap_err();
    assert_eq!(fail.message, refusal);
    served.join().unwrap();
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hardware-preview-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn save_writes_the_text_with_the_choice_made_shows_nothing_and_sends_nothing() {
    let dir = folder("save");
    let file = dir.join("profile.json");
    let answers = vec![line_of(&drafted("h1", "one\n")), line_of(&drafted("h2", "two\n"))];
    let (client, served) = reportd("save", answers);
    let choice = Choice { leave_out: vec![1], problems: Vec::new() };
    let mut person = Script::default();
    assert_eq!(share(&client, choice, Some(&file), &mut person).unwrap(), 0);
    assert_eq!(fs::read_to_string(&file).unwrap(), "two\n");
    assert!(person.screens.is_empty());
    assert_eq!(served.join().unwrap().len(), 2);

    let (client, served) = reportd("save-over", vec![line_of(&drafted("h1", "three\n"))]);
    let fail = share(&client, Choice::default(), Some(&file), &mut person).unwrap_err();
    assert!(fail.message.contains("the file exists already"), "{}", fail.message);
    assert_eq!(fs::read_to_string(&file).unwrap(), "two\n");
    served.join().unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn w_writes_the_text_on_the_screen_and_asks_again_when_it_cannot() {
    let dir = folder("write");
    let there = dir.join("there");
    fs::write(&there, "kept").unwrap();
    let new = dir.join("new");
    let (client, served) = reportd("write", vec![line_of(&drafted("h1", "one\n"))]);
    let keys = [Key::Write, Key::Write, Key::Write];
    let mut person = Script::new(&keys, &["-", there.to_str().unwrap(), new.to_str().unwrap()]);
    assert_eq!(share(&client, Choice::default(), None, &mut person).unwrap(), 0);
    assert_eq!(fs::read_to_string(&new).unwrap(), "one\n");
    assert_eq!(fs::read_to_string(&there).unwrap(), "kept");
    assert_eq!(
        person.questions[0],
        "File name (profile.json when you press Enter, - to go back): "
    );
    assert!(person.said[0].contains("the file exists already"), "{:?}", person.said);
    served.join().unwrap();
    fs::remove_dir_all(&dir).unwrap();
}
