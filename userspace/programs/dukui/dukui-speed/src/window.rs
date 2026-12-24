// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window the rows of a window are played on. It has two tabs, each with
//! a list of 1,000 rows, can fill the screen, and has a new title at each
//! press of [`RETITLE_KEYS`]. With `--masonry` it shows
//! 200 pictures instead, in a layout of its own that places each in the
//! shortest column and is laid out again for every width.

use dukui::image::{Alpha, Image, ImageSource};
use dukui::layout::{Children, Constraints, Layout, Point, Rect, Size, layout, scroll};
use dukui::prelude::*;

/// The window's size.
const SIZE: (f64, f64) = (800.0, 600.0);

/// The rows of each tab's list.
const ROWS: u32 = 1_000;

/// The pictures of the masonry.
const PICTURES: u16 = 200;

/// The width of each picture's pixels, which no column is wider than.
const PICTURE_WIDTH: u16 = 200;

/// The narrowest column of the masonry.
const COLUMN: f64 = 120.0;

/// The room between the pictures.
const GAP: f64 = 8.0;

/// The key that gives the window another title.
pub const RETITLE_KEYS: &str = "F2";

/// The app, with the ID `id`, showing the masonry if `masonry`.
pub fn app(id: &str, masonry: bool) -> App {
    App::new(id).window(move || Window::new(Shown::new(masonry)).size(SIZE.0, SIZE.1))
}

/// What the window shows.
pub struct Shown {
    tab: Which,
    full_screen: bool,
    /// How many titles the window has had; none is the app's name.
    titles: u32,
    rows: Vec<u32>,
    /// Empty unless the window shows the masonry.
    pictures: Vec<Image>,
}

/// The two tabs.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The first.
    First,
    /// The second.
    Second,
}

/// What a person can do to the window.
#[derive(Commands)]
pub enum ShownCommand {
    /// Shows a tab.
    Tab(Which),
    /// Fills the screen, or stops filling it.
    FullScreen(bool),
    /// Gives the window another title.
    #[command(shortcut = "F2")]
    Retitle,
}

impl Shown {
    fn new(masonry: bool) -> Shown {
        Shown {
            tab: Which::First,
            full_screen: false,
            titles: 0,
            rows: (1..=ROWS).collect(),
            pictures: if masonry { (0..PICTURES).map(picture).collect() } else { Vec::new() },
        }
    }

    fn rows(&self) -> &[u32] {
        &self.rows
    }

    fn list_of(tab: Which) -> Element<ShownCommand> {
        let name = match tab {
            Which::First => t!("which-first"),
            Which::Second => t!("which-second"),
        };
        list(Shown::rows, move |_: &Shown, row: &u32| {
            text(t!("shown-row", row = *row, tab = name.clone()))
        })
        .accessible_name(t!("shown-rows"))
        .height(Length::Fill)
        .into_element()
    }

    fn tabs(&self) -> Element<ShownCommand> {
        tabs(
            &self.tab,
            ShownCommand::Tab,
            [
                tab(t!("which-first"), || Shown::list_of(Which::First)),
                tab(t!("which-second"), || Shown::list_of(Which::Second)),
            ],
        )
    }

    fn masonry(&self) -> Element<ShownCommand> {
        let pictures = self.pictures.iter().zip(0u16..).map(|(image_of, number)| {
            let size = Size::new(f64::from(image_of.width()), f64::from(image_of.height()));
            image(ImageSource::held(image_of.clone()), t!("shown-picture", number = number + 1))
                .layout_data(size)
                .key(number)
        });
        scroll(layout(Masonry, pictures)).height(Length::Fill).into_element()
    }
}

impl Component for Shown {
    type Command = ShownCommand;

    fn view(&self) -> Element<ShownCommand> {
        let shown = if self.pictures.is_empty() { self.tabs() } else { self.masonry() };
        let title = (self.titles > 0).then(|| t!("shown-title", number = self.titles));
        col![shown.height(Length::Fill)]
            .full_screen(self.full_screen, ShownCommand::FullScreen)
            .window_title(title)
    }

    fn run(&mut self, command: ShownCommand, _cx: &mut Cx<Self>) {
        match command {
            ShownCommand::Tab(tab) => self.tab = tab,
            ShownCommand::FullScreen(full) => self.full_screen = full,
            ShownCommand::Retitle => self.titles = self.titles.saturating_add(1),
        }
    }
}

/// A picture of one color, whose height its number gives.
fn picture(number: u16) -> Image {
    let height = 120 + number.wrapping_mul(37) % 200;
    let shade = |by: u16| u8::try_from(number.wrapping_mul(by) % 200 + 40).unwrap_or(u8::MAX);
    let pixel = [shade(7), shade(11), shade(13), 255];
    let pixels = pixel.repeat(usize::from(PICTURE_WIDTH) * usize::from(height));
    // The pixels are as many as the size says, and `new` refuses nothing else
    // of a picture this small.
    Image::new(PICTURE_WIDTH, height, pixels, Alpha::Straight).expect("4 bytes for each pixel")
}

/// The pictures in columns of equal width, each in the column that is the
/// shortest so far. Each child says its picture's size with `layout_data`.
struct Masonry;

impl Layout for Masonry {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let width = room.max.width;
        let (_, height) = places(width, &sizes(children));
        Size::new(width, height)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let (places, _) = places(bounds.width(), &sizes(children));
        for (index, place) in places.into_iter().enumerate() {
            let size = children.measure(index, Constraints::tight(place.size));
            children.place(index, place.origin, size);
        }
    }
}

/// The picture's size each child says.
fn sizes(children: &Children<'_>) -> Vec<Size> {
    (0..children.len())
        .map(|index| children.data::<Size>(index).copied().unwrap_or_default())
        .collect()
}

/// Where the pictures of `sizes` go in a masonry `width` wide, and how tall
/// it is: as many columns as have room at [`COLUMN`] or wider.
fn places(width: f64, sizes: &[Size]) -> (Vec<Rect>, f64) {
    let columns = ((width + GAP) / (COLUMN + GAP)).floor().max(1.0);
    let column = ((width - GAP * (columns - 1.0)) / columns).floor().max(0.0);
    // At least 1, and no more than a window's width holds.
    let mut heights = vec![0.0_f64; columns as usize];
    let places = sizes
        .iter()
        .map(|picture| {
            let shortest = heights
                .iter()
                .enumerate()
                .min_by(|(_, one), (_, other)| one.total_cmp(other))
                .map_or(0, |(index, _)| index);
            let tall = (picture.height * column / picture.width.max(1.0)).round();
            let left = f64::from(u32::try_from(shortest).unwrap_or(u32::MAX)) * (column + GAP);
            let place = Rect::new(Point::new(left, heights[shortest]), Size::new(column, tall));
            heights[shortest] += tall + GAP;
            place
        })
        .collect();
    let tallest = heights.into_iter().fold(0.0, f64::max);
    (places, (tallest - GAP).max(0.0))
}

#[cfg(test)]
mod tests {
    use dukui::testing::{Role, TestApp};

    use super::*;

    fn sizes_of(heights: &[f64]) -> Vec<Size> {
        heights.iter().map(|&height| Size::new(200.0, height)).collect()
    }

    fn corners(places: &[Rect]) -> Vec<(f64, f64, f64, f64)> {
        places
            .iter()
            .map(|place| (place.left(), place.top(), place.width(), place.height()))
            .collect()
    }

    #[test]
    fn each_picture_goes_to_the_shortest_column_at_its_shape() {
        let (places, height) = places(256.0, &sizes_of(&[200.0, 100.0, 100.0, 50.0]));
        assert_eq!(
            corners(&places),
            [
                (0.0, 0.0, 124.0, 124.0),
                (132.0, 0.0, 124.0, 62.0),
                (132.0, 70.0, 124.0, 62.0),
                (0.0, 132.0, 124.0, 31.0),
            ]
        );
        assert_eq!(height, 163.0);
    }

    #[test]
    fn a_wider_window_has_more_columns_no_wider_than_a_pictures_pixels() {
        let across = |width: f64| {
            let (places, _) = places(width, &sizes_of(&[100.0; 20]));
            let row = places.iter().filter(|place| place.top() == 0.0).count();
            (row, places[0].width())
        };
        assert_eq!(across(100.0), (1, 100.0));
        assert_eq!(across(800.0), (6, 126.0));
        assert_eq!(across(900.0), (7, 121.0));
        for width in 248..2_000 {
            let (_, column) = across(f64::from(width));
            assert!(column <= f64::from(PICTURE_WIDTH), "{width}: {column}");
        }
    }

    #[test]
    fn each_tab_shows_its_own_thousand_rows() {
        let mut app = TestApp::new(app("org.dukovo.speed.window", false));
        app.click(Role::Tab, "First");
        app.expect(Role::ListItem, "Row 1 of First");
        app.press("Ctrl+Tab");
        app.expect(Role::ListItem, "Row 1 of Second");
        app.press("Ctrl+Tab");
        app.expect(Role::ListItem, "Row 1 of First");
    }

    #[test]
    fn f11_fills_the_screen_and_gives_it_back() {
        let mut app = TestApp::new(app("org.dukovo.speed.window", false));
        app.press("F11");
        assert!(app.window(0).is_full_screen());
        app.press("F11");
        assert!(!app.window(0).is_full_screen());
    }

    #[test]
    fn f2_gives_the_window_another_title_each_time() {
        let mut app = TestApp::new(app("org.dukovo.speed.window", false));
        for number in 1..=3 {
            app.press(RETITLE_KEYS);
            // The number is set apart from the words around it.
            assert_eq!(app.window(0).title(), format!("Document \u{2068}{number}\u{2069}"));
        }
    }

    #[test]
    fn the_masonry_places_its_pictures_again_for_a_new_width() {
        let mut app = TestApp::new(app("org.dukovo.speed.window", true));
        let narrow = app.find(Role::Image, "Picture 1").place();
        app.resize(900, 600);
        let wide = app.find(Role::Image, "Picture 1").place();
        assert_ne!(narrow, wide);
    }
}
