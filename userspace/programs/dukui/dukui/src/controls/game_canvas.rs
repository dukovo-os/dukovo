// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `game_canvas::<R>(input)`: the view of a 2D game, whose loop `R` runs on
//! the render thread (section 22.10 of the design).
//!
//! The widget draws nothing itself. It puts a live scene in its place in the
//! window's, which the loop fills, so that a frame of the game costs the UI
//! thread nothing; it gives the loop its input when the view's differs, and
//! it passes the person's input on as the UI thread reads it.
//!
//! **The focus.** Input reaches the loop only while the view has the focus
//! and the window the keyboard. A press in the view gives it the focus, and
//! is the first thing the loop hears of after that. While it has it, every
//! key goes to the loop before the window (`AnyWidget::captures`), so that
//! Ctrl+W crouches and walks, but for those [`KeyCapture`] leaves out. No
//! ring is drawn around it, as it would stay there for as long as the person
//! plays: the loop hears of the focus and shows what it means.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::live::LiveScene;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::canvas::CursorShape;
use crate::Text;
use crate::access::{self, Role};
use crate::command::{Route, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::game::link::{self, Link, Writes};
use crate::game::replay;
use crate::game::{CanvasContent, GameTheme, InputEvent, KeyCapture, PointerLock};
use crate::layout::Size;
use crate::log;
use crate::recording::KEPT;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyCode, LayoutCx,
    PaintCx, PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Inherited;

/// How large a game's view is when its parent gives it room without end.
const NATURAL: Size = Size::new(640.0, 360.0);

/// A game's view, as [`game_canvas`] makes it. `R` is its loop.
pub struct GameCanvas<R: CanvasContent> {
    parts: Parts<R>,
    /// Where the app's code made it.
    made: MadeAt,
}

struct Parts<R: CanvasContent> {
    input: R::Input,
    describe: Option<Text>,
    rate: Option<u32>,
    keys: KeyCapture,
    cursor: Option<CursorShape>,
    lock: Option<Lock<R>>,
    /// How the loop's input is written down, if it is.
    writes: Option<Writes>,
    /// From the loop's commands to those of the view's component.
    route: Option<Route>,
    /// Whether the loop hears of the person: not where it only shows.
    hears: bool,
}

/// Whether the view wants the pointer held, and what it says when it was let
/// go.
struct Lock<R: CanvasContent> {
    wants: bool,
    make: Rc<dyn Fn(bool) -> R::Command>,
}

/// The view of a 2D game whose loop is `R`, which starts from `input` and is
/// told when a later view's differs.
///
/// It fills the room it is given. The loop's commands go to the component
/// whose view it is in.
///
/// ```
/// use dukui::gpu::*;
/// use dukui::prelude::*;
/// # #[derive(Commands)]
/// # enum Play {
/// #     #[command(internal)]
/// #     Scored(u32),
/// # }
/// # struct Field;
/// # impl CanvasContent for Field {
/// #     type Input = bool;
/// #     type Command = Play;
/// #     fn new(_: &bool) -> Field { Field }
/// #     fn update(&mut self, _: &bool) -> Redraw { Redraw::Yes }
/// #     fn render(&mut self, _: &mut RenderFrame<Play>, _: &mut Painter) -> Next { Next::Idle }
/// # }
///
/// fn field(playing: bool, score: u32) -> Element<Play> {
///     game_canvas::<Field>(playing)
///         .describe(format!("The field. Score: {score}"))
///         .initial_focus()
/// }
/// ```
#[track_caller]
pub fn game_canvas<R: CanvasContent>(input: R::Input) -> GameCanvas<R> {
    let parts = Parts {
        input,
        describe: None,
        rate: None,
        keys: KeyCapture::All,
        cursor: None,
        lock: None,
        writes: None,
        route: None,
        hears: true,
    };
    GameCanvas { parts, made: MadeAt::here() }
}

impl<R: CanvasContent> GameCanvas<R> {
    /// Says what the game shows, for a person who can't see it: "The maze,
    /// 12 by 8. You are at the start". What changes as it is played belongs
    /// in it, at the pace of a reader.
    #[must_use]
    pub fn describe(mut self, text: impl Into<Text>) -> GameCanvas<R> {
        self.parts.describe = Some(text.into());
        self
    }

    /// Has the loop draw `hz` frames a second at most, where it draws as many
    /// as the display shows otherwise: a whole number of refreshes apart, so
    /// that what moves moves evenly.
    ///
    /// # Panics
    ///
    /// When `hz` is less than 1 or not a number.
    #[must_use]
    pub fn rate(mut self, hz: f64) -> GameCanvas<R> {
        assert!(hz >= 1.0, "a game's loop draws a frame a second or more, not {hz}");
        // More than any display shows, and in range, so the cast is exact.
        #[expect(clippy::cast_possible_truncation, reason = "held to 10,000")]
        #[expect(clippy::cast_sign_loss, reason = "at least 1")]
        let rate = hz.min(10_000.0).round() as u32;
        self.parts.rate = Some(rate);
        self
    }

    /// The keys the loop takes while the view has the focus: all of them,
    /// unless this says which. The others go on to the app's shortcuts.
    #[must_use]
    pub fn keys(mut self, keys: KeyCapture) -> GameCanvas<R> {
        self.parts.keys = keys;
        self
    }

    /// The pointer's shape while it is over the view.
    #[must_use]
    pub fn cursor(mut self, shape: CursorShape) -> GameCanvas<R> {
        self.parts.cursor = Some(shape);
        self
    }

    /// Has the game be written down as it is played, so that a test can play
    /// it again: a fault that takes a fast hand to bring about happens in the
    /// test each time.
    ///
    /// An app that `dukovo run` or `dukovo preview` started writes the loop's
    /// input and each of its frames, from the loop's start, to
    /// `.dukui/play.jsonl` in the app's data, and says so in its log. The game
    /// before it is in `play-before.jsonl`. [`TestFrame::replay`] plays such a
    /// file. A release build writes nothing.
    ///
    /// A game played again goes as it went when it reads nothing but its
    /// frames and its input: no clock, and no chance but a
    /// [`Random`](crate::Random) made from a number in its input.
    ///
    /// [`TestFrame::replay`]: crate::testing::TestFrame::replay
    #[must_use]
    pub fn recorded(mut self) -> GameCanvas<R>
    where
        R::Input: Serialize + DeserializeOwned,
    {
        if KEPT {
            self.parts.writes = Some(|input| {
                let input: &R::Input = input.downcast_ref()?;
                let written = serde_json::to_value(input);
                written.inspect_err(|why| log::debug(format_args!("an input is lost: {why}"))).ok()
            });
        }
        self
    }

    /// Has the loop only show, as a game that plays by itself behind the page
    /// it is begun from: it hears of no key and no press, Tab passes it by,
    /// and a press on it goes on to what is around it. A loop that is told of
    /// a game through its input plays it as ever.
    ///
    /// Where it shows nothing that has to be said, it needs no
    /// [`describe`](GameCanvas::describe).
    #[must_use]
    pub fn no_input(mut self) -> GameCanvas<R> {
        self.parts.hears = false;
        self
    }

    /// Holds the pointer where it is and hides it while `value` is true, so
    /// that the mouse turns or steers without leaving the window. The loop
    /// hears how far the mouse went ([`PointerEvent::movement`]) and whether
    /// the pointer is held ([`FrameInput::pointer_lock`]).
    ///
    /// `value` says what the game wants, as while it is played and not
    /// paused. The pointer is held once the person has pressed a key or a
    /// button in the window, and only while the view has the focus.
    ///
    /// The person always has the way out. When they press Super, go to
    /// another window or open something over the view, they have the pointer
    /// back, and the view sends `make(false)`, upon which a game pauses. It
    /// never sends `make(true)`: to go on is the person's to say.
    ///
    /// ```
    /// use dukui::gpu::*;
    /// use dukui::prelude::*;
    ///
    /// #[derive(Commands)]
    /// enum Play {
    ///     #[command(internal)]
    ///     SetPlaying(bool),
    /// }
    ///
    /// /// The paddle's place, by the mouse's motion or by the pointer's place.
    /// struct Paddle(f64);
    ///
    /// impl CanvasContent for Paddle {
    ///     type Input = ();
    ///     type Command = Play;
    ///
    ///     fn new(_: &()) -> Paddle {
    ///         Paddle(320.0)
    ///     }
    ///
    ///     fn update(&mut self, _: &()) -> Redraw {
    ///         Redraw::No
    ///     }
    ///
    ///     fn render(&mut self, frame: &mut RenderFrame<Play>, painter: &mut Painter) -> Next {
    ///         let input = frame.input();
    ///         for event in input.events() {
    ///             let InputEvent::Pointer(pointer) = event else { continue };
    ///             self.0 = match input.pointer_lock() {
    ///                 PointerLock::Held => self.0 + pointer.movement().x,
    ///                 _ => pointer.position().x,
    ///             };
    ///         }
    ///         let at = Point::new(self.0 - 40.0, frame.size().height - 20.0);
    ///         let paddle = Rect::new(at, Size::new(80.0, 12.0));
    ///         painter.fill(&paddle, frame.theme().color(Token::Accent));
    ///         Next::Idle
    ///     }
    /// }
    ///
    /// fn field(playing: bool, score: u32) -> Element<Play> {
    ///     game_canvas::<Paddle>(())
    ///         .pointer_lock(playing, Play::SetPlaying)
    ///         .describe(format!("The field. Score: {score}"))
    ///         .initial_focus()
    /// }
    /// ```
    ///
    /// [`PointerEvent::movement`]: crate::widget::PointerEvent::movement
    /// [`FrameInput::pointer_lock`]: crate::gpu::FrameInput::pointer_lock
    #[must_use]
    pub fn pointer_lock(
        mut self,
        value: bool,
        make: impl Fn(bool) -> R::Command + 'static,
    ) -> GameCanvas<R> {
        self.parts.lock = Some(Lock { wants: value, make: Rc::new(make) });
        self
    }
}

impl<R: CanvasContent, C: Uses<R::Command>> IntoElement<C> for GameCanvas<R> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let parts = Parts { route: Some(C::route()), ..self.parts };
        Element::new(Kind::Widget(Rc::new(parts)), Vec::new(), false)
            .made(made)
            .modified(|modifiers| modifiers.own_ring = true)
    }
}

impl<R: CanvasContent> Clone for Parts<R> {
    fn clone(&self) -> Parts<R> {
        Parts {
            input: self.input.clone(),
            describe: self.describe.clone(),
            rate: self.rate,
            keys: self.keys.clone(),
            cursor: self.cursor,
            lock: self.lock.clone(),
            writes: self.writes,
            route: self.route,
            hears: self.hears,
        }
    }
}

impl<R: CanvasContent> Clone for Lock<R> {
    fn clone(&self) -> Lock<R> {
        Lock { wants: self.wants, make: Rc::clone(&self.make) }
    }
}

impl<R: CanvasContent> ElementKind for Parts<R> {
    fn name(&self) -> &'static str {
        "game_canvas"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        if self.describe.is_none() && self.hears {
            log::bug(format_args!(
                "a game canvas says nothing of what it shows: give it `.describe(text)`, or \
                 `.no_input()` where it only shows"
            ));
        }
        let route = self.route.unwrap_or(Route::Own);
        let theme = GameTheme::of(cx.env, Inherited::root(cx.env));
        let link = Link::new::<R>(self.input.clone(), self.rate, route, theme);
        let link = match self.writes.zip(replay::folder()) {
            Some((writes, folder)) => link.written_in(folder, writes),
            None => link,
        };
        let link = Arc::new(link);
        link::shown();
        let live = LiveScene::drawn_by(cx.env.device_scale(), Arc::<Link>::clone(&link));
        Box::new(GameWidget { parts: self.clone(), link, live, has: PointerLock::Free })
    }
}

struct GameWidget<R: CanvasContent> {
    parts: Parts<R>,
    link: Arc<Link>,
    /// What the loop draws, which holds the link too, for whoever runs it.
    live: LiveScene,
    /// Whether the window server holds the pointer for it.
    has: PointerLock,
}

impl<R: CanvasContent> Drop for GameWidget<R> {
    fn drop(&mut self) {
        self.link.close();
        link::gone();
    }
}

impl<R: CanvasContent> GameWidget<R> {
    /// Passes `event` on. Returns whether the loop has it: not while the view
    /// does not have the focus.
    fn pass(&self, event: InputEvent) -> Handled {
        self.link.hear(event);
        if self.link.is_focused() { Handled::Yes } else { Handled::No }
    }

    /// The hold of the pointer that the view wants now.
    fn wanted_lock(&self) -> Option<&Lock<R>> {
        self.parts.lock.as_ref().filter(|lock| lock.wants && self.parts.hears)
    }

    /// The pointer is `lock` for the view from here on. When the person took
    /// it back, the component hears that.
    fn lock_is(&mut self, cx: &mut EventCx<'_>, lock: PointerLock) {
        let before = std::mem::replace(&mut self.has, lock);
        self.link.lock_is(lock);
        if before != PointerLock::Held || lock == PointerLock::Held {
            return;
        }
        if let Some((wanted, route)) = self.wanted_lock().zip(self.parts.route) {
            cx.send(Act::new(Rc::new((wanted.make)(false)), route));
        }
    }
}

impl<R: CanvasContent> AnyWidget for GameWidget<R> {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Parts<R>>() else { return };
        if self.parts.input != next.input {
            self.link.give(Box::new(next.input.clone()));
        }
        if self.parts.rate != next.rate {
            self.link.set_rate(next.rate);
        }
        if self.parts.describe != next.describe {
            cx.accessibility_changed();
        }
        self.parts = next.clone();
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let finite = |given: f64, natural: f64| if given.is_finite() { given } else { natural };
        room.fit(Size::new(
            finite(room.max.width, NATURAL.width),
            finite(room.max.height, NATURAL.height),
        ))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.link.shown_by(cx.serial(), GameTheme::of(cx.walk.env, cx.inherited));
        painter.live(&self.live, cx.bounds());
    }

    fn focus(&self) -> Focus {
        if self.parts.hears { Focus::Stop } else { Focus::None }
    }

    fn plays(&self) -> bool {
        self.parts.hears
    }

    fn locks_pointer(&self) -> bool {
        self.wanted_lock().is_some() && self.link.is_focused()
    }

    fn captures(&self, key: &dukui_platform::KeyEvent) -> bool {
        self.parts.hears && self.parts.keys.takes(KeyCode::from_evdev(key.code))
    }

    fn game(&self) -> Option<&Arc<Link>> {
        Some(&self.link)
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if !self.parts.hears {
            // One that heard until this view lets go of the keys it had.
            if matches!(event, Event::Focus(false)) {
                self.link.focus(false);
            }
            return Handled::No;
        }
        match event {
            Event::Focus(focused) => {
                self.link.focus(*focused);
                Handled::Yes
            }
            Event::Key(key) if self.parts.keys.takes(key.code()) => {
                self.pass(InputEvent::Key(key.clone()))
            }
            Event::Pointer(pointer) => {
                if let Some(shape) = self.parts.cursor {
                    cx.set_cursor(shape);
                }
                // The window gives it the focus for the press, and says so
                // only after this.
                if pointer.phase() == PointerPhase::Down {
                    self.link.focus(true);
                }
                let handled = self.pass(InputEvent::Pointer(pointer.clone()));
                // The loop hears of a press of the second button, and a menu
                // round the view opens for it.
                let second = pointer.phase() == PointerPhase::Down
                    && pointer.button() == Some(PointerButton::Secondary);
                if second { Handled::No } else { handled }
            }
            Event::Scroll(scroll) => self.pass(InputEvent::Scroll(*scroll)),
            Event::PointerLock(lock) => {
                self.lock_is(cx, *lock);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if let Some(described) = &self.parts.describe {
            node.set_role(Role::Image);
            node.set_name(described.clone());
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod theme_tests;
#[cfg(test)]
mod window_tests;
