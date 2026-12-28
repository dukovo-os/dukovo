// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget of a font field: a box with the family's name written in
//! itself, which opens the list of the others (`panel`).

use std::any::Any;
use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Family, Laid, TextStyle};
use dukui_tokens::Token;

use super::FontFamily;
use super::panel::{FontCmd, LINES, Line, Shows, how_many};
use super::scripts;
use crate::access::{self, Action, Role, State};
use crate::collate;
use crate::command::label_message;
use crate::controls::look::{Shown, Touch, control_height, from_start, same_act};
use crate::controls::own::Own;
use crate::controls::paint_drop_box;
use crate::element::{Act, Element, ElementKind, Node};
use crate::popover::with_gap;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyPhase,
    LayoutCx, PaintCx, PopupEvent, Surface, SurfaceKind, UpdateCx,
};
use crate::window_tree::env::Env;

/// How wide the field is where nothing sets a width.
const WIDTH: f64 = 200.0;

/// Room around the name, and for the arrow at the end.
const ACROSS: f64 = 8.0;
const ARROW: f64 = 20.0;

/// The gap between the field and its list, and before the box with the size.
const GAP: f64 = 4.0;

/// A font field as its element says.
#[derive(Clone)]
pub(super) struct FieldKind {
    pub(super) family: FontFamily,
    /// The command made for the family that shows, which names the field
    /// and which the window says whether it can run.
    pub(super) shown: Act,
    pub(super) send: Rc<dyn Fn(FontFamily) -> Act>,
}

impl ElementKind for FieldKind {
    fn name(&self) -> &'static str {
        "font_field"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FieldWidget {
            shown: Shown::of(cx.env, &self.shown),
            is_there: cx.env.shaper.has_family(self.family.name()),
            kind: self.clone(),
            touch: Touch::default(),
            words: None,
            open: None,
            is_opening: false,
            version: 0,
            size: Size::default(),
        })
    }
}

struct FieldWidget {
    kind: FieldKind,
    shown: Shown,
    /// Whether the family is on this computer.
    is_there: bool,
    touch: Touch,
    words: Option<Arc<Laid>>,
    open: Option<Open>,
    /// Whether the list opens with the next layout, which knows the words
    /// of the person's language.
    is_opening: bool,
    /// Changes whenever the list does.
    version: u64,
    size: Size,
}

/// A family that the list can show.
pub(super) struct Entry {
    pub(super) family: Family,
    pub(super) group: String,
    sample: Arc<str>,
    /// Its name as a search sees it, once one was made.
    folded: OnceCell<String>,
}

impl Entry {
    fn new(family: Family, group: String, sample: Arc<str>) -> Entry {
        Entry { family, group, sample, folded: OnceCell::new() }
    }
}

/// Whether `letter` is a mark without a shape: one that sets the direction
/// of a text, or joins or parts letters.
fn is_format_mark(letter: char) -> bool {
    matches!(letter, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}')
}

/// The list while it is open.
struct Open {
    /// Every family there is, in the list's order.
    entries: Vec<Entry>,
    /// The family that was chosen as it opened.
    chosen: String,
    query: String,
    /// The lines of what was found.
    lines: Vec<Line>,
    /// How many families were found.
    count: usize,
    /// The place among them of the one that the keys are on.
    lit: usize,
    /// The first line that shows.
    top: usize,
    content: Rc<Node>,
}

/// The families of the window's fonts as the list has them: those that write
/// the person's language first, and then the others by their scripts.
pub(super) fn entries(env: &Env) -> Vec<Entry> {
    let own = env.text(&Text::message("dukui-font-sample"));
    let own_group = scripts::own_group(&own).map(|name| env.text(&Text::message(name)));
    let mut entries: Vec<Entry> = env
        .shaper
        .families()
        .into_iter()
        .filter_map(|family| {
            let (name, sample) = scripts::of(&family, &own)?;
            let group = env.text(&Text::message(name));
            Some(Entry::new(family, group, sample.into()))
        })
        .collect();
    entries.sort_by(|one, other| {
        let is_other = |entry: &Entry| Some(&entry.group) != own_group.as_ref();
        is_other(one)
            .cmp(&is_other(other))
            .then_with(|| collate::compare(&one.group, &other.group))
            .then_with(|| collate::compare(&one.family.name, &other.family.name))
    });
    entries
}

impl Open {
    fn new(entries: Vec<Entry>, chosen: &str) -> Open {
        let mut open = Open {
            entries,
            chosen: chosen.to_owned(),
            query: String::new(),
            lines: Vec::new(),
            count: 0,
            lit: 0,
            top: 0,
            content: Element::<Own>::empty().node,
        };
        open.find();
        open
    }

    /// Lists the families whose name, or whose script's, holds what is
    /// searched for. The light is on the first whose name begins with that,
    /// or else on the first; with nothing searched for, on the chosen one.
    fn find(&mut self) {
        let language = crate::i18n::locale();
        // Marks that turn or join letters are not typed.
        let fold = |words: &str| {
            let is_typed = |letter: &char| !letter.is_control() && !is_format_mark(*letter);
            let typed: String = words.chars().filter(is_typed).collect();
            collate::fold(&typed, &language)
        };
        let wanted = fold(self.query.trim());
        let is_all = wanted.is_empty();
        (self.lines, self.count) = (Vec::new(), 0);
        let mut best = None;
        for of_group in self.entries.chunk_by(|one, next| one.group == next.group) {
            let group = &of_group[0].group;
            let is_of_group = is_all || fold(group).contains(&wanted);
            let mut shows = false;
            for entry in of_group {
                let folded = || entry.folded.get_or_init(|| fold(&entry.family.name));
                if !is_of_group && !folded().contains(&wanted) {
                    continue;
                }
                if !shows {
                    self.lines.push(Line::Group(group.clone()));
                    shows = true;
                }
                let is_best = if is_all {
                    *entry.family.name == *self.chosen
                } else {
                    folded().starts_with(&wanted)
                };
                if is_best && best.is_none() {
                    best = Some(self.count);
                }
                let (family, sample) = (Arc::clone(&entry.family.name), Arc::clone(&entry.sample));
                self.lines.push(Line::Font { family, sample, at: self.count });
                self.count += 1;
            }
        }
        (self.lit, self.top) = (0, 0);
        self.light(best.unwrap_or(0));
    }

    /// Puts the light on the family at place `at` and shows it, with the
    /// name of its group where it is the first of it.
    fn light(&mut self, at: usize) {
        self.lit = at;
        let is_lit = |line: &Line| matches!(line, Line::Font { at, .. } if *at == self.lit);
        let Some(line) = self.lines.iter().position(is_lit) else { return };
        let is_first = matches!(self.lines[line - 1], Line::Group(_));
        let first = if is_first { line - 1 } else { line };
        self.top = self.top.min(first).max((line + 1).saturating_sub(LINES));
    }

    fn lit(&self) -> Option<&Arc<str>> {
        self.lines.iter().find_map(|line| match line {
            Line::Font { family, at, .. } if *at == self.lit => Some(family),
            _ => None,
        })
    }

    fn scroll_by(&mut self, lines: isize) {
        let last = self.lines.len().saturating_sub(LINES);
        self.top = self.top.saturating_add_signed(lines).min(last);
    }
}

impl FieldWidget {
    /// Describes the list again, if it is open.
    fn describe(&mut self) {
        let Some(open) = &mut self.open else { return };
        let shows = Shows {
            name: label_message(&*self.kind.shown.command),
            query: &open.query,
            lines: &open.lines[open.top..open.lines.len().min(open.top + LINES)],
            count: open.count,
            lit: open.lit,
            chosen: self.kind.family.name(),
        };
        open.content = shows.surface();
        self.version += 1;
    }

    fn open(&mut self, cx: &mut EventCx<'_>) {
        self.is_opening = true;
        cx.relayout();
        cx.accessibility_changed();
    }

    fn close(&mut self, cx: &mut EventCx<'_>) {
        self.open = None;
        cx.repaint();
        cx.accessibility_changed();
    }

    /// Sends the family called `name`, if it is another, and closes the
    /// list.
    fn pick(&mut self, cx: &mut EventCx<'_>, name: &str) {
        if self.kind.family.name() != name && self.shown.available {
            cx.send_edit((self.kind.send)(FontFamily::new(name)));
        }
        self.close(cx);
    }

    /// Does what a part of the list sent.
    fn own(&mut self, cx: &mut EventCx<'_>, command: &FontCmd) {
        let Some(open) = &mut self.open else { return };
        match command {
            FontCmd::Find(query) => {
                query.clone_into(&mut open.query);
                open.find();
                cx.announce(how_many(open.count));
            }
            FontCmd::Move(by) => {
                let last = open.count.saturating_sub(1);
                let at = open.lit.saturating_add_signed(*by).min(last);
                if at != open.lit {
                    open.light(at);
                    // The focus stays in the field to search in, so the
                    // reader is told where the light went.
                    if let Some(family) = open.lit() {
                        cx.announce(Text::data(family));
                    }
                }
            }
            FontCmd::Scroll(lines) => open.scroll_by(*lines),
            FontCmd::Take => {
                if let Some(family) = open.lit().cloned() {
                    self.pick(cx, &family);
                }
            }
            FontCmd::Pick(name) => self.pick(cx, name),
            FontCmd::Close => self.close(cx),
        }
        self.describe();
    }

    /// The words in the box, and the style they are written in.
    fn words(&self, env: &Env) -> (String, TextStyle) {
        let family = self.kind.family.name();
        if self.is_there {
            (family.to_owned(), TextStyle::body().font(family))
        } else {
            (env.text(&self.gone()), TextStyle::body())
        }
    }

    /// What is said of a family that is not on this computer.
    fn gone(&self) -> Text {
        Text::message("dukui-font-gone").arg("family", self.kind.family.name())
    }
}

impl AnyWidget for FieldWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<FieldKind>() else { return };
        let shown = Shown::of(cx.env, &kind.shown);
        let is_there = cx.env.shaper.has_family(kind.family.name());
        let is_other = kind.family != self.kind.family || is_there != self.is_there;
        if is_other
            || shown.available != self.shown.available
            || shown.reason != self.shown.reason
            || !same_act(&kind.shown, &self.kind.shown)
        {
            cx.relayout();
            cx.accessibility_changed();
        }
        (self.kind, self.shown, self.is_there) = (kind.clone(), shown, is_there);
        if !self.shown.available {
            (self.open, self.is_opening) = (None, false);
        }
        if is_other {
            self.describe();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        self.size = room.fit(Size::new(WIDTH, height));
        let inside = (self.size.width - 2.0 * ACROSS - ARROW).max(0.0);
        let (words, style) = self.words(cx.env());
        self.words = Some(cx.line(&words, &style, Some(inside)));
        if std::mem::take(&mut self.is_opening) {
            self.open = Some(Open::new(entries(cx.env()), self.kind.family.name()));
            self.describe();
        }
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        paint_drop_box(
            cx,
            painter,
            self.open.is_some(),
            self.touch,
            self.shown.available,
            |painter| {
                let Some(words) = &self.words else { return };
                let x = from_start(bounds, cx.direction(), ACROSS, words.size().width);
                let y = bounds.top() + ((bounds.height() - words.size().height) / 2.0).round();
                let is_plain = self.shown.available && self.is_there;
                let ink = cx.color(if is_plain { Token::Text } else { Token::Muted });
                words.paint(painter, Point::new(x, y), ink, Antialias::Gray);
            },
        );
        if cx.ringed() {
            let ring = RoundedRect::new(bounds.inset(-1.0), cx.token_size("corner.field") + 1.0);
            painter.stroke(&ring, cx.color(Token::Focus), &StrokeStyle::new(2.0));
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let open = self.open.as_ref()?;
        let anchor = Rect::new(Point::new(0.0, 0.0), self.size);
        Some(Surface {
            content: Rc::clone(&open.content),
            version: self.version,
            kind: SurfaceKind::Popup {
                anchor: Some(with_gap(anchor, Edge::Bottom, GAP)),
                anchor_edge: Edge::Bottom,
                gravity: Edge::Bottom,
                offset: (0.0, 0.0),
                grab: true,
                pointer: true,
            },
        })
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Own(sent) => {
                if let Some(command) = sent.of::<FontCmd>() {
                    self.own(cx, command);
                }
                return Handled::Yes;
            }
            Event::Popup(PopupEvent::Dismiss) => {
                self.close(cx);
                return Handled::Yes;
            }
            _ => {}
        }
        if !self.shown.available {
            return Handled::No;
        }
        let toggles = match event {
            Event::Action(Action::Expand | Action::Collapse) => true,
            Event::Key(key) => {
                key.phase() == KeyPhase::Down
                    && matches!(key.key(), Key::Named(Named::Down | Named::Up))
            }
            _ => false,
        };
        let touched = self.touch.event(event, cx.size());
        if touched.is_some_and(|touched| touched.changed) {
            cx.repaint();
        }
        if toggles || touched.is_some_and(|touched| touched.activated) {
            if self.open.is_some() {
                self.close(cx);
            } else {
                self.open(cx);
            }
        }
        if toggles || touched.is_some() { Handled::Yes } else { Handled::No }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::ComboBox);
        node.name_by_command(&*self.kind.shown.command);
        node.set_value_text(if self.is_there {
            Text::data(self.kind.family.name())
        } else {
            self.gone()
        });
        if !self.is_there {
            node.set_description(Text::message("dukui-font-gone-why"));
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => {
                let is_open = self.open.is_some();
                node.set_state(if is_open { State::Expanded } else { State::Collapsed });
                node.add_action(Action::Default);
                node.add_action(if is_open { Action::Collapse } else { Action::Expand });
            }
        }
    }
}

/// A font field with the box for its size after it. A form shows the
/// field's label for both.
#[derive(Clone)]
pub(super) struct SizedKind {
    pub(super) shown: Act,
}

impl ElementKind for SizedKind {
    fn name(&self) -> &'static str {
        "font_and_size"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(SizedWidget)
    }
}

struct SizedWidget;

impl AnyWidget for SizedWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    /// The size keeps its width, and the name gives way.
    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let sized = cx.measure(1, Constraints::loose(room.max));
        let left = (room.max.width - sized.width - GAP).max(0.0);
        let field = cx.measure(0, Constraints::loose(Size::new(left, room.max.height)));
        let size =
            room.fit(Size::new(field.width + GAP + sized.width, field.height.max(sized.height)));
        cx.place(0, Point::new(0.0, 0.0), field);
        cx.place(1, Point::new(field.width + GAP, 0.0), sized);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

#[cfg(test)]
mod tests {
    use super::{Entry, Family, LINES, Line, Open};

    /// A list of 30 families that write Latin and one that writes Greek,
    /// with the light on `chosen`.
    fn long(chosen: &str) -> Open {
        let entry = |name: String, group: &str| {
            let family = Family { name: name.into(), scripts: Vec::new(), faces: Vec::new() };
            Entry::new(family, group.to_owned(), "".into())
        };
        let latin = (0..30).map(|number| entry(format!("Latin {number:02}"), "Latin"));
        let entries = latin.chain([entry("Attic".to_owned(), "Greek")]).collect();
        Open::new(entries, chosen)
    }

    fn shows(open: &Open, name: &str) -> bool {
        let shown = open.lines.iter().skip(open.top).take(LINES);
        shown.into_iter().any(|line| matches!(line, Line::Font { family, .. } if **family == *name))
    }

    #[test]
    fn a_long_list_opens_at_the_family_that_is_held() {
        let open = long("Latin 20");
        assert_eq!(open.lit().map(|name| &**name), Some("Latin 20"));
        assert!(shows(&open, "Latin 20"));
        assert!(!shows(&open, "Latin 00"));
    }

    #[test]
    fn the_light_stays_in_sight_and_brings_the_name_of_its_group() {
        let mut open = long("Latin 00");
        for at in (0..open.count).chain((0..open.count).rev()) {
            open.light(at);
            let name = open.lit().expect("a family").to_string();
            assert!(shows(&open, &name), "{name}");
        }
        assert_eq!(open.top, 0, "the first family shows with its group");
        open.light(30);
        let shown = &open.lines[open.top..];
        assert!(shown.contains(&Line::Group("Greek".to_owned())));
    }

    #[test]
    fn a_search_lights_the_first_name_that_begins_with_it() {
        let mut open = long("Latin 20");
        let mut search = |query: &str| {
            query.clone_into(&mut open.query);
            open.find();
            (open.count, open.lit().map(ToString::to_string))
        };
        assert_eq!(search("2"), (12, Some("Latin 02".to_owned())), "none begins with it");
        assert_eq!(search("at"), (31, Some("Attic".to_owned())), "all hold it");
        assert_eq!(search("greek"), (1, Some("Attic".to_owned())), "by its script");
        assert_eq!(search("none"), (0, None));
        assert_eq!(search(" "), (31, Some("Latin 20".to_owned())), "back at the chosen one");
    }

    #[test]
    fn a_list_that_opens_folds_no_name_for_a_search() {
        let mut open = long("Latin 20");
        let folded = |open: &Open| open.entries.iter().filter(|e| e.folded.get().is_some()).count();
        assert_eq!(folded(&open), 0);
        open.query = "latin 1".to_owned();
        open.find();
        assert_eq!(folded(&open), 31);
    }

    #[test]
    fn a_name_with_marks_of_direction_is_found_as_it_reads() {
        let family = Family {
            name: "\u{202A}Al\u{200E}ef\u{202C}".into(),
            scripts: Vec::new(),
            faces: Vec::new(),
        };
        let entries = vec![Entry::new(family, "Hebrew".to_owned(), "".into())];
        let mut open = Open::new(entries, "");
        open.query = "alef".to_owned();
        open.find();
        assert_eq!(open.count, 1);
    }

    #[test]
    fn the_wheel_stops_at_both_ends_and_leaves_the_light() {
        let mut open = long("Latin 00");
        open.scroll_by(-3);
        assert_eq!(open.top, 0);
        open.scroll_by(1000);
        assert_eq!(open.lines.len() - open.top, LINES);
        assert_eq!(open.lit().map(|name| &**name), Some("Latin 00"));
    }
}
