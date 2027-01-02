// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is never in a picture (ADR 1274).
//!
//! Every picture that leaves windowd is drawn from the pieces of a
//! [`Scene`], and one function says of each kind of [`Thing`] on a screen
//! what a picture has of it: [`has`]. It asks whom the picture is for
//! ([`For`]): what the person keeps for themselves shows more than what an
//! app shows to others. Neither shows what a program must not learn or
//! others must not see: a card that asks the person, an administrator's
//! window, one that its program calls private.
//!
//! A kind that is added is in no picture until it has its line there, and
//! neither is a new part of a scene until [`Scene::pictured`] names it: both
//! are written so that they do not compile before.
//!
//! What is left out is a plate in its place ([`LeaveOut`]). windowd looks at
//! no pixel of the thing for it: the glass of a frame over a window that is
//! left out shows the plate too. The trusted prompt, the lock screen and the
//! shield over a paused session are none of a scene's. They are drawn
//! elsewhere, and while they are in front windowd takes no picture at all
//! ([`crate::desktop`]).
//!
//! When something shows in a picture that must not, [`has`] is the place.
//! When something is a plate that should show, look at [`hides`] and at what
//! desktopd left out of its panel
//! ([`crate::shell_protocol::surfaces::left_out`]).

use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Element, Id, Kind};
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::desktop::Window;
use smithay::utils::{Logical, Physical, Point, Rectangle};
use window_frame::{Canvas, Colour, Rect, Shape, Theme, Zoom, draw};

use super::{Onto, Over, Piece, Scene, solid};
use crate::look::Dress;
use crate::picture::Picture;
use crate::windows::{Framed, Windows, elevated};

/// What a plate says, where it has the room.
const NOT_SHOWN: &str = "Not shown";

/// How much larger than on a title bar the icon on a plate is.
const PLATE_ICON: f64 = 3.0;

/// Whom a picture is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// The person, who has it in a file of theirs (ADR 1211).
    Person,
    /// The person too, of the one window whose own menu they took it from.
    PersonOfOne,
    /// Others: what an app captures it may show and send to anybody.
    Others,
    /// An AI client, by a picture that the person marks for it. It has no
    /// window either in which they are typing a password.
    Client,
}

/// Why a window is left out of pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hides {
    /// Its program is elevated: what an administrator works with is no
    /// program's of the person's to have.
    Elevated,
    /// Its program says that its contents are private, or the person hides
    /// them in previews, or either is so of a window it is a dialog of.
    Private,
    /// The person keeps it out of what apps record and share.
    Kept,
    /// It lies in a place of a window of the app that the picture is for,
    /// which shows it and has no right to read it (ADR 1476).
    InApp,
    /// The person was typing a password or a code in it as they were to mark
    /// a picture for an AI client.
    Secret,
}

/// A thing on a screen, as far as pictures tell one from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    /// A window with its frame and its popups, and why it is left out, if
    /// it is.
    Window(Option<Hides>),
    /// A card that asks the person.
    Card,
    /// A notification that windowd shows itself, or a box of a desktop's
    /// panel that has what notifications say.
    Banner,
    /// A box of a desktop's panel that desktopd says is in no picture.
    Marked,
    /// The keys of a keyboard on the screen, and whether what is typed with
    /// them is secret or may be.
    Keys { secret: bool },
    /// The bar of a picture of the screen and the small one of the last, both
    /// panels of the desktop's.
    ShotBar,
    /// A box that windowd shows for a moment: a menu, a level, the screens'
    /// numbers, the names of the AI clients that act, the place a window is
    /// to have.
    Box,
    /// What says to the person which app captures what: the sign, and the
    /// list with a row that stops each, where what the AI clients do is too.
    Sign,
    /// What the person drags, which may be of any window.
    Dragged,
    /// What helps the person to see: the pointer's rings, the box around
    /// what the screen reader reads.
    Aid,
    /// The screen that stands still while the person marks a picture, or
    /// the picture of how it was a moment ago: windows are in it that may
    /// not be.
    Still,
}

/// What a picture has of a thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Has {
    /// The thing, as it shows.
    Itself,
    /// A plate in its place.
    Plate,
    /// Nothing: what lies under it shows.
    Nothing,
}

/// What a picture for `whom` has of `thing`.
pub fn has(thing: Thing, whom: For) -> Has {
    match (thing, whom) {
        (Thing::Window(None), _) => Has::Itself,
        (Thing::Window(Some(Hides::Elevated)), _) => Has::Plate,
        // The person has its contents in front of them and asks for these.
        (Thing::Window(Some(Hides::Private)), For::PersonOfOne) => Has::Itself,
        (Thing::Window(Some(Hides::Private)), For::Person | For::Others | For::Client) => {
            Has::Plate
        }
        (Thing::Window(Some(Hides::Kept)), For::Others | For::Client) => Has::Plate,
        (Thing::Window(Some(Hides::InApp)), For::Others) => Has::Plate,
        (Thing::Window(Some(Hides::InApp)), For::Person | For::PersonOfOne | For::Client) => {
            Has::Itself
        }
        (Thing::Window(Some(Hides::Secret)), For::Client) => Has::Plate,
        (Thing::Window(Some(Hides::Secret)), For::Person | For::PersonOfOne | For::Others) => {
            Has::Itself
        }
        (Thing::Window(Some(Hides::Kept)), For::Person | For::PersonOfOne) => Has::Itself,
        (Thing::Card | Thing::Marked | Thing::Keys { secret: true }, _) => Has::Plate,
        (Thing::Keys { secret: false }, _) => Has::Itself,
        (Thing::Banner, For::Others | For::Client) => Has::Plate,
        (Thing::Banner, For::Person | For::PersonOfOne) => Has::Itself,
        (Thing::Box, _) => Has::Itself,
        (Thing::Sign, For::Person | For::PersonOfOne) => Has::Itself,
        // Another app is not to read there who shares what.
        (Thing::Sign, For::Others | For::Client) => Has::Nothing,
        (Thing::Dragged | Thing::Aid | Thing::Still | Thing::ShotBar, _) => Has::Nothing,
    }
}

/// Why `window` is left out of some pictures, if it is: for the reason that
/// leaves it out of the most.
pub fn hides(windows: &Windows, window: &Window) -> Option<Hides> {
    if elevated(window) {
        Some(Hides::Elevated)
    } else if windows.private(window) {
        Some(Hides::Private)
    } else if windows.kept_out(window) {
        Some(Hides::Kept)
    } else {
        (windows.with_secret.as_ref() == Some(window)).then_some(Hides::Secret)
    }
}

/// Whether a picture for `whom` leaves `window` out.
pub fn leaves(windows: &Windows, window: &Window, whom: For) -> bool {
    has(Thing::Window(hides(windows, window)), whom) != Has::Itself
}

/// Whether what the app `app` captures leaves `window` out.
pub fn leaves_for(windows: &Windows, window: &Window, app: &str) -> bool {
    let lies_in_it = windows.lies_in_app(window, app).then_some(Hides::InApp);
    leaves(windows, window, For::Others)
        || has(Thing::Window(lies_in_it), For::Others) != Has::Itself
}

/// Where the windows that a picture for `whom` leaves out show, but for
/// those that a window in front of them covers whole.
pub fn places(windows: &Windows, whom: For) -> Vec<Rectangle<i32, Logical>> {
    let mut front: Vec<Rectangle<i32, Logical>> = Vec::new();
    let mut places = Vec::new();
    for (framed, place) in windows.seen() {
        let covered = front.iter().any(|before| before.contains_rect(place));
        front.push(place);
        if !covered && leaves(windows, &framed.window, whom) {
            places.push(place);
        }
    }
    places
}

/// What shows in the place of a window that is left out.
#[derive(Debug)]
struct Plate {
    window: Window,
    /// The plate, from the frame's corner, and what it was drawn for: a
    /// shield or the icon of a window.
    picture: Picture,
    elevated: bool,
}

/// What stands in a picture for what it leaves out. It is kept from one
/// picture of a stream to the next, whose plates are the same then.
#[derive(Debug)]
pub struct LeaveOut {
    whom: For,
    /// The ID of the app that captures the picture, if one does.
    app: Option<String>,
    windows: Vec<Plate>,
    /// Whether what is typed is secret, or windowd cannot tell.
    secret: bool,
    /// What the boxes say.
    says: Picture,
}

impl LeaveOut {
    /// What a picture for `whom` of the desktop of `windows` leaves out,
    /// where what is typed is `secret` or not.
    pub fn new(windows: &Windows, whom: For, secret: bool) -> LeaveOut {
        LeaveOut::of(windows, (whom, None), secret)
    }

    /// The same of what the app `app` captures.
    pub fn for_app(windows: &Windows, app: &str, secret: bool) -> LeaveOut {
        LeaveOut::of(windows, (For::Others, Some(app.to_owned())), secret)
    }

    fn of(windows: &Windows, (whom, app): (For, Option<String>), secret: bool) -> LeaveOut {
        let zoom = windows.zooms().first().map_or(Zoom::ONE, |(_, zoom)| *zoom);
        let says = said(windows.dress(), zoom);
        let mut leaves = LeaveOut { whom, app, windows: Vec::new(), secret, says };
        leaves.renew(windows, secret);
        leaves
    }

    /// Has it be of the windows as they are, also of those that do not show
    /// in their own places: a view of the desktop's may show them.
    pub fn renew(&mut self, windows: &Windows, secret: bool) {
        self.secret = secret;
        let mut before = std::mem::take(&mut self.windows);
        let out = |framed: &&Framed| match &self.app {
            Some(app) => leaves_for(windows, &framed.window, app),
            None => leaves(windows, &framed.window, self.whom),
        };
        let plate = |framed: &Framed| {
            let (zoom, rect, elevated) =
                (framed.zoom(), framed.drawn().frame, framed.is_elevated());
            let same = |plate: &Plate| {
                plate.window == framed.window
                    && plate.picture.is_of(zoom, rect)
                    && plate.elevated == elevated
            };
            let kept = before.iter().position(same).map(|at| before.swap_remove(at));
            kept.unwrap_or_else(|| Plate {
                window: framed.window.clone(),
                picture: plate(windows.dress(), framed),
                elevated,
            })
        };
        self.windows = windows.by_use().into_iter().filter(out).map(plate).collect();
    }

    /// Whom the picture is for.
    pub fn whom(&self) -> For {
        self.whom
    }

    /// The plate that stands for `window`, from its frame's corner, if the
    /// window is left out.
    pub fn plate_of(&self, window: &Window) -> Option<&Picture> {
        self.windows.iter().find(|plate| plate.window == *window).map(|plate| &plate.picture)
    }

    /// Whether what is typed is secret, or may be.
    pub fn secret(&self) -> bool {
        self.secret
    }

    /// Adds to `pieces` the plate in the place `lies` of a frame, which the
    /// renderer knows by `id`.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn stands(
        &self,
        renderer: &mut PixmanRenderer,
        (theme, onto): (&Theme, Onto),
        (id, lies): (Id, Rectangle<i32, Physical>),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let size = self.says.size_on(onto.zoom);
        let spare = lies.size.to_point() - size.to_point();
        if spare.x >= 0 && spare.y >= 0 {
            let at = lies.loc + Point::from((spare.x / 2, spare.y / 2));
            pieces.push(Piece::Own(self.says.laid(renderer, at, onto.zoom)?));
        }
        let color = solid(ground(theme));
        let commit = CommitCounter::default();
        let plate = SolidColorRenderElement::new(id, lies, commit, color, Kind::Unspecified);
        pieces.push(Piece::Solid(plate));
        Ok(())
    }
}

/// The color of a plate.
fn ground(theme: &Theme) -> Colour {
    theme.consent.background.covering(u8::MAX)
}

/// The words of a plate, for a screen at `zoom`, from the corner of their
/// letters.
fn said(dress: &Dress, zoom: Zoom) -> Picture {
    let (theme, letters) = (dress.theme.zoomed(zoom), &*dress.letters);
    let face = theme.text.title_face();
    let rect = Rect::new(0, 0, letters.width(face, NOT_SHOWN), letters.rows(face));
    Picture::of(zoom, rect, |canvas| {
        canvas.clear();
        letters.write(canvas, (0, 0), face, NOT_SHOWN, theme.consent.text);
    })
}

/// A plain plate as large as the frame of `framed`: in its middle the icon a
/// window has on its title bar, or the shield of an elevated one, and under
/// it that the window is not shown, where there is room for that.
fn plate(dress: &Dress, framed: &Framed) -> Picture {
    let zoom = framed.zoom();
    let (theme, around) = (dress.theme.zoomed(zoom), framed.drawn().frame);
    let radius = if framed.drawn().shape == Shape::Normal { theme.radius } else { 0 };
    let large = dress.theme.zoomed(Zoom::nearest(zoom.number() * PLATE_ICON));
    let side = large.icon_side;
    let at = (around.x + (around.w - side) / 2, around.y + (around.h - side) / 2);
    Picture::of(zoom, around, |canvas| {
        canvas.round(around, [radius; 4], |_| theme.consent.control);
        let inside = around.grown(-theme.hairline);
        let within = (radius - theme.hairline).max(0);
        canvas.round(inside, [within; 4], |_| ground(&theme));
        if framed.is_elevated() {
            draw::shield(canvas, &large, at, true);
        } else {
            draw::icon(canvas, &large, at);
        }
        says_under(canvas, (dress, &theme), inside, at.1 + side + side / 4);
    })
}

/// Writes that a window is not shown in the middle of the row `top` of
/// `inside`, if it fits.
fn says_under(canvas: &mut Canvas<'_>, (dress, theme): (&Dress, &Theme), inside: Rect, top: i32) {
    let (letters, face) = (&*dress.letters, theme.text.title_face());
    let (wide, high) = (letters.width(face, NOT_SHOWN), letters.rows(face));
    if wide <= inside.w && top + high <= inside.bottom() {
        let left = inside.x + (inside.w - wide) / 2;
        letters.write(canvas, (left, top), face, NOT_SHOWN, theme.consent.text);
    }
}

impl<'a> Scene<'a> {
    /// The same scene for a picture that leaves out what `leaves` does.
    ///
    /// Each part of a scene is named here, with no `..`: one that is added
    /// does not compile until it is said what a picture has of it.
    #[must_use]
    pub fn pictured(self, leaves: &'a LeaveOut) -> Scene<'a> {
        let shows = |thing| has(thing, leaves.whom) != Has::Nothing;
        let Scene {
            // The windows, the panels, the boxes and what they offer ask `has`
            // where they are drawn, as the card and the banners do.
            windows,
            panels,
            wallpapers,
            offered,
            live,
            card,
            card_elsewhere,
            banners,
            // What windowd shows for a moment.
            over,
            over_is,
            over_on,
            help,
            preview,
            acting,
            signs,
            level,
            numbers,
            dragged,
            mark,
            locator,
            drag_edge,
            picturing,
            leaves: _,
        } = self;
        Scene {
            windows,
            panels,
            wallpapers,
            offered,
            live: live.filter(|_| has(Thing::Card, leaves.whom) == Has::Itself),
            card,
            card_elsewhere,
            banners,
            over,
            over_is,
            over_on,
            help,
            preview,
            acting,
            signs: if shows(Thing::Sign) { signs } else { &[] },
            level,
            numbers,
            dragged: dragged.filter(|_| shows(Thing::Dragged)),
            mark: mark.filter(|_| shows(Thing::Aid)),
            locator: locator.filter(|_| shows(Thing::Aid)),
            drag_edge: drag_edge.filter(|_| shows(Thing::Dragged)),
            picturing: picturing.filter(|_| shows(Thing::Still)),
            leaves: Some(leaves),
        }
    }

    /// Adds the box `over`, which is a `thing`, to `pieces`: itself, or what
    /// a picture has of it.
    pub(super) fn own(
        &self,
        renderer: &mut PixmanRenderer,
        (thing, over): (Thing, Over<'_>),
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let own = onto.own(renderer, over)?;
        let Some(leaves) = self.leaves else {
            pieces.push(own);
            return Ok(());
        };
        match has(thing, leaves.whom) {
            Has::Itself => pieces.push(own),
            Has::Nothing => {}
            Has::Plate => {
                let theme = self.windows.theme();
                let lies = onto.rect(over.picture.lies(over.at));
                leaves.stands(renderer, (theme, onto), (own.id().clone(), lies), pieces)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_has_a_card_a_secret_an_elevated_window_or_how_a_screen_was() {
        let never = [
            Thing::Window(Some(Hides::Elevated)),
            Thing::Card,
            Thing::Marked,
            Thing::Keys { secret: true },
            Thing::Dragged,
            Thing::Still,
        ];
        for whom in [For::Person, For::PersonOfOne, For::Others] {
            assert!(never.iter().all(|thing| has(*thing, whom) != Has::Itself), "{whom:?}");
        }
    }

    #[test]
    fn others_have_no_more_than_the_person() {
        let hides = [Hides::Elevated, Hides::Private, Hides::Kept, Hides::InApp];
        let hides = hides.map(Some).into_iter().chain([None]);
        let things =
            [Thing::Banner, Thing::Box, Thing::Sign, Thing::Aid, Thing::Keys { secret: false }];
        for thing in hides.map(Thing::Window).chain(things) {
            let (own, shared) = (has(thing, For::Person), has(thing, For::Others));
            assert!(shared == own || shared != Has::Itself, "{thing:?}");
        }
    }
}
