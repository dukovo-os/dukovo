// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's look, told to every program (`dukovo_look_v1`,
//! ADR 1024, dukovo-look(7)): what a program hears on binding, how it
//! reads the table of tokens, and that a change reaches every program
//! that listens, in one batch.

use dukui_tokens::{Resolved, Token};
use smithay::output::{Output, PhysicalProperties, Subpixel as OutputSubpixel};
use window_frame::theme::{Scheme, Size, Source};
use window_protocols::look::{self, Measurement, Renderer, Subpixel, Temperature, reduce};
use window_test::LookSaid;

use super::glass::dress;
use super::who::app;
use super::{Program, World};
use crate::appearance::subpixel_of;
use crate::settings::{Locale, Looks, Settings};

/// The test program's application, which names no bundle.
const WINDOW_TEST: &str = "org.dukovo.window-test";

/// Has `program` bind the look and says what it heard.
fn hears(world: &mut World, program: &Program) -> LookSaid {
    world.ask(program, |client| {
        client.hear_look().unwrap();
        client.look_said().unwrap()
    })
}

/// What `program` has heard of the look since it bound it.
fn heard(world: &mut World, program: &Program) -> LookSaid {
    world.ask(program, |client| client.look_said().unwrap())
}

/// The table `program` reads from the file the look gave it.
fn table(world: &mut World, program: &Program) -> Resolved {
    let bytes = world.ask(program, |client| client.look_tokens().unwrap());
    Resolved::read(&bytes.expect("no file of tokens")).unwrap()
}

/// Has the desktop be as `settings` say, with nothing fading, which
/// every test's desktop has as the person may have it.
fn set(world: &mut World, settings: Settings) {
    let look = Looks { still: true, ..settings.look };
    world.desktop.set(&Settings { look, ..settings }).unwrap();
    world.settle();
}

#[test]
fn a_program_that_binds_hears_every_event_and_then_done() {
    let mut world = World::one_screen();
    let program = world.program();
    let said = hears(&mut world, &program);
    assert_eq!(said.batches, 1);
    assert_eq!(said.scheme, look::Scheme::Dark);
    let window =
        (said.window_color.name.as_str(), said.window_color.rgb, said.window_color.intensity);
    assert_eq!(window, ("twilight", 0x1d_4e94, 42));
    assert_eq!(said.text_size, 100);
    // The tests' desktop has nothing fade.
    assert_eq!(said.reduce, reduce::MOTION);
    assert_eq!(said.renderer, Renderer::Basic);
    assert_eq!(said.desktop_style, "horizon");
    assert_eq!(said.languages, ["en-US"]);
    assert_eq!(said.formats, "en-US");
    assert_eq!((said.measurement, said.temperature), (Measurement::Metric, Temperature::Celsius));
    assert!(said.tokens_size.is_some_and(|size| size > 1000));
}

#[test]
fn the_table_is_read_from_a_file_of_the_size_the_event_gave() {
    let mut world = World::one_screen();
    let program = world.program();
    let said = hears(&mut world, &program);
    let bytes = world.ask(&program, |client| client.look_tokens().unwrap()).unwrap();
    assert_eq!(bytes.len(), said.tokens_size.unwrap() as usize);
    assert_eq!(bytes, Resolved::built_in().write().into_bytes());
    assert_eq!(table(&mut world, &program), *Resolved::built_in());
}

#[test]
fn a_program_hears_nothing_before_it_binds() {
    let mut world = World::one_screen();
    let program = world.program();
    let refused = world.ask(&program, window_test::Client::look_said);
    assert!(refused.unwrap_err().contains("does not hear the look"));
}

#[test]
fn a_program_hears_the_new_scheme_with_its_table_after_a_change() {
    let mut world = World::one_screen();
    let program = world.program();
    hears(&mut world, &program);
    dress(&mut world, Looks { scheme: Scheme::Light, ..Looks::default() });
    let said = heard(&mut world, &program);
    assert_eq!((said.batches, said.scheme), (2, look::Scheme::Light));
    let light = Source::built_in().app_tokens(Scheme::Light);
    let read = table(&mut world, &program);
    assert_eq!(read, light);
    assert_ne!(read.color(Token::Text), Resolved::built_in().color(Token::Text));
    dress(&mut world, Looks { scheme: Scheme::HighContrast, ..Looks::default() });
    let said = heard(&mut world, &program);
    assert_eq!(
        (said.batches, said.scheme, said.renderer),
        (3, look::Scheme::HighContrast, Renderer::Basic)
    );
    assert_eq!(table(&mut world, &program), Source::built_in().app_tokens(Scheme::HighContrast));
}

#[test]
fn a_change_reaches_every_program_that_listens_and_is_one_batch() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program_as(app("org.example.notes")));
    hears(&mut world, &first);
    hears(&mut world, &second);
    // The window color, its intensity and the text size are one batch.
    let looks = Looks {
        colour: Some("duke".into()),
        intensity: Some(60),
        size: Size::Larger,
        glass: true,
        scheme: Scheme::Light,
        ..Looks::default()
    };
    dress(&mut world, looks);
    for program in [&first, &second] {
        let said = heard(&mut world, program);
        assert_eq!(said.batches, 2);
        assert_eq!(said.scheme, look::Scheme::Light);
        assert_eq!(
            (said.window_color.name.as_str(), said.window_color.rgb, said.window_color.intensity),
            ("duke", 0xc8_873a, 60)
        );
        assert_eq!((said.text_size, said.renderer), (133, Renderer::Glass));
    }
    // A change that changes nothing sends nothing.
    let same = Looks {
        colour: Some("duke".into()),
        intensity: Some(60),
        size: Size::Larger,
        glass: true,
        scheme: Scheme::Light,
        ..Looks::default()
    };
    dress(&mut world, same);
    assert_eq!(heard(&mut world, &first).batches, 2);
}

#[test]
fn reduced_transparency_makes_the_frames_basic_and_is_told() {
    let mut world = World::one_screen();
    let program = world.program();
    hears(&mut world, &program);
    dress(&mut world, Looks { glass: true, ..Looks::default() });
    assert_eq!(heard(&mut world, &program).renderer, Renderer::Glass);
    dress(&mut world, Looks { glass: true, opaque: true, ..Looks::default() });
    set(
        &mut world,
        Settings {
            look: Looks { glass: true, opaque: true, ..Looks::default() },
            ..Settings::default()
        },
    );
    let said = heard(&mut world, &program);
    assert_eq!(said.renderer, Renderer::Basic);
    assert_eq!(said.reduce, reduce::MOTION | reduce::TRANSPARENCY);
}

#[test]
fn what_the_settings_say_of_style_languages_and_units_is_told_and_an_apps_language_is_its_first() {
    let mut world = World::one_screen();
    let (own, notes) = (world.program(), world.program_as(app("org.example.notes")));
    let mut locale = Locale {
        languages: vec!["de-AT".into(), "en".into()],
        formats: Some("de-DE".into()),
        measurement: Measurement::Uk,
        temperature: Temperature::Fahrenheit,
        ..Locale::default()
    };
    locale.apps.insert("org.example.notes".into(), "fr".into());
    locale.apps.insert(WINDOW_TEST.into(), "nl".into());
    hears(&mut world, &own);
    hears(&mut world, &notes);
    let look = Looks { style: crate::settings::Style::Meridian, ..Looks::default() };
    set(&mut world, Settings { look, locale, ..Settings::default() });
    let (own_said, notes_said) = (heard(&mut world, &own), heard(&mut world, &notes));
    // Only the people's own programs and root's are known by no bundle, so the
    // language chosen for the test program's name is not theirs.
    assert_eq!(own_said.languages, ["de-AT", "en"]);
    assert_eq!(notes_said.languages, ["fr", "de-AT", "en"]);
    for said in [&own_said, &notes_said] {
        assert_eq!(said.batches, 2);
        assert_eq!(said.desktop_style, "meridian");
        assert_eq!(said.formats, "de-DE");
        assert_eq!(
            (said.measurement, said.temperature),
            (Measurement::Uk, Temperature::Fahrenheit)
        );
    }
}

/// The file of its app's keys that `program` was sent, as text.
fn keys_of(world: &mut World, program: &Program) -> Option<String> {
    let bytes = world.ask(program, |client| client.look_app_keys().unwrap());
    bytes.map(|bytes| String::from_utf8(bytes).unwrap())
}

#[test]
fn an_app_is_told_the_keys_of_its_own_commands_alone_and_never_the_desktops() {
    let mut world = World::one_screen();
    let notes = world.program_as(app("org.example.notes"));
    let other = world.program_as(app("org.example.other"));
    let own = world.program();
    for program in [&notes, &other, &own] {
        hears(&mut world, program);
    }
    let mut settings = Settings::default();
    let written = serde_json::json!({
        "org.example.notes": {"notes.new": ["Super+L", "Ctrl+J"], "notes.find": []},
    });
    let mut reading = settings_file::Reading::new("test");
    settings.desktop_keys.lay_apps(&mut reading, "keys.apps", &written);
    set(&mut world, settings);
    let told = "notes.find\nnotes.new\tCtrl+J\n";
    assert_eq!(keys_of(&mut world, &notes).as_deref(), Some(told));
    assert_eq!(keys_of(&mut world, &other), None);
    assert_eq!(keys_of(&mut world, &own), None);
    // What is taken back is told too.
    set(&mut world, Settings::default());
    assert_eq!(keys_of(&mut world, &notes).as_deref(), Some(""));
}

#[test]
fn a_program_that_lets_go_hears_nothing_more_and_the_others_still_do() {
    let mut world = World::one_screen();
    let (leaving, staying) = (world.program(), world.program());
    hears(&mut world, &leaving);
    hears(&mut world, &staying);
    world.ask(&leaving, |client| client.look_no_more().unwrap());
    dress(&mut world, Looks { scheme: Scheme::Light, ..Looks::default() });
    assert_eq!(heard(&mut world, &staying).scheme, look::Scheme::Light);
    // A program that binds after the change hears the whole of it at once.
    let late = world.program();
    let said = hears(&mut world, &late);
    assert_eq!((said.batches, said.scheme), (1, look::Scheme::Light));
}

/// The orders `program` was last told, by screen name.
fn orders(world: &mut World, program: &Program) -> Vec<(String, Subpixel)> {
    let mut told = world.ask(program, |client| client.look_subpixels().unwrap());
    told.sort_by(|one, other| one.0.cmp(&other.0));
    told
}

#[test]
fn a_program_that_binds_version_2_is_told_each_outputs_order_and_the_firmware_s_is_none() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = world.program();
    hears(&mut world, &program);
    let told = orders(&mut world, &program);
    assert_eq!(told.len(), 2);
    assert!(told.iter().all(|(_, order)| *order == Subpixel::None));
}

#[test]
fn a_program_that_binds_version_1_is_told_no_order() {
    let mut world = World::one_screen();
    let program = world.program();
    world.ask(&program, |client| client.hear_look_at(1).unwrap());
    assert_eq!(heard(&mut world, &program).batches, 1);
    assert!(orders(&mut world, &program).is_empty());
}

#[test]
fn an_outputs_order_is_the_one_its_description_gives_and_unknown_is_none() {
    let order = |subpixel| {
        let properties = PhysicalProperties {
            size: (300, 200).into(),
            subpixel,
            make: String::new(),
            model: String::new(),
        };
        subpixel_of(&Output::new("test".into(), properties))
    };
    assert_eq!(order(OutputSubpixel::Unknown), Subpixel::None);
    assert_eq!(order(OutputSubpixel::None), Subpixel::None);
    assert_eq!(order(OutputSubpixel::HorizontalRgb), Subpixel::HorizontalRgb);
    assert_eq!(order(OutputSubpixel::HorizontalBgr), Subpixel::HorizontalBgr);
    assert_eq!(order(OutputSubpixel::VerticalRgb), Subpixel::VerticalRgb);
    assert_eq!(order(OutputSubpixel::VerticalBgr), Subpixel::VerticalBgr);
}
