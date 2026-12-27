// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A popup on the window server: its `xdg_popup`, the positioner that
//! places it, and its grab.
//!
//! The app's [`Placement`] becomes an `xdg_positioner` that lets the
//! window server flip and slide the popup to keep it on the screen, and
//! that has it placed again when its parent moves. The window server says
//! where the popup went before it sizes it ([`Event::Placed`]), and
//! takes the popup's grab away when the person presses in another
//! program ([`Event::Dismissed`]). A grab names the press or key that
//! opened the popup: the last one the app's windows were sent, which the
//! window server refuses when it is not the latest.
//!
//! A popup's surface is larger than the popup by the room its shadow falls
//! in ([`Placement::around`]). Its window geometry leaves that room out, so
//! the window server places the popup itself, and so does its input region,
//! so a press on the shadow goes to what is behind. A popup with no grab
//! that takes no pointer has an empty input region, and the pointer goes
//! through all of it.

use wayland_client::protocol::wl_surface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface};

use super::Told;
use super::access::not_sent;
use super::present::Configures;
use super::window::{Shell, refused, signed};
use crate::{Area, Around, Edge, Event, Placement, PlatformError, Size, WindowId, WindowState};

/// The version of `xdg_wm_base` whose positioner is reactive and whose
/// popups can be placed again.
const REPOSITIONS: u32 = 3;

/// The positioner's anchor for `edge`.
fn anchor_of(edge: Edge) -> xdg_positioner::Anchor {
    use xdg_positioner::Anchor;
    match edge {
        Edge::Middle => Anchor::None,
        Edge::Top => Anchor::Top,
        Edge::Bottom => Anchor::Bottom,
        Edge::Left => Anchor::Left,
        Edge::Right => Anchor::Right,
        Edge::TopLeft => Anchor::TopLeft,
        Edge::BottomLeft => Anchor::BottomLeft,
        Edge::TopRight => Anchor::TopRight,
        Edge::BottomRight => Anchor::BottomRight,
    }
}

/// The positioner's gravity for `edge`.
fn gravity_of(edge: Edge) -> xdg_positioner::Gravity {
    use xdg_positioner::Gravity;
    match edge {
        Edge::Middle => Gravity::None,
        Edge::Top => Gravity::Top,
        Edge::Bottom => Gravity::Bottom,
        Edge::Left => Gravity::Left,
        Edge::Right => Gravity::Right,
        Edge::TopLeft => Gravity::TopLeft,
        Edge::BottomLeft => Gravity::BottomLeft,
        Edge::TopRight => Gravity::TopRight,
        Edge::BottomRight => Gravity::BottomRight,
    }
}

/// What the positioner lets the window server do to keep the popup on
/// the screen.
fn adjustment_of(placement: &Placement) -> xdg_positioner::ConstraintAdjustment {
    use xdg_positioner::ConstraintAdjustment as Adjust;
    let mut adjust = Adjust::None;
    if placement.flip {
        adjust |= Adjust::FlipX | Adjust::FlipY;
    }
    if placement.slide {
        adjust |= Adjust::SlideX | Adjust::SlideY;
    }
    adjust
}

/// How many points the popup of `placement` lies within its surface: from
/// the surface's left and its top.
fn inset(around: Around) -> (f64, f64) {
    (f64::from(around.left), f64::from(around.top))
}

impl Told {
    /// `at`, from the corner of the surface of `window`, from the corner of
    /// the window itself, which a popup's shadow is around.
    pub(super) fn within(&self, window: Option<WindowId>, at: (f64, f64)) -> (f64, f64) {
        let window = window.and_then(|window| self.windows.get(&window));
        let (left, top) = window.map_or_default(|window| inset(window.around));
        (at.0 - left, at.1 - top)
    }

    /// Tells the window server which part of the popup's `surface`, whose
    /// xdg surface is `role`, is the popup that `placement` places, and
    /// where it `takes` the pointer. It holds from the next commit.
    fn bound(
        &self,
        (surface, role): (&wl_surface::WlSurface, &xdg_surface::XdgSurface),
        placement: &Placement,
        takes: bool,
        handle: &QueueHandle<Told>,
    ) {
        let (left, top) = (signed(placement.around.left), signed(placement.around.top));
        let width = signed(placement.size.width.max(1));
        let height = signed(placement.size.height.max(1));
        role.set_window_geometry(left, top, width, height);
        if let Some(compositor) = &self.compositor {
            let region = compositor.create_region(handle, ());
            if takes {
                region.add(left, top, width, height);
            }
            surface.set_input_region(Some(&region));
            region.destroy();
        }
    }

    /// A positioner that says `placement`.
    fn positioner(
        &self,
        placement: &Placement,
        handle: &QueueHandle<Told>,
    ) -> Result<xdg_positioner::XdgPositioner, PlatformError> {
        let shell = self.shell.as_ref().ok_or(PlatformError::Lacks("xdg_wm_base"))?;
        let positioner = shell.create_positioner(handle, ());
        // The protocol refuses a popup of no size.
        let Size { width, height } = placement.size;
        positioner.set_size(signed(width.max(1)), signed(height.max(1)));
        let Area { x, y, width, height } = placement.anchor;
        positioner.set_anchor_rect(x, y, signed(width), signed(height));
        positioner.set_anchor(anchor_of(placement.anchor_edge));
        positioner.set_gravity(gravity_of(placement.gravity));
        positioner.set_constraint_adjustment(adjustment_of(placement));
        positioner.set_offset(placement.offset.0, placement.offset.1);
        if shell.version() >= REPOSITIONS {
            positioner.set_reactive();
        }
        Ok(positioner)
    }

    /// The popup `id` of the surface `surface`, whose xdg surface is
    /// `role`, placed against the window `parent` as `placement` says,
    /// with the pointer and keyboard if it `grab`s, and with no input
    /// region if it neither grabs nor takes the `pointer`.
    #[expect(clippy::too_many_arguments, reason = "a popup is made of each of them")]
    pub(super) fn popup_of(
        &self,
        id: WindowId,
        surface: &wl_surface::WlSurface,
        role: &xdg_surface::XdgSurface,
        parent: WindowId,
        placement: &Placement,
        (grab, pointer): (bool, bool),
        handle: &QueueHandle<Told>,
    ) -> Result<xdg_popup::XdgPopup, PlatformError> {
        let parent = self.windows.get(&parent).ok_or(PlatformError::NoWindow(parent))?;
        if grab && matches!(parent.shell, Shell::Popup { grab: false, .. }) {
            return Err(refused("a popup that grabs is placed against one that does not"));
        }
        let positioner = self.positioner(placement, handle)?;
        let xdg_parent = match &parent.role {
            Configures::Xdg(role) => Some(role),
            Configures::Panel(_) => None,
        };
        let popup = role.get_popup(xdg_parent, &positioner, handle, id);
        positioner.destroy();
        if let Some(panel) = parent.panel() {
            panel.get_popup(&popup.id()).map_err(not_sent)?;
        }
        if grab
            && let (Some(seat), Some(serial)) = (self.seat.as_ref(), self.pressed)
        {
            popup.grab(seat, serial);
        }
        self.bound((surface, role), placement, grab || pointer, handle);
        Ok(popup)
    }

    /// Places the popup `id` again, as `placement` says.
    pub(super) fn replace(
        &mut self,
        id: WindowId,
        placement: &Placement,
        handle: &QueueHandle<Told>,
    ) -> Result<(), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        let (Shell::Popup { popup, takes, .. }, Configures::Xdg(role)) =
            (&window.shell, &window.role)
        else {
            return Err(refused("only a popup is placed"));
        };
        if popup.version() < REPOSITIONS {
            return Err(PlatformError::Lacks("a popup's new place"));
        }
        let (popup, takes) = (popup.clone(), *takes);
        // The render thread commits nothing while these are said.
        let turn = window.turn.clone();
        let turn = turn.take();
        self.bound((&window.surface, role), placement, takes, handle);
        drop(turn);
        let positioner = self.positioner(placement, handle)?;
        self.repositions = self.repositions.wrapping_add(1);
        popup.reposition(&positioner, self.repositions);
        positioner.destroy();
        if let Some(window) = self.windows.get_mut(&id) {
            window.around = placement.around;
        }
        Ok(())
    }
}

impl Dispatch<xdg_popup::XdgPopup, WindowId> for Told {
    fn event(
        told: &mut Told,
        _popup: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        window: &WindowId,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            xdg_popup::Event::Configure { x, y, width, height } => {
                let Some(shown) = told.windows.get_mut(window) else { return };
                let width = u32::try_from(width).unwrap_or(0).max(1);
                let height = u32::try_from(height).unwrap_or(0).max(1);
                shown.wish = (Some(Size { width, height }), WindowState::default());
                let rect = Area { x, y, width, height };
                shown.place = Some(rect);
                told.events.push_back(Event::Placed { window: *window, rect });
            }
            xdg_popup::Event::PopupDone => {
                told.events.push_back(Event::Dismissed { window: *window });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_edge_is_the_positioner_s_anchor_and_gravity_of_its_name() {
        use xdg_positioner::{Anchor, Gravity};
        assert_eq!(anchor_of(Edge::Middle), Anchor::None);
        assert_eq!(anchor_of(Edge::BottomLeft), Anchor::BottomLeft);
        assert_eq!(gravity_of(Edge::BottomRight), Gravity::BottomRight);
        assert_eq!(gravity_of(Edge::Top), Gravity::Top);
    }

    #[test]
    fn a_popup_is_told_of_the_pointer_from_its_own_corner() {
        assert_eq!(inset(Around { left: 44, top: 28, right: 44, bottom: 56 }), (44.0, 28.0));
        assert_eq!(inset(Around::default()), (0.0, 0.0));
    }

    #[test]
    fn a_placement_lets_the_window_server_flip_and_slide_as_it_says() {
        use xdg_positioner::ConstraintAdjustment as Adjust;
        let both = Placement { flip: true, slide: true, ..Placement::default() };
        assert_eq!(
            adjustment_of(&both),
            Adjust::FlipX | Adjust::FlipY | Adjust::SlideX | Adjust::SlideY
        );
        assert_eq!(adjustment_of(&Placement::default()), Adjust::None);
    }
}
