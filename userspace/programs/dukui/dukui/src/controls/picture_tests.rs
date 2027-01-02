// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the picture widget (section 22.5): its fit, its placeholder and
//! failed looks, the sizes it is decoded at, its animation, and the
//! avatar's pictures from the bundle. Their golden images are in
//! `picture_golden`.

use std::borrow::Cow;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dukui_tokens::Resolved;

use super::tests::{Cmd, E, act, near, nodes, pixel, pixels, place};
use super::{avatar, image, text};
use crate::access::{Action, Role};
use crate::format::PersonName;
use crate::image::{
    Alpha, DEFAULT_BUDGET, Image, ImageFailure, ImageSource, Lookup, Nearness, Pictures,
    retry_button,
};
use crate::layout::{Length, Size};
use crate::style::Scheme;
use crate::widget::Effect;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Env, Shared};
use crate::{IntoElement, Reason, Text, col};

/// A bundle in a folder of its own, whose `images` hold `files`.
struct Bundle(PathBuf);

impl Bundle {
    fn new(name: &str) -> Bundle {
        let folder =
            std::env::temp_dir().join(format!("dukui-picture-{}-{name}", std::process::id()));
        std::fs::create_dir_all(folder.join("images")).unwrap();
        Bundle(folder)
    }

    fn add(&self, file: &str, bytes: &[u8]) {
        std::fs::write(self.0.join("images").join(file), bytes).unwrap();
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An SVG of `width` by `height` filled with `color`.
fn square(width: u32, height: u32, color: &str) -> Vec<u8> {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><rect width="{width}" height="{height}" fill="{color}"/></svg>"#
    )
    .into_bytes()
}

/// A GIF of 40 by 40 pixels: a red frame of 100 ms, then a green one of 200.
fn blink() -> Vec<u8> {
    let mut out = Vec::new();
    let palette = [255, 0, 0, 0, 255, 0];
    let mut encoder = gif::Encoder::new(&mut out, 40, 40, &palette).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for index in 0..2u8 {
        let frame = gif::Frame {
            width: 40,
            height: 40,
            delay: (u16::from(index) + 1) * 10,
            buffer: Cow::Owned(vec![index; 1600]),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    out
}

fn env_in(bundle: &Bundle, scale: f64) -> Env {
    let mut shared = Shared::for_tests();
    shared.pictures = Rc::new(Pictures::new(Some(bundle.0.clone()), DEFAULT_BUDGET));
    let mut env = Env::new(Scheme::Dark, Rc::new(Resolved::built_in().clone()), &shared);
    env.scale = scale;
    env
}

fn window_in(env: Env, view: &E, size: Size) -> WindowTree {
    let mut window = WindowTree::new(env);
    window.show(&view.node);
    window.layout(size);
    window
}

/// Takes in what arrives until nothing is pending, lays out the widgets
/// that waited, and draws once so what they ask for at their box is asked.
fn settle(window: &mut WindowTree, size: Size) {
    let pictures = Rc::clone(&window.env().pictures);
    let start = Instant::now();
    loop {
        for serial in pictures.arrived() {
            window.relayout_serial(serial);
        }
        window.layout(size);
        window.paint();
        if pictures.pending() == 0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the pictures never arrived");
        std::thread::sleep(Duration::from_millis(2));
    }
    for serial in pictures.arrived() {
        window.relayout_serial(serial);
    }
    window.layout(size);
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A 4 by 2 picture, red on its left half and blue on its right.
fn flag() -> ImageSource {
    let mut bytes = Vec::new();
    for _row in 0..2 {
        for column in 0..4 {
            bytes.extend_from_slice(if column < 2 { &RED } else { &BLUE });
        }
    }
    ImageSource::held(Image::new(4, 2, bytes, Alpha::Straight).unwrap())
}

fn background() -> [u8; 4] {
    super::tests::token(Resolved::built_in(), "background")
}

#[test]
fn contain_keeps_the_shape_cover_fills_and_cuts_and_fill_stretches() {
    let boxed = |fit| -> E {
        image(flag(), Text::verbatim("Flag"))
            .fit(fit)
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(20.0))
    };
    let side = Size::new(20.0, 20.0);
    let drawn = |fit| {
        let mut window = window_in(super::tests::env(), &boxed(fit), side);
        pixels(&mut window, 20, 20)
    };
    // 4 by 2 within 20 by 20: 20 by 10, in the middle rows.
    let contained = drawn(super::Fit::Contain);
    assert_eq!(pixel(&contained, 20, 2, 1), background());
    assert!(near(pixel(&contained, 20, 2, 10), RED));
    assert!(near(pixel(&contained, 20, 17, 10), BLUE));
    assert_eq!(pixel(&contained, 20, 2, 18), background());
    // Cover: 40 by 20 cut to the box, the middle 20 columns: still the
    // red left and blue right, and no ground anywhere.
    let covered = drawn(super::Fit::Cover);
    assert!(near(pixel(&covered, 20, 2, 1), RED));
    assert!(near(pixel(&covered, 20, 17, 18), BLUE));
    // Fill: the whole box.
    let filled = drawn(super::Fit::Fill);
    assert!(near(pixel(&filled, 20, 2, 1), RED));
    assert!(near(pixel(&filled, 20, 17, 18), BLUE));
}

#[test]
fn a_size_hint_keeps_the_box_before_the_picture_is_known() {
    let bundle = Bundle::new("hint");
    bundle.add("logo.svg", &square(40, 20, "red"));
    let view: E =
        col![image(ImageSource::asset("logo"), Text::verbatim("Logo")).size_hint(60.0, 30.0)];
    let size = Size::new(200.0, 100.0);
    let mut window = window_in(env_in(&bundle, 1.0), &view, size);
    assert_eq!(place(&window, &[0]).size, Size::new(60.0, 30.0));
    settle(&mut window, size);
    // The picture's own size does not move what is around it.
    assert_eq!(place(&window, &[0]).size, Size::new(60.0, 30.0));
}

#[test]
fn a_picture_without_a_hint_is_empty_until_it_is_known_then_its_own_size() {
    let bundle = Bundle::new("size");
    bundle.add("logo.svg", &square(40, 20, "red"));
    let view: E = col![image(ImageSource::asset("logo"), Text::verbatim("Logo"))];
    let size = Size::new(200.0, 100.0);
    let mut window = window_in(env_in(&bundle, 1.0), &view, size);
    assert_eq!(place(&window, &[0]).size, Size::new(0.0, 0.0));
    settle(&mut window, size);
    assert_eq!(place(&window, &[0]).size, Size::new(40.0, 20.0));
    let data = pixels(&mut window, 200, 100);
    assert!(near(pixel(&data, 200, 20, 10), RED));
}

#[test]
fn a_picture_in_a_list_row_with_no_size_is_logged_in_a_debug_build() {
    let bundle = Bundle::new("row");
    bundle.add("logo.svg", &square(40, 20, "red"));
    let lone = |hinted: bool| -> E {
        let picture = image(ImageSource::asset("logo"), Text::verbatim("Logo"));
        if hinted { picture.size_hint(40.0, 20.0).into_element() } else { picture.into_element() }
    };
    let _ = crate::log::take();
    for (hinted, logged) in [(false, true), (true, false)] {
        let view = lone(hinted);
        super::note_row(&view.node);
        let _window = window_in(env_in(&bundle, 1.0), &view, Size::new(100.0, 100.0));
        let lines = crate::log::take();
        let found = lines.iter().any(|line| line.contains("no size before it loads"));
        assert_eq!(found, logged && cfg!(debug_assertions), "hinted {hinted}: {lines:?}");
    }
}

#[test]
fn the_placeholder_shows_until_the_picture_arrives() {
    let bundle = Bundle::new("placeholder");
    bundle.add("logo.svg", &square(40, 20, "red"));
    let green = ImageSource::held(Image::new(1, 1, GREEN.to_vec(), Alpha::Straight).unwrap());
    let view: E = col![
        image(ImageSource::asset("logo"), Text::verbatim("Logo"))
            .size_hint(40.0, 20.0)
            .placeholder(image(green, Text::verbatim("Waiting")).fit(super::Fit::Fill))
    ];
    let size = Size::new(100.0, 50.0);
    let mut window = window_in(env_in(&bundle, 1.0), &view, size);
    let waiting = pixels(&mut window, 100, 50);
    assert!(near(pixel(&waiting, 100, 20, 10), GREEN));
    settle(&mut window, size);
    let arrived = pixels(&mut window, 100, 50);
    assert!(near(pixel(&arrived, 100, 20, 10), RED));
}

fn failed_view() -> E {
    col![image(ImageSource::asset("gone"), Text::verbatim("Gone")).size_hint(40.0, 20.0).failed(
        |failure: &ImageFailure| col![text(failure.reason()), retry_button::<Cmd>(failure)]
    )]
}

#[test]
fn a_failed_picture_shows_its_element_with_the_reason_and_retry_loads_it_again() {
    let bundle = Bundle::new("failed");
    let size = Size::new(200.0, 100.0);
    let mut window = window_in(env_in(&bundle, 1.0), &failed_view(), size);
    settle(&mut window, size);
    let found = nodes(&mut window);
    let said: Vec<_> = found.iter().filter_map(|node| node.node.name().cloned()).collect();
    assert!(said.contains(&Text::message("dukui-image-missing")), "{said:?}");
    let retry = found.iter().find(|node| node.node.role() == Some(Role::Button)).unwrap();
    assert_eq!(retry.node.name(), Some(&Text::message("dukui-image-retry")));
    drop(found);
    // The file comes, the person presses Retry, and the picture shows.
    bundle.add("gone.svg", &square(40, 20, "blue"));
    // The picture's first child is the element of a missing file: the
    // text, then the button.
    window.deliver(&[vec![0, 0, 1]], &crate::widget::Event::Action(Action::Default));
    for (serial, effect) in window.take_effects() {
        let _ = serial;
        if let Effect::Retry(source) = effect {
            window.env().pictures.retry(&source);
        }
    }
    settle(&mut window, size);
    let data = pixels(&mut window, 200, 100);
    assert!(near(pixel(&data, 200, 20, 10), BLUE));
}

#[test]
fn without_a_failed_element_the_placeholder_stays_and_the_reader_hears_why() {
    let bundle = Bundle::new("stays");
    let green = ImageSource::held(Image::new(1, 1, GREEN.to_vec(), Alpha::Straight).unwrap());
    let view: E = col![
        image(ImageSource::asset("gone"), Text::verbatim("Gone"))
            .size_hint(40.0, 20.0)
            .placeholder(image(green, Text::verbatim("Waiting")).fit(super::Fit::Fill))
    ];
    let size = Size::new(100.0, 50.0);
    let mut window = window_in(env_in(&bundle, 1.0), &view, size);
    settle(&mut window, size);
    let data = pixels(&mut window, 100, 50);
    assert!(near(pixel(&data, 100, 20, 10), GREEN));
    let found = nodes(&mut window);
    let picture = found.iter().find(|node| node.node.name() == Some(&Text::verbatim("Gone")));
    assert_eq!(
        picture.and_then(|node| node.node.description()),
        Some(&Text::message("dukui-image-missing"))
    );
}

#[test]
fn a_picture_is_decoded_for_the_device_pixels_of_its_box() {
    for scale in [1.0, 2.0] {
        let bundle = Bundle::new(&format!("scale{scale}"));
        bundle.add("logo.svg", &square(40, 20, "red"));
        let source = ImageSource::asset("logo");
        let view: E = col![image(source.clone(), Text::verbatim("Logo"))];
        let size = Size::new(200.0, 100.0);
        let mut window = window_in(env_in(&bundle, scale), &view, size);
        settle(&mut window, size);
        // 40 by 20 logical pixels is 80 by 40 at twice the scale.
        let wide = (40.0 * scale) as u16;
        let high = (20.0 * scale) as u16;
        let lookup = window.env().pictures.image(&source, (wide, high), u64::MAX, Nearness::InView);
        let Lookup::Ready(shown) = lookup else { panic!("{lookup:?}") };
        assert_eq!((shown.image().width(), shown.image().height()), (wide, high));
        assert_eq!(window.env().pictures.used(), shown.image().bytes(), "only the one size");
    }
}

#[test]
fn a_picture_shown_larger_than_its_box_is_decoded_for_that() {
    let bundle = Bundle::new("closer");
    bundle.add("logo.svg", &square(40, 20, "red"));
    let source = ImageSource::asset("logo");
    let view: E = col![image(source.clone(), Text::verbatim("Logo")).scale(3.0)];
    let size = Size::new(200.0, 100.0);
    let mut window = window_in(env_in(&bundle, 1.0), &view, size);
    settle(&mut window, size);
    // Three times larger takes the next doubling, four times.
    let lookup = window.env().pictures.image(&source, (160, 80), u64::MAX, Nearness::InView);
    let Lookup::Ready(shown) = lookup else { panic!("{lookup:?}") };
    assert_eq!((shown.image().width(), shown.image().height()), (160, 80));
    let bytes = shown.image().bytes();
    assert_eq!(window.env().pictures.used(), bytes, "only the one size");
    // However close, no larger than the cache holds.
    assert_eq!(super::picture::closer(1024.0, 8.0), 4.0);
    assert_eq!(super::picture::closer(8000.0, 8.0), 1.0);
}

#[test]
fn a_stretched_picture_is_decoded_at_the_size_that_covers_its_box() {
    let bundle = Bundle::new("fill");
    bundle.add("logo.svg", &square(40, 20, "red"));
    let source = ImageSource::asset("logo");
    let view: E = col![
        image(source.clone(), Text::verbatim("Logo"))
            .fit(super::Fit::Fill)
            .width(Length::Fixed(40.0))
            .height(Length::Fixed(40.0))
    ];
    let size = Size::new(100.0, 100.0);
    let mut window = window_in(env_in(&bundle, 1.0), &view, size);
    settle(&mut window, size);
    // Stretched down the box, 40 by 20 is drawn 40 by 40: decoded 80 by
    // 40, so its height has a pixel for each it is drawn with.
    let lookup = window.env().pictures.image(&source, (80, 40), u64::MAX, Nearness::InView);
    let Lookup::Ready(shown) = lookup else { panic!("{lookup:?}") };
    assert_eq!((shown.image().width(), shown.image().height()), (80, 40));
}

#[test]
fn a_picture_in_a_list_row_is_decoded_before_it_is_drawn() {
    let bundle = Bundle::new("ahead");
    bundle.add("logo.svg", &square(40, 20, "red"));
    bundle.add("other.svg", &square(40, 20, "blue"));
    let size = Size::new(100.0, 100.0);
    for (name, in_row) in [("logo", true), ("other", false)] {
        let source = ImageSource::asset(name);
        let view: E = col![image(source.clone(), Text::verbatim("Logo")).size_hint(40.0, 20.0)];
        if in_row {
            super::note_row(&view.node);
        }
        // Laid out, as a list lays out its rows within a screen of the
        // view, but never drawn.
        let mut window = window_in(env_in(&bundle, 1.0), &view, size);
        let pictures = Rc::clone(&window.env().pictures);
        let start = Instant::now();
        loop {
            for serial in pictures.arrived() {
                window.relayout_serial(serial);
            }
            window.layout(size);
            if pictures.pending() == 0 {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "the picture never arrived");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(pictures.ready(&source, (40, 20)), in_row, "{name}");
    }
}

#[test]
fn an_animation_whose_frames_fail_asks_for_no_more_draws() {
    let bundle = Bundle::new("broken");
    // The first frame's codes are ones the decoder has no entry for yet,
    // which only decoding finds: the header reads, the frames do not.
    let mut file = blink();
    let at = file.iter().position(|&byte| byte == 0x2c).unwrap() + 11;
    let length = usize::from(file[at]);
    file[at + 1..at + 1 + length].fill(0xff);
    bundle.add("blink.gif", &file);
    let view: E = col![image(ImageSource::asset("blink"), Text::verbatim("Blinking"))];
    let mut env = env_in(&bundle, 1.0);
    env.reduce_motion = false;
    let size = Size::new(40.0, 40.0);
    let mut window = window_in(env, &view, size);
    settle(&mut window, size);
    let pictures = Rc::clone(&window.env().pictures);
    let start = Instant::now();
    let mut now = 0;
    // Drawn while the frames are decoded and found broken.
    while start.elapsed() < Duration::from_millis(300) {
        for serial in pictures.arrived() {
            window.relayout_serial(serial);
        }
        for serial in pictures.frames_due(Duration::from_millis(now)) {
            window.repaint_serial(serial);
        }
        paint_at(&mut window, now);
        now += 10;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(pictures.next_frame_in(), None);
    assert!(!pictures.awaiting_frames());
}

/// Paints at `now`.
fn paint_at(window: &mut WindowTree, now: u64) -> Vec<u8> {
    window.set_time(Duration::from_millis(now));
    pixels(window, 40, 40)
}

fn animated(name: &str, motion_reduced: bool, autoplay: bool) -> (Bundle, WindowTree) {
    let bundle = Bundle::new(name);
    bundle.add("blink.gif", &blink());
    let view: E =
        col![image(ImageSource::asset("blink"), Text::verbatim("Blinking")).autoplay(autoplay)];
    let mut env = env_in(&bundle, 1.0);
    env.reduce_motion = motion_reduced;
    let size = Size::new(40.0, 40.0);
    let mut window = window_in(env, &view, size);
    settle(&mut window, size);
    // The animation is made at the first draw after its frames arrive, and
    // has its first frame a moment later; until then it waits for it.
    let pictures = Rc::clone(&window.env().pictures);
    let start = Instant::now();
    loop {
        let _ = paint_at(&mut window, 0);
        if !pictures.awaiting_frames() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the first frame never came");
        std::thread::sleep(Duration::from_millis(2));
    }
    (bundle, window)
}

#[test]
fn an_animated_picture_plays_and_is_drawn_again_only_when_its_frame_is_due() {
    let (_bundle, mut window) = animated("plays", false, true);
    let pictures = Rc::clone(&window.env().pictures);
    let data = paint_at(&mut window, 0);
    assert!(near(pixel(&data, 40, 20, 20), RED));
    // The next frame is 100 ms away, and nothing is due before.
    assert_eq!(pictures.next_frame_in(), Some(Duration::from_millis(100)));
    assert!(pictures.frames_due(Duration::from_millis(50)).is_empty());
    let due = pictures.frames_due(Duration::from_millis(100));
    assert_eq!(due.len(), 1);
    window.repaint_serial(due[0]);
    let data = paint_at(&mut window, 120);
    assert!(near(pixel(&data, 40, 20, 20), GREEN));
}

#[test]
fn an_animated_picture_shows_fewer_frames_while_the_machine_saves_power() {
    let (_bundle, mut window) = animated("spares", false, true);
    let pictures = Rc::clone(&window.env().pictures);
    paint_at(&mut window, 0);
    let at = Duration::from_millis;
    assert_eq!(pictures.frames_due(at(100)).len(), 1);
    crate::power::hold(crate::Power::default().powered(false, true));
    paint_at(&mut window, 100);
    // As if its next frame came 10 ms later.
    pictures.hurry(at(110));
    assert!(pictures.frames_due(at(110)).is_empty(), "30 a second at most");
    let next = pictures.next_frame_in().expect("it goes on");
    assert!((at(22)..=at(34)).contains(&next), "{next:?}");
    assert_eq!(pictures.frames_due(at(134)).len(), 1);
}

#[test]
fn an_animation_that_is_not_drawn_again_stops_asking_for_frames() {
    let (_bundle, mut window) = animated("unseen", false, true);
    let pictures = Rc::clone(&window.env().pictures);
    paint_at(&mut window, 0);
    assert_eq!(pictures.frames_due(Duration::from_millis(100)).len(), 1);
    // Off screen, or in a window nobody sees: no draw follows.
    assert!(pictures.frames_due(Duration::from_millis(400)).is_empty());
    assert_eq!(pictures.next_frame_in(), None);
}

#[test]
fn reduced_motion_rests_on_the_first_frame_and_plays_once_when_asked() {
    let (_bundle, mut window) = animated("reduced", true, true);
    let data = paint_at(&mut window, 0);
    assert!(near(pixel(&data, 40, 2, 2), RED));
    // A play button is over it, and it is in the focus order.
    assert!(!near(pixel(&data, 40, 20, 20), RED), "the button's disc is over the middle");
    let data = paint_at(&mut window, 500);
    assert!(near(pixel(&data, 40, 2, 2), RED), "it rests");
    assert!(window.env().pictures.next_frame_in().is_none());
    let found = nodes(&mut window);
    assert!(found[0].node.actions().contains(&Action::Play));
    act(&mut window, Action::Play);
    let start = Instant::now();
    let mut now = 1000;
    let mut data = paint_at(&mut window, now);
    while !near(pixel(&data, 40, 2, 2), GREEN) {
        assert!(start.elapsed() < Duration::from_secs(10), "it never played on");
        std::thread::sleep(Duration::from_millis(2));
        // The clock goes on while the frames are decoded.
        now += 20;
        data = paint_at(&mut window, now);
    }
}

#[test]
fn without_autoplay_it_waits_and_play_and_pause_are_named_actions() {
    let (_bundle, mut window) = animated("manual", false, false);
    let data = paint_at(&mut window, 0);
    assert!(near(pixel(&data, 40, 2, 2), RED));
    let found = nodes(&mut window);
    assert!(found[0].node.actions().contains(&Action::Play));
    assert!(found[0].node.commands().iter().any(|(id, _)| id == crate::access::PLAY_ID));
    act(&mut window, Action::Play);
    paint_at(&mut window, 10);
    let found = nodes(&mut window);
    assert!(found[0].node.actions().contains(&Action::Pause));
    assert!(found[0].node.commands().iter().any(|(id, _)| id == crate::access::PAUSE_ID));
    act(&mut window, Action::Pause);
    let found = nodes(&mut window);
    assert!(found[0].node.actions().contains(&Action::Play));
}

/// Shows the window on a screen of twice the pixels, where the animation
/// is decoded again for its new size.
fn rescale(window: &mut WindowTree) {
    let mut env = window.env().clone();
    env.scale = 2.0;
    window.set_env(env);
    let pictures = Rc::clone(&window.env().pictures);
    let start = Instant::now();
    loop {
        for serial in pictures.arrived() {
            window.relayout_serial(serial);
        }
        window.layout(Size::new(40.0, 40.0));
        window.set_time(Duration::ZERO);
        let _ = pixels(window, 80, 80);
        if !pictures.awaiting_frames() && pictures.pending() == 0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the frames never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Whether the picture offers Pause, as one that plays does.
fn plays(window: &mut WindowTree) -> bool {
    nodes(window)[0].node.actions().contains(&Action::Pause)
}

#[test]
fn an_animation_the_person_paused_stays_paused_at_another_size() {
    let (_bundle, mut window) = animated("paused-size", false, true);
    act(&mut window, Action::Pause);
    rescale(&mut window);
    assert!(!plays(&mut window), "it plays again");
}

#[test]
fn an_animation_played_under_reduced_motion_goes_on_at_another_size() {
    let (_bundle, mut window) = animated("played-size", true, true);
    act(&mut window, Action::Play);
    rescale(&mut window);
    assert!(plays(&mut window), "it stopped");
}

#[test]
fn turning_reduced_motion_on_stops_an_animation_that_plays() {
    let (_bundle, mut window) = animated("reduced-later", false, true);
    assert!(plays(&mut window));
    let mut env = window.env().clone();
    env.reduce_motion = true;
    window.set_env(env);
    window.layout(Size::new(40.0, 40.0));
    assert!(!plays(&mut window), "it goes on playing");
}

#[test]
fn an_avatar_shows_a_bundle_picture_and_its_initials_until_it_arrives() {
    let bundle = Bundle::new("avatar");
    bundle.add("ada.svg", &square(16, 16, "blue"));
    let person = PersonName::new("Ada", "Lovelace");
    let view: E = col![avatar(&person, Some(ImageSource::asset("ada")))];
    let size = Size::new(60.0, 60.0);
    let mut window = window_in(env_in(&bundle, 1.0), &view, size);
    let first = pixels(&mut window, 60, 60);
    assert!(!near(pixel(&first, 60, 16, 16), BLUE), "the initials' disc until it arrives");
    settle(&mut window, size);
    let after = pixels(&mut window, 60, 60);
    assert!(near(pixel(&after, 60, 16, 16), BLUE));
    assert!(near(pixel(&after, 60, 6, 6), background()) || !near(pixel(&after, 60, 1, 1), BLUE));
}

#[test]
fn the_reasons_for_each_error_have_words() {
    use crate::image::ImageError;
    let catalog = Env::for_tests();
    for error in [
        ImageError::Unknown,
        ImageError::ExtraCodecs,
        ImageError::Damaged,
        ImageError::TooLarge,
        ImageError::Empty,
    ] {
        let words = catalog.text(&error.reason());
        assert!(!words.is_empty() && !words.starts_with("dukui-"), "{error:?}: {words}");
        assert!(words.ends_with('.'), "{words}");
    }
}

#[test]
fn a_picture_in_a_file_shows_and_a_written_file_shows_its_new_picture() {
    let bundle = Bundle::new("file");
    bundle.add("picture.svg", &square(40, 20, "red"));
    let path = bundle.0.join("images/picture.svg");
    let file = crate::FileRef::at(&path);
    let size = Size::new(100.0, 50.0);
    let show = |env: Env| {
        let view: E = col![image(ImageSource::file(&file), Text::verbatim("Photo"))];
        let mut window = window_in(env, &view, size);
        settle(&mut window, size);
        pixel(&pixels(&mut window, 100, 50), 100, 20, 10)
    };
    let env = env_in(&bundle, 1.0);
    let pictures = Rc::clone(&env.pictures);
    assert!(near(show(env), RED));
    let before = ImageSource::file(&file);
    assert_eq!(ImageSource::file(&file), before);
    file.write_blocking(&square(40, 20, "#00ff00")).unwrap();
    assert_ne!(ImageSource::file(&file), before);
    let mut env = env_in(&bundle, 1.0);
    env.pictures = pictures;
    assert!(near(show(env), GREEN));
}

#[test]
fn a_file_that_is_not_there_says_the_picture_was_not_found() {
    let bundle = Bundle::new("nofile");
    let source = ImageSource::file(&crate::FileRef::at(bundle.0.join("gone.png")));
    let view: E = col![image(source, Text::verbatim("Gone")).size_hint(40.0, 20.0)];
    let size = Size::new(100.0, 50.0);
    let mut window = window_in(env_in(&bundle, 1.0), &view, size);
    settle(&mut window, size);
    let found = nodes(&mut window);
    let picture = found.iter().find(|node| node.node.name() == Some(&Text::verbatim("Gone")));
    assert_eq!(
        picture.and_then(|node| node.node.description()),
        Some(&Text::message("dukui-image-missing"))
    );
}
