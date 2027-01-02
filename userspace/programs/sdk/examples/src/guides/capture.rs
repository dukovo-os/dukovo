// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to capturing the screen, by an app that shows a class the
//! window that its teacher picks.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dukui::access::Role;
use dukui::capture::{CaptureEnded, CaptureError, CaptureToken};
use dukui::prelude::*;
use dukui::testing::{CaptureChoice, TestApp};

use crate::shown;

// ANCHOR: app
#[derive(Default)]
struct Teaching {
    sharing: Option<CaptureStream>,
    last: Option<CaptureToken>,
    trouble: Option<Text>,
    class: Class,
}

#[derive(Commands)]
enum TeachingCommand {
    /// Shows the class a window or a screen.
    #[command(uses("screen.capture"))]
    Share,
    /// Shows the class the same again.
    #[command(uses("screen.capture"))]
    ShareAgain,
    /// Ends the sharing.
    Stop,
    /// Takes what the person picked.
    #[command(internal)]
    Sharing(Result<CaptureStream, CaptureError>),
    /// Hears that nothing is shared anymore.
    #[command(internal)]
    Ended(CaptureEnded),
}

impl Component for Teaching {
    type Command = TeachingCommand;

    fn view(&self) -> Element<TeachingCommand> {
        let Some(stream) = &self.sharing else {
            return col![
                row![
                    button(TeachingCommand::Share),
                    self.last.as_ref().map(|_| button(TeachingCommand::ShareAgain)),
                ],
                self.trouble.clone().map(text),
            ]
            .padding(Space::Margin);
        };
        col![capture_view(stream, t!("teaching-preview")), button(TeachingCommand::Stop)]
            .padding(Space::Margin)
    }

    fn run(&mut self, command: TeachingCommand, cx: &mut Cx<Self>) {
        match command {
            TeachingCommand::Share => ask(cx),
            TeachingCommand::ShareAgain => {
                if let Some(token) = &self.last {
                    cx.capture(CaptureRequest::restore(token), TeachingCommand::Sharing);
                }
            }
            TeachingCommand::Stop => self.sharing = None,
            TeachingCommand::Sharing(Ok(stream)) => {
                self.trouble = None;
                self.last = Some(stream.token());
                cx.spawn(send(&stream, self.class.clone()), TeachingCommand::Ended);
                self.sharing = Some(stream);
            }
            TeachingCommand::Sharing(Err(CaptureError::Canceled)) => {}
            TeachingCommand::Sharing(Err(error)) => self.trouble = Some(error.reason()),
            // It was dropped here, and another may go on already.
            TeachingCommand::Ended(CaptureEnded::Dropped) => {}
            TeachingCommand::Ended(why) => {
                self.sharing = None;
                self.trouble = (why == CaptureEnded::Gone).then(|| t!("teaching-window-closed"));
            }
        }
    }
}
// ANCHOR_END: app

// ANCHOR: ask
fn ask(cx: &mut Cx<Teaching>) {
    let request = CaptureRequest::stream(t!("teaching-why")).max_rate(30);
    cx.capture(request, TeachingCommand::Sharing);
}
// ANCHOR_END: ask

// ANCHOR: frames
fn send(stream: &CaptureStream, class: Class) -> impl Future<Output = CaptureEnded> + 'static {
    let (mut frames, ended) = (stream.frames(), stream.ended());
    async move {
        let mut pixels = Vec::new();
        while let Some(frame) = frames.next().await {
            let read = frame.read(&mut pixels);
            let size = frame.size();
            // The system draws the next frame into its place.
            drop(frame);
            if read.is_ok() {
                class.show(size, &pixels);
            }
        }
        ended.await
    }
}
// ANCHOR_END: frames

/// Where the frames go: here they are counted alone.
#[derive(Clone, Default)]
struct Class(Arc<AtomicUsize>);

impl Class {
    fn show(&self, (width, height): (u32, u32), pixels: &[u8]) {
        assert_eq!(pixels.len(), width as usize * height as usize * 4);
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[dukui::preview]
fn capture_guide_picture() -> App {
    shown(Teaching::default, 320.0, 240.0)
}

// ANCHOR: test
#[test]
fn the_class_sees_the_window_until_the_teacher_presses_stop() {
    let class = Class::default();
    let mut app = TestApp::showing(Teaching { class: class.clone(), ..Teaching::default() });
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::Granted);
    app.click(Role::Button, "Share a window");
    app.answer_capture(CaptureChoice::window("Fractions"));
    app.expect(Role::Image, "What the class sees");
    app.advance(Duration::from_millis(33));
    assert_eq!(class.0.load(Ordering::Relaxed), 2);
    app.stop_capture();
    app.expect(Role::Button, "Share again");
}
// ANCHOR_END: test

#[test]
fn the_same_window_is_shared_again_without_the_picker() {
    let mut app = TestApp::showing(Teaching::default());
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::Granted);
    app.click(Role::Button, "Share a window");
    app.answer_capture(CaptureChoice::window("Fractions"));
    app.click(Role::Button, "Stop sharing");
    app.click(Role::Button, "Share again");
    app.settle();
    app.expect(Role::Image, "What the class sees");
}

#[test]
fn a_no_is_said_in_the_window() {
    let mut app = TestApp::showing(Teaching::default());
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::Denied);
    app.click(Role::Button, "Share a window");
    app.expect(Role::Label, "The app may not capture the screen. You can allow it in Settings.");
}
