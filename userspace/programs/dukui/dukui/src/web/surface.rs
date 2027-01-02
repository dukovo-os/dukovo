// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The part of a view that is the page: its picture, and the person's hands
//! on it.
//!
//! The picture is drawn by a loop on the render thread (`painting.rs`). The
//! widget gives it its place, tells the engine how large that is, passes on
//! what the person does ([`Hands`]), and takes what only it can act on, which
//! the window hands it as [`Event::News`]: the pointer's shape, the text
//! cursor for the input method, a key that the page left.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::KeyEvent as PlatformKey;
use dukui_render::live::LiveScene;
use window_protocols::web;
use window_protocols::web::messages::{Ask, Told};

use super::command::{Inside, WebCommand};
use super::dragging;
use super::input::{self, Hands, Typing};
use super::link::{Dragged, Link, Wish};
use super::menu::On;
use super::news;
use super::painting::{PageLoop, Turn};
use super::person;
use super::tree::PageTree;
use super::view::{Navigation, act};
use crate::access::{self, Role, State};
use crate::command::Route;
use crate::controls::CursorShape;
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::game::link::{self as loops, Link as GameLink};
use crate::game::{GameTheme, PointerLock};
use crate::layout::{Arrangement, Point, Rect, Size, arrange};
use crate::render::Painter;
use crate::style::Token;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    PointerButton, PointerPhase, TextInputState, UpdateCx,
};
use crate::window_tree::env::Inherited;
use crate::{Origin, Standard, Text, text};

/// How large a page's view is when its parent gives it room without end.
const NATURAL: Size = Size::new(800.0, 600.0);

/// The page of `link` as an element, which `name` names for a person who
/// can't see it.
pub(super) fn surface(
    link: &Arc<Link>,
    name: Text,
    takes_input: bool,
    navigates: Option<Navigates>,
) -> Element<WebCommand> {
    let parts = Parts { link: Arc::clone(link), name, takes_input, navigates };
    Element::new(Kind::Widget(Rc::new(parts)), Vec::new(), false)
        .made(MadeAt::here())
        .modified(|modifiers| modifiers.own_ring = true)
}

/// Makes what an app is sent of a page that wants to go elsewhere.
#[derive(Clone)]
pub(super) struct Navigates(pub(super) Rc<dyn Fn(Navigation) -> Act>);

#[derive(Clone)]
struct Parts {
    link: Arc<Link>,
    name: Text,
    /// Whether the person works in the page: not while a question of its is
    /// over it, or where there is none.
    takes_input: bool,
    navigates: Option<Navigates>,
}

impl ElementKind for Parts {
    fn name(&self) -> &'static str {
        "web_page"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        person::tell(cx.env);
        let theme = GameTheme::of(cx.env, Inherited::root(cx.env));
        let turn = Turn::new(&self.link, 0);
        let drawer = Arc::new(GameLink::new::<PageLoop>(turn, None, Route::Own, theme));
        loops::shown();
        let live = LiveScene::drawn_by(cx.env.device_scale(), Arc::<GameLink>::clone(&drawer));
        let widget = Surface {
            parts: self.clone(),
            drawer,
            live,
            serial: None,
            size: None,
            hands: Hands::default(),
            typing: Typing::default(),
            cursor: CursorShape::Default,
            pointer: Point::default(),
            hint: None,
            has_keyboard: false,
            tab: None,
            returned: None,
            is_described: Cell::new(false),
            tree: RefCell::default(),
        };
        widget.begin();
        Box::new(widget)
    }
}

/// The size of the place beside which the words for what the pointer is on
/// stand: that of an ordinary pointer.
const POINTER: Size = Size::new(12.0, 18.0);

struct Surface {
    parts: Parts,
    /// What the loop that draws the page is told through.
    drawer: Arc<GameLink>,
    /// What the loop draws, which holds the link too, for whoever runs it.
    live: LiveScene,
    /// The widget's number in its window, once it was drawn.
    serial: Option<u64>,
    /// The size and the scale that the engine was told.
    size: Option<(Size, f64)>,
    hands: Hands,
    typing: Typing,
    cursor: CursorShape,
    /// Where the pointer is, and what the page says of what is there.
    pointer: Point,
    hint: Option<Rc<Node>>,
    has_keyboard: bool,
    /// Tab brings the focus: forward or, with true, backward.
    tab: Option<bool>,
    /// The key that the page left, which the window does something with now.
    returned: Option<PlatformKey>,
    /// Whether the engine was asked for the page's tree, which costs it work
    /// that is for nothing while nobody reads the window.
    is_described: Cell<bool>,
    tree: RefCell<PageTree>,
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.end();
        self.drawer.close();
        loops::gone();
    }
}

impl Surface {
    /// Shows the page of its link from now on.
    fn begin(&self) {
        let link = &self.parts.link;
        link.drawn_by(Arc::clone(&self.drawer));
        link.ask(Ask::SetShown { shown: true });
    }

    /// Shows it no more. Another view of the page may already.
    fn end(&mut self) {
        let link = &self.parts.link;
        if let Some(serial) = self.serial {
            link.left_by(serial);
            news::forget(serial);
        }
        if link.not_drawn_by(&self.drawer) {
            if self.has_keyboard {
                link.ask(Ask::Focus { focus: web::Focus::Lost });
            }
            if self.is_described.get() {
                link.ask(Ask::SetDescribed { described: false });
            }
            link.ask(Ask::SetShown { shown: false });
        }
    }

    fn send(cx: &mut EventCx<'_>, inside: Inside) {
        cx.send(act(inside));
    }

    fn keyboard(&mut self, has: bool) {
        let tab = self.tab.take();
        if self.has_keyboard == has && tab.is_none() {
            return;
        }
        self.has_keyboard = has;
        let focus = match (has, tab) {
            (false, _) => web::Focus::Lost,
            (true, None) => web::Focus::Given,
            (true, Some(false)) => web::Focus::First,
            (true, Some(true)) => web::Focus::Last,
        };
        self.parts.link.ask(Ask::Focus { focus });
    }

    /// Takes what came for the view.
    fn take_news(&mut self, cx: &mut EventCx<'_>) {
        let updates = self.parts.link.take_tree();
        if !updates.is_empty() {
            let tree = self.tree.get_mut();
            updates.into_iter().for_each(|update| tree.apply(update));
            cx.accessibility_changed();
        }
        for told in self.parts.link.take_view_news() {
            self.take(told, cx);
        }
        if let Some((drag, scale)) = self.parts.link.take_drag() {
            // The engine lets go of the button by itself.
            self.hands.forget_buttons();
            let Dragged { holds, allowed, picture, grab } = drag;
            let at = (grab, scale);
            cx.begin_drag(dragging::begun(&self.parts.link, holds, allowed, picture, at));
        }
        for call in self.parts.link.take_calls() {
            cx.page_calls(call);
        }
        match (self.parts.link.take_wish(), &self.parts.navigates) {
            (None, _) => {}
            (Some(Wish::Ask), _) => cx.send(act(Inside::Ask)),
            // Another program is to know that the address came from a page,
            // also of a link that the person followed.
            (Some(Wish::Leave { page, .. }), None) => {
                cx.send_as(Origin::page(&page), act(Inside::Ask));
            }
            // An app that decides itself is sent where the page wants to go,
            // and the engine that it does not go there.
            (Some(Wish::Leave { question, page, to }), Some(navigates)) => {
                let origin = if to.clicked { Origin::Person } else { Origin::page(&page) };
                cx.send_as(origin.clone(), navigates.0(to));
                cx.send_as(origin, act(Inside::Answered(question, false)));
            }
        }
    }

    fn take(&mut self, told: Told, cx: &mut EventCx<'_>) {
        match told {
            Told::Cursor { shape } => {
                self.cursor = input::cursor_of(shape);
                cx.set_cursor(self.cursor);
            }
            // The window server takes no picture from an app for its pointer.
            Told::CursorPicture { .. } => {
                self.cursor = CursorShape::Default;
                cx.set_cursor(self.cursor);
            }
            Told::Hint { words, link } => self.hint = hint_of(&words, &link),
            Told::KeyUnused { number } => {
                if let Some(key) = self.hands.unused(number) {
                    self.returned = Some(key.clone());
                    cx.give_back(key);
                }
            }
            Told::FocusLeft { backward } => cx.leave_focus(backward),
            Told::Field { field, x, y, width, height } => {
                self.typing.field(field, (x, y), (width, height));
            }
            Told::FieldText { text, cursor, anchor } => self.typing.text(text, cursor, anchor),
            Told::Selected { text } => {
                cx.set_primary_selection((!text.is_empty()).then_some(text));
            }
            Told::DragTakes { does } => {
                self.parts.link.over(|over| over.answered(does));
                cx.drag_asks_again();
            }
            Told::Menu { menu, on, x, y, .. } => {
                self.parts.link.set_menu(On { number: menu, what: on });
                cx.open_menu(Point::new(f64::from(x), f64::from(y)));
            }
            _ => {}
        }
    }

    /// The commands that a mouse's own buttons are.
    fn standard_of(button: Option<PointerButton>) -> Option<Standard> {
        match button? {
            PointerButton::Back => Some(Standard::Back),
            PointerButton::Forward => Some(Standard::Forward),
            _ => None,
        }
    }
}

impl AnyWidget for Surface {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Parts>() else { return };
        if !Arc::ptr_eq(&self.parts.link, &next.link) {
            self.end();
            self.parts.link = Arc::clone(&next.link);
            (self.hands, self.typing) = (Hands::default(), Typing::default());
            (self.serial, self.size, self.has_keyboard) = (None, None, false);
            (self.is_described, self.tree) = (Cell::new(false), RefCell::default());
            cx.accessibility_changed();
            self.cursor = CursorShape::Default;
            self.drawer.give(Box::new(Turn::new(&next.link, 0)));
            self.begin();
            cx.relayout();
        }
        if self.parts.name != next.name {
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

    fn tells_size(&self) -> bool {
        true
    }

    fn sized(&mut self, size: Size, scale: f64) -> Option<Act> {
        if self.size != Some((size, scale)) {
            self.size = Some((size, scale));
            self.parts.link.set_scale(scale);
            let (width, height) = (whole(size.width), whole(size.height));
            let link = &self.parts.link;
            link.ask(Ask::SetSize { width, height, scale: whole((scale * 120.0).round()) });
        }
        None
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        person::tell(cx.walk.env);
        self.parts.link.watched_by(cx.serial());
        self.drawer.shown_by(cx.serial(), GameTheme::of(cx.walk.env, cx.inherited));
        if !self.parts.link.has_picture() {
            painter.fill(&cx.bounds(), cx.color(Token::Background));
        }
        painter.live(&self.live, cx.bounds());
    }

    fn focus(&self) -> Focus {
        if self.parts.takes_input { Focus::Stop } else { Focus::None }
    }

    fn plays(&self) -> bool {
        true
    }

    fn captures(&self, key: &PlatformKey) -> bool {
        self.parts.takes_input && !input::is_the_window_s(key)
    }

    fn tab_comes(&mut self, backward: bool) {
        self.tab = Some(backward);
        // With no other stop in the window the focus is here already.
        if self.has_keyboard {
            self.keyboard(true);
        }
    }

    fn game(&self) -> Option<&Arc<GameLink>> {
        Some(&self.drawer)
    }

    fn text_input(&self) -> Option<TextInputState> {
        self.typing.state().filter(|_| self.parts.takes_input)
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let link = Arc::clone(&self.parts.link);
        match event {
            Event::News => {
                self.take_news(cx);
                return Handled::Yes;
            }
            Event::Focus(has) => {
                self.keyboard(*has && self.parts.takes_input);
                return Handled::Yes;
            }
            Event::PointerLock(PointerLock::Free) => return Handled::Yes,
            Event::Action(action) => {
                if *action == access::Action::ShowMenu {
                    link.set_menu(On::default());
                }
                let ask = cx.part().and_then(|part| self.tree.get_mut().act(part, action));
                let Some(ask) = ask.filter(|_| self.parts.takes_input) else {
                    return Handled::No;
                };
                link.ask(ask);
                return Handled::Yes;
            }
            _ if !self.parts.takes_input => return Handled::No,
            Event::Pointer(pointer) => {
                cx.set_cursor(self.cursor);
                self.pointer = pointer.position();
                if pointer.phase() == PointerPhase::Leave {
                    self.hint = None;
                }
                if let Some(standard) = Self::standard_of(pointer.button()) {
                    if pointer.phase() == PointerPhase::Down {
                        Self::send(cx, Inside::Standard(standard));
                    }
                    return Handled::Yes;
                }
                // The window gives it the focus for the press, and says so
                // only after this.
                if pointer.phase() == PointerPhase::Down {
                    self.keyboard(true);
                }
                self.hands.pointer(pointer, &link);
            }
            // The wheel zooms with Ctrl held, as in a browser.
            Event::Scroll(scroll) if scroll.modifiers().control && !scroll.precise() => {
                let closer = scroll.delta().y < 0.0;
                let standard = if closer { Standard::ZoomIn } else { Standard::ZoomOut };
                Self::send(cx, Inside::Standard(standard));
            }
            Event::Scroll(scroll) => input::scroll(scroll, &link),
            Event::Key(key) => {
                if self.returned.take_if(|returned| *returned == key.to_platform()).is_some() {
                    return Handled::No;
                }
                if input::pastes(key) {
                    link.hold();
                    Self::send(cx, Inside::PasteKey);
                }
                self.hands.key(key, &link);
            }
            Event::Compose(composition) => self.typing.compose(composition, &link),
            Event::Commit(text) => self.typing.commit(text, &link),
            Event::DeleteAround(before, after) => self.typing.delete(*before, *after, &link),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn part_card(&self, _on_card: bool) -> Option<(Rc<Node>, Rect)> {
        Some((Rc::clone(self.hint.as_ref()?), Rect::new(self.pointer, POINTER)))
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::WebView);
        node.set_name(self.parts.name.clone());
        if !self.is_described.replace(true) {
            self.parts.link.describe();
        }
        let mut tree = self.tree.borrow_mut();
        if tree.is_empty() {
            node.set_state(State::Busy);
        }
        tree.describe(cx.bounds().origin, node);
    }
}

/// The card of what the page says of the place under the pointer: its words,
/// and where a link to a site goes. None when it says nothing.
fn hint_of(words: &str, link: &str) -> Option<Rc<Node>> {
    let is_site = ["https://", "http://"].iter().any(|scheme| link.starts_with(scheme));
    let link = if is_site { link } else { "" };
    let lines = [words.trim(), link].into_iter().filter(|line| !line.is_empty());
    let lines: Vec<Element<()>> = lines.map(|line| text(Text::data(line)).into_element()).collect();
    (!lines.is_empty()).then(|| arrange(Arrangement::Col, lines).spacing(0.0).node)
}

/// A length as the protocol has it, so that no part of the view stays empty.
#[expect(clippy::cast_possible_truncation, reason = "no view is so large")]
#[expect(clippy::cast_sign_loss, reason = "held to 0")]
fn whole(length: f64) -> u32 {
    length.max(0.0).ceil() as u32
}
