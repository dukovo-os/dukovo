// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the six widgets (section 40.2 of the design): each
//! widget in the 12 variants, three schemes, 100 and 200 percent text and
//! both directions, at the scales 1, 1.25, 1.5 and 2, drawn by one thread,
//! two and eight, which must draw the same bytes.
//!
//! A widget's images at one scale are one sheet in `tests/golden/`: its
//! twelve variants in three columns, one for each scheme, and four rows,
//! 100 percent left to right, 100 percent right to left, and the same at
//! 200 percent. The sheets show the looks that need no pointer; the
//! pointer's looks are held to their tokens in `tests`.
//!
//! The sheet at the scale 1 is a picture, to be looked at in a review. The
//! others show the same at finer steps, so of them the checksum is kept, in
//! `NAME.sums`; a few that hairlines and small letters matter most in are a
//! picture at 1.25 too ([`SEEN`]).
//!
//! `DUKUI_BLESS=1 cargo test -p dukui --features testing golden` writes
//! the images again.

use std::path::PathBuf;
use std::rc::Rc;

use dukui_render::color::Color;
use dukui_render::golden::{self, Golden, Picture};
use dukui_render::tiles::{CallingThread, Renderer, TileWorkers};
use dukui_text::{TextStyle, Truncate};
use dukui_tokens::Resolved;
use toml::Table;

use super::tests::{Cmd, E, locked};
use super::{Mark, box_line, button, card, facts, image, line_box, progress, swatch, text, toggle};
use crate::element::{Element, Node};
use crate::image::{Alpha, DEFAULT_BUDGET, Image, ImageSource, Pictures};
use crate::layout::{Length, Size};
use crate::style::{ControlSize, Corner, Outline, Scheme};
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Direction, Env, Shared};
use crate::{IntoElement, Text, col, menu, row};

const SCALES: [f64; 4] = [1.0, 1.25, 1.5, 2.0];

/// The sheets that are a picture at [`SEEN_AT`] too, so that a person sees
/// how lines of one pixel and small letters come out between two pixels.
const SEEN: [&str; 6] = ["button", "calendar", "code-marks", "form", "menu", "tabs"];

/// The scale at which most lines fall between two pixels.
const SEEN_AT: f64 = 1.25;

/// The sheets of large looks, which take hundreds of kilobytes each. Their
/// picture, `NAME-schemes@1x`, has the first row alone, and the whole sheet is
/// kept as a checksum at every scale.
const LARGE: [&str; 34] = [
    "chart-moves",
    "chart_area",
    "chart_line",
    "chart_part",
    "chart_point",
    "chart_ring",
    "chart_rings",
    "chart_square",
    "choice_listed",
    "color-chooser",
    "color-chooser-wrong",
    "date_fields",
    "date_range_calendar",
    "emoji",
    "emoji-picker",
    "file-fields",
    "filter-chip",
    "font-list",
    "graph_cell",
    "line_box",
    "merge",
    "merge-before",
    "merge-narrow",
    "rich-text",
    "rich-text-blocks",
    "rich-text-from-the-right",
    "rich-text-remote",
    "shelf",
    "step-row",
    "step-row-narrow",
    "text_more",
    "versions",
    "versions-beside",
    "versions-find",
];

/// The theme file that the tokens are read from.
const THEME: &str = include_str!("../../../../window-frame/themes/dukovo.toml");

/// The tokens of `scheme`: its app table laid over the dark one, as
/// window-frame lays them.
pub(crate) fn tokens(scheme: Scheme) -> Resolved {
    fn lay(under: &mut Table, over: &Table) {
        for (key, value) in over {
            match (under.get_mut(key), value) {
                (Some(toml::Value::Table(under)), toml::Value::Table(over)) => lay(under, over),
                _ => {
                    under.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let file: Table = THEME.parse().expect("the theme file is TOML");
    let mut app = file["app"].as_table().expect("an app table").clone();
    let over = match scheme {
        Scheme::Light => Some("light"),
        Scheme::HighContrast => Some("high-contrast"),
        _ => None,
    };
    if let Some(over) = over {
        lay(&mut app, file[over]["app"].as_table().expect("the scheme's app table"));
    }
    Resolved::from_table(&app).expect("the theme's tokens")
}

/// The environment of one variant at `scale`.
pub(crate) fn env(scheme: Scheme, text_size: f64, direction: Direction, scale: f64) -> Env {
    env_with(scheme, text_size, direction, scale, false)
}

/// The test bundle, whose `images` the pictures of the golden images read.
fn bundle() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/bundle")
}

/// `env`, with the person reducing motion where `reduce_motion`, and the
/// test bundle's pictures.
fn env_with(
    scheme: Scheme,
    text_size: f64,
    direction: Direction,
    scale: f64,
    reduce_motion: bool,
) -> Env {
    let mut shared = Shared::for_tests();
    shared.pictures = Rc::new(Pictures::new(Some(bundle()), DEFAULT_BUDGET));
    let mut env = Env::new(scheme, Rc::new(tokens(scheme)), &shared);
    env.reduce_motion = reduce_motion;
    env.scale = scale;
    env.text_size = text_size;
    env.direction = direction;
    locked(env)
}

/// The panel of `view` in one variant, `size` logical pixels across.
pub(crate) fn panel<C>(
    view: &Element<C>,
    size: Size,
    variant: (Scheme, f64, Direction),
    scale: f64,
    workers: &dyn TileWorkers,
) -> Picture {
    panel_with(&view.node, size, variant, scale, false, &|_| {}, workers)
}

/// `panel`, after `prepare` has had its tree.
pub(crate) fn panel_after<C>(
    view: &Element<C>,
    size: Size,
    variant: (Scheme, f64, Direction),
    scale: f64,
    prepare: &dyn Fn(&mut WindowTree),
) -> Picture {
    panel_with(&view.node, size, variant, scale, false, prepare, &CallingThread)
}

/// `panel`, with the person reducing motion where `reduce_motion`. Every
/// decode in view is waited for before the picture is drawn, as the design
/// says of golden images (section 22.5).
fn panel_with(
    view: &Rc<Node>,
    size: Size,
    variant: (Scheme, f64, Direction),
    scale: f64,
    reduce_motion: bool,
    prepare: &dyn Fn(&mut WindowTree),
    workers: &dyn TileWorkers,
) -> Picture {
    let (scheme, text_size, direction) = variant;
    let mut window = WindowTree::new(env_with(scheme, text_size, direction, scale, reduce_motion));
    window.show(view);
    window.layout(size);
    prepare(&mut window);
    let pictures = Rc::clone(&window.env().pictures);
    let start = std::time::Instant::now();
    loop {
        for serial in pictures.arrived() {
            window.relayout_serial(serial);
        }
        window.layout(size);
        window.paint();
        if pictures.pending() == 0 {
            break;
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "a picture never arrived");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    for serial in pictures.arrived() {
        window.relayout_serial(serial);
    }
    window.layout(size);
    // An animation's first frame is decoded a moment after it is asked
    // for, and drawn at the draw after.
    if reduce_motion {
        let waited = std::time::Instant::now();
        while pictures.awaiting_frames() || waited.elapsed() < std::time::Duration::from_millis(50)
        {
            window.paint();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    let scene = window.paint();
    golden::draw(&scene, size.width, size.height, &golden::scalar_renderer(), workers)
}

/// Every widget's sheet at every scale.
pub(crate) fn sheets<C>(name: &str, size: Size, view: &Element<C>) {
    sheets_with(name, size, view, false);
}

/// `sheets`, with the person reducing motion where `reduce_motion`.
pub(crate) fn sheets_with<C>(name: &str, size: Size, view: &Element<C>, reduce_motion: bool) {
    drawn(name, size, &|_| Rc::clone(&view.node), reduce_motion, &|_| {}, &SCALES);
}

/// `sheets` of a look that holds colors of the scheme it is drawn in, which
/// `view` makes.
pub(crate) fn sheets_in_scheme<C>(name: &str, size: Size, view: &dyn Fn(Scheme) -> Element<C>) {
    drawn(name, size, &|scheme| view(scheme).node, false, &|_| {}, &SCALES);
}

/// `sheets` at one and two pixels alone, for large looks of whose edges no
/// other scale says more.
pub(crate) fn sheets_at_whole_scales<C>(name: &str, size: Size, view: &Element<C>) {
    drawn(name, size, &|_| Rc::clone(&view.node), false, &|_| {}, &[1.0, 2.0]);
}

/// `sheets`, after `prepare` has had each panel's tree, for a look that an
/// event leaves a widget in.
pub(crate) fn sheets_after<C>(
    name: &str,
    size: Size,
    view: &Element<C>,
    prepare: &dyn Fn(&mut WindowTree),
) {
    drawn(name, size, &|_| Rc::clone(&view.node), false, prepare, &SCALES);
}

fn drawn(
    name: &str,
    size: Size,
    view: &dyn Fn(Scheme) -> Rc<Node>,
    reduce_motion: bool,
    prepare: &dyn Fn(&mut WindowTree),
    scales: &[f64],
) {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut goldens = Golden::new(folder, std::env::temp_dir().join("dukui-golden"));
    let schemes = [Scheme::Dark, Scheme::Light, Scheme::HighContrast];
    let rows = [
        (1.0, Direction::LeftToRight),
        (1.0, Direction::RightToLeft),
        (2.0, Direction::LeftToRight),
        (2.0, Direction::RightToLeft),
    ];
    let is_large = LARGE.contains(&name);
    for &scale in scales {
        let sheet_of = |rows: &[(f64, Direction)], workers: &dyn TileWorkers| {
            let panels: Vec<Picture> = rows
                .iter()
                .flat_map(|&(text_size, direction)| {
                    schemes.map(|scheme| (scheme, text_size, direction))
                })
                .map(|variant| {
                    let view = view(variant.0);
                    panel_with(&view, size, variant, scale, reduce_motion, prepare, workers)
                })
                .collect();
            Picture::sheet(&panels, schemes.len())
        };
        let sheet = |_: &Renderer, workers: &dyn TileWorkers| sheet_of(&rows, workers);
        let at_scale = format!("{name}@{scale}x");
        if is_large && scale == 1.0 {
            let first = |_: &Renderer, workers: &dyn TileWorkers| sheet_of(&rows[..1], workers);
            goldens.check_with(&format!("{name}-schemes@1x"), &[], first);
        }
        if (scale == 1.0 && !is_large) || (scale == SEEN_AT && SEEN.contains(&name)) {
            goldens.check_with(&at_scale, &[2, 8], sheet);
        } else {
            goldens.check_sum_with(name, &at_scale, &[2, 8], sheet);
        }
    }
    goldens.finish();
}

fn gradient_image(width: u16, height: u16) -> Image {
    let mut pixels = Vec::with_capacity(usize::from(width) * usize::from(height) * 4);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x * 255 / (width - 1), y * 255 / (height - 1));
            let checker = (x / 4 + y / 4) % 2 == 0;
            let shade = if checker { 255 } else { 205 };
            pixels.extend_from_slice(&[u as u8, v as u8, shade, 255]);
        }
    }
    Image::new(width, height, pixels, Alpha::Straight).expect("an image of its size")
}

#[test]
fn text_in_its_variants() {
    let words = |words: &'static str| Text::verbatim(words);
    let view: E = col![
        text(words("A main instruction")).heading(),
        text(words("A group header")).group_header(),
        text(words("A category")).category(),
        text(words("The quick brown fox jumps over the lazy dog")),
        text(words("A caption in the muted color")).caption(),
        text(words("let total = 42;")).mono(),
        text(words("10:42")).display(),
        text(words("Quarterly report, draft 3, with notes.pdf"))
            .single_line()
            .truncate(Truncate::Middle),
        text(words("Found: the matching letters")).marked(std::iter::once(7..10), Mark::Highlight),
        text(words("Struck and code"))
            .marked(std::iter::once(0..6), Mark::Struck)
            .marked(std::iter::once(11..15), Mark::Code),
        text(words("Larger")).style(TextStyle::body().size(18.0)),
    ]
    .padding(8.0)
    .spacing(3.0);
    sheets("text", Size::new(170.0, 330.0), &view);
}

#[test]
fn facts_in_their_variants() {
    let words = |words: &'static str| text(Text::verbatim(words)).into_element();
    let owner = row![words("Alice"), button(Cmd::Save)].spacing(8.0);
    let view: E = col![facts([
        (Text::verbatim("Size"), words("2.1 MB")),
        (Text::verbatim("Where it is"), words("In a folder whose name takes more than a line")),
        (Text::verbatim("Owner"), owner),
    ])]
    .padding(8.0);
    sheets("facts", Size::new(260.0, 150.0), &view);
}

#[test]
fn images_in_their_variants() {
    let held = ImageSource::held(gradient_image(40, 28));
    let view: E = col![
        image(held.clone(), Text::verbatim("A test card")),
        row![
            image(held.clone(), Text::verbatim("Smaller")).width(Length::Fixed(24.0)),
            crate::image::decorative(held).width(Length::Fixed(16.0)).height(Length::Fixed(16.0)),
        ]
        .spacing(8.0),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("image", Size::new(100.0, 90.0), &view);
}

#[test]
fn buttons_in_their_variants() {
    let view: E = col![
        button(Cmd::Save),
        button(Cmd::Save).primary(),
        button(Cmd::Locked(false)),
        row![button(Cmd::Save).icon_only(), button(Cmd::Save).badge(3)].spacing(7.0),
        button(Cmd::Save).content(
            row![text(Text::verbatim("Calendar")), text(Text::verbatim("10:42")).caption()]
                .spacing(5.0)
        ),
    ]
    .padding(8.0)
    .spacing(7.0);
    sheets("button", Size::new(220.0, 190.0), &view);
}

#[test]
fn a_pill_with_an_icon_and_without() {
    let view: E = row![button(Cmd::Save).pill("folder"), button(Cmd::Pin(true)).pill("")]
        .spacing(8.0)
        .padding(8.0);
    sheets("button_pill", Size::new(200.0, 50.0), &view);
}

#[test]
fn a_plate_with_its_buttons_over_a_scene() {
    let view: E = card(
        row![button(Cmd::Save).prominent(), button(Cmd::Pin(true)), button(Cmd::Locked(false))]
            .spacing(9.0)
            .control_size(ControlSize::Scene),
    )
    .over_scene()
    .into_element();
    sheets("plate", Size::new(360.0, 70.0), &col![view].padding(12.0));
}

#[test]
fn toggles_in_their_variants() {
    let view: E = col![
        toggle(false, Cmd::Pin),
        toggle(true, Cmd::Pin),
        toggle(false, Cmd::Locked),
        toggle(false, Cmd::Pin).switch().width(Length::Fixed(190.0)),
        toggle(true, Cmd::Pin).switch().width(Length::Fixed(190.0)),
        toggle(true, Cmd::Locked).switch().width(Length::Fixed(190.0)),
        row![toggle(false, Cmd::Pin).as_button(), toggle(true, Cmd::Pin).as_button()].spacing(7.0),
        toggle(true, Cmd::Pin).as_button().content(text(Text::verbatim("Pinned")).caption()),
    ]
    .padding(8.0)
    .spacing(7.0);
    sheets("toggle", Size::new(210.0, 250.0), &view);
}

#[test]
fn toggles_without_their_labels() {
    let line = |name, toggle: E| box_line(text(Text::verbatim(name))).at_end(toggle);
    let view = line_box([
        line("Browser", toggle(true, Cmd::Pin).bare().into_element()),
        line("Meeting", toggle(false, Cmd::Pin).bare().into_element()),
        line("Terminal", toggle(true, Cmd::Locked).bare().into_element()),
        line("Mail", toggle(true, Cmd::Pin).switch().bare().into_element()),
    ]);
    let view: E = col![view].padding(8.0);
    sheets("toggle_bare", Size::new(210.0, 162.0), &view);
}

#[test]
fn a_toggle_whose_label_takes_several_lines() {
    let view: E = col![
        toggle(true, Cmd::Pin).width(Length::Fixed(60.0)),
        toggle(false, Cmd::Pin).switch().width(Length::Fixed(78.0)),
    ]
    .spacing(8.0)
    .padding(8.0);
    sheets("toggle_wrapped", Size::new(110.0, 130.0), &view);
}

#[test]
fn options_beside_the_button_that_they_are_of() {
    let delay = || {
        menu::menu_button(
            Text::verbatim("At once"),
            menu![Text::verbatim("At once"), menu::item(Cmd::Save)],
        )
    };
    let view: E = col![
        row![
            toggle(true, Cmd::Pin).as_option(),
            toggle(false, Cmd::Pin).as_option(),
            delay().as_option(),
        ]
        .spacing(6.0),
        row![toggle(true, Cmd::Locked).as_option(), toggle(false, Cmd::Locked).as_option()]
            .spacing(6.0),
    ]
    .padding(8.0)
    .spacing(7.0);
    sheets("option", Size::new(250.0, 70.0), &view);
}

#[test]
fn progress_in_its_variants() {
    let wide = |bar: crate::Bar| bar.width(Length::Fixed(170.0));
    let view: E = col![
        wide(progress(0.0)),
        wide(progress(0.4)),
        wide(progress(1.0)),
        wide(progress(0.4).paused(true)),
        wide(progress::busy()),
        row![progress::ring(), text(Text::verbatim("Checking")).caption()].spacing(7.0),
    ]
    .padding(8.0)
    .spacing(9.0);
    sheets("progress", Size::new(190.0, 130.0), &view);
}

#[test]
fn swatches_in_their_variants() {
    const LABELS: [&str; 12] = [
        "#E5484D", "#F08C2E", "#E9C53A", "#3FA34D", "#3CC4A8", "#2A9DB0", "#2C7FD4", "#5B5BD6",
        "#9156C9", "#D6589F", "#9A6B4B", "#7A828C",
    ];
    let dots = |from: usize| {
        let swatches: Vec<E> = LABELS[from..from + 6]
            .iter()
            .map(|hex| swatch(Color::hex(hex), Text::verbatim("A label")).into_element())
            .collect();
        crate::layout::wrap(swatches).spacing(6.0)
    };
    let view: E = col![
        dots(0),
        dots(6),
        row![
            swatch(Color::hex("#3FA34D"), Text::verbatim("Work"))
                .shape(Outline::Rounded(Corner::Button)),
            text(Text::verbatim("Work")),
            swatch(Color::hex("#D6589F"), Text::verbatim("Family")),
            text(Text::verbatim("Family")),
        ]
        .spacing(5.0),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("swatch", Size::new(120.0, 90.0), &view);
}

#[test]
fn the_calling_thread_draws_what_two_and_eight_do() {
    let view: E = col![button(Cmd::Save).primary()].padding(8.0);
    let variant = (Scheme::Dark, 1.0, Direction::LeftToRight);
    let size = Size::new(120.0, 50.0);
    let one = panel(&view, size, variant, 1.25, &CallingThread);
    for count in [1, 2, 8] {
        assert_eq!(panel(&view, size, variant, 1.25, &golden::Threads(count)), one);
    }
}
