// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a widget of an app's own tells the screen reader, by a volume bar.

use dukui::access::{Action, Node, Politeness, Role, State, TextRun};
use dukui::layout::{Rect, Size};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::Token;
use dukui::testing::TestApp;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
    value_command,
};
use dukui::{SetsValue, Uses};

use crate::shown;

/// The loudest level.
const LOUDEST: u8 = 10;

/// A bar of the volume: the element half of the widget.
struct Level<C> {
    value: u8,
    command: C,
}

fn level<C: SetsValue<u8>>(value: u8, make: impl Fn(u8) -> C) -> Level<C> {
    Level { value, command: value_command(value, make) }
}

impl<V: Uses<C>, C: SetsValue<u8>> IntoElement<V> for Level<C> {
    fn into_element(self) -> Element<V> {
        LevelWidget::element(self)
    }
}

struct LevelWidget<C> {
    value: u8,
    command: C,
}

impl<C: SetsValue<u8>> Widget<C> for LevelWidget<C> {
    type Element = Level<C>;

    fn build(element: &Level<C>, _cx: &mut BuildCx<'_>) -> Self {
        LevelWidget { value: element.value, command: element.command.clone() }
    }

    fn update(&mut self, element: &Level<C>, cx: &mut UpdateCx<'_>) {
        if self.value != element.value {
            self.value = element.value;
            cx.repaint();
            cx.accessibility_changed();
        }
        self.command = element.command.clone();
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(200.0, 24.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let filled = bounds.width() * f64::from(self.value) / f64::from(LOUDEST);
        painter.fill(&bounds, cx.color(Token::Muted));
        let part = Rect::new(bounds.origin, Size::new(filled, bounds.height()));
        painter.fill(&part, cx.color(Token::Accent));
    }

    fn focusable(&self) -> bool {
        true
    }

    // ANCHOR: Action
    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        let value = match event {
            Event::Action(Action::Increment) => self.value.saturating_add(1).min(LOUDEST),
            Event::Action(Action::Decrement) => self.value.saturating_sub(1),
            _ => return Handled::No,
        };
        cx.send(self.command.clone().with_value(value));
        Handled::Yes
    }
    // ANCHOR_END: Action

    // ANCHOR: Node
    // ANCHOR: State
    fn accessibility(&self, cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Slider);
        node.set_name(cx.label(&self.command));
        node.set_value(f64::from(self.value), 0.0..=f64::from(LOUDEST));
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        if self.value == LOUDEST {
            node.set_state(State::Invalid);
        }
        // ANCHOR_END: State
        // ANCHOR_END: Node
        // ANCHOR: TextRun
        // The words a widget draws, so that the reader can spell them.
        if self.value == 0 {
            let words = "Muted";
            node.add_text_run(TextRun {
                text: words.to_owned(),
                rect: Rect::new(cx.bounds().origin, Size::new(40.0, 24.0)),
                character_ends: (1..=words.len()).collect(),
                word_starts: vec![0],
            });
        }
        // ANCHOR_END: TextRun
    }
}

#[derive(Default)]
struct Speaker {
    volume: u8,
}

#[derive(Commands)]
enum SpeakerCommand {
    /// Sets how loud the speaker is.
    Volume(u8),
    /// Turns the sound off.
    Mute,
}

impl Component for Speaker {
    type Command = SpeakerCommand;

    fn view(&self) -> Element<SpeakerCommand> {
        col![level(self.volume, SpeakerCommand::Volume), button(SpeakerCommand::Mute)]
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: SpeakerCommand, cx: &mut Cx<Self>) {
        match command {
            SpeakerCommand::Volume(volume) => self.volume = volume,
            SpeakerCommand::Mute => {
                self.volume = 0;
                cx.announce(t!("speaker-muted"));
            }
        }
    }
}

#[dukui::preview]
fn role_picture() -> App {
    shown(|| Speaker { volume: 6 }, 320.0, 120.0)
}

// ANCHOR: Role
#[test]
fn the_screen_reader_turns_the_volume_up() {
    let mut app = TestApp::showing(Speaker { volume: 6 });
    app.find(Role::Slider, "Volume").perform(Action::Increment);
    assert_eq!(app.find(Role::Slider, "Volume").value(), "7");
}
// ANCHOR_END: Role

#[test]
fn muting_is_said_aloud() {
    let mut app = TestApp::showing(Speaker { volume: 6 });
    app.click(Role::Button, "Mute");
    // ANCHOR: Politeness
    let said = app.announcements();
    assert_eq!(said[0].politeness, Politeness::Polite);
    // ANCHOR_END: Politeness
}
