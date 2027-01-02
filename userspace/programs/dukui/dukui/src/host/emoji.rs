// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The emoji and symbols picker in a window (section 14.6 of the design):
//! opened by the standard `EmojiAndSymbols` command a focused text control
//! handles, from its key or the palette, or by `cx.pick_emoji`, and shown
//! on a popup of its own as the command palette is, beside the caret.
//!
//! While the picker is open it takes every key first (`emoji_key`) and
//! every press of the pointer (`emoji_pointer`); the focus, which it moves
//! to its search field, goes back to where it was when it closes. A pick
//! ends it: the text is committed to the control that had the focus, or
//! sent as the answer of `cx.pick_emoji`; closing it any other way answers
//! `None`. What the person picked and their skin tone are kept by the
//! runtime (`emoji::Remembered`), but for a private window's. When the picker opens in the wrong
//! place, compare its anchor with `WindowTree::focused_caret`.

use std::rc::Rc;

use dukui_platform::{Key, KeyEvent as PlatformKey, Named, Platform, PointerEvent, PointerKind};

use super::palette::layer::field;
use super::surfaces::Overlay;
use super::{Common, WindowHost};
use crate::Text;
use crate::access::Politeness;
use crate::element::Node;
use crate::emoji::{
    ANCHOR_GAP, Cell, Glyph, LINES, ListLine, Move, Pick, Picker, Row, Section, Tone, data, overlay,
};
use crate::keymap;
use crate::layout::{Point, Rect, Size};
use crate::popover::with_gap;
use crate::runtime::Asking;
use crate::widget::{Edge, Event, SurfaceKind};
use crate::window_tree::NodeRef;
use crate::window_tree::env::Direction;

use super::palette::OVERLAY;

/// The ID of the standard command that opens the picker in the keymap,
/// whose key closes it too.
const COMMAND: &str = "edit.emoji-and-symbols";

/// What a window keeps of its emoji picker.
#[derive(Default)]
pub(super) struct Emoji {
    open: Option<Open>,
}

impl Emoji {
    #[cfg(feature = "testing")]
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

/// The picker while it is open.
struct Open {
    picker: Picker,
    /// What the picker sits beside, in the window's logical pixels.
    anchor: Rect,
    /// What a pick does.
    purpose: Purpose,
    /// The widget that had the focus, which has it again once the picker
    /// closes, wherever a view that has come since has moved it.
    restore: Option<NodeRef>,
    /// The root's child of the surface the focus was in, which the picker
    /// opens over: a dialog's field's picker is placed against the dialog.
    within: Option<usize>,
}

/// What picking an emoji does.
enum Purpose {
    /// Commits it to the control that had the focus.
    Commit,
    /// Answers `cx.pick_emoji`.
    Ask(Pick),
}

impl WindowHost {
    /// The picker's surface while it is open: below its anchor, from its
    /// start edge.
    pub(super) fn emoji_surface(&self) -> Option<Overlay> {
        let open = self.emoji.open.as_ref()?;
        let content = self.emoji_node(open);
        let (below, from) = match self.tree.env().direction {
            Direction::LeftToRight => (Edge::BottomLeft, Edge::BottomRight),
            Direction::RightToLeft => (Edge::BottomRight, Edge::BottomLeft),
        };
        Some(Overlay {
            content,
            // The gap is in the anchor, not in an offset, which the window
            // server would not turn over when it flips the popup.
            anchor: with_gap(open.anchor, Edge::Bottom, ANCHOR_GAP),
            within: open.within,
            kind: SurfaceKind::Popup {
                anchor: None,
                anchor_edge: below,
                gravity: from,
                offset: (0.0, 0.0),
                grab: true,
                pointer: true,
            },
        })
    }

    /// The picker's elements for what `open` holds.
    fn emoji_node(&self, open: &Open) -> Rc<Node> {
        let env = self.tree.env();
        let message = |name: &str| env.text(&Text::message(format!("dukui-emoji-{name}")));
        let picker = &open.picker;
        let field = field(message("search"), picker.query().to_owned(), message("placeholder"));
        let tones = Tone::ALL
            .into_iter()
            .map(|tone| Glyph {
                text: data().waving_hand(tone).to_owned(),
                name: message(&format!("tone-{}", tone.key())),
                description: None,
                chosen: tone == picker.tone(),
            })
            .collect();
        overlay(
            self.window_size().width,
            (message("title"), message("tones")),
            field,
            tones,
            self.lines(open),
        )
    }

    /// The lines of the list that show.
    fn lines(&self, open: &Open) -> Vec<ListLine> {
        let env = self.tree.env();
        let rows = open.picker.visible();
        if rows.is_empty() {
            return vec![ListLine::Empty(env.text(&Text::message("dukui-emoji-none")))];
        }
        rows.into_iter()
            .map(|row| match row {
                Row::Title(Section::Recent) => {
                    ListLine::Title(env.text(&Text::message("dukui-emoji-recent")))
                }
                Row::Title(Section::Group(group)) => ListLine::Title(
                    env.text(&Text::message(format!("dukui-emoji-group-{}", group.key()))),
                ),
                Row::Cells(cells, first) => ListLine::Cells(
                    cells
                        .iter()
                        .enumerate()
                        .map(|(at, cell)| Glyph {
                            text: cell.text.clone(),
                            name: self.cell_name(cell),
                            description: cell
                                .recent
                                .then(|| env.text(&Text::message("dukui-emoji-recent"))),
                            chosen: open.picker.chosen() == Some(first + at),
                        })
                        .collect(),
                ),
            })
            .collect()
    }

    /// What the screen reader reads for `cell`: its name, and its skin tone
    /// when it has one.
    fn cell_name(&self, cell: &Cell) -> String {
        let Some(entry) = cell.entry else { return cell.text.clone() };
        let language = crate::i18n::locale().language;
        let name = data().entries()[entry].name_in(language.as_str());
        if cell.tone == Tone::Plain {
            return name.to_owned();
        }
        let env = self.tree.env();
        let tone = env.text(&Text::message(format!("dukui-emoji-tone-{}", cell.tone.key())));
        env.text(&Text::message("dukui-emoji-toned").arg("name", name).arg("tone", tone))
    }

    /// Whether the picker is open, which then takes the focus asks of the
    /// app's components for the place the focus returns to.
    pub(super) fn emoji_restores_focus(&mut self, path: &[usize]) -> bool {
        match &mut self.emoji.open {
            Some(open) => {
                open.restore = self.tree.node_ref(path);
                true
            }
            None => false,
        }
    }

    /// Opens the picker beside the caret of the focused text control,
    /// which the pick is committed to, as the control's `EmojiAndSymbols`
    /// asks.
    pub(super) fn open_emoji_to_type<P: Platform>(&mut self, app: &mut Common<P>) {
        self.open_emoji(app, Purpose::Commit);
    }

    /// Whether `key` is a shortcut of `EmojiAndSymbols`.
    fn emoji_style_keys(&self, key: &PlatformKey) -> bool {
        self.tree
            .env()
            .keymap
            .style_keys(COMMAND)
            .iter()
            .any(|keys| matches!(keys.as_slice(), [only] if keymap::matches(only, key)))
    }

    /// Opens the picker for the asks `cx.pick_emoji` made in the window
    /// since the last call. One that comes while an overlay is open is
    /// answered `None` at once, so the picker never opens under another.
    pub(super) fn open_emoji_asks<P: Platform>(&mut self, app: &mut Common<P>) {
        for ask in app.runtime.take_emoji_asks(self.root) {
            if self.emoji.open.is_some() || self.palette_open() {
                self.answer_ask(app, ask, None);
            } else {
                self.open_emoji(app, Purpose::Ask(ask));
            }
        }
    }

    fn open_emoji<P: Platform>(&mut self, app: &mut Common<P>, purpose: Purpose) {
        if self.app_view().is_none() {
            if let Purpose::Ask(ask) = purpose {
                self.answer_ask(app, ask, None);
            }
            return;
        }
        self.lay_out(app);
        let anchor = self
            .tree
            .focused_caret()
            .or_else(|| self.tree.focused_place())
            .unwrap_or_else(|| self.middle());
        let restore = self.tree.focused_ref();
        let within = self.surface_of(self.tree.focus());
        let remembered = app.runtime.remembered_emoji();
        let picker = Picker::new(remembered.recent().to_vec(), remembered.tone());
        self.emoji.open = Some(Open { picker, anchor, purpose, restore, within });
        self.reshow(app);
        self.lay_out(app);
        self.tree.show_ring(true);
    }

    /// A place in the upper middle of the window, for a picker with no
    /// control to sit beside.
    fn middle(&self) -> Rect {
        let text_size = self.tree.env().text_size;
        let width = f64::from(self.size.width) / text_size;
        let height = f64::from(self.size.height) / text_size;
        Rect::new(Point::new(width / 2.0, height / 3.0), Size::new(0.0, 0.0))
    }

    /// Takes `key` while the picker is open. Returns whether it was taken.
    pub(super) fn emoji_key<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        key: &PlatformKey,
    ) -> bool {
        if self.emoji.open.is_none() {
            return false;
        }
        if !key.pressed {
            return true;
        }
        let held = key.modifiers;
        let commands = held.control || held.alt || held.logo;
        // The key that opened the picker, held, repeats into it: only a
        // press of its own closes it.
        let toggles = commands && !key.repeat && self.emoji_style_keys(key);
        if !toggles && self.emoji_focus_key(app, key) {
            return true;
        }
        let reading_left = self.tree.env().direction == Direction::RightToLeft;
        let Some(open) = &mut self.emoji.open else { return true };
        let picker = &mut open.picker;
        let (before, after) = if reading_left { (1, -1) } else { (-1, 1) };
        let page = isize::try_from(LINES).unwrap_or(1) - 1;
        let was = picker.chosen_cell().cloned();
        match &key.key {
            _ if toggles => return self.finish_emoji(app, None),
            Key::Named(Named::Escape) => return self.finish_emoji(app, None),
            Key::Named(Named::Enter) => {
                let text = picker.chosen_cell().map(|cell| cell.text.clone());
                return self.finish_emoji(app, text);
            }
            Key::Named(Named::Left) => picker.go(Move::Along(before)),
            Key::Named(Named::Right) => picker.go(Move::Along(after)),
            Key::Named(Named::Up) => picker.go(Move::Down(-1)),
            Key::Named(Named::Down) => picker.go(Move::Down(1)),
            Key::Named(Named::PageUp) => picker.go(Move::Down(-page)),
            Key::Named(Named::PageDown) => picker.go(Move::Down(page)),
            Key::Named(Named::Home) => picker.go(Move::First),
            Key::Named(Named::End) => picker.go(Move::Last),
            Key::Named(Named::Backspace) => picker.backspace(),
            _ => picker.type_in(key.text.as_deref().filter(|_| !commands).unwrap_or_default()),
        }
        self.reshow(app);
        self.say_chosen_emoji(was.as_ref());
        true
    }

    /// Takes a key that moves the focus: Tab goes between the search field
    /// and the skin tones, and the arrows move among the tones, choosing
    /// the one they reach. Returns whether `key` was such a key; the other
    /// arrows move among the emoji.
    fn emoji_focus_key<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) -> bool {
        let Some(step) = self.focus_step(key) else { return false };
        if let Some(moved) = self.tree.move_focus(step)
            && moved.chooses
            && let Some(tone) = moved.to.and_then(|item| Tone::ALL.get(*item.last()?))
        {
            let was = self.emoji.open.as_ref().and_then(|open| open.picker.chosen_cell().cloned());
            self.set_emoji_tone(app, *tone);
            self.reshow(app);
            self.say_chosen_emoji(was.as_ref());
        }
        true
    }

    /// Has the screen reader say the name of the emoji the choice is on
    /// now, unless it is still `before`: the focus stays in the search
    /// field, so the reader would not otherwise follow the choice.
    fn say_chosen_emoji(&mut self, before: Option<&Cell>) {
        let Some(open) = &self.emoji.open else { return };
        let Some(cell) = open.picker.chosen_cell() else { return };
        if before == Some(cell) {
            return;
        }
        let words = self.cell_name(cell);
        self.tree.say(words, Politeness::Polite);
    }

    /// Takes the pointer's `event` while the picker is open: a press on a
    /// cell picks it, one on a skin tone shows the cells in it, and one
    /// outside the panel closes the picker. Returns whether the event was
    /// taken.
    pub(super) fn emoji_pointer<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        event: &PointerEvent,
    ) -> bool {
        if self.emoji.open.is_none() {
            return false;
        }
        let PointerKind::Button { pressed: true, .. } = event.kind else { return true };
        self.lay_out(app);
        let text_size = self.tree.env().text_size;
        let chain = self.overlay_hits(Point::new(event.x / text_size, event.y / text_size));
        let under = |depth: usize, list: usize| {
            chain.iter().find(|path| path.len() == depth && path[..3] == [OVERLAY, 0, list])
        };
        if let Some(path) = under(4, 1) {
            self.set_emoji_tone(app, Tone::ALL[path[3]]);
        } else if let Some(path) = under(5, 2) {
            let Some(open) = &self.emoji.open else { return true };
            let rows = open.picker.visible();
            let Some(Row::Cells(cells, _)) = rows.get(path[3]) else { return true };
            let Some(cell) = cells.get(path[4]) else { return true };
            let text = cell.text.clone();
            return self.finish_emoji(app, Some(text));
        }
        self.reshow(app);
        true
    }

    /// Shows the cells in `tone` and keeps it as the person's choice.
    fn set_emoji_tone<P: Platform>(&mut self, app: &mut Common<P>, tone: Tone) {
        if let Some(open) = &mut self.emoji.open {
            open.picker.set_tone(tone);
        }
        // Nothing of a private window is kept.
        if !self.hints.private {
            app.runtime.remember_emoji(|remembered| remembered.set_tone(tone));
        }
    }

    /// Closes the picker, gives the focus back to where it was, and does
    /// what its purpose says with `text`, the emoji picked or none.
    /// Always returns true, so a key or a press that ends the picker is
    /// taken.
    pub(super) fn finish_emoji<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        text: Option<String>,
    ) -> bool {
        let Some(open) = self.emoji.open.take() else { return true };
        self.overlay_closed(app, open.restore.as_ref());
        let restored = open.restore.is_some_and(|opener| self.tree.focused_ref() == Some(opener));
        if let Some(text) = &text
            && !self.hints.private
        {
            app.runtime.remember_emoji(|remembered| remembered.picked(text));
        }
        match (open.purpose, text) {
            (Purpose::Ask(ask), text) => self.answer_ask(app, ask, text),
            // The control the emoji was for is gone: the focus is on
            // another one, which the person did not choose it for.
            (Purpose::Commit, Some(_)) if !restored => {}
            (Purpose::Commit, Some(text)) => {
                let dispatched = self.tree.deliver_focused(&Event::Commit(text));
                self.send(app, &dispatched.sent);
            }
            (Purpose::Commit, None) => {}
        }
        true
    }

    /// Sends the command `ask` builds from `text`, as the person's own when
    /// their command asked, and else in the chain that asked.
    fn answer_ask<P: Platform>(&mut self, app: &mut Common<P>, ask: Pick, text: Option<String>) {
        let (to, command, chain) = ask.answer(text);
        if chain.origin().is_person() {
            app.runtime.note_picked(self.root);
            self.send_to(app, to, command);
        } else {
            let asked = Asking::Emoji { window: self.root };
            app.runtime.note_answer(asked, to, &*command);
            app.runtime.send_answer(to, command, chain);
            self.run_batch(app);
        }
    }

    /// Whether the picker is open.
    pub(crate) fn emoji_is_open(&self) -> bool {
        self.emoji.open.is_some()
    }

    /// Picks `text` in the open picker, as the person's Enter or click on
    /// it would, or closes the picker when it is none. Returns false when
    /// the picker is not open.
    #[cfg(feature = "testing")]
    pub(crate) fn answer_emoji<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        text: Option<String>,
    ) -> bool {
        if self.emoji.open.is_none() {
            return false;
        }
        self.finish_emoji(app, text)
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests;
