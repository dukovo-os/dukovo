// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `token_field(&keys, make, Self::token)`: a field that holds items as
//! tokens, such as the recipients of a mail or the tags of a note (sections
//! 12 and 14.6 of the design).
//!
//! Like the other value controls it shows the keys it is given and keeps
//! none of its own: adding or removing a token sends the command `make`
//! gave for the keys that result, and the view that follows shows them. The
//! text the person is typing is the field's own until it becomes a token,
//! which Enter does, or a comma, or a pick from the suggestions
//! (`.suggestions(Self::suggestions)`, as a combo field has them). A key is
//! made from the words with `From<String>`.
//!
//! Each token is drawn in the selection's colors with a button that
//! removes it. Backspace and Left at the start of the text select the last
//! token; Backspace or Delete then removes the selected one, and Left and
//! Right move among the tokens. The app says how each token looks and what
//! it is named by `Self::token`, which the window calls with the component
//! (`host::waits`), and may mark one bad: it is drawn as the field's error
//! is, and its reason shows under the field and is said once when it
//! appears. A field holds at most [`MOST`] tokens.
//!
//! The reader finds a text field whose tokens are list items, each selected
//! while it is the selected one, and whose list of suggestions reads as a
//! combo field's does. When a key does the wrong thing, start at
//! `TokenWidget::key`; when a token reads wrongly, compare `Chip` with what
//! `Self::token` gave.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, StrokeStyle};
use dukui_text::edit::Selection;
use dukui_text::{Laid, TextAlign, TextStyle};
use dukui_tokens::Token as Ink;

use super::frame::{NATURAL_WIDTH, NoteKind, Notes, PAD_X, PAD_Y, ink, paint_box};
use super::input::{Input, Outcome, PASTE_CUT, PASTE_MOST, Rules};
use super::suggestions::{
    Keyed, Offered, Suggesting, Suggestion, SuggestionSource, SuggestionsAsk, source_of_tokens,
};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::component::Component;
use crate::controls::look::{Shown, control_height, from_start, same_act, two_stops};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::standard::Standard;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Content, Event, EventCx, Focus, Handled, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerPhase, PopupEvent, Surface, TextInputState,
    UpdateCx,
};
use crate::window_tree::env::{Direction, Env};
use crate::{CommandState, render::Painter};

/// The most tokens a field holds, however many keys a view gives.
pub const MOST: usize = 1_000;

/// The most characters of the text being typed.
const TEXT_MOST: usize = 512;

/// What ends a token's words in the text typed or pasted.
const SEPARATORS: [char; 4] = [',', ';', '\n', '\r'];

/// The room in a token before its words, after them and for its remove
/// button, and the gap between tokens across and down.
const CHIP_START: f64 = 6.0;
const CHIP_REMOVE: f64 = 14.0;
const CHIP_GAP: f64 = 4.0;
const ROW_GAP: f64 = 3.0;

/// The room above and below the words of a token.
const CHIP_DOWN: f64 = 2.0;

/// The corner of a token, as the selection's.
const CHIP_RADIUS: f64 = 3.0;

/// The least width the text being typed keeps before it moves to a line of
/// its own.
const TYPING_LEAST: f64 = 48.0;

/// Says how a token looks and what it is named by, which is what `Self::token` gives for a key.
#[derive(Clone, Debug, PartialEq)]
pub struct TokenLook {
    pub(crate) name: String,
    pub(crate) bad: Option<Text>,
}

impl TokenLook {
    /// A token that shows `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> TokenLook {
        TokenLook { name: name.into(), bad: None }
    }

    /// Marks the token as one the app cannot use, and says why: it is drawn
    /// as an error, the reason shows under the field, and the reader says
    /// it once when it appears.
    #[must_use]
    pub fn bad(mut self, reason: impl Into<Text>) -> TokenLook {
        self.bad = Some(reason.into());
        self
    }
}

/// A token field, as `token_field(keys, make, method)` makes it. `C` is
/// the commands of the component whose view holds it, `G` the group the
/// command is of and `K` the keys.
pub struct TokenField<C, G, K> {
    keys: Vec<K>,
    hidden: Rc<Vec<K>>,
    command: G,
    make: Rc<dyn Fn(Vec<K>) -> G>,
    look: Rc<Look<K>>,
    owner_type: &'static str,
    suggest: Option<Rc<dyn SuggestionSource>>,
    placeholder: Option<Text>,
    content: Content,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Shows a field that holds `keys` as tokens. A change sends the command `make` gives for the keys
/// that result. The tokens look as `token` says.
///
/// `token` is a method of the component whose view holds the field, as
/// `submenu(label, Self::items)` takes one, called with each key.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn token_field<C, G, K, T, M>(
    keys: &[K],
    make: impl Fn(Vec<K>) -> G + 'static,
    token: M,
) -> TokenField<C, G, K>
where
    G: Commands + SetsValue<Vec<K>>,
    K: Clone + PartialEq + From<String> + 'static,
    T: Component<Command = C>,
    M: Fn(&T, &K) -> TokenLook + 'static,
{
    let shown: Vec<K> = keys.iter().take(MOST).cloned().collect();
    let hidden: Vec<K> = keys.iter().skip(MOST).cloned().collect();
    let command = make(shown.clone());
    let other = if shown.is_empty() { vec![K::from("x".to_owned())] } else { Vec::new() };
    debug_assert!(
        command.clone().with_value(other.clone()) == make(other),
        "the `make` of the token field for {command:?} does more than place its argument in the \
         command's value field: it must make the same command for either list"
    );
    let look =
        move |owner: &dyn Any, key: &K| owner.downcast_ref::<T>().map(|owner| token(owner, key));
    TokenField {
        keys: shown,
        hidden: Rc::new(hidden),
        command,
        make: Rc::new(make),
        look: Rc::new(look),
        owner_type: std::any::type_name::<T>(),
        suggest: None,
        placeholder: None,
        content: Content::Text,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G: Commands, K> TokenField<C, G, K> {
    /// Shows `text`, in the placeholder's color, after the tokens while the
    /// text being typed is empty.
    #[must_use]
    pub fn placeholder(mut self, text: impl Into<Text>) -> TokenField<C, G, K> {
        self.placeholder = Some(text.into());
        self
    }

    /// Says what the field holds, which the on-screen keyboard and autofill
    /// read: `Content::Email` for recipients.
    #[must_use]
    pub fn content(mut self, content: Content) -> TokenField<C, G, K> {
        self.content = content;
        self
    }

    /// Lists the suggestions `method` makes for the text as the person types
    /// it, as a combo field's method does. Picking one makes a token of it,
    /// unless the suggestion has a command, which runs instead.
    #[must_use]
    pub fn suggestions<T, M>(mut self, method: M) -> TokenField<C, G, K>
    where
        T: Component<Command = C>,
        M: Fn(&T, &str) -> Vec<Suggestion<C>> + 'static,
        C: 'static,
    {
        self.suggest = Some(super::suggestions::source(method));
        self
    }
}

impl<C, G, K> IntoElement<C> for TokenField<C, G, K>
where
    C: Uses<G>,
    G: Commands + SetsValue<Vec<K>>,
    K: Clone + PartialEq + From<String> + 'static,
{
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let route = C::route();
        let make = self.make;
        let send = move |keys: Vec<K>| Act::new(Rc::new(make(keys)), route);
        let kind = TokenKind {
            keys: self.keys,
            hidden: self.hidden,
            shown: Act::new(Rc::new(self.command), route),
            send: Rc::new(send),
            look: self.look,
            owner_type: self.owner_type,
            suggest: self.suggest,
            placeholder: self.placeholder,
            content: self.content,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(made)
    }
}

/// What the component's method makes of a key, called by the host.
type Look<K> = dyn Fn(&dyn Any, &K) -> Option<TokenLook>;

#[derive(Clone)]
struct TokenKind<K> {
    keys: Vec<K>,
    /// The keys past the most the field shows, which every change sends
    /// on after the ones shown, so an edit loses none of them.
    hidden: Rc<Vec<K>>,
    /// The command made for the keys that show: it names the control.
    shown: Act,
    /// The command with the keys that a change leaves.
    send: Rc<dyn Fn(Vec<K>) -> Act>,
    look: Rc<Look<K>>,
    owner_type: &'static str,
    suggest: Option<Rc<dyn SuggestionSource>>,
    placeholder: Option<Text>,
    content: Content,
}

impl<K: Clone + PartialEq + From<String> + 'static> ElementKind for TokenKind<K> {
    fn name(&self) -> &'static str {
        "token_field"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TokenWidget::new(self.clone(), cx.env))
    }
}

/// A token as the widget lays it out and draws it.
struct Chip {
    /// What the screen reader names its part by, which stays with the
    /// token while tokens before it come and go.
    id: u64,
    token: TokenLook,
    words: Option<Arc<Laid>>,
    /// Where it is, from the widget's corner.
    place: Rect,
}

struct TokenWidget<K> {
    kind: TokenKind<K>,
    label: String,
    shown: Shown,
    input: Input,
    /// The text being typed.
    text: String,
    chips: Vec<Chip>,
    /// Whether the tokens' looks wait for the component's answer.
    looks_wanted: bool,
    /// The token the keys are on, if one is.
    selected: Option<usize>,
    focused: bool,
    suggesting: Suggesting,
    /// The size of the box, without the note under it, and the notes.
    size: Size,
    notes: Notes,
    placeholder: Option<Arc<Laid>>,
    rtl: bool,
    /// The id the last chip made took.
    ids: u64,
}

/// The source of the field's suggestions, which also tells the window to
/// make the tokens' looks.
fn suggestion_source<K: Clone + PartialEq + 'static>(
    kind: &TokenKind<K>,
) -> Rc<dyn SuggestionSource> {
    source_of_tokens(kind.suggest.clone(), kind.owner_type, {
        let (keys, look) = (kind.keys.clone(), Rc::clone(&kind.look));
        move |owner| keys.iter().map(|key| look(owner, key)).collect()
    })
}

impl<K: Clone + PartialEq + From<String> + 'static> TokenWidget<K> {
    fn new(kind: TokenKind<K>, env: &Env) -> TokenWidget<K> {
        let input = Input::new(env.shaper.clone(), TextStyle::body(), env.device_scale());
        let suggesting = Suggesting::new(suggestion_source(&kind));
        let mut widget = TokenWidget {
            kind,
            label: String::new(),
            shown: Shown { available: true, reason: None },
            input,
            text: String::new(),
            chips: Vec::new(),
            looks_wanted: true,
            selected: None,
            focused: false,
            suggesting,
            size: Size::default(),
            notes: Notes::default(),
            placeholder: None,
            rtl: false,
            ids: 0,
        };
        widget.read(env);
        widget.chips = (0..widget.kind.keys.len()).map(|_| widget.chip("")).collect();
        widget
    }

    /// A chip that shows `words`, with an id no other chip of the field
    /// had. The chips of keys the component has not yet said how to show
    /// have no words until its answer, which comes before the window is
    /// drawn.
    fn chip(&mut self, words: &str) -> Chip {
        self.ids += 1;
        Chip { id: self.ids, token: TokenLook::new(words), words: None, place: Rect::default() }
    }

    /// Gives each key a view gave the chip its key had in `old`, so its id
    /// and its look stay with it, and a key that is new a chip of its own.
    fn follow_keys(&mut self, old: &[K]) {
        let mut chips: Vec<Option<Chip>> =
            std::mem::take(&mut self.chips).into_iter().map(Some).collect();
        let selected = self.selected.take().and_then(|at| old.get(at));
        let keys = self.kind.keys.clone();
        for (at, key) in keys.iter().enumerate() {
            let kept =
                old.iter().position(|held| held == key).and_then(|was| chips.get_mut(was)?.take());
            let chip = kept.unwrap_or_else(|| self.chip(""));
            self.chips.push(chip);
            if selected == Some(key) {
                self.selected = Some(at);
            }
        }
    }

    fn read(&mut self, env: &Env) {
        self.label = env.label(&*self.kind.shown.command);
        self.shown = Shown::of(env, &self.kind.shown);
    }

    fn rules() -> Rules {
        Rules {
            multiline: false,
            read_only: false,
            secret: false,
            max_length: Some(TEXT_MOST),
            paste_most: Some(PASTE_MOST),
        }
    }

    /// Whether the text cursor is at the start of the text, with nothing
    /// selected there: where Backspace and Left reach the last token.
    fn at_start(&self) -> bool {
        self.input
            .editing
            .selections()
            .first()
            .is_none_or(|selection| selection.anchor == 0 && selection.head == 0)
    }

    /// The notes under the field: one for each of the bad tokens' reasons,
    /// and one for a paste cut short.
    fn note_texts(&self, env: &Env) -> Vec<(String, NoteKind)> {
        let mut notes: Vec<(String, NoteKind)> = Vec::new();
        for reason in self.chips.iter().filter_map(|chip| chip.token.bad.as_ref()) {
            let words = env.text(reason);
            if !notes.iter().any(|(seen, _)| *seen == words) {
                notes.push((words, NoteKind::Error));
            }
        }
        if self.input.cut {
            notes.push((env.text(&Text::message(PASTE_CUT)), NoteKind::Warning));
        }
        notes
    }

    fn any_bad(&self) -> bool {
        self.chips.iter().any(|chip| chip.token.bad.is_some())
    }

    /// Sends the command for `keys`, as an edit of the field.
    fn send(&mut self, cx: &mut EventCx<'_>, keys: Vec<K>) {
        let all = keys.iter().chain(self.kind.hidden.iter()).cloned().collect();
        cx.send_edit((self.kind.send)(all));
        self.kind.keys = keys;
        self.looks_wanted = true;
        cx.relayout();
    }

    /// Makes a token of `words` at the end. Returns whether it did: the
    /// reader hears why not when the field holds one for the same key or
    /// holds the most it may.
    fn add(&mut self, cx: &mut EventCx<'_>, words: &str) -> bool {
        let words = words.trim();
        if words.is_empty() {
            return false;
        }
        let key = K::from(words.to_owned());
        if self.kind.keys.contains(&key) {
            cx.announce(Text::message("dukui-token-already").arg("name", words));
            return false;
        }
        if self.kind.keys.len() >= MOST {
            cx.announce(Text::message("dukui-token-most").arg("count", MOST));
            return false;
        }
        let mut keys = self.kind.keys.clone();
        keys.push(key);
        let chip = self.chip(words);
        self.chips.push(chip);
        self.send(cx, keys);
        cx.announce(Text::message("dukui-token-added").arg("name", words));
        true
    }

    /// Takes the token at `at` away.
    fn remove(&mut self, cx: &mut EventCx<'_>, at: usize) {
        if at >= self.kind.keys.len() {
            return;
        }
        let mut keys = self.kind.keys.clone();
        keys.remove(at);
        let gone = self.chips.remove(at);
        self.selected = None;
        self.send(cx, keys);
        cx.announce(Text::message("dukui-token-removed").arg("name", gone.token.name));
    }

    /// Empties the text being typed.
    fn clear_text(&mut self, cx: &mut EventCx<'_>) {
        let rules = Self::rules();
        if let Outcome::Changed(changes) = self.input.clear(cx, &self.text, rules) {
            changes.apply(&mut self.text);
            self.input.made(&self.text, &changes);
        }
    }

    /// Makes a token of the text typed so far, which empties it; a text
    /// that makes none stays for the person to change.
    fn finish_text(&mut self, cx: &mut EventCx<'_>) {
        let words = self.text.clone();
        if !self.add(cx, &words) {
            return;
        }
        let old = std::mem::take(&mut self.text);
        self.input.editing.reset(&old, &self.text);
        self.input.replaced(&self.text);
        self.suggesting.close();
    }

    /// Makes a token of what a comma, Enter or a pick ends: the lit
    /// suggestion, or else the text.
    fn finish(&mut self, cx: &mut EventCx<'_>) {
        match self.suggesting.lit().cloned() {
            Some(offered) => self.take(cx, &offered),
            None => self.finish_text(cx),
        }
    }

    /// Takes a pick: its command runs, or its words become a token.
    fn take(&mut self, cx: &mut EventCx<'_>, offered: &Offered) {
        self.suggesting.close();
        match &offered.act {
            Some(act) => cx.send(act.clone()),
            None => {
                if self.add(cx, &offered.text) {
                    self.clear_text(cx);
                }
            }
        }
        cx.repaint();
        cx.accessibility_changed();
    }

    /// Makes tokens of each stretch of the text that a comma, a semicolon
    /// or a line break ends, once `typed` is in place of what is selected,
    /// in one edit, as a paste is one step to undo; what follows the last
    /// stays as the text. Returns whether `typed` held one.
    ///
    /// No more stretches are read than the field has room for, and the
    /// text that stays keeps at most [`TEXT_MOST`] characters, so a paste
    /// of any size costs what the field can hold.
    fn split(&mut self, cx: &mut EventCx<'_>, typed: &str) -> bool {
        let Some(end) = typed.rfind(SEPARATORS) else { return false };
        let selected = self
            .input
            .editing
            .selections()
            .first()
            .map_or_else(|| self.text.len()..self.text.len(), Selection::range);
        let (before, after) = (&self.text[..selected.start], &self.text[selected.end..]);
        let whole = format!("{before}{}", &typed[..end]);
        let tail = typed[end + 1..].trim_start();
        let room = TEXT_MOST.saturating_sub(after.chars().count());
        let tail: String = tail.chars().take(room).collect();
        let rest =
            if tail.is_empty() { after.trim_start().to_owned() } else { format!("{tail}{after}") };
        let mut keys = self.kind.keys.clone();
        let mut added: Vec<&str> = Vec::new();
        let mut already = None;
        let mut full = false;
        let pieces = whole.split(SEPARATORS).map(str::trim).filter(|words| !words.is_empty());
        for words in pieces.take(MOST + 1) {
            if keys.len() >= MOST {
                full = true;
                break;
            }
            let key = K::from(words.to_owned());
            if keys.contains(&key) {
                already = already.or(Some(words));
            } else {
                keys.push(key);
                added.push(words);
            }
        }
        if !added.is_empty() {
            for words in &added {
                let chip = self.chip(words);
                self.chips.push(chip);
            }
            self.send(cx, keys);
            let said = match added.as_slice() {
                [one] => Text::message("dukui-token-added").arg("name", *one),
                many => Text::message("dukui-tokens-added").arg("count", many.len()),
            };
            cx.announce(said);
        }
        if let (true, Some(words)) = (added.is_empty(), already) {
            cx.announce(Text::message("dukui-token-already").arg("name", words));
        }
        if full {
            cx.announce(Text::message("dukui-token-most").arg("count", MOST));
        }
        // With no token made, a text that would only be cut short, or that
        // the field has no room for, stays as the person left it.
        if added.is_empty() && (full || tail.is_empty()) {
            return true;
        }
        let old = std::mem::replace(&mut self.text, rest);
        self.input.editing.reset(&old, &self.text);
        let caret = tail.len();
        self.input.editing.select(vec![Selection::new(caret, caret)], &self.text);
        self.input.replaced(&self.text);
        self.suggesting.want(&self.text);
        true
    }

    // Selecting tokens.

    fn select(&mut self, cx: &mut EventCx<'_>, at: Option<usize>) {
        if self.selected == at {
            return;
        }
        self.selected = at;
        if let Some(chip) = at.and_then(|at| self.chips.get(at)) {
            cx.announce(Text::data(&chip.token.name));
        }
        cx.repaint();
        cx.accessibility_changed();
    }

    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Option<Handled> {
        if !matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) {
            return None;
        }
        let held = key.modifiers();
        let plain = !(held.control || held.alt || held.logo || held.shift);
        let Key::Named(named) = key.key() else { return None };
        if *named == Named::Down && held.alt && !(held.control || held.logo || held.shift) {
            self.suggesting.want(&self.text);
            cx.repaint();
            return Some(Handled::Yes);
        }
        if plain && let Some(handled) = self.selected_key(cx, *named) {
            return Some(handled);
        }
        match (named, plain) {
            (Named::Escape, true) if self.suggesting.close() => {
                cx.repaint();
                cx.accessibility_changed();
                return Some(Handled::Yes);
            }
            (Named::Tab, _) => {
                self.suggesting.close();
                cx.repaint();
                return None;
            }
            (Named::Enter, true) if self.suggesting.lit().is_some() => {
                self.finish(cx);
                return Some(Handled::Yes);
            }
            (Named::Enter, true) if !self.text.trim().is_empty() => {
                self.finish_text(cx);
                return Some(Handled::Yes);
            }
            (Named::Backspace | Named::Left | Named::Right, true) if self.at_start() => {
                if let Some(last) = self.kind.keys.len().checked_sub(1)
                    && self.start_of_row(*named)
                {
                    self.select(cx, Some(last));
                    return Some(Handled::Yes);
                }
            }
            _ => {}
        }
        match self.suggesting.key(key) {
            Keyed::Ignored => None,
            Keyed::Handled => {
                cx.repaint();
                Some(Handled::Yes)
            }
            Keyed::Moved(at) => {
                if let Some(offered) = self.suggesting.get(at) {
                    cx.announce(Text::data(&offered.text));
                }
                cx.repaint();
                Some(Handled::Yes)
            }
            Keyed::Picked(_) => {
                self.finish(cx);
                Some(Handled::Yes)
            }
        }
    }

    /// Whether `named`, pressed with the text cursor at the start, reaches
    /// for the tokens: Backspace does, and so does the arrow that goes
    /// toward the start of the text.
    fn start_of_row(&self, named: Named) -> bool {
        let toward_start = if self.rtl { Named::Right } else { Named::Left };
        named == Named::Backspace || named == toward_start
    }

    /// What a key does while a token is selected: the arrows move among the
    /// tokens, Backspace and Delete remove the selected one, and Escape
    /// gives the keys back to the text. Any other key does that too and is
    /// the text's.
    fn selected_key(&mut self, cx: &mut EventCx<'_>, named: Named) -> Option<Handled> {
        let at = self.selected?;
        let (before, after) =
            if self.rtl { (Named::Right, Named::Left) } else { (Named::Left, Named::Right) };
        match named {
            Named::Backspace | Named::Delete => self.remove(cx, at),
            Named::Escape => self.select(cx, None),
            _ if named == before => self.select(cx, Some(at.saturating_sub(1))),
            _ if named == after => {
                let next = at + 1;
                self.select(cx, (next < self.kind.keys.len()).then_some(next));
            }
            _ => {
                self.select(cx, None);
                return None;
            }
        }
        Some(Handled::Yes)
    }

    /// Where the token whose remove button or body `point`, from the
    /// widget's corner, is over: the token and whether it is the button.
    fn chip_at(&self, point: Point) -> Option<(usize, bool)> {
        let at = self.chips.iter().position(|chip| chip.place.contains(point))?;
        let place = self.chips[at].place;
        let side = if self.rtl { place.left() + CHIP_REMOVE } else { place.right() - CHIP_REMOVE };
        let on_remove = if self.rtl { point.x < side } else { point.x >= side };
        Some((at, on_remove))
    }

    fn pointer(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &crate::widget::PointerEvent,
    ) -> Option<Handled> {
        if pointer.button() != Some(PointerButton::Primary) || pointer.phase() != PointerPhase::Down
        {
            return None;
        }
        match self.chip_at(pointer.position()) {
            Some((at, true)) => self.remove(cx, at),
            Some((at, false)) => self.select(cx, Some(at)),
            None => {
                self.select(cx, None);
                return None;
            }
        }
        Some(Handled::Yes)
    }

    /// What the suggestions' list is sent: a pick makes a token of it.
    fn popup(&mut self, cx: &mut EventCx<'_>, popup: PopupEvent) {
        if popup == PopupEvent::Dismiss {
            self.suggesting.close();
        } else if let Some(offered) =
            self.suggesting.popup(popup).and_then(|at| self.suggesting.get(at).cloned())
        {
            self.take(cx, &offered);
        }
        cx.repaint();
        cx.accessibility_changed();
    }

    /// Hands the text event to the text, and asks for suggestions for what
    /// it holds after a change.
    fn type_in(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let rules = Self::rules();
        match self.input.event(cx, event, &self.text, rules) {
            Outcome::Ignored | Outcome::Submit | Outcome::Cancel => Handled::No,
            Outcome::Handled => Handled::Yes,
            Outcome::Changed(changes) => {
                changes.apply(&mut self.text);
                self.input.made(&self.text, &changes);
                if self.focused {
                    self.suggesting.want(&self.text);
                }
                cx.relayout();
                Handled::Yes
            }
        }
    }
}

impl<K: Clone + PartialEq + From<String> + 'static> AnyWidget for TokenWidget<K> {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<TokenKind<K>>() else { return };
        let (label, available) = (self.label.clone(), self.shown.available);
        let keys_changed = kind.keys != self.kind.keys;
        let shown_changed = !same_act(&kind.shown, &self.kind.shown);
        let old = std::mem::replace(&mut self.kind, kind.clone());
        self.read(cx.env);
        self.suggesting.follow(suggestion_source(kind));
        if keys_changed {
            self.follow_keys(&old.keys);
        }
        // What the component says of each token is asked again after each
        // view, since the method reads the component's state.
        self.looks_wanted = true;
        if keys_changed || shown_changed || label != self.label {
            cx.relayout();
        } else if available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        }
        cx.repaint();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let line = cx.line("Ag", &TextStyle::body(), None).size().height;
        let width = room.fit(Size::new(NATURAL_WIDTH, 0.0)).width;
        let direction = cx.inherited.direction;
        self.rtl = direction == Direction::RightToLeft;
        let (left, right) = (PAD_X, width - PAD_X);
        let chip_height = line + 2.0 * CHIP_DOWN;
        let style = TextStyle::body();
        let (mut x, mut y) = (left, PAD_Y);
        for chip in &mut self.chips {
            let words = cx.line(&chip.token.name, &style, None);
            let wide = CHIP_START + words.size().width + CHIP_REMOVE;
            if x > left && x + wide > right {
                x = left;
                y += chip_height + ROW_GAP;
            }
            chip.place = Rect::new(Point::new(x, y), Size::new(wide, chip_height));
            chip.words = Some(words);
            x += wide + CHIP_GAP;
        }
        if x > left && right - x < TYPING_LEAST {
            x = left;
            y += chip_height + ROW_GAP;
        }
        let typing = Rect::new(Point::new(x, y), Size::new((right - x).max(0.0), chip_height));
        let height =
            (y + chip_height + PAD_Y).max(control_height(cx.inherited.tokens, cx.control_size()));
        self.size = Size::new(width, height);
        if self.rtl {
            for chip in &mut self.chips {
                chip.place = mirrored(chip.place, width);
            }
        }
        let typing = if self.rtl { mirrored(typing, width) } else { typing };
        self.input.lay_out(cx, &self.text, typing, false, TextAlign::Start);
        self.placeholder = self.kind.placeholder.as_ref().map(|words| {
            let words = cx.env().text(words);
            cx.line(&words, &style, Some(typing.width()))
        });
        let notes = self.note_texts(cx.env());
        self.notes = Notes::lay_out(cx, &notes, (width - 2.0 * PAD_X).max(0.0));
        room.fit(Size::new(width, height + self.notes.height()))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let outer = Rect::new(bounds.origin, self.size);
        let dim = match (self.shown.available, cx.high_contrast()) {
            (true, _) | (false, true) => 1.0,
            (false, false) => 0.55,
        };
        painter.opacity(dim, |painter| {
            paint_box(cx, painter, outer, self.focused, self.any_bad());
            for (at, chip) in self.chips.iter().enumerate() {
                self.paint_chip(cx, painter, outer, chip, self.selected == Some(at));
            }
            let empty = self.text.is_empty() && self.input.editing.composition().is_none();
            match (&self.placeholder, empty) {
                (Some(laid), true) => {
                    let view = self.input.view();
                    let left = if self.rtl {
                        outer.left() + view.right() - laid.size().width
                    } else {
                        outer.left() + view.left()
                    };
                    let at = Point::new(left, outer.top() + view.top() + CHIP_DOWN);
                    laid.paint(painter, at, cx.color(Ink::Muted), Antialias::Gray);
                }
                _ => self.input.paint(
                    cx,
                    painter,
                    outer,
                    ink(cx, self.shown.available),
                    self.focused && self.selected.is_none(),
                ),
            }
        });
        self.notes.paint(cx, painter, bounds, outer.bottom());
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let name = label_message(&*self.kind.shown.command);
        self.suggesting.surface(name, self.size.width, self.rtl)
    }

    fn suggestions_ask(&self) -> Option<SuggestionsAsk> {
        let query = self.suggesting.query_to_ask();
        (query.is_some() || self.looks_wanted).then(|| SuggestionsAsk {
            source: self.suggesting.source(),
            query,
            looks: self.looks_wanted,
        })
    }

    fn suggestions_give(
        &mut self,
        offered: Option<Vec<Offered>>,
        looks: Option<Vec<Option<TokenLook>>>,
    ) -> Vec<Text> {
        let mut said = Vec::new();
        if let Some(count) = offered.and_then(|offered| self.suggesting.give(offered)) {
            said.push(Text::message("dukui-suggestions-count").arg("count", count));
        }
        if let Some(looks) = looks {
            self.looks_wanted = false;
            for (chip, look) in self.chips.iter_mut().zip(looks) {
                let Some(look) = look else { continue };
                // A reason is said once, as it appears or changes, as a
                // field's error is.
                if let Some(reason) =
                    look.bad.as_ref().filter(|reason| chip.token.bad.as_ref() != Some(*reason))
                {
                    said.push(reason.clone());
                }
                chip.token = look;
            }
        }
        said
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.rtl = cx.direction() == Direction::RightToLeft;
        // A middle press's paste goes where it landed, which `split` reads
        // from the selection.
        if matches!(event, Event::Pasted(_)) && self.shown.available {
            self.input.place_middle(cx, &self.text, Self::rules());
        }
        match event {
            Event::Focus(gained) => {
                self.focused = *gained;
                if !gained {
                    self.suggesting.close();
                    self.selected = None;
                }
                cx.relayout();
                return Handled::Yes;
            }
            _ if !self.shown.available => return Handled::No,
            Event::Popup(popup) => {
                self.popup(cx, *popup);
                return Handled::Yes;
            }
            Event::Key(key) => {
                if let Some(handled) = self.key(cx, key) {
                    return handled;
                }
            }
            Event::Pointer(pointer) => {
                if let Some(handled) = self.pointer(cx, pointer) {
                    return handled;
                }
            }
            Event::Action(Action::Default) => {
                if let Some(at) =
                    cx.part().and_then(|part| self.chips.iter().position(|chip| chip.id == part))
                {
                    self.select(cx, Some(at));
                    return Handled::Yes;
                }
            }
            Event::Text(typed)
                if matches!(typed.as_str(), "," | ";") && self.suggesting.lit().is_some() =>
            {
                self.finish(cx);
                return Handled::Yes;
            }
            Event::Text(typed) | Event::Commit(typed) | Event::Pasted(typed)
                if self.split(cx, typed) =>
            {
                cx.relayout();
                return Handled::Yes;
            }
            _ => {}
        }
        if matches!(event, Event::Text(_) | Event::Commit(_) | Event::Compose(_)) {
            self.select(cx, None);
        }
        self.type_in(cx, event)
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::TextField);
        node.name_by_command(&*self.kind.shown.command);
        node.set_value_text(Text::data(&self.text));
        node.add_action(Action::SetSelection(0..0));
        // A field with no suggestions has no list to be open or closed.
        if self.kind.suggest.is_some() {
            node.set_state(if self.suggesting.showing() {
                State::Expanded
            } else {
                State::Collapsed
            });
        }
        if self.any_bad() {
            node.set_state(State::Invalid);
        }
        if let Some(reason) = self.chips.iter().find_map(|chip| chip.token.bad.clone()) {
            node.set_description(reason);
        } else if let Some(placeholder) = &self.kind.placeholder {
            node.set_description(placeholder.clone());
        }
        if let Some(reason) = &self.shown.reason
            && !self.shown.available
        {
            node.set_disabled(reason.clone());
        }
        let origin = cx.bounds().origin;
        let count = self.chips.len();
        for (at, chip) in self.chips.iter().enumerate() {
            let mut part = access::Node::default();
            part.set_role(Role::ListItem);
            part.set_name(Text::data(&chip.token.name));
            part.set_position(at + 1, count);
            part.add_action(Action::Default);
            if self.selected == Some(at) {
                part.set_state(State::Selected);
            }
            if let Some(reason) = &chip.token.bad {
                part.set_state(State::Invalid);
                part.set_description(reason.clone());
            }
            let place = Rect::new(
                Point::new(origin.x + chip.place.origin.x, origin.y + chip.place.origin.y),
                chip.place.size,
            );
            node.add_part(chip.id, place, part);
        }
        self.input.describe(cx, node, &self.text);
    }

    fn text_input(&self) -> Option<TextInputState> {
        Some(self.input.text_input(&self.text, self.kind.content, Self::rules()))
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        self.input.standards(&self.text, Self::rules())
    }
}

impl<K: Clone + PartialEq + From<String> + 'static> TokenWidget<K> {
    /// Draws a token: the selection's colors, its words and its remove
    /// button; the selected one in the accent, a bad one in the bad color.
    fn paint_chip(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        outer: Rect,
        chip: &Chip,
        selected: bool,
    ) {
        let place = Rect::new(
            Point::new(outer.left() + chip.place.left(), outer.top() + chip.place.top()),
            chip.place.size,
        );
        let shape = RoundedRect::new(place, CHIP_RADIUS);
        let edge = RoundedRect::new(place.inset(0.5), CHIP_RADIUS);
        let bad = chip.token.bad.is_some();
        let mut words = Ink::Text;
        if cx.high_contrast() {
            let line = if selected {
                Ink::Accent
            } else if bad {
                Ink::Bad
            } else {
                Ink::Text
            };
            if selected {
                painter.fill(&shape, cx.color(Ink::Accent));
                words = Ink::OnAccent;
            }
            painter.stroke(&edge, cx.color(line), &StrokeStyle::new(1.0));
        } else if selected {
            painter.fill(&shape, cx.color(Ink::Accent));
            painter.stroke(&edge, cx.color(Ink::Focus), &StrokeStyle::new(1.0));
            words = Ink::OnAccent;
        } else if bad {
            painter.fill(&shape, cx.color(Ink::Bad).with_alpha(0.2));
            painter.stroke(&edge, cx.color(Ink::Bad), &StrokeStyle::new(1.0));
        } else {
            let fill = two_stops(
                &place,
                cx.color_named("item.selected.1"),
                cx.color_named("item.selected.2"),
            );
            painter.fill(&shape, fill);
            painter.stroke(&edge, cx.color_named("item.selected.border"), &StrokeStyle::new(1.0));
        }
        let direction = cx.direction();
        if let Some(laid) = &chip.words {
            let start = if self.rtl { CHIP_REMOVE } else { CHIP_START };
            let x = from_start(place, Direction::LeftToRight, start, laid.size().width);
            let y = place.top() + ((place.height() - laid.size().height) / 2.0).round();
            laid.paint(painter, Point::new(x, y), cx.color(words), Antialias::Gray);
        }
        let cell = if direction == Direction::RightToLeft {
            Rect::new(place.origin, Size::new(CHIP_REMOVE, place.height()))
        } else {
            Rect::new(
                Point::new(place.right() - CHIP_REMOVE, place.top()),
                Size::new(CHIP_REMOVE, place.height()),
            )
        };
        let middle = cell.center();
        let mut cross = Path::new();
        cross.move_to(Point::new(middle.x - 2.5, middle.y - 2.5));
        cross.line_to(Point::new(middle.x + 2.5, middle.y + 2.5));
        cross.move_to(Point::new(middle.x - 2.5, middle.y + 2.5));
        cross.line_to(Point::new(middle.x + 2.5, middle.y - 2.5));
        let muted = if selected { Ink::OnAccent } else { Ink::Muted };
        painter.stroke(&cross, cx.color(muted), &StrokeStyle::new(1.2).cap(Cap::Round));
    }
}

/// `place` turned over in a box `width` wide, for a field that reads right
/// to left.
fn mirrored(place: Rect, width: f64) -> Rect {
    Rect::new(Point::new(width - place.right(), place.top()), place.size)
}
