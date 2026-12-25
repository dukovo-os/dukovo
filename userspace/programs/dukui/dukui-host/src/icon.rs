// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The icons in frames, and what else frames are drawn with that this
//! library does not carry.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::image::{Image, probe};

/// The largest side an icon is drawn at, in pixels.
const SIDE_MOST: u32 = 1024;

/// The bytes of a pixel.
const PIXEL: usize = 4;

/// The icon of an app: an SVG or a PNG image, drawn as large as it is
/// shown.
#[derive(Clone, PartialEq, Eq)]
pub struct Icon(Arc<[u8]>);

impl fmt::Debug for Icon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Icon({} bytes)", self.0.len())
    }
}

impl Icon {
    /// The icon whose file holds `bytes`. None for what is no picture.
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Option<Icon> {
        probe(&bytes).ok()?;
        Some(Icon(bytes.into()))
    }

    /// The icon in a square of `side` pixels, in the middle of it: red,
    /// green, blue and how much each pixel covers, which the colors are not
    /// multiplied by. None where the file is damaged.
    #[must_use]
    pub fn drawn(&self, side: u32) -> Option<Vec<u8>> {
        let most = u16::try_from(side.min(SIDE_MOST)).ok()?;
        let image = Image::decode_within(&self.0, most, most).ok()?;
        let (side, across) = (side as usize, usize::from(image.width()));
        let left = (side - across) / 2;
        let top = (side - usize::from(image.height())) / 2;
        let mut square = vec![0; side * side * PIXEL];
        let rows = square.chunks_exact_mut(side * PIXEL).skip(top);
        for (to, from) in rows.zip(image.drawn_pixels().chunks_exact(across * PIXEL)) {
            let to = to[left * PIXEL..].as_chunks_mut::<PIXEL>().0;
            for (to, from) in to.iter_mut().zip(from.as_chunks::<PIXEL>().0) {
                *to = divided(*from);
            }
        }
        Some(square)
    }
}

/// `pixel` with its colors no longer multiplied by how much it covers.
fn divided([red, green, blue, cover]: [u8; PIXEL]) -> [u8; PIXEL] {
    let color = |color: u8| {
        let whole = (u32::from(color) * 255 + u32::from(cover) / 2).checked_div(cover.into());
        whole.map_or(0, |whole| u8::try_from(whole).unwrap_or(u8::MAX))
    };
    [color(red), color(green), color(blue), cover]
}

/// What frames are drawn with that this library does not carry.
#[derive(Clone, Debug, Default)]
pub struct Kit {
    /// The folder of Dukovo's own fonts, below `fonts`, and icons, below
    /// `icons`. Without it the titles are in the letters of Dukovo's
    /// consoles.
    pub resources: Option<PathBuf>,
    /// The app's own icon. Without it its windows have the one of a window
    /// that has none.
    pub icon: Option<Icon>,
}

impl Kit {
    /// Where Dukovo's fonts are.
    pub(crate) fn fonts(&self) -> Option<PathBuf> {
        Some(self.resources.as_ref()?.join("fonts"))
    }

    /// The icon `name` of the system's set, or the app's own for no name.
    fn icon(&self, name: Option<&str>) -> Option<Icon> {
        let Some(name) = name else { return self.icon.clone() };
        let file = self.resources.as_ref()?.join("icons").join(format!("{name}.svg"));
        Icon::new(fs::read(file).ok()?)
    }
}

/// An icon as a frame shows it.
pub(crate) type Drawn = Rc<[u8]>;

/// The icons of a picture's frames, each drawn once.
#[derive(Default)]
pub(crate) struct Icons {
    kit: Kit,
    /// The side they are drawn at, in pixels.
    side: u32,
    drawn: BTreeMap<Option<String>, Option<Drawn>>,
}

impl Icons {
    pub(crate) fn new(kit: Kit) -> Icons {
        Icons { kit, ..Icons::default() }
    }

    /// The icon of a window that names `name` ([`Kit::icon`]), `side` pixels
    /// wide and high. None where there is none, or no room for it.
    pub(crate) fn of(&mut self, name: Option<&str>, side: i32) -> Option<Drawn> {
        let side = u32::try_from(side).ok().filter(|side| *side > 0)?;
        if self.side != side {
            (self.side, self.drawn) = (side, BTreeMap::new());
        }
        let name = name.map(str::to_owned);
        if let Some(drawn) = self.drawn.get(&name) {
            return drawn.clone();
        }
        let icon = self.kit.icon(name.as_deref());
        let drawn = icon.and_then(|icon| icon.drawn(side)).map(Rc::from);
        self.drawn.insert(name, drawn.clone());
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture twice as wide as it is high, half of it seen through.
    const WIDE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4">
        <rect width="8" height="4" fill="#c80000" fill-opacity="0.5"/></svg>"##;

    #[test]
    fn an_icon_is_in_the_middle_of_its_square_in_its_own_colors() {
        let icon = Icon::new(WIDE.into()).unwrap();
        let drawn = icon.drawn(20).unwrap();
        let pixels = drawn.as_chunks::<PIXEL>().0;
        assert_eq!(pixels.len(), 400);
        for (at, pixel) in pixels.iter().enumerate() {
            let covers = (5..15).contains(&(at / 20));
            let [red, green, blue, cover] = *pixel;
            assert_eq!((red > 195, green, blue), (covers, 0, 0), "{at}: {pixel:?}");
            assert_eq!((126..=129).contains(&cover), covers, "{at}: {pixel:?}");
        }
    }

    #[test]
    fn what_is_no_picture_is_no_icon() {
        assert_eq!(Icon::new(b"icon = \"notes\"".to_vec()), None);
        assert_eq!(Icon::new(Vec::new()), None);
    }

    #[test]
    fn a_window_that_names_no_icon_has_the_app_s_and_a_missing_one_is_none() {
        let mut icons = Icons::new(Kit { icon: Icon::new(WIDE.into()), resources: None });
        assert_eq!(icons.of(None, 19).unwrap().len(), 19 * 19 * PIXEL);
        assert_eq!(icons.of(None, 38).unwrap().len(), 38 * 38 * PIXEL);
        assert_eq!(icons.of(Some("edit-find"), 19), None, "nobody said where the set is");
        assert_eq!(icons.of(None, 0), None, "a window with no frame");
        let set = concat!(env!("CARGO_MANIFEST_DIR"), "/../dukui-render");
        let mut icons = Icons::new(Kit { icon: None, resources: Some(set.into()) });
        assert!(icons.of(Some("edit-find"), 19).is_some());
        assert_eq!(icons.of(Some("no-such-icon"), 19), None);
        assert_eq!(icons.of(None, 19), None);
    }
}
