// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `avatar(&name, picture)` and `avatar_stack(people)`: a person in a
//! circle (section 12).
//!
//! An avatar shows the person's picture, or their initials on a color
//! drawn from the name when there is no picture. The initials come from
//! `format::person_name(&name, NameStyle::Initials)`, so a Japanese name
//! gives its family name's first character; the color is one of the
//! theme's twelve named colors (`Token::Label(n)`), chosen by a hash of
//! the name that never changes, so the same name has the same color in
//! every app. The initials are black or white, whichever reads better on
//! the color. `.presence(..)` adds a dot at the end of the bottom edge;
//! the screen reader names the person and says the presence, so the dot's
//! color is never alone. A stack overlaps several avatars, each later one
//! over the one before, and shows the number of those it leaves out.
//!
//! When an avatar's color is not the one another app gives, compare
//! `color_of`'s hash with the name's parts; when its initials are wrong,
//! compare `format::person_name`'s tests.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Circle, Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::{NamedColor, Token};
use icu_normalizer::ComposingNormalizerBorrowed;

use super::look::{contrast, from_start};
use crate::Text;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format::{self, NameStyle, PersonName};
use crate::image::{Image, ImageSource, Lookup, Nearness, Shown};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// How wide and tall an avatar is when the view does not say.
const SIDE: f64 = 32.0;

/// The smallest and the largest side the view may ask for.
const SIDES: (f64, f64) = (16.0, 128.0);

/// How many avatars a stack shows before it counts the rest.
const MOST: usize = 5;

/// How much of an avatar the next one in a stack covers, in thirds.
const OVERLAP: f64 = 1.0 / 3.0;

/// Says whether a person is there, as the dot on their avatar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Presence {
    /// Available.
    Online,
    /// Away from the keyboard.
    Away,
    /// Not to be disturbed.
    Busy,
    /// Not there.
    Offline,
}

impl Presence {
    fn token(self) -> Token {
        match self {
            Presence::Online => Token::Ok,
            Presence::Away => Token::Warn,
            Presence::Busy => Token::Bad,
            Presence::Offline => Token::Muted,
        }
    }

    fn words(self) -> Text {
        Text::message(match self {
            Presence::Online => "dukui-presence-online",
            Presence::Away => "dukui-presence-away",
            Presence::Busy => "dukui-presence-busy",
            Presence::Offline => "dukui-presence-offline",
        })
    }
}

/// The named color of `name`: the same for the same name in every app and
/// every release (section 12). It is drawn from the given and family names
/// alone, in Unicode's composed form (NFC), so an app that knows the
/// name's language or a nickname gives the person the color an app that
/// does not gives them. The bytes hashed are spelled out (the given name, a
/// U+0000, the family name) and hashed with 64-bit FNV-1a, whose answer is
/// fixed, as Rust's own `Hash` of a type is not across compilers.
pub(crate) fn color_of(name: &PersonName) -> NamedColor {
    let nfc = ComposingNormalizerBorrowed::new_nfc();
    let given = nfc.normalize(name.given());
    let family = nfc.normalize(name.family());
    let bytes = given.bytes().chain([0]).chain(family.bytes());
    let hash =
        bytes.fold(FNV_OFFSET, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME));
    // The remainder is below the number of named colors, which fits a usize.
    NamedColor::ALL[(hash % NamedColor::ALL.len() as u64) as usize]
}

/// FNV-1a's 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a's 64-bit prime.
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// An avatar, as `avatar(&name, picture)` makes it.
#[derive(Clone, Debug)]
pub struct Avatar {
    name: PersonName,
    picture: Option<ImageSource>,
    presence: Option<Presence>,
    side: f64,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows a person as their picture, or as their initials while there is none.
#[must_use]
#[track_caller]
pub fn avatar(name: &PersonName, picture: impl Into<Option<ImageSource>>) -> Avatar {
    Avatar {
        name: name.clone(),
        picture: picture.into(),
        presence: None,
        side: SIDE,
        made: MadeAt::here(),
    }
}

impl Avatar {
    /// Adds a dot for where the person is.
    #[must_use]
    pub fn presence(mut self, presence: Presence) -> Avatar {
        self.presence = Some(presence);
        self
    }

    /// Draws the avatar `side` logical pixels across, between 16 and 128.
    #[must_use]
    pub fn size(mut self, side: f64) -> Avatar {
        self.side = if side.is_nan() { SIDE } else { side.clamp(SIDES.0, SIDES.1) };
        self
    }

    fn same_look(&self, other: &Avatar) -> bool {
        self.name == other.name
            && self.presence == other.presence
            && self.side == other.side
            && match (&self.picture, &other.picture) {
                (Some(one), Some(two)) => one == two,
                (None, None) => true,
                _ => false,
            }
    }
}

impl<C> IntoElement<C> for Avatar {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        Element::new(Kind::Widget(Rc::new(People(vec![self]))), Vec::new(), false).made(made)
    }
}

/// Several avatars overlapped, as `avatar_stack(people)` makes them.
#[derive(Clone, Debug)]
pub struct AvatarStack {
    people: Vec<Avatar>,
    most: usize,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows several people as avatars overlapped in a row, the first at the start.
#[must_use]
#[track_caller]
pub fn avatar_stack(people: impl IntoIterator<Item = Avatar>) -> AvatarStack {
    // Past this many a stack is a list, not a stack, and a view that
    // builds more asks for a cost no one sees.
    const CAP: usize = 256;
    AvatarStack { people: people.into_iter().take(CAP).collect(), most: MOST, made: MadeAt::here() }
}

impl AvatarStack {
    /// Shows at most `most` avatars and counts the rest; at least one.
    #[must_use]
    pub fn most(mut self, most: usize) -> AvatarStack {
        self.most = most.max(1);
        self
    }

    /// Draws every avatar `side` across.
    #[must_use]
    pub fn size(mut self, side: f64) -> AvatarStack {
        self.people = self.people.into_iter().map(|person| person.size(side)).collect();
        self
    }
}

impl<C> IntoElement<C> for AvatarStack {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let shown = self.people.len().min(self.most);
        let left_out = self.people.len() - shown;
        let mut people = self.people;
        people.truncate(shown);
        Element::new(
            Kind::Widget(Rc::new(Faces { people: People(people), left_out })),
            Vec::new(),
            false,
        )
        .made(made)
    }
}

/// What an avatar or a stack's element holds: the faces it draws.
#[derive(Clone, Debug)]
struct People(Vec<Avatar>);

/// The kind of both builders: the faces shown and the count left out.
#[derive(Clone, Debug)]
struct Faces {
    people: People,
    left_out: usize,
}

impl ElementKind for People {
    fn name(&self) -> &'static str {
        "avatar"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Face::new(Faces { people: self.clone(), left_out: 0 }, false))
    }
}

impl ElementKind for Faces {
    fn name(&self) -> &'static str {
        "avatar_stack"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Face::new(self.clone(), true))
    }
}

struct Face {
    faces: Faces,
    stacked: bool,
    /// The initials of each face, and of the count, as laid out.
    initials: Vec<Option<Arc<Laid>>>,
    count: Option<Arc<Laid>>,
    names: Vec<String>,
    /// The decoded pictures last drawn, whose leases keep them in the
    /// cache while the face shows them.
    shown: RefCell<Vec<Option<Shown>>>,
}

impl Face {
    fn new(faces: Faces, stacked: bool) -> Face {
        Face {
            faces,
            stacked,
            initials: Vec::new(),
            count: None,
            names: Vec::new(),
            shown: RefCell::new(Vec::new()),
        }
    }

    fn side(&self) -> f64 {
        self.faces.people.0.first().map_or(SIDE, |person| person.side)
    }

    /// How far each face after the first is from the one before it.
    fn step(&self) -> f64 {
        (self.side() * (1.0 - OVERLAP)).round()
    }

    /// How many circles are drawn: the faces and the count.
    fn circles(&self) -> usize {
        self.faces.people.0.len() + usize::from(self.faces.left_out > 0)
    }
}

/// Where `image` is drawn to cover `place` in its own shape, in the middle.
fn covering(place: Rect, image: &Image) -> Rect {
    let (across, down) = (f64::from(image.width()), f64::from(image.height()));
    let grow = (place.width() / across).max(place.height() / down);
    let size = Size::new(across * grow, down * grow);
    Rect::new(
        Point::new(
            place.left() + (place.width() - size.width) / 2.0,
            place.top() + (place.height() - size.height) / 2.0,
        ),
        size,
    )
}

impl Face {
    /// The picture of face `index` for a circle of `side` logical pixels:
    /// the one the app holds, or the bundle's, decoded at the size shown,
    /// where it has arrived. The initials show until then.
    fn picture_of(&self, cx: &PaintCx<'_>, index: usize, side: f64) -> Option<Image> {
        let source = self.faces.people.0.get(index)?.picture.as_ref()?;
        let mut shown = self.shown.borrow_mut();
        shown.resize(self.faces.people.0.len(), None);
        if let Some(held) = source.held_image() {
            return Some(held.clone());
        }
        let pictures = &cx.walk.env.pictures;
        // The picture covers the circle, so the side that is shorter is
        // `side` and the longer is more.
        let header = pictures.header(source, cx.serial())?.ok()?;
        let across = f64::from(header.width()).max(1.0);
        let down = f64::from(header.height()).max(1.0);
        let grow = (side / across).max(side / down) * cx.scale();
        // Clamped to a side's range first, so the cast cannot truncate.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
        let within = (
            (across * grow).ceil().clamp(1.0, f64::from(u16::MAX)) as u16,
            (down * grow).ceil().clamp(1.0, f64::from(u16::MAX)) as u16,
        );
        let found = match pictures.image(source, within, cx.serial(), Nearness::InView) {
            Lookup::Ready(held) | Lookup::Waiting(Some(held)) => Some(held),
            Lookup::Waiting(None) | Lookup::Failed(_) => None,
        };
        let image = found.as_ref().map(|held| held.image().clone());
        shown[index] = found;
        image
    }
}

impl AnyWidget for Face {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let next = if let Some(faces) = element.downcast_ref::<Faces>() {
            faces.clone()
        } else if let Some(people) = element.downcast_ref::<People>() {
            Faces { people: people.clone(), left_out: 0 }
        } else {
            return;
        };
        let (one, two) = (&self.faces.people.0, &next.people.0);
        let same = one.len() == two.len()
            && one.iter().zip(two).all(|(one, two)| one.same_look(two))
            && self.faces.left_out == next.left_out;
        self.faces = next;
        if !same {
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let side = self.side();
        self.initials = self
            .faces
            .people
            .0
            .iter()
            .map(|person| {
                // A picture the app does not hold waits to be read, and the
                // initials show until it arrives or where it fails.
                if let Some(source) = person.picture.as_ref().filter(|s| s.held_image().is_none()) {
                    cx.env().pictures.header(source, cx.serial());
                }
                person.picture.as_ref().and_then(ImageSource::held_image).is_none().then(|| {
                    let words =
                        cx.env().text(&format::person_name(&person.name, NameStyle::Initials));
                    cx.line(&words, &TextStyle::body().size((person.side * 0.4) as f32), None)
                })
            })
            .collect();
        self.count = (self.faces.left_out > 0).then(|| {
            let words = cx.env().text(&format::number(self.faces.left_out as f64));
            cx.line(&format!("+{words}"), &TextStyle::body().size((side * 0.34) as f32), None)
        });
        self.names = self
            .faces
            .people
            .0
            .iter()
            .map(|person| cx.env().text(&format::person_name(&person.name, NameStyle::Medium)))
            .collect();
        let across = side + self.step() * (self.circles().saturating_sub(1)) as f64;
        room.fit(Size::new(across, side))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let side = self.side();
        let step = self.step();
        let ground = cx.color(Token::Background);
        for (index, person) in self.faces.people.0.iter().enumerate() {
            let left = from_start(bounds, cx.direction(), step * index as f64, side);
            let place = Rect::new(Point::new(left, bounds.top()), Size::new(side, side));
            let circle = Circle::new(place.center(), side / 2.0);
            if self.stacked && index > 0 {
                painter.fill(&Circle::new(place.center(), side / 2.0 + 2.0), ground);
            }
            match self.picture_of(cx, index, side) {
                Some(image) => {
                    let area = covering(place, &image);
                    painter.clip(&circle, |painter| painter.image(&image, area));
                }
                None => {
                    let fill = cx.color(Token::Label(color_of(&person.name)));
                    painter.fill(&circle, fill);
                    if let Some(Some(laid)) = self.initials.get(index) {
                        let ink = readable_on(fill);
                        paint_centered(painter, laid, place, ink);
                    }
                }
            }
            painter.stroke(
                &Circle::new(place.center(), side / 2.0 - 0.5),
                cx.color(Token::Text).with_alpha(0.25),
                &StrokeStyle::new(1.0),
            );
            if let Some(presence) = person.presence {
                paint_dot(cx, painter, place, presence);
            }
        }
        if let Some(laid) = &self.count {
            let index = self.faces.people.0.len();
            let left = from_start(bounds, cx.direction(), step * index as f64, side);
            let place = Rect::new(Point::new(left, bounds.top()), Size::new(side, side));
            painter.fill(&Circle::new(place.center(), side / 2.0 + 2.0), ground);
            painter.fill(&Circle::new(place.center(), side / 2.0), cx.color(Token::Sunken));
            paint_centered(painter, laid, place, cx.color(Token::Text));
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if !self.stacked {
            let Some(person) = self.faces.people.0.first() else { return };
            node.set_role(Role::Image);
            if let Some(name) = self.names.first() {
                node.set_name(Text::data(name));
            }
            if let Some(presence) = person.presence {
                node.set_description(presence.words());
            }
            return;
        }
        node.set_role(Role::Group);
        let mut names: Vec<String> = self.names.clone();
        if self.faces.left_out > 0 {
            names.push(format!("+{}", self.faces.left_out));
        }
        node.set_name(format::list(names));
    }
}

/// Black or white, whichever has the more contrast with `fill`.
fn readable_on(fill: Color) -> Color {
    let (black, white) = (Color::rgb8(0, 0, 0), Color::rgb8(255, 255, 255));
    if contrast(black, fill) >= contrast(white, fill) { black } else { white }
}

fn paint_centered(painter: &mut Painter<'_>, laid: &Laid, place: Rect, ink: Color) {
    let size = laid.size();
    let origin = Point::new(
        place.left() + ((place.width() - size.width) / 2.0).round(),
        place.top() + ((place.height() - size.height) / 2.0).round(),
    );
    laid.paint(painter, origin, ink, Antialias::Gray);
}

/// The dot of `presence` at the end of the bottom edge of `place`, with a
/// ring in the window's ground so it reads over any picture.
fn paint_dot(cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect, presence: Presence) {
    let radius = (place.width() * 0.14).max(4.0);
    let x = match cx.direction() {
        crate::window_tree::env::Direction::LeftToRight => place.right() - radius - 0.5,
        crate::window_tree::env::Direction::RightToLeft => place.left() + radius + 0.5,
    };
    let center = Point::new(x, place.bottom() - radius - 0.5);
    painter.fill(&Circle::new(center, radius + 1.5), cx.color(Token::Background));
    painter.fill(&Circle::new(center, radius), cx.color(presence.token()));
}
