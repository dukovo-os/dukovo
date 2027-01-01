// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each rule of what a person sees, broken by a window made for it, beside
//! one that nearly breaks it.

use dukui_host::report::{Finding, Level};
use dukui_host::shown::{Allowed, LONG_WORDS, Shown};
use dukui_platform::{Button as MouseButton, PointerKind, Scheme, Size as Points};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_render::image::Alpha;
use dukui_text::{TextStyle, Weight};

use crate::access::Role;
use crate::collection::{Selection, SelectionChange, grid_list, list};
use crate::layout::{Align, Anchor, Inset, grid, scroll};
use crate::style::{Ground, Outline};
use crate::testing::{Modifiers, TestApp};
use crate::time::Date;
use crate::widget::Length;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, InfoKind, IntoElement, Mark, Part,
    SetsValue, Text, button, calendar, canvas, card, col, info_bar, row, stack, text, text_table,
    toggle,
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
    /// Its tooltip says its label and more.
    Renew,
}

impl Commands for Press {
    fn id(&self) -> &'static str {
        match self {
            Press::Save => "sheet.save",
            Press::Open => "sheet.open",
            Press::Share => "sheet.share",
            Press::Locked => "sheet.locked",
            Press::Renew => "sheet.renew",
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
            Press::Renew => {
                return Some(Text::message_in(
                    "sheet-renew",
                    "sheet-renew = Renew the leaves\n    .tooltip = Renew the leaves by the river\n",
                ));
            }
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
            _ => CommandState::available(),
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

#[test]
fn words_are_as_large_as_they_are_drawn() {
    fn scaled(by: f64) -> Element<Press> {
        col![words_on(LIGHT_GRAY, WHITE, TextStyle::body().size(16.0)).scale(by)].padding(160.0)
    }
    assert_eq!(broken(|| scaled(2.0)), []);
    the_one(broken(|| scaled(1.0)), "contrast");
}

/// A turned line is cut where it ends, not a line's height from its foot.
#[test]
fn words_on_their_side_are_looked_at_whole() {
    fn turned(moved: f64) -> Element<Press> {
        let words = label("Autumn leaves over the river").quarter_turns(-1);
        col![row![words.offset_y(moved)].clip(Outline::Rect)].align(Align::Start).into_element()
    }
    assert_eq!(broken(|| turned(0.0)), []);
    the_one(broken(|| turned(-60.0)), "cut-words");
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

/// A card has a ground of its own, on which the color for the words of a
/// selected item, black in high contrast, does not read.
#[test]
fn the_words_of_a_card_read_in_a_selected_item() {
    fn chosen() -> Element<Press> {
        col![card(label("Autumn leaves"))].padding(8.0).ground(Ground::Chosen)
    }
    let shown = Shown { scheme: Scheme::HighContrast, ..Shown::default() };
    assert_eq!(wrong(&shown, chosen), []);
}

/// What says more than a narrow room holds on one line wraps there.
#[test]
fn a_table_a_check_box_and_the_names_of_a_grid_wrap_in_a_narrow_room() {
    fn sheet() -> Element<Press> {
        let said = |words: &'static str| Text::verbatim(words);
        let table = text_table(
            [said("Played as"), said("Best"), said("Day")],
            [[said("Draw one, can be won"), said("1:42"), said("Monday, December 7")]],
        );
        let table = table.into_element().accessible_name(said("Best"));
        let keys = grid([Length::Shrink, Length::Fixed(60.0)])
            .rows([[label("Turn over a leaf"), label("Space")]]);
        let boxes = [toggle(true, |_| Press::Save), toggle(true, |_| Press::Save).switch()];
        let [check, switch] = boxes;
        col![table, check, switch, keys].spacing(12.0)
    }
    for width in [400, 200, 120] {
        let size = Some(Points { width, height: 900 });
        assert_eq!(wrong(&Shown { size, ..Shown::default() }, sheet), [], "{width} wide");
    }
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

/// A note over the page lets a trace of the words under it through, and its
/// shadow lies on those it cuts: nobody is to read them there. Words beside
/// the note are measured as ever.
#[test]
fn words_that_a_note_covers_are_not_faint() {
    fn under_a_note(wide: f64) -> Element<Press> {
        let note = canvas(move |painter, cx| {
            let plate = Rect::new(Point::default(), Size::new(wide, cx.size().height));
            painter.fill(&plate, Color::rgb8(15, 24, 39).with_alpha(0.97));
        });
        stack![label("Autumn leaves").opacity(0.3), note.into_element()]
            .width(Length::Fixed(300.0))
            .height(Length::Fixed(60.0))
    }
    assert_eq!(broken(|| under_a_note(300.0)), []);
    assert_eq!(broken(|| under_a_note(20.0)), []);
    the_one(broken(|| under_a_note(0.0)), "contrast");
    fn beside_a_note(below: f64) -> Element<Press> {
        let note = card(label("Two leaves are gone"));
        let note = col![note].padding(Inset::default().top(below));
        stack![label("Autumn leaves").opacity(0.3), note].height(Length::Fixed(400.0))
    }
    assert_eq!(broken(|| beside_a_note(30.0)), []);
    the_one(broken(|| beside_a_note(300.0)), "contrast");
}

#[test]
fn words_that_are_faded_have_the_color_they_are_seen_in() {
    let faded = the_one(broken(|| label("Autumn leaves").opacity(0.3)), "contrast");
    assert_eq!(faded.level, Level::Error);
    assert_eq!(broken(|| label("Autumn leaves").opacity(0.95)), []);
}

#[test]
fn the_line_that_strikes_words_out_is_not_what_is_behind_them() {
    fn struck(faded: f64) -> Element<Press> {
        let words = text(Text::verbatim("Autumn leaves"));
        words.marked(std::iter::once(0..13), Mark::Struck).caption().opacity(faded)
    }
    assert_eq!(broken(|| struck(1.0)), []);
    the_one(broken(|| struck(0.3)), "contrast");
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

/// What asks for all the room there is leaves the words above it less than
/// they need.
#[test]
fn words_that_go_past_the_edge_of_their_own_element_are_found() {
    fn squeezed(rest: Length) -> Element<Press> {
        let blank = canvas(|_, _| {}).height(rest);
        col![info_bar(InfoKind::Info, Text::verbatim(LONG)), blank]
    }
    let found = the_one(broken(|| squeezed(Length::Fixed(2000.0))), "cut-words");
    assert!(found.what.contains(" pixels past the edge of its own element"), "{}", found.what);
    assert_eq!(broken(|| squeezed(Length::Fill)), []);
}

impl SetsValue<Date> for Press {
    fn with_value(self, _: Date) -> Press {
        self
    }
}

impl SetsValue<bool> for Press {
    fn with_value(self, _: bool) -> Press {
        self
    }
}

/// Large text leaves a calendar less room: its cells get narrower, and the
/// month's name over the tiles as small as its line is short.
#[test]
fn a_calendar_fits_the_room_that_large_text_leaves_it() {
    fn month(tiles: bool) -> Element<Press> {
        let month = calendar(Date::new(2026, 9, 30).unwrap(), |_| Press::Save);
        let page = col![if tiles { month.tiles() } else { month }.align_self(Align::Start)];
        scroll(page).around(Inset::page()).into_element()
    }
    for size in [100, 125, 150, 175, 200] {
        let narrow = Some(Points { width: 440, height: 520 });
        let shown = Shown { text: size, size: narrow, ..Shown::default() };
        assert_eq!(wrong(&shown, || month(false)), [], "at {size} percent");
        assert_eq!(wrong(&shown, || month(true)), [], "tiles at {size} percent");
    }
}

#[test]
fn words_whose_tooltip_has_them_whole_are_not_cut() {
    let told = || col![on_a_short_line().tooltip(Text::verbatim(LONG))].into_element();
    assert_eq!(broken(told), []);
    // Who hears the words is not told them twice.
    assert_eq!(TestApp::showing(Page(told)).find(Role::Label, LONG).description(), "");
    // A tooltip that says something else does not tell the rest.
    let other = || col![on_a_short_line().tooltip(Text::verbatim("A song"))].into_element();
    the_one(broken(other), "cut-words");
}

/// Its tooltip is its label again, which who touches it does not see. What
/// the app writes for the tooltip counts.
#[test]
fn a_button_with_little_room_has_cut_words() {
    fn narrow(press: Press) -> Element<Press> {
        col![button(press).width(Length::Fixed(80.0))].align(Align::Start)
    }
    let cut = the_one(broken(|| narrow(Press::Save)), "cut-words");
    assert!(cut.what.ends_with(": give it more room or shorter words"), "{}", cut.what);
    assert_eq!(broken(|| narrow(Press::Renew)), []);
}

#[test]
fn words_whose_hover_card_has_them_whole_are_not_cut() {
    fn carded(first: &'static str) -> Element<Press> {
        let card = move || col![label(first), label("By the river")];
        col![on_a_short_line().hover_card(card)].into_element()
    }
    assert_eq!(broken(|| carded(LONG)), []);
    the_one(broken(|| carded("A song")), "cut-words");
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
    fn across(least: f64) -> Element<Press> {
        let line = |at| label("A line").width(Length::Fixed(140.0)).opacity(at);
        let lines = (0..60).map(|_| line(1.0)).chain(std::iter::once(line(least)));
        scroll(crate::layout::row(lines)).horizontal().into_element()
    }
    assert_eq!(broken(|| across(1.0)), []);
    the_one(broken(|| across(0.3)), "contrast");
}

/// Nobody has a window as tall as the one that shows all that scrolls.
#[test]
fn what_does_not_scroll_is_held_to_the_window_as_it_is() {
    let beside = || {
        let lines = scroll(crate::layout::col((0..60).map(|_| label("A line of a long note"))));
        // Its words are gone from half of it when it is tall.
        let drawn = canvas(|painter, cx| {
            let ground = if cx.size().height > 1000.0 { WHITE } else { BLACK };
            painter.fill(&Rect::new(Point::default(), cx.size()), ground);
            cx.text(painter, "Autumn leaves", &TextStyle::body(), Point::new(8.0, 8.0), WHITE);
        });
        let drawn = drawn.describe(Text::verbatim("Autumn leaves"));
        row![drawn.width(Length::Fixed(200.0)).height(Length::Fill), lines]
            .height(Length::Fill)
            .into_element()
    };
    assert_eq!(broken(beside), []);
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

/// What a turned button leaves free of the upright rectangle around it is
/// no part of it.
#[test]
fn turned_controls_are_where_they_are_drawn() {
    fn turned(moved: f64) -> Element<Press> {
        let button = |press| button(press).rotate(-20.0);
        row![button(Press::Save), button(Press::Open).offset(Vector::new(moved, 0.0))]
            .padding(60.0)
            .align(Align::Start)
    }
    assert_eq!(broken(|| turned(-20.0)), []);
    the_one(broken(|| turned(-60.0)), "overlap");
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
    // A picture is something, and a canvas that draws none is not.
    fn drawn(side: f64) -> Element<Press> {
        canvas(move |painter, _| {
            painter.fill(&Rect::new(Point::default(), Size::new(side, side)), DARKER_GRAY);
        })
        .describe(Text::verbatim("A hill"))
        .height(Length::Fixed(60.0))
    }
    assert_eq!(wrong(&refused, || drawn(40.0)), []);
    the_one(wrong(&refused, || drawn(0.0)), "refused");
    // An app that has all it asked for may be empty.
    assert_eq!(broken(nothing), []);
}

#[test]
fn a_name_holds_the_label_that_shows() {
    const NAME: &str = "Keep it";
    let icon = || button(Press::Save).icon_only().accessible_name(Text::verbatim(NAME));
    assert_eq!(broken(icon), []);
    let words = || button(Press::Save).accessible_name(Text::verbatim(NAME));
    the_one(broken(words), "labels");
}

#[test]
fn two_controls_that_do_the_same_may_have_one_name() {
    fn twice(other: Press) -> Element<Press> {
        let named = button(other).icon_only().accessible_name(Text::verbatim("Save the note"));
        col![button(Press::Save), named].into_element()
    }
    assert_eq!(broken(|| twice(Press::Save)), []);
    the_one(broken(|| twice(Press::Open)), "names");
}

/// Two parts of one kind have the same commands, and each does its own.
#[test]
fn two_controls_of_two_parts_do_not_do_the_same() {
    struct Pair {
        one: Part<Page>,
        other: Part<Page>,
    }
    impl Component for Pair {
        type Command = Press;

        fn view(&self) -> Element<Press> {
            col![crate::part!(self.one), crate::part!(self.other)].into_element()
        }

        fn run(&mut self, _command: Press, _cx: &mut Cx<Pair>) {}
    }
    let page = || Part::new(Page(|| button(Press::Save).into_element()));
    let mut app = TestApp::showing(Pair { one: page(), other: page() });
    app.settle();
    the_one(app.wrong(&Shown::default(), true), "names");
}

/// The keys go to the canvas, which draws its knobs itself.
#[test]
fn the_keyboard_reaches_the_parts_of_a_canvas_that_takes_the_focus() {
    fn knob(keys: bool) -> Element<Press> {
        let place = Rect::new(Point::default(), Size::new(40.0, 40.0));
        let part = crate::CanvasNode::new(place, Role::Slider)
            .key(1)
            .name(Text::verbatim("Volume"))
            .value(0.4, 0.0..=1.0);
        let drawn = canvas(move |painter, _| painter.fill(&place, DARKER_GRAY)).accessible([part]);
        let drawn = if keys { drawn.on_key(|_| None::<Press>) } else { drawn };
        col![drawn.width(Length::Fixed(40.0)).height(Length::Fixed(40.0))].into_element()
    }
    assert_eq!(broken(|| knob(true)), []);
    the_one(broken(|| knob(false)), "out-of-reach");
}

#[test]
fn what_can_only_be_dragged_is_told_by_its_place() {
    let dragged = || {
        let words = col![label("Letters"), label("Opened today")];
        let words = words.drag(|_: &Page| crate::drag::DragData::text("Letters"));
        col![words].padding(10.0)
    };
    let alone = the_one(broken(dragged), "drags");
    assert!(alone.what.starts_with("the element at 10,10 can be dragged, but"), "{}", alone.what);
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

/// What draws without words is found by the line that made it too.
#[test]
fn a_picture_and_a_ring_know_the_line_that_made_them() {
    let picture = dukui_render::image::Image::new(1, 1, vec![0; 4], Alpha::Straight).unwrap();
    let line = line!() + 1;
    let (picture, ring) = (crate::image::decorative(picture), crate::progress::ring());
    let made: [Element<Press>; 2] = [picture.into_element(), ring.into_element()];
    for element in made {
        assert!(element.node.made.place().is_none_or(|made| made.line() == line), "{line}");
    }
}

/// Notes in a list or in a grid.
struct Notes {
    chosen: Selection<u32>,
    in_a_grid: bool,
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
        if self.in_a_grid {
            return grid_list(Notes::notes, |_: &Notes, note: &u32| {
                text(Text::verbatim(["Tea", "Bread"][*note as usize - 1]))
            })
            .selection(&self.chosen, NotesCommand::Choose)
            .accessible_name(Text::verbatim("Notes"));
        }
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

/// What is wrong in `scheme` with the notes when the first of them is
/// selected.
fn wrong_when_selected(scheme: Scheme, in_a_grid: bool) -> Vec<Finding> {
    let shown = Shown { scheme, ..Shown::default() };
    let mut app = TestApp::showing(Notes { chosen: Selection::default(), in_a_grid });
    app.look = shown.look();
    app.apply_look();
    let role = if in_a_grid { Role::GridCell } else { Role::ListItem };
    app.click(role, "Tea");
    assert!(app.find(role, "Tea").is_selected());
    app.wrong(&shown, true)
}

/// The color of a caption is faint on the selection's color, where a list
/// draws it with more contrast.
#[test]
fn a_caption_on_a_selected_row_has_the_contrast_it_needs() {
    for scheme in [Scheme::Light, Scheme::Dark, Scheme::HighContrast] {
        assert_eq!(wrong_when_selected(scheme, false), [], "{scheme:?}");
    }
}

#[test]
fn the_words_of_a_selected_cell_have_the_contrast_they_need() {
    for scheme in [Scheme::Light, Scheme::Dark, Scheme::HighContrast] {
        assert_eq!(wrong_when_selected(scheme, true), [], "{scheme:?}");
    }
}

/// The face of a held button is yellow in high contrast, where the other
/// words are white.
#[test]
fn the_words_of_a_held_button_have_the_contrast_they_need() {
    let shown = Shown { scheme: Scheme::HighContrast, ..Shown::default() };
    let views: [fn() -> Element<Press>; 2] = [
        || button(Press::Save).into_element(),
        || button(Press::Save).content(label("Save")).into_element(),
    ];
    for view in views {
        let mut app = TestApp::showing(Page(view));
        app.look = shown.look();
        app.apply_look();
        let at = app.middle_of(Role::Button, "Save the note");
        app.pointer(PointerKind::Move, at, Modifiers::NONE);
        let down = PointerKind::Button { button: MouseButton::Primary, pressed: true };
        app.pointer(down, at, Modifiers::NONE);
        app.show();
        assert_eq!(app.wrong(&shown, true), []);
    }
}

/// A window whose foot has buttons, and says something there as it opens.
struct Noting;

impl Component for Noting {
    type Command = Press;

    fn view(&self) -> Element<Press> {
        let buttons = row![button(Press::Save), button(Press::Open), button(Press::Share)];
        col![crate::layout::spacer(), buttons].height(Length::Fill).into_element()
    }

    fn start(&self, cx: &mut Cx<Noting>) {
        cx.show_note(Text::verbatim("The note about the autumn leaves is copied"))
            .command(Press::Open);
    }

    fn run(&mut self, _command: Press, _cx: &mut Cx<Noting>) {}
}

/// The bar goes by itself, and the app has no say in where it is.
#[test]
fn the_bar_at_the_foot_may_cover_what_is_there() {
    let mut app = TestApp::showing(Noting);
    app.resize(400, 300);
    app.expect(Role::Status, "The note about the autumn leaves is copied");
    assert_eq!(app.wrong(&Shown::default(), true), []);
}

/// Sixty lines in a list of a fixed height, in sections of twenty, the last
/// of them as faint as told.
struct Lines {
    last: f64,
}

#[allow(clippy::unused_self, reason = "a list takes its items from a method")]
impl Lines {
    fn lines(&self) -> Vec<u32> {
        (0..60).collect()
    }

    fn sections(&self) -> Vec<(u32, usize)> {
        (0..3).map(|section| (section, 20)).collect()
    }
}

impl Component for Lines {
    type Command = Press;

    fn view(&self) -> Element<Press> {
        let line = |lines: &Lines, line: &u32| {
            let words = text(Text::data(&format!("Line {line}")));
            words.opacity(if *line == 59 { lines.last } else { 1.0 })
        };
        let title = |_: &Lines, section: &u32| text(Text::data(&format!("Section {section}")));
        let lines = list(Lines::lines, line)
            .row_name(|_: &Lines, line: &u32| Text::data(&format!("Line {line}")))
            .sections(Lines::sections, title)
            .accessible_name(Text::verbatim("Lines"));
        col![lines.height(Length::Fixed(130.0))].into_element()
    }

    fn run(&mut self, _command: Press, _cx: &mut Cx<Lines>) {}
}

/// Its rows scroll under the title of their section.
#[test]
fn a_list_is_looked_at_to_its_end_and_its_titles_cover_no_row() {
    let found = |last| {
        let mut app = TestApp::showing(Lines { last });
        app.settle();
        app.wrong(&Shown::default(), true)
    };
    assert_eq!(found(1.0), []);
    let faint = the_one(found(0.3), "contrast");
    assert!(faint.what.starts_with("\"Line 59\""), "{}", faint.what);
}
