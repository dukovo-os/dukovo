// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Popups and dialogs on the platform with no screen, as windowd has
//! them.
//!
//! A popup is placed by the rule of [`crate::placement`] against the
//! screen a test sets, and told where it went ([`Event::Placed`]) before
//! the configure that sizes it, as xdg-shell tells it. A popup that grabs
//! has the keyboard until it closes. A press in another program takes the
//! grab of every popup that grabs, the last opened first, as windowd's
//! popup grab does; a press in the app's own windows takes nothing, so the
//! app dismisses its popups on such a press itself. The roles windowd
//! would refuse with a protocol error are refused here as an error, so a
//! test finds the app's mistake.

use super::panels::area_of;
use super::{Headless, refused};
use crate::{Area, Event, Placement, PlatformError, Role, WindowId, WindowState};

/// The screen a test has unless it sets another: large enough that a
/// popup of a window of a test's usual size is placed as asked.
pub(super) const SCREEN: Area = Area { x: 0, y: 0, width: 3840, height: 2160 };

impl Headless {
    /// Has the screen be `area`, in points, with the app's toplevels at
    /// its origin: a popup that would cross its edge is flipped or slid
    /// as windowd would. Popups open already keep their place.
    pub fn set_screen(&mut self, area: Area) {
        self.screen_area = area;
    }

    /// Has a popup open be moved when asked, or refused as a window
    /// server older than `xdg_wm_base` version 3 refuses it.
    pub fn set_moves_popups(&mut self, moves: bool) {
        self.moves_popups = moves;
    }

    /// Where the popup `window` is against its parent, or the panel among
    /// the screens, once placed.
    pub fn place(&self, window: WindowId) -> Option<Area> {
        self.windows.get(&window)?.place
    }

    /// What kind of window `window` is, if it is open.
    pub fn role(&self, window: WindowId) -> Option<Role> {
        Some(self.windows.get(&window)?.role)
    }

    /// The person presses in another program: every popup that grabs is
    /// dismissed, the last opened first. Returns how many were.
    pub fn press_elsewhere(&mut self) -> usize {
        let grabbing: Vec<WindowId> = self
            .windows
            .iter()
            .rev()
            .filter(|(_, screenless)| matches!(screenless.role, Role::Popup { grab: true, .. }))
            .map(|(window, _)| *window)
            .collect();
        if let Some(popup) = self.active.take_if(|active| grabbing.contains(active)) {
            self.events.push_back(Event::Focus { window: popup, focused: false });
        }
        for window in &grabbing {
            self.events.push_back(Event::Dismissed { window: *window });
        }
        grabbing.len()
    }

    /// The popup `window` takes the keyboard with its grab.
    pub(super) fn grab_keyboard(&mut self, window: WindowId) {
        if let Some(before) = self.active.replace(window) {
            self.events.push_back(Event::Focus { window: before, focused: false });
        }
        self.events.push_back(Event::Focus { window, focused: true });
    }

    /// The window `window` closes: the keyboard a popup had goes back to
    /// the window it was opened from, which is told.
    pub(super) fn return_keyboard(&mut self, window: WindowId) {
        let Some(Role::Popup { parent, .. }) = self.role(window) else { return };
        if self.active.take_if(|active| *active == window).is_some()
            && self.windows.contains_key(&parent)
        {
            self.active = Some(parent);
            self.events.push_back(Event::Focus { window: parent, focused: true });
        }
    }

    /// Refuses a role windowd refuses: a parent that is not open, a
    /// dialog of a popup, and a popup that grabs over one that does not.
    pub(super) fn check_role(&self, role: Role) -> Result<(), PlatformError> {
        let (parent, dialog, grab) = match role {
            Role::Toplevel => return Ok(()),
            Role::Panel(panel) => return self.check_panel(&panel),
            Role::Popup { parent, grab, .. } => (parent, false, grab),
            Role::Dialog { parent, .. } => (parent, true, false),
        };
        let parent = self.windows.get(&parent).ok_or(PlatformError::NoWindow(parent))?;
        match parent.role {
            Role::Popup { .. } | Role::Panel(_) if dialog => {
                Err(refused("a dialog's parent is no window of its own"))
            }
            Role::Popup { grab: false, .. } if grab => {
                Err(refused("a popup that grabs is placed against one that does not"))
            }
            _ => Ok(()),
        }
    }

    /// Places the popup `window` as `placement` says, and tells the app
    /// where it went and, when its size changed, the size.
    pub(super) fn place_popup(&mut self, window: WindowId, placement: &Placement) {
        let (origin, on) = self.origin(window);
        let screen = Area {
            x: clamped(i64::from(on.x) - origin.0),
            y: clamped(i64::from(on.y) - origin.1),
            ..on
        };
        let rect = placement.place(screen);
        let Some(screenless) = self.windows.get_mut(&window) else { return };
        let before = screenless.place.replace(rect);
        self.events.push_back(Event::Placed { window, rect });
        let size = crate::Size { width: rect.width, height: rect.height };
        if before.is_none_or(|before| (before.width, before.height) != (size.width, size.height)) {
            self.events.push_back(Event::Configure {
                window,
                size: Some(size),
                state: WindowState::default(),
                scale: self.scale,
                serial: None,
            });
        }
    }

    /// Where the corner of the parent of `window` is, in points, and the
    /// area of the screen it is on: a toplevel's is the screen's origin, a
    /// panel's is its place, and a popup's is its own parent's and its place
    /// added.
    fn origin(&self, window: WindowId) -> ((i64, i64), Area) {
        let mut origin = (0, 0);
        let mut at = self.windows.get(&window);
        // A chain of popups ends at a toplevel or a panel, and is no longer
        // than the windows there are.
        for _ in 0..self.windows.len() {
            let parent = match at.map(|screenless| screenless.role) {
                Some(Role::Popup { parent, .. }) => parent,
                Some(Role::Panel(panel)) => {
                    let on = self.screen_of(panel.screen).map(area_of);
                    return (origin, on.unwrap_or(self.screen_area));
                }
                _ => break,
            };
            at = self.windows.get(&parent);
            if let Some(place) = at.and_then(|parent| parent.place) {
                origin = (origin.0 + i64::from(place.x), origin.1 + i64::from(place.y));
            }
        }
        (origin, self.screen_area)
    }
}

/// A coordinate as the protocol's signed integer.
fn clamped(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Claim, Edge, Platform, Size, WindowOptions};

    fn toplevel(platform: &mut Headless) -> WindowId {
        let size = Size { width: 400, height: 300 };
        let window = platform.open(&WindowOptions { size, ..WindowOptions::default() }).unwrap();
        platform.events();
        window
    }

    fn menu(parent: WindowId, y: i32, grab: bool) -> WindowOptions {
        let placement = Placement {
            anchor: Area { x: 10, y, width: 80, height: 20 },
            size: Size { width: 120, height: 200 },
            anchor_edge: Edge::BottomLeft,
            gravity: Edge::BottomRight,
            flip: true,
            slide: true,
            ..Placement::default()
        };
        let role = Role::Popup { parent, placement, grab, pointer: grab };
        WindowOptions { role, ..WindowOptions::default() }
    }

    #[test]
    fn a_popup_that_grabs_has_the_keyboard_until_it_closes_and_its_parent_hears_of_it() {
        let focus = |window, focused| Event::Focus { window, focused };
        let keyboard = |platform: &mut Headless| {
            let told = platform.events().into_iter();
            told.filter(|event| matches!(event, Event::Focus { .. })).collect::<Vec<_>>()
        };
        let mut platform = Headless::default();
        let parent = toplevel(&mut platform);
        platform.activate(parent, Claim::Person).unwrap();
        platform.events();
        let popup = platform.open(&menu(parent, 30, true)).unwrap();
        assert_eq!(keyboard(&mut platform), [focus(parent, false), focus(popup, true)]);
        platform.close(popup);
        assert_eq!(keyboard(&mut platform), [focus(parent, true)]);

        let popup = platform.open(&menu(parent, 30, true)).unwrap();
        platform.events();
        platform.press_elsewhere();
        platform.close(popup);
        assert_eq!(keyboard(&mut platform), [focus(popup, false)], "it went to another program");

        platform.open(&menu(parent, 30, false)).unwrap();
        assert_eq!(keyboard(&mut platform), [], "a popup that does not grab takes none");
    }

    #[test]
    fn a_popup_is_told_its_place_and_then_its_size() {
        let mut platform = Headless::default();
        let parent = toplevel(&mut platform);
        let popup = platform.open(&menu(parent, 30, true)).unwrap();
        let rect = Area { x: 10, y: 50, width: 120, height: 200 };
        let size = Some(Size { width: 120, height: 200 });
        assert_eq!(
            platform.events(),
            [
                Event::Placed { window: popup, rect },
                Event::Configure {
                    window: popup,
                    size,
                    state: WindowState::default(),
                    scale: 1.0,
                    serial: None
                },
                Event::Focus { window: popup, focused: true },
            ]
        );
        assert_eq!(platform.place(popup), Some(rect));
    }

    #[test]
    fn a_popup_at_the_screen_s_edge_flips_and_a_moved_one_is_placed_again() {
        let mut platform = Headless::default();
        platform.set_screen(Area { x: 0, y: 0, width: 800, height: 300 });
        let parent = toplevel(&mut platform);
        let popup = platform.open(&menu(parent, 200, true)).unwrap();
        platform.events();
        assert_eq!(platform.place(popup), Some(Area { x: 10, y: 0, width: 120, height: 200 }));
        let mut placement =
            Placement { size: Size { width: 120, height: 60 }, ..Placement::default() };
        placement.anchor = Area { x: 10, y: 30, width: 80, height: 20 };
        placement.anchor_edge = Edge::BottomLeft;
        placement.gravity = Edge::BottomRight;
        platform.reposition(popup, &placement).unwrap();
        let events = platform.events();
        let rect = Area { x: 10, y: 50, width: 120, height: 60 };
        assert_eq!(events[0], Event::Placed { window: popup, rect });
        assert!(matches!(events[1], Event::Configure { size: Some(Size { height: 60, .. }), .. }));
    }

    #[test]
    fn a_submenu_is_kept_on_the_screen_by_where_its_menu_is() {
        let mut platform = Headless::default();
        platform.set_screen(Area { x: 0, y: 0, width: 800, height: 600 });
        let parent = toplevel(&mut platform);
        let menu_popup = platform.open(&menu(parent, 300, true)).unwrap();
        // Below the menu's last item, 300 + 20 + 180 + 20 down the screen.
        let sub = platform.open(&menu(menu_popup, 180, true)).unwrap();
        platform.events();
        let place = platform.place(sub).unwrap();
        assert_eq!(place.y, 180 - 200, "flipped above its anchor in the menu");
    }

    #[test]
    fn a_press_elsewhere_dismisses_the_popups_that_grab_the_last_first() {
        let mut platform = Headless::default();
        let parent = toplevel(&mut platform);
        let menu_popup = platform.open(&menu(parent, 30, true)).unwrap();
        let sub = platform.open(&menu(menu_popup, 40, true)).unwrap();
        let tooltip = platform.open(&menu(parent, 60, false)).unwrap();
        platform.events();
        assert_eq!(platform.press_elsewhere(), 2);
        assert_eq!(
            platform.events(),
            [
                Event::Focus { window: sub, focused: false },
                Event::Dismissed { window: sub },
                Event::Dismissed { window: menu_popup },
            ]
        );
        assert_eq!(platform.role(tooltip), Some(menu(parent, 60, false).role));
    }

    #[test]
    fn roles_windowd_refuses_are_refused() {
        let mut platform = Headless::default();
        let parent = toplevel(&mut platform);
        let tooltip = platform.open(&menu(parent, 30, false)).unwrap();
        assert!(platform.open(&menu(tooltip, 0, true)).is_err());
        let dialog = |parent| WindowOptions {
            role: Role::Dialog { parent, modal: true },
            ..WindowOptions::default()
        };
        assert!(platform.open(&dialog(tooltip)).is_err());
        assert!(platform.open(&dialog(WindowId(99))).is_err());
        assert!(platform.open(&dialog(parent)).is_ok());
        assert!(platform.reposition(parent, &Placement::default()).is_err());
    }
}
