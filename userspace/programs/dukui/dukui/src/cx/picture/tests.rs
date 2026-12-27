// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures of what a window shows, as a command takes them.

use std::cell::RefCell;
use std::rc::Rc;

use crate::gpu::*;
use crate::image::ImageKind;
use crate::prelude::*;
use crate::testing::{TestApp, run};

const GROUND: [u8; 4] = [0x1B, 0x2A, 0x41, 0xFF];
const BALL: [u8; 4] = [0xF2, 0xC1, 0x4E, 0xFF];

#[derive(Commands)]
enum Album {
    /// Take a picture of the element of this name.
    #[command(internal)]
    Take(String),
    #[command(internal)]
    Taken(Carried<Option<Image>>),
    #[command(internal)]
    Save(Option<FileRef>),
    #[command(internal)]
    Saved(bool),
}

/// A ball that rolls to the right, a pixel a frame.
struct Ball(f64);

impl CanvasContent for Ball {
    type Input = ();
    type Command = Album;

    fn new((): &()) -> Ball {
        Ball(0.0)
    }

    fn update(&mut self, (): &()) -> Redraw {
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<Album>, painter: &mut Painter<'_>) -> Next {
        self.0 += 1.0;
        let all = Rect::new(Point::new(0.0, 0.0), frame.size());
        painter.fill(&all, Color::hex("#1B2A41"));
        let at = Point::new(self.0, 0.0);
        painter.fill(&Rect::new(at, Size::new(4.0, 4.0)), Color::hex("#F2C14E"));
        Next::Frame
    }
}

/// What a picture asked for was, none where there was none, and whether it
/// was saved.
#[derive(Default)]
struct Got {
    taken: Vec<Option<Image>>,
    saved: bool,
}

#[derive(Clone, Default)]
struct Pages(Rc<RefCell<Got>>);

impl Component for Pages {
    type Command = Album;

    fn view(&self) -> Element<Album> {
        let field = game_canvas::<Ball>(()).describe(Text::verbatim("A ball"));
        let field =
            field.width(Length::Fixed(40.0)).height(Length::Fixed(20.0)).id("field".to_owned());
        let page = canvas(|painter, cx| {
            let half = Size::new(cx.size().width / 2.0, cx.size().height);
            painter.fill(&Rect::new(Point::new(0.0, 0.0), half), cx.color(Token::Background));
        });
        let page = page
            .describe(Text::verbatim("A page"))
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(10.0))
            .id("page".to_owned());
        // The page is out of the window's sight, all but a part.
        col![field, col![page].scheme(Scheme::Light)].align(Align::Start)
    }

    fn run(&mut self, command: Album, cx: &mut Cx<Pages>) {
        match command {
            Album::Take(name) => {
                cx.picture_of(name, Album::Taken);
            }
            Album::Taken(picture) => {
                self.0.borrow_mut().taken.push(picture.into_inner());
                cx.save_file(FileRequest::save("field.png"), Album::Save);
            }
            Album::Save(None) => {}
            Album::Save(Some(file)) => {
                let Some(image) = self.0.borrow().taken[0].clone() else { return };
                let write = move || {
                    image.encode(ImageKind::Png).is_ok_and(|png| file.write_blocking(&png).is_ok())
                };
                cx.spawn_blocking(write, Album::Saved);
            }
            Album::Saved(saved) => self.0.borrow_mut().saved = saved,
        }
    }
}

/// The pixel of `image` at `x` and `y`.
fn pixel(image: &Image, x: usize, y: usize) -> [u8; 4] {
    let at = (y * usize::from(image.width()) + x) * 4;
    image.drawn_pixels()[at..at + 4].try_into().unwrap()
}

/// The app after a frame of its game, asked for a picture of `name`, and what
/// it got.
fn asked_for(name: &str) -> (TestApp, Pages) {
    let pages = Pages::default();
    let mut app = TestApp::showing(pages.clone());
    app.settle();
    app.run(Album::Take(name.into()));
    app.settle();
    (app, pages)
}

#[test]
fn a_picture_of_a_game_s_view_has_its_ground_and_the_loop_s_last_frame() {
    let (mut app, pages) = asked_for("field");
    let folder = app.test_folder();
    let path = folder.path().join("field.png");
    app.answer_file_chooser([&path]);
    app.settle();
    let state = pages.0.borrow();
    let image = state.taken[0].as_ref().expect("a picture of the field");
    assert_eq!((image.width(), image.height()), (40, 20));
    let row = |x| pixel(image, x, 2);
    let ball: Vec<usize> = (0..40).filter(|x| row(*x) == BALL).collect();
    assert_eq!(ball.len(), 4, "the ball is whole, at {ball:?}");
    assert_eq!(pixel(image, 30, 15), GROUND);
    assert!(state.saved);
    let saved = Image::decode(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved.drawn_pixels(), image.drawn_pixels());
}

#[test]
fn a_picture_of_a_view_is_in_its_region_s_scheme_and_clear_where_it_draws_nothing() {
    let (_app, pages) = asked_for("page");
    let state = pages.0.borrow();
    let image = state.taken[0].as_ref().expect("a picture of the page");
    assert_eq!((image.width(), image.height()), (20, 10));
    let light = pixel(image, 2, 2);
    assert!(light[..3].iter().all(|part| *part > 200) && light[3] == 255, "{light:?}");
    assert_eq!(pixel(image, 15, 5), [0; 4]);
}

#[test]
fn a_name_the_view_does_not_have_gives_no_picture() {
    let (_app, pages) = asked_for("cellar");
    assert!(matches!(pages.0.borrow().taken[..], [None]));
}

#[test]
fn a_command_tested_alone_says_which_picture_it_took() {
    let effects = run(&mut Pages::default(), Album::Take("page".into()));
    assert_eq!(effects.pictures_of::<String>(), ["page"]);
}
