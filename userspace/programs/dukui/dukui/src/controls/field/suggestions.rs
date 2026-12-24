// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The suggestions a search field, a combo field and a token field list
//! under the text as the person types it (section 12 of the design).
//!
//! The app gives a method of its component, `fn(&Self, query: &str) ->
//! Vec<Suggestion<C>>`, as `submenu(label, Self::items)` does. The field
//! keeps the keyboard's focus and tells the window the text it wants
//! suggestions for ([`AnyWidget::suggestions_ask`]); the window calls the
//! method with the component and hands back what it gave
//! ([`AnyWidget::suggestions_give`], `host::suggestions`). The list opens
//! on a surface of its own under the field (`choice::list`), the way a
//! combo box's list does, but it never takes the focus: [`Suggesting`]
//! holds which suggestion the keys are on, and the field passes it the keys
//! it does not type.
//!
//! The reader gets the same list as a combo box's: a list with a row for
//! each suggestion that shows, told how many there are when the list
//! opens and each suggestion as the keys reach it, since the focus stays
//! in the field. A field that says there what is wrong with its text
//! (`.error_in_list()`) shows the list for that alone, and has the reader
//! say it as every field does.
//!
//! When a list does not open, compare the field's `suggestions_ask` with
//! the text typed; when it shows the wrong suggestions, compare the
//! method's answer for that text, which the window asks again after each
//! view while the list is open.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use dukui_platform::{Key, Named};

use super::token_field::TokenLook;
use crate::command::{Commands, Uses};
use crate::component::Component;
use crate::controls::choice::list::{ROWS, Row, list};
use crate::controls::look::same_act;
use crate::element::Act;
use crate::text::Text;
use crate::widget::{Edge, KeyEvent, KeyPhase, PopupEvent, Surface, SurfaceKind};

/// The least width of the list under a wide field, as one in a bar is: it is
/// as wide as a narrower field, and as what it lists.
const WIDE: f64 = 360.0;

/// The most suggestions a list shows, whatever the method gave.
pub(crate) const MOST: usize = 50;

/// One suggestion: the words it offers, an icon before them, and the
/// command that picking it runs.
///
/// A suggestion with no command fills the field with its words and
/// submits them, as typing them and pressing Enter would.
pub struct Suggestion<C> {
    text: String,
    icon: Option<String>,
    act: Option<Act>,
    _commands: PhantomData<fn() -> C>,
}

impl<C> Suggestion<C> {
    /// A suggestion that offers `text`.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Suggestion<C> {
        Suggestion { text: text.into(), icon: None, act: None, _commands: PhantomData }
    }

    /// Draws the icon called `name` before the words. It only decorates:
    /// the reader reads the words alone.
    #[must_use]
    pub fn icon(mut self, name: impl Into<String>) -> Suggestion<C> {
        self.icon = Some(name.into());
        self
    }

    /// Runs `command` when the person picks the suggestion, in place of
    /// filling the field. The command is of any group the view's
    /// component can hold.
    #[must_use]
    pub fn command<D: Commands>(mut self, command: D) -> Suggestion<C>
    where
        C: Uses<D>,
    {
        self.act = Some(Act::new(Rc::new(command), C::route()));
        self
    }
}

/// A suggestion as the field keeps it, with the component's commands
/// hidden.
#[derive(Clone)]
pub(crate) struct Offered {
    pub(crate) text: String,
    pub(crate) icon: Option<String>,
    /// What picking it runs; none fills the field.
    pub(crate) act: Option<Act>,
}

/// A component's method that makes suggestions, with the component's type
/// hidden.
pub(crate) trait SuggestionSource {
    /// The name of the component type the method belongs to, for the log.
    fn owner_type(&self) -> &'static str;

    /// The suggestions `owner`'s method gives for `query`; none when
    /// `owner` is another type.
    fn build(&self, owner: &dyn Any, query: &str) -> Option<Vec<Offered>>;

    /// How `owner`'s method says each token of a token field looks; none
    /// when `owner` is another type. A field with no tokens has none.
    fn looks(&self, _owner: &dyn Any) -> Option<Vec<Option<TokenLook>>> {
        Some(Vec::new())
    }
}

/// A [`SuggestionSource`] that calls `method` of the component `T`.
struct Method<T, F> {
    method: F,
    _owner: PhantomData<fn(&T)>,
}

impl<T: 'static, C, F: Fn(&T, &str) -> Vec<Suggestion<C>>> SuggestionSource for Method<T, F> {
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, query: &str) -> Option<Vec<Offered>> {
        let owner = owner.downcast_ref::<T>()?;
        let made = (self.method)(owner, query);
        Some(
            made.into_iter()
                .take(MOST)
                .map(|suggestion| Offered {
                    text: suggestion.text,
                    icon: suggestion.icon,
                    act: suggestion.act,
                })
                .collect(),
        )
    }
}

/// The source that calls `method` of the component `T`.
pub(crate) fn source<C, T, M>(method: M) -> Rc<dyn SuggestionSource>
where
    T: Component<Command = C>,
    M: Fn(&T, &str) -> Vec<Suggestion<C>> + 'static,
    C: 'static,
{
    Rc::new(Method { method, _owner: PhantomData })
}

/// What a field waits for from the window: the suggestions of `source`
/// for the text `query`, and, for a token field, how its tokens look.
pub(crate) struct SuggestionsAsk {
    pub(crate) source: Rc<dyn SuggestionSource>,
    pub(crate) query: Option<String>,
    pub(crate) looks: bool,
}

/// The source of a token field: its suggestions, if it lists any, and how
/// its tokens look.
/// How a component's method looks at each key, called by the host.
type Looks = dyn Fn(&dyn Any) -> Vec<Option<TokenLook>>;

struct TokenSource {
    suggest: Option<Rc<dyn SuggestionSource>>,
    owner_type: &'static str,
    looks: Box<Looks>,
}

impl SuggestionSource for TokenSource {
    fn owner_type(&self) -> &'static str {
        self.owner_type
    }

    fn build(&self, owner: &dyn Any, query: &str) -> Option<Vec<Offered>> {
        match &self.suggest {
            Some(suggest) => suggest.build(owner, query),
            None => Some(Vec::new()),
        }
    }

    fn looks(&self, owner: &dyn Any) -> Option<Vec<Option<TokenLook>>> {
        Some((self.looks)(owner))
    }
}

/// The source of a token field whose tokens look as `looks` says for the
/// component, and whose suggestions come from `suggest`.
pub(crate) fn source_of_tokens(
    suggest: Option<Rc<dyn SuggestionSource>>,
    owner_type: &'static str,
    looks: impl Fn(&dyn Any) -> Vec<Option<TokenLook>> + 'static,
) -> Rc<dyn SuggestionSource> {
    Rc::new(TokenSource { suggest, owner_type, looks: Box::new(looks) })
}

/// What the keys the list took came to, for the field that owns it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Keyed {
    /// The list took no part: the key is the text's.
    Ignored,
    /// The list took the key and nothing else changed.
    Handled,
    /// The keys moved to the suggestion `at`, which the reader is told.
    Moved(usize),
    /// The suggestion `at` was picked.
    Picked(usize),
}

/// The list of suggestions a field shows, and which of them the keys are
/// on.
pub(crate) struct Suggesting {
    source: Rc<dyn SuggestionSource>,
    items: Vec<Offered>,
    /// What is wrong with the text, which the list says above its rows.
    note: Option<Text>,
    /// Whether the person has typed, or asked for the list, and not closed
    /// it since.
    wanted: bool,
    /// The suggestion the keys are on; none until the person moves there.
    light: Option<usize>,
    /// The first suggestion that shows.
    top: usize,
    /// The text the window is to ask about, and the text it last asked
    /// about.
    query: Option<String>,
    answered: Option<String>,
    /// Changes whenever the list does, for the window to show it again.
    version: u64,
}

impl Suggesting {
    pub(crate) fn new(source: Rc<dyn SuggestionSource>) -> Suggesting {
        Suggesting {
            source,
            items: Vec::new(),
            note: None,
            wanted: false,
            light: None,
            top: 0,
            query: None,
            answered: None,
            version: 0,
        }
    }

    /// Takes the method a later view gave. A list that is open is asked
    /// for again, as what the method reads may have arrived; returns
    /// whether it is.
    pub(crate) fn follow(&mut self, source: Rc<dyn SuggestionSource>) -> bool {
        self.source = source;
        if self.wanted {
            self.answered = None;
        }
        self.wanted
    }

    /// Whether the list shows, for its suggestions or for its note.
    pub(crate) fn showing(&self) -> bool {
        self.wanted && (self.note.is_some() || !self.items.is_empty())
    }

    /// Takes what is wrong with `text`, or that nothing is any more. The
    /// list opens to say it, with what is suggested instead.
    pub(crate) fn refuse(&mut self, note: Option<Text>, text: &str) {
        if note != self.note {
            self.note = note;
            self.version += 1;
            if self.note.is_some() {
                self.want(text);
            }
        }
    }

    /// The text changed to `text`, or the person asked for the list: the
    /// suggestions for `text` are wanted.
    pub(crate) fn want(&mut self, text: &str) {
        self.wanted = true;
        // The list shows no light until the keys move again, even when
        // the answer for `text` is the list it shows.
        if self.light.take().is_some() {
            self.version += 1;
        }
        self.query = Some(text.to_owned());
    }

    /// Closes the list until the text changes. Returns whether one showed.
    /// The suggestions go with it, so the list that opens again waits for
    /// its answer and is counted for the reader as it opens.
    pub(crate) fn close(&mut self) -> bool {
        let showed = self.showing();
        self.wanted = false;
        self.light = None;
        self.top = 0;
        self.items.clear();
        self.answered = None;
        if showed {
            self.version += 1;
        }
        showed
    }

    /// The person submitted the text, which ends their use of the list. What
    /// was wrong with the text stays until the text or the view changes.
    pub(crate) fn submitted(&mut self) {
        if self.note.is_none() {
            self.close();
        }
    }

    /// The text the window is to make suggestions for, if the list wants
    /// an answer.
    pub(crate) fn query_to_ask(&self) -> Option<String> {
        let query = self.query.as_ref().filter(|query| self.answered.as_ref() != Some(*query))?;
        self.wanted.then(|| query.clone())
    }

    /// What the window is to ask about, if the list wants an answer.
    pub(crate) fn ask(&self) -> Option<SuggestionsAsk> {
        let query = self.query_to_ask()?;
        Some(SuggestionsAsk { source: Rc::clone(&self.source), query: Some(query), looks: false })
    }

    /// The method that makes the suggestions.
    pub(crate) fn source(&self) -> Rc<dyn SuggestionSource> {
        Rc::clone(&self.source)
    }

    /// Takes the window's answer. Returns how many suggestions the list
    /// shows when this answer opened it, for the reader to be told.
    pub(crate) fn give(&mut self, items: Vec<Offered>) -> Option<usize> {
        let had_some = self.wanted && !self.items.is_empty();
        self.answered = self.query.clone();
        if !self.items_differ(&items) {
            return None;
        }
        // The light stays on the suggestion the reader was told, wherever
        // it went, so that Enter picks no other.
        let light = self.light.and_then(|at| {
            let lit = self.items.get(at)?;
            let same = |new: &Offered| {
                new.text == lit.text && same_command(new.act.as_ref(), lit.act.as_ref())
            };
            items
                .get(at)
                .filter(|new| same(new))
                .map(|_| at)
                .or_else(|| items.iter().position(same))
        });
        self.items = items;
        self.top = self.top.min(self.items.len().saturating_sub(ROWS));
        self.light = None;
        self.light_at(light);
        self.version += 1;
        (self.wanted && !had_some && !self.items.is_empty()).then_some(self.items.len())
    }

    fn items_differ(&self, items: &[Offered]) -> bool {
        items.len() != self.items.len()
            || items.iter().zip(&self.items).any(|(one, other)| {
                one.text != other.text
                    || one.icon != other.icon
                    || !same_command(one.act.as_ref(), other.act.as_ref())
            })
    }

    /// The suggestion `at`.
    pub(crate) fn get(&self, at: usize) -> Option<&Offered> {
        self.items.get(at)
    }

    /// The suggestion the keys are on.
    pub(crate) fn lit(&self) -> Option<&Offered> {
        self.items.get(self.light?)
    }

    /// What a key does to the list while it shows: Down and Up move the
    /// light, Page Down and Page Up a page, Enter picks the lit one. Every
    /// other key is the text's.
    pub(crate) fn key(&mut self, key: &KeyEvent) -> Keyed {
        let held = key.modifiers();
        if !self.wanted
            || self.items.is_empty()
            || !matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat)
            || held.control
            || held.alt
            || held.logo
            || held.shift
        {
            return Keyed::Ignored;
        }
        let last = self.items.len() - 1;
        let at = self.light;
        let after = |step: usize| Some(at.map_or(step.saturating_sub(1), |at| at + step).min(last));
        let before = |step: usize| at.and_then(|at| at.checked_sub(step));
        let moved = match key.key() {
            Key::Named(Named::Down) => after(1),
            Key::Named(Named::Up) => before(1),
            Key::Named(Named::PageDown) => after(ROWS),
            Key::Named(Named::PageUp) => before(ROWS),
            Key::Named(Named::Enter) => {
                return at.map_or(Keyed::Ignored, Keyed::Picked);
            }
            _ => return Keyed::Ignored,
        };
        self.light_at(moved);
        match moved {
            Some(at) => Keyed::Moved(at),
            None => Keyed::Handled,
        }
    }

    /// Puts the light on `at`, or on none, and scrolls the list to show it.
    fn light_at(&mut self, at: Option<usize>) {
        if self.light == at {
            return;
        }
        self.light = at;
        if let Some(at) = at {
            if at < self.top {
                self.top = at;
            } else if at >= self.top + ROWS {
                self.top = at + 1 - ROWS;
            }
        }
        self.version += 1;
    }

    /// What the pointer did in the list, as the window tells the field.
    /// Returns the suggestion a press picked.
    pub(crate) fn popup(&mut self, event: PopupEvent) -> Option<usize> {
        match event {
            PopupEvent::Hover(row) => {
                let at = self.top + row;
                if at < self.items.len() {
                    self.light_at(Some(at));
                }
                None
            }
            PopupEvent::Pick(row) => Some(self.top + row).filter(|at| *at < self.items.len()),
            PopupEvent::Scroll(rows) => {
                let last_top = self.items.len().saturating_sub(ROWS);
                let top = self.top.saturating_add_signed(rows).min(last_top);
                if top != self.top {
                    self.top = top;
                    self.version += 1;
                }
                None
            }
            _ => None,
        }
    }

    /// The surface the list shows under the field named `name`, `across`
    /// wide: it hangs from the edge the field starts at, and takes
    /// neither the keyboard nor the focus. `tab` says that Tab takes the
    /// suggestion the keys are on, or the first.
    pub(crate) fn surface(&self, name: Text, across: f64, tab: bool, rtl: bool) -> Option<Surface> {
        if !self.showing() {
            return None;
        }
        let taken = self.light.unwrap_or(0);
        let rows = self
            .items
            .iter()
            .enumerate()
            .skip(self.top)
            .take(ROWS)
            .map(|(at, offered)| Row {
                words: offered.text.clone(),
                icon: offered.icon.clone(),
                lit: self.light == Some(at),
                held: false,
                place: Some((at + 1, self.items.len())),
                key: (tab && at == taken).then_some("Tab"),
            })
            .collect();
        let how_many = Text::message("dukui-suggestions-count").arg("count", self.items.len());
        let (anchor_edge, gravity) = if rtl {
            (Edge::BottomRight, Edge::BottomLeft)
        } else {
            (Edge::BottomLeft, Edge::BottomRight)
        };
        Some(Surface {
            content: list(name, how_many, self.note.clone(), rows, across.min(WIDE)),
            version: self.version,
            kind: SurfaceKind::Popup {
                anchor: None,
                anchor_edge,
                gravity,
                offset: (0.0, 0.0),
                grab: false,
                pointer: true,
            },
        })
    }
}

/// Whether two suggestions run the same command, or neither runs one.
fn same_command(one: Option<&Act>, other: Option<&Act>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => same_act(one, other),
        (None, None) => true,
        _ => false,
    }
}
