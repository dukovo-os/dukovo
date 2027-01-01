// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the popover of a color well shows, and the commands its parts send
//! to the well (`controls::own`): the field, the bars, the box with the
//! code, the swatches and what is said of reading in the color.

use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::color::{Color, ColorSpace};
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::gradient::Gradient;
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::chip::{self, paint_checks};
use super::code::LONGEST;
use super::hue::{self, Shade, name};
use super::plane::plane;
use crate::command::{Attributes, Commands, Route, SetsValue, Uses};
use crate::controls::own::{Own, frame};
use crate::controls::{CanvasCx, button, slider, text, text_field};
use crate::element::{Act, Element, IntoElement, Node};
use crate::format;
use crate::layout::{self, Length};
use crate::popover::{Ground, bubble};
use crate::render::Painter;
use crate::widget::{Edge, KeyEvent, KeyPhase};
use crate::window_tree::env::Direction;
use crate::{Text, col, row};

/// How wide the popover's content is, in logical pixels, which twelve
/// swatches fill.
const WIDTH: f64 = 274.0;

/// How wide the box with the code is: eight digits and the sign before
/// them.
const CODE_WIDTH: f64 = 92.0;

/// How high a bar is.
const BAR: f64 = 12.0;

/// What the parts of the popover send to the well.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum WellCmd {
    /// The ring is at this saturation and this brightness.
    Field(f64, f64),
    Hue(f64),
    Alpha(f64),
    /// The box holds this text.
    Code(String),
    /// Enter in the box.
    CodeDone,
    /// The box has the keyboard, or no more.
    CodeFocus(bool),
    /// A swatch was pressed.
    Pick(Color),
    /// The readable color that is offered was pressed.
    Nearest(Color),
    FromScreen,
    /// The person picked this color from the screen.
    Picked(Color),
    /// Closes the popover and keeps the color.
    Keep,
    /// Closes the popover and takes back the color from before.
    Back,
}

impl Commands for WellCmd {
    fn id(&self) -> &'static str {
        match self {
            WellCmd::Field(..) => "dukui-color.field",
            WellCmd::Hue(_) => "dukui-color.hue",
            WellCmd::Alpha(_) => "dukui-color.alpha",
            WellCmd::Code(_) => "dukui-color.code",
            WellCmd::CodeDone => "dukui-color.code-done",
            WellCmd::CodeFocus(_) => "dukui-color.code-focus",
            WellCmd::Pick(_) => "dukui-color.pick",
            WellCmd::Nearest(_) => "dukui-color.nearest",
            WellCmd::FromScreen => "dukui-color.from-screen",
            WellCmd::Picked(_) => "dukui-color.picked",
            WellCmd::Keep => "dukui-color.keep",
            WellCmd::Back => "dukui-color.back",
        }
    }

    // Internal, so that no palette, menu or client offers them.
    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::message(match self {
            WellCmd::Hue(_) => "dukui-color-hue",
            WellCmd::Alpha(_) => "dukui-color-alpha",
            WellCmd::Code(_) => "dukui-color-code",
            WellCmd::Nearest(_) => "dukui-color-nearest",
            WellCmd::FromScreen => "dukui-color-from-screen",
            _ => return None,
        }))
    }
}

/// Both bars hold a share of their way, or degrees.
impl SetsValue<f64> for WellCmd {
    fn with_value(self, value: f64) -> WellCmd {
        match self {
            WellCmd::Hue(_) => WellCmd::Hue(value),
            WellCmd::Alpha(_) => WellCmd::Alpha(value),
            other => other,
        }
    }
}

impl SetsValue<String> for WellCmd {
    fn with_value(self, value: String) -> WellCmd {
        match self {
            WellCmd::Code(_) => WellCmd::Code(value),
            other => other,
        }
    }
}

impl SetsValue<bool> for WellCmd {
    fn with_value(self, value: bool) -> WellCmd {
        match self {
            WellCmd::CodeFocus(_) => WellCmd::CodeFocus(value),
            other => other,
        }
    }
}

impl Uses<WellCmd> for Own {
    fn route() -> Route {
        Route::Shower
    }
}

/// `command` on its way to the well.
pub(super) fn act(command: WellCmd) -> Act {
    Act::new(Rc::new(command), <Own as Uses<WellCmd>>::route())
}

/// What the popover shows.
pub(super) struct Shown<'a> {
    /// What the popover is called: the well's name.
    pub(super) name: Text,
    pub(super) shade: Shade,
    pub(super) color: Color,
    /// The text in the box.
    pub(super) code: &'a str,
    /// Whether that text was taken for a color and is none.
    pub(super) is_wrong: bool,
    pub(super) has_alpha: bool,
    pub(super) swatches: &'a [Color],
    /// The colors used last.
    pub(super) used: &'a [Color],
    /// The ground that the color is to be read on.
    pub(super) ground: Option<Color>,
    pub(super) eyedropper: bool,
}

impl Shown<'_> {
    /// The popover's content, in its bubble under the well.
    pub(super) fn surface(&self) -> Rc<Node> {
        let ground = Ground::Panel { toward: Some(Edge::Top), edge: Token::Control, hint: false };
        bubble(ground, self.view().node)
    }

    /// The parts of the popover.
    pub(super) fn view(&self) -> Element<Own> {
        let mut parts = vec![plane(self.shade), self.hue_bar()];
        if self.has_alpha {
            parts.push(self.alpha_bar());
        }
        parts.push(self.code_row());
        if !self.swatches.is_empty() {
            let name = Text::message("dukui-color-swatches");
            parts.push(chip::chips(self.swatches, self.color, name));
        }
        if !self.used.is_empty() {
            let name = Text::message("dukui-color-used");
            let title = text(name.clone()).caption().muted();
            parts.push(col![title, chip::chips(self.used, self.color, name)].spacing(3.0));
        }
        if let Some(ground) = self.ground {
            parts.push(self.reading_on(ground));
        }
        let body = layout::col(parts).spacing(8.0).width(Length::Fixed(WIDTH));
        frame(self.name.clone(), keys, body)
    }

    fn hue_bar(&self) -> Element<Own> {
        let said = |hue: f64| {
            let pure = Shade { hue, saturation: 1.0, brightness: 1.0, alpha: 1.0 }.color();
            Text::message("dukui-color-hue-said")
                .arg("color", name(pure))
                .arg("degrees", hue.round())
        };
        slider(self.shade.hue, WellCmd::Hue)
            .range(0.0..=360.0)
            .said(said)
            .track_drawn(&(), |painter, cx| {
                // Red, yellow, green, cyan, blue, pink and red again.
                let stops = (0..=6).map(|sixth| {
                    let hue = f64::from(sixth) * 60.0;
                    let pure = Shade { hue, saturation: 1.0, brightness: 1.0, alpha: 1.0 };
                    (f64::from(sixth) / 6.0, pure.color())
                });
                let stops: Vec<(f64, Color)> = stops.collect();
                paint_bar(painter, cx, &stops, false);
            })
            .marker()
            .width(Length::Fill)
    }

    fn alpha_bar(&self) -> Element<Own> {
        let full = Shade { alpha: 1.0, ..self.shade }.color();
        slider(self.shade.alpha, WellCmd::Alpha)
            .range(0.0..=1.0)
            .said(format::percent)
            .track_drawn(&full, move |painter, cx| {
                paint_bar(painter, cx, &[(0.0, full.with_alpha(0.0)), (1.0, full)], true);
            })
            .marker()
            .width(Length::Fill)
    }

    fn code_row(&self) -> Element<Own> {
        let wrong = self.is_wrong.then(|| Text::message("dukui-color-not-a-color"));
        let code = text_field(self.code, WellCmd::Code)
            .mono()
            .max_length(LONGEST)
            .error(wrong)
            .on_submit(WellCmd::CodeDone)
            .on_focus_change(WellCmd::CodeFocus)
            .width(Length::Fixed(CODE_WIDTH));
        let mut parts = vec![chip::shown(self.color), code];
        if self.eyedropper {
            parts.push(button(WellCmd::FromScreen).into_element());
        }
        layout::wrap(parts).spacing(8.0)
    }

    /// Whether words in the color can be read on `ground`, and the nearest
    /// color that can be where they cannot.
    fn reading_on(&self, ground: Color) -> Element<Own> {
        let (contrast, is_enough) = hue::readable_on(self.color, ground);
        let ratio = format::number(contrast);
        if is_enough {
            return text(Text::message("dukui-color-readable").arg("ratio", ratio))
                .muted()
                .into_element();
        }
        let near = hue::nearest_readable(self.color, ground);
        let words = text(Text::message("dukui-color-unreadable").arg("ratio", ratio)).muted();
        let offer = row![chip::shown(near), button(WellCmd::Nearest(near))].spacing(8.0);
        col![words, offer].spacing(6.0)
    }
}

/// Draws a bar with `stops` from its start to its end, over the check
/// pattern where it `lets_through`. The canvas is as wide as the way of the
/// marker's middle, and the bar goes on to the slider's ends.
fn paint_bar(
    painter: &mut Painter<'_>,
    cx: &CanvasCx<'_, '_>,
    stops: &[(f64, Color)],
    lets_through: bool,
) {
    let (size, past) = (cx.size(), BAR / 2.0);
    let top = ((size.height - BAR) / 2.0).round();
    let bar = Rect::new(Point::new(-past, top), Size::new(size.width + 2.0 * past, BAR));
    // The colors end under the middle of the edge's line, so that none of
    // them shows outside it at the ends.
    let outline = RoundedRect::new(bar.inset(0.5), (BAR - 1.0) / 2.0);
    if lets_through {
        painter.clip(&outline, |painter| paint_checks(painter, bar));
    }
    let (from, to) = match cx.direction() {
        Direction::LeftToRight => (0.0, size.width),
        Direction::RightToLeft => (size.width, 0.0),
    };
    let way = Gradient::linear(Point::new(from, 0.0), Point::new(to, 0.0), stops);
    painter.fill(&outline, way.interpolate(ColorSpace::Srgb));
    painter.stroke(&outline, cx.color(Token::Border), &StrokeStyle::new(1.0));
}

/// What a key does that none of the parts takes.
fn keys(key: &KeyEvent) -> Option<Act> {
    match key.key() {
        _ if key.phase() != KeyPhase::Down => None,
        Key::Named(Named::Escape) => Some(act(WellCmd::Back)),
        Key::Named(Named::Enter) => Some(act(WellCmd::Keep)),
        _ => None,
    }
}
