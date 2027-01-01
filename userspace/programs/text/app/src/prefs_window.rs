// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Preferences window (drawing 07): a control for each choice in
//! [`Prefs`], which acts at once. Line numbers and wrapping are not here:
//! the View menu sets them, and each kind of file remembers its own.

use dukui::prelude::*;
use dukui::{TextStyle, labeled};

use crate::prefs::{Letters, Prefs, PrefsCommand};

/// What a person can do in the Preferences window beside its controls.
#[derive(Commands)]
#[commands(prefix = "prefs-window", component = PrefsWindow, uses(PrefsCommand))]
pub enum PrefsWindowCommand {
    /// Sets every choice as it is when the editor is new.
    #[command(not_scriptable)]
    PutBack,
}

/// The Preferences window.
pub struct PrefsWindow {
    prefs: Shared<Prefs>,
}

impl PrefsWindow {
    /// The window with its size.
    #[must_use]
    pub fn window() -> Window<PrefsWindow> {
        Window::new(PrefsWindow { prefs: Shared::of_app() }).size(560.0, 560.0)
    }
}

impl Component for PrefsWindow {
    type Command = PrefsWindowCommand;

    fn view(&self) -> Element<PrefsWindowCommand> {
        let prefs = self.prefs.get();
        let style = match prefs.prose {
            Letters::Code => TextStyle::mono(),
            Letters::Window => TextStyle::body(),
        };
        let sample = |style: TextStyle| {
            text(t!("prefs-sample"))
                .style(style.size(prefs.size.into()).taller_lines(prefs.lines.times()))
        };
        let sample = col![
            sample(TextStyle::mono()),
            (prefs.prose == Letters::Window).then(|| sample(style)),
        ];
        // Large letters with much space between the lines need more room.
        let form = form![
            section![
                t!("prefs-text"),
                stepper(prefs.size, PrefsCommand::Size),
                choice(prefs.prose, PrefsCommand::Prose).combo(),
                choice(prefs.lines, PrefsCommand::Lines).combo(),
                labeled(t!("prefs-sample-name"), sample.spacing(Space::Tight)),
                labeled(t!("prefs-colors"), text(t!("prefs-colors-from"))),
            ],
            section![
                t!("prefs-files"),
                choice(prefs.opens_in, PrefsCommand::OpensIn).radio_row(),
                toggle(prefs.brings_back, PrefsCommand::BringsBack),
                toggle(prefs.trims, PrefsCommand::Trims),
                toggle(prefs.ends_with_break, PrefsCommand::EndsWithBreak),
                labeled(t!("prefs-prose"), text(t!("prefs-prose-saves"))),
            ],
            section![
                t!("prefs-help"),
                toggle(prefs.checks, PrefsCommand::Checks),
                toggle(prefs.explains, PrefsCommand::Explains),
                toggle(prefs.pairs, PrefsCommand::Pairs),
            ],
        ]
        .padding(Space::Margin);
        let foot =
            row![text(t!("prefs-at-once")).color(Token::Muted), link(PrefsWindowCommand::PutBack)];
        col![scroll(form).height(Length::Fill), foot.spacing(Space::Related).padding(Space::Margin)]
            .spacing(0.0)
            .window_title(t!("prefs-title"))
    }

    fn run(&mut self, command: PrefsWindowCommand, cx: &mut Cx<PrefsWindow>) {
        let PrefsWindowCommand::PutBack = command;
        // All of them are named, so that one that is added is not forgotten.
        let Prefs {
            size,
            prose,
            lines,
            opens_in,
            brings_back,
            trims,
            ends_with_break,
            checks,
            explains,
            pairs,
        } = Prefs::default();
        for command in [
            PrefsCommand::Size(size),
            PrefsCommand::Prose(prose),
            PrefsCommand::Lines(lines),
            PrefsCommand::OpensIn(opens_in),
            PrefsCommand::BringsBack(brings_back),
            PrefsCommand::Trims(trims),
            PrefsCommand::EndsWithBreak(ends_with_break),
            PrefsCommand::Checks(checks),
            PrefsCommand::Explains(explains),
            PrefsCommand::Pairs(pairs),
        ] {
            cx.send(&self.prefs, command);
        }
    }

    fn command_state(&self, _: &PrefsWindowCommand) -> CommandState {
        if *self.prefs.get() == Prefs::default() {
            CommandState::unavailable(t!("prefs-as-built"))
        } else {
            CommandState::available()
        }
    }
}
