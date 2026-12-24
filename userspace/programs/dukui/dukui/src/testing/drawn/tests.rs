// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each rule of what a person sees, broken by a window made for it, beside
//! one that nearly breaks it.

use dukui_host::report::{Finding, Level};
use dukui_host::shown::{Allowed, LONG_WORDS, Shown};
use dukui_platform::{Scheme, Size as Points};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_text::{TextStyle, Weight};

use crate::access::Role;
use crate::collection::{Selection, SelectionChange, list};
use crate::layout::{Align, Anchor, scroll};
use crate::style::Outline;
use crate::testing::TestApp;
use crate::widget::Length;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Text, button, canvas,
    col, row, stack, text,
};

const WHITE: Color = Color::rgb8(255, 255, 255);
const BLACK: Color = Color::rgb8(0, 0, 0);
/// On white: 4.48 to 1, a hair short of what small words need.
const GRAY: Color = Color::rgb8(119, 119, 119);
/// On white: 4.54 to 1.
const DARKER_GRAY: Color = Color::rgb8(118, 118, 118);
/// On white: 3.03 to 1.
const LIGHT_GRAY: Color = Color::rgb8(148, 148, 148);

/// A window that shows what it is told to.
struct Page(fn() -> Element<Press>);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Save,
    Open,
    Share,
    Locked,
}

impl Commands for Press {
    fn id(&self) -> &'static str {
        match self {
            Press::Save => "sheet.save",
            Press::Open => "sheet.open",
            Press::Share => "sheet.share",
            Press::Locked => "sheet.locked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Press::Save => "Save the note",
            Press::Open => "Open another",
            Press::Share => "Share it",
            Press::Locked => "Locked away",
        }))
    }
}

impl Component for Page {
    type Command = Press;

    fn view(&self) -> Element<Press> {
        self.0()
    }

    fn run(&mut self, _command: Press, _cx: &mut Cx<Page>) {}

    fn command_state(&self, command: &Press) -> CommandState {
        match command {
            Press::Locked => CommandState::unavailable(Text::verbatim("It has no key.")),
            Press::Save | Press::Open | Press::Share => CommandState::available(),
        }
    }
}

/// What is wrong with a window of `view`, shown with `shown`.
fn wrong(shown: &Shown, view: fn() -> Element<Press>) -> Vec<Finding> {
    let mut app = TestApp::showing(Page(view));
    app.look = shown.look();
    if let Some(size) = shown.size {
        app.size = (size.width, size.height);
    }
    app.apply_look();
    app.settle();
    app.wrong(shown, true)
}

/// The rules that a window of `view` breaks as it is first shown.
fn broken(view: fn() -> Element<Press>) -> Vec<Finding> {
    wrong(&Shown::default(), view)
}

/// The only finding there is, which is of `rule`.
#[track_caller]
fn the_one(mut found: Vec<Finding>, rule: &str) -> Finding {
    let one = found.pop().expect("something is found");
    assert_eq!((one.rule.as_str(), found.as_slice()), (rule, [].as_slice()), "{}", one.what);
    one
}

/// Words in `ink` on a ground of `ground`, in `style`.
fn words_on(ink: Color, ground: Color, style: TextStyle) -> Element<Press> {
    canvas(move |painter, cx| {
        painter.fill(&Rect::new(Point::default(), cx.size()), ground);
        cx.text(painter, "Autumn leaves", &style, Point::new(8.0, 8.0), ink);
    })
    .describe(Text::verbatim("Autumn leaves"))
    .width(Length::Fixed(300.0))
    .height(Length::Fixed(60.0))
}

/// A verbatim label.
fn label(words: &'static str) -> Element<Press> {
    text(Text::verbatim(words)).into_element()
}

#[test]
fn a_window_with_nothing_wrong_has_no_findings() {
    let found = broken(|| {
        col![label("A note"), row![button(Press::Save), button(Press::Open)]].into_element()
    });
    assert_eq!(found, []);
}

#[test]
fn small_words_have_a_contrast_of_4_5() {
    let faint = the_one(broken(|| words_on(GRAY, WHITE, TextStyle::body())), "contrast");
    assert_eq!(
        faint.what,
        "\"Autumn leaves\" is #777777 on #ffffff, a contrast of 4.47 to 1 where words of its \
         size need 4.5: #767676 is the nearest color that is enough"
    );
    assert_eq!(
        (faint.level, faint.short.as_str()),
        (Level::Error, "the picture's words are hard to see")
    );
    assert_eq!(broken(|| words_on(DARKER_GRAY, WHITE, TextStyle::body())), []);
}

#[test]
fn large_words_have_a_contrast_of_3() {
    assert_eq!(broken(|| words_on(LIGHT_GRAY, WHITE, TextStyle::body().size(24.0))), []);
    let bold = || words_on(LIGHT_GRAY, WHITE, TextStyle::body().size(19.0).weight(Weight::Bold));
    assert_eq!(broken(bold), []);
    // Large, but not bold.
    the_one(broken(|| words_on(LIGHT_GRAY, WHITE, TextStyle::body().size(23.0))), "contrast");
    let faint = move || words_on(Color::rgb8(150, 150, 150), WHITE, TextStyle::body().size(24.0));
    assert!(the_one(broken(faint), "contrast").what.contains("need 3:"));
}

/// The ground is what is drawn under the words, whoever draws it.
#[test]
fn contrast_is_measured_on_what_is_behind_the_words() {
    let bright_behind = || {
        let ground = canvas(|painter, cx| {
            painter.fill(&Rect::new(Point::default(), cx.size()), WHITE);
        });
        stack![ground.into_element(), label("Autumn leaves")]
            .width(Length::Fixed(300.0))
            .height(Length::Fixed(60.0))
    };
    let faint = the_one(broken(bright_behind), "contrast");
    assert!(faint.what.contains("on #ffffff"), "{}", faint.what);
}

/// White words over a picture whose right half is white: half of them is
/// lost, whatever the mean of the picture is.
#[test]
fn words_that_are_lost_on_a_part_of_a_picture_are_found() {
    fn on_halves(share: f64) -> Element<Press> {
        canvas(move |painter, cx| {
            painter.fill(&Rect::new(Point::default(), cx.size()), BLACK);
            let words = cx.layout_text("Autumn leaves", &TextStyle::body(), None);
            let bright = Size::new(words.width() * share, 60.0);
            painter.fill(&Rect::new(Point::new(8.0, 0.0), bright), WHITE);
            cx.draw_text(painter, &words, Point::new(8.0, 8.0), WHITE);
        })
        .describe(Text::verbatim("Autumn leaves"))
        .width(Length::Fixed(300.0))
        .height(Length::Fixed(60.0))
    }
    let lost = the_one(broken(|| on_halves(0.5)), "contrast");
    assert!(lost.what.contains("is #ffffff on #ffffff, a contrast of 1 to 1"), "{}", lost.what);
    // A rule or an edge behind a letter leaves the line to be read.
    assert_eq!(broken(|| on_halves(0.1)), []);
}

#[test]
fn words_that_are_faded_have_the_color_they_are_seen_in() {
    let faded = the_one(broken(|| label("Autumn leaves").opacity(0.3)), "contrast");
    assert_eq!(faded.level, Level::Error);
    assert_eq!(broken(|| label("Autumn leaves").opacity(0.95)), []);
}

#[test]
fn words_of_a_control_that_is_off_may_be_faint() {
    assert_eq!(broken(|| button(Press::Locked).into_element()), []);
}

const LONG: &str = "Autumn leaves over the river";

/// [`LONG`] on one line, in a room that ends before it does.
fn on_a_short_line() -> Element<Press> {
    text(Text::verbatim(LONG)).single_line().width(Length::Fixed(120.0))
}

#[test]
fn words_that_are_trimmed_are_cut() {
    let trimmed = || col![on_a_short_line()].into_element();
    let cut = the_one(broken(trimmed), "cut-words");
    assert_eq!(cut.level, Level::Advice);
    let shows = format!("…\" is all that shows of \"{LONG}\"");
    assert!(cut.what.starts_with("\"Autumn") && cut.what.contains(&shows), "{}", cut.what);
    // Where the words are longer or larger than the developer wrote them,
    // it is everyone's loss.
    let longer = Shown { language: LONG_WORDS.to_owned(), ..Shown::default() };
    assert_eq!(the_one(wrong(&longer, trimmed), "cut-words").level, Level::Error);
    let larger = Shown { text: 200, ..Shown::default() };
    assert_eq!(the_one(wrong(&larger, trimmed), "cut-words").level, Level::Error);
    // They may wrap, and then they show whole.
    assert_eq!(broken(|| col![label(LONG).width(Length::Fixed(120.0))].into_element()), []);
}

#[test]
fn words_whose_tooltip_has_them_whole_are_not_cut() {
    let told = || col![on_a_short_line().tooltip(Text::verbatim(LONG))].into_element();
    assert_eq!(broken(told), []);
    // A tooltip that says something else does not tell the rest.
    let other = || col![on_a_short_line().tooltip(Text::verbatim("A song"))].into_element();
    the_one(broken(other), "cut-words");
}

#[test]
fn words_that_a_clip_ends_are_cut() {
    fn clipped(moved: f64) -> Element<Press> {
        let words = label("Autumn leaves").offset_x(moved);
        col![row![words].clip(Outline::Rect)].align(Align::Start)
    }
    let cut = the_one(broken(|| clipped(-40.0)), "cut-words");
    assert!(
        cut.what.starts_with("\"Autumn leaves\" is cut off with ")
            && cut.what.contains("percent of its width"),
        "{}",
        cut.what
    );
    assert_eq!(broken(|| clipped(-1.0)), []);
}

/// What is scrolled away can be scrolled back, and is looked at too.
#[test]
fn a_scroll_cuts_nothing_and_hides_no_mistake() {
    let long = || {
        let lines = (0..60).map(|_| label("A line of a long note"));
        scroll(crate::layout::col(lines)).into_element()
    };
    assert_eq!(broken(long), []);
    let faint_at_the_end = || {
        let lines = (0..60).map(|_| label("A line of a long note"));
        let faint = std::iter::once(words_on(GRAY, WHITE, TextStyle::body()));
        scroll(crate::layout::col(lines.chain(faint))).into_element()
    };
    the_one(broken(faint_at_the_end), "contrast");
}

#[test]
fn two_controls_do_not_cover_each_other() {
    fn beside(moved: f64) -> Element<Press> {
        row![button(Press::Save), button(Press::Open).offset(Vector::new(moved, 0.0))]
            .into_element()
    }
    let covered = the_one(broken(|| beside(-40.0)), "overlap");
    assert!(
        covered.what.starts_with("Role::Button \"Save the note\" at ")
            && covered.what.contains(" and Role::Button \"Open another\" at ")
            && covered.what.ends_with(" cover each other, by 33 by 24 logical pixels"),
        "{}",
        covered.what
    );
    assert_eq!(covered.short, "the button covers the button");
    // They touch, or are closer than a person sees.
    assert_eq!(broken(|| beside(-8.0)), []);
}

#[test]
fn a_control_does_not_cover_words_but_its_own() {
    fn under(moved: f64) -> Element<Press> {
        col![label("Autumn leaves"), button(Press::Save).offset(Vector::new(0.0, moved))]
            .into_element()
    }
    let covered = the_one(broken(|| under(-16.0)), "overlap");
    assert!(covered.what.contains("and the words \"Autumn leaves\" cover each other"));
    assert_eq!(covered.short, "the button covers words");
    assert_eq!(broken(|| under(0.0)), []);
}

#[test]
fn what_says_that_it_stacks_may_cover() {
    let stacked = || {
        let picture = label("Autumn leaves").width(Length::Fixed(300.0));
        picture.height(Length::Fixed(100.0)).overlay(button(Press::Save), Anchor::TopStart)
    };
    assert_eq!(broken(stacked), []);
}

/// The window's text at 200 percent makes a target larger for the person,
/// so a target is measured as large as it is on the screen.
#[test]
fn a_small_target_is_measured_in_points() {
    let small = || {
        let dot = |press| {
            let side = Length::Fixed(20.0);
            button(press).icon_only().width(side).height(side)
        };
        // The ones at the ends have the room beside the row too.
        col![row![dot(Press::Save), dot(Press::Open), dot(Press::Share)].spacing(0.0)]
            .into_element()
    };
    let found = broken(small);
    assert!(found.iter().any(|one| one.rule == "small-target"), "{found:?}");
    let larger = Shown { text: 200, ..Shown::default() };
    let found = wrong(&larger, small);
    assert!(found.iter().all(|one| one.rule != "small-target"), "{found:?}");
}

#[test]
fn an_app_that_is_refused_everything_says_something() {
    let refused = Shown { allowed: Allowed::Nothing, ..Shown::default() };
    let nothing = || crate::layout::col(std::iter::empty::<Element<Press>>()).into_element();
    let silent = the_one(wrong(&refused, nothing), "refused");
    assert_eq!((silent.level, silent.place), (Level::Error, None));
    assert_eq!(wrong(&refused, || label("The camera is off for this app.")), []);
    // An app that has all it asked for may be empty.
    assert_eq!(broken(nothing), []);
}

#[test]
fn a_finding_says_where_it_is_in_points() {
    let faint = || col![words_on(GRAY, WHITE, TextStyle::body())].padding(10.0);
    let small = Points { width: 640, height: 480 };
    let larger = Shown { text: 200, size: Some(small), ..Shown::default() };
    let usual = the_one(broken(faint), "contrast").place;
    assert_eq!(usual, Some([10, 10, 300, 60]));
    assert_eq!(the_one(wrong(&larger, faint), "contrast").place, Some([20, 20, 600, 120]));
}

/// Notes in a list, the first of them selected.
struct Notes {
    chosen: Selection<u32>,
}

#[derive(Clone, Debug, PartialEq)]
enum NotesCommand {
    Choose(SelectionChange<u32>),
}

impl Commands for NotesCommand {
    fn id(&self) -> &'static str {
        "sheet.choose"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Notes {
    #[allow(clippy::unused_self, reason = "a list takes its items from a method")]
    fn notes(&self) -> Vec<u32> {
        vec![1, 2]
    }
}

impl Component for Notes {
    type Command = NotesCommand;

    fn view(&self) -> Element<NotesCommand> {
        let caption = |_: &Notes, _: &u32| text(Text::verbatim("Yesterday")).caption();
        list(Notes::notes, caption)
            .selection(&self.chosen, NotesCommand::Choose)
            .row_name(|_: &Notes, note: &u32| Text::verbatim(["Tea", "Bread"][*note as usize - 1]))
            .accessible_name(Text::verbatim("Notes"))
    }

    fn run(&mut self, command: NotesCommand, _cx: &mut Cx<Notes>) {
        let NotesCommand::Choose(change) = command;
        self.chosen.apply(change);
    }
}

/// The color of a caption is faint on the selection's color, where a list
/// draws it with more contrast.
#[test]
fn a_caption_on_a_selected_row_has_the_contrast_it_needs() {
    for scheme in [Scheme::Light, Scheme::Dark, Scheme::HighContrast] {
        let shown = Shown { scheme, ..Shown::default() };
        let mut app = TestApp::showing(Notes { chosen: Selection::default() });
        app.look = shown.look();
        app.apply_look();
        app.click(Role::ListItem, "Tea");
        assert!(app.find(Role::ListItem, "Tea").is_selected());
        assert_eq!(app.wrong(&shown, true), [], "{scheme:?}");
    }
}
