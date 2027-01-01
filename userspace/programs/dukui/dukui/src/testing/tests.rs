// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `testing::run` on a component and on a model, each with commands written
//! as `#[derive(Commands)]` will write them.

use std::time::Duration;

use super::{TestApp, run, run_as, run_at, with_workers};
use crate::access::Role;
use crate::element::test_kind::boxed;
use crate::feedback::{Haptic, Sound};
use crate::layout::Edge;
use crate::pool::workers;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, DateTime, Element, Model, ModelCommands,
    ModelCx, Origin, PermissionKind, PermissionRequest, PermissionState, Priority, Shared, Text,
    col,
};

#[derive(Default)]
struct Draft {
    words: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum DraftCommand {
    Add(u64),
    Count,
    Stamp,
    Locked,
}

impl Commands for DraftCommand {
    fn id(&self) -> &'static str {
        match self {
            DraftCommand::Add(_) => "draft.add",
            DraftCommand::Count => "draft.count",
            DraftCommand::Stamp => "draft.stamp",
            DraftCommand::Locked => "draft.locked",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            DraftCommand::Count => Attributes::new().returns::<u64>(),
            DraftCommand::Stamp => Attributes::new().returns::<(DateTime, u64)>(),
            _ => Attributes::new(),
        }
    }

    fn in_range(&self) -> bool {
        !matches!(self, DraftCommand::Add(1_000..))
    }
}

impl ModelCommands for DraftCommand {
    type Model = Draft;
}

impl Model for Draft {
    type Command = DraftCommand;

    fn run(&mut self, command: DraftCommand, cx: &mut ModelCx<Draft>) {
        match command {
            DraftCommand::Add(words) => {
                self.words += words;
                cx.touched(words);
                cx.undo(DraftCommand::Add(0));
                cx.run_next(DraftCommand::Count);
            }
            DraftCommand::Count => cx.reply(self.words),
            DraftCommand::Stamp => {
                let stamp = (cx.now(), cx.new_id::<u64>());
                cx.reply(stamp);
            }
            DraftCommand::Locked => unreachable!("command_state refuses it"),
        }
    }

    fn command_state(&self, command: &DraftCommand) -> CommandState {
        match command {
            DraftCommand::Locked => CommandState::unavailable(Text::message("draft-locked")),
            _ => CommandState::available(),
        }
    }
}

struct Inspector {
    draft: Shared<Draft>,
}

#[derive(Clone, Debug, PartialEq)]
enum InspectorCommand {
    Grow,
    Search(String),
    Index,
    Fetched(u32),
    Trash,
    Export,
    Granted(PermissionState),
}

impl Commands for InspectorCommand {
    fn id(&self) -> &'static str {
        match self {
            InspectorCommand::Grow => "inspector.grow",
            InspectorCommand::Search(_) => "inspector.search",
            InspectorCommand::Index => "inspector.index",
            InspectorCommand::Fetched(_) => "inspector.fetched",
            InspectorCommand::Trash => "inspector.trash",
            InspectorCommand::Export => "inspector.export",
            InspectorCommand::Granted(_) => "inspector.granted",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Inspector {
    type Command = InspectorCommand;

    fn view(&self) -> Element<InspectorCommand> {
        boxed("inspector", Vec::new())
    }

    fn run(&mut self, command: InspectorCommand, cx: &mut Cx<Inspector>) {
        match command {
            InspectorCommand::Grow => {
                cx.send(&self.draft, DraftCommand::Add(3));
                cx.focus("title");
                cx.reveal("notes", 7_u64);
                cx.reveal("notes", 9_u64);
                cx.scroll_to("pane", Edge::Bottom);
                cx.scroll_to("pane", Edge::Top);
                cx.progress(0.25, Text::message("growing"));
            }
            InspectorCommand::Search(words) => {
                cx.spawn(async move { words.len() as u32 }, InspectorCommand::Fetched)
                    .replacing("search")
                    .priority(Priority::Interactive);
            }
            InspectorCommand::Index => {
                cx.spawn_blocking_with_progress(|_| 1_u32, InspectorCommand::Fetched)
                    .priority(Priority::Background);
                cx.spawn_compute(|| 2_u32, InspectorCommand::Fetched);
            }
            InspectorCommand::Fetched(_) | InspectorCommand::Granted(_) => {}
            InspectorCommand::Trash => {
                cx.offer_undo(Text::verbatim("Moved to the trash"));
                cx.play_sound(Sound::Trash);
                cx.haptic(Haptic::Alignment);
                cx.announce(Text::verbatim("Gone"));
            }
            InspectorCommand::Export => {
                cx.show_note(Text::verbatim("Exported"));
                let request = PermissionRequest::camera();
                let request = request.reason(Text::verbatim("To scan a page"));
                cx.request_permission(request, InspectorCommand::Granted);
            }
        }
    }
}

fn inspector() -> Inspector {
    Inspector { draft: Shared::new(Draft::default()) }
}

#[test]
fn a_model_gives_its_undo_step_reply_and_touched_keys() {
    let mut draft = Draft::default();

    let effects = run(&mut draft, DraftCommand::Add(4));

    assert_eq!(draft.words, 4);
    assert_eq!(effects.undo_step(), [DraftCommand::Add(0)]);
    assert_eq!(effects.touched::<u64>(), [4]);
    assert!(effects.touched::<u32>().is_empty());
    assert_eq!(effects.sent::<DraftCommand>(), [DraftCommand::Count], "run_next is recorded");
    assert_eq!(effects.reply::<u64>(), None);
    assert!(!effects.touched_all());

    let counted = run(&mut draft, DraftCommand::Count);
    assert_eq!(counted.reply::<u64>(), Some(4));
}

#[test]
fn a_command_gives_the_undo_it_offered_its_sounds_and_what_it_said() {
    let effects = run(&mut inspector(), InspectorCommand::Trash);
    assert_eq!(effects.undo_offer(), Some(Text::verbatim("Moved to the trash")));
    assert_eq!(effects.note(), None);
    assert_eq!(effects.sounds(), [Sound::Trash]);
    assert_eq!(effects.haptics(), [Haptic::Alignment]);
    assert_eq!(effects.announcements(), [Text::verbatim("Gone")]);
    assert!(effects.permission_requests().is_empty());
}

#[test]
fn a_command_gives_its_note_and_the_permissions_it_asked_for() {
    let effects = run(&mut inspector(), InspectorCommand::Export);
    assert_eq!(effects.note(), Some(Text::verbatim("Exported")));
    assert_eq!(effects.undo_offer(), None);
    assert_eq!(effects.permission_requests(), [PermissionKind::Camera]);
    let client = Origin::client("Terminal");
    let effects = run_as(client, &mut inspector(), InspectorCommand::Export);
    assert_eq!(effects.permission_requests(), [PermissionKind::Camera], "answered at once");
}

#[test]
#[should_panic(expected = "draft.locked is refused by command_state")]
fn a_refused_command_never_reaches_run() {
    run(&mut Draft::default(), DraftCommand::Locked);
}

#[test]
#[should_panic(expected = "draft.add carries a value outside its range")]
fn a_command_whose_value_is_outside_its_range_never_reaches_run() {
    run(&mut Draft::default(), DraftCommand::Add(1_000));
}

#[test]
fn a_component_gives_what_it_sent_and_asked_of_the_window() {
    let mut inspector = inspector();

    let effects = run(&mut inspector, InspectorCommand::Grow);

    assert_eq!(effects.sent::<DraftCommand>(), [DraftCommand::Add(3)]);
    assert!(effects.sent::<InspectorCommand>().is_empty());
    assert_eq!(effects.focus::<&str>(), Some("title"));
    assert_eq!(effects.focus::<u64>(), None);
    assert_eq!(effects.reveals::<u64>(), [7, 9]);
    assert_eq!(effects.scrolls_to::<&str>(), [("pane", Edge::Bottom), ("pane", Edge::Top)]);
    assert!(effects.scrolls_to::<u64>().is_empty());
    assert_eq!(effects.progress().len(), 1);
    assert_eq!(effects.progress()[0].fraction(), Some(0.25));
    assert_eq!(inspector.draft.get().words, 0, "what it sends is recorded, not run");
}

#[test]
fn a_task_asking_for_interactive_runs_as_user_initiated() {
    let mut inspector = inspector();

    let effects = run(&mut inspector, InspectorCommand::Search("plans".into()));

    let [task] = effects.tasks() else { panic!("one task: {effects:?}") };
    assert_eq!(task.key::<&str>(), Some("search"));
    assert_eq!(task.priority(), Priority::UserInitiated);
    assert!(!task.reports_progress());
}

#[test]
fn tasks_come_in_spawn_order_with_the_priority_asked_or_the_chains() {
    let mut inspector = inspector();

    let person = run(&mut inspector, InspectorCommand::Index);
    let app = run_as(Origin::App, &mut inspector, InspectorCommand::Index);

    let priorities = |effects: &super::Effects<InspectorCommand>| {
        effects.tasks().iter().map(super::SpawnedTask::priority).collect::<Vec<_>>()
    };
    assert_eq!(priorities(&person), [Priority::Background, Priority::UserInitiated]);
    assert_eq!(priorities(&app), [Priority::Background, Priority::Utility]);
    assert!(person.tasks()[0].reports_progress());
    assert!(!person.tasks()[1].reports_progress());
    assert_eq!(person.tasks()[1].key::<&str>(), None);
}

#[test]
fn the_clock_is_fixed_and_the_generator_seeded() {
    let (mut one, mut two) = (Draft::default(), Draft::default());
    let when: DateTime = "2026-03-01T09:30:00Z".parse().unwrap();
    let default: DateTime = "2026-12-12T12:00:00Z".parse().unwrap();

    let first = run_at(&mut one, DraftCommand::Stamp, when).reply::<(DateTime, u64)>().unwrap();
    let second = run(&mut two, DraftCommand::Stamp).reply::<(DateTime, u64)>().unwrap();
    let third = run(&mut two, DraftCommand::Stamp).reply::<(DateTime, u64)>().unwrap();

    assert_eq!(first.0, when);
    assert_eq!(second.0, default);
    assert_eq!(first.1, second.1, "every run draws the same first ID");
    assert_eq!(second, third);
}

#[test]
fn with_workers_sets_the_pool_size_for_its_closure_only() {
    let outside = workers();
    assert_eq!(with_workers(3, workers), 3);
    assert_eq!(with_workers(0, workers), 1, "a pool has one worker at least");
    assert_eq!(workers(), outside);
}

/// What `snapshot` panics with in an app that `set` turned from the default
/// look.
fn refusal_of_a_snapshot(set: fn(&mut TestApp)) -> String {
    let mut app = TestApp::showing(Inspector { draft: Shared::new(Draft::default()) });
    set(&mut app);
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.snapshot("never-written");
    }));
    let refused = refused.expect_err("the snapshot would be of another look");
    refused.downcast_ref::<&str>().map_or_else(
        || refused.downcast_ref::<String>().cloned().unwrap_or_default(),
        |words| (*words).to_owned(),
    )
}

#[test]
fn a_snapshot_after_a_look_was_set_names_snapshot_in() {
    for set in [(|app| app.set_text_size(200)) as fn(&mut TestApp), |app| {
        app.set_direction(dukui_text::Direction::RightToLeft);
    }] {
        let message = refusal_of_a_snapshot(set);
        assert!(message.contains("snapshot_in"), "{message}");
    }
}

/// A button that notes both clocks of its batch.
#[derive(Default)]
struct Watch {
    seen: Vec<(DateTime, Duration)>,
}

#[derive(Clone, Debug, PartialEq)]
struct Note;

impl Commands for Note {
    fn id(&self) -> &'static str {
        "watch.note"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Note"))
    }
}

impl Component for Watch {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        let spans = self.seen.windows(2).map(|two| (two[1].1 - two[0].1).as_secs());
        let spans: Vec<String> = spans.map(|seconds| seconds.to_string()).collect();
        col![crate::button(Note), crate::text(Text::data(&format!("spans {}", spans.join(" "))))]
    }

    fn run(&mut self, _: Note, cx: &mut Cx<Watch>) {
        self.seen.push((cx.now(), cx.steady()));
    }
}

#[test]
fn the_steady_clock_of_a_command_goes_on_by_the_test_s_advance_alone() {
    let mut app = TestApp::showing(Watch::default());
    app.click(Role::Button, "Note");
    app.advance(Duration::from_secs(3));
    app.click(Role::Button, "Note");
    // The wall's clock set back an hour takes no time from the other one.
    app.set_now("2020-01-01T00:00:00Z".parse().expect("an instant"));
    app.click(Role::Button, "Note");
    app.expect(Role::Label, "spans 3 0");
}
