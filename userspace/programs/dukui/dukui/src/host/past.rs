// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that shows how it was after a step of its recording, and does
//! nothing else (section 24.4 of the design). The inspector's line of time
//! has it started beside the app it is a copy of (`host/beside.rs`).
//!
//! The recording was played up to the step, and the runtime stands still
//! there ([`Runtime::stand_still`]): no command reaches the app's code, no
//! time passes for it, and its files, its notifications and what it offers
//! AI clients are the app's own that still runs. Its windows open as the
//! recording left them, behind the one the person works in, each under a bar
//! that says what it shows. They can be scrolled and looked at with the
//! inspector; a press in them does nothing.
//!
//! [`Runtime::stand_still`]: crate::runtime::Runtime::stand_still

use std::rc::Rc;

use dukui_platform::{Claim, Event, Key, Named, Platform, PlatformError, PointerKind};
use dukui_render::geometry::Rect;
use dukui_text::{TextStyle, Weight};
use dukui_tokens::Token;

use super::playing::Rehearsed;
use super::{AppHost, Common, WindowHost};
use crate::access::{self, Role};
use crate::controls::look::from_start;
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::ids::InstanceId;
use crate::layout::{Arrangement, Point, Size, Space, arrange};
use crate::recording::Played;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event as WidgetEvent, EventCx, Handled, LayoutCx,
    PaintCx, UpdateCx,
};
use crate::{Text, inspector, text};

/// What an app that is one of its own past shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PastShown {
    /// The step it stands after, of how many the recording has.
    pub(super) step: usize,
    pub(super) steps: usize,
    /// The time of day when that step ran, in milliseconds.
    at: i64,
}

impl PastShown {
    /// The title of a window that is titled `title`.
    pub(super) fn title(&self, title: &str) -> Text {
        Text::message("dukui-past-title")
            .arg("title", title.to_owned())
            .arg("step", self.step)
            .arg("steps", self.steps)
    }

    /// The bar over the window's content.
    pub(super) fn bar(&self) -> Rc<Node> {
        let strong = TextStyle::body().weight(Weight::Semibold);
        let was = text(Text::message("dukui-past-was").arg("when", self.at)).style(strong);
        let words = arrange(
            Arrangement::Wrap,
            [was.into_element(), text(Text::message("dukui-past-still")).into_element()],
        )
        .spacing(Space::Tight);
        Element::<()>::new(Kind::Widget(Rc::new(BarKind)), vec![words], false).node
    }
}

impl<P: Platform> AppHost<P> {
    /// Shows the app as what it `rehearsed` left it, and has it stand still
    /// from then on.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(crate) fn show_past(&mut self, rehearsed: Rehearsed) -> Result<(), PlatformError> {
        let at = self.app.runtime.now();
        self.app.runtime.stand_still();
        let played = &rehearsed.played;
        self.app.past = Some(PastShown {
            step: played.steps(),
            steps: played.of,
            at: i64::from(at.time().seconds()) * 1_000,
        });
        let (played, _) = self.open_rehearsed(rehearsed, |_| Some(Claim::Nobody))?;
        self.past_played = Some(played);
        Ok(())
    }

    /// How far the app was played whose past the windows show, once they
    /// show it; told once.
    pub(crate) fn take_past_shown(&mut self) -> Option<Played> {
        let shows =
            |window: &WindowHost| !window.open || window.drawn.is_some() || window.state.suspended;
        self.past_played.take_if(|_| self.windows.iter().all(shows))
    }
}

impl<P: Platform> Common<P> {
    /// What the window whose root is `root` shows of the app's past, unless
    /// it is the inspector's.
    pub(super) fn past_in(&self, root: InstanceId) -> Option<PastShown> {
        self.past.filter(|_| self.inspector != Some(root))
    }
}

impl WindowHost {
    /// Whether `event` does nothing, for the window shows the app as it was:
    /// what would press, type or drag. What looks around in it goes on.
    pub(super) fn passes_over<P: Platform>(&self, app: &Common<P>, event: &Event) -> bool {
        use accesskit::Action;

        if app.past_in(self.root).is_none() {
            return false;
        }
        match event {
            // The inspector picks an element with a press.
            Event::Pointer(pointer) => {
                matches!(pointer.kind, PointerKind::Button { .. }) && !self.inspected.takes_press()
            }
            Event::Key(key) => {
                let looks = matches!(
                    key.key,
                    Key::Named(
                        Named::Up
                            | Named::Down
                            | Named::Left
                            | Named::Right
                            | Named::PageUp
                            | Named::PageDown
                            | Named::Home
                            | Named::End
                            | Named::Tab
                            | Named::Escape
                            | Named::Shift
                            | Named::Control
                    )
                );
                !looks && inspector::key(key).is_none()
            }
            Event::Act { request, .. } => !matches!(
                request.action,
                Action::Focus
                    | Action::Blur
                    | Action::ScrollDown
                    | Action::ScrollUp
                    | Action::ScrollLeft
                    | Action::ScrollRight
                    | Action::ScrollIntoView
                    | Action::ScrollToPoint
                    | Action::SetScrollOffset
            ),
            Event::TextInput { .. } | Event::Drag { .. } => true,
            _ => false,
        }
    }
}

/// Room around the bar's words, and the width of the stripe at its start.
const ROOM: Size = Size::new(12.0, 8.0);
const STRIPE: f64 = 3.0;

/// The bar over the content of a window of the past, whose one child is its
/// words.
struct BarKind;

impl ElementKind for BarKind {
    fn name(&self) -> &'static str {
        "past bar"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(BarWidget)
    }
}

struct BarWidget;

impl AnyWidget for BarWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let inside = room.deflate(2.0 * ROOM.width, 2.0 * ROOM.height).loosen();
        let words = cx.measure(0, inside);
        let least = room.grow(Size::new(0.0, words.height + 2.0 * ROOM.height));
        let width = if room.max.width.is_finite() { room.max.width } else { least.width };
        let size = Size::new(width, least.height);
        cx.place(0, Point::new(ROOM.width, ROOM.height), words);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        painter.fill(&bounds, cx.color(Token::Area));
        let x = from_start(bounds, cx.direction(), 0.0, STRIPE);
        let stripe = Rect::new(Point::new(x, bounds.top()), Size::new(STRIPE, bounds.size.height));
        painter.fill(&stripe, cx.color(Token::Accent));
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &WidgetEvent) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Status);
    }
}
