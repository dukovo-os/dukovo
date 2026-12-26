// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a widget of an app's own tells the screen reader, by a volume bar.

use dukui::access::{Action, Node, Politeness, Role, State, TextRun};
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, TextLayout,
    UpdateCx, Widget, value_command,
};

use crate::shown;

/// The loudest level.
const LOUDEST: u8 = 10;

/// A bar of the volume: the element half of the widget.
struct Level<C> {
    value: u8,
    command: C,
    fixed: bool,
}

fn level<C: SetsValue<u8>>(value: u8, make: impl Fn(u8) -> C) -> Level<C> {
    Level { value, command: value_command(value, make), fixed: false }
}

impl<C> Level<C> {
    /// Whether the bar only shows the volume, as for a speaker with a knob.
    fn fixed(mut self, fixed: bool) -> Level<C> {
        self.fixed = fixed;
        self
    }
}

impl<V: Uses<C>, C: SetsValue<u8>> IntoElement<V> for Level<C> {
    fn into_element(self) -> Element<V> {
        LevelWidget::element(self)
    }
}

struct LevelWidget<C> {
    value: u8,
    command: C,
    fixed: bool,
    /// The word drawn in the bar while the sound is off.
    word: String,
    drawn: Option<TextLayout>,
}

impl<C: SetsValue<u8>> Widget<C> for LevelWidget<C> {
    type Element = Level<C>;

    fn build(element: &Level<C>, _cx: &mut BuildCx<'_>) -> Self {
        LevelWidget {
            value: element.value,
            command: element.command.clone(),
            fixed: element.fixed,
            word: String::new(),
            drawn: None,
        }
    }

    fn update(&mut self, element: &Level<C>, cx: &mut UpdateCx<'_>) {
        if self.value != element.value || self.fixed != element.fixed {
            self.value = element.value;
            self.fixed = element.fixed;
            cx.repaint();
            cx.accessibility_changed();
        }
        self.command = element.command.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.word = cx.words(&t!("speaker-off"));
        self.drawn = Some(cx.layout_text(&self.word, &TextStyle::body(), None));
        room.fit(Size::new(200.0, 24.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let filled = bounds.width() * f64::from(self.value) / f64::from(LOUDEST);
        painter.fill(&bounds, cx.color(Token::Sunken));
        let part = Rect::new(bounds.origin, Size::new(filled, bounds.height()));
        painter.fill(&part, cx.color(Token::Accent));
        if let Some(drawn) = self.drawn.as_ref().filter(|_| self.value == 0) {
            cx.draw_text(painter, drawn, bounds.origin, cx.color(Token::Text));
        }
        if cx.ringed() {
            cx.focus_ring(painter, &bounds);
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    // ANCHOR: Action
    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        let louder = match event {
            _ if self.fixed => return Handled::No,
            Event::Action(Action::Increment) => true,
            Event::Action(Action::Decrement) => false,
            Event::Key(key) if key.is_forward(cx.direction()) => true,
            Event::Key(key) if key.is_backward(cx.direction()) => false,
            _ => return Handled::No,
        };
        let value = if louder { LOUDEST.min(self.value + 1) } else { self.value.saturating_sub(1) };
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
        if self.fixed {
            node.set_state(State::ReadOnly);
        } else {
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
        }
        if let Some(drawn) = self.drawn.as_ref().filter(|_| self.value == 0) {
            node.add_text_run(self.run_of(drawn, cx.bounds().origin));
        }
    }
    // ANCHOR_END: State
    // ANCHOR_END: Node
}

impl<C> LevelWidget<C> {
    // ANCHOR: TextRun
    /// The word the bar draws, so that the reader can spell it.
    fn run_of(&self, drawn: &TextLayout, origin: Point) -> TextRun {
        TextRun {
            text: self.word.clone(),
            rect: Rect::new(origin, Size::new(drawn.width(), drawn.height())),
            character_ends: self.word.char_indices().map(|(at, c)| at + c.len_utf8()).collect(),
            word_starts: vec![0],
        }
    }
    // ANCHOR_END: TextRun
}

struct Speaker {
    volume: u8,
    fixed: bool,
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
        col![
            level(self.volume, SpeakerCommand::Volume).fixed(self.fixed),
            button(SpeakerCommand::Mute),
        ]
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
    shown(|| Speaker { volume: 6, fixed: false }, 320.0, 120.0)
}

// ANCHOR: Role
#[test]
fn the_screen_reader_turns_the_volume_up() {
    let mut app = TestApp::showing(Speaker { volume: 6, fixed: false });
    app.find(Role::Slider, "Volume").perform(Action::Increment);
    assert_eq!(app.find(Role::Slider, "Volume").value(), "7");
}
// ANCHOR_END: Role

#[test]
fn an_arrow_turns_the_volume_down() {
    let mut app = TestApp::showing(Speaker { volume: 6, fixed: false });
    app.press("Left");
    assert_eq!(app.find(Role::Slider, "Volume").value(), "5");
}

#[test]
fn a_speaker_with_a_knob_keeps_its_volume() {
    let mut app = TestApp::showing(Speaker { volume: 6, fixed: true });
    app.press("Left");
    assert_eq!(app.find(Role::Slider, "Volume").value(), "6");
}

#[test]
fn muting_is_said_aloud() {
    let mut app = TestApp::showing(Speaker { volume: 6, fixed: false });
    app.click(Role::Button, "Mute");
    // ANCHOR: Politeness
    let said = app.announcements();
    assert_eq!(said[0].politeness, Politeness::Polite);
    // ANCHOR_END: Politeness
}
