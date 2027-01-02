// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::*;

/// A bundle in a folder of its own, whose `images` hold `files`.
struct Bundle(PathBuf);

impl Bundle {
    fn new(name: &str, files: &[(&str, &str)]) -> Bundle {
        let folder =
            std::env::temp_dir().join(format!("dukui-pictures-{}-{name}", std::process::id()));
        std::fs::create_dir_all(folder.join("images")).unwrap();
        for (file, text) in files {
            std::fs::write(folder.join("images").join(file), text).unwrap();
        }
        Bundle(folder)
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An SVG of `width` by `height` filled with one color.
fn square(width: u32, height: u32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><rect width="{width}" height="{height}" fill="red"/></svg>"#
    )
}

/// Takes in what arrives until nothing is pending, and answers the
/// serials laid out again.
fn settle(pictures: &Pictures) -> Vec<u64> {
    let start = Instant::now();
    let mut serials = Vec::new();
    while pictures.pending() > 0 {
        assert!(start.elapsed() < Duration::from_secs(10), "the pictures never arrived");
        serials.extend(pictures.arrived());
        std::thread::sleep(Duration::from_millis(2));
    }
    serials
}

fn size(lookup: &Lookup) -> Option<(u16, u16)> {
    match lookup {
        Lookup::Ready(shown) => Some((shown.image().width(), shown.image().height())),
        _ => None,
    }
}

#[test]
fn a_bundle_picture_is_read_by_its_name_and_decoded_at_its_box() {
    let bundle = Bundle::new("name", &[("logo.svg", &square(40, 20))]);
    let pictures = Pictures::new(Some(bundle.0.clone()), DEFAULT_BUDGET);
    let logo = ImageSource::asset("logo");
    assert!(pictures.header(&logo, 7).is_none());
    assert_eq!(settle(&pictures), [7]);
    let header = pictures.header(&logo, 7).unwrap().unwrap();
    assert_eq!((header.width(), header.height()), (40, 20));
    assert!(matches!(pictures.image(&logo, (10, 10), 7, Nearness::InView), Lookup::Waiting(None)));
    assert_eq!(settle(&pictures), [7]);
    assert_eq!(size(&pictures.image(&logo, (10, 10), 7, Nearness::InView)), Some((10, 5)));
    // At another box, the picture at hand stands in while it decodes.
    let lookup = pictures.image(&ImageSource::asset("logo.svg"), (80, 80), 8, Nearness::Near);
    assert!(matches!(lookup, Lookup::Waiting(None)), "a file name is another source");
    let lookup = pictures.image(&logo, (80, 80), 8, Nearness::Near);
    let Lookup::Waiting(Some(stand_in)) = lookup else { panic!("{lookup:?}") };
    assert_eq!(stand_in.image().width(), 10);
    settle(&pictures);
    assert_eq!(size(&pictures.image(&logo, (80, 80), 8, Nearness::InView)), Some((80, 40)));
}

#[test]
fn a_missing_or_damaged_picture_fails() {
    let bundle = Bundle::new("missing", &[("broken.svg", "<svg")]);
    let pictures = Pictures::new(Some(bundle.0.clone()), DEFAULT_BUDGET);
    for (name, failure) in [
        ("nowhere", Failure::Missing),
        ("../escape", Failure::Missing),
        ("broken", Failure::Image(ImageError::Damaged)),
    ] {
        let source = ImageSource::asset(name);
        pictures.image(&source, (4, 4), 1, Nearness::InView);
        settle(&pictures);
        let lookup = pictures.image(&source, (4, 4), 1, Nearness::InView);
        assert!(matches!(lookup, Lookup::Failed(found) if found == failure), "{name}: {lookup:?}");
    }
}

#[test]
fn the_cache_drops_the_picture_shown_longest_ago_never_one_on_screen() {
    let files: Vec<(String, String)> =
        (0..3).map(|n| (format!("p{n}.svg"), square(10, 10))).collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let bundle = Bundle::new("order", &files);
    // Each picture at 10 by 10 holds 800 bytes once drawn: room for two.
    let pictures = Pictures::new(Some(bundle.0.clone()), 1_600);
    let sources: Vec<ImageSource> = (0..3).map(|n| ImageSource::asset(&format!("p{n}"))).collect();
    let mut held = Vec::new();
    for (serial, source) in (1..).zip(&sources[..2]) {
        pictures.image(source, (10, 10), serial, Nearness::InView);
        settle(&pictures);
        held.push(pictures.image(source, (10, 10), serial, Nearness::InView));
    }
    assert_eq!(pictures.used(), 1_600);
    // The first is shown again, and the second leaves the screen.
    held.pop();
    pictures.image(&sources[0], (10, 10), 1, Nearness::InView);
    pictures.image(&sources[2], (10, 10), 3, Nearness::InView);
    settle(&pictures);
    assert_eq!(pictures.used(), 1_600);
    assert!(size(&pictures.image(&sources[0], (10, 10), 1, Nearness::InView)).is_some());
    assert!(size(&pictures.image(&sources[2], (10, 10), 3, Nearness::InView)).is_some());
    // The second, dropped, decodes again; on screen with the others, it
    // holds the cache past its budget until one leaves.
    held.push(pictures.image(&sources[2], (10, 10), 3, Nearness::InView));
    let lookup = pictures.image(&sources[1], (10, 10), 2, Nearness::InView);
    assert!(matches!(lookup, Lookup::Waiting(None)), "{lookup:?}");
    settle(&pictures);
    let all: Vec<Lookup> = (1..)
        .zip(&sources)
        .map(|(serial, source)| pictures.image(source, (10, 10), serial, Nearness::InView))
        .collect();
    assert!(all.iter().all(|lookup| size(lookup).is_some()));
    assert_eq!(pictures.used(), 2_400);
    drop((held, all));
    pictures.trim(false);
    assert_eq!(pictures.used(), 0);
}

#[test]
fn work_for_widgets_that_are_gone_is_taken_back() {
    let bundle = Bundle::new("cancel", &[("a.svg", &square(10, 10))]);
    let pictures = Pictures::new(Some(bundle.0.clone()), DEFAULT_BUDGET);
    pictures.image(&ImageSource::asset("a"), (10, 10), 5, Nearness::Near);
    pictures.image(&ImageSource::asset("a"), (10, 10), 6, Nearness::InView);
    pictures.withdraw_unless(|serial| serial == 6);
    assert_eq!(pictures.pending(), 1);
    pictures.withdraw_unless(|_| false);
    // Work not yet started is taken back at once; work that started
    // answers, still filling the cache, and lays out no widget, as none
    // waits on it any more.
    let start = Instant::now();
    loop {
        assert!(pictures.arrived().is_empty());
        if pictures.pending() == 0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the work never answered");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn held_pictures_are_drawn_as_they_are() {
    let pictures = Pictures::new(None, DEFAULT_BUDGET);
    let image = Image::new(3, 2, vec![0; 24], super::super::Alpha::Straight).unwrap();
    let held = ImageSource::held(image.clone());
    assert!(pictures.header(&held, 1).is_none());
    assert_eq!(size(&pictures.image(&held, (1, 1), 1, Nearness::InView)), Some((3, 2)));
    assert_eq!(pictures.pending(), 0);
    assert_eq!(held, ImageSource::held(image));
}

/// A GIF of `side` by `side` pixels: `count` frames, red then green
/// in turn.
fn blink(side: u16, count: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = gif::Encoder::new(&mut out, side, side, &[255, 0, 0, 0, 255, 0]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    let pixels = usize::from(side) * usize::from(side);
    for index in 0..count {
        let frame = gif::Frame {
            width: side,
            height: side,
            delay: 10,
            buffer: std::borrow::Cow::Owned(vec![index % 2; pixels]),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    out
}

/// A bundle whose `images` hold `files` of any bytes.
fn bundle_of(name: &str, files: &[(&str, Vec<u8>)]) -> Bundle {
    let bundle = Bundle::new(name, &[]);
    for (file, bytes) in files {
        std::fs::write(bundle.0.join("images").join(file), bytes).unwrap();
    }
    bundle
}

#[test]
fn animations_and_the_frames_waiting_for_them_count_in_the_budget() {
    let bundle = bundle_of("animated", &[("blink.gif", blink(10, 2))]);
    let pictures = Pictures::new(Some(bundle.0.clone()), DEFAULT_BUDGET);
    let source = ImageSource::asset("blink");
    // The same widget asks at one size, then another.
    assert!(pictures.animation(&source, (10, 10), 4, Nearness::InView).is_none());
    settle(&pictures);
    let waiting = pictures.used();
    assert!(waiting >= 400, "a canvas of 10 by 10 holds 400 bytes: {waiting}");
    assert!(pictures.animation(&source, (5, 5), 4, Nearness::InView).is_none());
    settle(&pictures);
    assert_eq!(pictures.state.borrow().frames.len(), 1, "only the last size asked for is kept");
    let frames = pictures.animation(&source, (5, 5), 4, Nearness::InView).unwrap();
    assert_eq!(pictures.used(), 0);
    // An animation that plays counts for as long as a widget holds it.
    let animation = pictures.adopt(Animation::new(frames, false, true, None));
    let start = Instant::now();
    while animation.bytes() < 3 * 200 {
        assert!(start.elapsed() < Duration::from_secs(10), "the frames never came");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(pictures.used(), animation.bytes());
    drop(animation);
    assert_eq!(pictures.used(), 0);
}

#[test]
fn past_the_budget_an_animation_out_of_sight_gives_up_its_frames_ahead() {
    // More frames than are decoded ahead, so the play has not ended.
    let bundle = bundle_of("shed", &[("blink.gif", blink(10, 8))]);
    let pictures = Pictures::new(Some(bundle.0.clone()), 100);
    let source = ImageSource::asset("blink");
    pictures.animation(&source, (10, 10), 1, Nearness::InView);
    settle(&pictures);
    let frames = pictures.animation(&source, (10, 10), 1, Nearness::InView).unwrap();
    let animation = pictures.adopt(Animation::new(frames, false, true, None));
    let start = Instant::now();
    while animation.bytes() < 3 * 800 {
        assert!(start.elapsed() < Duration::from_secs(10), "the frames never came");
        std::thread::sleep(Duration::from_millis(2));
    }
    let held = pictures.used();
    // On screen it keeps them, whatever the budget.
    pictures.arrived();
    assert_eq!(pictures.used(), held);
    animation.set_visible(false);
    pictures.arrived();
    assert!(pictures.used() < held, "{} of {held}", pictures.used());
}

#[test]
fn work_that_started_is_kept_until_it_answers() {
    let bundle = Bundle::new("running", &[("a.svg", &square(10, 10))]);
    let pictures = Pictures::new(Some(bundle.0.clone()), DEFAULT_BUDGET);
    let source = ImageSource::asset("a");
    pictures.image(&source, (10, 10), 5, Nearness::InView);
    let start = Instant::now();
    while pictures
        .state
        .borrow()
        .pending
        .values()
        .all(|pending| pending.stage.load(Ordering::Acquire) == QUEUED)
    {
        assert!(start.elapsed() < Duration::from_secs(10), "the job never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    // The widget leaves, then comes back: it waits on the same work.
    pictures.withdraw_unless(|_| false);
    assert_eq!(pictures.pending(), 1);
    pictures.image(&source, (10, 10), 6, Nearness::InView);
    assert_eq!(pictures.pending(), 1);
    assert_eq!(settle(&pictures), [6]);
}

#[test]
fn failures_and_headers_are_not_kept_for_widgets_that_are_gone() {
    let bundle = Bundle::new("forget", &[("broken.svg", "<svg")]);
    let pictures = Pictures::new(Some(bundle.0.clone()), DEFAULT_BUDGET);
    let source = ImageSource::asset("broken");
    pictures.image(&source, (4, 4), 1, Nearness::InView);
    settle(&pictures);
    assert!(matches!(pictures.image(&source, (4, 4), 1, Nearness::InView), Lookup::Failed(_)));
    assert_eq!(pictures.state.borrow().failed.len(), 1);
    pictures.withdraw_unless(|serial| serial != 1);
    assert!(pictures.state.borrow().failed.is_empty());
    // Headers past the most kept are forgotten, those used longest ago
    // first.
    {
        let mut state = pictures.state.borrow_mut();
        for n in 0..HEADERS + 10 {
            let header = Err(Failure::Missing);
            state.headers.insert(Key::Loaded(n.to_string()), (header, n as u64));
        }
        state.forget_headers();
        assert_eq!(state.headers.len(), HEADERS);
        assert!(!state.headers.contains_key(&Key::Loaded("0".to_owned())));
    }
}

#[test]
fn a_header_read_before_is_not_probed_again() {
    let other = probe(square(7, 3).as_bytes()).unwrap();
    let read: Reader = Box::new(|| Ok(square(10, 10).into_bytes()));
    let Ok(reply) = decode(read, Some((10, 10)), false, Some(other)) else { panic!() };
    assert_eq!((reply.header.width(), reply.header.height()), (7, 3));
}

/// A GIF of one color, `side` pixels wide and tall.
fn gif(side: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = gif::Encoder::new(&mut bytes, side, side, &[255, 0, 0, 0, 0, 0]).unwrap();
    let pixels = vec![0; usize::from(side) * usize::from(side)];
    let frame = gif::Frame { width: side, height: side, buffer: pixels.into(), ..<_>::default() };
    encoder.write_frame(&frame).unwrap();
    drop(encoder);
    bytes
}

#[test]
fn a_picture_from_the_web_is_fetched_once_whatever_the_boxes() {
    let pictures = Pictures::new(None, DEFAULT_BUDGET);
    pictures.give("https://a.example/a.gif", gif(300));
    let source = ImageSource::url("https://a.example/a.gif");
    assert!(pictures.header(&source, 1).is_none());
    for (serial, side) in [(1, 40), (2, 90), (3, 2000)] {
        let lookup = pictures.image(&source, (side, side), serial, Nearness::InView);
        assert!(matches!(lookup, Lookup::Waiting(None)), "{lookup:?}");
    }
    assert_eq!(pictures.pending(), 1);
    assert_eq!(settle(&pictures), [1, 2, 3]);
    for side in [40, 90, 2000] {
        assert!(pictures.ready(&source, (side, side)));
        let lookup = pictures.image(&source, (side, side), 1, Nearness::InView);
        assert_eq!(size(&lookup), Some((300, 300)));
    }
    assert_eq!(pictures.pending(), 0);
}

#[test]
fn a_fetch_ends_with_the_last_box_that_waits_for_it() {
    let pictures = Pictures::new(None, DEFAULT_BUDGET);
    let address = "https://a.example/a.gif";
    pictures.give(address, gif(30));
    let Web::Given(given) = pictures.web.clone() else { panic!("no stand-in") };
    // The server answers nothing until this is let go of.
    let server = given.lock().unwrap();
    let source = ImageSource::url(address);
    for serial in [1, 2] {
        pictures.image(&source, (30, 30), serial, Nearness::InView);
    }
    let start = Instant::now();
    let (stage, stop) = {
        let state = pictures.state.borrow();
        let pending = state.pending.values().next().unwrap();
        (Arc::clone(&pending.stage), Arc::clone(&pending.stop))
    };
    while stage.load(Ordering::Acquire) == QUEUED {
        assert!(start.elapsed() < Duration::from_secs(10), "the fetch never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    pictures.withdraw_unless(|serial| serial == 2);
    assert!(!stop.load(Ordering::Relaxed), "a box still waits for it");
    pictures.withdraw_unless(|_| false);
    assert!(stop.load(Ordering::Relaxed), "the fetch goes on for nobody");
    assert_eq!(pictures.pending(), 0);
    // A box that comes back asks again, and gets what it asked for.
    drop(server);
    pictures.image(&source, (30, 30), 3, Nearness::InView);
    assert_eq!(settle(&pictures), [3]);
    assert!(pictures.ready(&source, (30, 30)));
}

#[test]
fn pictures_from_the_web_take_no_more_memory_than_they_show() {
    // Each holds 8 MB once drawn, in a box of a few pixels.
    let pictures = Pictures::new(None, 10 << 20);
    let sources: Vec<ImageSource> = (0..4)
        .map(|n| {
            let address = format!("https://a.example/{n}.gif");
            pictures.give(&address, gif(1024));
            ImageSource::url(&address)
        })
        .collect();
    let show = |serial: u64, source| pictures.image(source, (100, 100), serial, Nearness::InView);
    let (mut held, mut told) = (Vec::new(), Vec::new());
    for shown in 1..=sources.len() {
        // Each that is told of one shows it again, as a widget does.
        for _ in 0..2 {
            held =
                (1..).zip(&sources[..shown]).map(|(serial, source)| show(serial, source)).collect();
            told.extend(settle(&pictures));
        }
    }
    held.splice(.., (1..).zip(&sources).map(|(serial, source)| show(serial, source)));
    // The widget of a picture is told that it came, and that it is smaller.
    assert!(told.iter().filter(|serial| **serial == 1).count() >= 2, "{told:?}");
    assert!(pictures.used() <= 10 << 20, "{}", pictures.used());
    let small = pictures.image(&sources[0], (100, 100), 1, Nearness::InView);
    assert_eq!(size(&small), Some((256, 256)));
    assert_eq!(pictures.pending(), 0);
    // The size it says is its own, and it comes again for a larger box, with
    // the small one in its place until then.
    let header = pictures.header(&sources[0], 1).unwrap().unwrap();
    assert_eq!((header.width(), header.height()), (1024, 1024));
    let lookup = pictures.image(&sources[0], (600, 600), 1, Nearness::InView);
    assert!(matches!(lookup, Lookup::Waiting(Some(_))), "{lookup:?}");
    let start = Instant::now();
    let whole = loop {
        assert!(start.elapsed() < Duration::from_secs(10), "it never came again");
        std::thread::sleep(Duration::from_millis(2));
        pictures.arrived();
        // Shown in the turn it came in, as a window does, so it is not let go.
        let lookup = pictures.image(&sources[0], (600, 600), 1, Nearness::InView);
        if matches!(lookup, Lookup::Ready(_)) {
            break lookup;
        }
    };
    assert_eq!(size(&whole), Some((1024, 1024)));
    drop(held);
}
