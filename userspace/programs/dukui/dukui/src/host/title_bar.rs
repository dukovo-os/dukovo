// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window draws over its own frame: the content `.title_bar(..)`
//! puts in the title bar, and the rows below the bar that the frame goes on
//! under for `.extend_glass()` (sections 7.2 and 7.3 of the design).
//!
//! The content is a layer of the root stack ([`TITLE`]), as a surface's is,
//! so its commands go to the component whose view has the modifier. The
//! root (`palette/layer.rs`) lays it out: in the room the window server
//! leaves of a shared title bar, on the bar's lower edge, or in a strip
//! under a bar that is the window server's whole. It asks for the bar
//! once the content was laid out and is no higher than the bar, so what does
//! not fit, as at a large text size, shows whole in the strip.
//!
//! The room of the content that no control of it takes is the title bar
//! still ([`TitleWidget`]): a drag moves the window, a double click
//! maximizes it and the secondary button opens the window's menu.
//!
//! When tabs show below the bar where they should be in it, compare
//! [`WindowHost::tell_frame`]'s `fits` with what the platform says of the
//! frame (`FrameState`).

use std::rc::Rc;

use dukui_platform::{BarRoom, FrameAct, FrameState, Limits, OverFrame, Platform, PlatformError};

use super::{Common, WindowHost};
use crate::access;
use crate::element::{Element, ElementKind, Kind, Node};
use crate::holders::Holders;
use crate::layout::{Point, Size};
use crate::log;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Effect, Event, EventCx, Handled, LayoutCx, PaintCx,
    PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::window_mods::title_bar_at;

/// The root stack's child that is the title bar's content: after the app's
/// view, the dock and the notice.
pub(super) const TITLE: usize = 3;

/// How far, in logical pixels, a press moves before it drags the window.
const DRAG: f64 = 4.0;

/// The longest between the two presses of a double click, in microseconds.
const DOUBLE_CLICK: u64 = 500_000;

/// What the window server was last told of what the window draws over its
/// frame.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FrameTold {
    /// Whether the window asked for a part of the title bar.
    shares: bool,
    over: OverFrame,
}

impl WindowHost {
    /// What the window's frame leaves to it now: nothing where the window
    /// fills its screen, with no frame.
    pub(super) fn frame(&self) -> FrameState {
        if self.state.fullscreen { FrameState::default() } else { self.state.frame }
    }

    /// The room of the title bar that lies over the window's top rows, if
    /// it is shared.
    pub(super) fn shared_bar(&self) -> Option<BarRoom> {
        self.frame().bar.filter(|_| self.frame().shared)
    }

    /// How many points of the window's height the title bar has.
    pub(super) fn bar_rows(&self) -> u32 {
        self.shared_bar().map_or(0, |bar| bar.height)
    }

    /// The window's least and greatest size with the rows of a shared bar
    /// added, which are the window's own then.
    pub(super) fn limits_now(&self) -> Limits {
        let rows = self.bar_rows();
        let mut limits = self.sizes.limits(self.tree.env().text_size);
        for size in [&mut limits.min, &mut limits.max].into_iter().flatten() {
            size.height = size.height.saturating_add(rows);
        }
        limits
    }

    /// The title bar's content as `view`, the root stack up to it, has it,
    /// for the stack's [`TITLE`].
    pub(super) fn title_node(&self, view: &Node) -> Option<Rc<Node>> {
        let path = title_bar_at(view, self.tree.focus())?;
        let (holders, held) = Holders::along(self.root, view, &path);
        let content = Rc::clone(&held?.modifiers.title_bar.as_ref()?.0);
        let kind = Kind::Widget(Rc::new(TitleKind { holders }));
        Some(Element::<()>::new(kind, vec![Element::from_rc(content)], false).node)
    }

    /// Asks for the title bar while the window has content that fits in it,
    /// or gives it back, and says what the window draws over its frame,
    /// where that is other than it was last told. The window was laid out.
    pub(super) fn tell_frame<P: Platform>(&mut self, app: &mut Common<P>) {
        let frame = self.frame();
        let text_size = self.tree.env().text_size;
        let content = self
            .tree
            .place_of(&[TITLE, 0])
            .filter(|place| place.width() > 0.0 && place.height() > 0.0);
        let fits = |bar: BarRoom| {
            content.is_some_and(|content| content.height() * text_size <= f64::from(bar.height))
        };
        let shares = frame.bar.is_some_and(fits);
        if !self.state.fullscreen && shares != self.told_frame.shares {
            self.told_frame.shares = shares;
            or_lacks(app.platform.share_title_bar(self.id, shares));
        }
        let bar = f64::from(self.bar_rows()) / text_size;
        let glass = if frame.goes_on { self.tree.glass_below(bar) } else { 0.0 };
        self.tree.set_over_frame(bar + glass);
        let region = self.tree.place_of(&[TITLE]).filter(|_| frame.shared && content.is_some());
        let over = OverFrame {
            region: region.map(|region| super::surfaces::area_of(region, text_size)),
            rows: (glass * text_size).round() as u32,
        };
        if over != self.told_frame.over {
            self.told_frame.over = over;
            or_lacks(app.platform.set_over_frame(self.id, over));
        }
    }

    /// The window server said `frame` of the window's frame, which was
    /// other before: the window is laid out for it.
    pub(super) fn frame_changed<P: Platform>(&mut self, app: &mut Common<P>) {
        let limits = self.limits_now();
        if limits != Limits::default() {
            or_lacks(app.platform.set_limits(self.id, limits));
        }
        self.show_stack(app);
    }

    /// The person did `act` in the room of the title bar's content the
    /// widget with `serial` has.
    pub(super) fn act_on_frame<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        act: TitleAct,
    ) {
        let act = match act {
            TitleAct::Move => FrameAct::Move,
            TitleAct::ToggleMaximized => FrameAct::ToggleMaximized,
            TitleAct::Menu(at) => {
                let place = self.tree.path_of_serial(serial);
                let place = place.and_then(|path| self.tree.place_of(&path)).unwrap_or_default();
                let text_size = self.tree.env().text_size;
                let points = |side: f64| (side * text_size).round() as i32;
                FrameAct::Menu(points(place.left() + at.x), points(place.top() + at.y))
            }
        };
        or_lacks(app.platform.act_on_frame(self.id, act));
    }
}

/// Logs what the window server could not be told, unless it is one that
/// offers no such thing.
fn or_lacks(told: Result<(), PlatformError>) {
    match told {
        Ok(()) | Err(PlatformError::Lacks(_)) => {}
        Err(error) => log::info(format_args!("the window's frame could not be told: {error}")),
    }
}

/// What the person does with the window in the title bar's content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TitleAct {
    /// They drag it.
    Move,
    /// They double-clicked.
    ToggleMaximized,
    /// They pressed the secondary button here, from the widget's corner.
    Menu(Point),
}

/// The title bar's content.
struct TitleKind {
    /// Whose view the element with the modifier is in.
    holders: Holders,
}

impl ElementKind for TitleKind {
    fn name(&self) -> &'static str {
        "title bar"
    }

    fn holders(&self) -> Option<&Holders> {
        Some(&self.holders)
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TitleWidget::default())
    }
}

/// The room of the title bar the content has. What its controls leave of
/// the pointer's events moves the window.
#[derive(Default)]
struct TitleWidget {
    /// Where the primary button went down, until it moves the window.
    pressed: Option<Point>,
    /// When it last went down and where, for a double click.
    last: Option<(u64, Point)>,
}

/// Whether the pointer went from `from` to `to` further than a press that
/// stays does.
fn far(from: Point, to: Point) -> bool {
    (to.x - from.x).hypot(to.y - from.y) > DRAG
}

impl TitleWidget {
    /// The primary button went down at `at`, at `time`.
    fn press(&mut self, at: Point, time: u64) -> Option<TitleAct> {
        let double = self.last.take().is_some_and(|(before, there)| {
            time.saturating_sub(before) <= DOUBLE_CLICK && !far(there, at)
        });
        if double {
            self.pressed = None;
            return Some(TitleAct::ToggleMaximized);
        }
        self.last = Some((time, at));
        self.pressed = Some(at);
        None
    }

    /// The pointer is at `at`.
    fn drag(&mut self, at: Point) -> Option<TitleAct> {
        self.pressed.filter(|from| far(*from, at))?;
        (self.pressed, self.last) = (None, None);
        Some(TitleAct::Move)
    }
}

impl AnyWidget for TitleWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let content = cx.measure(0, room.loosen());
        cx.place(0, Point::new(0.0, 0.0), content);
        room.fit(content)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn region(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Pointer(pointer) = event else { return Handled::No };
        let act = match (pointer.phase(), pointer.button()) {
            (PointerPhase::Down, Some(PointerButton::Secondary)) => {
                Some(TitleAct::Menu(pointer.position()))
            }
            (PointerPhase::Down, None | Some(PointerButton::Primary)) => {
                self.press(pointer.position(), pointer.time())
            }
            (PointerPhase::Move, _) if self.pressed.is_some() => self.drag(pointer.position()),
            _ => {
                self.pressed = None;
                return Handled::No;
            }
        };
        if let Some(act) = act {
            cx.effects.push(Effect::Title(act));
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// Where the title bar's content goes in a window `width` logical pixels
/// across, and the room it is laid out in.
pub(super) struct Room {
    /// The room it has.
    pub(super) room: Constraints,
    /// How far from the window's start edge it starts.
    pub(super) start: f64,
    /// How high the bar is over the window's top rows: nothing where the
    /// content is a strip of the window's own.
    pub(super) bar: Option<f64>,
}

impl Room {
    /// The room in `bar`, a title bar shared with the window, for one
    /// that reads from the right or not, or in a strip as wide as the
    /// window, whose own height the content has.
    pub(super) fn of(bar: Option<BarRoom>, text_size: f64, width: f64, right: bool) -> Room {
        let Some(bar) = bar else {
            let room =
                Constraints { min: Size::new(width, 0.0), max: Size::new(width, f64::INFINITY) };
            return Room { room, start: 0.0, bar: None };
        };
        let logical = |points: u32| f64::from(points) / text_size;
        let across = (width - logical(bar.left) - logical(bar.right)).max(0.0);
        let room = Constraints::loose(Size::new(across, f64::INFINITY));
        let start = logical(if right { bar.right } else { bar.left });
        Room { room, start, bar: Some(logical(bar.height)) }
    }
}
