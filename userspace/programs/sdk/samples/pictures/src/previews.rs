//! The window in the states a person sees it in, for `dukovo preview` and
//! `dukovo check`.

use dukui::image::Alpha;

use super::*;

/// A picture of the sky before the sun is up, `width` by `height` pixels.
fn dawn(width: u16, height: u16) -> Image {
    let rows = (0..height).flat_map(|row| {
        let down = u8::try_from(u32::from(row) * 255 / u32::from(height)).unwrap_or(u8::MAX);
        [down, down / 2, 128, 255].repeat(usize::from(width))
    });
    Image::new(width, height, rows.collect(), Alpha::Straight).expect("it has all its pixels")
}

fn showing(name: &str, image: Image) -> Pictures {
    Pictures {
        shown: Some(Shown {
            name: name.into(),
            image,
        }),
        ..Pictures::new(None)
    }
}

#[dukui::preview]
fn no_picture() -> Pictures {
    Pictures::new(None)
}

#[dukui::preview]
fn a_small_picture() -> Pictures {
    showing("dawn.png", dawn(320, 200))
}

#[dukui::preview(page)]
fn a_picture_larger_than_the_window() -> Pictures {
    Pictures {
        zoom: ZOOMS.len() - 1,
        ..showing("dawn.png", dawn(1200, 800))
    }
}

#[dukui::preview]
fn a_file_that_is_too_large() -> Pictures {
    let error = Some(t!("pictures-too-large"));
    Pictures {
        error,
        ..showing("dawn.png", dawn(320, 200))
    }
}
