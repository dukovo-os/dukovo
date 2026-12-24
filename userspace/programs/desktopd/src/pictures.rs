// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's own pictures, which lie in the program: the Super button's
//! ball and the marks of the notification area.

use std::path::Path;

use accounts::picture::MAX_BYTES;
use dukui::image::Image;

use crate::store;
use crate::taskbar::ink::Ink;

/// One of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    /// The ball of the Super button.
    Orb,
    /// What lies over it while it is lit.
    OrbLit,
    /// The ball and its light, for a taskbar larger than the usual one.
    OrbLarge,
    /// As [`Own::OrbLarge`].
    OrbLitLarge,
    /// The ball, as the picture of the desktop's own notices.
    OrbSmall,
    /// The network, connected.
    Network,
    /// The network, not connected.
    NetworkOff,
    /// The volume.
    Volume,
    /// The volume, muted.
    VolumeMuted,
    /// A person with no picture.
    Person,
    /// The rim of a person's own picture, as that one has.
    Rim,
    /// Lock, whose drawing is for a dark frame: the system's own has a dark bow.
    Lock,
    /// A stick, for the volumes that can be taken out.
    Stick,
    /// The bell of the notifications.
    Bell,
    /// The moon that the bell is while do not disturb is on.
    Moon,
    /// The moon of the tile that turns do not disturb on.
    Quiet,
    /// The night light's sun.
    Night,
    /// The dark theme's disc, half light and half dark.
    Dark,
    /// Two windows, for what lays them side by side.
    Layouts,
}

impl Own {
    const ALL: [Own; 19] = [
        Own::Orb,
        Own::OrbLit,
        Own::OrbLarge,
        Own::OrbLitLarge,
        Own::OrbSmall,
        Own::Network,
        Own::NetworkOff,
        Own::Volume,
        Own::VolumeMuted,
        Own::Person,
        Own::Rim,
        Own::Lock,
        Own::Stick,
        Own::Bell,
        Own::Moon,
        Own::Quiet,
        Own::Night,
        Own::Dark,
        Own::Layouts,
    ];

    fn drawing(self) -> &'static [u8] {
        match self {
            Own::Orb | Own::OrbLarge | Own::OrbSmall => include_bytes!("../icons/orb.svg"),
            Own::OrbLit | Own::OrbLitLarge => include_bytes!("../icons/orb-lit.svg"),
            Own::Network => include_bytes!("../icons/network.svg"),
            Own::NetworkOff => include_bytes!("../icons/network-off.svg"),
            Own::Volume => include_bytes!("../icons/volume.svg"),
            Own::VolumeMuted => include_bytes!("../icons/volume-muted.svg"),
            Own::Person => include_bytes!("../icons/person.svg"),
            Own::Rim => include_bytes!("../icons/rim.svg"),
            Own::Lock => include_bytes!("../icons/lock.svg"),
            Own::Stick => include_bytes!("../icons/stick.svg"),
            Own::Bell => include_bytes!("../icons/bell.svg"),
            Own::Moon => include_bytes!("../icons/moon.svg"),
            Own::Quiet => include_bytes!("../icons/quiet.svg"),
            Own::Night => include_bytes!("../icons/night.svg"),
            Own::Dark => include_bytes!("../icons/dark.svg"),
            Own::Layouts => include_bytes!("../icons/layouts.svg"),
        }
    }

    /// Its drawing in dark ink, for a mark of the notification area over a
    /// light picture, whose white it is drawn in.
    fn dark(self) -> Vec<u8> {
        let [red, green, blue] =
            Ink::Dark.color().srgb_channels().map(|c| (c * 255.0).round() as u8);
        let ink = format!("#{red:02x}{green:02x}{blue:02x}");
        String::from_utf8_lossy(self.drawing()).replace("#fff", &ink).into_bytes()
    }

    /// The side it shows at, in logical pixels.
    #[must_use]
    pub const fn points(self) -> f64 {
        match self {
            Own::Orb | Own::OrbLit => 34.0,
            // On the largest taskbar.
            Own::OrbLarge | Own::OrbLitLarge => 62.0,
            Own::Person | Own::Rim => 32.0,
            Own::OrbSmall | Own::Quiet | Own::Night | Own::Dark => 20.0,
            _ => 16.0,
        }
    }
}

/// All of them, drawn for screens of one scale.
#[derive(Debug, Default)]
pub struct Pictures {
    scale: f64,
    drawn: Vec<Image>,
    /// The [`MARKS`] in dark ink.
    dark: Vec<Image>,
}

/// The marks of the notification area, which are of one color.
const MARKS: [Own; 7] = [
    Own::Network,
    Own::NetworkOff,
    Own::Volume,
    Own::VolumeMuted,
    Own::Stick,
    Own::Bell,
    Own::Moon,
];

impl Pictures {
    /// Draws them anew if a point has another number of pixels, `scale`.
    ///
    /// # Panics
    ///
    /// When a drawing of the program's own cannot be read, which its tests
    /// rule out.
    pub fn draw_at(&mut self, scale: f64) {
        if self.scale == scale {
            return;
        }
        self.scale = scale;
        let draw = |own: Own, drawing: &[u8]| {
            let pixels = (own.points() * scale).ceil().clamp(1.0, 1024.0) as u16;
            Image::decode_within(drawing, pixels, pixels).expect("a test draws each of them")
        };
        self.drawn = Own::ALL.map(|own| draw(own, own.drawing())).into();
        self.dark = MARKS.map(|own| draw(own, &own.dark())).into();
    }

    /// The mark `own` in `ink`, as [`Pictures::get`].
    #[must_use]
    pub fn in_ink(&self, own: Own, ink: Ink) -> Option<&Image> {
        match ink {
            Ink::Light => self.get(own),
            Ink::Dark => self.dark.get(MARKS.iter().position(|mark| *mark == own)?),
        }
    }

    /// The picture `own`; none before there is a screen to draw it for.
    #[must_use]
    pub fn get(&self, own: Own) -> Option<&Image> {
        self.drawn.get(own as usize)
    }
}

/// The most pixels across that a person's picture is kept at: what it shows
/// at on a screen of the largest scale.
const PORTRAIT_MOST: u16 = 256;

/// The picture of the person's own.
#[derive(Clone, Debug)]
pub struct Portrait(pub Image);

impl PartialEq for Portrait {
    fn eq(&self, other: &Portrait) -> bool {
        self.0.is_clone_of(&other.0)
    }
}

impl Portrait {
    /// Reads the file `path`, which is a PNG or a JPEG. It is not for the
    /// thread that draws.
    ///
    /// # Errors
    ///
    /// Why there is no picture, in words for the system log.
    pub fn read(path: &Path) -> Result<Portrait, String> {
        let bytes = store::read(path, MAX_BYTES as u64);
        let bytes = bytes.map_err(|why| format!("{}: {why}", path.display()))?;
        let image = Image::decode_within(&bytes, PORTRAIT_MOST, PORTRAIT_MOST);
        image.map(Portrait).map_err(|why| format!("{}: {why}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_drawn_as_large_as_the_screen_needs_it() {
        let mut pictures = Pictures::default();
        assert!(pictures.get(Own::Orb).is_none());
        for scale in [1.0, 1.5, 4.0] {
            pictures.draw_at(scale);
            for own in Own::ALL {
                let image = pictures.get(own).unwrap();
                let side = (own.points() * scale) as u16;
                assert_eq!((image.width(), image.height()), (side, side), "{own:?} at {scale}");
                assert!(image.drawn_pixels().iter().any(|&part| part != 0), "{own:?} is empty");
            }
        }
    }
}
