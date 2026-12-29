// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The theme and the fonts of a game's view, as its loop reads them.

use crate::gpu::*;
use crate::prelude::*;
use crate::style::{Scheme, Token};
use crate::testing::TestApp;

/// How a frame found the theme: its scheme, the color of text, whether
/// motion is reduced, and how wide a word is.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    scheme: Scheme,
    text: Color,
    still: bool,
    word: f64,
}

#[derive(Commands)]
enum Placard {
    #[command(internal)]
    Drew(Seen),
}

/// A placard that rests after each frame, with a word on it.
struct Words;

impl CanvasContent for Words {
    type Input = ();
    type Command = Placard;

    fn new((): &()) -> Words {
        Words
    }

    fn update(&mut self, (): &()) -> Redraw {
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<Placard>, painter: &mut Painter<'_>) -> Next {
        let theme = frame.theme();
        let text = theme.color(Token::Text);
        let word = frame.layout_text("Paused", &TextStyle::heading(), None);
        frame.draw_text(painter, &word, Point::new(8.0, 8.0), text);
        frame.send(Placard::Drew(Seen {
            scheme: theme.scheme(),
            text,
            still: theme.reduce_motion(),
            word: word.width(),
        }));
        Next::Idle
    }
}

/// An app with the placard in a region in a scheme, or in the window's own.
struct Table(Option<Scheme>);

impl Component for Table {
    type Command = Placard;

    fn view(&self) -> Element<Placard> {
        let placard = game_canvas::<Words>(()).describe(Text::verbatim("A placard"));
        match self.0 {
            Some(scheme) => col![placard].scheme(scheme),
            None => col![placard],
        }
    }

    fn run(&mut self, _: Placard, _: &mut Cx<Table>) {}
}

/// What the frames saw since the last time this was asked.
fn seen(app: &mut TestApp) -> Vec<Seen> {
    app.settle();
    app.frame_sends::<Placard>().into_iter().map(|Placard::Drew(seen)| seen).collect()
}

#[test]
fn a_loop_that_rests_draws_again_in_the_theme_the_person_turns_to() {
    let mut app = TestApp::showing(Table(None));
    let first = seen(&mut app);
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!((first[0].scheme, first[0].still), (Scheme::Dark, false));
    app.set_scheme(Scheme::Light);
    let light = seen(&mut app);
    assert_eq!(light.len(), 1, "{light:?}");
    assert_eq!(light[0].scheme, Scheme::Light);
    assert_ne!(light[0].text, first[0].text);
    app.set_reduce_motion(true);
    assert!(seen(&mut app).iter().all(|seen| seen.still));
}

#[test]
fn a_loop_reads_the_theme_of_the_region_its_view_is_in() {
    let mut app = TestApp::showing(Table(Some(Scheme::Light)));
    assert_eq!(seen(&mut app)[0].scheme, Scheme::Light);
}

#[test]
fn a_loop_s_words_are_as_large_as_the_person_has_text() {
    let mut app = TestApp::showing(Table(None));
    let word = seen(&mut app)[0].word;
    app.set_text_size(200);
    // In logical pixels, of which the window now has half as many.
    let larger = seen(&mut app);
    assert!(!larger.is_empty(), "the view is half as large, so it draws again");
    assert!((larger[0].word - word).abs() < 1.0, "{} and {word}", larger[0].word);
}
