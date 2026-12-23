// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window draws over its own frame (sections 7.2 and 7.3): the
//! content of `.title_bar(..)` in the title bar or in a strip under it, and
//! the frame under `.extend_glass()`.

use std::cell::RefCell;

use dukui_platform::{Area, FrameAct, OverFrame};
use dukui_render::geometry::Vector;
use dukui_text::Direction;

use crate::access::Role;
use crate::testing::TestApp;
use crate::widget::Length;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Part, Text, button, col, part, row,
};

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Tab,
    Page,
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::Tab => "test.tab",
            Do::Page => "test.page",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Do::Tab => "Tab",
            Do::Page => "Page",
        }))
    }
}

/// A window whose part puts a button in the title bar, `high` logical pixels
/// high with some room beside it, over a header of glass and a page.
struct Browser {
    pages: Part<Pages>,
}

struct Pages {
    high: f64,
}

thread_local! {
    /// The commands the part ran, in order.
    static RAN: RefCell<Vec<Do>> = const { RefCell::new(Vec::new()) };
}

impl Browser {
    fn app(high: f64) -> TestApp {
        RAN.with_borrow_mut(Vec::clear);
        let mut app = TestApp::showing(Browser { pages: Part::new(Pages { high }) });
        app.resize(600, 400);
        app
    }
}

impl Component for Browser {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        col![part!(self.pages)].width(Length::Fill)
    }

    fn run(&mut self, command: Do, _cx: &mut Cx<Browser>) {
        panic!("{command:?} is the part's");
    }
}

impl Component for Pages {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        let tab =
            row![button(Do::Tab).height(Length::Fixed(self.high))].width(Length::Fixed(200.0));
        let header =
            row![button(Do::Page)].height(Length::Fixed(40.0)).width(Length::Fill).extend_glass();
        col![header].width(Length::Fill).title_bar(tab)
    }

    fn run(&mut self, command: Do, _cx: &mut Cx<Pages>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

/// Where the button `name` is: its left, top, width and height.
fn place(app: &mut TestApp, name: &str) -> [i32; 4] {
    app.find(Role::Button, name).place().expect("the button shows")
}

fn over(app: &mut TestApp) -> OverFrame {
    let engine = app.engine();
    engine.host.platform().over_frame(engine.window())
}

fn acts(app: &mut TestApp) -> Vec<FrameAct> {
    app.engine().host.platform().frame_acts().iter().map(|(_, act)| *act).collect()
}

#[test]
fn the_content_is_a_strip_under_a_bar_that_is_not_shared() {
    let mut app = Browser::app(24.0);
    assert_eq!(place(&mut app, "Tab")[1], 0);
    assert_eq!(place(&mut app, "Tab")[3], 24);
    assert!(place(&mut app, "Page")[1] >= 24, "the view is below the strip");
    assert_eq!(app.window(0).size(), (600, 400));
    assert_eq!(over(&mut app), OverFrame::default());
}

#[test]
fn in_a_shared_bar_the_content_stands_on_its_lower_edge_between_what_windowd_keeps() {
    let mut app = Browser::app(24.0);
    app.share_title_bars(true);
    // The bar's rows are the window's own now, and the content keeps its
    // room.
    assert_eq!(app.window(0).size(), (600, 436));
    let tab = place(&mut app, "Tab");
    assert_eq!((tab[0], tab[1], tab[3]), (30, 12, 24));
    let page = place(&mut app, "Page");
    assert!((36..76).contains(&page[1]), "{page:?}");
    let region = Area { x: 30, y: 12, width: 200, height: 24 };
    assert_eq!(over(&mut app), OverFrame { region: Some(region), rows: 40 });
    // Where the window reads from the right, the content does too.
    app.set_direction(Direction::RightToLeft);
    app.settle();
    let region = Area { x: 600 - 226 - 200, ..region };
    assert_eq!(over(&mut app).region, Some(region));
    // The person turns shared bars off: the strip is back.
    app.share_title_bars(false);
    assert_eq!(app.window(0).size(), (600, 400));
    assert_eq!(place(&mut app, "Tab")[1], 0);
}

#[test]
fn content_higher_than_the_bar_shows_whole_in_the_strip() {
    let mut app = Browser::app(24.0);
    app.share_title_bars(true);
    app.set_text_size(200);
    app.settle();
    let tab = place(&mut app, "Tab");
    assert_eq!((tab[1], tab[3]), (0, 48), "48 points do not fit in 36");
    assert_eq!(over(&mut app).region, None);
    app.set_text_size(150);
    app.settle();
    assert!(over(&mut app).region.is_some());
}

#[test]
fn the_commands_of_the_content_go_to_the_component_that_put_it_there() {
    for shared in [false, true] {
        let mut app = Browser::app(24.0);
        app.share_title_bars(shared);
        app.click(Role::Button, "Tab");
        app.click(Role::Button, "Page");
        assert_eq!(RAN.with_borrow(Clone::clone), [Do::Tab, Do::Page]);
        assert_eq!(acts(&mut app), [], "a control's press is its own");
    }
}

#[test]
fn the_room_no_control_takes_moves_and_maximizes_the_window() {
    for shared in [false, true] {
        let mut app = Browser::app(24.0);
        app.share_title_bars(shared);
        let tab = place(&mut app, "Tab");
        let beside = (f64::from(tab[0] + tab[2]) + 60.0, f64::from(tab[1]) + 10.0);
        // A press that stays is no drag.
        app.drag_by(beside, Vector::new(2.0, 1.0));
        assert_eq!(acts(&mut app), []);
        app.advance(std::time::Duration::from_secs(1));
        app.drag_by(beside, Vector::new(30.0, 0.0));
        assert_eq!(acts(&mut app), [FrameAct::Move]);
    }
}
