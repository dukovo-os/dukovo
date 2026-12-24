// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person at a terminal reads of a hardware profile before it may
//! be sent (ADR 0750): the parts by number, what was left out by itself,
//! what is never sent, and the exact text, in the pager, and then one key.
//!
//! | key | does                                             |
//! |-----|--------------------------------------------------|
//! | `S` | sends the text on the screen                     |
//! | `L` | leaves a part out, or puts it back, by number    |
//! | `P` | marks a device as having problems, or unmarks it |
//! | `W` | writes the text to a file                        |
//! | `Q` | quits                                            |
//!
//! Each change asks reportd for the text of the whole choice and shows it,
//! and a send names the draft and the hash of the text shown last, so that
//! what goes is what was read.

use std::fmt::Write as _;
use std::path::Path;

use super::{change, draft, send, short};
use crate::dumps;
use crate::notifyd;
use crate::reports::client::Client;
use crate::reports::command::{file_named, file_question, line, save_file};
use crate::reports::preview::{fill, press, sentence};
use crate::reports::profiles::{Choice, Drafted, Group, Part, Shared};
use crate::util::{self, Fail};

/// The name `W` proposes.
const FILE_NAME: &str = "profile.json";

/// The errors of a draft that ended or that another window changed: it is
/// drafted again to go on.
const ENDED: [&str; 2] = ["RPT-101", "RPT-102"];

/// The most of a name or a reason that is shown.
const SHOWN_MAX: usize = 200;

/// The keys of the preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Send,
    LeaveOut,
    Problems,
    Write,
    Quit,
}

impl Key {
    /// What `key` chooses, as upper or lower case.
    fn of(key: u8) -> Option<Key> {
        match key.to_ascii_uppercase() {
            b'S' => Some(Key::Send),
            b'L' => Some(Key::LeaveOut),
            b'P' => Some(Key::Problems),
            b'W' => Some(Key::Write),
            b'Q' => Some(Key::Quit),
            _ => None,
        }
    }
}

/// The person at the preview: the [`Terminal`], or a test's script.
pub(super) trait Person {
    /// Shows `screen` in the pager.
    fn read(&mut self, screen: &str) -> Result<(), Fail>;
    /// The next of the preview's keys.
    fn key(&mut self) -> Result<Key, Fail>;
    /// A line typed after `question`.
    fn line(&mut self, question: &str) -> Result<String, Fail>;
    fn say(&mut self, words: &str);
}

/// The person at this process's terminal.
pub(super) struct Terminal;

impl Person for Terminal {
    fn read(&mut self, screen: &str) -> Result<(), Fail> {
        dumps::page(screen.as_bytes())?;
        println!();
        Ok(())
    }

    fn key(&mut self) -> Result<Key, Fail> {
        press(key_lines(), "Press S, L, P, W or Q: ", Key::of)
    }

    fn line(&mut self, question: &str) -> Result<String, Fail> {
        line(question)
    }

    fn say(&mut self, words: &str) {
        println!("{words}");
    }
}

/// The sentence that names the keys.
fn key_lines() -> Vec<String> {
    let keys = [
        "S to send it",
        "L to leave out or put back a part",
        "P to mark or unmark one that has problems",
        "W to write it to a file",
    ];
    sentence(&keys, "or Q to quit: ")
}

/// Drafts a profile with what `choice` leaves in it, and shows it until a
/// key or `save` has it sent, saved or put away.
pub(super) fn share(
    client: &Client,
    mut choice: Choice,
    save: Option<&Path>,
    person: &mut dyn Person,
) -> Result<i32, Fail> {
    let mut drafted = draft(client)?;
    if choice != Choice::default() {
        drafted = change(client, drafted.draft, drafted.sha256, choice.clone())?;
    }
    if let Some(path) = save {
        save_file(path, &drafted.text)?;
        return Ok(0);
    }
    person.read(&screen(&drafted))?;
    loop {
        let key = person.key()?;
        let next = match key {
            Key::Send => {
                let shared = send(client, drafted.draft, drafted.sha256)?;
                person.say(&shared_words(&shared));
                return Ok(0);
            }
            Key::LeaveOut => {
                let numbers = typed(person, "Part to leave out or put back (a number): ")?;
                numbers.map(|numbers| Choice {
                    leave_out: toggled(&choice.leave_out, &numbers),
                    ..choice.clone()
                })
            }
            Key::Problems => {
                let numbers = typed(person, "Device to mark or unmark (a number): ")?;
                numbers.map(|numbers| Choice {
                    problems: toggled(&choice.problems, &numbers),
                    ..choice.clone()
                })
            }
            Key::Write => {
                let typed = person.line(&file_question(FILE_NAME))?;
                if let Some(path) = file_named(&typed, FILE_NAME) {
                    match save_file(&path, &drafted.text) {
                        Ok(()) => return Ok(0),
                        Err(why) => person.say(&why.message),
                    }
                }
                None
            }
            Key::Quit => {
                person.say("Nothing was sent or saved.");
                return Ok(0);
            }
        };
        let Some(next) = next else { continue };
        // A number that is not there is reportd's to refuse: the text and
        // the choice then stay as they were. A draft that ended has none.
        match change(client, drafted.draft.clone(), drafted.sha256.clone(), next.clone()) {
            Ok(changed) => {
                drafted = changed;
                choice = next;
                person.read(&screen(&drafted))?;
            }
            Err(why) if ENDED.iter().any(|id| why.message.contains(id)) => return Err(why),
            Err(why) => person.say(&why.message),
        }
    }
}

/// The numbers typed after `question`, separated by commas or blanks; none
/// when nothing was typed, or something that is no number.
fn typed(person: &mut dyn Person, question: &str) -> Result<Option<Vec<u32>>, Fail> {
    let text = person.line(question)?;
    let mut numbers = Vec::new();
    for word in util::list(&text) {
        let Ok(number) = word.parse() else {
            person.say(&format!("'{}' is not a number", shown(word)));
            return Ok(None);
        };
        numbers.push(number);
    }
    Ok((!numbers.is_empty()).then_some(numbers))
}

/// `chosen` with each of `numbers` taken out if it was in, else put in.
fn toggled(chosen: &[u32], numbers: &[u32]) -> Vec<u32> {
    let mut chosen = chosen.to_vec();
    for number in numbers {
        match chosen.iter().position(|one| one == number) {
            Some(at) => {
                chosen.remove(at);
            }
            None => chosen.push(*number),
        }
    }
    chosen
}

/// What became of a profile that was sent.
fn shared_words(shared: &Shared) -> String {
    let id = short(&shared.id);
    match (&shared.waiting, &shared.counted_from) {
        (Some(why), _) => format!(
            "The profile waits to be sent: {}. reportd sends it later by itself, within a few \
             hours of when the server can be reached; \"hardware share list\" shows it.",
            shown(why)
        ),
        (None, Some(day)) => format!(
            "Sent profile {id}. It counts on dukovo.org/hardware from {}; \
             \"hardware share delete {id}\" removes it.",
            shown(day)
        ),
        (None, None) => format!("Sent profile {id}."),
    }
}

/// `text`, which a device or a server gave, with nothing in it that would
/// steer the terminal.
pub(super) fn shown(text: &str) -> String {
    notifyd::clean(text, SHOWN_MAX, false)
}

/// Adds `text` to `screen`, broken between words into lines that fit.
fn paragraph(screen: &mut String, text: &str) {
    for line in fill("", text.split(' ').map(|word| format!("{word} "))) {
        screen.push_str(line.trim_end());
        screen.push('\n');
    }
}

/// What the person reads in the pager: the parts, what was left out, what
/// is never sent, and the exact text.
fn screen(drafted: &Drafted) -> String {
    let mut screen = String::new();
    paragraph(
        &mut screen,
        &format!("This is everything that will be sent to {}.", shown(&drafted.server)),
    );
    let groups = [
        (Group::Device, "Devices"),
        (Group::PluggedIn, "Plugged-in USB devices"),
        (Group::Disk, "Disks"),
        (Group::Monitor, "Monitors"),
    ];
    for (group, title) in groups {
        let parts: Vec<&Part> = drafted.parts.iter().filter(|p| p.group == group).collect();
        if parts.is_empty() {
            continue;
        }
        let _ = writeln!(screen, "\n{title}");
        if group == Group::PluggedIn {
            paragraph(
                &mut screen,
                "Plugged-in devices can say something about you, such as a medical or \
                 assistive device. Leave out any you'd rather not share.",
            );
        }
        for part in parts {
            add_part(&mut screen, part);
        }
    }
    add_left_out(&mut screen, drafted);
    screen.push('\n');
    paragraph(
        &mut screen,
        "Never sent: your name or this machine's, network or MAC addresses, Wi-Fi networks, \
         serial numbers, files, logs, or anything you type.",
    );
    paragraph(
        &mut screen,
        "Nothing ties this profile to you or to this machine. It gets a new random ID, the \
         server doesn't keep your address, and you can delete it here at any time. It counts \
         toward dukovo.org/hardware with the next count.",
    );
    let _ = write!(
        screen,
        "\nThe exact text that would be sent, {} bytes:\n\n{}",
        drafted.text.len(),
        drafted.text
    );
    screen
}

/// A part's number and name with what the person chose of it, and under
/// them what else is known of it.
fn add_part(screen: &mut String, part: &Part) {
    let _ = write!(screen, "{:>4}  {}", part.number, shown(&part.name));
    if part.count > 1 {
        let _ = write!(screen, " ({} of them)", part.count);
    }
    if part.problems {
        screen.push_str(", has problems");
    }
    if !part.included {
        screen.push_str(", left out");
    }
    screen.push('\n');
    let mut known: Vec<String> = [&part.class, &part.id].into_iter().flatten().cloned().collect();
    known.extend(part.driver.as_ref().map(|driver| format!("driver {driver}")));
    known.extend(part.state.as_deref().and_then(state_words).map(String::from));
    if known.is_empty() {
        return;
    }
    let _ = write!(screen, "      {}", shown(&known.join(", ")));
    if let Some(why) = &part.error {
        let _ = write!(screen, " ({})", shown(why));
    }
    screen.push('\n');
}

/// A device's state in words; none for one the system cannot tell.
fn state_words(state: &str) -> Option<&str> {
    match state {
        "no-driver" => Some("no driver"),
        "basic" => Some("the screen as the firmware set it up"),
        "not-told" => None,
        other => Some(other),
    }
}

/// What reportd left out of the profile by itself.
fn add_left_out(screen: &mut String, drafted: &Drafted) {
    let mut left_out = Vec::new();
    if !drafted.matched.is_empty() {
        left_out.push(format!(
            "Left out because it matched a serial number or a name on this machine: {}.",
            shown(&drafted.matched.join(", "))
        ));
    }
    match drafted.health {
        0 => {}
        1 => left_out.push("One device for personal health is left out.".into()),
        count => left_out.push(format!("{count} devices for personal health are left out.")),
    }
    match drafted.past_limits {
        0 => {}
        1 => left_out.push("One part is left out, as a profile holds no more.".into()),
        count => left_out.push(format!("{count} parts are left out, as a profile holds no more.")),
    }
    if !left_out.is_empty() {
        screen.push('\n');
    }
    for words in left_out {
        paragraph(screen, &words);
    }
}

#[cfg(test)]
mod tests;
