// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The font field: a box with a family's name written in itself, which
//! opens a list of the fonts there are, with a field to search in.
//!
//! The list holds the system's fonts and the app's own
//! (`dukui_text::Fonts`), by the scripts they write (`scripts`), and none
//! that the person installed: which those are tells one computer from
//! another. A field that holds the name of a family that is not there keeps
//! it and says so.

mod family;
mod field;
mod panel;
mod scripts;

#[cfg(all(test, feature = "testing"))]
mod tests;

use std::fmt::Display;
use std::marker::PhantomData;
use std::rc::Rc;

pub use family::FontFamily;

use crate::command::{Commands, SetsValue, Uses};
use crate::controls::{NumberField, number_field};
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::layout::Length;
use crate::number::{Number, NumberFormat};
use crate::widget::value_command;
use field::{FieldKind, SizedKind};

/// How wide the box with the size is.
const SIZE_WIDTH: f64 = 56.0;

/// A field that holds a family of fonts, as `font_field(family, make)`
/// makes it.
pub struct FontField<C, G> {
    family: FontFamily,
    command: G,
    size: Option<Element<C>>,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Shows a field that holds the font `family` and opens a list of the
/// system's fonts and the app's own, each written in itself. Picking
/// another sends the command `make` gives for it.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn font_field<C, G>(family: &FontFamily, make: impl Fn(FontFamily) -> G) -> FontField<C, G>
where
    G: Commands + SetsValue<FontFamily>,
{
    FontField {
        family: family.clone(),
        command: value_command(family.clone(), make),
        size: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G> FontField<C, G> {
    /// Adds a box with the size of the letters, in whole `points` from 1 to
    /// 999, which sends the command `make` gives for another size.
    #[must_use]
    #[track_caller]
    pub fn size<S, T>(mut self, points: T, make: impl Fn(T) -> S) -> FontField<C, G>
    where
        T: Number + Display,
        C: Uses<S>,
        S: Commands + SetsValue<T>,
        NumberField<C, S, T>: IntoElement<C>,
    {
        let mut format = NumberFormat::integer();
        if let (Some(least), Some(most)) = (T::parse_plain("1"), T::parse_plain("999")) {
            format = format.range(least..=most);
        }
        let field = number_field(points, make).format(format).into_element();
        self.size = Some(field.width(Length::Fixed(SIZE_WIDTH)));
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<FontFamily>> IntoElement<C> for FontField<C, G> {
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let command = self.command.clone();
        let shown = Act::new(Rc::new(self.command), route);
        let kind = FieldKind {
            family: self.family,
            shown: shown.clone(),
            send: Rc::new(move |family| {
                Act::new(Rc::new(command.clone().with_value(family)), route)
            }),
        };
        let field = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made);
        match self.size {
            Some(size) => {
                let sized = SizedKind { shown };
                Element::new(Kind::Widget(Rc::new(sized)), vec![field, size], false)
            }
            None => field,
        }
    }
}
