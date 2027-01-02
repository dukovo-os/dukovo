// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The first page: what the gallery is and where its switches are.

use dukui::prelude::*;

use crate::code::LookCommand;

#[derive(Default)]
pub struct Welcome;

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum WelcomeCommand {}

impl Component for Welcome {
    type Command = WelcomeCommand;

    fn view(&self) -> Element<WelcomeCommand> {
        col![text(t!("welcome-about")), text(t!("welcome-code")), text(t!("welcome-switches")),]
    }

    fn run(&mut self, command: WelcomeCommand, _cx: &mut Cx<Welcome>) {
        match command {}
    }
}
