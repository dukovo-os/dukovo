// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `image(source, description)` and `image::decorative(source)`: a picture,
//! drawn at its box (sections 12, 17.2 and 22.5).
//!
//! Its natural size is its pixels as logical pixels (or `.size_hint(..)`),
//! brought down to the room it has with its shape kept. `.fit(..)` says how
//! it fills the box its layout gives it: contained (the default), covering
//! it, or stretched. A picture with a description is read as an image; a
//! decorative one has no node. A picture the app holds is drawn as it is;
//! any other is decoded at the size of its box in device pixels on the CPU
//! pool, and drawn once it arrives, at another size meanwhile where the
//! cache has one.
//!
//! Until then the box is empty, or shows `.placeholder(..)`; where the
//! picture cannot be shown, `.failed(..)` gives the element, or the
//! placeholder stays. Both are elements the view makes, laid out as the
//! picture's children: a widget cannot describe an element lazily, so the
//! failed element is made once for each failure there can be, and the one
//! that fits is placed. A picture in a list's row, which the list builds
//! only within a screen of the view, is asked for from `layout` ahead of
//! being drawn; any other when it is drawn. An animated picture plays in
//! its box, a few frames ahead, and draws again only when its next frame
//! is due or arrives; where the person reduces motion, or
//! `.autoplay(false)`, it rests on its first frame with a play button over
//! it. When it does not draw as it should, look at `look`, which `layout`
//! chooses and `paint` follows.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dukui_render::color::Color;
use dukui_render::geometry::{Circle, Path, Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::TextStyle;
use dukui_tokens::Token;

use super::look::{Emphasis, Touch, button_face, face_ink};
use crate::access::{self, Action, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::image::{
    Animation, Failure, Image, ImageFailure, ImageSource, Lookup, Nearness, Play, Shown,
};
use crate::log;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::{Reason, Text};

/// Says how a picture fills the box its layout gives it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum Fit {
    /// The whole picture, in its own shape, as large as the box has room
    /// for.
    #[default]
    Contain,
    /// The box filled in the picture's own shape, with what does not fit
    /// cut off.
    Cover,
    /// The box filled, the picture stretched to its shape.
    Fill,
}

/// Makes the element a failed picture shows.
type Failed<C> = Rc<dyn Fn(&ImageFailure) -> Element<C>>;

/// An animation, and the box in device pixels it decodes for.
type Playing = Option<(Rc<Animation>, (u16, u16))>;

/// A picture, as `image(source, description)` makes it.
pub struct Picture<C = ()> {
    source: ImageSource,
    description: Option<Text>,
    fit: Fit,
    framed: bool,
    hint: Option<(f64, f64)>,
    autoplay: bool,
    placeholder: Option<Element<C>>,
    failed: Option<Failed<C>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows a picture that carries meaning, which the screen reader describes.
#[track_caller]
pub fn image<C>(source: impl Into<ImageSource>, description: impl Into<Text>) -> Picture<C> {
    Picture::new(source.into(), Some(description.into()))
}

impl<C> Picture<C> {
    #[track_caller]
    fn new(source: ImageSource, description: Option<Text>) -> Picture<C> {
        Picture {
            source,
            description,
            fit: Fit::Contain,
            framed: false,
            hint: None,
            autoplay: true,
            placeholder: None,
            failed: None,
            made: MadeAt::here(),
        }
    }

    #[track_caller]
    pub(crate) fn decorative(source: ImageSource) -> Picture<C> {
        Picture::new(source, None)
    }

    /// How the picture fills its box; [`Fit::Contain`] unless said.
    #[must_use]
    pub fn fit(mut self, fit: Fit) -> Picture<C> {
        self.fit = fit;
        self
    }

    /// Has the picture look like a print: a thin white edge, and a dark
    /// line around that where it is not tiny, which set it off from any
    /// ground, for a small picture of what is in a file. The edge is on the
    /// picture and takes no room beside it.
    #[must_use]
    pub fn framed(mut self) -> Picture<C> {
        self.framed = true;
        self
    }

    /// The size the picture is expected to be, in logical pixels, which
    /// keeps its box from the start where the box is not fixed.
    #[must_use]
    pub fn size_hint(mut self, width: f64, height: f64) -> Picture<C> {
        self.hint = (width > 0.0 && height > 0.0).then_some((width, height));
        self
    }

    /// Whether an animated picture plays when it shows; `false` keeps it
    /// on its first frame until the person plays it, whatever the
    /// person's motion setting.
    #[must_use]
    pub fn autoplay(mut self, autoplay: bool) -> Picture<C> {
        self.autoplay = autoplay;
        self
    }

    /// What shows in the box until the picture is ready, such as a
    /// person's initials. The element is the view's own: it is made on
    /// every view, as the rest of it is.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl IntoElement<C>) -> Picture<C> {
        self.placeholder = Some(placeholder.into_element());
        self
    }

    /// What shows where the picture cannot be shown: `make` gets the
    /// [`ImageFailure`], whose `reason()` says why, and may offer
    /// [`retry_button`](crate::image::retry_button). It is called once for
    /// each failure there can be when the view is made, and the element of
    /// the one that happens shows.
    #[must_use]
    pub fn failed<E: IntoElement<C>>(
        mut self,
        make: impl Fn(&ImageFailure) -> E + 'static,
    ) -> Picture<C> {
        self.failed = Some(Rc::new(move |failure| make(failure).into_element()));
        self
    }
}

impl<C> IntoElement<C> for Picture<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let mut children = Vec::new();
        let placeholder = self.placeholder.is_some();
        children.extend(self.placeholder);
        let failed = self.failed.is_some();
        if let Some(make) = &self.failed {
            for failure in Failure::ALL {
                children.push(make(&ImageFailure::new(self.source.clone(), failure)));
            }
        }
        let kind = PictureKind {
            source: self.source,
            description: self.description,
            fit: self.fit,
            framed: self.framed,
            hint: self.hint,
            autoplay: self.autoplay,
            placeholder,
            failed,
            in_row: Cell::new(false),
        };
        Element::new(Kind::Widget(Rc::new(kind)), children, false).made(made)
    }
}

/// What a picture's widget is built from.
#[derive(Clone, Debug)]
pub(crate) struct PictureKind {
    source: ImageSource,
    description: Option<Text>,
    fit: Fit,
    framed: bool,
    hint: Option<(f64, f64)>,
    autoplay: bool,
    /// Whether child 0 is the placeholder; the failed elements follow.
    placeholder: bool,
    failed: bool,
    /// Whether a list describes the picture as part of a row.
    in_row: Cell<bool>,
}

impl PictureKind {
    /// Whether everything but the description is as `other`'s.
    fn same_look(&self, other: &PictureKind) -> bool {
        self.source == other.source
            && self.fit == other.fit
            && self.framed == other.framed
            && self.hint == other.hint
            && self.autoplay == other.autoplay
            && self.placeholder == other.placeholder
            && self.failed == other.failed
    }
}

/// Notes that the pictures in `node` are in a list's row, so a debug build
/// can say where one has no size before it loads.
pub(crate) fn note_row(node: &crate::element::Node) {
    if let Kind::Widget(kind) = &node.kind {
        let kind: &dyn Any = &**kind;
        if let Some(picture) = kind.downcast_ref::<PictureKind>() {
            picture.in_row.set(true);
        }
    }
    for child in &node.children {
        note_row(child);
    }
}

impl ElementKind for PictureKind {
    fn name(&self) -> &'static str {
        "image"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PictureWidget {
            kind: self.clone(),
            look: Cell::new(Look::Empty),
            natural: Cell::new(None),
            animated: Cell::new(false),
            shown: RefCell::new(None),
            #[cfg(feature = "measure")]
            held: RefCell::new(None),
            animation: RefCell::new(None),
            touch: Touch::default(),
            logged: Cell::new(false),
            failure: Cell::new(None),
        })
    }
}

/// What the picture's box shows, as `layout` found.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    /// Nothing: no picture, no placeholder.
    Empty,
    /// The picture, with the placeholder (child 0, if any) until it
    /// arrives.
    Picture,
    /// The child at this index.
    Child(usize),
}

struct PictureWidget {
    kind: PictureKind,
    look: Cell<Look>,
    /// The picture's own size, from its header or its pixels.
    natural: Cell<Option<Size>>,
    animated: Cell<bool>,
    /// The decoded picture last drawn, whose lease keeps it in the cache
    /// while the widget shows it.
    shown: RefCell<Option<Shown>>,
    /// The picture of the app's own last drawn.
    #[cfg(feature = "measure")]
    held: RefCell<Option<Image>>,
    /// The animation playing, and the box in device pixels it decodes for.
    animation: RefCell<Playing>,
    touch: Touch,
    logged: Cell<bool>,
    /// Why the picture is not shown, as `layout` found.
    failure: Cell<Option<Failure>>,
}

impl AnyWidget for PictureWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<PictureKind>() else { return };
        if !kind.same_look(&self.kind) {
            self.shown.replace(None);
            if kind.source != self.kind.source {
                self.release();
            }
            self.logged.set(false);
            cx.relayout();
        } else if kind.description != self.kind.description {
            cx.accessibility_changed();
        }
        self.kind = kind.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        // A change of the person's settings lays every widget out again.
        if let Some((animation, _)) = self.animation.borrow().as_ref() {
            animation.set_reduce_motion(cx.env().reduce_motion);
        }
        let held = self.kind.source.held_image();
        let (header, failure) = match held {
            Some(_) => (None, None),
            None => match cx.env().pictures.header(&self.kind.source, cx.serial()) {
                Some(Ok(header)) => (Some(header), None),
                Some(Err(failure)) => (None, Some(failure)),
                None => (None, None),
            },
        };
        self.animated.set(header.is_some_and(|header| header.animated()));
        let natural = match (self.kind.hint, held, header) {
            (Some((width, height)), ..) => Some(Size::new(width, height)),
            (None, Some(image), _) => Some(pixels(image)),
            (None, None, Some(header)) => {
                Some(Size::new(f64::from(header.width()), f64::from(header.height())))
            }
            (None, None, None) => None,
        };
        // The aspect of the picture itself shapes how it fills a hinted
        // box, so it is kept apart from the box's.
        self.natural.set(match (held, header) {
            (Some(image), _) => Some(pixels(image)),
            (None, Some(header)) => {
                Some(Size::new(f64::from(header.width()), f64::from(header.height())))
            }
            (None, None) => self.kind.hint.map(|(width, height)| Size::new(width, height)),
        });

        let placeholder = self.kind.placeholder.then_some(0);
        let base = usize::from(self.kind.placeholder);
        self.failure.set(failure);
        if let Some(failure) = failure {
            self.say_failed(failure);
        }
        // The element for the failure, where the view gave one; it has its
        // own size and takes the box's place.
        let failed_child =
            failure.filter(|_| self.kind.failed).map(|failure| base + failure.place());
        if let Some(child) = failed_child {
            let size = cx.measure(child, room);
            cx.place(child, Point::new(0.0, 0.0), size);
            self.look.set(Look::Child(child));
            return size;
        }
        let Some(natural) = natural else {
            // No size to show it at: the placeholder's own, or none.
            self.say_no_size(cx, header.is_none() && held.is_none());
            return match placeholder {
                Some(child) => {
                    let size = cx.measure(child, room);
                    cx.place(child, Point::new(0.0, 0.0), size);
                    self.look.set(Look::Child(child));
                    size
                }
                None => {
                    self.look.set(Look::Empty);
                    room.fit(Size::new(0.0, 0.0))
                }
            };
        };
        let shrink =
            (room.max.width / natural.width).min(room.max.height / natural.height).min(1.0);
        let size = room.fit(natural * shrink);
        let within = self.box_within(cx, size);
        let ready = held.is_some()
            || (failure.is_none() && cx.env().pictures.ready(&self.kind.source, within));
        // A list builds its rows within a screen of the view, so a picture
        // in one is decoded before it scrolls in, after those in view.
        let still = header.is_some_and(|header| !header.animated());
        if !ready && failure.is_none() && still && self.kind.in_row.get() {
            let pictures = &cx.env().pictures;
            pictures.image(&self.kind.source, within, cx.serial(), Nearness::Near);
        }
        // The placeholder fills the box until the picture is there, and
        // stays where it cannot be.
        match placeholder.filter(|_| !ready) {
            Some(child) => {
                let filled = cx.measure(child, Constraints::tight(size));
                cx.place(child, Point::new(0.0, 0.0), filled);
                self.look.set(if failure.is_some() { Look::Child(child) } else { Look::Picture });
            }
            None => {
                let shows = failure.is_none();
                self.look.set(if shows { Look::Picture } else { Look::Empty });
            }
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let look = self.look.get();
        // An element of the view's own says that the picture is not there.
        let has_failed_child = self.failure.get().is_some() && self.kind.failed;
        if look != Look::Picture && !has_failed_child {
            cx.walk.env.pictures.is_missing(&self.kind.source);
        }
        match look {
            Look::Empty => {}
            Look::Child(index) => cx.paint_child(index, painter),
            Look::Picture => {
                let drawn = self.paint_picture(cx, painter);
                if !drawn {
                    cx.walk.env.pictures.is_missing(&self.kind.source);
                }
                if !drawn && self.kind.placeholder {
                    cx.paint_child(0, painter);
                }
                self.paint_play(cx, painter);
            }
        }
    }

    fn focus(&self) -> Focus {
        if self.can_play() { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if !self.can_play() {
            return Handled::No;
        }
        match event {
            Event::Action(Action::Play) => {
                self.play(cx);
                return Handled::Yes;
            }
            Event::Action(Action::Pause) => {
                self.pause(cx);
                return Handled::Yes;
            }
            _ => {}
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            let playing = self
                .animation
                .borrow()
                .as_ref()
                .is_some_and(|(animation, _)| animation.state() == Play::Playing);
            if playing { self.pause(cx) } else { self.play(cx) }
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let Some(description) = &self.kind.description else { return };
        node.set_role(Role::Image);
        node.set_name(description.clone());
        if self.animated.get() {
            let playing = self
                .animation
                .borrow()
                .as_ref()
                .is_some_and(|(animation, _)| animation.state() == Play::Playing);
            node.set_value_text(Text::message(if playing {
                "dukui-image-playing"
            } else {
                "dukui-image-paused"
            }));
            if playing {
                node.add_action(Action::Pause);
                node.add_command(access::PAUSE_ID, Text::message("dukui-image-pause"));
            } else {
                node.add_action(Action::Play);
                node.add_command(access::PLAY_ID, Text::message("dukui-image-play"));
            }
        }
        if let Some(failure) = self.failure_text() {
            node.set_description(failure);
        }
    }
}

impl PictureWidget {
    /// Whether the person can play or pause it: it is animated, and not
    /// decorative.
    fn can_play(&self) -> bool {
        self.animated.get() && self.kind.description.is_some()
    }

    fn play(&mut self, cx: &mut EventCx<'_>) {
        if let Some((animation, _)) = self.animation.borrow().as_ref() {
            animation.play();
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn pause(&mut self, cx: &mut EventCx<'_>) {
        if let Some((animation, _)) = self.animation.borrow().as_ref() {
            animation.pause();
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    /// Lets go of the animation, which no longer shows.
    fn release(&self) {
        if let Some((animation, _)) = self.animation.borrow_mut().take() {
            animation.set_visible(false);
        }
        self.animated.set(false);
    }

    /// The reason the picture is not shown, for the reader.
    fn failure_text(&self) -> Option<Text> {
        let failure = self.failure.get()?;
        Some(ImageFailure::new(self.kind.source.clone(), failure).reason())
    }

    fn say_failed(&self, failure: Failure) {
        if !self.logged.replace(true) && !self.kind.failed {
            log::debug(format_args!(
                "a picture is not shown ({failure:?}); give it `.failed(..)` to say so"
            ));
        }
    }

    /// A picture in a list's row with no fixed size and no hint moves
    /// what is around it when it loads.
    fn say_no_size(&self, cx: &LayoutCx<'_>, loading: bool) {
        use crate::layout::Length;
        let fixed = matches!(cx.modifiers.width, Length::Fixed(_))
            && matches!(cx.modifiers.height, Length::Fixed(_));
        if loading
            && self.kind.in_row.get()
            && self.kind.hint.is_none()
            && !fixed
            && cx.modifiers.aspect_ratio.is_none()
            && !self.logged.replace(true)
        {
            log::debug(format_args!(
                "a picture in a list row has no size before it loads: give it a fixed size, \
                 `.size_hint(..)` or `.aspect_ratio(..)`"
            ));
        }
    }

    /// The size, in device pixels, the picture is decoded for when its box
    /// is `size` logical pixels.
    fn box_within(&self, cx: &LayoutCx<'_>, size: Size) -> (u16, u16) {
        decoded_for(size, self.natural.get(), self.kind.fit, cx.scale())
    }

    /// Draws the picture, or its first frame, and says whether anything
    /// was drawn.
    fn paint_picture(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) -> bool {
        let bounds = cx.bounds();
        let source = &self.kind.source;
        let image = if let Some(held) = source.held_image() {
            #[cfg(feature = "measure")]
            self.count_held(held);
            Some(held.clone())
        } else if self.animated.get() {
            self.animated_image(cx, bounds)
        } else {
            self.decoded(cx, bounds, painter.magnified())
        };
        let Some(image) = image else { return false };
        let aspect = pixels(&image);
        let area = fill_rect(bounds, aspect, self.kind.fit);
        let cut = self.kind.fit == Fit::Cover;
        let mut shown = if cut { bounds } else { area };
        if self.kind.framed {
            // In whole pixels, so that the edge is sharp.
            shown = paint_mount(painter, shown.snapped(cx.scale()));
        }
        if cut {
            painter.clip(&shown, |painter| painter.image(&image, area));
        } else {
            painter.image(&image, shown);
        }
        if self.kind.framed {
            let edge = shown.inset(0.5);
            let white = Color::rgb8(255, 255, 255).with_alpha(0.8);
            painter.stroke(&edge, white, &StrokeStyle::new(1.0));
        }
        true
    }

    /// Counts the picture `held`, which the app decoded before it came here,
    /// unless it is the one that was drawn last.
    #[cfg(feature = "measure")]
    fn count_held(&self, held: &Image) {
        let last = self.held.replace(Some(held.clone()));
        if !last.is_some_and(|last| last.is_clone_of(held)) {
            crate::measure::pictured();
        }
    }

    /// The decoded picture for the box being painted, or the one at
    /// another size that stands in while it decodes.
    /// It shows `magnified` times larger than that box.
    fn decoded(&self, cx: &PaintCx<'_>, bounds: Rect, magnified: f64) -> Option<Image> {
        let pictures = &cx.walk.env.pictures;
        let (natural, fit) = (self.natural.get(), self.kind.fit);
        let own = drawn_size(bounds.size, natural, fit) * cx.scale();
        let scale = cx.scale() * closer(own.width.max(own.height), magnified);
        let shown = match pictures.image(
            &self.kind.source,
            decoded_for(bounds.size, natural, fit, scale),
            cx.serial(),
            Nearness::InView,
        ) {
            Lookup::Ready(shown) | Lookup::Waiting(Some(shown)) => Some(shown),
            Lookup::Waiting(None) | Lookup::Failed(_) => None,
        };
        let image = shown.as_ref().map(|shown| shown.image().clone());
        self.shown.replace(shown);
        image
    }

    /// The frame of the animation due now; the still first frame while the
    /// animation's frames are read.
    fn animated_image(&self, cx: &PaintCx<'_>, bounds: Rect) -> Option<Image> {
        let env = cx.walk.env;
        let pictures = &env.pictures;
        let wanted = decoded_for(bounds.size, self.natural.get(), self.kind.fit, cx.scale());
        let current = self.animation.borrow().as_ref().map(|(_, within)| *within);
        if current != Some(wanted)
            && let Some(frames) =
                pictures.animation(&self.kind.source, wanted, cx.serial(), Nearness::InView)
        {
            let animation = pictures.adopt(Animation::new(
                frames,
                env.reduce_motion,
                self.kind.autoplay,
                pictures.waker(),
            ));
            if let Some((old, _)) = self.animation.borrow().as_ref() {
                animation.resume(old);
            }
            self.animation.replace(Some((animation, wanted)));
        }
        let now = pictures.time();
        let animation = self.animation.borrow().as_ref().map(|(animation, _)| Rc::clone(animation));
        let Some(animation) = animation else { return self.decoded(cx, bounds, 1.0) };
        // A frame that is due is drawn again then, one being decoded when
        // it arrives; a rest, or a decoder that failed, waits for something
        // else to change.
        let (frame, redraw) = animation.frame(now);
        pictures.watch(cx.serial(), &animation, redraw);
        match frame {
            Some(frame) => Some(frame.image().clone()),
            // The still stands in until the first frame, or for good.
            None => self.decoded(cx, bounds, 1.0),
        }
    }

    /// The play button over an animation at rest.
    fn paint_play(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let resting = self
            .animation
            .borrow()
            .as_ref()
            .is_some_and(|(animation, _)| animation.state() != Play::Playing);
        if !self.animated.get() || !resting {
            return;
        }
        let bounds = cx.bounds();
        let side = (bounds.width().min(bounds.height()) * 0.4).clamp(16.0, 48.0 * cx.scale());
        let circle = Circle::new(bounds.center(), side / 2.0);
        painter.fill(&circle, Color::rgb8(0, 0, 0).with_alpha(0.55));
        let (x, y) = (bounds.center().x, bounds.center().y);
        let half = side * 0.2;
        let mut triangle = Path::new();
        triangle.move_to(Point::new(x - half * 0.7, y - half));
        triangle.line_to(Point::new(x + half, y));
        triangle.line_to(Point::new(x - half * 0.7, y + half));
        triangle.close();
        painter.fill(&triangle, Color::rgb8(255, 255, 255));
        if cx.ringed() {
            painter.stroke(
                &Circle::new(bounds.center(), side / 2.0 + 2.0),
                cx.color(Token::Accent),
                &StrokeStyle::new(2.0),
            );
        }
    }
}

/// A picture's pixels as a size.
fn pixels(image: &Image) -> Size {
    Size::new(f64::from(image.width()), f64::from(image.height()))
}

/// The size `natural` is drawn at within `room` under `fit`.
fn drawn_size(room: Size, natural: Option<Size>, fit: Fit) -> Size {
    let Some(natural) = natural.filter(|natural| natural.width > 0.0 && natural.height > 0.0)
    else {
        return room;
    };
    let across = room.width / natural.width;
    let down = room.height / natural.height;
    match fit {
        Fit::Fill => room,
        Fit::Contain => natural * across.min(down),
        Fit::Cover => natural * across.max(down),
    }
}

/// The size, in device pixels, a picture of `natural`'s shape is decoded
/// for in a box of `room` logical pixels at `scale`. A stretched picture
/// is decoded at the size that covers the box, so neither side has fewer
/// pixels than it is drawn with.
fn decoded_for(room: Size, natural: Option<Size>, fit: Fit, scale: f64) -> (u16, u16) {
    let fit = if fit == Fit::Fill { Fit::Cover } else { fit };
    within(drawn_size(room, natural, fit) * scale)
}

/// The longer side, in device pixels, of the largest picture that is decoded
/// for a closer look: with its other side it takes about 50 MiB, which the
/// cache's budget holds.
const CLOSEST: f64 = 4096.0;

/// How many times larger than its box, which is `side` device pixels on the
/// longer side, a picture is decoded that shows `magnified` times larger than
/// that, as one the person zooms into does: twice, four times and so on, so
/// that it is decoded a few times on the way in rather than at each notch.
pub(super) fn closer(side: f64, magnified: f64) -> f64 {
    let doublings = (magnified.max(1.0).log2() - 1e-6).ceil().max(0.0);
    2.0_f64.powf(doublings).min(CLOSEST / side.max(1.0)).max(1.0)
}

/// The smallest longer side, in logical pixels, of a print that has the dark line
/// too: on a smaller one it would take too much of what is to be seen.
const PRINT_LINED: f64 = 32.0;
/// How round the corners of that line are.
const PRINT_CORNER: f64 = 2.0;

/// Draws the dark line around a print that takes `rect`, and says where the
/// picture goes in it.
fn paint_mount(painter: &mut Painter<'_>, rect: Rect) -> Rect {
    if rect.width().max(rect.height()) < PRINT_LINED {
        return rect;
    }
    let black = Color::rgb8(0, 0, 0).with_alpha(0.45);
    painter.fill(&RoundedRect::new(rect, PRINT_CORNER), black);
    rect.inset(1.0)
}

/// Where a picture of `natural`'s shape is drawn in `bounds`, in the middle.
fn fill_rect(bounds: Rect, natural: Size, fit: Fit) -> Rect {
    let size = drawn_size(bounds.size, Some(natural), fit);
    Rect::new(
        Point::new(
            bounds.left() + (bounds.width() - size.width) / 2.0,
            bounds.top() + (bounds.height() - size.height) / 2.0,
        ),
        size,
    )
}

/// `size`, in device pixels, as the whole pixels a picture is decoded for.
fn within(size: Size) -> (u16, u16) {
    let side = |length: f64| {
        // Clamped to a side's range first, so the cast cannot truncate.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
        let side = length.ceil().clamp(1.0, f64::from(u16::MAX)) as u16;
        side
    };
    (side(size.width), side(size.height))
}

/// The button `image::retry_button(failure)` makes: it loads the picture
/// again, and says why it failed in its tooltip and to the reader.
pub(crate) fn retry_button<C>(failure: &ImageFailure) -> Element<C> {
    let kind = RetryKind { source: failure.source().clone(), reason: failure.reason() };
    Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
}

#[derive(Clone, Debug)]
struct RetryKind {
    source: ImageSource,
    /// Why the picture failed.
    reason: Text,
}

impl ElementKind for RetryKind {
    fn name(&self) -> &'static str {
        "retry_button"
    }

    fn tooltip(&self) -> Option<Text> {
        Some(self.reason.clone())
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RetryButton { kind: self.clone(), touch: Touch::default(), label: None })
    }
}

struct RetryButton {
    kind: RetryKind,
    touch: Touch,
    label: Option<std::sync::Arc<dukui_text::Laid>>,
}

/// Room between a retry button's edge and its label.
const RETRY_PADDING: f64 = 12.0;

impl AnyWidget for RetryButton {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<RetryKind>() {
            if kind.source != self.kind.source {
                cx.relayout();
            }
            if kind.reason != self.kind.reason {
                cx.accessibility_changed();
            }
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.env().text(&Text::message("dukui-image-retry"));
        let laid = cx.line(&words, &TextStyle::body(), None);
        let height = super::look::control_height(cx.inherited.tokens, cx.control_size());
        let size = room.fit(Size::new(laid.size().width + 2.0 * RETRY_PADDING, height));
        self.label = Some(laid);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let face = self.touch.face();
        button_face(cx, painter, bounds, face, Emphasis::Plain);
        if let Some(laid) = &self.label {
            let size = laid.size();
            let origin = Point::new(
                bounds.left() + ((bounds.width() - size.width) / 2.0).round(),
                bounds.top() + ((bounds.height() - size.height) / 2.0).round(),
            );
            laid.paint(painter, origin, face_ink(cx, face, true), Antialias::Gray);
        }
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            cx.retry(self.kind.source.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(Text::message("dukui-image-retry"));
        // What its tooltip shows, as an element's `.tooltip` is read.
        node.set_description(self.kind.reason.clone());
        node.add_action(Action::Default);
    }
}
