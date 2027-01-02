// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text_field(&value, make)`, `search_field`, `password_field` and
//! `text_area`: the controls that edit a string, or a [`Secret`], that the
//! view gives them (sections 10.1, 10.2 and 14.6 of the design).
//!
//! One `Field` builder and one widget serve all four. The widget edits a
//! text that it keeps beside the value: the value itself for a string, and
//! a dot for each character of a secret, so what the editing core lays
//! out, selects and draws is never the secret's own characters. Each
//! change the core makes is made to both and sent as the command `make`
//! gave, with the value in its value field, together with the mark
//! that runs the edits of one burst of typing into one undo step. What
//! Undo takes back in an app that keeps no such steps is in `steps.rs`.
//!
//! The control shows the value it is given: a value the view gives that
//! it did not make (an undo's, a client's) replaces its text and keeps
//! each cursor on its line and column. The field that renames a list's
//! row in place (`.edit_row`) edits a draft instead (`draft.rs`). When a
//! field misbehaves, start at `LineWidget::event` for what a key does,
//! `Input` for what the text does with it, and the tests of this module for
//! what each control promises.

use std::any::Any;
use std::borrow::Cow;
use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, StrokeStyle};
use dukui_text::edit::{ChangeKind, Changes, Selection, graphemes};
use dukui_text::{Laid, TextAlign, TextStyle};
use dukui_tokens::Token;

use super::super::look::{DIMMED, Shown, control_height, from_start, paint_cross, same_act};
use super::frame::{
    AREA_LINES, DRAFT_PAD, NATURAL_WIDTH, NoteKind, Notes, PAD_X, PAD_Y, free_before, ink,
    paint_box, text_box,
};
use super::input::{Input, Outcome, PASTE_CUT, PASTE_MOST, Plain, Rules, on_one_line};
use super::number::Numbers;
use super::pattern::{CODE_GAP, InputPattern, Shape, Shaped};
use super::steps::{FieldState, Steps};
use super::suggestions::{
    Keyed, Offered, Suggesting, Suggestion, SuggestionSource, SuggestionsAsk, source,
};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::component::Component;
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, RunMark};
use crate::i18n::Translations;
use crate::keep::Kept;
use crate::secret::Secret;
use crate::standard::Standard;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Capitalize, Constraints, Content, DraftEnd, Event, EventCx,
    Focus, Handled, KeyPhase, LayoutCx, PaintCx, PointerButton, PointerPhase, PopupEvent,
    SubmitLabel, Surface, TextInputState, UpdateCx,
};
use crate::window_tree::env::{Direction, Env};
use crate::{CommandState, render::Painter};

/// The character a secret is drawn with, one for each of its characters.
const DOT: char = '\u{2022}';

/// How wide the magnifier of a search field, its clear button, the buttons
/// of a stepper and the arrow of a combo field are.
const SEARCH_ICON: f64 = 16.0;
const CLEAR_BUTTON: f64 = 20.0;
const STEP_BUTTON: f64 = 20.0;
const ARROW_BUTTON: f64 = 20.0;

/// What a field edits: a string, or a [`Secret`]. Only those two have it.
pub mod sealed {
    use std::borrow::Cow;

    use dukui_text::edit::Changes;

    use crate::widget::Event;

    /// A value a text control edits. The control edits a text of its own
    /// that stands for the value, so a secret's characters are never laid
    /// out, selected or drawn.
    pub trait Value: Clone + PartialEq + 'static {
        /// Whether the value is a secret.
        const SECRET: bool;

        /// The text the control edits: the value for a string, and a dot
        /// for each character of a secret.
        fn mirror(&self) -> String;

        /// The value once `changes`, which were made to its mirror, are
        /// made. `typed` is the text they insert, which a secret's mirror
        /// holds as dots.
        fn after(&self, changes: &Changes, typed: &str) -> Self;

        /// Where each place in a secret's mirror goes, as dots counted
        /// from the start: the mirror of `before` with `changes` and
        /// `typed` made, which has a dot for each character typed, in the
        /// mirror of `self`, the value they make, where a mark typed after
        /// a letter joins its character. `None` for a string, whose mirror
        /// is the value.
        fn places(&self, before: &Self, changes: &Changes, typed: &str) -> Option<Vec<usize>>;

        /// A value other than this one, for the debug check of `make`.
        fn another(&self) -> Self;

        /// The value that the plain text of a number is: only a string
        /// holds one.
        fn of_plain(plain: String) -> Self;

        /// `event` as the mirror's text takes it: a secret's typed,
        /// pasted and composed text is dots in it.
        fn editable(event: &Event) -> Cow<'_, Event>;
    }
}
use sealed::Value;

impl Value for String {
    const SECRET: bool = false;

    fn mirror(&self) -> String {
        self.clone()
    }

    fn after(&self, changes: &Changes, _typed: &str) -> String {
        let mut text = self.clone();
        changes.apply(&mut text);
        text
    }

    fn places(&self, _: &String, _: &Changes, _: &str) -> Option<Vec<usize>> {
        None
    }

    fn another(&self) -> String {
        format!("{self}x")
    }

    fn of_plain(plain: String) -> String {
        plain
    }

    fn editable(event: &Event) -> Cow<'_, Event> {
        Cow::Borrowed(event)
    }
}

/// The dots that stand for `text`: one for each character a person sees.
fn dots(text: &str) -> String {
    DOT.to_string().repeat(graphemes(text).len() - 1)
}

/// The first `count` characters of `text`.
fn first_characters(text: &str, count: usize) -> &str {
    let ends = graphemes(text);
    &text[..ends[count.min(ends.len() - 1)]]
}

/// `secret` with `changes`, made to its dots, made to it, each inserting
/// the characters of `typed` its dots stand for; and where in it each
/// dot of the dots with the changes made ends. The text is built in room enough for it
/// from the start, so no copy of the secret is left behind as it grows.
fn rebuilt(secret: &str, changes: &Changes, typed: &str) -> (String, Vec<usize>) {
    let ends = graphemes(secret);
    // The nth dot is the nth character of the secret.
    let character = |dot: usize| (dot / DOT.len_utf8()).min(ends.len() - 1);
    let mut text = String::with_capacity(secret.len() + typed.len() * changes.changes.len());
    let mut dot_ends = Vec::with_capacity(ends.len());
    let mut copied = 0;
    for change in &changes.changes {
        let start = character(change.range.start).max(copied);
        push_characters(&mut text, &mut dot_ends, secret, &ends[copied..=start]);
        let inserted = first_characters(typed, change.text.chars().count());
        push_characters(&mut text, &mut dot_ends, inserted, &graphemes(inserted));
        copied = character(change.range.end).max(start);
    }
    push_characters(&mut text, &mut dot_ends, secret, &ends[copied..]);
    (text, dot_ends)
}

/// Pushes the characters of `from` between `bounds`, its character
/// boundaries in order, onto `text`, and where each ends onto `ends`.
fn push_characters(text: &mut String, ends: &mut Vec<usize>, from: &str, bounds: &[usize]) {
    for pair in bounds.windows(2) {
        text.push_str(&from[pair[0]..pair[1]]);
        ends.push(text.len());
    }
}

impl Value for Secret {
    const SECRET: bool = true;

    fn mirror(&self) -> String {
        dots(self.expose_secret())
    }

    fn after(&self, changes: &Changes, typed: &str) -> Secret {
        Secret::new(rebuilt(self.expose_secret(), changes, typed).0)
    }

    fn places(&self, before: &Secret, changes: &Changes, typed: &str) -> Option<Vec<usize>> {
        let (_, dot_ends) = rebuilt(before.expose_secret(), changes, typed);
        let ends = graphemes(self.expose_secret());
        // A place stands after the characters that end at or before the
        // end of the dot before it.
        let after = |end: usize| ends.partition_point(|&at| at <= end) - 1;
        Some(std::iter::once(0).chain(dot_ends.into_iter().map(after)).collect())
    }

    fn another(&self) -> Secret {
        Secret::new(format!("{}x", self.expose_secret()))
    }

    fn of_plain(plain: String) -> Secret {
        Secret::new(plain)
    }

    fn editable(event: &Event) -> Cow<'_, Event> {
        match event {
            Event::Text(text) => Cow::Owned(Event::Text(dots(text))),
            Event::Commit(text) => Cow::Owned(Event::Commit(dots(text))),
            Event::Pasted(text) => Cow::Owned(Event::Pasted(dots(text))),
            Event::Compose(composition) => {
                let mut composed = composition.clone();
                composed.cursor = composition.cursor.as_ref().map(|cursor| {
                    // Any sender can build a composition: a cursor past
                    // its text or inside a character stands at its end.
                    let before = |at: usize| {
                        let before = composition.text.get(..at).unwrap_or(&composition.text);
                        (graphemes(before).len() - 1) * DOT.len_utf8()
                    };
                    before(cursor.start)..before(cursor.end)
                });
                composed.text = dots(&composition.text);
                Cow::Owned(Event::Compose(composed))
            }
            _ => Cow::Borrowed(event),
        }
    }
}

/// How a field looks and what its keys do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    /// One line.
    Line,
    /// One line with a magnifier and a button that clears it.
    Search,
    /// One line with an arrow that opens its suggestions.
    Combo,
    /// Several lines.
    Area,
    /// One line holding a number.
    Number,
    /// One line holding a number, with buttons that step it.
    Stepper,
}

/// A field, as `text_field`, `search_field`, `password_field` and
/// `text_area` make it. `C` is the commands of the component whose view
/// holds it, `G` the group the command is of and `V` the value, a string
/// or a [`Secret`].
pub struct Field<C, G, V> {
    value: V,
    command: G,
    look: Look,
    mono: bool,
    placeholder: Option<Text>,
    content: Content,
    capitalize: Option<Capitalize>,
    autocorrect: Option<bool>,
    submit_label: SubmitLabel,
    max_length: Option<usize>,
    submit: Option<Act>,
    cancel: Option<Act>,
    selected: Range<usize>,
    focus: Option<(Act, Act)>,
    error: Option<Text>,
    suggestions: Option<Rc<dyn SuggestionSource>>,
    /// Whether Tab writes a suggestion into the field.
    tab_completes: bool,
    /// Whether the magnifier stands at the end.
    lens_at_end: bool,
    /// The form of the text, which shapes what is typed.
    pattern: Option<InputPattern>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Shows a one-line field holding `value`. A change sends the command `make` gives for the text.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn text_field<C, G>(value: &str, make: impl Fn(String) -> G) -> Field<C, G, String>
where
    G: Commands + SetsValue<String>,
{
    field(value.to_owned(), Look::Line, Content::Text, make)
}

/// Shows a search field holding `value`: a field with a magnifier and a button that clears it. Its
/// accessible name is its command's label.
///
/// # Panics
///
/// As [`text_field`].
#[track_caller]
pub fn search_field<C, G>(value: &str, make: impl Fn(String) -> G) -> Field<C, G, String>
where
    G: Commands + SetsValue<String>,
{
    field(value.to_owned(), Look::Search, Content::Search, make)
}

/// Shows a field for a secret, drawn as dots. The field never copies it, never offers as the
/// primary selection and never reads aloud letter by letter. It holds the current password unless
/// `.content(Content::NewPassword)` says it holds a password being chosen.
///
/// # Panics
///
/// As [`text_field`].
#[track_caller]
pub fn password_field<C, G>(value: &Secret, make: impl Fn(Secret) -> G) -> Field<C, G, Secret>
where
    G: Commands + SetsValue<Secret>,
{
    field(value.clone(), Look::Line, Content::Password, make)
}

/// Shows a field of several lines holding `value`, plain text of up to about 64 KB: the whole text
/// crosses on each change.
///
/// # Panics
///
/// As [`text_field`].
#[track_caller]
pub fn text_area<C, G>(value: &str, make: impl Fn(String) -> G) -> Field<C, G, String>
where
    G: Commands + SetsValue<String>,
{
    field(value.to_owned(), Look::Area, Content::Text, make)
}

/// Shows a one-line field holding `value` that lists the suggestions `method` makes for the text as
/// the person types it: the person may type anything, or pick one (an address bar, a "To" field).
/// Alt+Down opens the list.
///
/// `method` is a method of the component whose view holds the field, as
/// `submenu(label, Self::items)` takes one. It is called with the field's
/// text while the field has the focus, and its first 50 suggestions show.
///
/// # Panics
///
/// As [`text_field`].
#[track_caller]
pub fn combo_field<C, G, T, M>(
    value: &str,
    make: impl Fn(String) -> G,
    method: M,
) -> Field<C, G, String>
where
    G: Commands + SetsValue<String>,
    T: Component<Command = C>,
    M: Fn(&T, &str) -> Vec<Suggestion<C>> + 'static,
    C: 'static,
{
    let mut combo = field(value.to_owned(), Look::Combo, Content::Text, make);
    combo.suggestions = Some(source(method));
    combo
}

#[track_caller]
fn field<C, G, V>(value: V, look: Look, content: Content, make: impl Fn(V) -> G) -> Field<C, G, V>
where
    G: Commands + SetsValue<V>,
    V: Value,
{
    let command = make(value.clone());
    let other = value.another();
    debug_assert!(
        command.clone().with_value(other.clone()) == make(other),
        "the `make` of the field for {command:?} does more than place its argument in the \
         command's value field: it must make the same command for either value"
    );
    Field {
        value,
        command,
        look,
        mono: false,
        placeholder: None,
        content,
        capitalize: None,
        autocorrect: None,
        submit_label: SubmitLabel::Return,
        max_length: None,
        submit: None,
        cancel: None,
        selected: 0..0,
        focus: None,
        error: None,
        suggestions: None,
        tab_completes: false,
        lens_at_end: false,
        pattern: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G: Commands, V: Value> Field<C, G, V> {
    /// Has all of the value selected when the field opens, so that typing
    /// replaces it, as for a name that is being changed.
    #[must_use]
    pub fn selected(self) -> Field<C, G, V> {
        self.selected_to(usize::MAX)
    }

    /// Has the first `bytes` of the value selected when the field opens, as
    /// the name of a file without its ending.
    #[must_use]
    pub fn selected_to(mut self, bytes: usize) -> Field<C, G, V> {
        self.selected = 0..bytes;
        self
    }

    /// Has the caret after the value when the field opens, for one that goes
    /// on with what the person began elsewhere.
    #[must_use]
    pub fn caret_at_end(mut self) -> Field<C, G, V> {
        self.selected = usize::MAX..usize::MAX;
        self
    }

    /// Shows `text`, in the placeholder's color, while the field is empty.
    #[must_use]
    pub fn placeholder(mut self, text: impl Into<Text>) -> Field<C, G, V> {
        self.placeholder = Some(text.into());
        self
    }

    /// Shows the text in the mono family, for a field that holds a command
    /// or code. A field keeps the face it was first shown with.
    #[must_use]
    pub fn mono(mut self) -> Field<C, G, V> {
        self.mono = true;
        self
    }

    /// Says what the field holds, which the on-screen keyboard, autofill
    /// and the password manager read.
    #[must_use]
    pub fn content(mut self, content: Content) -> Field<C, G, V> {
        debug_assert!(
            !V::SECRET || matches!(content, Content::Password | Content::NewPassword),
            "the password field for {:?} holds {content:?}, which is no password",
            self.command
        );
        self.content = content;
        self
    }

    /// Starts words with the capitals of `capitalize`, in place of the
    /// content's.
    #[must_use]
    pub fn capitalize(mut self, capitalize: Capitalize) -> Field<C, G, V> {
        self.capitalize = Some(capitalize);
        self
    }

    /// Turns the on-screen keyboard's correction and completion on or off,
    /// in place of the content's.
    #[must_use]
    pub fn autocorrect(mut self, on: bool) -> Field<C, G, V> {
        self.autocorrect = Some(on);
        self
    }

    /// Says what the on-screen keyboard's Enter key reads, for a field
    /// with `.on_submit`.
    #[must_use]
    pub fn submit_label(mut self, label: SubmitLabel) -> Field<C, G, V> {
        self.submit_label = label;
        self
    }

    /// Stops typing and pasting at `most` characters (grapheme clusters),
    /// and has the screen reader say so.
    #[must_use]
    pub fn max_length(mut self, most: usize) -> Field<C, G, V> {
        self.max_length = Some(most);
        self
    }

    /// Takes the choice of checking spelling. The field checks none, whatever the value.
    #[must_use]
    pub fn spell_check(self, _checked: bool) -> Field<C, G, V> {
        self
    }

    /// Shows `message` under the field, marks its value as refused to the
    /// screen reader, and has it say the message once when it appears.
    #[must_use]
    pub fn error(mut self, message: Option<Text>) -> Field<C, G, V> {
        self.error = message;
        self
    }
}

impl<C, G: Commands> Field<C, G, String> {
    /// Shapes what the person types into the form of `pattern`, such as a
    /// card number in groups of four. The separators show as the person
    /// types and pastes, the cursor and Backspace step over them, what
    /// cannot fit is stopped, and the command gets the text without them.
    /// A code shows a box for each group. Whether a whole value is right is
    /// the app's to say, with [`InputPattern::check`].
    #[must_use]
    pub fn pattern(mut self, pattern: InputPattern) -> Field<C, G, String> {
        self.mono |= matches!(pattern, InputPattern::Code(_));
        self.pattern = Some(pattern);
        self
    }

    /// Lists the suggestions `method` makes for the text as the person
    /// types it in a search field or a plain one, under the field. Down and
    /// Up move through them and Enter picks; Escape closes the list, and
    /// pressed again clears a search field.
    ///
    /// `method` is a method of the component whose view holds the field,
    /// as `submenu(label, Self::items)` takes one. It is called with the
    /// field's text while the field has the focus, loads nothing (its
    /// suggestions from a server or an index come from a task that `run`
    /// starts when the field's command arrives, and the method reads what
    /// has arrived), and its first 50 suggestions show.
    ///
    /// # Panics
    ///
    /// In a debug build, when the field is of another kind.
    #[must_use]
    pub fn suggestions<T, M>(mut self, method: M) -> Field<C, G, String>
    where
        T: Component<Command = C>,
        M: Fn(&T, &str) -> Vec<Suggestion<C>> + 'static,
        C: 'static,
    {
        debug_assert!(
            matches!(self.look, Look::Search | Look::Line),
            "the field for {:?} is neither a search field nor a plain one, which \
             `.suggestions(..)` is for: a combo field takes its method as an argument",
            self.command
        );
        self.suggestions = Some(source(method));
        self
    }

    /// Has Tab write the suggestion that is lit, or the first one, into the
    /// field and stay there, as a shell completes a path. With no list open
    /// Tab goes on to the next control.
    #[must_use]
    pub fn tab_completes(mut self) -> Field<C, G, String> {
        self.tab_completes = true;
        self
    }

    /// Has the magnifier of a [`search_field`] stand at the end while the
    /// field is empty, and the button that clears the field there once it
    /// is not: for the head of a window, beside an
    /// [`address_bar`](crate::address_bar).
    #[must_use]
    pub fn magnifier_at_end(mut self) -> Field<C, G, String> {
        debug_assert!(self.look == Look::Search, "only a search field has a magnifier");
        self.lens_at_end = true;
        self
    }
}

impl<C, G: Commands, V: Value> Field<C, G, V> {
    /// Sends `command` when the person presses Enter. The command is of
    /// any group the view's component can hold.
    #[must_use]
    pub fn on_submit<D: Commands>(mut self, command: D) -> Field<C, G, V>
    where
        C: Uses<D>,
    {
        self.submit = Some(Act::new(Rc::new(command), C::route()));
        self
    }

    /// Sends `command` when the person presses Escape.
    #[must_use]
    pub fn on_cancel<D: Commands>(mut self, command: D) -> Field<C, G, V>
    where
        C: Uses<D>,
    {
        self.cancel = Some(Act::new(Rc::new(command), C::route()));
        self
    }

    /// Sends the command `make` gives for `true` when the field gains the
    /// focus and for `false` when it loses it, so a form checks an address
    /// once it is typed.
    ///
    /// # Panics
    ///
    /// In a debug build, when `make` does more than place its argument in
    /// the command's value field, naming the command.
    #[must_use]
    pub fn on_focus_change<D>(mut self, make: impl Fn(bool) -> D) -> Field<C, G, V>
    where
        C: Uses<D>,
        D: Commands + SetsValue<bool>,
    {
        let lost = make(false);
        let gained = lost.clone().with_value(true);
        debug_assert!(
            gained == make(true),
            "the `make` of `on_focus_change` for {lost:?} does more than place its argument in \
             the command's value field: it must make the same command for either value"
        );
        let route = C::route();
        self.focus = Some((Act::new(Rc::new(gained), route), Act::new(Rc::new(lost), route)));
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<V>, V: Value> IntoElement<C> for Field<C, G, V> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let route = C::route();
        let command = self.command.clone();
        let send = move |value: V| Act::new(Rc::new(command.clone().with_value(value)), route);
        let kind = LineKind {
            value: self.value,
            shown: Act::new(Rc::new(self.command), route),
            edits: Edits::Sent(Rc::new(send)),
            look: self.look,
            mono: self.mono,
            placeholder: self.placeholder,
            content: self.content,
            capitalize: self.capitalize,
            autocorrect: self.autocorrect,
            submit_label: self.submit_label,
            max_length: self.max_length,
            submit: self.submit,
            cancel: self.cancel,
            selected: self.selected,
            focus: self.focus,
            error: self.error,
            numbers: None,
            align: TextAlign::Start,
            unit: None,
            suggestions: self.suggestions,
            tab_completes: self.tab_completes,
            lens_at_end: self.lens_at_end,
            pattern: self.pattern,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(made)
    }
}

/// What a field does with the person's edits.
#[derive(Clone)]
pub(super) enum Edits<V> {
    /// Sends each, as the command made with the value it leaves.
    Sent(Rc<dyn Fn(V) -> Act>),
    /// Keeps them in a draft of the name of a list's item (`draft.rs`),
    /// which opens with `selected` bytes of it selected. Enter, the focus
    /// leaving and, where it `tab_goes_on`, Tab give the list the text, and
    /// Escape drops it.
    Drafted { selected: usize, tab_goes_on: bool },
}

#[derive(Clone)]
pub(crate) struct LineKind<V: Value> {
    pub(super) value: V,
    /// The command made for the value that shows: it names the control.
    pub(super) shown: Act,
    pub(super) edits: Edits<V>,
    pub(super) look: Look,
    /// Whether its text is in the mono family.
    pub(super) mono: bool,
    pub(super) placeholder: Option<Text>,
    pub(super) content: Content,
    pub(super) capitalize: Option<Capitalize>,
    pub(super) autocorrect: Option<bool>,
    pub(super) submit_label: SubmitLabel,
    pub(super) max_length: Option<usize>,
    pub(super) submit: Option<Act>,
    pub(super) cancel: Option<Act>,
    /// The bytes of the value that are selected when it opens, with the
    /// caret after them.
    pub(super) selected: Range<usize>,
    /// The commands for the focus gained and lost.
    pub(super) focus: Option<(Act, Act)>,
    pub(super) error: Option<Text>,
    /// How the text reads as a number, for a number field.
    pub(super) numbers: Option<Rc<dyn Numbers>>,
    /// Where a text narrower than the box lies in it.
    pub(super) align: TextAlign,
    /// What the text counts, shown after it at the box's end.
    pub(super) unit: Option<Text>,
    /// The method that makes the suggestions the field lists.
    pub(super) suggestions: Option<Rc<dyn SuggestionSource>>,
    /// Whether Tab writes a suggestion into the field.
    pub(super) tab_completes: bool,
    /// Whether a search field's magnifier stands at the end.
    pub(super) lens_at_end: bool,
    /// The form of the text.
    pub(super) pattern: Option<InputPattern>,
}

impl<V: Value> LineKind<V> {
    /// The style of the text in the field.
    fn style(&self) -> TextStyle {
        if self.mono { TextStyle::mono() } else { TextStyle::body() }
    }
}

impl<V: Value> ElementKind for LineKind<V> {
    fn name(&self) -> &'static str {
        match (self.look, V::SECRET) {
            (_, true) => "password_field",
            (Look::Line, false) => "text_field",
            (Look::Search, false) => "search_field",
            (Look::Combo, false) => "combo_field",
            (Look::Area, false) => "text_area",
            (Look::Number, false) => "number_field",
            (Look::Stepper, false) => "stepper",
        }
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    /// The command made for the value that shows, which the window asks
    /// whether it can run. A draft's names the standard Rename, which the
    /// app has no say in.
    fn command(&self) -> Option<&Act> {
        match self.edits {
            Edits::Sent(_) => Some(&self.shown),
            Edits::Drafted { .. } => None,
        }
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(LineWidget::new(self.clone(), cx.env))
    }
}

pub(super) struct LineWidget<V: Value> {
    pub(super) kind: LineKind<V>,
    /// The value as the field last made it or was given it.
    pub(super) value: V,
    /// The text the input edits: the value's mirror.
    pub(super) text: String,
    pub(super) input: Input,
    label: String,
    shortcut: Option<String>,
    shown: Shown,
    focused: bool,
    caps_lock: bool,
    /// The size of the box, without the notes under it.
    size: Size,
    placeholder: Option<Arc<Laid>>,
    unit: Option<Arc<Laid>>,
    /// The room of a space between the text and the unit after it.
    unit_gap: f64,
    notes: Notes,
    /// The button of the field that is held down.
    held: Option<Part>,
    /// The language the number shows in.
    language: Option<String>,
    /// The person's language, as numbers are written and read in it.
    words: Rc<Translations>,
    /// Why the text is no value of a number field, while it is none.
    refusal: Option<Text>,
    /// What Undo and Redo walk.
    steps: Steps,
    /// The suggestions the field lists, when it has a method for them.
    suggesting: Option<Suggesting>,
    /// Whether the field reads right to left, which its list opens from.
    rtl: bool,
    /// The pattern as the person's region has it, and the characters of the
    /// text that count, which the command's value is made of.
    shaping: Option<(Shape, Vec<char>)>,
    /// How wide one character of a code's face is, for its boxes.
    advance: f64,
}

/// A button inside a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The search field's, which empties it.
    Clear,
    /// The stepper's, which steps its value up.
    Up,
    /// The stepper's, which steps its value down.
    Down,
    /// The combo field's, which opens and closes its suggestions.
    Arrow,
}

impl<V: Value> LineWidget<V> {
    fn new(kind: LineKind<V>, env: &Env) -> LineWidget<V> {
        let value = kind.value.clone();
        let text = match &kind.numbers {
            Some(numbers) => numbers.show(&kind.value.mirror(), &env.translations),
            None => value.mirror(),
        };
        let input = Input::new(env.shaper.clone(), kind.style(), env.device_scale());
        let mut widget = LineWidget {
            kind,
            value,
            text,
            input,
            label: String::new(),
            shortcut: None,
            shown: Shown { available: true, reason: None },
            focused: false,
            caps_lock: false,
            size: Size::default(),
            placeholder: None,
            unit: None,
            unit_gap: 0.0,
            notes: Notes::default(),
            held: None,
            language: env.language(),
            words: Rc::clone(&env.translations),
            refusal: None,
            steps: Steps::default(),
            suggesting: None,
            rtl: false,
            shaping: None,
            advance: 0.0,
        };
        widget.shape_for(env);
        if widget.shaping.is_some() {
            let value = widget.value.clone();
            widget.show(&value);
        }
        widget.suggesting = widget.kind.suggestions.clone().map(Suggesting::new);
        widget.read(env);
        let boundary = |at| widget.text.floor_char_boundary(at);
        let selected = &widget.kind.selected;
        let (from, to) = (boundary(selected.start), boundary(selected.end));
        if to > 0 {
            let first = vec![Selection::new(from, to)];
            widget.input.editing.select(first, &widget.text);
        }
        widget.select_draft();
        widget
    }

    fn read(&mut self, env: &Env) {
        self.label = env.label(&*self.kind.shown.command);
        self.shortcut = env.spoken_shortcut(&*self.kind.shown.command);
        self.shown = Shown::of(env, &self.kind.shown);
    }

    /// Whether the field holds a secret, of which nothing is kept, not
    /// even where the cursor was, which tells its length.
    fn secret(&self) -> bool {
        V::SECRET || self.kind.content.is_secret()
    }

    fn rules(&self) -> Rules {
        Rules {
            multiline: self.kind.look == Look::Area,
            read_only: false,
            secret: V::SECRET,
            max_length: self.kind.max_length,
            paste_most: Some(PASTE_MOST),
        }
    }

    /// Reads the pattern for the region of the person's formats.
    fn shape_for(&mut self, env: &Env) {
        let language = env.translations.formatting_language();
        let region = language.region.as_ref().map(|region| region.as_str().to_owned());
        self.shaping = self
            .kind
            .pattern
            .as_ref()
            .map(|pattern| (pattern.shape(region.as_deref()), Vec::new()));
    }

    /// Where the characters that count stand in the text of a shaped field.
    fn shaped(&self) -> Option<Shaped> {
        self.shaping.as_ref().map(|(shape, characters)| shape.shaped(characters))
    }

    /// Shows `value` as the text, each cursor keeping its line and column.
    fn show(&mut self, value: &V) {
        let shown = match (&self.kind.numbers, &mut self.shaping) {
            (Some(numbers), _) => numbers.show(&value.mirror(), &self.words),
            (None, Some((shape, characters))) => {
                *characters = shape.kept(&value.mirror());
                shape.shaped(characters).text
            }
            (None, None) => value.mirror(),
        };
        let old = std::mem::replace(&mut self.text, shown);
        self.input.editing.reset(&old, &self.text);
        self.input.replaced(&self.text);
    }

    /// Makes `changes` as [`LineWidget::commit`] does, as a step of the
    /// field that began with the selections `before`.
    fn make(
        &mut self,
        cx: &mut EventCx<'_>,
        changes: &Changes,
        typed: &str,
        before: Vec<Selection>,
    ) {
        let before = (self.text.clone(), before);
        self.commit(cx, changes, typed);
        if self.secret() {
            self.steps.changed = true;
        } else {
            let typing = matches!(changes.kind, ChangeKind::Typing | ChangeKind::InputMethod);
            self.steps.note(before, self.input.editing.selections(), typing);
        }
        if self.drafts() {
            cx.draft_changed(self.text.clone());
        }
    }

    /// Takes the field back a step, or forward one when `redo`, which sends
    /// the app the text as any edit does.
    fn walk(&mut self, cx: &mut EventCx<'_>, redo: bool) {
        let now: FieldState = (self.text.clone(), self.input.editing.selections().to_vec());
        let Some((text, selections)) = self.steps.walk(now, redo) else { return };
        if self.drafts() {
            let old = std::mem::replace(&mut self.text, text);
            self.input.editing.reset(&old, &self.text);
            cx.draft_changed(self.text.clone());
        } else if let Outcome::Changed(changes) =
            self.input.replace_all(cx, &self.text, self.rules(), &text)
        {
            self.commit(cx, &changes, "");
        }
        self.input.editing.select(selections, &self.text);
        self.input.replaced(&self.text);
        cx.relayout();
    }

    /// Makes `changes`, which the input made to the text, to the value
    /// too, and sends the value as an edit of the field. `typed` is the
    /// text the person gave that the changes insert.
    fn commit(&mut self, cx: &mut EventCx<'_>, changes: &Changes, typed: &str) {
        if self.shaping.is_some()
            && let Edits::Sent(send) = &self.kind.edits
        {
            self.commit_shaped(cx, changes, &*Rc::clone(send));
            return;
        }
        changes.apply(&mut self.text);
        let send = match &self.kind.edits {
            Edits::Sent(send) => Rc::clone(send),
            // A draft keeps its value, the name it opened with, so a view
            // given again with that name leaves the draft as it is.
            Edits::Drafted { .. } => {
                self.input.made(&self.text, changes);
                return;
            }
        };
        if let Some(numbers) = self.kind.numbers.clone() {
            self.commit_number(cx, &*numbers, &*send, changes);
        } else {
            let after = self.value.after(changes, typed);
            let before = std::mem::replace(&mut self.value, after);
            if V::SECRET {
                self.keep_dots_whole(&before, changes, typed);
            }
            cx.send_text_edit(send(self.value.clone()), RunMark::of_whole(changes));
        }
        self.input.made(&self.text, changes);
        if self.focused
            && let Some(suggesting) = &mut self.suggesting
        {
            suggesting.want(&self.text);
        }
    }

    /// Takes the input's `changes` to the characters of a shaped field,
    /// shows them in their form and sends them if they are others.
    fn commit_shaped(&mut self, cx: &mut EventCx<'_>, changes: &Changes, send: &dyn Fn(V) -> Act) {
        let Some(mut shaped) = self.shaped() else { return };
        let mut cursor = self.input.editing.selections()[0].head;
        let Some((shape, characters)) = &mut self.shaping else { return };
        // The changes count their bytes in the text before any of them, so
        // the last is made first.
        let mut after = None;
        for change in changes.changes.iter().rev() {
            let count = shape.edit(characters, &shaped, change.range.clone(), &change.text, cursor);
            shaped = shape.shaped(characters);
            cursor = shaped.place(count);
            after = Some(count);
        }
        let value = V::of_plain(shape.value(characters));
        self.text.clone_from(&shaped.text);
        if let Some(count) = after {
            let at = Selection::caret(shaped.place(count));
            self.input.editing.select(vec![at], &self.text);
        }
        self.input.reshaped(&self.text);
        if value != self.value {
            cx.send_text_edit(send(value.clone()), RunMark::of_whole(changes));
            self.value = value;
        }
        cx.relayout();
        cx.accessibility_changed();
    }

    /// Moves the cursor over the separators after it moved from `before`.
    fn step_over(&mut self, cx: &mut EventCx<'_>, before: &[Selection]) {
        let Some(shaped) = self.shaped() else { return };
        let now = self.input.editing.selections();
        if now == before {
            return;
        }
        let was = before.first().map_or(0, |selection| selection.head);
        let moved: Vec<Selection> = now
            .iter()
            .map(|selection| {
                let head = shaped.step(was, selection.head);
                if selection.is_empty() {
                    Selection::caret(head)
                } else {
                    Selection::new(shaped.place(shaped.before(selection.anchor)), head)
                }
            })
            .collect();
        self.input.editing.select(moved, &self.text);
        self.input.reshaped(&self.text);
        cx.repaint();
        cx.accessibility_changed();
    }

    /// Reads the text a number field holds: a number in range is sent
    /// when it is another than the field's, and any other text is refused
    /// with the reason, which the screen reader says as it appears.
    fn commit_number(
        &mut self,
        cx: &mut EventCx<'_>,
        numbers: &dyn Numbers,
        send: &dyn Fn(V) -> Act,
        changes: &Changes,
    ) {
        match numbers.read(&self.text, &self.words) {
            Ok(plain) => {
                self.refusal = None;
                let value = V::of_plain(plain);
                if value != self.value {
                    cx.send_text_edit(send(value.clone()), RunMark::of_whole(changes));
                    self.value = value;
                }
            }
            Err(reason) => {
                if self.refusal.is_none() {
                    cx.announce(reason.clone());
                }
                self.refusal = Some(reason);
            }
        }
        cx.relayout();
    }

    /// Steps the number of a number field up or down from the one its text
    /// reads, or from its last value while the text reads none.
    fn step(&mut self, cx: &mut EventCx<'_>, up: bool) {
        let Some(numbers) = self.kind.numbers.clone() else { return };
        let current = numbers.read(&self.text, &self.words).unwrap_or_else(|_| self.value.mirror());
        let shown = numbers.show(&numbers.step(&current, up), &self.words);
        self.replace_text(cx, &shown);
    }

    /// Replaces all the text with `text`, as an edit of its own.
    fn replace_text(&mut self, cx: &mut EventCx<'_>, text: &str) {
        let rules = self.rules();
        let before = self.input.editing.selections().to_vec();
        if let Outcome::Changed(changes) = self.input.replace_all(cx, &self.text, rules, text) {
            self.make(cx, &changes, "", before);
        }
    }

    /// Sets a number field to `value`, as the screen reader asks.
    fn set_number(&mut self, cx: &mut EventCx<'_>, value: f64) {
        let Some(numbers) = self.kind.numbers.clone() else { return };
        if let Some(plain) = numbers.set(value) {
            let shown = numbers.show(&plain, &self.words);
            self.replace_text(cx, &shown);
        }
    }

    /// Makes the dots one for each character of the secret again: a mark
    /// typed after a letter joins it, and the secret then holds one
    /// character fewer than the text has dots. Each cursor stays after the
    /// characters it stood after, which `before` with `changes` and
    /// `typed` made says.
    fn keep_dots_whole(&mut self, before: &V, changes: &Changes, typed: &str) {
        let dots = self.value.mirror();
        if dots == self.text {
            return;
        }
        let old = std::mem::replace(&mut self.text, dots);
        match self.value.places(before, changes, typed) {
            Some(places) => {
                let last = places.last().copied().unwrap_or(0);
                let place = |at: usize| {
                    places.get(at / DOT.len_utf8()).copied().unwrap_or(last) * DOT.len_utf8()
                };
                let selections = self
                    .input
                    .editing
                    .selections()
                    .iter()
                    .map(|selection| Selection::new(place(selection.anchor), place(selection.head)))
                    .collect();
                self.input.editing.select(selections, &self.text);
            }
            None => self.input.editing.reset(&old, &self.text),
        }
        self.input.reshaped(&self.text);
    }

    /// The notes an error, a paste cut short and the caps lock add under
    /// the field.
    fn note_texts(&self, env: &Env) -> Vec<(String, NoteKind)> {
        let mut notes = Vec::new();
        let error = self.kind.error.as_ref().filter(|_| !self.drafts());
        if let Some(error) = error.or(self.refusal.as_ref()) {
            notes.push((env.text(error), NoteKind::Error));
        }
        if self.input.cut {
            notes.push((env.text(&Text::message(PASTE_CUT)), NoteKind::Warning));
        }
        if V::SECRET && self.focused && self.caps_lock {
            notes.push((env.text(&Text::message("dukui-field-caps-lock")), NoteKind::Warning));
        }
        notes
    }

    /// The room the field keeps before and after its text, in the order
    /// the text reads: for its buttons, and for the unit after the text.
    fn sides(&self) -> (f64, f64) {
        let (start, end) = match self.kind.look {
            Look::Search if self.kind.lens_at_end => (PAD_X, CLEAR_BUTTON),
            Look::Search => (PAD_X + SEARCH_ICON, CLEAR_BUTTON),
            Look::Stepper => (PAD_X, STEP_BUTTON),
            Look::Combo => (PAD_X, ARROW_BUTTON),
            Look::Line | Look::Area | Look::Number => (PAD_X, PAD_X),
        };
        (start, end + self.unit.as_ref().map_or(0.0, |unit| self.unit_gap + unit.size().width))
    }

    /// The box of the text in the field, in the direction the region reads.
    fn text_view(&self, size: Size, direction: Direction, line: f64) -> Rect {
        let (start, end) = self.sides();
        let (left, right) = match direction {
            Direction::LeftToRight => (start, end),
            Direction::RightToLeft => (end, start),
        };
        text_box(size, left, right, line)
    }

    /// Where `part` is, from the field's top-left corner, when the field
    /// has it to show.
    fn button(&self, part: Part, direction: Direction) -> Option<Rect> {
        let (width, shown) = match (part, self.kind.look) {
            (Part::Clear, Look::Search) => (CLEAR_BUTTON, !self.text.is_empty()),
            (Part::Up | Part::Down, Look::Stepper) => (STEP_BUTTON, true),
            (Part::Arrow, Look::Combo) => (ARROW_BUTTON, true),
            _ => return None,
        };
        if !shown {
            return None;
        }
        let height = if matches!(part, Part::Clear | Part::Arrow) {
            self.size.height
        } else {
            self.size.height / 2.0
        };
        let top = if part == Part::Down { height } else { 0.0 };
        let left = match direction {
            Direction::LeftToRight => self.size.width - width,
            Direction::RightToLeft => 0.0,
        };
        Some(Rect::new(Point::new(left, top), Size::new(width, height)))
    }

    /// The sizes of a code's groups, for a field of one.
    fn code_groups(&self) -> Option<Rc<[usize]>> {
        match &self.kind.pattern {
            Some(InputPattern::Code(groups)) => Some(groups.sizes()).filter(|g| !g.is_empty()),
            _ => None,
        }
    }

    /// Draws a box for each group of a code, under where its characters
    /// stand, the one with the cursor in focus.
    fn paint_boxes(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        bounds: Rect,
        groups: &[usize],
        invalid: bool,
    ) {
        let cursor = self.input.editing.selections()[0].head;
        let count = self.shaped().map_or(0, |shaped| shaped.before(cursor));
        let (mut left, mut first) = (0.0, 0);
        for (index, &size) in groups.iter().enumerate() {
            let width = size as f64 * self.advance + 2.0 * PAD_X;
            let cell = Rect::new(
                Point::new(bounds.left() + left, bounds.top()),
                Size::new(width, bounds.height()),
            );
            // After the last character of a group the cursor is still in its
            // box.
            let here = (count > first || index == 0) && count <= first + size;
            paint_box(cx, painter, cell, self.focused && here, invalid);
            left += (size + CODE_GAP.len()) as f64 * self.advance;
            first += size;
        }
    }

    /// What a key tells of the keyboard's locks: the Caps Lock note shows
    /// while the lock is on.
    fn watch_caps_lock(&mut self, cx: &mut EventCx<'_>, key: &crate::widget::KeyEvent) {
        if !V::SECRET || key.phase() == crate::widget::KeyPhase::Up {
            return;
        }
        let on = match key.key() {
            // The lock's own key reports the state from before it.
            Key::Named(Named::CapsLock) => !key.modifiers().caps_lock,
            _ => key.modifiers().caps_lock,
        };
        if on != self.caps_lock {
            self.caps_lock = on;
            cx.relayout();
            if on && self.focused {
                cx.announce(Text::message("dukui-field-caps-lock"));
            }
        }
    }
}

/// The text a typing, pasting or committing event gives, which a secret's
/// value is made of: what the dots stand for.
fn given(event: &Event) -> &str {
    match event {
        Event::Text(text) | Event::Commit(text) | Event::Pasted(text) => text,
        _ => "",
    }
}

/// `event` with the breaks in the text it gives made spaces, as a field of
/// one line takes it: the event itself where its text has none, so that a
/// password typed or pasted is not copied.
pub(super) fn on_one_line_event(event: &Event) -> Cow<'_, Event> {
    let (text, give): (&str, fn(String) -> Event) = match event {
        Event::Text(text) => (text, Event::Text),
        Event::Commit(text) => (text, Event::Commit),
        Event::Pasted(text) => (text, Event::Pasted),
        _ => return Cow::Borrowed(event),
    };
    match on_one_line(text) {
        Cow::Borrowed(_) => Cow::Borrowed(event),
        Cow::Owned(one) => Cow::Owned(give(one)),
    }
}

/// An event as a field takes it, whose copy of a secret's text, where one
/// was made, is wiped when it goes.
struct Taken<'a> {
    event: Cow<'a, Event>,
    secret: bool,
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        if self.secret
            && let Cow::Owned(Event::Text(text) | Event::Commit(text) | Event::Pasted(text)) =
                &mut self.event
        {
            drop(Secret::new(std::mem::take(text)));
        }
    }
}

impl<V: Value> AnyWidget for LineWidget<V> {
    fn inspect(&self) -> Vec<(&'static str, String)> {
        self.input.place().inspect()
    }

    fn kept(&self) -> Option<Kept> {
        if self.secret() {
            return None;
        }
        Some(Kept { text: Some(self.input.place()), ..Kept::default() })
    }

    fn take_kept(&mut self, kept: &Kept) {
        if let Some(place) = kept.text
            && !self.secret()
        {
            self.input.return_to(place);
        }
    }

    fn opens_anew(&self) -> bool {
        self.kind.selected.end > 0
    }

    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<LineKind<V>>() else { return };
        let (label, available, reason) =
            (self.label.clone(), self.shown.available, self.shown.reason.clone());
        let before = self.kind.clone();
        let value_changed = kind.value != self.value;
        self.kind = kind.clone();
        self.read(cx.env);
        // The pattern, or the person's region, may be another.
        let reshaped = kind.pattern != before.pattern || self.language != cx.env.language();
        if reshaped {
            self.shape_for(cx.env);
        }
        if self.follow_suggestions() {
            cx.repaint();
        }
        self.words = Rc::clone(&cx.env.translations);
        // A number is written again when the language it is written in
        // changes, unless the person's text is being refused.
        let rewritten = self.kind.numbers.is_some()
            && self.refusal.is_none()
            && self.language != cx.env.language();
        self.language = cx.env.language();
        if value_changed || rewritten || (reshaped && self.shaping.is_some()) {
            // A value the field did not make, as an undo's: each cursor
            // keeps its line and column, and its own steps are of another
            // text.
            self.value = kind.value.clone();
            self.refusal = None;
            self.steps = Steps::default();
            self.show(&kind.value);
        }
        if kind.error.is_some()
            && kind.error != before.error
            && let Some(error) = &kind.error
        {
            cx.announce(error.clone());
        }
        let relayout = value_changed
            || rewritten
            || reshaped
            || kind.look != before.look
            || kind.error != before.error
            || kind.placeholder != before.placeholder
            || kind.align != before.align
            || kind.unit != before.unit
            || label != self.label
            || !same_act(&kind.shown, &before.shown);
        if relayout {
            cx.relayout();
        } else if available != self.shown.available || reason != self.shown.reason {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let line = cx.line("Ag", &self.kind.style(), None).size().height;
        let width = room.fit(Size::new(NATURAL_WIDTH, 0.0)).width;
        let direction = cx.inherited.direction;
        let area = self.kind.look == Look::Area;
        let mut size = Size::new(width, control_height(cx.inherited.tokens, cx.control_size()));
        if self.drafts() {
            // It stands in for a text of the row: it takes the room there
            // is, and leaves the row its height.
            let across = if room.max.width.is_finite() { room.max.width } else { width };
            size = Size::new(across, line + 2.0 * DRAFT_PAD);
        }
        if let Some(groups) = self.code_groups() {
            let style = self.kind.style();
            self.advance = cx.line("0000000000", &style, None).size().width / 10.0;
            let characters = groups.iter().sum::<usize>() + CODE_GAP.len() * (groups.len() - 1);
            size.width = (characters as f64 * self.advance + 2.0 * PAD_X).ceil();
        }
        let width = size.width;
        self.unit_gap = 0.0;
        self.unit = self.kind.unit.as_ref().map(|unit| {
            let unit = cx.env().text(unit);
            if spaced(&unit) {
                // A space alone measures nothing, so it is taken from between
                // two letters.
                let wide = |words| cx.line(words, &TextStyle::body(), None).size().width;
                self.unit_gap = wide("n n") - wide("nn");
            }
            cx.line(&unit, &TextStyle::body(), None)
        });
        let notes = self.note_texts(cx.env());
        self.notes = Notes::lay_out(cx, &notes, (width - 2.0 * PAD_X).max(0.0));
        let spare = self.notes.height();
        let most = room.max.height - spare;
        if area {
            // The text is laid out at the width it will have, which says
            // how tall it is.
            let tall = Size::new(width, f64::MAX / 4.0);
            let view = self.text_view(tall, direction, line);
            let height = self.input.height_for(cx, &self.text, view, most);
            size.height = height.max(AREA_LINES * line) + 2.0 * PAD_Y;
            // One told to be taller than its text fills that room, so that
            // its box is where the pointer and the focus find it.
            size.height = size.height.max(room.min.height - spare);
        }
        if area && most.is_finite() {
            size.height = size.height.min(most.max(line + 2.0 * PAD_Y));
        }
        self.size = size;
        let view = self.text_view(size, direction, line);
        // Numbers in groups and addresses read from the left in every
        // language, and a code stands from the left, as its boxes do.
        self.input.left_to_right = self.shaping.is_some();
        let align = match direction {
            Direction::RightToLeft if self.code_groups().is_some() => TextAlign::End,
            _ => self.kind.align,
        };
        self.input.lay_out(cx, &self.text, view, area, align);
        self.placeholder = self.kind.placeholder.as_ref().map(|words| {
            let words = cx.env().text(words);
            cx.line(&words, &TextStyle::body(), Some(view.width()))
        });
        room.fit(Size::new(size.width, size.height + spare))
    }

    fn baseline(&self) -> Option<f64> {
        Some(self.input.baseline())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let outer = Rect::new(bounds.origin, self.size);
        let dim = if self.shown.available { 1.0 } else { DIMMED };
        painter.opacity(dim, |painter| {
            // A number field's own refusal is drawn as an error is.
            let invalid = self.kind.error.is_some() || self.refusal.is_some();
            if let Some(groups) = self.code_groups() {
                self.paint_boxes(cx, painter, outer, &groups, invalid);
            } else {
                paint_box(cx, painter, outer, self.focused, invalid);
            }
            match self.kind.look {
                Look::Search => self.paint_search(cx, painter, outer, direction),
                Look::Stepper => self.paint_stepper(cx, painter, outer),
                Look::Combo => self.paint_arrow(cx, painter, outer),
                Look::Line | Look::Area | Look::Number => {}
            }
            let empty = self.text.is_empty() && self.input.editing.composition().is_none();
            match (&self.placeholder, empty) {
                (Some(laid), true) => {
                    let view = self.input.view();
                    let free = view.width() - laid.size().width;
                    let left = view.left() + free * free_before(self.kind.align, direction);
                    let at = Point::new(outer.left() + left, outer.top() + view.top());
                    laid.paint(painter, at, cx.color(Token::Muted), Antialias::Gray);
                }
                _ => self.input.paint(
                    cx,
                    painter,
                    outer,
                    ink(cx, self.shown.available),
                    &Plain,
                    self.focused,
                ),
            }
            if let Some(unit) = &self.unit {
                let view = self.input.view();
                let left = match direction {
                    Direction::LeftToRight => view.right() + self.unit_gap,
                    Direction::RightToLeft => view.left() - self.unit_gap - unit.size().width,
                };
                let at = Point::new(outer.left() + left, outer.top() + view.top());
                unit.paint(painter, at, ink(cx, self.shown.available), Antialias::Gray);
            }
        });
        self.notes.paint(cx, painter, bounds, outer.bottom());
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.rtl = cx.direction() == Direction::RightToLeft;
        if let Some(handled) = self.suggestion_event(cx, event) {
            return handled;
        }
        if let Some(handled) = self.draft_event(cx, event) {
            return handled;
        }
        match event {
            Event::Focus(gained) => {
                self.focus_changed(cx, *gained);
                return Handled::Yes;
            }
            _ if !self.shown.available => return Handled::No,
            Event::Standard(standard @ (Standard::Undo | Standard::Redo)) => {
                self.walk(cx, *standard == Standard::Redo);
                return Handled::Yes;
            }
            Event::Key(key) if self.steps_with(key).is_some() => {
                let up = self.steps_with(key) == Some(true);
                self.step(cx, up);
                return Handled::Yes;
            }
            Event::Action(Action::Increment) if self.kind.numbers.is_some() => {
                self.step(cx, true);
                return Handled::Yes;
            }
            Event::Action(Action::Decrement) if self.kind.numbers.is_some() => {
                self.step(cx, false);
                return Handled::Yes;
            }
            Event::Action(Action::SetValue(value)) if self.kind.numbers.is_some() => {
                self.set_number(cx, *value);
                return Handled::Yes;
            }
            Event::Key(key) => self.watch_caps_lock(cx, key),
            Event::Pointer(pointer) if self.presses_button(cx, pointer) => return Handled::Yes,
            _ => {}
        }
        let rules = self.rules();
        let event = if rules.multiline { Cow::Borrowed(event) } else { on_one_line_event(event) };
        let taken = Taken { event, secret: V::SECRET };
        let event = &*taken.event;
        let typed = given(event);
        let editable = V::editable(event);
        let before = self.input.editing.selections().to_vec();
        let cursors = self.shaping.is_some().then(|| before.clone());
        match self.input.event(cx, &editable, &self.text, rules) {
            Outcome::Ignored => Handled::No,
            Outcome::Handled => {
                if let Some(cursors) = cursors {
                    self.step_over(cx, &cursors);
                }
                Handled::Yes
            }
            Outcome::Changed(changes) => {
                self.make(cx, &changes, typed, before);
                Handled::Yes
            }
            Outcome::Submit if self.drafts() => {
                cx.end_draft(DraftEnd::Enter(self.new_name()));
                Handled::Yes
            }
            Outcome::Cancel if self.drafts() => {
                cx.end_draft(DraftEnd::Escape);
                Handled::Yes
            }
            Outcome::Submit => Self::send_key_command(cx, self.kind.submit.clone()),
            Outcome::Cancel => Self::send_key_command(cx, self.kind.cancel.clone()),
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(match (self.kind.look, V::SECRET) {
            (_, true) => Role::PasswordField,
            (Look::Search, false) => Role::SearchField,
            (Look::Combo, false) => Role::ComboBox,
            (Look::Number | Look::Stepper, false) => Role::SpinButton,
            (Look::Line | Look::Area, false) => Role::TextField,
        });
        if let Some(suggesting) = &self.suggesting {
            node.set_state(if suggesting.showing() { State::Expanded } else { State::Collapsed });
        }
        if self.kind.look == Look::Area {
            node.set_multiline();
        }
        node.name_by_command(&*self.kind.shown.command);
        if let Some(keys) = &self.shortcut {
            node.set_shortcut(keys.clone());
        }
        node.set_value_text(Text::data(&self.text));
        node.add_action(Action::SetSelection(0..0));
        if let Some(numbers) = &self.kind.numbers {
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
            if let Some((value, range)) = numbers.reading(&self.value.mirror()) {
                node.add_action(Action::SetValue(value));
                if let Some(range) = range {
                    node.set_value(value, range);
                }
            }
        }
        if let Some(error) = self.kind.error.as_ref().or(self.refusal.as_ref()) {
            node.set_state(State::Invalid);
            node.set_description(error.clone());
        } else if let Some(placeholder) = &self.kind.placeholder {
            node.set_description(placeholder.clone());
        } else if let Some(unit) = &self.kind.unit {
            node.set_description(unit.clone());
        }
        if let Some(reason) = &self.shown.reason
            && !self.shown.available
        {
            node.set_disabled(reason.clone());
        }
        self.input.describe(cx, node, &self.text);
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let name = label_message(&*self.kind.shown.command);
        let tab = self.kind.tab_completes;
        self.suggesting.as_ref()?.surface(name, self.size.width, tab, self.rtl)
    }

    fn suggestions_ask(&self) -> Option<SuggestionsAsk> {
        self.suggesting.as_ref()?.ask()
    }

    fn suggestions_give(
        &mut self,
        offered: Option<Vec<Offered>>,
        _looks: Option<Vec<Option<super::token_field::TokenLook>>>,
    ) -> Vec<Text> {
        let count =
            self.suggesting.as_mut().zip(offered).and_then(|(list, offered)| list.give(offered));
        count
            .map(|count| Text::message("dukui-suggestions-count").arg("count", count))
            .into_iter()
            .collect()
    }

    fn text_input(&self) -> Option<TextInputState> {
        let mut state = self.input.text_input(&self.text, self.kind.content, self.rules());
        if let Some(capitalize) = self.kind.capitalize {
            state.capitalize = capitalize;
        }
        if let Some(on) = self.kind.autocorrect {
            state.autocorrect = on;
        }
        state.submit = self.kind.submit_label;
        Some(state)
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        let mut offered = self.input.standards(&self.text, self.rules());
        offered.extend(self.steps.standards());
        offered
    }

    fn sends_edits(&self) -> bool {
        !self.drafts()
    }

    fn is_changed(&self) -> bool {
        self.steps.changed
    }
}

impl<V: Value> LineWidget<V> {
    /// Takes the method a later view gave for the suggestions, and lists
    /// none when the view gave none.
    /// Returns whether the field's list is asked for again.
    fn follow_suggestions(&mut self) -> bool {
        match (self.suggesting.as_mut(), self.kind.suggestions.clone()) {
            (Some(suggesting), Some(source)) => suggesting.follow(source),
            (None, Some(source)) => {
                self.suggesting = Some(Suggesting::new(source));
                false
            }
            (_, None) => self.suggesting.take().is_some_and(|gone| gone.showing()),
        }
    }

    /// What the suggestions do with `event`, if the field lists any and
    /// the event is theirs: the pointer and keys of its list.
    fn suggestion_event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Option<Handled> {
        let suggesting = self.suggesting.as_mut()?;
        match event {
            Event::Popup(PopupEvent::Dismiss) => {
                suggesting.close();
                cx.repaint();
                cx.accessibility_changed();
                Some(Handled::Yes)
            }
            Event::Popup(popup) => {
                if let Some(at) = suggesting.popup(*popup) {
                    self.pick_suggestion(cx, at);
                }
                cx.repaint();
                Some(Handled::Yes)
            }
            Event::Key(key) if self.shown.available => self.suggestion_key(cx, key),
            _ => None,
        }
    }

    /// What a key does to the list: Alt+Down opens it, Escape closes it and
    /// then clears a search field, Down, Up and Enter move and pick. A key
    /// that is none of its business is the text's.
    fn suggestion_key(
        &mut self,
        cx: &mut EventCx<'_>,
        key: &crate::widget::KeyEvent,
    ) -> Option<Handled> {
        let suggesting = self.suggesting.as_mut()?;
        if !matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) {
            return None;
        }
        let held = key.modifiers();
        let plain = !(held.control || held.alt || held.logo || held.shift);
        match key.key() {
            Key::Named(Named::Down) if held.alt && !(held.control || held.logo || held.shift) => {
                suggesting.want(&self.text);
                cx.repaint();
                Some(Handled::Yes)
            }
            Key::Named(Named::Escape) if plain => {
                if suggesting.close() {
                    cx.repaint();
                    cx.accessibility_changed();
                    return Some(Handled::Yes);
                }
                (self.kind.look == Look::Search && !self.text.is_empty()).then(|| {
                    self.clear_text(cx);
                    Handled::Yes
                })
            }
            Key::Named(Named::Tab) if plain && self.kind.tab_completes && suggesting.showing() => {
                let text = suggesting.lit().or(suggesting.get(0)).map(|one| one.text.clone())?;
                self.replace_text(cx, &text);
                Some(Handled::Yes)
            }
            Key::Named(Named::Tab) => {
                suggesting.close();
                cx.repaint();
                None
            }
            // Enter with no suggestion lit submits the text, which ends the
            // person's use of the list.
            Key::Named(Named::Enter) if plain && suggesting.lit().is_none() => {
                suggesting.close();
                cx.repaint();
                None
            }
            _ => match suggesting.key(key) {
                Keyed::Ignored => None,
                Keyed::Handled => {
                    cx.repaint();
                    Some(Handled::Yes)
                }
                Keyed::Moved(at) => {
                    if let Some(offered) = suggesting.get(at) {
                        cx.announce(Text::data(&offered.text));
                    }
                    cx.repaint();
                    Some(Handled::Yes)
                }
                Keyed::Picked(at) => {
                    self.pick_suggestion(cx, at);
                    Some(Handled::Yes)
                }
            },
        }
    }

    /// Picks the suggestion `at`: its command runs, or else its words fill
    /// the field and are submitted, as typing them and pressing Enter
    /// would.
    fn pick_suggestion(&mut self, cx: &mut EventCx<'_>, at: usize) {
        let Some(offered) = self.suggesting.as_ref().and_then(|list| list.get(at)).cloned() else {
            return;
        };
        match offered.act {
            Some(act) => cx.send(act),
            None => {
                self.replace_text(cx, &offered.text);
                if let Some(submit) = self.kind.submit.clone() {
                    cx.send(submit);
                }
            }
        }
        if let Some(suggesting) = &mut self.suggesting {
            suggesting.close();
        }
        cx.repaint();
        cx.accessibility_changed();
    }

    /// Empties the field, as a step of its own, and leaves its list closed.
    fn clear_text(&mut self, cx: &mut EventCx<'_>) {
        let before = self.input.editing.selections().to_vec();
        if let Outcome::Changed(changes) = self.input.clear(cx, &self.text, self.rules()) {
            self.make(cx, &changes, "", before);
        }
        if let Some(suggesting) = &mut self.suggesting {
            suggesting.close();
        }
    }

    /// The combo field's arrow: opens the list for the text, or closes it.
    fn toggle_suggestions(&mut self, cx: &mut EventCx<'_>) {
        let Some(suggesting) = &mut self.suggesting else { return };
        if !suggesting.close() {
            suggesting.want(&self.text);
        }
        cx.repaint();
        cx.accessibility_changed();
    }

    /// The field gained or lost the keyboard's focus.
    fn focus_changed(&mut self, cx: &mut EventCx<'_>, gained: bool) {
        self.focused = gained;
        if !gained {
            self.caps_lock = false;
            self.held = None;
            if let Some(suggesting) = &mut self.suggesting {
                suggesting.close();
            }
        }
        if !gained && self.kind.numbers.is_some() {
            // A number goes back to the last one the field made, written as
            // it writes numbers.
            self.refusal = None;
            let value = self.value.clone();
            self.show(&value);
        }
        cx.relayout();
        if let Some((entered, left)) = &self.kind.focus {
            cx.send(if gained { entered.clone() } else { left.clone() });
        }
        if !gained && self.drafts() {
            cx.end_draft(DraftEnd::Leaving(self.new_name()));
        }
    }

    /// Which way `key` steps a number field: `Some(true)` for Up and
    /// `Some(false)` for Down.
    fn steps_with(&self, key: &crate::widget::KeyEvent) -> Option<bool> {
        let modifiers = key.modifiers();
        if self.kind.numbers.is_none()
            || key.phase() == crate::widget::KeyPhase::Up
            || modifiers.control
            || modifiers.alt
            || modifiers.logo
        {
            return None;
        }
        match key.key() {
            Key::Named(Named::Up) => Some(true),
            Key::Named(Named::Down) => Some(false),
            _ => None,
        }
    }

    /// Sends the command of Enter or Escape, if the field has one; a key it
    /// has no command for goes on to what is behind the field.
    fn send_key_command(cx: &mut EventCx<'_>, command: Option<Act>) -> Handled {
        let Some(command) = command else { return Handled::No };
        cx.send(command);
        Handled::Yes
    }

    /// Whether `pointer` is a press or a release of a button of the field,
    /// which a release over the button the press began on works.
    fn presses_button(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &crate::widget::PointerEvent,
    ) -> bool {
        if pointer.button() != Some(PointerButton::Primary) {
            return false;
        }
        let direction = cx.direction();
        let over = [Part::Clear, Part::Up, Part::Down, Part::Arrow].into_iter().find(|part| {
            self.button(*part, direction).is_some_and(|button| button.contains(pointer.position()))
        });
        match pointer.phase() {
            PointerPhase::Down => {
                self.held = over;
                over.is_some()
            }
            PointerPhase::Up => {
                let Some(part) = self.held.take() else { return false };
                if over == Some(part) {
                    self.work(cx, part);
                }
                true
            }
            _ => false,
        }
    }

    /// Does what the button `part` is for.
    fn work(&mut self, cx: &mut EventCx<'_>, part: Part) {
        match part {
            Part::Clear => self.clear_text(cx),
            Part::Up => self.step(cx, true),
            Part::Down => self.step(cx, false),
            Part::Arrow => self.toggle_suggestions(cx),
        }
    }

    /// Draws the magnifier at the start of a search field, or at its end
    /// where it stands there and gives way to the clear button, and, when
    /// there is text, the clear button at the end.
    fn paint_search(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        outer: Rect,
        direction: Direction,
    ) {
        let ink = cx.color(Token::Muted);
        let style = StrokeStyle::new(1.5).cap(Cap::Round);
        let middle = outer.top() + outer.height() / 2.0;
        let at_end = self.kind.lens_at_end;
        if !at_end || self.text.is_empty() {
            let start = if at_end { outer.width() - PAD_X - 10.5 } else { PAD_X + 4.5 };
            let lens_x = from_start(outer, direction, start, 0.0);
            let sign = if direction == Direction::LeftToRight { 1.0 } else { -1.0 };
            painter.stroke(
                &dukui_render::geometry::Circle::new(Point::new(lens_x, middle - 1.0), 4.0),
                ink,
                &style,
            );
            let mut handle = Path::new();
            handle.move_to(Point::new(lens_x + sign * 3.0, middle + 2.0));
            handle.line_to(Point::new(lens_x + sign * 6.0, middle + 5.0));
            painter.stroke(&handle, ink, &style);
        }
        if let Some(button) = self.button(Part::Clear, direction) {
            let at = Point::new(outer.left() + button.left() + button.width() / 2.0, middle);
            let held = if self.held == Some(Part::Clear) { cx.color(Token::Text) } else { ink };
            paint_cross(painter, at, (3.0, 1.5), held);
        }
    }

    /// Draws the arrow of a combo field, which opens its suggestions.
    fn paint_arrow(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, outer: Rect) {
        let Some(button) = self.button(Part::Arrow, cx.direction()) else { return };
        let cell = Rect::new(
            Point::new(outer.left() + button.left(), outer.top() + button.top()),
            button.size,
        );
        let hot = self.held == Some(Part::Arrow);
        crate::controls::choice::combo::paint_arrow(cx, painter, cell, hot);
    }

    /// Draws the buttons of a stepper: a chevron up above one down.
    fn paint_stepper(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, outer: Rect) {
        let direction = cx.direction();
        let style = StrokeStyle::new(1.5).cap(Cap::Round);
        for (part, tip) in [(Part::Up, -1.0), (Part::Down, 1.0)] {
            let Some(button) = self.button(part, direction) else { continue };
            let ink = cx.color(if self.held == Some(part) { Token::Text } else { Token::Muted });
            let at = Point::new(
                outer.left() + button.left() + button.width() / 2.0,
                outer.top() + button.top() + button.height() / 2.0,
            );
            let mut chevron = Path::new();
            chevron.move_to(Point::new(at.x - 3.5, at.y - tip * 1.5));
            chevron.line_to(Point::new(at.x, at.y + tip * 1.5));
            chevron.line_to(Point::new(at.x + 3.5, at.y - tip * 1.5));
            painter.stroke(&chevron, ink, &style);
        }
    }
}

/// Whether a space stands between a number and `unit`: a word or a symbol
/// such as "tiles" or "km" is set off, a sign such as "%" or "°" stands
/// against its number.
fn spaced(unit: &str) -> bool {
    unit != "°"
        && !unit.starts_with(|c: char| c.is_whitespace() || matches!(c, '%' | '‰' | '′' | '″'))
}
