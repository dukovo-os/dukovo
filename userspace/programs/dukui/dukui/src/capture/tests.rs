// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.capture` asks for the person alone, the app reads what they picked
//! until either ends it, and no way to end it leaves a frame or a wait
//! behind.

use std::cell::RefCell;
use std::time::Duration;

use self::Call::{
    Drop, Ended, Read, Restore, Shared, Sharing, Shoot, ShootAll, Shot, Undeclared, Watch,
};
use super::{
    CaptureCursor, CaptureEnded, CaptureError, CaptureRequest, CaptureSources, CaptureStream,
    CaptureToken, capture_view,
};
use crate::access::Role;
use crate::command::uses;
use crate::image::Image;
use crate::testing::{CaptureChoice, TestApp, Variants};
use crate::{
    Attributes, Carried, Commands, Component, Cx, Element, IntoElement, Origin, PermissionKind,
    PermissionState, Text, button, col,
};

const FRAME: Duration = Duration::from_millis(100);

/// What the app heard, in words.
type Heard = Vec<String>;

thread_local! {
    static HEARD: RefCell<Heard> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
enum Call {
    Shared,
    Undeclared,
    Shoot,
    ShootAll,
    Restore,
    Watch,
    Drop,
    Sharing(Result<CaptureStream, CaptureError>),
    Shot(Carried<Result<Image, CaptureError>>),
    Read(String),
    Ended(CaptureEnded),
}

impl Commands for Call {
    fn id(&self) -> &'static str {
        match self {
            Shared => "call.share",
            Undeclared => "call.undeclared",
            Shoot => "call.shoot",
            ShootAll => "call.shoot-all",
            Restore => "call.restore",
            Watch => "call.watch",
            Drop => "call.drop",
            Sharing(_) => "call.sharing",
            Shot(_) => "call.shot",
            Read(_) => "call.read",
            Ended(_) => "call.ended",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Shared | Shoot | ShootAll | Restore => Attributes::new().uses(&[uses::SCREEN_CAPTURE]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Shared => "Share",
            Undeclared => "Share in secret",
            Shoot => "Take a picture",
            ShootAll => "Take a picture of a window",
            Restore => "Share again",
            Watch => "Watch",
            _ => "Drop",
        }))
    }
}

#[derive(Default)]
struct Meeting {
    stream: Option<CaptureStream>,
    token: Option<CaptureToken>,
}

fn why() -> Text {
    Text::verbatim("The others see what you pick.")
}

fn say(what: impl Into<String>) {
    HEARD.with_borrow_mut(|heard| heard.push(what.into()));
}

impl Component for Meeting {
    type Command = Call;

    fn view(&self) -> Element<Call> {
        let preview = |stream| capture_view(stream, Text::verbatim("What the others see"));
        col![
            button(Shared),
            button(Undeclared),
            button(Shoot),
            button(ShootAll),
            button(Restore),
            button(Watch),
            button(Drop),
            self.stream.as_ref().map(preview),
        ]
        .into_element()
    }

    fn run(&mut self, command: Call, cx: &mut Cx<Meeting>) {
        match command {
            Shared => cx.capture(CaptureRequest::stream(why()), Sharing),
            Undeclared => cx.capture(CaptureRequest::stream(why()), Sharing),
            Shoot => cx.capture(CaptureRequest::screenshot(why()), Shot),
            ShootAll => {
                let request = CaptureRequest::screenshot(why()).sources(CaptureSources::WINDOWS);
                cx.capture(request, Shot);
            }
            Restore => {
                let token = self.token.as_ref().expect("it shared before");
                cx.capture(CaptureRequest::restore(token), Sharing);
            }
            Watch => {
                let mut frames = self.stream.as_ref().expect("it shares").frames();
                let read = async move {
                    let mut said = Vec::new();
                    let mut pixels = Vec::new();
                    while let Some(frame) = frames.next().await {
                        frame.read(&mut pixels).expect("a frame is read");
                        said.push(format!("{:?} in {}", frame.size(), pixels.len()));
                    }
                    said.join(", ")
                };
                cx.spawn(read, Read);
            }
            Drop => self.stream = None,
            Sharing(Ok(stream)) => {
                say("shares");
                self.token = Some(stream.token());
                cx.spawn(stream.ended(), Ended);
                self.stream = Some(stream);
            }
            Sharing(Err(error)) => say(format!("{error:?}")),
            Shot(picture) => match picture.into_inner() {
                Ok(picture) => say(format!("{} by {}", picture.width(), picture.height())),
                Err(error) => say(format!("{error:?}")),
            },
            Read(said) => say(said),
            Ended(why) => say(format!("ended: {why:?}")),
        }
    }
}

/// The app, whose person allows it to capture when they are asked.
fn allowed() -> TestApp {
    let mut app = TestApp::showing(Meeting::default());
    app.when_asked(PermissionKind::ScreenCapture, PermissionState::GrantedOnce);
    app
}

/// One that shares the window "Notes".
fn sharing() -> TestApp {
    let mut app = allowed();
    app.click(Role::Button, "Share");
    app.answer_capture(CaptureChoice::window("Notes"));
    assert_eq!(heard(&mut app), ["shares"]);
    app
}

/// What the app heard since this was asked last, once it is at rest.
fn heard(app: &mut TestApp) -> Heard {
    app.settle();
    let mut heard = HEARD.take();
    // Of two tasks either may end first.
    heard.sort();
    heard
}

#[test]
fn a_command_that_is_not_the_persons_captures_nothing_and_asks_nobody() {
    for origin in [Origin::App, Origin::client("Terminal")] {
        for state in [PermissionState::NotAsked, PermissionState::Granted] {
            for command in [Shared, Shoot] {
                let mut app = allowed();
                app.set_permission(PermissionKind::ScreenCapture, state);
                app.send_as(command.clone(), origin.clone());
                let case = format!("{command:?} of {origin:?} at {state:?}");
                assert_eq!(heard(&mut app), ["NotThePerson"], "{case}");
                assert_eq!(app.permissions_asked(), [], "{case}");
                assert_eq!(app.captures_asked().len(), 0, "{case}");
            }
        }
    }
}

#[test]
fn a_token_captures_nothing_for_anyone_but_the_person() {
    let mut app = sharing();
    app.send_as(Restore, Origin::App);
    app.send_as(Restore, Origin::client("Terminal"));
    assert_eq!(heard(&mut app), ["NotThePerson", "NotThePerson"]);
    assert_eq!(app.captures_asked().len(), 1, "the one the person began");
}

#[test]
fn an_app_that_may_not_capture_shows_no_picker() {
    for (state, says) in [
        (PermissionState::Denied, "NotAllowed"),
        (PermissionState::Restricted, "NotAllowed"),
        (PermissionState::NotAsked, "NotNow"),
    ] {
        let mut app = TestApp::showing(Meeting::default());
        app.when_asked(PermissionKind::ScreenCapture, state);
        app.click(Role::Button, "Share");
        assert_eq!(heard(&mut app), [says], "{state:?}");
        assert_eq!(app.permissions_asked().len(), 1, "{state:?}");
        assert_eq!(app.captures_asked().len(), 0, "{state:?}");
    }
}

#[test]
#[should_panic(expected = "commands leave out of `#[command(uses(..))]`")]
fn a_command_that_does_not_name_the_capture_fails_the_test() {
    allowed().click(Role::Button, "Share in secret");
}

#[test]
fn the_first_capture_asks_with_the_apps_reason_and_the_next_shows_the_picker_at_once() {
    let mut app = sharing();
    let asked = [(PermissionKind::ScreenCapture, "The others see what you pick.".to_owned())];
    assert_eq!(app.permissions_asked(), asked);
    app.click(Role::Button, "Share");
    assert_eq!((app.permissions_asked().len(), app.captures_asked().len()), (1, 2));
    app.answer_capture(CaptureChoice::Canceled);
    assert_eq!(heard(&mut app), ["Canceled"], "and the first goes on");
}

#[test]
fn a_task_reads_every_frame_until_the_person_presses_stop() {
    let mut app = sharing();
    app.click(Role::Button, "Watch");
    app.advance(FRAME);
    app.advance(FRAME);
    app.stop_capture();
    let frame = "(320, 200) in 256000";
    assert_eq!(
        heard(&mut app),
        [format!("{frame}, {frame}, {frame}"), "ended: StoppedByPerson".to_owned()]
    );
}

#[test]
fn a_stream_that_the_app_drops_ends_the_capture_and_what_waits_for_it() {
    let mut app = sharing();
    app.click(Role::Button, "Watch");
    app.settle();
    app.click(Role::Button, "Drop");
    assert_eq!(heard(&mut app), ["(320, 200) in 256000", "ended: Dropped"]);
    assert!(app.captures_asked()[0].end.is_stopped());
}

#[test]
fn a_window_server_that_ends_ends_the_streams_and_the_app_may_ask_again() {
    let mut app = sharing();
    app.click(Role::Button, "Watch");
    app.click(Role::Button, "Share");
    app.end_window_server();
    assert_eq!(heard(&mut app), ["(320, 200) in 256000", "NotNow", "ended: Away"]);
    app.start_window_server();
    app.click(Role::Button, "Share");
    app.answer_capture(CaptureChoice::Screen);
    assert_eq!(heard(&mut app), ["shares"]);
}

#[test]
fn a_permission_that_the_person_takes_back_ends_the_stream() {
    let mut app = sharing();
    app.set_permission(PermissionKind::ScreenCapture, PermissionState::Denied);
    assert_eq!(heard(&mut app), ["ended: TakenBack"]);
    app.click(Role::Button, "Share again");
    assert_eq!(heard(&mut app), ["NotAllowed"]);
}

#[test]
fn a_token_has_the_same_captured_again_once_and_not_after_stop() {
    let mut app = sharing();
    app.click(Role::Button, "Drop");
    app.click(Role::Button, "Share again");
    assert_eq!(heard(&mut app), ["ended: Dropped", "shares"], "with no picker");
    app.stop_capture();
    app.click(Role::Button, "Share again");
    assert_eq!(heard(&mut app), ["Gone", "ended: StoppedByPerson"]);
}

#[test]
fn a_token_that_no_window_server_gave_is_not_read_back() {
    let token = "0123456789abcdef".repeat(4);
    let read = |text: &str| serde_json::from_str::<CaptureToken>(&format!("\"{text}\""));
    let known = read(&token).expect("it has the form of one");
    assert_eq!(serde_json::to_string(&known).expect("it is text"), format!("\"{token}\""));
    assert_eq!(format!("{known:?}"), "CaptureToken(..)");
    for wrong in ["", "0123", &token.to_uppercase(), &token.repeat(2)] {
        assert!(read(wrong).is_err(), "{wrong:?}");
    }
}

#[test]
fn a_screenshot_is_one_picture_of_what_the_person_picks_or_marks() {
    let mut app = allowed();
    for (choice, says) in [
        (CaptureChoice::Area(33, 7), "33 by 7"),
        (CaptureChoice::Screen, "640 by 360"),
        (CaptureChoice::Canceled, "Canceled"),
    ] {
        app.click(Role::Button, "Take a picture");
        app.answer_capture(choice);
        assert_eq!(heard(&mut app), [says]);
    }
    assert!(app.captures_asked()[0].end.is_stopped(), "nothing goes on after the one picture");
}

#[test]
#[should_panic(expected = "the app has the person pick from [Window] alone")]
fn a_test_does_not_pick_what_the_app_did_not_offer() {
    let mut app = allowed();
    app.click(Role::Button, "Take a picture of a window");
    app.answer_capture(CaptureChoice::Screen);
}

#[test]
fn the_window_server_is_asked_for_what_the_request_says() {
    use dukui_platform::capture::{Asks, How, Kind, Pointer, Wants};
    let stream = CaptureRequest::stream(why()).cursor(CaptureCursor::Metadata).max_rate(9999);
    let wants = Asks {
        sources: vec![Kind::Screen, Kind::Window],
        how: How::Stream,
        pointer: Pointer::Beside,
        max_rate: 240,
    };
    assert_eq!(stream.wants(), Wants::Pick(wants), "an area is never streamed");
    let picture = CaptureRequest::screenshot(why())
        .sources(CaptureSources::SCREENS)
        .cursor(CaptureCursor::Metadata);
    let wants = Asks {
        sources: vec![Kind::Screen, Kind::Area],
        how: How::Picture,
        pointer: Pointer::Hidden,
        max_rate: 0,
    };
    assert_eq!(picture.wants(), Wants::Pick(wants));
}

#[test]
fn a_window_that_closes_takes_its_picker_with_it() {
    let mut app = allowed();
    app.click(Role::Button, "Share");
    assert!(!app.captures_asked()[0].end.is_stopped());
    app.window(0).close();
    assert!(app.captures_asked()[0].end.is_stopped());
}

#[test]
fn the_preview_is_an_image_that_says_it_is_shared_and_empties_when_it_ends() {
    let mut app = sharing();
    let name = "What the others see";
    let drawn = |app: &mut TestApp| app.drawn_twice()[0][0].data.clone();
    let first = drawn(&mut app);
    app.advance(FRAME);
    let next = drawn(&mut app);
    assert_ne!(first, next, "the pattern moved");
    assert_eq!(app.find(Role::Image, name).value(), "Shared now");
    app.stop_capture();
    assert_eq!(app.find(Role::Image, name).value(), "");
    let ended = drawn(&mut app);
    assert!(ended != next && ended != first, "nothing of it stays");
}

#[test]
fn the_preview_stands_whole_on_its_ground() {
    let mut app = sharing();
    app.find(Role::Image, "What the others see").snapshot_in("capture-view", Variants::SCHEMES);
}
