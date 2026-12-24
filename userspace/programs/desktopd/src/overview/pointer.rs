// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer does in the overview: which thing it is on, what a press
//! does, and the drags of a window to a desktop and of a desktop along the
//! row.

use dukui::layout::{Point, Rect, Size};
use dukui::prelude::DateTime;
use dukui::shell::ShellRequest;

use super::{Choice, Contents, DOUBLE_PRESS, Overview, place};

/// How large the button is that closes a window or a desktop.
pub const WINDOW_DOT: f64 = 20.0;
pub const DESKTOP_DOT: f64 = 18.0;

/// How far the pointer goes with its button down before it drags, in
/// lengths.
const DRAG_AFTER: f64 = 8.0;

/// A place of the pointer in the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    /// Where the person sees it, as the windows lie.
    pub screen: Point,
    /// The same as the row is laid out, from the left: mirrored in a
    /// language read from the right.
    pub row: Point,
}

impl At {
    /// A place where both are one, as in a language read from the left.
    #[must_use]
    pub fn plain(x: f64, y: f64) -> At {
        At { screen: Point::new(x, y), row: Point::new(x, y) }
    }
}

/// A button of the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// The primary one, or a finger.
    Primary,
    /// The secondary one.
    Secondary,
    /// The middle one.
    Middle,
}

/// What lies at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    /// A window.
    Window(u64),
    /// The button that closes a window.
    Shut(u64),
    /// The tile of the desktop at a place.
    Desktop(usize),
    /// Its name.
    Name(usize),
    /// The button that closes it.
    Cross(usize),
    /// The plate that makes one more.
    New,
    /// Nothing.
    Ground,
}

/// A button that is down.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    thing: Thing,
    /// The number of the desktop that `thing` is of, if it is of one.
    desktop: Option<u32>,
    button: Button,
    from: At,
    at: At,
    dragged: bool,
}

/// What the pointer is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Pointer {
    held: Option<Held>,
    /// The desktop it is over, whose close button shows.
    over: Option<usize>,
    /// Where it lay as the overview came: it chooses only once it moved.
    rest: Option<Point>,
    moved: bool,
    /// The last press on a name, for a second one to type it.
    name_pressed: Option<(u32, DateTime)>,
}

impl Pointer {
    /// The dragged window and where the pointer is.
    pub(super) fn dragged_window(&self) -> Option<(u64, Point)> {
        match self.held {
            Some(Held { thing: Thing::Window(id), dragged: true, at, .. }) => Some((id, at.screen)),
            _ => None,
        }
    }

    /// Lets go of what is not there any more. A held desktop may have another
    /// place in the row.
    pub(super) fn keep(&mut self, contents: &Contents) {
        self.held = self.held.take().and_then(|mut held| {
            if let Some(number) = held.desktop {
                let now = contents.desktops.iter().position(|d| d.number == number)?;
                held.thing = match held.thing {
                    Thing::Desktop(_) => Thing::Desktop(now),
                    Thing::Name(_) => Thing::Name(now),
                    Thing::Cross(_) => Thing::Cross(now),
                    other => other,
                };
            }
            let gone = match held.thing {
                Thing::Window(id) | Thing::Shut(id) => !contents.windows.iter().any(|e| e.id == id),
                _ => false,
            };
            (!gone).then_some(held)
        });
        self.over = self.over.filter(|&at| at < contents.desktops.len());
    }
}

/// The button at the corner of the window at `window` that closes it.
#[must_use]
pub fn shut(window: Rect) -> Rect {
    let corner = Point::new(window.right() - WINDOW_DOT / 2.0, window.top() - WINDOW_DOT / 2.0);
    Rect::new(corner, Size::new(WINDOW_DOT, WINDOW_DOT))
}

/// The button over the end of `tile` that closes its desktop: beside the
/// picture, which covers whatever lies on it.
#[must_use]
pub fn cross(tile: Rect) -> Rect {
    let corner = Point::new(tile.right() - DESKTOP_DOT, tile.top() - DESKTOP_DOT);
    Rect::new(corner, Size::new(DESKTOP_DOT, DESKTOP_DOT))
}

impl Overview {
    /// The window whose close button shows: the chosen one.
    #[must_use]
    pub fn shut_shown(&self) -> Option<(u64, Rect)> {
        let Choice::Window(id) = self.choice else { return None };
        if self.pointer.dragged_window().is_some() {
            return None;
        }
        self.windows().find(|(entry, _)| entry.id == id).map(|(_, place)| (id, shut(place)))
    }

    /// The desktop whose close button shows: the one under the pointer,
    /// while there is another to take its windows.
    #[must_use]
    pub fn cross_shown(&self) -> Option<usize> {
        let several = self.contents.desktops.len() > 1;
        self.pointer.over.filter(|_| several && !self.pointer.held.is_some_and(|h| h.dragged))
    }

    /// The desktop that is dragged along the row, and how far its tile is
    /// from its place.
    #[must_use]
    pub fn dragged_desktop(&self) -> Option<(usize, f64)> {
        match self.pointer.held {
            Some(Held { thing: Thing::Desktop(of), dragged: true, from, at, .. }) => {
                Some((of, at.row.x - from.row.x))
            }
            _ => None,
        }
    }

    /// What lies at `at`.
    #[must_use]
    pub fn hit(&self, at: At) -> Thing {
        if let Some((id, dot)) = self.shut_shown()
            && dot.contains(at.screen)
        {
            return Thing::Shut(id);
        }
        if let Some((entry, _)) = self.windows().find(|(_, place)| place.contains(at.screen)) {
            return Thing::Window(entry.id);
        }
        if let Some(cross_of) = self.cross_shown()
            && self.row.tile(cross_of).is_some_and(|tile| cross(tile).contains(at.row))
        {
            return Thing::Cross(cross_of);
        }
        let holds = |rect: Option<Rect>| rect.is_some_and(|rect| rect.contains(at.row));
        let desktops = self.contents.desktops.len();
        for at_place in 0..self.tiles() {
            let tile = holds(self.row.tile(at_place));
            let name = holds(self.row.name(at_place));
            match (at_place < desktops, tile, name) {
                (true, true, _) => return Thing::Desktop(at_place),
                (true, _, true) => return Thing::Name(at_place),
                (false, true, _) | (false, _, true) => return Thing::New,
                _ => {}
            }
        }
        Thing::Ground
    }

    pub(super) fn down(&mut self, at: At, button: Button) -> Vec<ShellRequest> {
        let thing = self.hit(at);
        if button == Button::Secondary {
            // The toolkit opens a desktop's menu; a window's is the window
            // server's.
            return match thing {
                Thing::Window(id) | Thing::Shut(id) => {
                    let point = Rect::new(at.screen, Size::new(0.0, 0.0));
                    let (x, y, ..) = self.area.target(point, self.text);
                    vec![ShellRequest::OpenMenu(id, self.screen(), (x, y))]
                }
                _ => Vec::new(),
            };
        }
        let desktop = match thing {
            Thing::Desktop(of) | Thing::Name(of) | Thing::Cross(of) => {
                self.contents.desktops.get(of).map(|desktop| desktop.number)
            }
            _ => None,
        };
        self.pointer.held = Some(Held { thing, desktop, button, from: at, at, dragged: false });
        Vec::new()
    }

    pub(super) fn moved(&mut self, at: At) -> Vec<ShellRequest> {
        let Some(held) = &mut self.pointer.held else {
            self.hover(at);
            return Vec::new();
        };
        held.at = at;
        let way = at.screen - held.from.screen;
        let draggable = matches!(held.thing, Thing::Window(_) | Thing::Desktop(_));
        held.dragged |=
            draggable && held.button == Button::Primary && way.x.hypot(way.y) > DRAG_AFTER;
        if self.pointer.dragged_window().is_some() { self.commit() } else { Vec::new() }
    }

    fn hover(&mut self, at: At) {
        let rest = *self.pointer.rest.get_or_insert(at.screen);
        self.pointer.moved |= rest != at.screen;
        let thing = self.hit(at);
        self.pointer.over = match thing {
            Thing::Desktop(at) | Thing::Name(at) | Thing::Cross(at) => Some(at),
            _ => None,
        };
        if let Thing::Window(id) = thing
            && self.pointer.moved
            && self.naming.is_none()
        {
            self.choose(Choice::Window(id));
        }
    }

    pub(super) fn up(&mut self, at: At, now: DateTime) -> Vec<ShellRequest> {
        let Some(held) = self.pointer.held.take() else { return Vec::new() };
        if held.dragged {
            return self.dropped(held.thing, at);
        }
        if self.hit(at) != held.thing {
            return Vec::new();
        }
        self.press(held.thing, held.button, now)
    }

    pub(super) fn canceled(&mut self) -> Vec<ShellRequest> {
        let was_window = self.pointer.dragged_window().is_some();
        self.pointer.held = None;
        self.pointer.over = None;
        if was_window { self.commit() } else { Vec::new() }
    }

    /// `thing` was let go at `at` after a drag.
    fn dropped(&mut self, thing: Thing, at: At) -> Vec<ShellRequest> {
        match thing {
            Thing::Window(id) => {
                let desktops = self.contents.desktops.len();
                let mut requests = match self.hit_row(at) {
                    Thing::Desktop(to) | Thing::Name(to) if to != self.contents.shown => {
                        vec![ShellRequest::MoveTo(id, self.screen(), place(to))]
                    }
                    Thing::New => {
                        let mut requests = self.add();
                        requests.push(ShellRequest::MoveTo(id, self.screen(), place(desktops)));
                        requests
                    }
                    _ => Vec::new(),
                };
                // Back to its place until the window server says it moved.
                requests.extend(self.commit());
                requests
            }
            Thing::Desktop(from) => {
                let to = self.row.nearest(at.row.x, self.contents.desktops.len());
                self.move_desktop(from, to)
            }
            _ => Vec::new(),
        }
    }

    /// What of the row lies at `at`, whatever window lies over it.
    fn hit_row(&self, at: At) -> Thing {
        let desktops = self.contents.desktops.len();
        let under = |place_at: &usize| {
            let holds = |rect: Option<Rect>| rect.is_some_and(|rect| rect.contains(at.row));
            holds(self.row.tile(*place_at)) || holds(self.row.name(*place_at))
        };
        match (0..self.tiles()).find(under) {
            Some(to) if to < desktops => Thing::Desktop(to),
            Some(_) => Thing::New,
            None => Thing::Ground,
        }
    }

    pub(super) fn press(
        &mut self,
        thing: Thing,
        button: Button,
        now: DateTime,
    ) -> Vec<ShellRequest> {
        if button == Button::Middle {
            return match thing {
                Thing::Window(id) | Thing::Shut(id) => self.close_window(id),
                _ => Vec::new(),
            };
        }
        match thing {
            Thing::Window(id) => self.show(id),
            Thing::Shut(id) => self.close_window(id),
            Thing::Desktop(at) => self.go(at),
            Thing::Name(at) => {
                self.press_name(at, now);
                Vec::new()
            }
            Thing::Cross(at) => self.close_desktop(at),
            Thing::New => self.add(),
            Thing::Ground if self.naming.take().is_some() => Vec::new(),
            Thing::Ground => self.leave(),
        }
    }

    /// One press on a name chooses its desktop, and a second one types it.
    fn press_name(&mut self, at: usize, now: DateTime) {
        let Some(number) = self.contents.desktops.get(at).map(|d| d.number) else { return };
        let again = self
            .pointer
            .name_pressed
            .is_some_and(|(last, then)| last == number && now.since(then) <= DOUBLE_PRESS);
        if again {
            self.pointer.name_pressed = None;
            self.name(at);
        } else {
            self.pointer.name_pressed = Some((number, now));
            self.choose(Choice::Desktop(at));
        }
    }
}
