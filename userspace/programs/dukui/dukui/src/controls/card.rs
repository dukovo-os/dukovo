// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `card(content)` and `status_page(icon, title)`: content on a raised
//! ground, and a whole page's message (section 12).
//!
//! A card draws the pane color with the theme's raised shadow and a
//! corner and border from the tokens around its content. With
//! `.on_activate(command)` the whole card is one target: it takes a
//! button's hover and press looks, the keyboard's focus, Enter and Space,
//! and the screen reader reads it as one button named by its title, its
//! first text, with the rest of its texts as its value (the command's label
//! names a card with no text); the buttons inside it stay their own, since an
//! event a child handles never reaches the card. A card without a command
//! is a group.
//!
//! With `.over_scene()` the card is a plate that holds words over a picture
//! or a game: a ground of its own shows a little of the scene, and is solid
//! when the person wants less transparency. `.picture(element)` puts a
//! picture at the card's top, up to its edges; its content stands under it.
//!
//! With `.framed()` it lies flat on its page with a line in the accent color
//! around it, as the one offer of a page that is read. With `.warns()` the
//! line and a little of its ground have the color of a warning, for what a
//! page says is wrong.
//!
//! A status page is for a whole page or pane, such as a folder with
//! nothing in it, a search that found nothing or a lost connection: an
//! icon, a heading, a description and its commands' buttons, centered in
//! the room the page has. A room too low for all of it leaves the icon out.
//! A list keeps its own `.empty(..)`. It is read as a group whose first
//! node is the heading.

use std::any::Any;
use std::rc::Rc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::look::{Face, Shown, Touch, same_act};
use super::{Words, button, text};
use crate::Text;
use crate::access::{self, Action, Role};
use crate::command::{Commands, Uses, label_message};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::layout::{Align, Arrangement, arrange};
use crate::render::Painter;
use crate::style::{Corner, Elevation, Outline};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, Length,
    PaintCx, UpdateCx,
};

/// Room between a card's edge and its content.
const CARD_PADDING: f64 = 12.0;

/// Room round the content of a card with a picture: under the picture, at
/// the sides and at the foot.
const UNDER_PICTURE: f64 = 7.0;
const BESIDE_CONTENT: f64 = 10.0;
const CONTENT_FOOT: f64 = 9.0;

/// How much of the warning's color the ground of a card that warns has.
const WARNS: f32 = 0.10;

/// Room between a status page's edge and its content.
const PAGE_PADDING: f64 = 24.0;

/// How large a status page's icon is, and how much of it shows.
const PAGE_ICON: f64 = 38.0;
const PAGE_ICON_OPACITY: f64 = 0.85;

/// Room between a status page's parts.
const PAGE_SPACING: f64 = 8.0;

/// The widest a status page's description grows before it wraps, so a long
/// sentence stays a paragraph in a wide pane.
const DESCRIPTION_WIDTH: f64 = 360.0;

/// A card, as `card(content)` makes it.
pub struct Card<C> {
    content: Rc<Node>,
    picture: Option<Rc<Node>>,
    act: Option<Act>,
    over_scene: bool,
    framed: bool,
    warns: bool,
    flush: bool,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: std::marker::PhantomData<fn() -> C>,
}

/// Puts `content` on a raised ground.
///
/// `.padding(..)` on a card is room inside it, between its ground's edge and
/// its content. Room round a card, as off the window's edge, is the padding
/// of what holds it: `col![card(content)].padding(..)`.
#[track_caller]
pub fn card<C>(content: impl IntoElement<C>) -> Card<C> {
    Card {
        content: content.into_element().node,
        picture: None,
        act: None,
        over_scene: false,
        framed: false,
        warns: false,
        flush: false,
        made: MadeAt::here(),
        _commands: std::marker::PhantomData,
    }
}

impl<C> Card<C> {
    /// Makes the whole card one target that sends `command`.
    #[must_use]
    pub fn on_activate<G: Commands>(mut self, command: G) -> Card<C>
    where
        C: Uses<G>,
    {
        self.act = Some(Act::new(Rc::new(command), C::route()));
        self
    }

    /// Shows `picture` at the card's top, as wide as the card and up to its
    /// edges, as a card stands for a level, an album or a wallpaper. The
    /// picture says how high it is, and an image of another shape covers its
    /// place with `.fit(Fit::Cover)`.
    #[must_use]
    pub fn picture(mut self, picture: impl IntoElement<C>) -> Card<C> {
        self.picture = Some(picture.into_element().node);
        self
    }

    /// For a card over a picture or a game: words on it stay easy to read
    /// over anything, and a little of what is under it shows.
    #[must_use]
    pub fn over_scene(mut self) -> Card<C> {
        self.over_scene = true;
        self
    }

    /// Lies flat on its page, with a line in the accent color around it: for
    /// what a page of text offers the person to do, such as the button that
    /// does what the page explains. A page has one at the most, or it stands
    /// out no more.
    #[must_use]
    pub fn framed(mut self) -> Card<C> {
        self.framed = true;
        self
    }

    /// Lies flat on its page, with a line in the color of a warning around it
    /// and a little of it in its ground: for the one thing on a page of
    /// numbers that is wrong, such as the disk that all else waits for. The
    /// color alone tells nobody: the card's words say what is wrong. For a
    /// message that comes and goes there is
    /// [`info_bar`](crate::info_bar).
    #[must_use]
    pub fn warns(mut self) -> Card<C> {
        self.warns = true;
        self
    }

    /// Has the content reach the card's edges, for a list whose rows have a
    /// line between them: the lines go from edge to edge, and that of the
    /// last row is the card's own.
    #[must_use]
    pub fn flush(mut self) -> Card<C> {
        self.flush = true;
        self
    }
}

impl<C> IntoElement<C> for Card<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let (ground, corner, elevation) = match (self.over_scene, self.warns, self.framed) {
            (true, _, _) => (Ground::Plate, Corner::Window, Elevation::Raised),
            (false, true, _) => (Ground::Warns, Corner::Balloon, Elevation::Flat),
            (false, false, true) => (Ground::Framed, Corner::Balloon, Elevation::Flat),
            (false, false, false) => (Ground::Pane, Corner::Balloon, Elevation::Raised),
        };
        let kind = PanelKind { act: self.act, ground, flush: self.flush };
        let children = [Some(self.content), self.picture];
        let children = children.into_iter().flatten().map(Element::from_rc).collect();
        Element::new(Kind::Widget(Rc::new(kind)), children, false)
            .made(made)
            .shadow(elevation)
            .clip(Outline::Rounded(corner))
    }
}

/// A status page, as `status_page(icon, title)` makes it.
pub struct StatusPage<C> {
    icon: String,
    title: Text,
    description: Option<Text>,
    /// The first is the one that most people want.
    commands: Vec<Element<C>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows a message that fills a page, such as for an empty list. `icon` names an icon of the
/// system's set, and `title` is the heading.
///
/// # Panics
///
/// In a debug build, when the set has no icon called `icon`.
#[track_caller]
pub fn status_page<C>(icon: &str, title: impl Into<Text>) -> StatusPage<C> {
    StatusPage {
        icon: icon.to_owned(),
        title: title.into(),
        description: None,
        commands: Vec::new(),
        made: MadeAt::here(),
    }
}

impl<C> StatusPage<C> {
    /// Says more under the heading, in the muted style.
    #[must_use]
    pub fn description(mut self, description: impl Into<Text>) -> StatusPage<C> {
        self.description = Some(description.into());
        self
    }

    /// Adds the button of `command`, the page's way forward: "Try again",
    /// "Add a Folder". Those of further ones stand beside it, plainer.
    #[must_use]
    pub fn command<G: Commands>(mut self, command: G) -> StatusPage<C>
    where
        C: Uses<G>,
    {
        let button = button::<C, G>(command);
        let button = if self.commands.is_empty() { button.primary() } else { button };
        self.commands.push(button.into_element());
        self
    }
}

impl<C: 'static> IntoElement<C> for StatusPage<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let icon = crate::icon::decorative(&self.icon)
            .width(Length::Fixed(PAGE_ICON))
            .height(Length::Fixed(PAGE_ICON))
            .opacity(PAGE_ICON_OPACITY);
        let title: Words = text(self.title).heading().text_align(crate::TextAlign::Center);
        let mut parts: Vec<Element<C>> = vec![title.into_element()];
        if let Some(description) = self.description {
            let words: Words = text(description).caption().text_align(crate::TextAlign::Center);
            parts.push(words.into_element().max_width(DESCRIPTION_WIDTH));
        }
        if !self.commands.is_empty() {
            parts.push(arrange(Arrangement::Wrap, self.commands).spacing(PAGE_SPACING));
        }
        let content = arrange(Arrangement::Col, parts).align(Align::Center).spacing(PAGE_SPACING);
        let kind = PanelKind { act: None, ground: Ground::None, flush: false };
        Element::new(Kind::Widget(Rc::new(kind)), vec![content, icon], false).made(made)
    }
}

/// Lays a page's message out in the middle of the room, all of which the
/// page takes: the words and the buttons, and the icon over them where the
/// room is high enough.
fn lay_out_page(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
    let around = 2.0 * PAGE_PADDING;
    let inner = Size::new((room.max.width - around).max(0.0), room.max.height);
    let content = cx.measure(0, Constraints::loose(inner));
    let over = PAGE_ICON + PAGE_SPACING;
    let with_icon = content.height + over;
    let has_icon = with_icon + 2.0 * PAGE_SPACING <= room.max.height;
    let height = if has_icon { with_icon } else { content.height };
    let fills = |given: f64, wants: f64| if given.is_finite() { given } else { wants };
    let size = room.fit(Size::new(
        fills(room.max.width, content.width.max(PAGE_ICON) + around),
        fills(room.max.height, height + around),
    ));
    let left = |width: f64| ((size.width - width) / 2.0).max(0.0);
    let mut top = ((size.height - height) / 2.0).max(0.0);
    if has_icon {
        let icon = cx.measure(1, Constraints::tight(Size::new(PAGE_ICON, PAGE_ICON)));
        cx.place(1, Point::new(left(icon.width), top), icon);
        top += over;
    }
    cx.place(0, Point::new(left(content.width), top), content);
    size
}

/// Lays out a card's picture over its whole width, and the content under
/// it. A card higher than both has its room at the foot.
fn lay_out_under_picture(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
    let beside = 2.0 * BESIDE_CONTENT;
    let wide = room.max.width;
    let content = |high: f64| Constraints::loose(Size::new((wide - beside).max(0.0), high));
    let width = if wide.is_finite() && room.min.width >= wide {
        wide
    } else {
        let content = cx.measure(0, content(room.max.height)).width + beside;
        let picture = cx.measure(1, Constraints::loose(room.max)).width;
        picture.max(content).max(room.min.width).min(wide)
    };
    let across = Constraints { min: Size::new(width, 0.0), max: Size::new(width, room.max.height) };
    let picture = cx.measure(1, across);
    cx.place(1, Point::new(0.0, 0.0), picture);
    let around = picture.height + UNDER_PICTURE + CONTENT_FOOT;
    let content = cx.measure(0, content((room.max.height - around).max(0.0)));
    cx.place(0, Point::new(BESIDE_CONTENT, picture.height + UNDER_PICTURE), content);
    room.fit(Size::new(width, around + content.height))
}

/// What a panel's content is on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ground {
    /// Nothing of its own: a status page.
    None,
    /// The pane color: a card.
    Pane,
    /// The same with a line in the accent color: a framed card.
    Framed,
    /// The same with a line and a tint in the color of a warning.
    Warns,
    /// The theme's plate: a card over a scene.
    Plate,
}

#[derive(Clone)]
struct PanelKind {
    act: Option<Act>,
    ground: Ground,
    /// Whether the content reaches the edges.
    flush: bool,
}

impl ElementKind for PanelKind {
    fn name(&self) -> &'static str {
        if self.ground == Ground::None { "status_page" } else { "card" }
    }

    fn command(&self) -> Option<&Act> {
        self.act.as_ref()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let shown = self
            .act
            .as_ref()
            .map_or(Shown { available: true, reason: None }, |act| Shown::of(cx.env, act));
        Box::new(Panel { kind: self.clone(), pictured: false, shown, touch: Touch::default() })
    }
}

struct Panel {
    kind: PanelKind,
    /// Whether it lies a picture out, too.
    pictured: bool,
    shown: Shown,
    touch: Touch,
}

impl Panel {
    /// How much of the text's color its ground takes on: a card that is one
    /// target answers the pointer.
    fn tint(&self) -> f32 {
        match (self.kind.act.is_some() && self.shown.available, self.touch.face()) {
            (true, Face::Pressed) => 0.14,
            (true, Face::Hover) => 0.07,
            _ => 0.0,
        }
    }

    fn paint_pane(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let (bounds, radius) = (cx.edges(), cx.token_size("corner.balloon"));
        let ground = cx.color(if cx.high_contrast() { Token::Background } else { Token::Pane });
        let warns = self.kind.ground == Ground::Warns && !cx.high_contrast();
        let ground = Color::mix(ground, cx.color(Token::Warn), if warns { WARNS } else { 0.0 });
        let ground = Color::mix(ground, cx.color(Token::Text), self.tint());
        painter.fill(&RoundedRect::new(bounds, radius), ground);
        self.paint_pane_edge(cx, painter);
    }

    fn paint_pane_edge(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let (bounds, radius) = (cx.edges(), cx.token_size("corner.balloon"));
        let edge = RoundedRect::new(bounds.inset(0.5), radius);
        let line = if cx.high_contrast() { 2.0 } else { 1.0 };
        let color = match self.kind.ground {
            Ground::Framed => Token::Accent,
            Ground::Warns => Token::Warn,
            _ => Token::Border,
        };
        painter.stroke(&edge, cx.color(color), &StrokeStyle::new(line));
    }

    fn paint_plate(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let (bounds, radius) = (cx.edges(), cx.token_size("corner.window"));
        let fill = cx.color_named("plate.fill");
        let fill = if cx.reduce_transparency() { fill.with_alpha(1.0) } else { fill };
        let fill = Color::mix(fill, cx.color(Token::Text), self.tint());
        painter.fill(&RoundedRect::new(bounds, radius), fill);
        Panel::paint_plate_edge(cx, painter);
    }

    fn paint_plate_edge(cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let (bounds, radius) = (cx.edges(), cx.token_size("corner.window"));
        for (inset, color) in [(0.5, "plate.border"), (1.5, "plate.line")] {
            let edge = RoundedRect::new(bounds.inset(inset), (radius - inset).max(0.0));
            painter.stroke(&edge, cx.color_named(color), &StrokeStyle::new(1.0));
        }
    }
}

impl AnyWidget for Panel {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<PanelKind>() else { return };
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        let changed = match (&kind.act, &self.kind.act) {
            (Some(one), Some(two)) => !same_act(one, two),
            (None, None) => false,
            _ => true,
        };
        self.kind = kind.clone();
        self.shown = self
            .kind
            .act
            .as_ref()
            .map_or(Shown { available: true, reason: None }, |act| Shown::of(cx.env, act));
        if changed {
            cx.relayout();
        } else if available != self.shown.available || reason != self.shown.reason {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if cx.len() == 0 {
            return room.fit(Size::new(0.0, 0.0));
        }
        if self.kind.ground == Ground::None {
            return lay_out_page(cx, room);
        }
        self.pictured = cx.len() == 2;
        if self.pictured {
            return lay_out_under_picture(cx, room);
        }
        let padding = if self.kind.flush { 0.0 } else { CARD_PADDING };
        let around = 2.0 * padding;
        let inner =
            Size::new((room.max.width - around).max(0.0), (room.max.height - around).max(0.0));
        let content = cx.measure(0, Constraints::loose(inner));
        cx.place(0, Point::new(padding, padding), content);
        room.fit(Size::new(content.width + around, content.height + around))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        match self.kind.ground {
            Ground::None => {}
            Ground::Pane | Ground::Framed | Ground::Warns => self.paint_pane(cx, painter),
            Ground::Plate => self.paint_plate(cx, painter),
        }
        match self.kind.ground {
            Ground::None => cx.paint_children(painter),
            Ground::Pane | Ground::Framed | Ground::Warns | Ground::Plate => {
                cx.paint_children_on_pane(painter);
            }
        }
        // A picture goes up to the card's edges, and over the line there, as
        // does what lies flush in it.
        match self.kind.ground {
            Ground::Pane | Ground::Framed | Ground::Warns if self.pictured || self.kind.flush => {
                self.paint_pane_edge(cx, painter);
            }
            Ground::Plate if self.pictured => Panel::paint_plate_edge(cx, painter),
            Ground::None | Ground::Pane | Ground::Framed | Ground::Warns | Ground::Plate => {}
        }
    }

    fn focus(&self) -> Focus {
        if self.kind.act.is_some() && self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(act) = &self.kind.act else { return Handled::No };
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.shown.available {
            cx.send(act.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        match &self.kind.act {
            Some(act) => {
                node.set_role(Role::Button);
                // Named by its title (section 12): the command's label
                // names a card that shows no text.
                node.set_name(label_message(&*act.command));
                node.read_content_as_value();
                node.name_by_title();
                match &self.shown.reason {
                    Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
                    _ => node.add_action(Action::Default),
                }
            }
            None => node.set_role(Role::Group),
        }
    }
}
