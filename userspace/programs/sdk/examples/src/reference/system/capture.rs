// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window recorded, and a picture taken of a screen, by a recorder.

use dukui::access::Role;
use dukui::capture::{
    CaptureArea, CaptureCursor, CaptureEnded, CaptureError, CaptureFrame, CaptureFrames,
    CaptureSources, CaptureToken,
};
use dukui::prelude::*;
use dukui::testing::{CaptureChoice, TestApp};

#[derive(Default)]
struct Film {
    recording: Option<CaptureStream>,
    last: Option<CaptureToken>,
    picture: Option<Image>,
    said: Option<Text>,
}

#[derive(Commands)]
enum FilmCommand {
    /// Records a window.
    #[command(uses("screen.capture"))]
    Record,
    /// Goes on with the window recorded last.
    #[command(uses("screen.capture"))]
    GoOn,
    /// Takes a picture of a screen or a part of it.
    #[command(uses("screen.capture"))]
    TakePicture,
    /// Records what the person picked.
    #[command(internal)]
    Recording(Result<CaptureStream, CaptureError>),
    /// Hears how much was new in the frames, and why they ended.
    #[command(internal)]
    Ended(u64, CaptureEnded),
    /// Shows the picture.
    #[command(internal)]
    Taken(Carried<Result<Image, CaptureError>>),
}

impl Component for Film {
    type Command = FilmCommand;

    // ANCHOR: capture_view
    fn view(&self) -> Element<FilmCommand> {
        let preview = self.recording.as_ref().map(|stream| {
            // As wide as there is room for, unless `.width` says otherwise.
            capture_view(stream, t!("film-preview")).width(Length::Fixed(240.0))
        });
        col![
            button(FilmCommand::Record),
            button(FilmCommand::TakePicture),
            preview,
            self.said.clone().map(text),
        ]
        .padding(Space::Margin)
    }
    // ANCHOR_END: capture_view

    fn run(&mut self, command: FilmCommand, cx: &mut Cx<Self>) {
        match command {
            FilmCommand::Record => record(cx),
            FilmCommand::GoOn => self.go_on(cx),
            // ANCHOR: CaptureSources
            FilmCommand::TakePicture => {
                // With the screens the person may also mark a part of one.
                let request = CaptureRequest::screenshot(t!("film-picture-why"))
                    .sources(CaptureSources::SCREENS);
                cx.capture(request, FilmCommand::Taken);
            }
            // ANCHOR_END: CaptureSources
            // ANCHOR: CaptureStream
            FilmCommand::Recording(Ok(stream)) => {
                let (frames, ended) = (stream.frames(), stream.ended());
                let work = async move { (count(frames).await, ended.await) };
                cx.spawn(work, |(new, why)| FilmCommand::Ended(new, why));
                self.last = Some(stream.token());
                // The capture goes on for as long as the stream is kept.
                self.recording = Some(stream);
            }
            // ANCHOR_END: CaptureStream
            FilmCommand::Recording(Err(error)) => self.said = trouble(error),
            // It was dropped here, and another may go on already.
            FilmCommand::Ended(_, CaptureEnded::Dropped) => {}
            FilmCommand::Ended(new, why) => {
                self.recording = None;
                self.said = Some(end(new, why));
            }
            FilmCommand::Taken(picture) => match picture.into_inner() {
                Ok(picture) => self.picture = Some(picture),
                Err(error) => self.said = trouble(error),
            },
        }
    }
}

// ANCHOR: CaptureRequest
// ANCHOR: CaptureCursor
fn record(cx: &mut Cx<Film>) {
    let request = CaptureRequest::stream(t!("film-why"))
        .sources(CaptureSources::WINDOWS)
        .cursor(CaptureCursor::Metadata)
        .max_rate(30);
    cx.capture(request, FilmCommand::Recording);
}
// ANCHOR_END: CaptureCursor
// ANCHOR_END: CaptureRequest

impl Film {
    // ANCHOR: CaptureToken
    fn go_on(&mut self, cx: &mut Cx<Self>) {
        // It counts once: the stream that comes of it has the next.
        if let Some(token) = self.last.take() {
            cx.capture(CaptureRequest::restore(&token), FilmCommand::Recording);
        }
    }
    // ANCHOR_END: CaptureToken
}

// ANCHOR: CaptureFrames
/// How many pixels were new in all the frames.
async fn count(mut frames: CaptureFrames) -> u64 {
    let mut new = 0;
    while let Some(frame) = frames.next().await {
        new += news(&frame);
    }
    new
}
// ANCHOR_END: CaptureFrames

// ANCHOR: CaptureFrame
// ANCHOR: CaptureArea
fn news(frame: &CaptureFrame) -> u64 {
    let pixels = |area: &CaptureArea| u64::from(area.width) * u64::from(area.height);
    frame.changed().iter().map(pixels).sum()
}
// ANCHOR_END: CaptureArea
// ANCHOR_END: CaptureFrame

// ANCHOR: CaptureError
fn trouble(error: CaptureError) -> Option<Text> {
    // Nobody needs to be told that they closed the picker.
    (error != CaptureError::Canceled).then(|| error.reason())
}
// ANCHOR_END: CaptureError

// ANCHOR: CaptureEnded
fn end(new: u64, why: CaptureEnded) -> Text {
    match why {
        CaptureEnded::StoppedByPerson => t!("film-done", new = new),
        _ => t!("film-cut-short"),
    }
}
// ANCHOR_END: CaptureEnded

fn film() -> App {
    App::new("org.example.film").window(|| Window::new(Film::default()).size(300.0, 280.0))
}

#[dukui::preview]
fn capture_picture() -> App {
    film()
}

#[test]
fn a_window_is_recorded_until_stop() {
    let mut app = TestApp::new(film());
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::Granted);
    // ANCHOR: CaptureChoice
    app.click(Role::Button, "Record a window");
    app.answer_capture(CaptureChoice::window("Notes"));
    app.expect(Role::Image, "What is recorded");
    app.stop_capture();
    app.expect(Role::Label, "Recorded: 64,000 new pixels");
    // ANCHOR_END: CaptureChoice
}

#[test]
fn a_picture_of_a_part_of_the_screen_says_nothing_when_it_is_canceled() {
    let mut app = TestApp::new(film());
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::Granted);
    for choice in [CaptureChoice::Area(40, 20), CaptureChoice::Canceled] {
        app.click(Role::Button, "Take a picture");
        app.answer_capture(choice);
        assert!(!app.has(Role::Image, "What is recorded"));
    }
}
