// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's Wayland platform against the desktop (ADR 1021): an app's
//! windows, frames, keys, pointer, look and timing, as the platform
//! tells them, with the desktop on the other end of a socket pair.
//!
//! The app is a thread that holds a [`Wayland`] and runs the jobs a
//! test sends it, waiting for the desktop with the platform's own event
//! loop; the test runs the desktop meanwhile, as it does for the
//! programs of the other tests. A popup and an attached dialog the app
//! opens are placed, shown and given input by the desktop as its
//! popups and dialogs are.

use std::collections::VecDeque;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender, TryRecvError};
use std::time::{Duration, Instant};

use display_pattern::pattern;
use dukui_platform::capture::Reason;
use dukui_platform::clipboard::{Content, Offer};
use dukui_platform::permissions::{Outcome, Permission, State};
use dukui_platform::{
    Area, Button, Commit, CursorShape, Edge, Event, EventLoop, Frame, HintKind, Hints, Key, Limits,
    Placement, Platform, PlatformError, PointerHold, PointerKind, PointerMotion, Rect, Role,
    Scheme, Shortcut, Size, Spots, Wayland, WindowAnswer, WindowId, WindowOptions, WindowState,
};
use dukui_tokens::{Resolved, Token};
use input::abi::{
    BTN_LEFT, KEY_A, KEY_D, KEY_ESC, KEY_F4, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_N, KEY_UP,
};
use manifest::bundle::permissions::at_use::{Kind as AtUse, State as Stands, Told as Heard};
use window_frame::Look;
use window_frame::consent::Spot;
use window_frame::theme::Scheme as FrameScheme;
use window_protocols::client::ConsentTold;
use window_test::{KINDS, ReaderTold};
use wire_times::{Input, Relay, SILENCE, What, answers, first_frame};

use super::clipboard::app as reader_kind;
use super::consent::Actionsd;
use super::desks::{SUPER_CTRL, chord};
use super::desktopd::shows;
use super::dialogs::dimmed;
use super::glass::dress;
use super::kept::{file, world_on};
use super::screens::set;
use super::seeing::shows_enlarged;
use super::typed::program;
use super::who;
use super::{PATIENCE, PERSON, World, framed, look, middle};
use crate::clients::{App as Bundle, Kind, Who};
use crate::clipboard::input::PASTE_WINDOW;
use crate::screen_link::Says;
use crate::screens::BACKGROUND;
use crate::settings::Looks;

/// The size of the windows' own pixels when they first show.
const SIZE: Size = Size { width: 320, height: 200 };

/// The name the app's bundle goes by.
const APP_ID: &str = "org.example.notes";

/// What a test asks the app to do, in the app's thread.
type Job = Box<dyn FnOnce(&mut Pump) + Send>;

/// An app: a thread with a platform on its end of a connection.
pub(super) struct App {
    jobs: Sender<Job>,
}

/// What an app's thread has: its platform, the loop it waits in, and
/// the events it was told that no job has asked for yet.
pub(super) struct Pump {
    pub(super) platform: Wayland,
    waits: EventLoop,
    told: VecDeque<Event>,
}

impl Pump {
    /// Waits for the desktop for at most `patience`, in the platform's
    /// own loop, and keeps what it told.
    fn turn(&mut self, patience: Duration) {
        let timer = self.waits.at(Instant::now() + patience);
        self.waits.wait_with(&mut self.platform, &mut []).expect("the desktop is gone");
        self.waits.cancel(timer);
        self.told.extend(self.platform.events());
    }

    /// Everything the app was told up to the first event `last` takes,
    /// which ends it.
    pub(super) fn until(&mut self, mut last: impl FnMut(&Event) -> bool) -> Vec<Event> {
        let give_up = Instant::now() + PATIENCE;
        let mut looked_at = 0;
        loop {
            while let Some(event) = self.told.get(looked_at) {
                if last(event) {
                    return self.told.drain(..=looked_at).collect();
                }
                looked_at += 1;
            }
            assert!(
                Instant::now() < give_up,
                "no such event came; the app was told {:?}",
                self.told
            );
            self.turn(Duration::from_millis(20));
        }
    }

    /// Sends what the app asked, and keeps what the desktop answered at
    /// once.
    pub(super) fn send(&mut self) {
        self.turn(Duration::ZERO);
    }

    /// Opens a window of `SIZE` and waits for its first configure,
    /// which it returns with it.
    fn open(&mut self, title: &str) -> (WindowId, Event) {
        let options = WindowOptions {
            title: title.to_owned(),
            app_id: APP_ID.to_owned(),
            size: SIZE,
            limits: Limits { min: Some(Size { width: 200, height: 100 }), ..Limits::default() },
            ..WindowOptions::default()
        };
        let window = self.platform.open(&options).unwrap();
        let configure = self.until(|event| matches!(event, Event::Configure { .. })).pop();
        (window, configure.unwrap())
    }

    /// Hands over frame `number` of `size` with the pattern of `seed`,
    /// and waits for the window's first of what the desktop tells of
    /// frames that showed.
    pub(super) fn show(
        &mut self,
        window: WindowId,
        size: Size,
        seed: u32,
        number: u64,
    ) -> Vec<Event> {
        let pixels = pattern_of(size, seed);
        assert!(self.platform.present(window, &whole(number, size, &pixels)).unwrap());
        self.until(|event| matches!(event, Event::Presented { frame, .. } if *frame == number))
    }
}

/// The frame `number` of `size` whose pixels are `pixels`, with no
/// damage named: all of it changed.
fn whole(number: u64, size: Size, pixels: &[u32]) -> Frame<'_> {
    Frame { number, width: size.width, height: size.height, pixels, damage: &[] }
}

/// The pixel of the color `[red, green, blue]` that covers all.
fn word([red, green, blue]: [u8; 3]) -> u32 {
    0xff00_0000 | u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue)
}

/// The pixels of the pattern of `seed`, as a window of `size` draws
/// them.
fn pattern_of(size: Size, seed: u32) -> Vec<u32> {
    let place = |at: u32| (at % size.width, at / size.width);
    (0..size.width * size.height)
        .map(|at| word(pattern::colour(seed, place(at).0, place(at).1)))
        .collect()
}

/// An app on a connection the desktop took in.
fn start(world: &mut World) -> App {
    start_as(world, Kind::Own)
}

/// An app of the kind `kind` on a connection the desktop took in.
fn start_as(world: &mut World, kind: Kind) -> App {
    let (ours, theirs) = UnixStream::pair().unwrap();
    world.desktop.take_in(ours, Who { user: PERSON, process: 0, kind }).unwrap();
    on(theirs)
}

/// An app at the other end of the connection `theirs`.
pub(super) fn on(theirs: UnixStream) -> App {
    let (jobs, todo) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        let platform = Wayland::from_socket(theirs).expect("the app could not start");
        let waits = EventLoop::new().unwrap();
        let mut pump = Pump { platform, waits, told: VecDeque::new() };
        for job in todo {
            job(&mut pump);
        }
    });
    App { jobs }
}

/// Has `app` do `job`, and runs the desktop until it has.
pub(super) fn ask<T: Send + 'static>(
    world: &mut World,
    app: &App,
    job: impl FnOnce(&mut Pump) -> T + Send + 'static,
) -> T {
    let (answer, answered) = mpsc::channel();
    let job = move |pump: &mut Pump| {
        // The test that asked may have failed meanwhile.
        let _ = answer.send(job(pump));
    };
    app.jobs.send(Box::new(job)).unwrap();
    loop {
        match answered.try_recv() {
            Ok(answer) => return answer,
            Err(TryRecvError::Empty) => world.turn(),
            Err(TryRecvError::Disconnected) => panic!("the app ended"),
        }
    }
}

/// A desktop with an app's window of `SIZE` that shows the pattern of
/// 7, and has the keyboard and the pointer.
fn with_window() -> (World, App, WindowId) {
    with_window_on(World::one_screen())
}

/// As [`with_window`], on the desktop `world`.
fn with_window_on(mut world: World) -> (World, App, WindowId) {
    let app = start(&mut world);
    let window = ask(&mut world, &app, |pump| {
        let (window, _) = pump.open("Notes");
        let told = pump.show(window, SIZE, 7, 1);
        if !told.iter().any(|event| matches!(event, Event::Focus { focused: true, .. })) {
            pump.until(|event| matches!(event, Event::Focus { focused: true, .. }));
        }
        window
    });
    world.settle();
    (world, app, window)
}

/// What the app selects: `text`, in the kinds a test program reads.
fn selected(text: &str) -> Offer {
    let kind =
        |mime: &str| Content { mime: mime.to_owned(), bytes: text.as_bytes().to_vec().into() };
    Offer { contents: KINDS.map(kind).to_vec(), sensitive: false }
}

/// Has the app select `text`, and sends what that asks.
fn select(world: &mut World, app: &App, text: &'static str) {
    ask(world, app, move |pump| {
        let primary = pump.platform.primary_selection().expect("windowd offers one");
        primary.set(selected(text)).unwrap();
        pump.send();
    });
    world.settle();
}

/// Has the app turn its loop, and so serve what it selected, until the
/// flag it returns is set.
fn serving(app: &App) -> Arc<AtomicBool> {
    let done = Arc::new(AtomicBool::new(false));
    let until = Arc::clone(&done);
    let job = move |pump: &mut Pump| {
        while !until.load(Ordering::Relaxed) {
            pump.turn(Duration::from_millis(20));
        }
    };
    app.jobs.send(Box::new(job)).unwrap();
    done
}

/// What a program that comes to the front pastes of the primary
/// selection, which the app serves meanwhile.
fn pasted_elsewhere(world: &mut World, app: &App) -> Option<String> {
    let reader = world.selecting_window(reader_kind(false), 8);
    assert_eq!(world.selection_told(&reader), Some(KINDS.map(str::to_owned).to_vec()));
    let done = serving(app);
    let pasted = world.pastes_own_selection(&reader);
    done.store(true, Ordering::Relaxed);
    ask(world, app, |_| ());
    pasted
}

/// The keys, in the order they came, the app was told of up to the
/// release of the one at `code`.
fn keys_until_release(world: &mut World, app: &App, code: u32) -> Vec<dukui_platform::KeyEvent> {
    let told = ask(world, app, move |pump| {
        pump.until(|event| matches!(event, Event::Key(key) if key.code == code && !key.pressed))
    });
    told.into_iter()
        .filter_map(|event| match event {
            Event::Key(key) => Some(key),
            _ => None,
        })
        .collect()
}

#[test]
fn a_window_is_configured_and_its_frame_shows_pixel_for_pixel_and_is_told_presented() {
    let mut world = World::one_screen();
    let app = start(&mut world);
    let (window, configure, presented) = ask(&mut world, &app, |pump| {
        let (window, configure) = pump.open("Notes");
        let presented = pump.show(window, SIZE, 7, 1);
        (window, configure, presented)
    });
    let Event::Configure { window: configured, size, scale, .. } = configure else {
        panic!("not a configure: {configure:?}");
    };
    assert_eq!((configured, scale), (window, 1.0));
    // The desktop leaves the size of a window that has none to the app.
    assert!(size.is_none_or(|size| size == SIZE), "{size:?}");
    world.settle();
    let (left, top) = middle((SIZE.width, SIZE.height));
    for (x, y) in [(0, 0), (319, 0), (0, 199), (319, 199), (160, 100)] {
        assert_eq!(world.colour(left + x, top + y), pattern::colour(7, x, y), "({x}, {y})");
    }
    let Some(&Event::Presented { window: shown, frame, time, refresh }) = presented.last() else {
        panic!("not a presented frame: {presented:?}");
    };
    assert_eq!(refresh, Some(Duration::from_nanos(16_666_666)));
    assert_eq!((shown, frame), (window, 1));
    assert!(time > Duration::ZERO, "{time:?}");
}

#[test]
fn a_title_the_app_sets_is_the_one_the_window_list_and_the_reader_see() {
    let mut world = World::one_screen();
    let app = start(&mut world);
    let window = ask(&mut world, &app, |pump| {
        let (window, _) = pump.open("Notes");
        pump.show(window, SIZE, 7, 1);
        window
    });
    let reader = world.reader();
    world.ask(&reader, |client| client.read_desktop().unwrap());
    world.settle();
    let titles = |world: &mut World| {
        world.settle();
        let told = world.ask(&reader, |client| client.reader_told().unwrap());
        told.into_iter()
            .filter_map(|told| match told {
                ReaderTold::Window { title, program, .. } => Some((title, program)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&mut world), [("Notes".to_owned(), APP_ID.to_owned())]);
    ask(&mut world, &app, move |pump| {
        pump.platform.set_title(window, "Notes - draft").unwrap();
        pump.send();
    });
    assert_eq!(titles(&mut world), [("Notes - draft".to_owned(), APP_ID.to_owned())]);
    // A window that is closed is gone from the reader's.
    ask(&mut world, &app, move |pump| {
        pump.platform.close(window);
        pump.send();
    });
    world.settle();
    let told = world.ask(&reader, |client| client.reader_told().unwrap());
    assert!(told.iter().any(|told| matches!(told, ReaderTold::WindowGone(_))), "{told:?}");
}

#[test]
fn an_app_that_was_busy_while_a_reader_stopped_and_began_is_told_that_one_began() {
    let (mut world, app, _) = with_window();
    let other = world.describing(8);
    let began = |pump: &mut Pump| {
        let told = pump.until(|event| matches!(event, Event::TreeWanted { wanted: true, .. }));
        told.iter().filter(|event| matches!(event, Event::TreeWanted { .. })).count()
    };
    let reader = world.reads();
    assert_eq!(ask(&mut world, &app, began), 1);
    // The app reads nothing while the reader fails and the next begins.
    drop(reader);
    assert!((0..500).any(|_| !world.wants_tree(&other)), "the reader is still there");
    let _next = world.reads();
    assert!(world.wants_tree(&other));
    assert_eq!(ask(&mut world, &app, began), 1, "the next reader has no tree of the window");
}

#[test]
fn a_key_is_told_as_the_layout_reads_it_with_its_text_and_the_modifiers_held() {
    let (mut world, app, window) = with_window();
    world.tap(KEY_A);
    let keys = keys_until_release(&mut world, &app, u32::from(KEY_A));
    let [down, up] = &keys[..] else { panic!("not a press and a release: {keys:?}") };
    assert_eq!(down.key, Key::Character("a".into()));
    assert_eq!((down.window, down.code, down.text.as_deref()), (window, 30, Some("a")));
    assert!(down.pressed && !down.repeat);
    assert_eq!(down.modifiers, dukui_platform::Modifiers::default());
    assert!(down.time > Duration::ZERO && up.time >= down.time);
    assert!(!up.pressed && up.text.is_none());
    // Shift makes a capital, Control a shortcut with no text.
    world.chord(KEY_LEFTSHIFT, KEY_A);
    let keys = keys_until_release(&mut world, &app, u32::from(KEY_A));
    let capital = keys.iter().find(|key| key.pressed && key.code == 30).unwrap();
    assert_eq!((&capital.key, capital.text.as_deref()), (&Key::Character("A".into()), Some("A")));
    assert!(capital.modifiers.shift && !capital.modifiers.control);
    world.chord(KEY_LEFTCTRL, KEY_A);
    let keys = keys_until_release(&mut world, &app, u32::from(KEY_A));
    let shortcut = keys.iter().find(|key| key.pressed && key.code == 30).unwrap();
    assert_eq!((&shortcut.key, shortcut.text.as_deref()), (&Key::Character("a".into()), None));
    assert!(shortcut.modifiers.control);
    // The Paste key, which the desktop presses for a copy the person picks.
    world.tap(135);
    let keys = keys_until_release(&mut world, &app, 135);
    let paste = keys.iter().find(|key| key.pressed).unwrap();
    assert!(paste.pastes() && paste.code == 135, "{paste:?}");
}

#[test]
fn a_key_held_down_repeats_after_the_delay_until_it_goes_up() {
    let (mut world, app, _) = with_window();
    world.key(KEY_A, true);
    let (told, due) = ask(&mut world, &app, |pump| {
        // The desktop's rate and delay: 30 a second after 250
        // milliseconds.
        let mut seen = 0;
        let told = pump.until(|event| {
            seen += usize::from(matches!(event, Event::Key(key) if key.repeat));
            seen == 2
        });
        (told, pump.platform.deadline().is_some())
    });
    assert!(due);
    let keys: Vec<_> = told
        .into_iter()
        .filter_map(|event| match event {
            Event::Key(key) => Some(key),
            _ => None,
        })
        .collect();
    let [down, first, second] = &keys[..] else { panic!("{keys:?}") };
    assert!(down.pressed && !down.repeat);
    for again in [first, second] {
        assert!(again.pressed && again.repeat, "{again:?}");
        assert_eq!((&again.key, again.text.as_deref()), (&Key::Character("a".into()), Some("a")));
    }
    assert!(first.time - down.time >= Duration::from_millis(250));
    assert!(second.time > first.time);
    world.key(KEY_A, false);
    let (up, due) = ask(&mut world, &app, |pump| {
        let told = pump.until(|event| matches!(event, Event::Key(key) if !key.pressed));
        (told.len(), pump.platform.deadline())
    });
    assert!(up >= 1);
    assert_eq!(due, None);
}

#[test]
fn alt_and_f4_ask_the_window_to_close() {
    let (mut world, app, window) = with_window();
    world.chord(KEY_LEFTALT, KEY_F4);
    let told = ask(&mut world, &app, |pump| pump.until(|event| matches!(event, Event::Close(_))));
    assert_eq!(told.last(), Some(&Event::Close(window)));
}

#[test]
fn a_dialog_of_another_program_s_window_that_is_not_there_is_asked_to_close() {
    let (mut world, app, _) = with_window();
    let (dialog, told) = ask(&mut world, &app, |pump| {
        let options = WindowOptions {
            size: SIZE,
            over: Some("no such window".to_owned()),
            ..WindowOptions::default()
        };
        let dialog = pump.platform.open(&options).unwrap();
        (dialog, pump.until(|event| matches!(event, Event::Close(_))))
    });
    assert_eq!(told.last(), Some(&Event::Close(dialog)));
}

#[test]
fn a_window_that_is_maximized_or_snapped_to_a_side_is_configured_so() {
    let (mut world, app, window) = with_window();
    world.chord(KEY_LEFTMETA, KEY_UP);
    let configured = |pump: &mut Pump, wanted: fn(&WindowState) -> bool| {
        let told =
            pump.until(|event| matches!(event, Event::Configure { state, .. } if wanted(state)));
        told.last().cloned()
    };
    let told = ask(&mut world, &app, move |pump| configured(pump, |state| state.maximized));
    let Some(Event::Configure { window: maximized, size, state, .. }) = told else {
        panic!("{told:?}");
    };
    assert_eq!((maximized, size), (window, Some(Size { width: 1024, height: 732 })));
    assert!(state.active && !state.tiled);
    // Snapped to the left half, it is tiled and no longer maximized.
    world.chord(KEY_LEFTMETA, KEY_LEFT);
    let told = ask(&mut world, &app, move |pump| configured(pump, |state| state.tiled));
    let Some(Event::Configure { size: Some(half), state, .. }) = told else { panic!("{told:?}") };
    assert!(!state.maximized && half.width < 1024, "{half:?}");
}

#[test]
fn a_window_that_names_a_size_as_its_least_and_greatest_is_configured_to_it() {
    let (mut world, app, window) = with_window();
    for wanted in [Size { width: 400, height: 260 }, Size { width: 300, height: 180 }] {
        let told = ask(&mut world, &app, move |pump| {
            pump.platform.resize(window, wanted).unwrap();
            pump.send();
            pump.until(|event| {
                matches!(event, Event::Configure { size: Some(size), .. } if *size == wanted)
            })
        });
        let Some(Event::Configure { window: configured, .. }) = told.last() else {
            panic!("{told:?}");
        };
        assert_eq!(*configured, window);
    }
}

#[test]
fn a_click_is_told_as_the_pointer_coming_onto_the_window_moving_and_pressing() {
    let (mut world, app, window) = with_window();
    let (left, top) = middle((SIZE.width, SIZE.height));
    world.click(left as i32 + 10, top as i32 + 20);
    let told = ask(&mut world, &app, |pump| {
        pump.until(|event| {
            matches!(event, Event::Pointer(pointer)
                if matches!(pointer.kind, PointerKind::Button { pressed: false, .. }))
        })
    });
    let kinds: Vec<_> = told
        .iter()
        .filter_map(|event| match event {
            Event::Pointer(pointer) => Some(pointer),
            _ => None,
        })
        .collect();
    let last = kinds.last().unwrap();
    assert_eq!(last.window, window);
    assert!(matches!(last.kind, PointerKind::Button { button: Button::Primary, pressed: false }));
    assert!((last.x - 10.5).abs() < 1.0 && (last.y - 20.5).abs() < 1.0, "{last:?}");
    let pressed = kinds
        .iter()
        .position(|pointer| matches!(pointer.kind, PointerKind::Button { pressed: true, .. }));
    let moved = kinds.iter().position(|pointer| pointer.kind == PointerKind::Move);
    assert!(moved < pressed && pressed.is_some(), "{kinds:?}");
    assert!(kinds.iter().all(|pointer| pointer.time > Duration::ZERO));
    // Off the window the pointer leaves.
    world.point(10, 10);
    let told = ask(&mut world, &app, |pump| {
        pump.until(
            |event| matches!(event, Event::Pointer(pointer) if pointer.kind == PointerKind::Leave),
        )
    });
    assert!(told.iter().all(|event| matches!(event, Event::Pointer(_))), "{told:?}");
}

/// What the app hears of the color it asked for with `id`.
fn color_told(world: &mut World, app: &App, id: u32) -> Result<[u8; 3], Reason> {
    let is_it =
        move |event: &Event| matches!(event, Event::ColorPicked { id: of, .. } if *of == id);
    let last = ask(world, app, move |pump| pump.until(is_it).pop());
    match last {
        Some(Event::ColorPicked { color, .. }) => color,
        other => panic!("no color but {other:?}"),
    }
}

#[test]
fn the_person_points_at_a_color_for_the_app_after_their_press_in_it_alone() {
    let (mut world, app, window) = with_window();
    let asks = move |id| {
        move |pump: &mut Pump| {
            assert!(pump.platform.picks_colors());
            let link = pump.platform.pick_color(id, window, "The ink\0of the pen").unwrap();
            pump.send();
            link
        }
    };
    let _unasked = ask(&mut world, &app, asks(1));
    assert_eq!(color_told(&mut world, &app, 1), Err(Reason::NotNow));

    let (left, top) = middle((SIZE.width, SIZE.height));
    let (x, y) = (left as i32 + 31, top as i32 + 17);
    world.click(x, y);
    ask(&mut world, &app, |pump| {
        pump.until(|event| {
            matches!(event, Event::Pointer(pointer)
        if matches!(pointer.kind, PointerKind::Button { pressed: true, .. }))
        })
    });
    let _color = ask(&mut world, &app, asks(2));
    world.settle();
    assert!(world.desktop.eyedropper().is_some());
    world.kernel.borrow_mut().pass(400_000_000);
    world.settle();
    world.click(x, y);
    assert_eq!(color_told(&mut world, &app, 2), Ok(pattern::colour(7, 31, 17)));

    world.click(x, y);
    ask(&mut world, &app, |pump| {
        pump.until(|event| {
            matches!(event, Event::Pointer(pointer)
        if matches!(pointer.kind, PointerKind::Button { pressed: true, .. }))
        })
    });
    let color = ask(&mut world, &app, asks(3));
    world.settle();
    assert!(world.desktop.eyedropper().is_some());
    ask(&mut world, &app, move |_| color.stop());
    world.settle();
    assert!(world.desktop.eyedropper().is_none(), "the app took it back");
}

/// Has `window` hold the pointer, if it `holds` it, and returns what the app
/// is told it came to.
fn hold(world: &mut World, app: &App, window: WindowId) -> PointerHold {
    let told = ask(world, app, move |pump| {
        assert!(pump.platform.holds_pointers());
        pump.platform.hold_pointer(window, true).unwrap();
        pump.until(|event| matches!(event, Event::PointerHold { .. }))
    });
    let Some(&Event::PointerHold { window: of, hold }) = told.last() else { panic!("{told:?}") };
    assert_eq!(of, window);
    hold
}

#[test]
fn a_window_holds_the_pointer_and_is_told_of_the_mouse_until_the_person_goes() {
    let (mut world, app, window) = with_window();
    let mouse = |event: &Event| match event {
        Event::Motion(motion) => Some(*motion),
        _ => None,
    };
    assert_eq!(hold(&mut world, &app, window), PointerHold::Held);
    let now = world.now();
    world.desktop.moved(now, 3, -5);
    let told = ask(&mut world, &app, move |pump| pump.until(|event| mouse(event).is_some()));
    let motion = told.last().and_then(mouse).unwrap();
    assert_eq!(motion, PointerMotion { window, by: (3.0, -5.0), raw: (3.0, -5.0), ..motion });
    assert_eq!(motion.time.as_micros(), u128::from(now / 1000));
    // The window lets the pointer go: it moves again, and is where it was.
    ask(&mut world, &app, move |pump| {
        pump.platform.hold_pointer(window, false).unwrap();
        pump.send();
    });
    world.settle();
    assert_eq!(world.desktop.pointer_at(), (512.0, 384.0));
    let now = world.now();
    world.desktop.moved(now, 1, 1);
    let told = ask(&mut world, &app, |pump| pump.until(|event| matches!(event, Event::Pointer(_))));
    assert!(!told.iter().any(|event| mouse(event).is_some()), "{told:?}");
    // Held again, until the person works in another window: no app keeps the
    // pointer from them.
    assert_eq!(hold(&mut world, &app, window), PointerHold::Held);
    let other = world.program();
    world.show(&other, (320, 200), 9);
    ask(&mut world, &app, |pump| {
        pump.until(|event| matches!(event, Event::PointerHold { hold: PointerHold::LetGo, .. }))
    });
    let at = world.desktop.pointer_at();
    let now = world.now();
    world.desktop.moved(now, 4, 0);
    assert_ne!(world.desktop.pointer_at(), at);
}

#[test]
fn a_window_is_told_that_a_pointer_put_at_places_is_not_held() {
    let (mut world, app, window) = with_window();
    world.point(500, 380);
    assert_eq!(hold(&mut world, &app, window), PointerHold::Refused);
    // The person takes a mouse, and the window has the pointer then.
    let now = world.now();
    world.desktop.moved(now, 1, 0);
    ask(&mut world, &app, |pump| {
        pump.until(|event| matches!(event, Event::PointerHold { hold: PointerHold::Held, .. }))
    });
}

#[test]
fn the_wheel_scrolls_in_points_and_in_steps() {
    let (mut world, app, _) = with_window();
    let now = world.now();
    world.desktop.wheel(now, 120, 0);
    let told = ask(&mut world, &app, |pump| {
        pump.until(|event| {
            matches!(event, Event::Pointer(pointer) if matches!(pointer.kind, PointerKind::Scroll { .. }))
        })
    });
    let Some(Event::Pointer(scroll)) = told.last() else { panic!("{told:?}") };
    let PointerKind::Scroll { x, y, precise, .. } = scroll.kind else { panic!("{scroll:?}") };
    // A wheel's click comes in notches, and away from the person is up,
    // which is negative.
    assert!(!precise && x == 0.0 && y < 0.0, "{scroll:?}");
}

#[test]
fn the_shape_the_app_names_is_the_one_the_pointer_shows() {
    let (mut world, app, window) = with_window();
    // The arrow, over the window in the screen's middle.
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((512 - 4, 384 - 2)));
    ask(&mut world, &app, move |pump| {
        pump.platform.set_cursor(window, CursorShape::Text).unwrap();
        pump.send();
    });
    world.settle();
    // The beam points with its middle.
    assert_eq!(world.showed_since(0).last().unwrap().pointer_at, Some((512 - 16, 384 - 16)));
}

#[test]
fn the_look_is_told_with_its_tokens_when_the_app_starts_and_with_each_change() {
    let mut world = World::one_screen();
    let app = start(&mut world);
    let first = ask(&mut world, &app, |pump| {
        pump.until(|event| matches!(event, Event::Look(_))).pop().unwrap()
    });
    let Event::Look(look) = first else { panic!("{first:?}") };
    assert_eq!((look.scheme, look.text_size), (Scheme::Dark, 100));
    assert!(!look.reduce_transparency);
    let tokens = Resolved::read(&look.tokens).expect("the tokens are no table");
    assert_eq!(tokens.color(Token::Text), Resolved::built_in().color(Token::Text));
    // A change is told whole, in a Look of its own.
    dress(&mut world, Looks { scheme: FrameScheme::Light, ..Looks::default() });
    let second = ask(&mut world, &app, |pump| {
        pump.until(|event| matches!(event, Event::Look(_))).pop().unwrap()
    });
    let Event::Look(light) = second else { panic!("{second:?}") };
    assert_eq!(light.scheme, Scheme::Light);
    assert_ne!(light.tokens, look.tokens);
}

#[test]
fn a_window_whose_three_buffers_the_desktop_holds_waits_and_is_told_when_one_is_free() {
    let mut world = World::one_screen();
    let app = start(&mut world);
    let told = ask(&mut world, &app, |pump| {
        let (window, _) = pump.open("Notes");
        let frames = [1, 2, 3, 4].map(|number| pattern_of(SIZE, number));
        // Nothing reaches the desktop before the app waits for it, so it
        // holds every buffer: a third is made only while it holds two,
        // and the fourth frame has none.
        let took: Vec<bool> = (frames.iter().zip(1..))
            .map(|(pixels, number)| {
                pump.platform.present(window, &whole(number, SIZE, pixels)).unwrap()
            })
            .collect();
        let free = pump.until(|event| matches!(event, Event::Free(_)));
        let again = pump.platform.present(window, &whole(4, SIZE, &frames[3])).unwrap();
        (took, free, again)
    });
    assert_eq!(told.0, [true, true, true, false]);
    assert_eq!(told.1.last(), Some(&Event::Free(WindowId(1))));
    assert!(told.2);
}

#[test]
fn a_window_of_one_color_shows_another_color_and_is_told_presented() {
    let mut world = World::one_screen();
    let app = start(&mut world);
    let (left, top) = middle((SIZE.width, SIZE.height));
    for (number, rgb) in [(1, [64, 64, 64]), (2, [0x22, 0x66, 0xaa])] {
        ask(&mut world, &app, move |pump| {
            if number == 1 {
                pump.open("Colors");
            }
            let pixels = vec![word(rgb); (SIZE.width * SIZE.height) as usize];
            assert!(pump.platform.present(WindowId(1), &whole(number, SIZE, &pixels)).unwrap());
            pump.until(|event| matches!(event, Event::Presented { frame, .. } if *frame == number));
        });
        world.settle();
        assert_eq!(world.colour(left + 160, top + 100), rgb, "frame {number}");
    }
}

#[test]
fn damage_brings_the_buffer_that_was_not_written_up_to_date_and_a_frame_of_one_color_shows_whole() {
    let mut world = World::one_screen();
    let app = start(&mut world);
    let (left, top) = middle((SIZE.width, SIZE.height));
    ask(&mut world, &app, |pump| {
        let (window, _) = pump.open("Notes");
        pump.show(window, SIZE, 1, 1);
        pump.show(window, SIZE, 2, 2);
        // The third frame is the second with a band changed: it goes
        // into the buffer that holds the first, which lacks the rest.
        let mut pixels = pattern_of(SIZE, 2);
        let band = Rect { x: 0, y: 40, width: SIZE.width, height: 10 };
        for row in 40..50 {
            let at = (row * SIZE.width) as usize;
            pixels[at..at + SIZE.width as usize].fill(word([200, 30, 30]));
        }
        let frame = Frame {
            number: 3,
            width: SIZE.width,
            height: SIZE.height,
            pixels: &pixels,
            damage: &[band],
        };
        assert!(pump.platform.present(window, &frame).unwrap());
        pump.until(|event| matches!(event, Event::Presented { frame: 3, .. }));
    });
    world.settle();
    for (x, y) in [(0, 0), (319, 0), (5, 39), (5, 40), (100, 45), (5, 49), (5, 50), (319, 199)] {
        let expected = if (40..50).contains(&y) { [200, 30, 30] } else { pattern::colour(2, x, y) };
        assert_eq!(world.colour(left + x, top + y), expected, "({x}, {y})");
    }
    // A frame of one color is a buffer of one pixel, and the frame
    // after it is the whole of its own pixels.
    ask(&mut world, &app, |pump| {
        let pixels = vec![word([10, 120, 60]); (SIZE.width * SIZE.height) as usize];
        assert!(pump.platform.present(WindowId(1), &whole(4, SIZE, &pixels)).unwrap());
        pump.until(|event| matches!(event, Event::Presented { frame: 4, .. }));
    });
    world.settle();
    for (x, y) in [(0, 0), (319, 199), (160, 100)] {
        assert_eq!(world.colour(left + x, top + y), [10, 120, 60], "({x}, {y})");
    }
    ask(&mut world, &app, |pump| {
        pump.show(WindowId(1), SIZE, 5, 5);
    });
    world.settle();
    for (x, y) in [(0, 0), (319, 199), (160, 100), (5, 45)] {
        assert_eq!(world.colour(left + x, top + y), pattern::colour(5, x, y), "({x}, {y})");
    }
}

#[test]
fn a_window_is_configured_at_the_screen_s_scale_and_its_frame_at_that_scale_is_shown() {
    for (scale, pixels) in [(2.0, (640, 400)), (1.5, (480, 300))] {
        let mut world = World::one_screen();
        set(&mut world, &format!(r#"{{"screens": {{"virtio0/0": {{"scale": {scale}}}}}}}"#));
        let app = start(&mut world);
        let (configured, presented) = ask(&mut world, &app, |pump| {
            let (window, configure) = pump.open("Notes");
            let Event::Configure { scale, .. } = configure else { panic!("{configure:?}") };
            let told = pump.show(window, SIZE.pixels(scale), 7, 1);
            (scale, told.last().cloned())
        });
        assert_eq!(configured, scale);
        assert_eq!(SIZE.pixels(scale), Size { width: pixels.0, height: pixels.1 });
        assert!(matches!(presented, Some(Event::Presented { frame: 1, .. })), "{presented:?}");
    }
}

#[test]
fn the_frame_clock_tells_the_window_s_refresh_and_lead() {
    let mut world = World::one_screen();
    let app = start(&mut world);
    let timed = |event: &Event| matches!(event, Event::Timing { .. });
    let told = ask(&mut world, &app, move |pump| {
        let (window, _) = pump.open("Notes");
        // The timing may come with the first frame, or after it.
        let mut told = pump.show(window, SIZE, 7, 1);
        if !told.iter().any(timed) {
            told.extend(pump.until(timed));
        }
        told
    });
    let Some(Event::Timing { timing, .. }) = told.iter().find(|event| timed(event)) else {
        panic!("{told:?}")
    };
    assert_eq!(timing.refresh, Some(Duration::from_nanos(16_666_667)), "{timing:?}");
    assert!(timing.lead >= Duration::from_micros(500), "{timing:?}");
    assert!(!timing.variable, "{timing:?}");
}

#[test]
fn a_selection_the_desktop_refuses_leaves_the_one_it_took_selected() {
    let (mut world, app, _) = with_window();
    world.middle_click_paste(true);
    world.tap(KEY_A);
    keys_until_release(&mut world, &app, u32::from(KEY_A));
    select(&mut world, &app, "first");
    // The person's key is too long ago for the next selection.
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(200));
    select(&mut world, &app, "second");
    assert_eq!(pasted_elsewhere(&mut world, &app).as_deref(), Some("first"));
}

#[test]
fn a_copy_the_desktop_refuses_leaves_the_one_it_took_on_the_clipboard() {
    let (mut world, app, _) = with_window();
    world.tap(KEY_A);
    keys_until_release(&mut world, &app, u32::from(KEY_A));
    let copy = |world: &mut World, text: &'static str| {
        ask(world, &app, move |pump| {
            pump.platform.clipboard().set(selected(text)).unwrap();
            pump.send();
        });
        world.settle();
        // The app hears what became of it.
        ask(world, &app, |pump| pump.turn(Duration::ZERO));
    };
    copy(&mut world, "first");
    // The person's key is too long ago for the next copies.
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(200));
    copy(&mut world, "second");
    copy(&mut world, "third");
    let reader = world.window_of(reader_kind(false), 8);
    assert_eq!(world.clipboard_told(&reader), Some(KINDS.map(str::to_owned).to_vec()));
    let done = serving(&app);
    assert_eq!(world.pastes_own(&reader).as_deref(), Some("first"));
    done.store(true, Ordering::Relaxed);
    ask(&mut world, &app, |_| ());
    // The next that it takes is the one that is read.
    drop(reader);
    world.settle();
    world.tap(KEY_A);
    keys_until_release(&mut world, &app, u32::from(KEY_A));
    copy(&mut world, "fourth");
    let reader = world.window_of(reader_kind(false), 8);
    assert_eq!(world.clipboard_told(&reader), Some(KINDS.map(str::to_owned).to_vec()));
    let done = serving(&app);
    assert_eq!(world.pastes_own(&reader).as_deref(), Some("fourth"));
    done.store(true, Ordering::Relaxed);
    ask(&mut world, &app, |_| ());
}

#[test]
fn a_selection_made_while_a_key_is_held_is_taken_as_it_comes_up_however_long_after() {
    let (mut world, app, _) = with_window();
    world.middle_click_paste(true);
    world.key(KEY_LEFTSHIFT, true);
    let shift = u32::from(KEY_LEFTSHIFT);
    ask(&mut world, &app, move |pump| {
        pump.until(|event| matches!(event, Event::Key(key) if key.code == shift && key.pressed));
    });
    select(&mut world, &app, "s");
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(200));
    select(&mut world, &app, "selected");
    world.key(KEY_LEFTSHIFT, false);
    keys_until_release(&mut world, &app, shift);
    ask(&mut world, &app, Pump::send);
    world.settle();
    assert_eq!(pasted_elsewhere(&mut world, &app).as_deref(), Some("selected"));
}

#[test]
fn a_magnifier_that_follows_the_text_cursor_goes_where_the_app_said_it_is() {
    let (mut world, app, window) = with_window();
    let (left, top) = middle((SIZE.width, SIZE.height));
    let corner = (left as i32, top as i32);
    // The app says where its focus and text cursor are while nothing
    // follows them: the platform keeps them.
    let field = Rect { x: 10, y: 50, width: 200, height: 36 };
    let spots =
        Spots { focus: Some(field), caret: Some(Rect { x: 40, y: 60, width: 2, height: 16 }) };
    ask(&mut world, &app, move |pump| {
        pump.platform.set_spots(window, &spots).unwrap();
        pump.send();
    });
    world.point(1023, 767);
    world.settle();
    // The magnifier goes on: windowd asks for the spots, and the app
    // sends the last it was told, unasked. The view goes to the field,
    // with the field in its middle, and the cursor in the field is in
    // sight with it.
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 400, "smooth": false}}"#);
    ask(&mut world, &app, |pump| {
        pump.turn(Duration::from_millis(200));
        // What the app sent as it heard is flushed as its loop waits.
        pump.send();
    });
    world.settle();
    let centered_on = |x: i32, y: i32| ((corner.0 + x - 128) * 4, (corner.1 + y - 96) * 4);
    shows_enlarged(&mut world, corner, 4, centered_on(110, 68));
    // The cursor moves out of the view as the person types: the view
    // goes to it.
    let typed = Spots { caret: Some(Rect { x: 300, y: 60, width: 2, height: 16 }), ..spots };
    ask(&mut world, &app, move |pump| {
        pump.platform.set_spots(window, &typed).unwrap();
        pump.send();
    });
    world.settle();
    shows_enlarged(&mut world, corner, 4, centered_on(301, 68));
}

/// Whether `event` is a press of the pointer's button on `window`.
pub(super) fn pressed_on(event: &Event, window: WindowId) -> bool {
    matches!(event, Event::Pointer(pointer)
        if pointer.window == window
            && matches!(pointer.kind, PointerKind::Button { pressed: true, .. }))
}

#[test]
fn a_popup_flips_at_the_screen_s_edge_takes_a_press_and_a_press_elsewhere_dismisses_it() {
    let (mut world, app, window) = with_window();
    let (left, top) = middle((SIZE.width, SIZE.height));
    // The grab names the app's last press, as a menu opened by a click.
    world.click(left as i32 + 10, top as i32 + 20);
    ask(&mut world, &app, move |pump| pump.until(|event| pressed_on(event, window)));
    // Under a button at the window's foot, a menu taller than the room
    // below shows above the button.
    let size = Size { width: 100, height: 300 };
    let placement = Placement {
        anchor: Area { x: 10, y: 190, width: 20, height: 10 },
        size,
        anchor_edge: Edge::BottomLeft,
        gravity: Edge::BottomRight,
        flip: true,
        slide: true,
        ..Placement::default()
    };
    let (popup, placed) = ask(&mut world, &app, move |pump| {
        let role = Role::Popup { parent: window, placement, grab: true, pointer: true };
        let popup = pump.platform.open(&WindowOptions { size, role, ..WindowOptions::default() });
        let popup = popup.expect("the desktop takes the popup");
        let told = pump
            .until(|event| matches!(event, Event::Configure { window, .. } if *window == popup));
        let placed = told.iter().find_map(|event| match event {
            Event::Placed { window, rect } if *window == popup => Some(*rect),
            _ => None,
        });
        let pixels = pattern_of(size, 21);
        assert!(pump.platform.present(popup, &whole(1, size, &pixels)).unwrap());
        pump.send();
        (popup, placed)
    });
    assert_eq!(placed, Some(Area { x: 10, y: 190 - 300, width: 100, height: 300 }));
    world.settle();
    let (x, y) = (left + 10, top - 110);
    for (dx, dy) in [(0, 0), (99, 299), (50, 150)] {
        assert_eq!(world.colour(x + dx, y + dy), pattern::colour(21, dx, dy), "({dx}, {dy})");
    }
    // A press in the popup is the app's, on the popup, from its corner.
    world.click(x as i32 + 50, y as i32 + 150);
    let told = ask(&mut world, &app, move |pump| pump.until(|event| pressed_on(event, popup)));
    let Some(Event::Pointer(press)) = told.last() else { panic!("{told:?}") };
    assert!((press.x - 50.5).abs() < 1.0 && (press.y - 150.5).abs() < 1.0, "{press:?}");
    // A press on the desktop outside the app's windows dismisses it.
    world.click(5, 5);
    let told =
        ask(&mut world, &app, |pump| pump.until(|event| matches!(event, Event::Dismissed { .. })));
    assert_eq!(told.last(), Some(&Event::Dismissed { window: popup }));
}

/// Opens a menu of `parent`, a window of the app's or another menu, 16 points
/// right and down of its corner, and waits until it has the keyboard.
fn open_menu(world: &mut World, app: &App, parent: WindowId, seed: u32) -> WindowId {
    let menu = ask(world, app, move |pump| {
        let size = Size { width: 100, height: 80 };
        let anchor = Area { x: 16, y: 16, width: 1, height: 1 };
        let gravity = Edge::BottomRight;
        let placement = Placement { anchor, size, gravity, ..Placement::default() };
        let role = Role::Popup { parent, placement, grab: true, pointer: true };
        let menu = pump.platform.open(&WindowOptions { size, role, ..WindowOptions::default() });
        let menu = menu.expect("the desktop takes the menu");
        let has_keyboard = Event::Focus { window: menu, focused: true };
        let told =
            pump.until(|event| matches!(event, Event::Configure { window, .. } if *window == menu));
        assert!(pump.platform.present(menu, &whole(1, size, &pattern_of(size, seed))).unwrap());
        pump.send();
        if !told.contains(&has_keyboard) {
            pump.until(|event| *event == has_keyboard);
        }
        menu
    });
    world.settle();
    menu
}

/// Has the app close `menus`, and returns what it is told until `next` has
/// the keyboard and hears a key.
fn closes(world: &mut World, app: &App, menus: Vec<WindowId>, next: WindowId) -> Vec<Event> {
    let mut told = ask(world, app, move |pump| {
        menus.iter().for_each(|menu| pump.platform.close(*menu));
        pump.until(|event| *event == Event::Focus { window: next, focused: true })
    });
    world.tap(KEY_A);
    told.extend(ask(world, app, move |pump| {
        pump.until(|event| matches!(event, Event::Key(key) if key.window == next && !key.pressed))
    }));
    told
}

/// Whether the app is told that a window lost the keyboard.
fn loses_keyboard(told: &[Event]) -> bool {
    told.iter().any(|event| matches!(event, Event::Focus { focused: false, .. }))
}

#[test]
fn a_menu_that_the_app_closes_leaves_the_keyboard_to_what_is_under_it_and_none_loses_it() {
    let (mut world, app, window) = with_window();
    world.tap(KEY_A);
    ask(&mut world, &app, |pump| pump.until(|event| matches!(event, Event::Key(_))));
    // The menu of a line of another is closed by itself, and then that one.
    let menu = open_menu(&mut world, &app, window, 21);
    let beside = open_menu(&mut world, &app, menu, 22);
    let told = closes(&mut world, &app, vec![beside], menu);
    assert!(!loses_keyboard(&told), "{told:?}");
    let told = closes(&mut world, &app, vec![menu], window);
    assert!(!loses_keyboard(&told), "{told:?}");
    // Both at once, as when a line is chosen.
    let menu = open_menu(&mut world, &app, window, 21);
    let beside = open_menu(&mut world, &app, menu, 22);
    let told = closes(&mut world, &app, vec![beside, menu], window);
    assert!(!loses_keyboard(&told), "{told:?}");
    // By the pointer.
    let menu = open_menu(&mut world, &app, window, 21);
    let (left, top) = middle((SIZE.width, SIZE.height));
    world.click(left as i32 + 16 + 30, top as i32 + 16 + 30);
    ask(&mut world, &app, move |pump| pump.until(|event| pressed_on(event, menu)));
    let told = closes(&mut world, &app, vec![menu], window);
    assert!(!loses_keyboard(&told), "{told:?}");
}

#[test]
fn an_app_that_closes_a_menu_as_another_window_takes_the_keyboard_is_told_that_it_lost_it() {
    let (mut world, app, window) = with_window();
    let other = world.program();
    world.show(&other, (SIZE.width, SIZE.height), 9);
    let opened = world.desktop.shell_mut().windows.opened();
    let other_window = opened.last().unwrap().window.clone();
    let (left, top) = middle((SIZE.width, SIZE.height));
    world.click(left as i32 + 10, top as i32 + 20);
    ask(&mut world, &app, move |pump| pump.until(|event| pressed_on(event, window)));
    let menu = open_menu(&mut world, &app, window, 21);
    world.desktop.shell_mut().focus(Some(&other_window));
    world.settle();
    let told = ask(&mut world, &app, move |pump| {
        pump.platform.close(menu);
        pump.until(|event| *event == Event::Focus { window, focused: false })
    });
    assert!(loses_keyboard(&told));
    world.tap(KEY_A);
    world.settle();
    let told = ask(&mut world, &app, |pump| {
        pump.send();
        pump.told.drain(..).collect::<Vec<_>>()
    });
    let gets = |event: &Event| matches!(event, Event::Key(_) | Event::Focus { focused: true, .. });
    assert!(!told.iter().any(gets), "{told:?}");
}

#[test]
fn a_press_after_an_app_closed_its_menu_is_where_the_pointer_went_and_the_next_menu_has_the_keys() {
    let (mut world, app, window) = with_window();
    let (left, top) = middle((SIZE.width, SIZE.height));
    let press = |world: &mut World, x: i32, y: i32| {
        // One motion, as a tablet's or a remote screen's pointer makes.
        world.click(left as i32 + x, top as i32 + y);
        let told = ask(world, &app, move |pump| pump.until(|event| pressed_on(event, window)));
        let Some(Event::Pointer(press)) = told.last() else { panic!("{told:?}") };
        (press.x as i32, press.y as i32)
    };
    assert_eq!(press(&mut world, 10, 20), (10, 20));
    let menu = open_menu(&mut world, &app, window, 21);
    world.tap(KEY_ESC);
    ask(&mut world, &app, move |pump| {
        pump.until(|event| matches!(event, Event::Key(key) if key.window == menu && key.pressed));
        pump.platform.close(menu);
        pump.send();
    });
    world.settle();
    assert_eq!(press(&mut world, 200, 120), (200, 120));
    let menu = open_menu(&mut world, &app, window, 21);
    world.tap(KEY_ESC);
    let told = ask(&mut world, &app, |pump| {
        pump.until(|event| matches!(event, Event::Key(key) if key.pressed))
    });
    let Some(Event::Key(key)) = told.last() else { panic!("{told:?}") };
    assert_eq!((key.window, key.code), (menu, u32::from(KEY_ESC)), "{told:?}");
}

#[test]
fn a_popup_that_opens_and_closes_has_its_own_pixels_drawn_and_not_its_window_s() {
    let (mut world, app, window) = with_window();
    let (left, top) = middle((SIZE.width, SIZE.height));
    let size = Size { width: 100, height: 30 };
    let placement = Placement {
        anchor: Area { x: 40, y: 50, width: 20, height: 10 },
        size,
        anchor_edge: Edge::BottomLeft,
        gravity: Edge::BottomRight,
        ..Placement::default()
    };
    let before = world.showed();
    let popup = ask(&mut world, &app, move |pump| {
        let role = Role::Popup { parent: window, placement, grab: false, pointer: false };
        let popup = pump.platform.open(&WindowOptions { size, role, ..WindowOptions::default() });
        let popup = popup.expect("the desktop takes the popup");
        pump.until(|event| matches!(event, Event::Configure { window, .. } if *window == popup));
        assert!(pump.platform.present(popup, &whole(1, size, &pattern_of(size, 21))).unwrap());
        pump.send();
        popup
    });
    world.settle();
    let (x, y) = (left + 40, top + 60);
    assert_eq!(world.colour(x + 99, y + 29), pattern::colour(21, 99, 29));
    let drawn = |world: &World, from: usize| -> Vec<radix_display::Rect> {
        world.showed_since(from).into_iter().flat_map(|showed| showed.damage).collect()
    };
    let place = radix_display::Rect { x: x as i32, y: y as i32, width: 100, height: 30 };
    let opened = drawn(&world, before);
    assert!(!opened.is_empty() && opened.iter().all(|rect| *rect == place), "{opened:?}");
    let before = world.showed();
    ask(&mut world, &app, move |pump| {
        pump.platform.close(popup);
        pump.send();
    });
    world.settle();
    assert_eq!(world.colour(x + 99, y + 29), pattern::colour(7, 139, 89));
    let closed = drawn(&world, before);
    assert!(!closed.is_empty() && closed.iter().all(|rect| *rect == place), "{closed:?}");
}

/// The render thread may be amid a popup's frame as the app closes it.
#[test]
fn a_frame_of_a_popup_that_just_closed_shows_nowhere_and_the_app_goes_on() {
    let (mut world, app, window) = with_window();
    let size = Size { width: 100, height: 30 };
    let anchor = Area { x: 40, y: 50, width: 20, height: 10 };
    let placement = Placement { anchor, size, ..Placement::default() };
    ask(&mut world, &app, move |pump| {
        let role = Role::Popup { parent: window, placement, grab: false, pointer: false };
        let popup = pump.platform.open(&WindowOptions { size, role, ..WindowOptions::default() });
        let popup = popup.expect("the desktop takes the popup");
        pump.until(|event| matches!(event, Event::Configure { window, .. } if *window == popup));
        let mut presenter = pump.platform.presenter().unwrap();
        assert!(presenter.canvas(popup, size.width, size.height).unwrap().is_some());
        pump.platform.close(popup);
        let commit = Commit {
            number: 1,
            damage: &[],
            configure: Some(1),
            scale: 1.0,
            covers: true,
            panes: &[],
        };
        presenter.commit(popup, &commit).unwrap();
        let opaque = 0xff10_2030;
        assert!(presenter.commit_color(popup, opaque, (100, 30), &commit).unwrap());
        presenter.configured(popup, 1).unwrap();
        presenter.forget(popup);
        pump.open("Another");
    });
}

#[test]
fn an_attached_dialog_dims_its_window_which_hears_no_press_while_it_shows() {
    let (mut world, app, window) = with_window();
    let size = Size { width: 200, height: 100 };
    let dialog = ask(&mut world, &app, move |pump| {
        let role = Role::Dialog { parent: window, modal: true };
        let options =
            WindowOptions { title: "Save".into(), size, role, ..WindowOptions::default() };
        let dialog = pump.platform.open(&options).expect("the desktop takes the dialog");
        pump.until(|event| matches!(event, Event::Configure { window, .. } if *window == dialog));
        let pixels = pattern_of(size, 30);
        assert!(pump.platform.present(dialog, &whole(1, size, &pixels)).unwrap());
        pump.send();
        dialog
    });
    world.settle();
    let (left, top) = middle((SIZE.width, SIZE.height));
    // Under the window's title bar, in the middle of its width.
    let (x, y) = (left + (SIZE.width - size.width) / 2, top);
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(30, 100, 50));
    let shows = world.colour(left + 8, top + 150);
    assert!(dimmed(shows, pattern::colour(7, 8, 150)), "{shows:?}");
    // A press on the window's content beside the dialog reaches nothing
    // of the app's window; one on the dialog is the dialog's.
    world.click(left as i32 + 8, top as i32 + 150);
    world.click(x as i32 + 10, y as i32 + 10);
    let told = ask(&mut world, &app, move |pump| pump.until(|event| pressed_on(event, dialog)));
    assert!(!told.iter().any(|event| pressed_on(event, window)), "{told:?}");
}

/// Opens an attached dialog of `window` of `size` with the pattern of
/// `seed`, and returns it with what its first configure said.
fn open_attached(
    world: &mut World,
    app: &App,
    window: WindowId,
    size: Size,
    seed: u32,
) -> (WindowId, Option<Size>) {
    let options = WindowOptions { title: "Save".into(), size, ..WindowOptions::default() };
    open_attached_as(world, app, window, options, seed)
}

/// As [`open_attached`], for a dialog that is opened with `options`.
fn open_attached_as(
    world: &mut World,
    app: &App,
    window: WindowId,
    options: WindowOptions,
    seed: u32,
) -> (WindowId, Option<Size>) {
    ask(world, app, move |pump| {
        let role = Role::Dialog { parent: window, modal: true };
        let options = WindowOptions { role, ..options };
        let size = options.size;
        let dialog = pump.platform.open(&options).expect("the desktop takes the dialog");
        let told = pump
            .until(|event| matches!(event, Event::Configure { window, .. } if *window == dialog));
        let Some(Event::Configure { size: asked, .. }) = told.last() else { panic!("{told:?}") };
        let asked = *asked;
        let pixels = pattern_of(size, seed);
        assert!(pump.platform.present(dialog, &whole(1, size, &pixels)).unwrap());
        pump.send();
        (dialog, asked)
    })
}

#[test]
fn an_attached_dialog_is_configured_with_no_size_the_program_chooses_it() {
    let (mut world, app, window) = with_window();
    let (_, asked) = open_attached(&mut world, &app, window, Size { width: 200, height: 100 }, 30);
    assert_eq!(asked, None);
}

#[test]
fn an_attached_dialog_with_a_name_is_as_large_each_time_as_it_was() {
    let (mut world, app, window) =
        with_window_on(world_on(&file("attached"), &[Some((1024, 768))]));
    let size = Size { width: 200, height: 100 };
    let (app_id, name) = (APP_ID.to_owned(), Some("chooser".to_owned()));
    let named = WindowOptions { app_id, name, size, ..WindowOptions::default() };
    let (mut dialog, asked) = open_attached_as(&mut world, &app, window, named.clone(), 30);
    assert_eq!(asked, None);
    for seed in 31..34 {
        world.settle();
        ask(&mut world, &app, move |pump| {
            pump.platform.close(dialog);
            pump.send();
        });
        world.settle();
        let again = open_attached_as(&mut world, &app, window, named.clone(), seed);
        assert_eq!(again.1, Some(size));
        dialog = again.0;
    }
}

#[test]
fn a_dialog_opened_while_another_desktop_shows_is_on_its_window_s_desktop() {
    let (mut world, app, window) = with_window();
    let size = Size { width: 200, height: 100 };
    // The person looks at a new desktop, where the app's window is not,
    // when the app asks its question.
    chord(&mut world, &SUPER_CTRL, KEY_D);
    let (left, top) = middle((SIZE.width, SIZE.height));
    let (x, y) = (left + (SIZE.width - size.width) / 2, top);
    open_attached(&mut world, &app, window, size, 30);
    world.settle();
    assert_eq!(world.colour(x + 100, y + 50), BACKGROUND);
    // On the window's own desktop the dialog is under its title bar,
    // and the window is dimmed.
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(30, 100, 50));
    let shows = world.colour(left + 8, top + 150);
    assert!(dimmed(shows, pattern::colour(7, 8, 150)), "{shows:?}");
}

#[test]
fn a_popup_that_takes_no_pointer_lets_a_press_through_to_the_window_under_it() {
    let (mut world, app, window) = with_window();
    // A tooltip under a control near the window's top left corner.
    let size = Size { width: 120, height: 30 };
    let placement = Placement {
        anchor: Area { x: 10, y: 10, width: 40, height: 20 },
        size,
        anchor_edge: Edge::BottomLeft,
        gravity: Edge::BottomRight,
        flip: true,
        slide: true,
        ..Placement::default()
    };
    let tip = ask(&mut world, &app, move |pump| {
        let role = Role::Popup { parent: window, placement, grab: false, pointer: false };
        let tip = pump.platform.open(&WindowOptions { size, role, ..WindowOptions::default() });
        let tip = tip.expect("the desktop takes the popup");
        pump.until(|event| matches!(event, Event::Configure { window, .. } if *window == tip));
        let pixels = pattern_of(size, 21);
        assert!(pump.platform.present(tip, &whole(1, size, &pixels)).unwrap());
        pump.send();
        tip
    });
    world.settle();
    let (left, top) = middle((SIZE.width, SIZE.height));
    assert_eq!(world.colour(left + 10 + 60, top + 30 + 15), pattern::colour(21, 60, 15));
    world.click(left as i32 + 70, top as i32 + 45);
    let told = ask(&mut world, &app, move |pump| pump.until(|event| pressed_on(event, window)));
    let Some(Event::Pointer(press)) = told.last() else { panic!("{told:?}") };
    assert!((press.x - 70.5).abs() < 1.0 && (press.y - 45.5).abs() < 1.0, "{press:?}");
    assert!(!told.iter().any(|event| pressed_on(event, tip)), "{told:?}");
}

#[test]
fn an_app_s_edited_window_shows_the_dot_and_keeps_its_ratio_when_maximized() {
    let (mut world, app, window) = with_window();
    ask(&mut world, &app, move |pump| {
        let hints = Hints { edited: true, ..Hints::default() };
        pump.platform.set_hints(window, hints).unwrap();
        let limits = Limits { aspect: Some(2.0), ..Limits::default() };
        pump.platform.set_limits(window, limits).unwrap();
        pump.send();
    });
    world.settle();
    let (layout, corner) = framed((SIZE.width, SIZE.height));
    let look = Look { title: "Notes", edited: true, ..look(true) };
    world.shows_frame(&layout, corner, &look);
    world.chord(KEY_LEFTMETA, KEY_UP);
    let told = ask(&mut world, &app, |pump| {
        pump.until(|event| matches!(event, Event::Configure { state, .. } if state.maximized))
    });
    let Some(Event::Configure { size, .. }) = told.last() else { panic!("{told:?}") };
    assert_eq!(*size, Some(Size { width: 1024, height: 512 }));
}

/// Lets the time pass in which a second press would make a double click.
fn after_a_double_click(world: &mut World) {
    world.kernel.borrow_mut().now += 600_000_000;
    world.settle();
}

#[test]
fn a_press_on_a_title_that_opens_something_is_told_and_its_popup_takes_the_keyboard() {
    let (mut world, app, window) = with_window();
    let (layout, corner) = framed((SIZE.width, SIZE.height));
    let on_title = (corner.0 + layout.title.x + 4, corner.1 + layout.title.h / 2);
    // Without the hint, a press on the title is the window server's alone.
    world.click(on_title.0 + 100, on_title.1);
    ask(&mut world, &app, move |pump| {
        let hints = Hints { opens: true, ..Hints::default() };
        pump.platform.set_hints(window, hints).unwrap();
        pump.send();
    });
    world.settle();
    let look = Look { title: "Notes", opens: true, ..look(true) };
    world.shows_frame(&layout, corner, &look);
    // A press that moves the window is none on its title.
    let titled = |event: &Event| matches!(event, Event::TitlePressed { .. });
    world.point(on_title.0, on_title.1);
    world.button(BTN_LEFT, true);
    world.point(on_title.0 + 40, on_title.1 + 30);
    world.button(BTN_LEFT, false);
    world.click(on_title.0 + 40, on_title.1 + 30);
    after_a_double_click(&mut world);
    let told = ask(&mut world, &app, move |pump| pump.until(titled));
    let presses: Vec<&Event> = told.iter().filter(|event| titled(event)).collect();
    let [Event::TitlePressed { window: of, at }] = presses[..] else { panic!("{told:?}") };
    let (left, top) = (layout.surface.x, layout.surface.y);
    assert_eq!((*of, at.x, at.y), (window, layout.title.x - left, layout.title.y - top));
    assert!(at.width > 20 && at.height == layout.title.h as u32, "{at:?}");
    // The popup it opens may take the keyboard, though nothing was pressed
    // in the app's windows.
    let size = Size { width: 100, height: 60 };
    let anchor = Area { x: 14, y: 0, width: 1, height: 1 };
    let (anchor_edge, gravity) = (Edge::BottomLeft, Edge::BottomRight);
    let placement = Placement { anchor, size, anchor_edge, gravity, ..Placement::default() };
    let popup = ask(&mut world, &app, move |pump| {
        let role = Role::Popup { parent: window, placement, grab: true, pointer: true };
        let popup = pump.platform.open(&WindowOptions { size, role, ..WindowOptions::default() });
        let popup = popup.expect("the desktop takes the popup");
        pump.until(|event| matches!(event, Event::Configure { window, .. } if *window == popup));
        assert!(pump.platform.present(popup, &whole(1, size, &pattern_of(size, 21))).unwrap());
        pump.send();
        popup
    });
    world.settle();
    world.tap(KEY_A);
    ask(&mut world, &app, move |pump| {
        pump.until(|event| matches!(event, Event::Key(key) if key.window == popup));
    });
}

/// The hand that pressed it may rest, and nothing else may go on: the time
/// that passes is all that wakes the desktop then.
#[test]
fn a_title_that_was_pressed_is_told_while_nothing_else_wakes_the_desktop() {
    let (mut world, app, window) = with_window();
    let (layout, corner) = framed((SIZE.width, SIZE.height));
    ask(&mut world, &app, move |pump| {
        let hints = Hints { opens: true, ..Hints::default() };
        pump.platform.set_hints(window, hints).unwrap();
        pump.send();
    });
    world.settle();
    world.click(corner.0 + layout.title.x + 4, corner.1 + layout.title.h / 2);
    world.settle();
    let (tell, told) = mpsc::channel();
    let hears = move |pump: &mut Pump| {
        pump.until(|event| matches!(event, Event::TitlePressed { .. }));
        tell.send(()).unwrap();
    };
    app.jobs.send(Box::new(hears)).unwrap();
    world.kernel.borrow_mut().now += 600_000_000;
    let now = world.now();
    assert!(world.desktop.due(now).is_some_and(|due| due <= now));
    world.desktop.draw(now).unwrap();
    told.recv_timeout(PATIENCE).expect("the app was told nothing");
}

#[test]
fn a_double_click_and_a_press_that_raises_the_window_open_nothing_of_its_title() {
    let (mut world, app, window) = with_window();
    let (layout, corner) = framed((SIZE.width, SIZE.height));
    let on_title = (corner.0 + layout.title.x + 4, corner.1 + layout.title.h / 2);
    ask(&mut world, &app, move |pump| {
        let hints = Hints { opens: true, ..Hints::default() };
        pump.platform.set_hints(window, hints).unwrap();
        pump.send();
    });
    world.settle();
    let titled = |event: &Event| matches!(event, Event::TitlePressed { .. });
    let maximized = |to: bool| move |event: &Event| matches!(event, Event::Configure { state, .. } if state.maximized == to);
    // It is to fill the screen, and then not to. The frame stays where it is
    // until the app draws so.
    for to in [true, false] {
        world.click(on_title.0, on_title.1);
        world.click(on_title.0, on_title.1);
        let told = ask(&mut world, &app, move |pump| pump.until(maximized(to)));
        assert!(!told.iter().any(titled), "{told:?}");
        world.settle();
    }
    // The press of a window under another raises it. The next is on its
    // title.
    let program = world.program();
    world.show(&program, (200, 100), 7);
    for press in 0..2 {
        after_a_double_click(&mut world);
        let told = ask(&mut world, &app, |pump| {
            pump.send();
            pump.told.drain(..).collect::<Vec<_>>()
        });
        assert!(!told.iter().any(titled), "{press}: {told:?}");
        world.click(on_title.0, on_title.1);
    }
    after_a_double_click(&mut world);
    ask(&mut world, &app, move |pump| pump.until(titled));
}

#[test]
fn an_app_asks_to_be_above_shaped_hinted_and_full_screen_and_is_told() {
    let (mut world, app, window) = with_window();
    ask(&mut world, &app, move |pump| {
        let hints = Hints { edited: true, kind: HintKind::Document, ..Hints::default() };
        pump.platform.set_hints(window, hints).unwrap();
        let limits = Limits { aspect: Some(2.0), ..Limits::default() };
        pump.platform.set_limits(window, limits).unwrap();
        pump.platform.set_above(window, true).unwrap();
        pump.until(|event| matches!(event, Event::Configure { state, .. } if state.above));
        pump.platform.set_full_screen(window, true).unwrap();
        pump.until(|event| matches!(event, Event::Configure { state, .. } if state.fullscreen));
        pump.platform.set_full_screen(window, false).unwrap();
        pump.until(|event| {
            matches!(event, Event::Configure { state, .. } if !state.fullscreen && state.above)
        });
    });
}

#[test]
fn an_app_connects_to_the_next_window_server_and_opens_its_window_there_again() {
    let (world, app, window) = with_window();
    drop(world);
    let mut world = World::one_screen();
    let (ours, theirs) = UnixStream::pair().unwrap();
    world.desktop.take_in(ours, Who { user: PERSON, process: 0, kind: Kind::Own }).unwrap();
    let again = ask(&mut world, &app, move |pump| {
        let timer = pump.waits.at(Instant::now() + PATIENCE);
        let gone = pump.waits.wait_with(&mut pump.platform, &mut []);
        pump.waits.cancel(timer);
        assert!(matches!(gone, Err(PlatformError::Gone)), "{gone:?}");
        pump.told.clear();
        // What is asked of no one does nothing.
        pump.platform.set_title(window, "Lost").unwrap();
        let lost = pump.platform.open(&WindowOptions::default()).unwrap();
        assert!(matches!(pump.platform.wait(), dukui_platform::Wait::Waker));
        pump.turn(Duration::ZERO);
        assert!(pump.told.is_empty(), "{:?}", pump.told);

        pump.platform.reconnect_to(theirs).unwrap();
        let first = pump.until(|_| true).remove(0);
        assert_eq!(first, Event::Connected, "said before all else");
        let (again, _) = pump.open("Notes");
        assert!(again != window && again != lost);
        pump.show(again, SIZE, 7, 1);
        again
    });
    world.settle();
    // The window is one like any other: it hears the keys.
    world.key(KEY_A, true);
    world.key(KEY_A, false);
    let keys = keys_until_release(&mut world, &app, u32::from(KEY_A));
    assert!(keys.iter().all(|key| key.window == again), "{keys:?}");
}

#[test]
fn a_sign_out_is_told_and_an_unsaved_window_holds_it_until_the_person_cancels() {
    let (mut world, app, window) = with_window();
    let now = world.now();
    world.desktop.sign_out(now, false);
    let serial = ask(&mut world, &app, move |pump| {
        let told = pump.until(|event| matches!(event, Event::SigningOut { .. }));
        let Some(&Event::SigningOut { serial, forced }) = told.last() else {
            unreachable!("the last event is the sign-out")
        };
        assert!(!forced);
        pump.platform.unsaved(serial, window);
        pump.platform.signed_out(serial);
        serial
    });
    world.settle();
    let now = world.now();
    world.desktop.sign_out_step(now);
    let rows = world.desktop.sheet_rows().expect("the window holds the sign-out");
    assert!(rows.iter().any(|(words, _, _)| words.contains("Notes")), "{rows:?}");
    world.tap(KEY_ESC);
    ask(&mut world, &app, move |pump| {
        let told = pump.until(|event| matches!(event, Event::SignOutCanceled { .. }));
        assert_eq!(told.last(), Some(&Event::SignOutCanceled { serial }));
    });
}

#[test]
fn an_app_with_no_window_left_that_says_done_lets_the_sign_out_go_on() {
    let (mut world, app, window) = with_window();
    let now = world.now();
    world.desktop.sign_out(now, false);
    ask(&mut world, &app, move |pump| {
        let told = pump.until(|event| matches!(event, Event::SigningOut { .. }));
        let Some(&Event::SigningOut { serial, .. }) = told.last() else {
            unreachable!("the last event is the sign-out")
        };
        pump.platform.close(window);
        pump.platform.signed_out(serial);
    });
    world.settle();
    let now = world.now();
    world.desktop.sign_out_step(now);
    assert_eq!(world.desktop.take_says(), [Says::SignOutReady]);
}

#[test]
fn an_app_asks_for_the_service_and_names_its_window_by_its_surface() {
    let (mut world, app, window) = with_window();
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    let surface = ask(&mut world, &app, move |pump| {
        pump.platform.wants_service();
        pump.platform.surface(window)
    });
    assert_eq!(actionsd.told(&mut world), [ConsentTold::AppWants(0)]);
    actionsd.consent.client(1, "Assistant", "changing Notes").unwrap();
    actionsd.consent.acts(1, 0, surface.unwrap()).unwrap();
    actionsd.catches_up(&mut world);
    world.settle();
    assert_eq!(world.desktop.title_marks().len(), 1);
    let closed = ask(&mut world, &app, move |pump| {
        pump.platform.close(window);
        pump.platform.surface(window)
    });
    assert_eq!(closed, None);
}

/// What `app` is answered of whether `process` has a window: nothing where
/// no answer comes.
fn has_window(world: &mut World, app: &App, process: u64) -> Option<bool> {
    ask(world, app, move |pump| {
        let (tell, told) = mpsc::channel();
        let answer = WindowAnswer::new(move |has| tell.send(has).unwrap());
        pump.platform.find_window(process, answer).unwrap();
        loop {
            match told.try_recv() {
                Ok(has) => return Some(has),
                Err(TryRecvError::Empty) => pump.turn(Duration::from_millis(20)),
                Err(TryRecvError::Disconnected) => return None,
            }
        }
    })
}

#[test]
fn an_app_of_the_person_s_own_finds_the_window_of_a_process_and_shows_it_as_they_press() {
    let (mut world, app, _) = with_window();
    let terminal = program(&mut world, 40, Kind::Own);
    shows(&mut world, &terminal, "Terminal");
    assert_eq!(
        [40, 41].map(|process| has_window(&mut world, &app, process)),
        [Some(true), Some(false)]
    );
    // Its window opened first, and lies free at its corner.
    let (left, top) = middle((SIZE.width, SIZE.height));
    world.click(left as i32 + 10, top as i32 + 10);
    world.settle();
    assert_eq!(world.desktop.active_title().unwrap(), "Notes");
    ask(&mut world, &app, |pump| {
        pump.until(|event| {
            matches!(event, Event::Pointer(pointer)
                if matches!(pointer.kind, PointerKind::Button { pressed: false, .. }))
        });
        pump.platform.show_window_of(40).unwrap();
        pump.send();
    });
    world.settle();
    assert_eq!(world.desktop.active_title().unwrap(), "Terminal");

    let sandboxed = start_as(&mut world, reader_kind(false));
    assert_eq!(has_window(&mut world, &sandboxed, 40), None);
}

#[test]
fn an_app_is_told_of_a_newer_version_of_itself() {
    let mut world = World::one_screen();
    let kind =
        Kind::App(Arc::new(Bundle { id: APP_ID.to_owned(), reads_clipboard: false, quiet: false }));
    let app = start_as(&mut world, kind);
    ask(&mut world, &app, |pump| {
        pump.open("Notes");
    });
    world.settle();
    world.desktop.updated(APP_ID, "2.1.0");
    ask(&mut world, &app, |pump| {
        let told = pump.until(|event| matches!(event, Event::Updated { .. }));
        assert_eq!(told.last(), Some(&Event::Updated { version: "2.1.0".to_owned() }));
    });
}

const SCREEN: &str = "screen.capture";

/// An app of the bundle [`APP_ID`] with a window, which bundled knows as
/// that, and whose person was not asked for their screen yet.
fn with_permissions() -> (World, App) {
    let mut world = World::one_screen();
    world.desktop.serve_a_screen_session();
    world.desktop.permissions().set_linked(true);
    let app = start_as(&mut world, who::app(APP_ID));
    ask(&mut world, &app, |pump| {
        let (window, _) = pump.open("Notes");
        pump.show(window, SIZE, 7, 1);
    });
    let (id, name) = (APP_ID.to_owned(), "Notes".to_owned());
    world.desktop.permissions().hear(Heard::Run { process: 0, id, name });
    bundled_says(&mut world, Stands::NotAsked);
    (world, app)
}

/// bundled says that the app's permission for the screen stands at `state`.
fn bundled_says(world: &mut World, state: Stands) {
    let kind = AtUse::ScreenCapture;
    world.desktop.permissions().hear(Heard::State { process: 0, kind, state });
    world.settle();
}

/// The app asks for the screen, once it was told of what `after` takes.
fn asks_for_the_screen(world: &mut World, app: &App, after: fn(&Event) -> bool) {
    ask(world, app, move |pump| {
        pump.until(after);
        pump.platform.ask_permission(SCREEN, "To share your notes.").unwrap();
        pump.send();
    });
    world.settle();
}

/// What the app is told of its permissions up to the answer to what it
/// asked.
fn permission_told(world: &mut World, app: &App) -> Vec<Permission> {
    let is_answer = |event: &Event| matches!(event, Event::Permission(Permission::Answered { .. }));
    let told = ask(world, app, move |pump| pump.until(is_answer));
    let permission = |event| match event {
        Event::Permission(told) => Some(told),
        _ => None,
    };
    told.into_iter().filter_map(permission).collect()
}

fn permission_answered(outcome: Outcome) -> Permission {
    Permission::Answered { permission: SCREEN.to_owned(), outcome }
}

#[test]
fn a_question_of_an_app_shows_for_the_key_the_person_pressed_in_it_and_never_before() {
    let (mut world, app) = with_permissions();
    asks_for_the_screen(&mut world, &app, |event| matches!(event, Event::Permission(_)));
    assert!(world.desktop.cards().over().is_none(), "the person has pressed nothing");
    assert_eq!(permission_told(&mut world, &app), [permission_answered(Outcome::NotNow)]);
    world.tap(KEY_A);
    asks_for_the_screen(&mut world, &app, |event| matches!(event, Event::Key(key) if !key.pressed));
    assert!(world.desktop.cards().over().is_some());
    // "Only this time" stands between the other two.
    world.answers(Spot::Button(1));
    world.settle();
    bundled_says(&mut world, Stands::GrantedOnce);
    let once = Permission::Stands { permission: SCREEN.into(), state: State::GrantedOnce };
    assert_eq!(
        permission_told(&mut world, &app),
        [once, permission_answered(Outcome::Decided)],
        "where it stands comes first"
    );
}

#[test]
fn a_question_of_an_app_shows_for_its_global_shortcut_which_is_no_key_in_its_window() {
    let (mut world, app) = with_permissions();
    ask(&mut world, &app, |pump| {
        pump.platform.propose_shortcut("share", "Share", "Ctrl+Alt+N").unwrap();
        pump.send();
    });
    world.settle();
    world.answers(Spot::Button(0));
    // The last key in its own window is long over, and another program's has
    // the keyboard.
    world.tap(KEY_A);
    ask(&mut world, &app, |pump| {
        pump.until(|event| matches!(event, Event::Key(key) if !key.pressed));
    });
    let other = world.program();
    world.show(&other, (320, 200), 8);
    std::thread::sleep(PASTE_WINDOW);
    chord(&mut world, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_N);
    asks_for_the_screen(&mut world, &app, |event| {
        matches!(event, Event::Shortcut(Shortcut::Pressed(_)))
    });
    assert!(world.desktop.cards().over().is_some());
}

#[test]
fn a_relay_between_an_app_and_the_desktop_reads_its_input_and_its_frames() {
    let name = format!("windowd-relayed-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let listener = UnixListener::bind(folder.join("windowd")).unwrap();
    let relay = Relay::start(&folder.join("relay"), &folder.join("windowd")).unwrap();
    let theirs = UnixStream::connect(folder.join("relay")).unwrap();
    let (ours, _) = listener.accept().unwrap();
    let mut world = World::one_screen();
    world.desktop.take_in(ours, Who { user: PERSON, process: 0, kind: Kind::Own }).unwrap();
    let app = on(theirs);
    let window = ask(&mut world, &app, |pump| {
        let (window, _) = pump.open("Notes");
        // The focus is told before the frame shows, or after.
        let told = pump.show(window, SIZE, 7, 1);
        if !told.iter().any(|event| matches!(event, Event::Focus { focused: true, .. })) {
            pump.until(|event| matches!(event, Event::Focus { focused: true, .. }));
        }
        window
    });
    world.settle();
    let opened = relay.take();
    assert!(first_frame(&opened, 0).is_some(), "{opened:?}");

    std::thread::sleep(SILENCE);
    world.tap(KEY_A);
    ask(&mut world, &app, move |pump| {
        pump.until(|event| matches!(event, Event::Key(key) if !key.pressed));
        pump.show(window, SIZE, 8, 2);
    });
    let typed = relay.take();
    let answered = answers(&typed, Input::Key);
    assert_eq!((answered.times.len(), answered.dropped), (1, 0), "{typed:?}");

    let (left, top) = middle((SIZE.width, SIZE.height));
    world.point(left as i32 + 10, top as i32 + 20);
    ask(&mut world, &app, |pump| {
        pump.until(|event| matches!(event, Event::Pointer(_)));
    });
    let pointed = relay.take();
    let on = |what: &What| match *what {
        What::Motion { x, y, .. } => Some((x.floor(), y.floor())),
        _ => None,
    };
    assert_eq!(pointed.iter().find_map(|passed| on(&passed.what)), Some((10.0, 20.0)));
    drop(relay);
    std::fs::remove_dir_all(folder).unwrap();
}
