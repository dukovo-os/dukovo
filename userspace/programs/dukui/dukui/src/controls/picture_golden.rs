// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the picture widget (section 22.5): its three fits, a
//! picture from the test bundle, the placeholder that stays where the
//! picture is missing, the failed element with its reason and Retry, and an
//! animated picture at rest under reduced motion with its play button. The
//! images wait for every decode in view, and are made as `golden` makes
//! the other widgets'.
//!
//! `DUKUI_BLESS=1 cargo test -p dukui --features testing golden` writes the
//! images again.

use super::golden::{sheets, sheets_with};
use super::tests::{Cmd, E};
use super::{Fit, image, text};
use crate::image::{Alpha, Image, ImageFailure, ImageSource, retry_button};
use crate::layout::{Length, Size};
use crate::{IntoElement, Reason, Text, col, row};

fn flag() -> ImageSource {
    let mut pixels = Vec::new();
    for y in 0..8_u8 {
        for x in 0..16_u8 {
            let ink: [u8; 4] = if x < 8 { [220, 60, 60, 255] } else { [60, 90, 220, 255] };
            pixels.extend_from_slice(&if y % 4 == 0 { [255, 255, 255, 255] } else { ink });
        }
    }
    ImageSource::held(Image::new(16, 8, pixels, Alpha::Straight).expect("an image of its size"))
}

fn boxed(fit: Fit) -> E {
    image(flag(), Text::verbatim("A flag"))
        .fit(fit)
        .width(Length::Fixed(40.0))
        .height(Length::Fixed(40.0))
}

#[test]
fn pictures_in_their_variants() {
    let waiting = image(flag(), Text::verbatim("Waiting")).fit(Fit::Fill);
    let view: E = col![
        row![boxed(Fit::Contain), boxed(Fit::Cover), boxed(Fit::Fill)].spacing(6.0),
        image(ImageSource::asset("badge"), Text::verbatim("A badge")),
        image(ImageSource::asset("nowhere"), Text::verbatim("Missing"))
            .size_hint(48.0, 24.0)
            .placeholder(waiting),
        image(ImageSource::asset("nowhere"), Text::verbatim("Missing")).failed(
            |failure: &ImageFailure| {
                col![
                    text(failure.reason()).caption().max_width(150.0),
                    retry_button::<Cmd>(failure),
                ]
                .spacing(4.0)
            }
        ),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("picture", Size::new(170.0, 250.0), &view);
}

#[test]
fn prints_in_their_variants() {
    let sized = |fit: Fit, side: f64| {
        let print = image(flag(), Text::verbatim("A flag")).framed().fit(fit);
        print.width(Length::Fixed(side)).height(Length::Fixed(side))
    };
    let view: E = row![
        sized(Fit::Contain, 48.0),
        sized(Fit::Cover, 48.0),
        // Too small for the dark line.
        sized(Fit::Cover, 24.0),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("picture-framed", Size::new(160.0, 64.0), &view);
}

#[test]
fn an_animated_picture_at_rest_in_its_variants() {
    let view: E = col![
        image(ImageSource::asset("spin"), Text::verbatim("Spinning")),
        image(ImageSource::asset("spin"), Text::verbatim("Spinning")).autoplay(false),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets_with("picture-animated", Size::new(80.0, 130.0), &view, true);
}
