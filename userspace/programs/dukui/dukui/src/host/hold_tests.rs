// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frame that waits for the first item of a stream that starts: the view
//! shows what is there in a moment at once, and what takes longer holds up
//! no frame for longer than was asked for.

use std::cell::Cell;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use dukui_platform::{
    Button, Event, Headless, Modifiers, PointerEvent, PointerKind, WindowOptions,
};
use futures_core::Stream;

use super::AppHost;
use crate::command::Route;
use crate::element::{Act, Element};
use crate::runtime::Runtime;
use crate::subscription::stream;
use crate::widget::probe::Tracer;
use crate::window_tree::env::Shared;
use crate::{Attributes, Commands, Component, Cx, Subscriptions, Text, col, subscriptions};

/// Longer than any test waits.
const NEVER: Duration = Duration::from_mins(5);

thread_local! {
    static NOW: Cell<u64> = const { Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq)]
enum FolderCommand {
    Open,
    Files,
}

impl Commands for FolderCommand {
    fn id(&self) -> &'static str {
        match self {
            FolderCommand::Open => "folder.open",
            FolderCommand::Files => "folder.files",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// The one item of a stream, and then its end.
struct Once(Option<()>);

impl Stream for Once {
    type Item = ();

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<()>> {
        Poll::Ready(self.0.take())
    }
}

/// A button that opens a folder, and a tracer for its files once they are
/// found, which takes `after`.
struct Folder {
    after: Duration,
    hold: Duration,
    is_open: bool,
    is_read: bool,
}

impl Component for Folder {
    type Command = FolderCommand;

    fn view(&self) -> Element<FolderCommand> {
        let open = Act::new(Rc::new(FolderCommand::Open), Route::Own);
        let button = Tracer { act: Some(open), ..Tracer::new(40.0, 20.0) };
        if self.is_read {
            col![button.element(), Tracer::new(40.0, 20.0).element()]
        } else {
            col![button.element()]
        }
    }

    fn run(&mut self, command: FolderCommand, _cx: &mut Cx<Folder>) {
        match command {
            FolderCommand::Open => self.is_open = true,
            FolderCommand::Files => self.is_read = true,
        }
    }

    fn subscriptions(&self) -> Subscriptions<FolderCommand> {
        let after = self.after;
        let read = move || async move {
            tokio::time::sleep(after).await;
            Ok::<_, Text>(Once(Some(())))
        };
        let files = stream("files", read).map(|()| FolderCommand::Files).hold_frame(self.hold);
        subscriptions![self.is_open.then_some(files)]
    }
}

fn folder(after: Duration, hold: Duration, is_open: bool) -> AppHost<Headless> {
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Folder { after, hold, is_open, is_read: false });
    let options = WindowOptions { app_id: "org.example.folder".into(), ..WindowOptions::default() };
    let clock = || NOW.with(Cell::get);
    let mut host = AppHost::open_for_test(
        Headless::default(),
        runtime,
        root,
        options,
        Shared::for_tests(),
        clock,
    )
    .unwrap();
    host.turn().unwrap();
    host
}

/// Presses the button once the window has shown.
fn press(host: &mut AppHost<Headless>) {
    let shown = Instant::now() + Duration::from_secs(10);
    while host.windows[0].drawn.is_none() {
        assert!(Instant::now() < shown, "the window never showed");
        std::thread::sleep(Duration::from_millis(1));
        NOW.set(NOW.with(Cell::get) + 1_000_000_000);
        host.turn().unwrap();
    }
    for pressed in [true, false] {
        let kind = PointerKind::Button { button: Button::Primary, pressed };
        host.app.platform.push(Event::Pointer(PointerEvent {
            window: host.windows[0].id,
            kind,
            x: 10.0,
            y: 10.0,
            modifiers: Modifiers::default(),
            time: Duration::from_nanos(NOW.with(Cell::get)),
        }));
    }
    host.turn().unwrap();
}

/// Whether the window shows the folder's files.
fn shows_files(host: &AppHost<Headless>) -> bool {
    host.windows[0].tree.node(&[0]).is_some_and(|column| column.children.len() == 2)
}

#[test]
fn a_frame_waits_for_what_is_there_in_a_moment() {
    let mut host = folder(Duration::from_millis(5), NEVER, false);
    press(&mut host);
    assert!(shows_files(&host), "a frame without the files was built");
}

#[test]
fn a_frame_waits_no_longer_than_was_asked_and_once() {
    let hold = Duration::from_millis(20);
    let mut host = folder(NEVER, hold, false);
    let began = Instant::now();
    press(&mut host);
    assert!(began.elapsed() >= hold && !shows_files(&host));
    assert_eq!(host.app.runtime.frame_held(|_| true), None);
}

#[test]
fn a_window_that_opens_waits_for_nothing() {
    let host = folder(NEVER, NEVER, true);
    assert!(!shows_files(&host));
}
