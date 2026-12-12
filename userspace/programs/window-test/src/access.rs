// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test access`: a window that says what it holds, for the
//! boot test of the desktop's screen reader (ADRs 0880 to 0885).
//!
//! The window holds two buttons, a list of two files, and a field for
//! a passphrase. The field is protected: a reader says that it is
//! there, and never what it holds. The program draws none of them. It
//! tells the window server of them once a reader listens
//! (dukovo-accessibility(7)), and keeps a focus of its own among them:
//!
//! `access` describes the window in version 1 of the protocol, as a
//! program written for it does. `access v2` describes it in version 2,
//! where the window server speaks it, with more in it: a heading with
//! its level, a slider with its range that takes increment and
//! decrement, a delete button with a description, and the rows in view
//! of a list of a million, one of which has a place in the whole list
//! and two commands. The first whole tree is long enough to go in
//! several pieces of 4096 bytes.
//!
//! | Key | The program |
//! |---|---|
//! | Tab | moves its focus to the next thing, and from the last to the first; in version 2 it goes to the slider, the row, the delete button, and then the rest |
//! | Enter | presses the thing its focus is on |
//! | Escape | closes its window, and passes |
//!
//! What a reader asks of a thing is done as a program does it: the
//! focus goes to a thing that is to have it, and a button that is
//! pressed has the reader say so (`say`). In version 2 the slider's
//! value moves by its step on increment and decrement, and is sent
//! again; a command that is run has the reader say that it is done.
//!
//! A person starts the program in a terminal of their desktop, so its
//! output is that terminal's, which a reader reads. It says its lines
//! in the system's log ([`crate::say_in_log`]):
//!
//! | Line | When |
//! |---|---|
//! | `step shown.` | its window shows and has the keys |
//! | `step described.` | a reader listens, and was sent all the window holds |
//! | `step pieces-N.` | in version 2, the first whole tree went in N pieces, before `described` |
//! | `step focus-N.` | its focus came to the thing of the number N |
//! | `step asked-WHAT-N.` | a reader asked WHAT (`focus`, `press`, `show`, `increment`, `decrement`, `expand`, `collapse` or `show-menu`) of the thing N |
//! | `step asked-WHAT-N-ARGUMENT.` | a reader asked WHAT (`set-value`, `set-selection` or `run`) of the thing N, with its argument: `asked-run-136-task.pin` |

use std::time::Duration;

use display_pattern::said::Said;
use reading::tree::{Action as Takes, Command, Node, Range, Role, Say, State, Update};
use window_protocols::accessibility::Action;
use window_test::{Asked, Client, Heard, Open, Outcome};

use crate::{PATIENCE, say, say_in_log};

/// What the kernel starts each of the program's lines in the log with.
const THREAD: &str = "desktop-reader";

/// The window's title, the size of its own pixels where the window
/// server leaves that to the program, and the seed of its picture.
const TITLE: &str = "Reader test";
const OWN: (u32, u32) = (320, 240);
const SEED: u32 = 5;

/// The Linux codes of the keys the window takes.
const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;
const KEY_ENTER: u32 = 28;

/// The numbers of the things the window holds.
const WINDOW: u32 = 1;
const SAVE: u32 = 2;
const CANCEL: u32 = 3;
const FILES: u32 = 4;
const FIRST: u32 = 5;
const SECOND: u32 = 6;
const PASSPHRASE: u32 = 7;

/// The numbers of the things version 2 adds.
const HEADING: u32 = 8;
const VOLUME: u32 = 9;
const DELETE: u32 = 10;
/// The number of the first of the rows in view of the list of a
/// million, which is the row of the number [`ROW_FIRST`] plus its
/// place less one.
const ROW_FIRST: u32 = 100;

/// How many rows of the list are in view: enough that the first whole
/// tree is longer than a piece.
const ROWS: u32 = 100;

/// How many rows the list holds in all.
const ROWS_ALL: u32 = 1_000_000;

/// The place in the whole list of the row that has commands, and its
/// number.
const TASK_AT: u32 = 37;
const TASK: u32 = ROW_FIRST + TASK_AT - 1;

/// The commands of the row that has them: the ID and the name of each.
const COMMANDS: [(&str, &str); 2] = [("task.pin", "Pin"), ("task.share", "Share")];

/// What the delete button's description says.
const DESCRIPTION: &str = "Moves the file to the bin";

/// The slider's range: how far a step goes, and where it starts.
const VOLUME_STEP: f64 = 5.0;
const VOLUME_AT: f64 = 40.0;
const VOLUME_MOST: f64 = 100.0;

/// The size of the pieces the first whole tree is sent in, where the
/// window server takes pieces.
const PIECE: usize = 4096;

/// The things the focus goes through, in their order.
const ORDER: [u32; 5] = [SAVE, CANCEL, FIRST, SECOND, PASSPHRASE];

/// The things the focus goes through when the window is described in
/// version 2, in their order.
const ORDER_V2: [u32; 8] = [SAVE, VOLUME, TASK, DELETE, CANCEL, FIRST, SECOND, PASSPHRASE];

/// What the protected field holds. The boot test finds it nowhere in
/// the log, where the reader's every word is.
const SECRET: &str = "never-said-8841";

/// How long the program waits for the window server to say something.
/// Everything it acts on comes from there, so nothing is lost by
/// waiting long.
const PAUSE: Duration = Duration::from_secs(5);

/// The slider's node, with its value at `now`.
fn volume(now: f64) -> Node {
    Node {
        id: VOLUME,
        role: Role::Slider,
        name: "Volume".to_owned(),
        range: Some(Range { min: 0.0, max: VOLUME_MOST, step: Some(VOLUME_STEP), now: Some(now) }),
        actions: vec![Takes::Increment, Takes::Decrement],
        ..Node::default()
    }
}

/// The nodes version 2 adds to the window, with the slider's value at
/// `now`: the heading, the slider, the delete button, and the rows of
/// the list that are in view.
fn nodes_of_version_2(now: f64) -> Vec<Node> {
    let mut nodes = vec![
        Node {
            level: Some(2),
            ..Node {
                id: HEADING,
                role: Role::Heading,
                name: "Your files".to_owned(),
                ..Node::default()
            }
        },
        volume(now),
        Node {
            id: DELETE,
            role: Role::Button,
            name: "Delete".to_owned(),
            description: DESCRIPTION.to_owned(),
            ..Node::default()
        },
    ];
    for place in 1..=ROWS {
        let name = if place == TASK_AT { "Pay rent".to_owned() } else { format!("Task {place}") };
        let commands = COMMANDS.iter().filter(|_| place == TASK_AT);
        nodes.push(Node {
            id: ROW_FIRST + place - 1,
            role: Role::Item,
            name,
            set: Some([place, ROWS_ALL]),
            commands: commands
                .map(|(id, name)| Command { id: (*id).into(), name: (*name).into() })
                .collect(),
            ..Node::default()
        });
    }
    nodes
}

/// Everything the window holds, in version 2 where `now` has the
/// slider's value, and in version 1 where it has none.
fn nodes(now: Option<f64>) -> Vec<Node> {
    let node = |id, role, name: &str| Node { id, role, name: name.to_owned(), ..Node::default() };
    let mut children = vec![SAVE, CANCEL, FILES, PASSPHRASE];
    let mut files = vec![FIRST, SECOND];
    let mut more = Vec::new();
    if let Some(now) = now {
        children = vec![SAVE, CANCEL, HEADING, FILES, PASSPHRASE, VOLUME, DELETE];
        more = nodes_of_version_2(now);
        files.extend(more.iter().filter(|node| node.role == Role::Item).map(|node| node.id));
    }
    let mut nodes = vec![
        Node { children, ..node(WINDOW, Role::Window, TITLE) },
        node(SAVE, Role::Button, "Save"),
        node(CANCEL, Role::Button, "Cancel"),
        Node { count: now.map(|_| ROWS_ALL), children: files, ..node(FILES, Role::List, "Files") },
        node(FIRST, Role::Item, "a.txt"),
        node(SECOND, Role::Item, "b.txt"),
        Node {
            states: vec![State::Protected],
            value: SECRET.to_owned(),
            ..node(PASSPHRASE, Role::Field, "Passphrase")
        },
    ];
    nodes.extend(more);
    nodes
}

/// What the program keeps of its window for a reader.
#[derive(Debug)]
struct Held {
    /// The thing its focus is on.
    focus: u32,
    /// Whether a reader was sent all the window holds, and the focus
    /// it was last told.
    sent: bool,
    told: u32,
    /// Words the reader is to say that it was not sent yet.
    owed: Vec<Say>,
    /// Whether the window is described in version 2.
    version_2: bool,
    /// The slider's value, and whether the reader was not yet sent it.
    volume: f64,
    moved: bool,
}

impl Held {
    fn new(version_2: bool) -> Held {
        let sent = false;
        let told = SAVE;
        Held {
            focus: SAVE,
            sent,
            told,
            owed: Vec::new(),
            version_2,
            volume: VOLUME_AT,
            moved: false,
        }
    }

    /// The things the focus goes through, in their order.
    fn order(&self) -> &'static [u32] {
        if self.version_2 { &ORDER_V2 } else { &ORDER }
    }

    /// Everything the window holds.
    fn nodes(&self) -> Vec<Node> {
        nodes(self.version_2.then_some(self.volume))
    }

    /// Moves the focus to the thing after the one it is on.
    fn step(&mut self) {
        let order = self.order();
        let at = order.iter().position(|id| *id == self.focus).unwrap_or(0);
        self.focus = order[(at + 1) % order.len()];
    }

    /// Presses the thing `id`: a button says that it was.
    fn press(&mut self, id: u32) {
        let pressed =
            self.nodes().into_iter().find(|node| node.id == id && node.role == Role::Button);
        if let Some(button) = pressed {
            self.owed.push(Say { text: format!("{} pressed", button.name), now: false });
        }
    }

    /// Moves the slider's value `steps` steps, which is `-1` for a step
    /// down, and not out of its range.
    fn slide(&mut self, steps: f64) {
        self.volume = (self.volume + steps * VOLUME_STEP).clamp(0.0, VOLUME_MOST);
        self.moved = true;
    }

    /// Runs the command of the ID `command` of the row `id`: the
    /// reader is told that it is done.
    fn run(&mut self, id: u32, command: &str) {
        let name = COMMANDS.iter().find(|(known, _)| *known == command).map(|(_, name)| *name);
        if let Some(name) = name.filter(|_| id == TASK) {
            self.owed.push(Say { text: format!("{name} done"), now: false });
        }
    }

    /// Does what a reader asked of the thing `id`, with `argument`.
    fn asked(&mut self, id: u32, action: Action, argument: &str) {
        match action {
            Action::Focus if self.order().contains(&id) => self.focus = id,
            Action::Press => self.press(id),
            Action::Increment if self.version_2 && id == VOLUME => self.slide(1.0),
            Action::Decrement if self.version_2 && id == VOLUME => self.slide(-1.0),
            Action::Run if self.version_2 => self.run(id, argument),
            // Nothing is drawn, so nothing scrolls into sight, and
            // nothing here takes a value, has children to show, or
            // has a menu to open.
            _ => {}
        }
    }

    /// What a reader is to be sent now, where `wanted` says whether
    /// one listens: all the window holds the first time, and from then
    /// on where the focus is, the slider's value and what is to be said.
    fn update(&mut self, wanted: bool) -> Option<Update> {
        if !wanted {
            // Whoever listens next is sent everything, and none of
            // what was to be said to the one before.
            (self.sent, self.owed) = (false, Vec::new());
            return None;
        }
        let say = std::mem::take(&mut self.owed);
        let whole = !std::mem::replace(&mut self.sent, true);
        let moved = whole || self.focus != self.told;
        let slid = std::mem::take(&mut self.moved) && !whole;
        self.told = self.focus;
        if !moved && !slid && say.is_empty() {
            return None;
        }
        let nodes = match (whole, slid) {
            (true, _) => self.nodes(),
            (false, true) => vec![volume(self.volume)],
            (false, false) => Vec::new(),
        };
        Some(Update {
            root: whole.then_some(WINDOW),
            focus: moved.then_some(self.focus),
            nodes,
            say,
        })
    }
}

/// The side the window's own pixels have, where the window server asks
/// for `asked` and 0 leaves the side to the program.
fn side(asked: i32, own: u32) -> u32 {
    u32::try_from(asked).ok().filter(|side| *side > 0).unwrap_or(own)
}

/// What the lines in the log call `action`.
fn named(action: Action) -> &'static str {
    match action {
        Action::Focus => "focus",
        Action::Press => "press",
        Action::Show => "show",
        Action::SetValue => "set-value",
        Action::Increment => "increment",
        Action::Decrement => "decrement",
        Action::Expand => "expand",
        Action::Collapse => "collapse",
        Action::SetSelection => "set-selection",
        Action::ShowMenu => "show-menu",
        Action::Run => "run",
    }
}

/// Shows the window and serves it until Escape or its close button.
pub fn run(version_2: bool) -> Outcome {
    say_in_log(THREAD)?;
    let mut client = Client::of_environment()?;
    client.open(Open::default())?;
    client.title(TITLE)?;
    let (width, height, _) = client.asked();
    client.show((side(width, OWN.0), side(height, OWN.1)), SEED)?;
    client.wait(PATIENCE, |heard| (*heard == Heard::Keyboard(true)).then_some(()))?;
    // A program of version 1 describes its window as one does.
    if version_2 {
        client.describe()?;
    } else {
        client.describe_in(1)?;
    }
    say(&Said::Step("shown".to_owned()));
    let mut held = Held::new(version_2 && client.takes_parts()?);
    loop {
        let before = held.focus;
        for heard in client.take_heard() {
            match heard {
                Heard::Size { width, height, .. } => {
                    client.show((side(width, OWN.0), side(height, OWN.1)), SEED)?;
                }
                Heard::Key { code: KEY_TAB, pressed: true } => held.step(),
                Heard::Key { code: KEY_ENTER, pressed: true } => held.press(held.focus),
                Heard::Key { code: KEY_ESC, pressed: true } | Heard::Close => return Ok(()),
                _ => {}
            }
        }
        let (wanted, asked) = client.described_now()?;
        for Asked { node: id, action, argument } in asked {
            let with = if argument.is_empty() { String::new() } else { format!("-{argument}") };
            say(&Said::Step(format!("asked-{}-{id}{with}", named(action))));
            held.asked(id, action, &argument);
        }
        if held.focus != before {
            say(&Said::Step(format!("focus-{}", held.focus)));
        }
        let whole = wanted && !held.sent;
        if let Some(update) = held.update(wanted) {
            let update =
                String::from_utf8(update.written()).map_err(|err| format!("the update: {err}"))?;
            if whole && held.version_2 {
                // The first tree goes in pieces, as a toolkit's long
                // one does.
                client.update_in_pieces(&update, PIECE)?;
                say(&Said::Step(format!("pieces-{}", update.len().div_ceil(PIECE))));
            } else {
                client.update(&update, None)?;
            }
        }
        if whole {
            say(&Said::Step("described".to_owned()));
        }
        client.listen(PAUSE)?;
    }
}

#[cfg(test)]
mod tests {
    use reading::tree::Tree;

    use super::*;

    #[test]
    fn a_reader_is_sent_everything_once_and_then_the_focus_and_what_to_say() {
        let mut held = Held::new(false);
        // Nobody listens: nothing is built, whatever happens.
        held.step();
        held.press(CANCEL);
        assert_eq!(held.update(false), None);
        let whole = held.update(true).unwrap();
        assert_eq!((whole.root, whole.focus, whole.nodes.len()), (Some(WINDOW), Some(CANCEL), 7));
        // What was pressed before the reader listened is not said.
        assert!(whole.say.is_empty());
        assert_eq!(held.update(true), None);
        held.step();
        let moved = held.update(true).unwrap();
        assert_eq!((moved.root, moved.focus, moved.nodes.len()), (None, Some(FIRST), 0));
        held.press(SAVE);
        let said = held.update(true).unwrap();
        assert_eq!(said.focus, None);
        assert_eq!(said.say, [Say { text: "Save pressed".to_owned(), now: false }]);
        // Another reader is sent everything again.
        assert_eq!(held.update(false), None);
        assert_eq!(held.update(true).unwrap().nodes.len(), 7);
    }

    #[test]
    fn the_focus_goes_around_the_things_and_where_a_reader_asks() {
        let mut held = Held::new(false);
        let mut went = Vec::new();
        for _ in 0..ORDER.len() {
            held.step();
            went.push(held.focus);
        }
        assert_eq!(went, [CANCEL, FIRST, SECOND, PASSPHRASE, SAVE]);
        held.asked(SECOND, Action::Focus, "");
        assert_eq!(held.focus, SECOND);
        // The list and the window take no focus, and nothing scrolls.
        held.asked(FILES, Action::Focus, "");
        held.asked(SAVE, Action::Show, "");
        assert_eq!((held.focus, held.owed.len()), (SECOND, 0));
        // A button says it was pressed, and a file does not.
        held.asked(CANCEL, Action::Press, "");
        held.asked(FIRST, Action::Press, "");
        assert_eq!(held.owed, [Say { text: "Cancel pressed".to_owned(), now: false }]);
        // A program of version 1 has no slider to move and no command.
        held.asked(VOLUME, Action::Increment, "");
        held.asked(TASK, Action::Run, "task.pin");
        assert_eq!((held.volume, held.owed.len()), (VOLUME_AT, 1));
    }

    #[test]
    fn the_window_is_a_tree_a_reader_reads_with_the_field_protected() {
        let mut tree = Tree::default();
        let update = Update::read(&Held::new(false).update(true).unwrap().written()).unwrap();
        tree.apply(update);
        assert_eq!(tree.order(), [WINDOW, SAVE, CANCEL, FILES, FIRST, SECOND, PASSPHRASE]);
        assert_eq!(tree.focus().map(|node| node.name.as_str()), Some("Save"));
        let said = reading::says::of(&tree, PASSPHRASE);
        assert!(said.contains("Passphrase") && !said.contains(SECRET), "{said}");
    }

    /// The tree a reader keeps of the first update of a window of
    /// version 2, and the update's length.
    fn tree_of_version_2() -> (Tree, usize) {
        let written = Held::new(true).update(true).unwrap().written();
        let mut tree = Tree::default();
        tree.apply(Update::read(&written).unwrap());
        (tree, written.len())
    }

    #[test]
    fn a_window_of_version_2_has_the_words_of_version_2_and_is_sent_in_pieces() {
        let (tree, length) = tree_of_version_2();
        assert!(length > PIECE, "{length}");
        assert_eq!(reading::says::of(&tree, HEADING), "Your files, heading level 2");
        assert_eq!(reading::says::of(&tree, VOLUME), "Volume, slider, 40");
        assert_eq!(reading::says::of(&tree, FILES), "Files, list, 1,000,000 items");
        assert_eq!(reading::says::of(&tree, TASK), "Pay rent, 37 of 1,000,000");
        assert_eq!(reading::says::of(&tree, ROW_FIRST), "Task 1, 1 of 1,000,000");
        assert_eq!(reading::says::of(&tree, DELETE), "Delete, button, Moves the file to the bin");
        let task = tree.node(TASK).unwrap();
        assert_eq!(
            task.commands.iter().map(|command| &command.id[..]).collect::<Vec<_>>(),
            ["task.pin", "task.share"]
        );
        let slider = tree.node(VOLUME).unwrap();
        assert_eq!(slider.actions, [Takes::Increment, Takes::Decrement]);
    }

    #[test]
    fn the_focus_of_version_2_goes_through_what_it_adds_first() {
        let mut held = Held::new(true);
        let mut went = Vec::new();
        for _ in 0..ORDER_V2.len() {
            held.step();
            went.push(held.focus);
        }
        assert_eq!(went, [VOLUME, TASK, DELETE, CANCEL, FIRST, SECOND, PASSPHRASE, SAVE]);
        held.asked(DELETE, Action::Press, "");
        assert_eq!(held.owed, [Say { text: "Delete pressed".to_owned(), now: false }]);
    }

    #[test]
    fn the_slider_moves_by_its_step_within_its_range_and_is_sent_again() {
        let mut held = Held::new(true);
        held.update(true).unwrap();
        held.asked(VOLUME, Action::Increment, "");
        let slid = held.update(true).unwrap();
        assert_eq!((slid.root, slid.focus, slid.nodes.len()), (None, None, 1));
        assert_eq!(slid.nodes[0].range.and_then(|range| range.now), Some(45.0));
        held.asked(VOLUME, Action::Decrement, "");
        held.asked(VOLUME, Action::Decrement, "");
        let slid = held.update(true).unwrap();
        assert_eq!(slid.nodes[0].range.and_then(|range| range.now), Some(35.0));
        // It is sent once for each time it moved.
        assert_eq!(held.update(true), None);
        for _ in 0..30 {
            held.asked(VOLUME, Action::Increment, "");
        }
        assert_eq!(held.volume, VOLUME_MOST);
        for _ in 0..30 {
            held.asked(VOLUME, Action::Decrement, "");
        }
        assert_eq!(held.volume, 0.0);
    }

    #[test]
    fn a_command_that_is_run_is_said_to_be_done_and_another_row_has_none() {
        let mut held = Held::new(true);
        held.update(true).unwrap();
        held.asked(TASK, Action::Run, "task.share");
        assert_eq!(held.owed, [Say { text: "Share done".to_owned(), now: false }]);
        held.asked(ROW_FIRST, Action::Run, "task.pin");
        held.asked(TASK, Action::Run, "task.unknown");
        assert_eq!(held.owed.len(), 1);
    }
}
