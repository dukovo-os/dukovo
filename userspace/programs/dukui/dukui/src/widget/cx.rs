// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each of a widget's methods may do (section 22.3's table of
//! contexts): build and update say what changed, layout measures and
//! places the children, paint draws them, an event sends commands, and
//! accessibility reads the widget's bounds and its commands' labels.
//!
//! The contexts are the same for DukUI's own widgets and a custom one
//! (`custom`): the methods section 22.3 names are public with the
//! `unstable-widget-api` feature, and the rest stay the crate's. A custom
//! widget's [`EventCx`] names the commands it sends (`EventCx<C>`); DukUI's
//! own send commands of any group, each with its route (`EventCx<()>`).

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::CursorShape;
use dukui_render::color::Color;
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, Options, Shaper, TextStyle};
use dukui_tokens::Token;

use crate::access::Politeness;
use crate::clipboard::ClipboardData;
use crate::command::{AnyCommand, Commands, Route, label_message};
use crate::controls::look::{readable, text_options};
use crate::element::{Act, RunMark};
use crate::key::ElementKey;
use crate::keymap::{self, Keymap};
use crate::layout::{Align, Gap, Point, Rect, Size, Space};
use crate::modifiers::Modifiers;
use crate::reconcile::{Retained, Stashed};
use crate::render::Painter;
use crate::standard::Standard;
use crate::style::{ControlSize, Outline};
use crate::widget::Constraints;
use crate::window_tree::drawings::{Stamp, paint_or_repeat};
use crate::window_tree::env::{Direction, Env, Inherited, Under};
use crate::window_tree::paint::{self as painting, PaintWalk, Scrolls};
use crate::window_tree::pass::{self, Measure, Pass};
use crate::{Text, icon};

/// What must be done again for a node, or for a node below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Dirty {
    pub(crate) layout: bool,
    pub(crate) paint: bool,
    pub(crate) access: bool,
}

impl Dirty {
    /// Everything: a widget built for the first time.
    pub(crate) const ALL: Dirty = Dirty { layout: true, paint: true, access: true };

    pub(crate) fn merge(&mut self, other: Dirty) {
        self.layout |= other.layout;
        self.paint |= other.paint;
        self.access |= other.access;
    }
}

/// What building a widget reads: the window it is built in.
pub struct BuildCx<'a> {
    pub(crate) env: &'a Env,
    /// What the widget asks of the window as it first shows.
    pub(crate) effects: &'a mut Vec<Effect>,
}

impl BuildCx<'_> {
    /// Has the screen reader say `text` as the widget first shows, as
    /// soon as `politeness` says: what appears that a person who cannot
    /// see it would miss, such as an info bar's words.
    pub(crate) fn announce_as(&mut self, text: impl Into<Text>, politeness: Politeness) {
        self.effects.push(Effect::Announce(text.into(), politeness));
    }
}

/// What a widget taking a later view's element says changed, so only a
/// real change costs a layout, a paint or a new node for the screen reader.
pub struct UpdateCx<'a> {
    pub(crate) dirty: &'a mut Dirty,
    /// What the update asks of the window beyond a new look.
    pub(crate) effects: &'a mut Vec<Effect>,
    /// What the window's widgets read, for a control that reads its
    /// command's label and state as its element changes.
    pub(crate) env: &'a Env,
}

impl UpdateCx<'_> {
    /// Its size or its children's places may change: lay it out again,
    /// and paint and describe it again.
    pub fn relayout(&mut self) {
        *self.dirty = Dirty::ALL;
    }

    /// Its node of the accessibility tree changed: its value, its name, or
    /// the command it acts with.
    pub fn accessibility_changed(&mut self) {
        self.dirty.access = true;
    }

    /// It looks different, and is the same size.
    pub fn repaint(&mut self) {
        self.dirty.paint = true;
    }

    /// Has the screen reader say `text`, politely: what a new view shows
    /// that a person who cannot see it would miss, such as the error a
    /// field gains.
    pub(crate) fn announce(&mut self, text: impl Into<Text>) {
        self.announce_as(text, Politeness::Polite);
    }

    /// Has the screen reader say `text` as soon as `politeness` says: an
    /// error a new view shows interrupts what the reader is saying.
    pub(crate) fn announce_as(&mut self, text: impl Into<Text>, politeness: Politeness) {
        self.effects.push(Effect::Announce(text.into(), politeness));
    }
}

/// What laying out a widget's content reads and does: its children's
/// sizes under constraints, and their places.
///
/// A child is named by its place among the children the widget's element
/// was given, from 0.
pub struct LayoutCx<'a> {
    pub(crate) pass: &'a Pass<'a>,
    pub(crate) children: &'a mut [Retained],
    /// What the widget's content inherits.
    pub(crate) inherited: Inherited<'a>,
    pub(crate) modifiers: &'a Modifiers,
    /// Whether the children's places mirror, in a right-to-left region.
    pub(crate) mirrors: bool,
    /// The number of the widget's node, which it keeps while it lives.
    pub(crate) serial: u64,
}

impl LayoutCx<'_> {
    /// Whether the person reduces motion.
    pub(crate) fn reduces_motion(&self) -> bool {
        self.pass.env.reduce_motion
    }

    /// The number of the widget's node, which keys the work it waits on.
    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }

    pub(crate) fn len(&self) -> usize {
        self.children.len()
    }

    /// Child `index`'s size under `room`, which it meets. Asking again with
    /// the same constraints in one pass costs nothing.
    pub(crate) fn measure(&mut self, index: usize, room: Constraints) -> Size {
        self.measure_full(index, room).size
    }

    /// Child `index`'s size under `room`, with the size it wanted, which is
    /// larger when it cannot fit: what the stacks' overflow order reads.
    pub(crate) fn measure_full(&mut self, index: usize, room: Constraints) -> Measure {
        pass::measure(self.pass, &mut self.children[index], room, self.inherited)
    }

    /// Which layout pass this is: a widget laid out twice in one, as its
    /// parent tries a bar beside it, is asked with the same number.
    pub(crate) fn pass_number(&self) -> u64 {
        self.pass.number
    }

    /// Places child `index` at `origin`, from the widget's start corner, at
    /// `size`: a size it was measured at, or a smaller one, which clips it.
    /// A child not placed in a pass is not shown.
    pub(crate) fn place(&mut self, index: usize, origin: Point, size: Size) {
        pass::place(self.pass, &mut self.children[index], origin, size, self.inherited);
    }

    /// Where the first element within child `index`, which has its place,
    /// that `wanted` names is: from the widget's start corner, as the place
    /// of a child is given.
    pub(crate) fn place_within(
        &self,
        index: usize,
        wanted: impl Fn(&Modifiers) -> bool,
    ) -> Option<Rect> {
        let child = self.children.get(index)?;
        let outer = child.laid.relative;
        let around = self.inherited.direction;
        let mut place = pass::place_within(child, outer, around, &wanted)?;
        if around == Direction::RightToLeft {
            // Within the child, places count from its left edge.
            place.origin.x = outer.left() + outer.right() - place.right();
        }
        Some(place)
    }

    /// How many children the widget holds.
    #[cfg_attr(
        not(feature = "unstable-widget-api"),
        expect(dead_code, reason = "a custom widget's children are laid out through it")
    )]
    pub fn child_count(&self) -> usize {
        self.children.len()
    }

    /// Lays out child `child` within `room` and returns the size it takes,
    /// which meets `room`. Asking again with the same constraints in one
    /// pass costs nothing, and a widget asks under two at most.
    ///
    /// # Panics
    ///
    /// If the widget holds no child `child`; and in a debug build, when it
    /// asks the child under a third set of constraints in one layout, as
    /// a layout that measures a child again and again would cost the
    /// window a pass per ask.
    #[cfg_attr(
        not(feature = "unstable-widget-api"),
        expect(dead_code, reason = "a custom widget's children are laid out through it")
    )]
    pub fn layout_child(&mut self, child: usize, room: Constraints) -> Size {
        self.measure(child, room)
    }

    /// Places child `child` at `origin`, from the widget's top-left corner
    /// (its top-right one in a right-to-left region, as the window mirrors
    /// the places), at the size [`LayoutCx::layout_child`] last gave it in
    /// this layout. A child not laid out in this layout takes no room, and
    /// a child not placed does not show.
    ///
    /// # Panics
    ///
    /// If the widget holds no child `child`.
    #[cfg_attr(
        not(feature = "unstable-widget-api"),
        expect(dead_code, reason = "a custom widget's children are laid out through it")
    )]
    pub fn place_child(&mut self, child: usize, origin: Point) {
        let size = pass::last_measured(self.pass, &self.children[child]).unwrap_or_default();
        self.place(child, origin, size);
    }

    /// The side of an icon beside the controls of this region: 16 pixels
    /// beside small and regular controls, 24 beside large ones.
    pub fn icon_size(&self) -> f64 {
        icon::side(self.inherited.control_size)
    }

    /// The direction of this region, for a widget whose places in it are its
    /// own.
    #[must_use]
    pub fn direction(&self) -> Direction {
        self.inherited.direction
    }

    /// `text` in the person's language, for
    /// [`layout_text`](LayoutCx::layout_text): a widget is laid out again
    /// when the language or the formats change.
    #[must_use]
    pub fn words(&self, text: &Text) -> String {
        self.pass.env.translations.format(text)
    }

    /// `text` laid out in `style` for this region's direction and the
    /// person's language, wrapped at `width` when there is one: what a
    /// widget measures its text with, and draws with
    /// [`PaintCx::draw_text`].
    #[cfg_attr(
        not(feature = "unstable-widget-api"),
        expect(dead_code, reason = "a custom widget lays out its text through it")
    )]
    pub fn layout_text(&self, text: &str, style: &TextStyle, width: Option<f64>) -> TextLayout {
        TextLayout::within(self.pass.env, self.inherited.direction, (text, style, width))
    }

    /// The modifiers of child `index`: its lengths and its alignment.
    pub(crate) fn child(&self, index: usize) -> &Modifiers {
        &self.children[index].modifiers
    }

    /// Whether child `index` stands for nothing, so it takes no gap either.
    pub(crate) fn is_nothing(&self, index: usize) -> bool {
        self.children[index].is_nothing()
    }

    /// Where child `index`'s first line of text sits, from its top, as it
    /// was last laid out, for a widget that aligns its children by their
    /// baselines.
    ///
    /// # Panics
    ///
    /// If the widget holds no child `index`.
    pub fn child_baseline(&self, index: usize) -> Option<f64> {
        pass::baseline(&self.children[index])
    }

    /// Where child `index` placed its own children in this layout: the
    /// top of each, from its top, in order.
    pub(crate) fn child_rows(&self, index: usize) -> Vec<f64> {
        let child = &self.children[index];
        child
            .children
            .iter()
            .filter(|row| row.laid.placed)
            .map(|row| row.laid.relative.top())
            .collect()
    }

    /// Where child `index` placed its own children in this layout: from
    /// where to where each is across, from its start, in order.
    pub(crate) fn child_columns(&self, index: usize) -> Vec<(f64, f64)> {
        let shown = self.children[index].children.iter().filter(|child| child.laid.placed);
        shown.map(|child| (child.laid.relative.left(), child.laid.relative.right())).collect()
    }

    /// The value `.layout_data(..)` gave child `index`.
    pub(crate) fn data(&self, index: usize) -> Option<&dyn Any> {
        let data = self.children[index].modifiers.layout_data.as_ref()?;
        Some(&*data.0)
    }

    /// Where the node at `path` under this widget is, across from the corner
    /// reading starts at, once its child on the way there is placed.
    pub(crate) fn place_below(&self, path: &[usize]) -> Option<Rect> {
        let (&first, rest) = path.split_first()?;
        let mut node = self.children.get(first).filter(|child| child.laid.placed)?;
        let mut origin = node.laid.relative.origin;
        for &index in rest {
            let padding = node.laid.padding;
            node = node.children.get(index).filter(|child| child.laid.placed)?;
            let inner = node.laid.relative.origin;
            origin =
                Point::new(origin.x + padding.start + inner.x, origin.y + padding.top + inner.y);
        }
        Some(Rect::new(origin, node.laid.relative.size))
    }

    /// The size of the spacing token `space` in this region, in logical
    /// pixels.
    pub fn space(&self, space: Space) -> f64 {
        space.px(self.inherited.tokens)
    }

    /// The widget's own `.spacing(..)`, or `default`.
    pub(crate) fn spacing(&self, default: Space) -> f64 {
        self.modifiers.spacing.unwrap_or(Gap::Space(default)).px(self.inherited.tokens)
    }

    /// The widget's own `.spacing(..)`, if it says one.
    pub(crate) fn said_spacing(&self) -> Option<f64> {
        self.modifiers.spacing.map(|gap| gap.px(self.inherited.tokens))
    }

    /// The widget's own `.line_spacing(..)`, or `default`.
    pub(crate) fn line_spacing(&self, default: Space) -> f64 {
        self.modifiers.line_spacing.unwrap_or(Gap::Space(default)).px(self.inherited.tokens)
    }

    /// The widget's own `.align(..)`, or `default`.
    pub(crate) fn align(&self, default: Align) -> Align {
        self.modifiers.align.unwrap_or(default)
    }

    /// The device pixels a logical pixel is, for a widget that aligns its
    /// lines to whole pixels.
    pub fn scale(&self) -> f64 {
        self.pass.env.device_scale()
    }

    pub(crate) fn env(&self) -> &Env {
        self.pass.env
    }

    pub(crate) fn shaper(&self) -> &Shaper {
        &self.pass.env.shaper
    }

    /// The size of the controls in this region.
    pub(crate) fn control_size(&self) -> ControlSize {
        self.inherited.control_size
    }

    /// Keeps the children where the widget places them in a right-to-left
    /// region too, as a layout whose `mirrors` is false asks.
    pub(crate) fn keep_places(&mut self) {
        self.mirrors = false;
    }
}

/// Text laid out by DukUI, measured before it is drawn (section 22.1): its
/// size and baseline, so a label can be centered or kept from overlapping,
/// the character under a point and where a caret goes. Sizes and places
/// are in logical pixels from the text's top-left corner.
#[derive(Clone, Debug)]
pub struct TextLayout {
    laid: Arc<Laid>,
}

impl TextLayout {
    /// `text` in its style, wrapped at its width when it has one, set as
    /// `options` say for `scale` device pixels a logical pixel.
    pub(crate) fn new(
        shaper: &Shaper,
        options: &Options,
        scale: f64,
        (text, style, width): (&str, &TextStyle, Option<f64>),
    ) -> TextLayout {
        let width = width.filter(|width| width.is_finite() && *width >= 0.0);
        TextLayout { laid: shaper.layout(text, style, options, width, scale) }
    }

    /// `text` as a widget of a region that reads in `direction` sets it.
    fn within(
        env: &Env,
        direction: Direction,
        text: (&str, &TextStyle, Option<f64>),
    ) -> TextLayout {
        let options = text_options(env, direction, &Options::default());
        TextLayout::new(&env.shaper, &options, env.device_scale(), text)
    }

    /// Draws it with its top-left corner at `at`, in `color`.
    pub(crate) fn paint(&self, painter: &mut Painter<'_>, at: Point, color: Color) {
        self.laid.paint(painter, at, color, Antialias::Gray);
    }

    /// How wide the text is: its widest line.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.laid.size().width
    }

    /// How tall the text is: all its lines.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.laid.size().height
    }

    /// Where its first line's baseline is, from its top.
    #[must_use]
    pub fn baseline(&self) -> f64 {
        self.laid.first_baseline()
    }

    /// How many lines it was laid out in.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.laid.lines().len()
    }

    /// The character under `point`: the byte offset in the text where it
    /// starts, or none where no character is drawn.
    #[must_use]
    pub fn hit_test(&self, point: Point) -> Option<usize> {
        let mut start = 0;
        for end in self.laid.character_ends() {
            if self.laid.range_rects(start..end).iter().any(|rect| rect.contains(point)) {
                return Some(start);
            }
            start = end;
        }
        None
    }

    /// Where a caret before the character at byte `index` is drawn, a
    /// logical pixel wide and its line's height; at the text's end, after
    /// its last character. An index inside a character is taken to the
    /// character's start.
    #[must_use]
    pub fn caret_rect(&self, index: usize) -> Rect {
        let ends = self.laid.character_ends();
        let mut start = 0;
        let mut found = None;
        for &end in &ends {
            if index < end {
                found = Some((start..end, true));
                break;
            }
            found = Some((start..end, false));
            start = end;
        }
        let rtl = self.laid.right_to_left();
        let edge = |rect: &Rect, before: bool| {
            if before != rtl { rect.left() } else { rect.right() }
        };
        let caret = found.and_then(|(range, before)| {
            let rect = *self.laid.range_rects(range).first()?;
            Some(Rect::new(
                Point::new(edge(&rect, before), rect.top()),
                Size::new(1.0, rect.height()),
            ))
        });
        caret.unwrap_or_else(|| {
            let height = self.laid.lines().first().map_or(self.height(), |line| line.height);
            let x = if rtl { self.width() } else { 0.0 };
            Rect::new(Point::new(x, 0.0), Size::new(1.0, height))
        })
    }
}

/// What painting a widget reads, and its children's painting.
///
/// A widget draws in the window's logical pixels, within
/// [`PaintCx::bounds`]; the standard looks (`control`, `item`, `field` and
/// `focus_ring`) follow the theme, the desktop style and high contrast.
pub struct PaintCx<'a> {
    pub(crate) walk: &'a PaintWalk<'a>,
    pub(crate) children: &'a [Retained],
    /// The children its kind keeps out of the view (`ElementKind::keeps`).
    pub(crate) stash: &'a [Stashed],
    /// Where the widget draws, in the window, on device pixels.
    pub(crate) bounds: Rect,
    /// Where the whole element is: its bounds and the padding around them.
    pub(crate) edges: Rect,
    pub(crate) inherited: Inherited<'a>,
    /// Whether the focus ring is drawn around the widget.
    pub(crate) ringed: bool,
    /// The number of the widget's node, which it keeps while it lives.
    pub(crate) serial: u64,
}

impl PaintCx<'_> {
    /// Where the widget draws, in the window's logical pixels: the place
    /// its layout gave it, inside its padding.
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Where the whole element is: its bounds and the padding around them,
    /// which a widget that is a ground for its content fills, as its shadow
    /// and its clip follow the same edges.
    pub(crate) fn edges(&self) -> Rect {
        self.edges
    }

    /// The device pixels a logical pixel.
    pub(crate) fn scale(&self) -> f64 {
        self.walk.env.device_scale()
    }

    /// The number of the widget's node, which keys the layers it draws.
    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }

    /// Paints the widget's scrolling content: `layered` into a layer of
    /// its own, when the window draws scrolling content so, or `flat` into
    /// the window's scene, as while something is drawn over the widget,
    /// which its layer would hide.
    ///
    /// A scroll or a list among the children draws into the same scene
    /// either way: a layer of its own would sit in the window at the place
    /// it has before this widget's scroll moves it.
    pub(crate) fn scrolling(
        &self,
        painter: &mut Painter<'_>,
        layered: impl FnOnce(&PaintCx<'_>, &mut Painter<'_>, &Scrolls),
        flat: impl FnOnce(&PaintCx<'_>, &mut Painter<'_>),
    ) {
        let layers = self.walk.layers.filter(|layers| !layers.flat(self.serial, self.bounds));
        let walk = PaintWalk { layers: None, raised: None, over: layers, ..*self.walk };
        let cx = PaintCx { walk: &walk, ..*self };
        match layers {
            Some(layers) => layered(&cx, painter, layers),
            None => flat(&cx, painter),
        }
    }

    /// Whether the focus ring is drawn around the widget, which the widget
    /// does with [`PaintCx::focus_ring`]: it has the keyboard's focus, and
    /// the person uses the keyboard.
    #[must_use]
    pub fn ringed(&self) -> bool {
        self.ringed
    }

    /// Whether the person reduces transparency: a translucent ground is
    /// drawn solid.
    #[must_use]
    pub fn reduce_transparency(&self) -> bool {
        self.walk.env.reduce_transparency
    }

    /// The window color, for the desktop's panels.
    #[cfg(any(test, feature = "shell"))]
    pub(crate) fn window_color(&self) -> dukui_platform::WindowColor {
        self.walk.env.window_color
    }

    /// The color of `token` in this region's scheme, which follows the
    /// person's scheme and high contrast.
    pub fn color(&self, token: Token) -> Color {
        painting::color(self.inherited.tokens.color(token))
    }

    /// The color for words of `token`, and for lines like them, that the
    /// widget draws over whatever is behind it: the token's own, on a
    /// prominent button that of the button's words, and on a selected item
    /// one that reads there. In high contrast that is the color for words on
    /// the accent, which is the ground; else it is the token's, as much
    /// lighter or darker as reading it takes, so that a caption stays fainter
    /// than its row's title. What a widget draws on a ground of its own is in
    /// [`PaintCx::color`].
    pub fn ink(&self, token: Token) -> Color {
        match self.inherited.under {
            Under::Region => self.color(token),
            Under::Highlight => self.color_named("button.prominent.text"),
            Under::Selected if self.high_contrast() => self.color(Token::OnAccent),
            Under::Selected => readable(self.color(token), self.color_named("selection")),
        }
    }

    /// The color of the color token `name` in this region's scheme.
    pub(crate) fn color_named(&self, name: &str) -> Color {
        painting::color_named(self.inherited.tokens, name)
    }

    /// Which way this region reads, for a widget whose parts run the way
    /// its text does.
    pub fn direction(&self) -> Direction {
        self.inherited.direction
    }

    /// Whether the context menu of the nearest element around that has one is
    /// open.
    pub(crate) fn menu_is_open(&self) -> bool {
        self.inherited.menu_open
    }

    /// Where in the window the press was that opened that menu; none while it
    /// is closed, and for one that a key or the reader opened.
    pub(crate) fn menu_press(&self) -> Option<Point> {
        self.inherited.menu_press.filter(|_| self.inherited.menu_open)
    }

    /// `text` laid out as [`LayoutCx::layout_text`] lays it out, for a
    /// widget or a canvas that measures its text where it draws.
    pub fn layout_text(&self, text: &str, style: &TextStyle, width: Option<f64>) -> TextLayout {
        TextLayout::within(self.walk.env, self.inherited.direction, (text, style, width))
    }

    /// Draws `layout` with its top-left corner at `at`, in the window's
    /// logical pixels, in `color`: `cx.color(Token::Text)` for the theme's
    /// text color, which follows the scheme.
    #[cfg_attr(
        not(feature = "unstable-widget-api"),
        expect(clippy::unused_self, reason = "a method of the context, beside `layout_text`")
    )]
    pub fn draw_text(
        &self,
        painter: &mut Painter<'_>,
        layout: &TextLayout,
        at: Point,
        color: Color,
    ) {
        layout.paint(painter, at, color);
    }

    pub(crate) fn len(&self) -> usize {
        self.children.len()
    }

    /// Where child `index` is in the window, if there is one and the last
    /// layout placed it.
    pub(crate) fn child_place(&self, index: usize) -> Option<Rect> {
        let child = self.children.get(index)?;
        child.laid.placed.then_some(child.place)
    }

    /// The outline that child `index` is clipped to, as a card is to its round
    /// corners, if it has one.
    pub(crate) fn child_outline(&self, index: usize) -> Option<Outline> {
        self.children.get(index)?.modifiers.clip
    }

    /// Paints every child placed in the last layout, in order, so later
    /// children are drawn over earlier ones.
    pub(crate) fn paint_children(&self, painter: &mut Painter<'_>) {
        for index in 0..self.children.len() {
            self.paint_child(index, painter);
        }
    }

    /// Paints every child as [`PaintCx::paint_children`] does, for children
    /// that stand beside one another: all their shadows first, so that none
    /// lies on a neighbor's face.
    pub(crate) fn paint_side_by_side(&self, painter: &mut Painter<'_>) {
        for child in self.children {
            painting::cast_shadow(self.walk, child, painter, self.inherited);
        }
        self.paint_children(painter);
    }

    /// Draws the shadows of what the cells of a grid's row `index` hold,
    /// before any row is painted.
    pub(crate) fn cast_shadows_in(&self, index: usize, painter: &mut Painter<'_>) {
        for held in self.children[index].children.iter().filter_map(|cell| cell.children.first()) {
            painting::cast_shadow(self.walk, held, painter, self.inherited);
        }
    }

    /// Draws the shadow of child `index`, if that is not drawn yet.
    pub(crate) fn cast_shadow(&self, index: usize, painter: &mut Painter<'_>) {
        painting::cast_shadow(self.walk, &self.children[index], painter, self.inherited);
    }

    /// Draws `draw` over the widget's scroll layer, within `area` of the
    /// window: what the widget draws into `painter` is under the rows it
    /// drew into that layer. It is called after the layer was made. Where
    /// the widget has no layer, `draw` goes into `painter`. `serial` is the
    /// number of the node drawn so, which keys its layer.
    pub(crate) fn paint_over(
        &self,
        painter: &mut Painter<'_>,
        over: (u64, Rect),
        draw: impl FnOnce(&mut Painter<'_>),
    ) {
        match self.walk.over {
            Some(scrolls) => scrolls.push_over(self.scale(), over, draw),
            None => draw(painter),
        }
    }

    /// The layout data of child `index`, which its parent reads.
    pub(crate) fn data(&self, index: usize) -> Option<&dyn Any> {
        let data = self.children[index].modifiers.layout_data.as_ref()?;
        Some(&*data.0)
    }

    /// The number of child `index`'s node.
    pub(crate) fn child_serial(&self, index: usize) -> u64 {
        self.children[index].serial
    }

    /// Whether child `index`, or a child leaving from it, still moves at
    /// the time the window is drawn for, as a page sliding in does.
    pub(crate) fn moving(&self, index: usize) -> bool {
        self.children.get(index).is_some_and(|child| self.walk.motion.moving(child))
    }

    /// Paints the child kept out of the view with `key`, at the place and
    /// size it had when it left, as a page stack draws the page below the
    /// one sliding in. Nothing when no child is kept with that key.
    pub(crate) fn paint_stashed(&self, key: &ElementKey, painter: &mut Painter<'_>) {
        if let Some(stashed) = self.stash.iter().find(|stashed| stashed.key == *key) {
            painting::paint_node(self.walk, &stashed.node, painter, self.inherited);
        }
    }

    /// Paints child `index`, with what its modifiers draw around it, if
    /// the last layout placed it.
    ///
    /// # Panics
    ///
    /// If the widget holds no child `index`.
    pub fn paint_child(&self, index: usize, painter: &mut Painter<'_>) {
        let child = &self.children[index];
        if child.laid.placed {
            painting::paint_node(self.walk, child, painter, self.inherited);
        }
    }

    /// Paints child `index` as [`PaintCx::paint_child`] does, on an item's
    /// ground, which the widget drew before with [`PaintCx::item`]: the
    /// words on a `selected` one are in the color that reads on it
    /// ([`PaintCx::ink`]).
    ///
    /// # Panics
    ///
    /// If the widget holds no child `index`.
    pub fn paint_child_of_item(&self, index: usize, selected: bool, painter: &mut Painter<'_>) {
        PaintCx { inherited: self.inherited.on_item(selected), ..*self }
            .paint_child(index, painter);
    }

    /// Paints every child as [`PaintCx::paint_child_of_item`] does.
    pub(crate) fn paint_children_of_item(&self, selected: bool, painter: &mut Painter<'_>) {
        for index in 0..self.children.len() {
            self.paint_child_of_item(index, selected, painter);
        }
    }

    /// Paints every child on the theme's highlight, which the widget drew
    /// before.
    pub(crate) fn paint_children_on_highlight(&self, painter: &mut Painter<'_>) {
        let inherited = Inherited { under: Under::Highlight, ..self.inherited };
        PaintCx { inherited, ..*self }.paint_children(painter);
    }

    /// Paints every child on a pane of the widget's own, which it drew
    /// before: a selected item's ground is not behind them.
    pub(crate) fn paint_children_on_pane(&self, painter: &mut Painter<'_>) {
        let inherited = Inherited { under: Under::Region, ..self.inherited };
        PaintCx { inherited, ..*self }.paint_children(painter);
    }

    /// Paints every child of an element whose context menu is `open` or not,
    /// and was opened by a press at `press` in the window.
    pub(crate) fn paint_children_with_menu(
        &self,
        open: bool,
        press: Option<Point>,
        painter: &mut Painter<'_>,
    ) {
        let inherited = Inherited { menu_open: open, menu_press: press, ..self.inherited };
        PaintCx { inherited, ..*self }.paint_children(painter);
    }

    /// Calls `draw` to draw `stamp` at `place`, or draws again what an
    /// element of that size drew for it before in this frame.
    pub(crate) fn stamp(
        &self,
        stamp: Stamp,
        place: Rect,
        painter: &mut Painter<'_>,
        draw: impl FnOnce(&mut Painter<'_>),
    ) {
        match self.walk.stamps {
            Some(stamps) => stamps.draw(stamp, place, painter, draw),
            None => draw(painter),
        }
    }

    /// Paints child `index` as [`PaintCx::paint_child_of_item`] does, or
    /// draws again what it drew before, while nothing in it changes: what
    /// the items of a list hold, most of which stay as they are when the
    /// list is painted.
    pub(crate) fn repeat_child_of_item(
        &self,
        index: usize,
        selected: bool,
        painter: &mut Painter<'_>,
    ) {
        let place = self.children[index].place;
        self.repeat_part_of_item(index, selected, place, painter);
    }

    /// Paints of child `index` what lies in `part` of the window, as
    /// [`PaintCx::repeat_child_of_item`] paints all of it.
    pub(crate) fn repeat_part_of_item(
        &self,
        index: usize,
        selected: bool,
        part: Rect,
        painter: &mut Painter<'_>,
    ) {
        let child = &self.children[index];
        if child.laid.placed {
            let inherited = self.inherited.on_item(selected);
            paint_or_repeat(self.walk, (child, part), painter, inherited);
        }
    }
}

/// How the draft of an item's name in the field that renames it ended. The
/// new name is none where the draft holds the name the item has.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DraftEnd {
    /// With Enter.
    Enter(Option<String>),
    /// With the focus leaving the field.
    Leaving(Option<String>),
    /// With Tab, to go on with the next item, or `back` to the one before.
    Tab { name: Option<String>, back: bool },
    /// With Escape, which drops it.
    Escape,
}

/// What a widget's event asks of the window beyond its commands, which
/// the window's host carries out after the event: a text control's
/// clipboard, its primary selection and what it has the reader say, and
/// the end of a list row's renaming.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    /// Put this on the clipboard, as the person's copy or cut.
    Copy(ClipboardData),
    /// Open this outside the app: a link in a text, which the person
    /// followed.
    OpenUrl(crate::Url),
    /// Read the clipboard's text, which comes back to the widget as
    /// [`Event::Pasted`](crate::widget::Event::Pasted).
    Paste,
    /// Keep this color as one the person used.
    ColorUsed(crate::style::Color),
    /// Have the person pick a color from the screen for what this names,
    /// which comes back to the widget as a command of its own popup.
    PickColor(crate::Text),
    /// Open the chooser this asks for. What the person chose comes back to
    /// the widget as a command of its own
    /// ([`Event::Own`](crate::widget::Event::Own)); a cancel does not.
    Choose(crate::runtime::Ask),
    /// Look, off the UI thread, whether this file is there and is a folder,
    /// which comes back to the widget in the same way.
    LookAt(crate::FileRef),
    /// Offer this as the primary selection, which a middle click pastes
    /// in another program; none takes the offer back.
    PrimarySelection(Option<String>),
    /// Have the screen reader say this, as soon as the politeness says.
    Announce(Text, Politeness),
    /// The draft in the field of an item being renamed ended (`.edit_row`).
    DraftEnded(DraftEnd),
    /// The draft in the field of an item being renamed holds another text.
    DraftChanged(String),
    /// The person answered the question a `confirm` command asked: `true`
    /// runs the command, `false` drops it.
    Confirmed(bool),
    /// The person pressed the button of the bar at the window's foot.
    BarPressed,
    /// The person pressed the bar's close mark.
    BarClosed,
    /// The person pressed a button of a notice of DukUI's.
    NoticeAnswered(crate::host::NoticeAnswer),
    /// A menu item chose a standard command, which goes to the nearest
    /// offer once the menu has closed and the focus is back.
    Standard(Standard),
    /// A menu item asks for the hover card of the element at this path of
    /// the view, once the menu has closed and the focus is back.
    Details(Vec<usize>),
    /// The person asks for the hover card of the part of the widget that
    /// their cursor is on.
    OwnDetails,
    /// A widget takes the keyboard's place.
    FocusSelf,
    /// A menu moves the keyboard's place to its child with this index.
    FocusChild(usize),
    /// A menu item moves the keyboard's place to the item of its menu with
    /// this index.
    FocusSibling(usize),
    /// A menu runs its child with this index.
    ActivateChild(usize),
    /// A list has the part of its row at this path, from its children down,
    /// open what the row stands for, or close it.
    FoldRow(Vec<usize>, bool),
    /// A menu asks the bar it hangs from for the menu this many places
    /// along.
    StepBar(isize),
    /// Load this picture again, as a failed picture's retry button asks.
    Retry(crate::image::ImageSource),
    /// The person moves, maximizes or asks the menu of the window in the
    /// title bar's content.
    Title(crate::host::TitleAct),
    /// Build the window's view again: what it reads changed outside the
    /// app's state, as a command bar's layout does.
    ViewDue,
    /// A page stack shows another page. While the focus is in the stack,
    /// it goes to the widget that had it in the page keyed `back` when
    /// that page left, or else to the stop marked `.initial_focus()` in
    /// the page shown, or else to the first stop at or after its child
    /// `content`. When the focus does not land in the page, the screen
    /// reader hears `title`.
    FocusPage {
        /// The key of the page the stack returns to, none for a new page.
        back: Option<ElementKey>,
        /// The index of the shown page's child that holds its content,
        /// after the header.
        content: usize,
        /// The title of the page shown, none when the stack shows none.
        title: Option<Text>,
    },
    /// The window does with this key what it does with one that no widget
    /// captures.
    KeyBack(dukui_platform::KeyEvent),
    /// The focus goes to the next stop, or to the one before.
    LeaveFocus {
        /// To the one before.
        backward: bool,
    },
    /// A command from the widget in a chain that something else than the
    /// person began.
    SendAs(crate::Origin, Act),
    /// Open the menu around the widget at this point of its.
    OpenMenu(Point),
    /// The page that the widget shows calls the app over the bridge.
    PageCalls(crate::web::PageCall),
    /// The person drags something out of the widget.
    BeginDrag(crate::drag::Begun),
    /// The target of the drag over the window answers something else now.
    DragAsksAgain,
}

/// What a widget handling an event may do: send commands of `C`, the
/// group its element was made with, and ask for a new look.
///
/// DukUI's own widgets leave `C` out: they send commands of any group,
/// each with where it goes.
pub struct EventCx<'a, C = ()> {
    /// The widget's size, from the top-left corner its event's positions
    /// are measured from.
    pub(crate) size: Size,
    pub(crate) direction: Direction,
    pub(crate) sent: &'a mut Vec<Act>,
    pub(crate) effects: &'a mut Vec<Effect>,
    pub(crate) dirty: &'a mut Dirty,
    pub(crate) cursor: &'a mut Option<CursorShape>,
    /// The app's clock, from the time the app started.
    pub(crate) now: Duration,
    /// Whether the person reduces motion.
    pub(crate) reduce_motion: bool,
    /// Whether the focus ring shows as the event comes.
    pub(crate) ring_shown: bool,
    /// The path, from this widget's children down, of the widget the
    /// event was meant for, when the event comes up to this widget from
    /// inside it.
    pub(crate) below: &'a [usize],
    /// Where the widget `below` leads to is, from this widget's top-left
    /// corner; none when the event was meant for this widget.
    pub(crate) target: Option<Rect>,
    /// Where the widget that this one asked for (`AnyWidget::seeks`) is,
    /// from this widget's top-left corner.
    pub(crate) sought: Option<Rect>,
    /// The path of the part that opens and closes the row this widget asked
    /// about (`AnyWidget::seeks_fold`), from its children down, and whether
    /// that is open.
    pub(crate) fold: Option<(&'a [usize], bool)>,
    /// The key of the widget's part the event is for, as the reader's
    /// action on a part's node is.
    pub(crate) part: Option<u64>,
    /// Where a custom widget's commands go, from the view its element is
    /// in.
    pub(crate) route: Route,
    pub(crate) _commands: PhantomData<fn(C)>,
}

impl EventCx<'_> {
    /// This context, for a custom widget whose commands are `C` and go
    /// where `route` says.
    pub(crate) fn sending<C>(&mut self, route: Route) -> EventCx<'_, C> {
        EventCx {
            size: self.size,
            direction: self.direction,
            sent: &mut *self.sent,
            effects: &mut *self.effects,
            dirty: &mut *self.dirty,
            cursor: &mut *self.cursor,
            now: self.now,
            reduce_motion: self.reduce_motion,
            ring_shown: self.ring_shown,
            below: self.below,
            target: self.target,
            sought: self.sought,
            fold: self.fold,
            part: self.part,
            route,
            _commands: PhantomData,
        }
    }

    /// Sends `act`'s command where its route says, after the event.
    pub(crate) fn send(&mut self, act: Act) {
        self.sent.push(act);
    }

    /// Sends `act`'s command as `send` does, if what receives it says that it
    /// can run, and tells the person why it cannot otherwise: for a command
    /// of which the widget could not ask ahead.
    pub(crate) fn send_unasked(&mut self, act: Act) {
        self.sent.push(Act { unasked: true, ..act });
    }

    /// Sends `act`'s command as `send` does, as the person's
    /// edit of the value the widget shows, whose undo steps merge while
    /// the person keeps editing.
    pub(crate) fn send_edit(&mut self, act: Act) {
        self.sent.push(Act { edit: true, ..act });
    }

    /// Sends `act`'s command as `send` does, as the person's
    /// edit of the text the widget shows, which `mark` says the editing
    /// core made: the edits of one run of typing, deleting or composing
    /// in the widget make one undo step, named by the kind of the edit
    /// that began it (section 9.10).
    pub(crate) fn send_text_edit(&mut self, act: Act, mark: RunMark) {
        self.sent.push(Act { edit: true, run: Some(mark), ..act });
    }
}

impl<C: Commands> EventCx<'_, C> {
    /// Sends `command` after the event, to the component or the model it
    /// belongs to, as a control of the catalog sends its own: a value
    /// widget sends its element's command with the new value in its value
    /// field (`command.with_value(new)`).
    pub fn send(&mut self, command: C) {
        let command: Rc<dyn AnyCommand> = Rc::new(command);
        self.sent.push(Act::new(command, self.route));
    }
}

impl<C> EventCx<'_, C> {
    /// Has the pointer show as `shape` while it is over the widget: the
    /// deepest widget under the pointer that names a shape has its way,
    /// and the arrow shows where none does.
    pub fn set_cursor(&mut self, shape: CursorShape) {
        self.cursor.get_or_insert(shape);
    }

    /// Puts `data` on the clipboard, as the person's copy or cut. It is
    /// carried out only when the person's own input a moment before led
    /// to it, as windowd asks of every copy.
    pub(crate) fn copy(&mut self, data: ClipboardData) {
        self.effects.push(Effect::Copy(data));
    }

    /// Opens `url` outside the app, where the person followed a link that
    /// the widget shows. The address is one that the person can see first.
    pub(crate) fn open_url(&mut self, url: crate::Url) {
        self.effects.push(Effect::OpenUrl(url));
    }

    /// Asks for the clipboard's text, which comes back to this widget as
    /// [`Event::Pasted`](crate::widget::Event::Pasted) once it is read:
    /// the program that holds the clipboard may be slow, so it is read
    /// off the UI thread. It is read only when the person's own input a
    /// moment before led to it, and nothing comes back when it is not or
    /// when the clipboard holds no text.
    pub(crate) fn paste(&mut self) {
        self.effects.push(Effect::Paste);
    }

    /// Offers `text`, the person's selection, as the primary selection,
    /// which a middle click pastes, or takes the offer back with `None`.
    /// A field that holds a secret never offers its text.
    pub fn set_primary_selection(&mut self, text: Option<String>) {
        self.effects.push(Effect::PrimarySelection(text));
    }

    /// Has the screen reader say `text`, politely: what an edit did that
    /// does not show where the person's reader is, such as "Copied".
    pub(crate) fn announce(&mut self, text: impl Into<Text>) {
        self.effects.push(Effect::Announce(text.into(), Politeness::Polite));
    }

    /// Has the window carry out `effect` once the event is handled.
    pub(crate) fn effect(&mut self, effect: Effect) {
        self.effects.push(effect);
    }

    /// Has the window do with `key`, which the widget captured, what it does
    /// with one that no widget captures.
    pub(crate) fn give_back(&mut self, key: dukui_platform::KeyEvent) {
        self.effects.push(Effect::KeyBack(key));
    }

    /// Moves the focus on from this widget as Tab does, or with `backward`
    /// as Shift and Tab.
    pub(crate) fn leave_focus(&mut self, backward: bool) {
        self.effects.push(Effect::LeaveFocus { backward });
    }

    /// Sends `act` in a chain that `origin` began, and not the person.
    pub(crate) fn send_as(&mut self, origin: crate::Origin, act: Act) {
        self.effects.push(Effect::SendAs(origin, act));
    }

    /// Opens the menu that is around this widget at the point `at` of the
    /// widget's, for one that knows only a while after the press that a menu
    /// is wanted.
    pub(crate) fn open_menu(&mut self, at: Point) {
        self.effects.push(Effect::OpenMenu(at));
    }

    /// Has the person drag `drag` out of this widget, on which their press
    /// is.
    pub(crate) fn begin_drag(&mut self, drag: crate::drag::Begun) {
        self.effects.push(Effect::BeginDrag(drag));
    }

    /// Has the drag that is over the window ask its target again, whose
    /// answer changed by itself.
    pub(crate) fn drag_asks_again(&mut self) {
        self.effects.push(Effect::DragAsksAgain);
    }

    /// Has the component whose view shows this widget hear what its page
    /// calls.
    pub(crate) fn page_calls(&mut self, call: crate::web::PageCall) {
        self.effects.push(Effect::PageCalls(call));
    }

    /// Has the window's view built again, as a change the view reads that
    /// came from no command asks: a command bar's children follow the
    /// layout the person arranged.
    pub(crate) fn view_due(&mut self) {
        self.effects.push(Effect::ViewDue);
    }

    /// Where the widget that this one asked for (`AnyWidget::seeks`) is,
    /// from this widget's top-left corner.
    pub(crate) fn sought(&self) -> Option<Rect> {
        self.sought
    }

    /// Whether the part of the row that this widget asked about
    /// (`AnyWidget::seeks_fold`) is open; none where the row has no such
    /// part.
    pub(crate) fn row_fold(&self) -> Option<bool> {
        self.fold.map(|(_, open)| open)
    }

    /// Has that part open, or close.
    pub(crate) fn fold_row(&mut self, open: bool) {
        if let Some((path, _)) = self.fold {
            self.effects.push(Effect::FoldRow(path.to_vec(), open));
        }
    }

    /// The app's clock when the event came, from the time the app
    /// started: what the editing core times a pause in typing by.
    pub(crate) fn now(&self) -> Duration {
        self.now
    }

    /// The widget's size, from the top-left corner its event's positions
    /// are measured from.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// Which way the widget's region reads, which the arrow keys follow
    /// ([`KeyEvent::is_forward`](crate::widget::KeyEvent::is_forward)).
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// The part the event is for: the key the widget gave the part's node
    /// (`access::Node::add_part`) when the screen reader acts on that
    /// node, and none otherwise.
    pub fn part(&self) -> Option<u64> {
        self.part
    }

    /// The child the event comes up through: the one that holds the
    /// widget the event was meant for, as a screen reader's action on a
    /// list's row reaches the list. None when it was meant for this widget.
    pub(crate) fn via_child(&self) -> Option<usize> {
        self.below.first().copied()
    }

    /// The path, from this widget's children down, of the widget the event
    /// was meant for, as the text a press on a list's row landed on: empty
    /// when it was meant for this widget.
    pub(crate) fn via(&self) -> &[usize] {
        self.below
    }

    /// Where the widget the event was meant for is, from this widget's
    /// top-left corner, when it comes up from inside: a context menu
    /// asked by key opens at the row that has the focus.
    pub(crate) fn target(&self) -> Option<Rect> {
        self.target
    }

    /// Ends the draft of the item's name whose field this is.
    pub(crate) fn end_draft(&mut self, end: DraftEnd) {
        self.effects.push(Effect::DraftEnded(end));
    }

    /// Has the list say what is wrong with `text`, which the draft of an
    /// item's name in this field now holds.
    pub(crate) fn draft_changed(&mut self, text: String) {
        self.effects.push(Effect::DraftChanged(text));
    }

    /// Has the nearest offer of the standard command `standard` run,
    /// once the menu this widget is in has closed.
    pub(crate) fn standard(&mut self, standard: Standard) {
        self.effects.push(Effect::Standard(standard));
    }

    /// Opens the hover card of the element at `path`, once the menu this
    /// widget is in has closed.
    pub(crate) fn show_details(&mut self, path: Vec<usize>) {
        self.effects.push(Effect::Details(path));
    }

    /// Opens the card of the part of this widget that
    /// [`AnyWidget::part_card`](super::AnyWidget::part_card) gives after the
    /// next layout, if any.
    pub(crate) fn show_own_details(&mut self) {
        self.effects.push(Effect::OwnDetails);
    }

    /// Moves the keyboard's place to this widget, which a finger or a
    /// screen reader's action does not do.
    pub(crate) fn focus_self(&mut self) {
        self.effects.push(Effect::FocusSelf);
    }

    /// Moves the keyboard's place to this widget's child `index`.
    pub(crate) fn focus_child(&mut self, index: usize) {
        self.effects.push(Effect::FocusChild(index));
    }

    /// Moves the keyboard's place to the widget beside this one under the
    /// same parent, at `index`.
    pub(crate) fn focus_sibling(&mut self, index: usize) {
        self.effects.push(Effect::FocusSibling(index));
    }

    /// Runs this widget's child `index`, as Enter on it would.
    pub(crate) fn activate_child(&mut self, index: usize) {
        self.effects.push(Effect::ActivateChild(index));
    }

    /// Asks the menu bar this menu hangs from for the menu `by` places
    /// along.
    pub(crate) fn step_bar(&mut self, by: isize) {
        self.effects.push(Effect::StepBar(by));
    }

    /// Has the window load `source` again, the picture that failed.
    pub(crate) fn retry(&mut self, source: crate::image::ImageSource) {
        self.effects.push(Effect::Retry(source));
    }

    /// Whether the person reduces motion: a scroll stops at its ends
    /// rather than stretching (section 19).
    pub(crate) fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// Its size or its children's places changed.
    pub fn relayout(&mut self) {
        *self.dirty = Dirty::ALL;
    }

    /// It looks different.
    pub fn repaint(&mut self) {
        self.dirty.paint = true;
    }

    /// Its node of the accessibility tree changed.
    pub(crate) fn accessibility_changed(&mut self) {
        self.dirty.access = true;
    }
}

/// What a widget writing its accessibility node reads: where it is, and
/// what its commands are called, so the screen reader says what the
/// control, its menu and its tool say.
pub struct AccessCx {
    /// Where the widget draws, in the window, before any transform.
    pub(crate) bounds: Rect,
    /// The keys that reach the commands.
    pub(crate) keymap: Keymap,
    /// Whether a context menu is around the widget, which the reader may ask
    /// for on the parts it writes.
    pub(crate) menu: bool,
}

impl AccessCx {
    /// Where the widget draws, in the window's logical pixels, before any
    /// transform: what the places of its parts' nodes are measured in
    /// (`access::Node::add_part`).
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// The label of `command`, the control's name for the screen reader.
    #[cfg_attr(
        not(feature = "unstable-widget-api"),
        expect(
            clippy::unused_self,
            reason = "a method of the context, as section 22.3 names it, which reads no window yet"
        )
    )]
    pub fn label<C: Commands>(&self, command: &C) -> Text {
        label_message(command)
    }

    /// The keys of `command`'s first shortcut as the screen reader says
    /// them ("Control+R"), or none for a command without one.
    pub fn shortcut<C: Commands>(&self, command: &C) -> Option<String> {
        self.keymap.first(command).map(|keys| keymap::spoken(&keys))
    }
}
