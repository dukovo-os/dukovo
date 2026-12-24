// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The flash cards of the guide to keys.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::widget::{KeyCode, KeyEvent, KeyPhase};

use crate::shown;

struct Cards {
    card: usize,
    turned: bool,
    typed: String,
    level: u8,
}

// ANCHOR: commands
#[derive(Commands)]
#[commands(prefix = "cards")]
enum CardsCommand {
    /// Types an answer.
    #[command(view)]
    Answer(String),
    /// Turns the card over.
    #[command(view, shortcut = "Ctrl+Enter")]
    Turn,
    /// Shows the next card.
    #[command(view, shortcut = "Ctrl+J")]
    Next,
    /// Says how hard the card was.
    #[command(bind("Ctrl+1", 1), bind("Ctrl+2", 2), bind("Ctrl+3", 3))]
    Rate(u8),
    /// Moves the dial by a step.
    #[command(internal)]
    Dial(u8),
}
// ANCHOR_END: commands

const CARDS: [(&str, &str); 3] =
    [("la mer", "the sea"), ("le pain", "bread"), ("la nuit", "night")];

impl Component for Cards {
    type Command = CardsCommand;

    // ANCHOR: order
    fn view(&self) -> Element<CardsCommand> {
        let (front, back) = CARDS[self.card];
        col![
            text(Text::data(if self.turned { back } else { front })).heading(),
            text_field(&self.typed, CardsCommand::Answer).id("answer"),
            row![button(CardsCommand::Turn), button(CardsCommand::Next)].spacing(Space::Related),
            self.dial(),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }
    // ANCHOR_END: order

    fn run(&mut self, command: CardsCommand, cx: &mut Cx<Self>) {
        match command {
            CardsCommand::Answer(typed) => self.typed = typed,
            CardsCommand::Turn => self.turned = !self.turned,
            // ANCHOR: focus
            CardsCommand::Next => {
                self.card = (self.card + 1) % CARDS.len();
                self.turned = false;
                self.typed.clear();
                cx.focus("answer");
            }
            // ANCHOR_END: focus
            CardsCommand::Rate(level) | CardsCommand::Dial(level) => self.level = level,
        }
    }

    // ANCHOR: first
    fn start(&self, cx: &mut Cx<Self>) {
        cx.focus("answer");
    }
    // ANCHOR_END: first
}

impl Cards {
    // ANCHOR: widget
    /// Three dots that show how hard the card was, moved with the arrows
    /// while they have the focus.
    fn dial(&self) -> Element<CardsCommand> {
        let level = self.level;
        canvas(move |painter, cx| {
            for dot in 1..=3 {
                let token = if dot <= level { Token::Accent } else { Token::Muted };
                let center = Point::new(f64::from(dot) * 24.0 - 12.0, 12.0);
                painter.fill(&Circle::new(center, 8.0), cx.color(token));
            }
        })
        .on_key(move |event: KeyEvent| {
            if event.phase() == KeyPhase::Up {
                return None;
            }
            match event.code() {
                KeyCode::ArrowLeft => Some(CardsCommand::Dial(level.saturating_sub(1).max(1))),
                KeyCode::ArrowRight => Some(CardsCommand::Dial((level + 1).min(3))),
                _ => None,
            }
        })
        .describe(t!("cards-level", level = level))
        .into_element()
        .width(Length::Fixed(72.0))
        .height(Length::Fixed(24.0))
    }
    // ANCHOR_END: widget
}

fn cards() -> Cards {
    Cards { card: 0, turned: false, typed: String::new(), level: 2 }
}

#[dukui::preview]
fn order_picture() -> App {
    shown(cards, 320.0, 220.0)
}

// ANCHOR: test
#[test]
fn a_round_is_played_without_the_pointer() {
    let mut app = TestApp::showing(cards());
    app.type_text("the sea");
    app.press("Ctrl+Enter");
    app.expect(Role::Heading, "the sea");
    app.press("Ctrl+J");
    app.expect(Role::Heading, "le pain");
    app.type_text("b");
    assert_eq!(app.find(Role::TextField, "Answer").value(), "b");
    app.press("Ctrl+3");
    app.expect(Role::Image, "Level 3 of 3");
}
// ANCHOR_END: test
