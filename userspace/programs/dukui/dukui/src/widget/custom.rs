// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Custom widgets (section 22.3 of the design): the [`Widget`] trait an
//! app's widget author writes, and the adapter that keeps such a widget in
//! the window tree as DukUI's own are kept.
//!
//! An author writes two halves. The element is a plain value a view
//! builds, holding what the view gave it (a value, a command made with
//! [`value_command`](super::value_command)); its `IntoElement` makes an
//! [`Element`] with [`Widget::element`]. The widget is what DukUI keeps
//! alive: built from the first element, it takes each later one in
//! `update`, and lays out, paints, handles events and writes its node for
//! the screen reader through the same contexts DukUI's own widgets use.
//!
//! The adapter (`Custom`) is a widget of the crate's own trait, which
//! carries the commands the author's widget sends, typed `C`, to the
//! component or model of the view the element is in (`Uses::route`). A
//! custom widget that misbehaves in a view is looked for here first: its
//! kind's name in a debug build's messages is the widget's type name.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use super::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, LayoutCx,
    PaintCx, UpdateCx,
};
use crate::access::Node;
use crate::command::{Commands, Route, Uses};
use crate::element::{Act, Element, ElementKind, Kind};
use crate::layout::Size;
use crate::render::Painter;

/// The half of a custom widget that DukUI keeps alive between views, for
/// a widget whose commands are `C`.
///
/// The view builds the other half, [`Widget::Element`], every time it
/// runs; the widget compares each new element with its own state in
/// [`Widget::update`], so only a real change costs a layout, a paint or a
/// new node for the screen reader. Its commands come from its element, so
/// it follows every rule of the commands: one command per control, the
/// label from the command, and a new value placed in the command's value
/// field.
///
/// A widget is `Send`, since DukUI may measure a subtree on the CPU pool;
/// its `layout` must not reach for anything on the UI thread.
///
/// # Example
///
/// A row of five stars for a rating, which sends the command its view
/// made for the value shown, with the new value in its value field (the
/// example compiles with `unstable-widget-api`, which opens this module):
///
#[cfg_attr(feature = "unstable-widget-api", doc = "```")]
#[cfg_attr(not(feature = "unstable-widget-api"), doc = "```ignore")]
/// use dukui::access::{Action, Node, Role};
/// use dukui::layout::{Point, Rect, Size};
/// use dukui::render::Painter;
/// use dukui::style::Token;
/// use dukui::widget::{
///     AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, PointerButton,
///     PointerPhase, UpdateCx, Widget, value_command,
/// };
/// use dukui::{Element, IntoElement, SetsValue, Uses};
///
/// /// A row of stars for a rating: the element half.
/// pub struct Rating<C> {
///     value: u8,
///     command: C,
/// }
///
/// /// A rating that shows `value` stars and sends `make`'s command for a new value.
/// pub fn rating<C: SetsValue<u8>>(value: u8, make: impl Fn(u8) -> C) -> Rating<C> {
///     Rating { value: value.min(5), command: value_command(value.min(5), make) }
/// }
///
/// impl<V: Uses<C>, C: SetsValue<u8>> IntoElement<V> for Rating<C> {
///     fn into_element(self) -> Element<V> {
///         RatingWidget::element(self)
///     }
/// }
///
/// /// The widget half.
/// pub struct RatingWidget<C> {
///     value: u8,
///     command: C,
///     star: f64,
/// }
///
/// impl<C: SetsValue<u8>> Widget<C> for RatingWidget<C> {
///     type Element = Rating<C>;
///
///     fn build(element: &Rating<C>, _cx: &mut BuildCx<'_>) -> Self {
///         RatingWidget { value: element.value, command: element.command.clone(), star: 16.0 }
///     }
///
///     fn update(&mut self, element: &Rating<C>, cx: &mut UpdateCx<'_>) {
///         if self.command != element.command {
///             // A recycled row acts on its new item.
///             self.command = element.command.clone();
///             cx.accessibility_changed();
///         }
///         if self.value != element.value {
///             self.value = element.value;
///             cx.repaint();
///             cx.accessibility_changed();
///         }
///     }
///
///     fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
///         self.star = cx.icon_size();
///         room.fit(Size::new(5.0 * self.star, self.star))
///     }
///
///     fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
///         let bounds = cx.bounds();
///         for star in 0..5 {
///             let left = bounds.left() + f64::from(star) * self.star;
///             let cell = Rect::new(Point::new(left, bounds.top()), Size::new(self.star, self.star));
///             let token = if star < self.value { Token::Accent } else { Token::Muted };
///             painter.fill(&cell.inset(2.0), cx.color(token));
///         }
///     }
///
///     fn focusable(&self) -> bool {
///         true
///     }
///
///     fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
///         let new = match event {
///             Event::Key(key) if key.is_forward(cx.direction()) => self.value.saturating_add(1).min(5),
///             Event::Key(key) if key.is_backward(cx.direction()) => self.value.saturating_sub(1),
///             Event::Pointer(pointer)
///                 if pointer.phase() == PointerPhase::Down
///                     && pointer.button() == Some(PointerButton::Primary) =>
///             {
///                 (pointer.position().x / self.star).clamp(0.0, 4.0) as u8 + 1
///             }
///             Event::Action(Action::Increment) => self.value.saturating_add(1).min(5),
///             Event::Action(Action::Decrement) => self.value.saturating_sub(1),
///             _ => return Handled::No,
///         };
///         cx.send(self.command.clone().with_value(new));
///         Handled::Yes
///     }
///
///     fn accessibility(&self, cx: &AccessCx, node: &mut Node) {
///         node.set_role(Role::Slider);
///         node.set_name(cx.label(&self.command));
///         node.set_value(f64::from(self.value), 0.0..=5.0);
///         node.add_action(Action::Increment);
///         node.add_action(Action::Decrement);
///     }
/// }
/// ```
pub trait Widget<C: Commands>: Send + Sized + 'static {
    /// The element half: what a view builds and gives the widget, a plain
    /// value holding the view's inputs.
    type Element: 'static;

    /// Makes the widget the first time its element shows.
    fn build(element: &Self::Element, cx: &mut BuildCx<'_>) -> Self;

    /// Takes the element of a later view, and says through `cx` what must
    /// be laid out, painted or described again: only what really changed.
    fn update(&mut self, element: &Self::Element, cx: &mut UpdateCx<'_>);

    /// Chooses its size within `room`, and lays out and places its
    /// children through `cx`. A size larger than the room is the smallest
    /// the widget can take; the window cuts it to the room and clips it.
    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size;

    /// Where its first line of text sits, from its top, for
    /// `Align::Baseline`; the default is none.
    fn baseline(&self) -> Option<f64> {
        None
    }

    /// Draws itself within `cx.bounds()`, and its children with
    /// `cx.paint_child`.
    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>);

    /// Whether it is one stop of Tab's (section 16.1): a control that can
    /// act now, which then gets the keys while it has the focus. The
    /// default is not.
    fn focusable(&self) -> bool {
        false
    }

    /// Handles `event`, sending commands made from its element's through
    /// `cx`. An event it does not handle goes on to its parent.
    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled;

    /// The command that tells the component the size a layout gave the
    /// widget, for one whose content is made elsewhere to its measure, as
    /// the picture that another program draws is. `scale` is the screen's
    /// pixels to a logical pixel, as [`LayoutCx::scale`] has it. It is asked
    /// for after the first layout and each that changed either, and the
    /// command runs before the frame shows. The default is none.
    fn sized(&self, _size: Size, _scale: f64) -> Option<C> {
        None
    }

    /// Whether [`Widget::event`] is given `key` before the focused widget
    /// within this one: what moves through a list of results while the
    /// field above it keeps the focus takes the arrows so. The default is
    /// not, and a key goes from the focused widget outward.
    fn wants_first(&self, _key: &KeyEvent) -> bool {
        false
    }

    /// Whether [`Widget::event`] is told that the pointer is over the
    /// widget, or was pressed on it, also where one within it takes the
    /// event, which that one has first; and that the keyboard's focus is in
    /// it (`Event::Focus`) wherever in it that is, or in a menu or a dialog
    /// that is open over the window: what waits while the person is in it,
    /// as a banner does that would go, or which of several lists they use.
    /// What it answers to these is not looked at. The default is not.
    fn overhears(&self) -> bool {
        false
    }

    /// Writes its node for the screen reader: its role, its name (the
    /// label of its command, `cx.label`), its value and the actions it
    /// takes. There is no default, so a widget without one does not
    /// compile. Its children's nodes go under it.
    fn accessibility(&self, cx: &AccessCx, node: &mut Node);

    /// The element of a view, for the component or model `V`, that shows
    /// this widget made from `element`: what the element half's
    /// `IntoElement` returns. A widget does not write its own.
    fn element<V: Uses<C>>(element: Self::Element) -> Element<V> {
        Self::element_with(element, Vec::new())
    }

    /// The element as [`Widget::element`] makes it, for a widget that holds
    /// `children`: the widget lays them out, places and paints them by
    /// their place in this list, from 0. DukUI matches each view's
    /// children with the last view's by key, as it does a layout's, so a
    /// child's state follows it (section 8.7).
    fn element_with<V: Uses<C>>(
        element: Self::Element,
        children: impl IntoIterator<Item = Element<V>>,
    ) -> Element<V> {
        let kind = CustomKind::<C, Self> { element, route: V::route(), _commands: PhantomData };
        Element::new(Kind::Widget(Rc::new(kind)), children.into_iter().collect(), true)
    }
}

/// The element of a custom widget `W` in the window's tree.
struct CustomKind<C: Commands, W: Widget<C>> {
    element: W::Element,
    route: Route,
    _commands: PhantomData<fn() -> C>,
}

impl<C: Commands, W: Widget<C>> ElementKind for CustomKind<C, W> {
    fn name(&self) -> &'static str {
        std::any::type_name::<W>()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let widget = W::build(&self.element, cx);
        let route = self.route;
        Box::new(Custom { widget, route, sized: None, _commands: PhantomData::<fn() -> C> })
    }
}

/// A custom widget `W`, kept in the window's tree.
struct Custom<C, W> {
    widget: W,
    /// Where `W`'s commands go, from the view its last element was in.
    route: Route,
    /// The size and the scale it was last asked about.
    sized: Option<(Size, f64)>,
    _commands: PhantomData<fn() -> C>,
}

impl<C: Commands, W: Widget<C>> AnyWidget for Custom<C, W> {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        // The window tree matches a node only with one of the same kind,
        // so another kind's element never reaches this widget.
        let Some(kind) = element.downcast_ref::<CustomKind<C, W>>() else { return };
        self.route = kind.route;
        self.widget.update(&kind.element, cx);
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.widget.layout(cx, room)
    }

    fn baseline(&self) -> Option<f64> {
        self.widget.baseline()
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.widget.paint(cx, painter);
    }

    fn focus(&self) -> Focus {
        if self.widget.focusable() { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.widget.event(&mut cx.sending(self.route), event)
    }

    fn tells_size(&self) -> bool {
        true
    }

    fn sized(&mut self, size: Size, scale: f64) -> Option<Act> {
        if self.sized.replace((size, scale)) == Some((size, scale)) {
            return None;
        }
        let command = self.widget.sized(size, scale)?;
        Some(Act::new(Rc::new(command), self.route))
    }

    fn wants_first(&self, key: &KeyEvent) -> bool {
        self.widget.wants_first(key)
    }

    fn overhears(&self) -> bool {
        self.widget.overhears()
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut Node) {
        self.widget.accessibility(cx, node);
    }
}

// Without the feature, what only a custom widget calls is expected to have
// no caller.
#[cfg(all(test, feature = "unstable-widget-api"))]
mod tests {
    use super::*;
    use crate::access::Role;
    use crate::layout::{Point, Size};
    use crate::testing::TestApp;
    use crate::widget::{KeyPhase, Length, PointerPhase};
    use crate::{Attributes, Component, Cx, IntoElement, SetsValue, Text, format, text_field};
    use dukui_platform::{Key, Named};

    #[derive(Clone, Debug, PartialEq)]
    enum Pick {
        Typed(String),
        Arrow(KeyPhase),
        Sized(f64, f64),
        Heard(bool, bool, usize),
    }

    impl Commands for Pick {
        fn id(&self) -> &'static str {
            match self {
                Pick::Typed(_) => "pick.typed",
                Pick::Arrow(_) => "pick.arrow",
                Pick::Sized(..) => "pick.sized",
                Pick::Heard(..) => "pick.heard",
            }
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    impl SetsValue<String> for Pick {
        fn with_value(self, typed: String) -> Pick {
            Pick::Typed(typed)
        }
    }

    /// A field with results under it, which the Down arrow moves through.
    struct Results;

    #[derive(Default)]
    struct ResultsWidget {
        said: String,
        over: bool,
        within: bool,
        presses: usize,
    }

    impl Widget<Pick> for ResultsWidget {
        type Element = Results;

        fn build(_element: &Results, _cx: &mut BuildCx<'_>) -> Self {
            ResultsWidget::default()
        }

        fn update(&mut self, _element: &Results, cx: &mut UpdateCx<'_>) {
            cx.relayout();
        }

        fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
            self.said = cx.words(&format::number(1234.5));
            let size = cx.layout_child(0, room);
            cx.place_child(0, Point::new(0.0, 0.0));
            room.fit(size)
        }

        fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
            cx.paint_child(0, painter);
        }

        fn sized(&self, size: Size, scale: f64) -> Option<Pick> {
            Some(Pick::Sized(size.width, scale))
        }

        fn wants_first(&self, key: &KeyEvent) -> bool {
            *key.key() == Key::Named(Named::Down)
        }

        fn overhears(&self) -> bool {
            true
        }

        fn event(&mut self, cx: &mut EventCx<'_, Pick>, event: &Event) -> Handled {
            match event {
                Event::Key(key) if self.wants_first(key) => {
                    cx.send(Pick::Arrow(key.phase()));
                    return Handled::Yes;
                }
                Event::Pointer(pointer) => match pointer.phase() {
                    PointerPhase::Enter | PointerPhase::Move => self.over = true,
                    PointerPhase::Leave => self.over = false,
                    PointerPhase::Down => self.presses += 1,
                    _ => return Handled::No,
                },
                Event::Focus(within) => self.within = *within,
                _ => return Handled::No,
            }
            cx.send(Pick::Heard(self.over, self.within, self.presses));
            Handled::No
        }

        fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
            node.set_role(Role::Group);
            node.set_name(self.said.clone());
        }
    }

    #[derive(Default)]
    struct Page {
        typed: String,
        arrows: Vec<KeyPhase>,
        sizes: Vec<(f64, f64)>,
        heard: (bool, bool, usize),
    }

    impl Component for Page {
        type Command = Pick;

        fn view(&self) -> Element<Pick> {
            let field = text_field(&self.typed, Pick::Typed)
                .accessible_name(Text::verbatim("Search"))
                .key(0);
            crate::col![
                ResultsWidget::element_with(Results, [field]).width(Length::Fill),
                crate::text(format!("{:?}", self.arrows)),
                crate::text(format!("sizes: {:?}", self.sizes)),
                crate::text(format!("over, within and presses: {:?}", self.heard)),
                crate::button(Pick::Typed(String::new()))
                    .content(crate::text(Text::from("Clear".to_owned()))),
            ]
        }

        fn run(&mut self, command: Pick, _cx: &mut Cx<Page>) {
            match command {
                Pick::Typed(typed) => self.typed = typed,
                Pick::Arrow(phase) => self.arrows.push(phase),
                Pick::Sized(width, scale) => self.sizes.push((width, scale)),
                Pick::Heard(over, within, presses) => self.heard = (over, within, presses),
            }
        }
    }

    #[test]
    fn a_widget_that_wants_a_key_first_takes_it_and_its_release_and_no_other() {
        let mut app = TestApp::showing(Page::default());
        app.click(Role::TextField, "Search");
        app.type_text("ab");
        app.press("Down");
        app.expect(Role::Label, "[Down, Up]");
        // The field has the other arrows: the cursor goes left of "b".
        app.press("Left");
        app.type_text("c");
        assert_eq!(app.find(Role::TextField, "Search").value(), "acb");
        app.expect(Role::Label, "[Down, Up]");
    }

    #[test]
    fn a_widget_tells_the_size_it_was_given_once_and_again_when_it_is_another() {
        let mut app = TestApp::showing(Page::default());
        app.resize(400, 300);
        app.expect(Role::Label, "sizes: [(400.0, 1.0)]");
        // A layout that gives it the same tells nothing.
        app.click(Role::TextField, "Search");
        app.type_text("ab");
        app.expect(Role::Label, "sizes: [(400.0, 1.0)]");
        app.resize(300, 300);
        app.expect(Role::Label, "sizes: [(400.0, 1.0), (300.0, 1.0)]");
        app.set_text_size(150);
        app.expect(Role::Label, "sizes: [(400.0, 1.0), (300.0, 1.0), (200.0, 1.5)]");
    }

    #[test]
    fn a_widget_that_overhears_hears_the_pointer_and_the_focus_that_one_in_it_takes() {
        let mut app = TestApp::showing(Page::default());
        let heard = |app: &mut TestApp, want| {
            app.expect(Role::Label, &format!("over, within and presses: {want:?}"));
        };
        // The field has the focus from the start.
        app.hover(Role::TextField, "Search");
        heard(&mut app, (true, true, 0));
        app.hover(Role::Label, "[]");
        heard(&mut app, (false, true, 0));
        app.click(Role::TextField, "Search");
        heard(&mut app, (true, true, 1));
        app.press("Tab");
        heard(&mut app, (true, false, 1));
    }

    #[test]
    fn a_widget_reads_a_text_in_the_persons_language_and_again_when_it_changes() {
        let mut app = TestApp::showing(Page::default());
        app.expect(Role::Group, "1,234.5");
        app.set_languages(&["de-DE"], "");
        app.expect(Role::Group, "1.234,5");
    }
}
