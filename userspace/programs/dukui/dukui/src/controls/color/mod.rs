// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `color_well(color, make)`: a small button that shows a color and opens a
//! chooser for it on a popover.
//!
//! `well.rs` is the button and what it holds while the popover is open,
//! `panel.rs` the popover's parts, `plane.rs` the field of one hue's
//! saturations and brightnesses, `chip.rs` the swatches, `hue.rs` the
//! reckoning with colors and the names the screen reader says, `code.rs` the
//! text of the box, and `used.rs` the colors used last. The app's color
//! alone is the value: when the well shows another than the app holds, look
//! at `WellWidget::send`.

mod chip;
mod code;
mod eyedropper;
mod hue;
mod panel;
mod plane;
mod used;
mod well;

#[cfg(all(test, feature = "testing"))]
mod tests;

use std::marker::PhantomData;
use std::rc::Rc;

use dukui_render::color::Color;
use dukui_tokens::{NamedColor, Token};

#[cfg(feature = "testing")]
pub(crate) use eyedropper::have_test_screen;
pub(crate) use used::UsedColors;

use crate::Text;
use crate::command::{Commands, SetsValue, Uses};
#[cfg(feature = "testing")]
use crate::controls::own::OwnCommand;
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::style::DataColor;
use crate::widget::value_command;
#[cfg(feature = "testing")]
use panel::WellCmd;
use well::WellKind;

/// The most swatches a chooser shows, which keeps it on the screen: four
/// rows of twelve.
const MOST_SWATCHES: usize = 48;

/// `color` as the screen reader says it: its name, and the code that tells
/// it from others of that name.
fn said(color: Color) -> Text {
    Text::message("dukui-color-said").arg("color", hue::name(color)).arg("code", code::write(color))
}

/// What tells the well that asked for a color from the screen that the
/// person picked `color`.
#[cfg(feature = "testing")]
pub(crate) fn picked(color: Color) -> crate::widget::Event {
    crate::widget::Event::Own(OwnCommand::new(Rc::new(WellCmd::Picked(color))))
}

/// A button that shows a color and opens its chooser, as
/// `color_well(color, make)` makes it.
pub struct ColorWell<C, G> {
    color: Color,
    command: G,
    has_alpha: bool,
    swatches: Option<Vec<DataColor>>,
    readable_on: Option<Token>,
    eyedropper: bool,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Shows a button in `color` that opens a chooser. A change sends the
/// command `make` gives for the color; those of one drag are one undo step.
/// Escape gives back the color from before, and Enter or a press outside
/// keeps the one chosen.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn color_well<C, G>(color: Color, make: impl Fn(Color) -> G) -> ColorWell<C, G>
where
    G: Commands + SetsValue<Color>,
{
    ColorWell {
        color,
        command: value_command(color, make),
        has_alpha: false,
        swatches: None,
        readable_on: None,
        eyedropper: false,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G> ColorWell<C, G> {
    /// Lets the person set how much the color lets through, with a bar of
    /// its own. Without it every color chosen is opaque.
    #[must_use]
    pub fn alpha(mut self) -> ColorWell<C, G> {
        self.has_alpha = true;
        self
    }

    /// Offers `colors` in place of the theme's twelve, 48 at the most: a
    /// [`NamedColor`] is chosen as the scheme in use has it. The colors that
    /// the person used last show under them.
    #[must_use]
    pub fn swatches<D: Into<DataColor>>(
        mut self,
        colors: impl IntoIterator<Item = D>,
    ) -> ColorWell<C, G> {
        self.swatches = Some(colors.into_iter().take(MOST_SWATCHES).map(Into::into).collect());
        self
    }

    /// Says whether words in the color can be read on `ground`, and offers
    /// the nearest color that can be where they cannot.
    #[must_use]
    pub fn readable_on(mut self, ground: Token) -> ColorWell<C, G> {
        self.readable_on = Some(ground);
        self
    }

    /// Lets the person pick a color from the screen, with a button that
    /// shows where the system can do that. The app is given that one color
    /// and nothing else of the screen.
    #[must_use]
    pub fn eyedropper(mut self) -> ColorWell<C, G> {
        self.eyedropper = true;
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<Color>> IntoElement<C> for ColorWell<C, G> {
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let command = self.command.clone();
        let swatches =
            self.swatches.unwrap_or_else(|| NamedColor::ALL.map(DataColor::from).to_vec());
        let kind = WellKind {
            color: self.color,
            shown: Act::new(Rc::new(self.command), route),
            send: Rc::new(move |color| Act::new(Rc::new(command.clone().with_value(color)), route)),
            has_alpha: self.has_alpha,
            swatches: swatches.into(),
            readable_on: self.readable_on,
            eyedropper: self.eyedropper,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}
