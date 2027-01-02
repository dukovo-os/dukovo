// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the controls share when they draw: the face of a button, the
//! corner and line sizes of the scheme, a data color brought to 3:1 with
//! its ground, and where a part sits in a right-to-left region.

use std::cell::RefCell;
use std::ops::Range;

use dukui_platform::{Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Shape, Size, Vector};
use dukui_render::gradient::Gradient;
use dukui_render::painter::Shadow;
use dukui_render::stroke::{Cap, StrokeStyle};
use dukui_text::Laid;
use dukui_tokens::Resolved;

use crate::access::Action;
use crate::command::AnyCommand;
use crate::element::Act;
use crate::render::Painter;
use crate::style::{ControlSize, Outline, Scheme, token_size};
use crate::widget::{
    Event, KeyPhase, LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase,
};
use crate::window_tree::drawings::Stamp;
use crate::window_tree::env::{Direction, Env, Inherited};
use crate::window_tree::paint::color_named;

/// How opaque a field, a slider or a calendar is while its command cannot
/// run. In high contrast as well: its quiet ink is the color of its text, so
/// nothing else tells what cannot be used from what can.
pub(crate) const DIMMED: f32 = 0.55;

/// How a button's face looks: the spec's four looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Face {
    /// At rest.
    Rest,
    /// Under the pointer.
    Hover,
    /// Pressed, or a toggle button that is on: a held button.
    Pressed,
    /// A part of a segmented choice that is chosen.
    Chosen,
}

/// How much a button stands out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Emphasis {
    /// Like the others.
    #[default]
    Plain,
    /// The default button, with the hover blue around it.
    Primary,
    /// The one that goes on, over a scene, in the theme's highlight.
    Prominent,
    /// The one that ends what others do, with a border and words in the color
    /// of a warning.
    Warning,
    /// The one that destroys something: a soft red ground in a red border.
    Destructive,
}

impl Emphasis {
    /// How a button that sends `command` stands out among plain ones.
    pub(crate) fn of(command: &dyn AnyCommand) -> Emphasis {
        if command.attributes().destructive { Emphasis::Destructive } else { Emphasis::Plain }
    }
}

/// How much red a pointed-at and a pressed destructive button add to their
/// soft ground.
const DESTRUCTIVE_HOVER: f32 = 0.14;
const DESTRUCTIVE_PRESSED: f32 = 0.26;

impl Face {
    fn tokens(self) -> ([&'static str; 4], &'static str) {
        match self {
            Face::Rest => (
                ["button.fill.1", "button.fill.2", "button.fill.3", "button.fill.4"],
                "button.border",
            ),
            Face::Hover => (
                ["button.hover.1", "button.hover.2", "button.hover.3", "button.hover.4"],
                "button.hover.border",
            ),
            Face::Pressed => (
                ["button.pressed.1", "button.pressed.2", "button.pressed.3", "button.pressed.4"],
                "button.pressed.border",
            ),
            Face::Chosen => (
                ["segment.chosen.1", "segment.chosen.2", "segment.chosen.3", "segment.chosen.4"],
                "segment.chosen.border",
            ),
        }
    }
}

impl Face {
    /// The token of the face's border.
    pub(crate) fn border(self) -> &'static str {
        self.tokens().1
    }
}

/// The height of a standard control at `size`: the theme's, and a sixth
/// less, a quarter more or two thirds more for `Small`, `Large` and `Scene`.
pub(crate) fn control_height(tokens: &Resolved, size: ControlSize) -> f64 {
    let height = token_size(tokens, "control-size.height");
    match size {
        ControlSize::Small => (height * 5.0 / 6.0).round(),
        ControlSize::Regular => height,
        ControlSize::Large => (height * 1.25).round(),
        ControlSize::Scene => (height * 5.0 / 3.0).round(),
    }
}

/// The height of an option at `size`, a sixth less than that of a button, which
/// stays the larger of the two where they stand side by side.
pub(crate) fn option_height(tokens: &Resolved, size: ControlSize) -> f64 {
    (control_height(tokens, size) * 5.0 / 6.0).round()
}

impl LayoutCx<'_> {
    /// The size token `name`, in logical pixels.
    pub(crate) fn token_size(&self, name: &str) -> f64 {
        token_size(self.inherited.tokens, name)
    }
}

impl PaintCx<'_> {
    /// The size token `name`, in logical pixels.
    pub(crate) fn token_size(&self, name: &str) -> f64 {
        token_size(self.inherited.tokens, name)
    }

    /// Whether the scheme draws controls with a line and no gradient.
    pub(crate) fn high_contrast(&self) -> bool {
        self.inherited.scheme == Scheme::HighContrast
    }

    /// The scheme the widget is drawn in, for one that has a picture of its
    /// own for each: most widgets draw in [`PaintCx::color`]'s colors and
    /// need not know.
    #[must_use]
    pub fn scheme(&self) -> Scheme {
        self.inherited.scheme
    }
}

/// The fill of a prominent button.
const PROMINENT: [&str; 4] =
    ["button.prominent.1", "button.prominent.2", "button.prominent.3", "button.prominent.4"];

/// A vertical gradient over `rect` through the four stops of a button's
/// fill: the light top half and the darker bottom half meet at the middle.
pub(crate) fn four_stops(rect: &Rect, colors: [Color; 4]) -> Gradient {
    Gradient::linear(
        Point::new(0.0, rect.top()),
        Point::new(0.0, rect.bottom()),
        [(0.0, colors[0]), (0.49, colors[1]), (0.5, colors[2]), (1.0, colors[3])],
    )
}

/// A vertical gradient over `rect` from `top` to `bottom`.
pub(crate) fn two_stops(rect: &Rect, top: Color, bottom: Color) -> Gradient {
    Gradient::linear(
        Point::new(0.0, rect.top()),
        Point::new(0.0, rect.bottom()),
        [(0.0, top), (1.0, bottom)],
    )
}

/// Draws the ground of an item that is `selected`, or else under the pointer,
/// in `rect`, whose outline is `shape` of how far inside it lies.
pub(crate) fn item_ground<S: Shape>(
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
    rect: &Rect,
    selected: bool,
    shape: impl Fn(f64) -> S,
) {
    let (top, bottom, border) = if selected {
        ("item.selected.1", "item.selected.2", "item.selected.border")
    } else {
        ("item.hover.1", "item.hover.2", "item.hover.border")
    };
    let color = |name| color_named(around.tokens, name);
    if around.scheme == Scheme::HighContrast {
        painter.fill(&shape(0.0), color(top));
    } else {
        painter.fill(&shape(0.0), two_stops(rect, color(top), color(bottom)));
    }
    painter.stroke(&shape(0.5), color(border), &StrokeStyle::new(1.0));
}

/// Draws a button's face in `rect`: its fill, its border, the light along
/// its inner edge and, when it is held, the shade inside its top.
/// A default button has the hover blue for its border and a glow around it;
/// a prominent one has a fill of its own, which is lighter under the pointer
/// and darker when it is held; one that warns has the border alone in the color
/// of a warning; a destructive one has a soft red ground in a red border. In
/// high contrast the fill is one color and the border a line.
pub(crate) fn button_face(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    rect: Rect,
    face: Face,
    emphasis: Emphasis,
) {
    let radius = cx.token_size("corner.button");
    let (fills, border) = match emphasis {
        Emphasis::Destructive => return destructive_face(cx, painter, rect, face),
        Emphasis::Prominent => (PROMINENT, "button.prominent.border"),
        Emphasis::Primary => (face.tokens().0, "button.hover.border"),
        Emphasis::Plain | Emphasis::Warning => face.tokens(),
    };
    let outline = RoundedRect::new(rect, radius);
    let glow = match emphasis {
        Emphasis::Plain | Emphasis::Warning | Emphasis::Destructive => None,
        Emphasis::Primary => Some((dukui_tokens::Token::Accent, 4.0)),
        Emphasis::Prominent => Some((dukui_tokens::Token::Highlight, 14.0)),
    };
    if let Some((color, blur)) =
        glow.filter(|_| emphasis == Emphasis::Primary || !cx.high_contrast())
    {
        let glow = cx.color(color).with_alpha(0.45);
        painter.shadow(&outline, &Shadow::new(Vector::new(0.0, 0.0), blur, glow));
    }
    if cx.high_contrast() {
        painter.fill(&outline, cx.color_named(fills[0]));
    } else {
        let colors = fills.map(|name| cx.color_named(name));
        painter.fill(&outline, four_stops(&rect, colors));
        if emphasis == Emphasis::Prominent {
            let shade = match face {
                Face::Rest | Face::Chosen => None,
                Face::Hover => Some(Color::rgb8(255, 255, 255).with_alpha(0.22)),
                Face::Pressed => Some(Color::rgb8(0, 0, 0).with_alpha(0.14)),
            };
            shade.into_iter().for_each(|shade| painter.fill(&outline, shade));
        }
        painter.clip(&outline, |painter| {
            if matches!(face, Face::Pressed | Face::Chosen) {
                let shade = Rect::new(rect.origin, Size::new(rect.width(), 2.0));
                painter.fill(&shade, Color::rgb8(0, 0, 0).with_alpha(0.25));
            } else {
                let light = match (cx.scheme(), emphasis) {
                    (Scheme::Light, _) | (_, Emphasis::Prominent) => 0.55,
                    _ => 0.08,
                };
                let edge = RoundedRect::new(rect.inset(1.5), (radius - 1.0).max(0.0));
                painter.stroke(
                    &edge,
                    Color::rgb8(255, 255, 255).with_alpha(light),
                    &StrokeStyle::new(1.0),
                );
            }
        });
    }
    let line = 1.0 + f64::from(cx.high_contrast());
    let edge = RoundedRect::new(rect.inset(line / 2.0), radius);
    let border = if emphasis == Emphasis::Warning {
        cx.color(dukui_tokens::Token::Warn)
    } else {
        cx.color_named(border)
    };
    painter.stroke(&edge, border, &StrokeStyle::new(line));
}

/// Draws the face of an option in `rect`: flat with round ends, and in the
/// colors of a chosen item while `state` is selected. Its words have the color
/// of [`PaintCx::item_ink`].
pub(crate) fn option_face(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    rect: Rect,
    state: LookState,
) {
    let (top, bottom, border) = match (state.selected, state.hovered || state.pressed) {
        (true, _) => ("item.selected.1", "item.selected.2", "item.selected.border"),
        (false, true) => ("item.hover.1", "item.hover.2", "item.hover.border"),
        (false, false) => ("pane", "pane", "border"),
    };
    let radius = rect.height() / 2.0;
    let fill = two_stops(&rect, cx.color_named(top), cx.color_named(bottom));
    painter.fill(&RoundedRect::new(rect, radius), fill);
    let line = 1.0 + f64::from(cx.high_contrast());
    let edge = RoundedRect::new(rect.inset(line / 2.0), radius - line / 2.0);
    painter.stroke(&edge, cx.color_named(border), &StrokeStyle::new(line));
}

/// Draws the face of a button that destroys something.
fn destructive_face(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, face: Face) {
    let radius = cx.token_size("corner.button");
    let outline = RoundedRect::new(rect, radius);
    painter.fill(&outline, cx.color(dukui_tokens::Token::BadSoft));
    let strength = match face {
        Face::Rest => 0.0,
        Face::Hover => DESTRUCTIVE_HOVER,
        Face::Pressed | Face::Chosen => DESTRUCTIVE_PRESSED,
    };
    let red = cx.color(dukui_tokens::Token::Bad);
    if strength > 0.0 {
        painter.fill(&outline, red.with_alpha(strength));
    }
    let line = 1.0 + f64::from(cx.high_contrast());
    let edge = RoundedRect::new(rect.inset(line / 2.0), radius);
    painter.stroke(&edge, red, &StrokeStyle::new(line));
}

/// The color of the words of a button of `emphasis` on the `face` that
/// [`button_face`] drew, as [`face_ink`] has it for a plain one.
pub(crate) fn emphasis_ink(
    cx: &PaintCx<'_>,
    face: Face,
    emphasis: Emphasis,
    available: bool,
) -> Color {
    match emphasis {
        Emphasis::Prominent => cx.color_named("button.prominent.text"),
        // The red ground stays dark, or light, when it is pressed.
        Emphasis::Destructive => face_ink(cx, Face::Rest, available),
        // On the lighter face under a pointer, and on a pressed one, the
        // warning's color would not be read.
        Emphasis::Warning if face == Face::Rest && available && !cx.high_contrast() => {
            cx.color(dukui_tokens::Token::Warn)
        }
        Emphasis::Warning | Emphasis::Plain | Emphasis::Primary => face_ink(cx, face, available),
    }
}

/// The color of a button's own words on the `face` that [`button_face`]
/// drew: fainter when the button is not `available`, black on the pressed
/// face of high contrast, which is yellow, and what reads on a chosen part.
pub(crate) fn face_ink(cx: &PaintCx<'_>, face: Face, available: bool) -> Color {
    cx.color(match face {
        Face::Chosen => return cx.color_named("segment.chosen.text"),
        Face::Pressed if cx.high_contrast() => dukui_tokens::Token::OnAccent,
        _ if available => dukui_tokens::Token::Text,
        _ => dukui_tokens::Token::Muted,
    })
}

/// Paints what the app put on a button in place of its label, on the `face`
/// that [`button_face`] drew, as [`face_ink`] has a label.
pub(crate) fn paint_on_face(cx: &PaintCx<'_>, painter: &mut Painter<'_>, face: Face) {
    cx.paint_children_of_item(cx.high_contrast() && face == Face::Pressed, painter);
}

/// Where a part of `width` that is `start` from the start edge of `bounds`
/// sits, as its left edge: from the right in a region that reads right to
/// left.
pub(crate) fn from_start(bounds: Rect, direction: Direction, start: f64, width: f64) -> f64 {
    match direction {
        Direction::LeftToRight => bounds.left() + start,
        Direction::RightToLeft => bounds.right() - start - width,
    }
}

/// The place of a square of side `side` in the middle of `bounds`.
pub(crate) fn in_the_middle(bounds: Rect, side: f64) -> Rect {
    let center = bounds.center();
    let corner = Point::new((center.x - side / 2.0).round(), (center.y - side / 2.0).round());
    Rect::new(corner, Size::new(side, side))
}

/// The place of a square of side `side` that is `start` from the start
/// edge of `bounds`, in the middle of its height.
pub(crate) fn at_start(bounds: Rect, direction: Direction, start: f64, side: f64) -> Rect {
    let left = from_start(bounds, direction, start, side);
    let top = bounds.top() + ((bounds.height() - side) / 2.0).round();
    Rect::new(Point::new(left, top), Size::new(side, side))
}

/// Draws the set's icon `name` over `place`, mirrored in a right-to-left
/// window when it points; nothing when the set lacks it.
pub(crate) fn paint_icon(cx: &PaintCx<'_>, painter: &mut Painter<'_>, name: &str, place: Rect) {
    let Some(icon) = cx.walk.env.icons.get(name) else { return };
    if cx.direction() == Direction::RightToLeft && icon.mirrors() {
        painter.icon_mirrored(icon, place);
    } else {
        painter.icon(icon, place);
    }
}

/// Draws the cross that closes, clears or takes away, `reach` to each side
/// of `middle`, with lines `width` wide.
pub(crate) fn paint_cross(
    painter: &mut Painter<'_>,
    middle: Point,
    (reach, width): (f64, f64),
    ink: Color,
) {
    let mut cross = Path::new();
    cross.move_to(Point::new(middle.x - reach, middle.y - reach));
    cross.line_to(Point::new(middle.x + reach, middle.y + reach));
    cross.move_to(Point::new(middle.x - reach, middle.y + reach));
    cross.line_to(Point::new(middle.x + reach, middle.y - reach));
    painter.stroke(&cross, ink, &StrokeStyle::new(width).cap(Cap::Round));
}

/// Draws the ground of a tooltip in `rect`, which what lies over the view
/// for a while stands on: a slider's value, what a drop does, what is being
/// done to an item. Its corners are of `radius`.
pub(crate) fn tip_ground(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, radius: f64) {
    let (top, bottom) = (cx.color_named("tooltip.fill.1"), cx.color_named("tooltip.fill.2"));
    painter.fill(&RoundedRect::new(rect, radius), two_stops(&rect, top, bottom));
    painter.stroke(
        &RoundedRect::new(rect.inset(0.5), radius),
        cx.color(dukui_tokens::Token::Control),
        &StrokeStyle::new(1.0),
    );
}

/// Draws a line of `ink` under what `range` names of `laid`, whose top left
/// is at `origin`: the letter of an access key, what an input method
/// composes, a match of a search.
pub(crate) fn underline(
    painter: &mut Painter<'_>,
    laid: &Laid,
    origin: Point,
    range: Range<usize>,
    ink: Color,
) {
    for line in laid.underlines(range) {
        let at = Point::new(origin.x + line.left(), origin.y + line.top());
        painter.fill(&Rect::new(at, line.size), ink);
    }
}

/// What the control a command sends is told by the window: whether it can
/// run now and why not.
#[derive(Clone, PartialEq)]
pub(crate) struct Shown {
    pub(crate) available: bool,
    pub(crate) reason: Option<crate::Text>,
}

impl Shown {
    /// What `env` says of `act`'s command.
    pub(crate) fn of(env: &Env, act: &Act) -> Shown {
        let state = env.command_state(&*act.command);
        Shown { available: state.is_available(), reason: state.reason().cloned() }
    }
}

/// The least contrast that words have with their ground, as WCAG 2.2 has it.
pub(crate) const LEAST_CONTRAST: f64 = 4.5;

/// `color`, a color from the person's data, with its lightness changed as
/// far as 3:1 contrast with `ground` needs and its hue kept (section 15.3):
/// lighter on a dark ground, darker on a light one.
pub(crate) fn data_color(color: Color, ground: Color) -> Color {
    apart(color, ground, 3.0)
}

/// The one of `inks` that stands out more from `ground`, for words on a fill
/// that is light in one theme and dark in another.
pub(crate) fn clearer_on(ground: Color, [one, other]: [Color; 2]) -> Color {
    if one.contrast(ground) >= other.contrast(ground) { one } else { other }
}

/// `color` as words on `ground` need it, which is [`apart`] by
/// [`LEAST_CONTRAST`]. A frame asks for the same few colors again and again,
/// so the last ones are kept.
pub(crate) fn readable(color: Color, ground: Color) -> Color {
    const KEPT: usize = 8;
    thread_local! {
        /// A color, its ground and what they came to, the newest first.
        static LAST: RefCell<Vec<(Color, Color, Color)>> = const { RefCell::new(Vec::new()) };
    }
    LAST.with_borrow_mut(|last| {
        let known = last.iter().find(|(own, under, _)| (*own, *under) == (color, ground));
        if let Some((_, _, shifted)) = known {
            return *shifted;
        }
        let shifted = apart(color, ground, LEAST_CONTRAST);
        last.truncate(KEPT - 1);
        last.insert(0, (color, ground, shifted));
        shifted
    })
}

/// `color` with its lightness changed as far as `least` contrast with
/// `ground` needs and its hue kept: lighter on a dark ground, darker on a
/// light one.
pub(crate) fn apart(color: Color, ground: Color, least: f64) -> Color {
    let (white, black) = (Color::rgb8(255, 255, 255), Color::rgb8(0, 0, 0));
    let towards = if white.contrast(ground) > black.contrast(ground) { white } else { black };
    let mut share = 0.0_f32;
    let mut shifted = color;
    while shifted.contrast(ground) < least && share < 1.0 {
        share += 0.04;
        shifted = Color::mix(color, towards, share);
    }
    shifted.with_alpha(color.alpha())
}

/// Whether two held commands are the same command going the same way.
pub(crate) fn same_act(one: &Act, other: &Act) -> bool {
    one.route == other.route && one.command.same(&*other.command)
}

/// What the pointer and the keys are doing to a control that is pressed:
/// whether it is under the pointer, whether a press began on it, and
/// whether an event ended it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Touch {
    pub(crate) hovered: bool,
    pub(crate) pressed: bool,
}

/// What an event did to a control's [`Touch`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Touched {
    /// Its look changed.
    pub(crate) changed: bool,
    /// The control was pressed and let go on itself, or the screen reader
    /// or a key asked for the same: it acts.
    pub(crate) activated: bool,
}

impl Touch {
    /// What `event` does, or `None` when it is no business of a control
    /// that is pressed: a key other than Space and Enter, and a press of a
    /// button other than the primary, which goes on to what holds the
    /// control (its context menu). `size` is the control's, for where a
    /// pointer is.
    pub(crate) fn event(&mut self, event: &Event, size: Size) -> Option<Touched> {
        match event {
            Event::Pointer(pointer)
                if pointer.button().is_some_and(|button| button != PointerButton::Primary) =>
            {
                None
            }
            Event::Pointer(pointer) => Some(self.pointer(pointer, size)),
            Event::Key(key) => {
                let activates = key.phase() == KeyPhase::Down
                    && matches!(key.key(), Key::Named(Named::Space | Named::Enter));
                activates.then_some(Touched { changed: false, activated: true })
            }
            Event::Action(Action::Default) => Some(Touched { changed: false, activated: true }),
            _ => None,
        }
    }

    fn pointer(&mut self, pointer: &PointerEvent, size: Size) -> Touched {
        let at = pointer.position();
        let inside = (0.0..size.width).contains(&at.x) && (0.0..size.height).contains(&at.y);
        let before = *self;
        let mut activated = false;
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => self.hovered = inside,
            // A contact the system took back presses nothing, however it
            // ends.
            PointerPhase::Leave | PointerPhase::Cancel => *self = Touch::default(),
            PointerPhase::Down => {
                self.hovered = inside;
                self.pressed = inside;
            }
            PointerPhase::Up => {
                activated = self.pressed && inside;
                self.pressed = false;
                self.hovered = inside;
            }
            PointerPhase::Scroll | PointerPhase::PenGesture => {}
        }
        Touched {
            changed: before.hovered != self.hovered || before.pressed != self.pressed,
            activated,
        }
    }

    /// The face a button shows: held while the pointer that pressed it is
    /// still on it.
    pub(crate) fn face(self) -> Face {
        match (self.pressed && self.hovered, self.hovered) {
            (true, _) => Face::Pressed,
            (false, true) => Face::Hover,
            (false, false) => Face::Rest,
        }
    }
}

/// One part of a shortcut: a modifier, by the short name a key cap shows
/// and the whole name the screen reader says, or the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShortcutPart {
    Modifier { cap: &'static str, spoken: &'static str },
    Key(String),
}

impl ShortcutPart {
    /// What a key cap shows.
    pub(crate) fn cap(&self) -> &str {
        match self {
            ShortcutPart::Modifier { cap, .. } => cap,
            ShortcutPart::Key(key) => key,
        }
    }

    /// What the screen reader says.
    pub(crate) fn spoken(&self) -> &str {
        match self {
            ShortcutPart::Modifier { spoken, .. } => spoken,
            ShortcutPart::Key(key) => key,
        }
    }
}

/// `shortcut`, as `#[command(shortcut = ..)]` writes it (`Ctrl+Up`,
/// `Ctrl++`), cut into its modifiers and its key, a letter in capitals;
/// none for a shortcut that names no key, or a modifier there is not.
pub(crate) fn shortcut_parts(shortcut: &str) -> Option<Vec<ShortcutPart>> {
    let shortcut = shortcut.replace(' ', "");
    // `Ctrl++` presses the `+` key.
    let (modifiers, key) = match shortcut.strip_suffix("++") {
        Some(modifiers) => (modifiers, "+"),
        None if shortcut == "+" => ("", "+"),
        None => shortcut.rsplit_once('+').unwrap_or(("", shortcut.as_str())),
    };
    let mut parts = Vec::new();
    for modifier in modifiers.split('+').filter(|modifier| !modifier.is_empty()) {
        let (cap, spoken) = match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ("Ctrl", "Control"),
            "alt" => ("Alt", "Alt"),
            "shift" => ("Shift", "Shift"),
            "super" | "meta" => ("Super", "Super"),
            _ => return None,
        };
        parts.push(ShortcutPart::Modifier { cap, spoken });
    }
    let mut letters = key.chars();
    let first = letters.next()?;
    parts.push(ShortcutPart::Key(first.to_uppercase().chain(letters).collect()));
    Some(parts)
}

/// `options` for text in a region that reads `reading`, in the person's
/// first language when they name none: shaping, line breaks and the face
/// a Chinese character takes follow the language (Japanese and Chinese
/// write some of the same characters differently).
pub(crate) fn text_options(
    env: &Env,
    reading: Direction,
    options: &dukui_text::Options,
) -> dukui_text::Options {
    dukui_text::Options {
        direction: reading,
        language: options.language.clone().or_else(|| env.language()),
        ..options.clone()
    }
}

impl LayoutCx<'_> {
    /// `words` on one line in `style`, cut with an ellipsis at `width`
    /// when it has one, laid out for this region's direction.
    pub(crate) fn line(
        &self,
        words: &str,
        style: &dukui_text::TextStyle,
        width: Option<f64>,
    ) -> std::sync::Arc<dukui_text::Laid> {
        let one_line = dukui_text::Options { max_lines: Some(1), ..dukui_text::Options::default() };
        let options = text_options(self.env(), self.inherited.direction, &one_line);
        let scale = self.scale();
        let first = self.shaper().layout(words, style, &options, width, scale);
        // A line is laid out again at its own width: within a wider room a
        // right-to-left line would sit at the room's far end, outside its box.
        match width {
            Some(_) => {
                let own = (first.size().width * scale).ceil() / scale;
                self.shaper().layout(words, style, &options, Some(own), scale)
            }
            None => first,
        }
    }

    /// `words` in `style` on as many lines as `width` makes of them, each at
    /// the start edge of the box that holds them all.
    pub(crate) fn lines(
        &self,
        words: &str,
        style: &dukui_text::TextStyle,
        width: f64,
    ) -> std::sync::Arc<dukui_text::Laid> {
        self.lines_of(words, style, width, &dukui_text::Options::default())
    }

    /// [`LayoutCx::lines`] with `options`, as for a part of `words` that is
    /// heavier than the rest.
    pub(crate) fn lines_of(
        &self,
        words: &str,
        style: &dukui_text::TextStyle,
        width: f64,
        options: &dukui_text::Options,
    ) -> std::sync::Arc<dukui_text::Laid> {
        let options = text_options(self.env(), self.inherited.direction, options);
        let scale = self.scale();
        let first = self.shaper().layout(words, style, &options, Some(width), scale);
        let own = (first.size().width * scale).ceil() / scale;
        self.shaper().layout(words, style, &options, Some(own), scale)
    }
}

/// Names a standard look that a custom widget or a canvas draws with (section 22.1). The looks
/// follow the theme, the desktop style and high contrast, while the tokens behind them stay
/// private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Look {
    /// A button's ground.
    Button,
    /// The default button's ground, with its glow.
    PrimaryButton,
    /// A toggle button's ground: held in while `selected`.
    Toggle,
    /// A small rounded chip, such as a tag.
    Chip,
    /// The track of a bar, slider or meter.
    ProgressTrack,
}

/// Says which state a standard look is drawn in. Each flag changes the look as the controls of the
/// catalog change theirs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LookState {
    /// The pointer is over it.
    pub hovered: bool,
    /// It is held down.
    pub pressed: bool,
    /// It is chosen, or a toggle that is on.
    pub selected: bool,
    /// It has the keyboard's focus.
    pub focused: bool,
    /// It cannot be used now: drawn dim.
    pub disabled: bool,
}

impl LookState {
    /// Under the pointer.
    #[must_use]
    pub fn hovered(mut self) -> LookState {
        self.hovered = true;
        self
    }

    /// Held down.
    #[must_use]
    pub fn pressed(mut self) -> LookState {
        self.pressed = true;
        self
    }

    /// Chosen.
    #[must_use]
    pub fn selected(mut self) -> LookState {
        self.selected = true;
        self
    }

    /// With the keyboard's focus.
    #[must_use]
    pub fn focused(mut self) -> LookState {
        self.focused = true;
        self
    }

    /// Unavailable.
    #[must_use]
    pub fn disabled(mut self) -> LookState {
        self.disabled = true;
        self
    }

    fn face(self) -> Face {
        match (self.disabled, self.pressed, self.selected, self.hovered) {
            (true, ..) => Face::Rest,
            (false, true, ..) | (false, _, true, _) => Face::Pressed,
            (false, false, false, true) => Face::Hover,
            (false, false, false, false) => Face::Rest,
        }
    }
}

/// The standard looks a custom widget draws itself with (section 22.1):
/// they follow the theme, the desktop style and high contrast, while the
/// tokens behind them stay the crate's.
impl PaintCx<'_> {
    /// Draws the look `look` in `rect`, as the catalog's controls draw
    /// theirs, with the focus ring around it while `state` has the focus.
    pub fn control(&self, painter: &mut Painter<'_>, look: Look, state: LookState, rect: Rect) {
        let dim = if state.disabled { 0.6 } else { 1.0 };
        painter.opacity(dim, |painter| match look {
            Look::Button | Look::Toggle => {
                button_face(self, painter, rect, state.face(), Emphasis::Plain);
            }
            Look::PrimaryButton => {
                let emphasis = if state.disabled { Emphasis::Plain } else { Emphasis::Primary };
                button_face(self, painter, rect, state.face(), emphasis);
            }
            Look::Chip => {
                let outline = RoundedRect::new(rect, rect.height() / 2.0);
                let ground = if state.selected || state.pressed {
                    "item.selected.1"
                } else {
                    "item.hover.1"
                };
                let ground = if state.selected || state.pressed || state.hovered {
                    self.color_named(ground)
                } else {
                    self.color(dukui_tokens::Token::Sunken)
                };
                painter.fill(&outline, ground);
                painter.stroke(
                    &RoundedRect::new(rect.inset(0.5), rect.height() / 2.0),
                    self.color(dukui_tokens::Token::Border),
                    &StrokeStyle::new(1.0),
                );
            }
            Look::ProgressTrack => super::progress::paint_track(self, painter, rect),
        });
        if state.focused {
            self.focus_ring(painter, &RoundedRect::new(rect, self.token_size("corner.button")));
        }
    }

    /// Draws a list item's hover or selection ground in `rect`: nothing
    /// for an item with neither.
    pub fn item(&self, painter: &mut Painter<'_>, state: LookState, rect: Rect) {
        let radius = self.token_size("corner.field");
        let shape = |inset: f64| RoundedRect::new(rect.inset(inset), radius);
        if state.selected || state.hovered {
            let ground = Stamp::Ground { selected: state.selected, tokens: self.inherited.tokens };
            self.stamp(ground, rect, painter, |painter| {
                item_ground(painter, self.inherited, &rect, state.selected, shape);
            });
        }
        if state.focused {
            self.focus_ring(painter, &shape(0.0));
        }
    }

    /// Draws the hover ground of an item that shows an element of the app in
    /// `rect`. The ground has the `outline` that the element has, so that it is
    /// seen as an even edge around a round card; without one it is a list
    /// item's.
    pub(crate) fn item_around(
        &self,
        painter: &mut Painter<'_>,
        rect: Rect,
        outline: Option<Outline>,
    ) {
        let tokens = self.inherited.tokens;
        match outline {
            Some(outline) => item_ground(painter, self.inherited, &rect, false, |inset| {
                outline.path(rect.inset(inset), tokens)
            }),
            None => self.item(painter, LookState { hovered: true, ..LookState::default() }, rect),
        }
    }

    /// The color of an item's own words on the ground that
    /// [`PaintCx::item`] draws for `state`.
    pub(crate) fn item_ink(&self, state: LookState) -> Color {
        if state.selected && self.high_contrast() {
            self.color(dukui_tokens::Token::OnAccent)
        } else {
            self.ink(dukui_tokens::Token::Text)
        }
    }

    /// Draws a text field's sunken box in `rect`, with the focus color
    /// around it while `state` has the focus.
    pub fn field(&self, painter: &mut Painter<'_>, state: LookState, rect: Rect) {
        let dim = if state.disabled { 0.6 } else { 1.0 };
        painter.opacity(dim, |painter| {
            super::field::frame::paint_box(self, painter, rect, state.focused, false);
        });
    }

    /// Draws the 2 px focus ring along `shape`.
    pub fn focus_ring(
        &self,
        painter: &mut Painter<'_>,
        shape: &impl dukui_render::geometry::Shape,
    ) {
        painter.stroke(shape, self.color_named("focus"), &StrokeStyle::new(2.0));
    }
}

/// The size of [`paint_triangle`]'s sign, in logical pixels.
pub(crate) const TRIANGLE: Size = Size::new(7.0, 4.5);

/// The small filled triangle beside a word, with its middle at `center`: it
/// points down for a menu that opens under the word and for a falling
/// order, and `up` for a rising one.
pub(crate) fn paint_triangle(painter: &mut Painter<'_>, center: Point, up: bool, ink: Color) {
    let (wide, high) = (TRIANGLE.width / 2.0, TRIANGLE.height / 2.0);
    let tip = if up { -high } else { high };
    let mut path = Path::new();
    path.move_to(Point::new(center.x - wide, center.y - tip));
    path.line_to(Point::new(center.x + wide, center.y - tip));
    path.line_to(Point::new(center.x, center.y + tip));
    path.close();
    painter.fill(&path, ink);
}
