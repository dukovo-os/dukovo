// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sounds and taps, by an upload of photos.

use dukui::access::Role;
use dukui::button;
use dukui::feedback::Haptic;
use dukui::prelude::*;
use dukui::testing::TestApp;

#[derive(Default)]
struct Upload;

#[derive(Commands)]
enum UploadCommand {
    /// Sends the photos.
    Send,
    /// Sets the photo straight.
    Straighten,
}

impl Component for Upload {
    type Command = UploadCommand;

    fn view(&self) -> Element<UploadCommand> {
        row![button(UploadCommand::Send), button(UploadCommand::Straighten)]
    }

    fn run(&mut self, command: UploadCommand, cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: Sound
            UploadCommand::Send => cx.play_sound(Sound::Done),
            // ANCHOR_END: Sound
            // ANCHOR: Haptic
            UploadCommand::Straighten => cx.haptic(Haptic::Alignment),
            // ANCHOR_END: Haptic
        }
    }
}

#[test]
fn sending_is_heard_and_straightening_is_felt() {
    let mut app = TestApp::showing(Upload);
    app.click(Role::Button, "Send");
    assert_eq!(app.sounds(), [Sound::Done]);
    app.click(Role::Button, "Straighten");
    assert_eq!(app.haptics(), [Haptic::Alignment]);
}
