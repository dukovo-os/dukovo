// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The input method on windowd: `zwp_text_input_manager_v3` and the
//! seat's `zwp_text_input_v3` (section 14.6 of the design).
//!
//! The protocol is a conversation about state. The app enables text
//! input while a field has the focus, sends the field's state with a
//! `commit`, and the input method answers with `preedit_string`,
//! `commit_string` and `delete_surrounding_text`, which take effect at
//! `done`. [`Session`] holds the rules of that conversation and has no
//! connection: what each call returns is the requests to send or the
//! events to tell, so the order and the serials are tested without a
//! window server. The glue at the end sends and tells them.
//!
//! The rules, as `text-input-v3` has them:
//! - Text input is enabled only for a window that has the text-input
//!   focus (`enter`) and a field in focus, and its state is sent after
//!   each enable, with a `commit`, but afterwards only what changed.
//! - After `enter` and after a `disable` the compositor holds no state,
//!   so the next state is sent whole.
//! - `done` carries the number of `commit` requests the compositor had
//!   seen. A `done` with another number is applied, but the state the app
//!   holds is not sent until a `done` with the right number comes, and
//!   then all of it is.
//! - A `done` is told as a deletion, then a commit, then a composition.
//!
//! When an input method seems to do nothing, look at `WAYLAND_DEBUG=1`
//! for the `commit` requests and the serials of the `done` events.

use std::collections::BTreeMap;
use std::mem;
use std::ops::Range;

use wayland_client::protocol::wl_seat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};

use super::Told;
use crate::{
    ContentHints, ContentPurpose, Event, PlatformError, TextInputEvent, TextInputState, WindowId,
    around_caret,
};

/// A request the session has the connection send.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    Enable,
    Disable,
    Surrounding { text: String, cursor: i32, anchor: i32 },
    Cause(zwp_text_input_v3::ChangeCause),
    ContentType { hint: zwp_text_input_v3::ContentHint, purpose: zwp_text_input_v3::ContentPurpose },
    Rectangle { x: i32, y: i32, width: i32, height: i32 },
    Commit,
}

/// What the input method asked since the last `done`.
#[derive(Debug, Default)]
struct Pending {
    /// The composition, if it is not empty, and where its caret is.
    preedit: Option<(String, Option<Range<usize>>)>,
    commit: Option<String>,
    delete: (usize, usize),
}

/// What a `done` makes of the session.
#[derive(Debug, Default, PartialEq)]
struct Done {
    events: Vec<Event>,
    requests: Vec<Request>,
}

/// The conversation with the input method.
#[derive(Debug, Default)]
pub(super) struct Session {
    /// The window that has the text-input focus.
    entered: Option<WindowId>,
    /// The field of each window that has one, as the app last said.
    wanted: BTreeMap<WindowId, TextInputState>,
    /// Text input is enabled for the entered window.
    enabled: bool,
    /// What the compositor holds of the state, while text input is enabled.
    sent: Option<TextInputState>,
    /// How many `commit` requests were sent, which a `done` counts.
    commits: u32,
    /// A `done` came with a number that was not `commits`: the state waits
    /// for one that has it, and is sent whole then.
    behind: bool,
    /// The input method had text committed or deleted, which the app has
    /// yet to answer with the state it makes of them: the next state sent
    /// is its doing. A composition is never in the surrounding text, so
    /// one alone leaves the next change the person's.
    answering: bool,
    /// The app shows a composition.
    composing: bool,
    pending: Pending,
}

impl Session {
    /// The app tells of the field of `window` that has the focus, or, with
    /// none, that no field has it.
    fn want(&mut self, window: WindowId, state: Option<&TextInputState>) -> Vec<Request> {
        if self.wanted.get(&window) == state {
            return Vec::new();
        }
        match state {
            Some(state) => self.wanted.insert(window, state.clone()),
            None => self.wanted.remove(&window),
        };
        self.sync()
    }

    /// The window is closed, and has nothing to say to the input method.
    fn forget(&mut self, window: WindowId) {
        self.wanted.remove(&window);
        if self.entered == Some(window) {
            self.reset();
            self.entered = None;
        }
    }

    /// The text-input focus is on `window`.
    fn enter(&mut self, window: WindowId) -> Vec<Request> {
        self.reset();
        self.entered = Some(window);
        self.sync()
    }

    /// The text-input focus left its window. Returns the event that ends
    /// the composition, if there was one: the protocol has the client
    /// drop it.
    fn leave(&mut self) -> Option<Event> {
        let window = self.entered.take()?;
        let composing = self.composing;
        self.reset();
        composing.then(|| Event::TextInput {
            window,
            event: TextInputEvent::Compose { text: String::new(), cursor: None },
        })
    }

    /// What the compositor holds is gone: nothing is enabled or pending.
    fn reset(&mut self) {
        self.enabled = false;
        self.sent = None;
        self.behind = false;
        self.answering = false;
        self.composing = false;
        self.pending = Pending::default();
    }

    /// The requests that bring the compositor to the state the app wants
    /// for the entered window.
    fn sync(&mut self) -> Vec<Request> {
        let wanted = self.entered.and_then(|window| self.wanted.get(&window)).cloned();
        match (wanted, self.enabled) {
            (None, false) => Vec::new(),
            (None, true) => self.disable(),
            // The state waits for the `done` that has the right number.
            (Some(_), true) if self.behind => Vec::new(),
            (Some(state), enabled) => self.send(&state, !enabled),
        }
    }

    fn disable(&mut self) -> Vec<Request> {
        self.reset();
        vec![Request::Disable, self.commit()]
    }

    /// Sends `state`, all of it when `whole`, else what differs from what
    /// the compositor holds, and enables text input first if it is not.
    fn send(&mut self, state: &TextInputState, whole: bool) -> Vec<Request> {
        let enabling = !self.enabled;
        let held = if whole { None } else { self.sent.as_ref() };
        let mut requests = Vec::new();
        if enabling {
            requests.push(Request::Enable);
        }
        // Text the compositor never held has no cause to tell. The app
        // answers the input method with the first state it sends after
        // the `done`, and any later change is another's.
        let other_cause = !enabling && !mem::take(&mut self.answering);
        requests.extend(changes(state, held, other_cause));
        if requests.is_empty() {
            return requests;
        }
        requests.push(self.commit());
        self.enabled = true;
        self.sent = Some(state.clone());
        requests
    }

    fn commit(&mut self) -> Request {
        self.commits = self.commits.wrapping_add(1);
        Request::Commit
    }

    /// The input method composes `text`, with its caret from `begin` to
    /// `end` bytes in it, or hides the caret with a negative offset.
    fn preedit(&mut self, text: Option<String>, begin: i32, end: i32) {
        self.pending.preedit = text.filter(|text| !text.is_empty()).map(|text| {
            let cursor = preedit_cursor(&text, begin, end);
            (text, cursor)
        });
    }

    /// The input method has `text` inserted.
    fn commit_text(&mut self, text: Option<String>) {
        self.pending.commit = text.filter(|text| !text.is_empty());
    }

    /// The input method has bytes around the caret deleted.
    fn delete(&mut self, before: u32, after: u32) {
        let length = |bytes: u32| usize::try_from(bytes).unwrap_or(usize::MAX);
        self.pending.delete = (length(before), length(after));
    }

    /// What the input method asked is to take effect, as of the compositor's
    /// count of `commit` requests.
    fn done(&mut self, serial: u32) -> Done {
        let pending = mem::take(&mut self.pending);
        let Some(window) = self.entered.filter(|_| self.enabled) else {
            // An answer that crossed the app's `disable` is about a
            // field that is no longer in focus.
            return Done::default();
        };
        let events = self.events_of(pending, window);
        let mut requests = Vec::new();
        if serial != self.commits {
            self.behind = true;
        } else if mem::take(&mut self.behind) {
            let wanted = self.wanted.get(&window).cloned();
            requests = wanted.map_or_else(Vec::new, |state| self.send(&state, true));
        }
        // The app's next state, which tells what a commit or a deletion
        // did, is the input method's own doing.
        self.answering |= events.iter().any(|event| {
            matches!(
                event,
                Event::TextInput {
                    event: TextInputEvent::Commit(_) | TextInputEvent::DeleteAround { .. },
                    ..
                }
            )
        });
        Done { events, requests }
    }

    /// The events a `done` tells, in the order the protocol has them
    /// applied. The composition shown before is replaced first: by an
    /// event that follows, or by one that ends it.
    fn events_of(&mut self, pending: Pending, window: WindowId) -> Vec<Event> {
        let Pending { preedit, commit, delete: (before, after) } = pending;
        let deleting = before != 0 || after != 0;
        let ends = self.composing && (deleting || (commit.is_none() && preedit.is_none()));
        let mut events = Vec::new();
        if ends {
            events.push(TextInputEvent::Compose { text: String::new(), cursor: None });
        }
        if deleting {
            events.push(TextInputEvent::DeleteAround { before, after });
        }
        events.extend(commit.map(TextInputEvent::Commit));
        self.composing = preedit.is_some();
        events.extend(preedit.map(|(text, cursor)| TextInputEvent::Compose { text, cursor }));
        events.into_iter().map(|event| Event::TextInput { window, event }).collect()
    }
}

/// The requests that make the compositor's `held` state `state`: all of
/// it, with none held. A change of text that the input method did not
/// cause is said to be another's, with `other_cause`: the input method
/// takes the change to be its own otherwise.
fn changes(
    state: &TextInputState,
    held: Option<&TextInputState>,
    other_cause: bool,
) -> Vec<Request> {
    let mut requests = Vec::new();
    let differs = |same: fn(&TextInputState, &TextInputState) -> bool| {
        held.is_none_or(|held| !same(held, state))
    };
    // A secret field's text is never sent, whatever the app put in it.
    let secret = state.hints.is_secret();
    if !secret && differs(|a, b| (&a.surrounding, &a.cursor) == (&b.surrounding, &b.cursor)) {
        if other_cause {
            requests.push(Request::Cause(zwp_text_input_v3::ChangeCause::Other));
        }
        requests.push(surrounding_request(state));
    }
    if differs(|a, b| (a.purpose, a.hints) == (b.purpose, b.hints)) {
        let (hint, purpose) = (hint_of(state.hints), purpose_of(state.purpose));
        requests.push(Request::ContentType { hint, purpose });
    }
    if differs(|a, b| a.caret == b.caret) {
        let caret = state.caret;
        let (x, y) = (signed(caret.x), signed(caret.y));
        let (width, height) = (signed(caret.width), signed(caret.height));
        requests.push(Request::Rectangle { x, y, width, height });
    }
    requests
}

/// A length or an offset as the protocol's signed integer: one beyond it
/// is the largest.
fn signed<T: TryInto<i32>>(length: T) -> i32 {
    length.try_into().unwrap_or(i32::MAX)
}

/// The surrounding text as a request carries it: at most
/// [`crate::SURROUNDING_MOST`] bytes around the caret ([`around_caret`]),
/// as the app may hand more.
/// The protocol has no zero byte in a string, so one is sent as a space,
/// which keeps every offset.
fn surrounding_request(state: &TextInputState) -> Request {
    let (part, cursor) = around_caret(&state.surrounding, &state.cursor);
    Request::Surrounding {
        text: state.surrounding[part].replace('\0', " "),
        cursor: signed(cursor.end),
        anchor: signed(cursor.start),
    }
}

/// The caret an input method shows in its composition: the bytes from
/// `begin` to `end` of `text`, none when either is negative, which hides
/// it. An offset beyond the text or inside a character is brought to the
/// text's end or the character's start.
fn preedit_cursor(text: &str, begin: i32, end: i32) -> Option<Range<usize>> {
    let place = |offset: i32| {
        let offset = usize::try_from(offset).ok()?;
        Some(text.floor_char_boundary(offset))
    };
    let (begin, end) = (place(begin)?, place(end)?);
    Some(begin.min(end)..begin.max(end))
}

/// The protocol's hints for `hints`.
fn hint_of(hints: ContentHints) -> zwp_text_input_v3::ContentHint {
    use zwp_text_input_v3::ContentHint as Hint;
    let named = [
        (hints.completion, Hint::Completion),
        (hints.spellcheck, Hint::Spellcheck),
        (hints.auto_capitalization, Hint::AutoCapitalization),
        (hints.lowercase, Hint::Lowercase),
        (hints.uppercase, Hint::Uppercase),
        (hints.titlecase, Hint::Titlecase),
        (hints.hidden_text, Hint::HiddenText),
        (hints.sensitive_data, Hint::SensitiveData),
        (hints.latin, Hint::Latin),
        (hints.multiline, Hint::Multiline),
    ];
    named.into_iter().filter(|(set, _)| *set).fold(Hint::None, |all, (_, hint)| all | hint)
}

/// The protocol's purpose for `purpose`.
const fn purpose_of(purpose: ContentPurpose) -> zwp_text_input_v3::ContentPurpose {
    use zwp_text_input_v3::ContentPurpose as Wire;
    match purpose {
        ContentPurpose::Normal => Wire::Normal,
        ContentPurpose::Alpha => Wire::Alpha,
        ContentPurpose::Digits => Wire::Digits,
        ContentPurpose::Number => Wire::Number,
        ContentPurpose::Phone => Wire::Phone,
        ContentPurpose::Url => Wire::Url,
        ContentPurpose::Email => Wire::Email,
        ContentPurpose::Name => Wire::Name,
        ContentPurpose::Password => Wire::Password,
        ContentPurpose::Pin => Wire::Pin,
        ContentPurpose::Date => Wire::Date,
        ContentPurpose::Time => Wire::Time,
        ContentPurpose::Datetime => Wire::Datetime,
        ContentPurpose::Terminal => Wire::Terminal,
    }
}

/// What the Wayland platform keeps of the input method.
#[derive(Debug, Default)]
pub(super) struct TextInput {
    pub(super) manager: Option<zwp_text_input_manager_v3::ZwpTextInputManagerV3>,
    object: Option<zwp_text_input_v3::ZwpTextInputV3>,
    session: Session,
}

impl TextInput {
    /// Makes the seat's text input, once the window server offered both.
    pub(super) fn open(&mut self, seat: Option<&wl_seat::WlSeat>, queue: &QueueHandle<Told>) {
        let (Some(manager), Some(seat)) = (&self.manager, seat) else { return };
        if self.object.is_none() {
            self.object = Some(manager.get_text_input(seat, queue, ()));
        }
    }

    /// Tells the input method of the field of `window`, if there is one.
    pub(super) fn set(&mut self, window: WindowId, state: Option<&TextInputState>) {
        let requests = self.session.want(window, state);
        if let Some(object) = &self.object {
            send(object, requests);
        }
    }

    /// The window is closed.
    pub(super) fn forget(&mut self, window: WindowId) {
        self.session.forget(window);
    }
}

impl Told {
    /// Hands the field of `window` that has the focus, or none, to the
    /// input method.
    pub(super) fn set_text_input(
        &mut self,
        window: WindowId,
        state: Option<&TextInputState>,
    ) -> Result<(), PlatformError> {
        let around = self.windows.get(&window).ok_or(PlatformError::NoWindow(window))?.around;
        // The window server knows the caret by its place on the surface.
        let state = state.map(|state| {
            let mut state = state.clone();
            state.caret.x = state.caret.x.saturating_add(around.left);
            state.caret.y = state.caret.y.saturating_add(around.top);
            state
        });
        self.text_input.set(window, state.as_ref());
        Ok(())
    }
}

/// Sends `requests` of the session on `object`.
fn send(object: &zwp_text_input_v3::ZwpTextInputV3, requests: Vec<Request>) {
    for request in requests {
        match request {
            Request::Enable => object.enable(),
            Request::Disable => object.disable(),
            Request::Surrounding { text, cursor, anchor } => {
                object.set_surrounding_text(text, cursor, anchor);
            }
            Request::Cause(cause) => object.set_text_change_cause(cause),
            Request::ContentType { hint, purpose } => object.set_content_type(hint, purpose),
            Request::Rectangle { x, y, width, height } => {
                object.set_cursor_rectangle(x, y, width, height);
            }
            Request::Commit => object.commit(),
        }
    }
}

impl Dispatch<zwp_text_input_manager_v3::ZwpTextInputManagerV3, ()> for Told {
    fn event(
        _told: &mut Told,
        _manager: &zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        _event: zwp_text_input_manager_v3::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // The manager has no events.
    }
}

impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for Told {
    fn event(
        told: &mut Told,
        input: &zwp_text_input_v3::ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let session = &mut told.text_input.session;
        match event {
            zwp_text_input_v3::Event::Enter { surface } => {
                if let Some(window) = surface.data::<WindowId>().copied() {
                    send(input, session.enter(window));
                }
            }
            zwp_text_input_v3::Event::Leave { .. } => {
                told.events.extend(session.leave());
            }
            zwp_text_input_v3::Event::PreeditString { text, cursor_begin, cursor_end } => {
                session.preedit(text, cursor_begin, cursor_end);
            }
            zwp_text_input_v3::Event::CommitString { text } => session.commit_text(text),
            zwp_text_input_v3::Event::DeleteSurroundingText { before_length, after_length } => {
                session.delete(before_length, after_length);
            }
            zwp_text_input_v3::Event::Done { serial } => {
                let done = session.done(serial);
                told.events.extend(done.events);
                send(input, done.requests);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use zwp_text_input_v3::ChangeCause;

    use super::*;
    use crate::{Rect, SURROUNDING_MOST};

    const WINDOW: WindowId = WindowId(1);
    const OTHER: WindowId = WindowId(2);

    fn state(text: &str) -> TextInputState {
        let end = text.len();
        TextInputState { surrounding: text.into(), cursor: end..end, ..TextInputState::default() }
    }

    /// A session that has the text-input focus on `WINDOW`.
    fn entered() -> Session {
        let mut session = Session::default();
        assert!(session.enter(WINDOW).is_empty());
        session
    }

    /// A session with the field of `WINDOW` in focus and enabled, which has
    /// sent one commit.
    fn enabled(text: &str) -> Session {
        let mut session = entered();
        session.want(WINDOW, Some(&state(text)));
        assert_eq!(session.commits, 1);
        session
    }

    fn surrounding(text: &str) -> Request {
        let end = i32::try_from(text.len()).unwrap();
        Request::Surrounding { text: text.into(), cursor: end, anchor: end }
    }

    fn told(window: WindowId, events: impl IntoIterator<Item = TextInputEvent>) -> Vec<Event> {
        events.into_iter().map(|event| Event::TextInput { window, event }).collect()
    }

    fn compose(text: &str) -> TextInputEvent {
        TextInputEvent::Compose { text: text.into(), cursor: None }
    }

    #[test]
    fn a_field_in_focus_enables_text_input_with_all_its_state_and_a_commit() {
        let mut session = entered();
        let field = TextInputState {
            surrounding: "hello".into(),
            cursor: 1..3,
            purpose: ContentPurpose::Email,
            hints: ContentHints { spellcheck: true, ..ContentHints::default() },
            caret: Rect { x: 10, y: 20, width: 2, height: 16 },
        };
        assert_eq!(
            session.want(WINDOW, Some(&field)),
            [
                Request::Enable,
                Request::Surrounding { text: "hello".into(), cursor: 3, anchor: 1 },
                Request::ContentType {
                    hint: zwp_text_input_v3::ContentHint::Spellcheck,
                    purpose: zwp_text_input_v3::ContentPurpose::Email,
                },
                Request::Rectangle { x: 10, y: 20, width: 2, height: 16 },
                Request::Commit,
            ]
        );
    }

    #[test]
    fn nothing_is_sent_before_the_window_has_the_text_input_focus() {
        let mut session = Session::default();
        assert!(session.want(WINDOW, Some(&state("a"))).is_empty());
        let on_enter = session.enter(WINDOW);
        assert_eq!(on_enter.first(), Some(&Request::Enable));
        assert_eq!(on_enter.last(), Some(&Request::Commit));
    }

    #[test]
    fn the_field_of_another_window_is_not_sent() {
        let mut session = entered();
        assert!(session.want(OTHER, Some(&state("a"))).is_empty());
        assert_eq!(session.commits, 0);
    }

    #[test]
    fn a_state_that_did_not_change_is_not_sent_again() {
        let mut session = enabled("a");
        assert!(session.want(WINDOW, Some(&state("a"))).is_empty());
        assert_eq!(session.commits, 1);
    }

    #[test]
    fn only_what_changed_is_sent_with_a_commit() {
        let mut session = enabled("a");
        let moved =
            TextInputState { caret: Rect { x: 4, y: 0, width: 1, height: 9 }, ..state("a") };
        assert_eq!(
            session.want(WINDOW, Some(&moved)),
            [Request::Rectangle { x: 4, y: 0, width: 1, height: 9 }, Request::Commit]
        );
        let password = TextInputState { purpose: ContentPurpose::Password, ..moved };
        assert_eq!(
            session.want(WINDOW, Some(&password)),
            [
                Request::ContentType {
                    hint: zwp_text_input_v3::ContentHint::None,
                    purpose: zwp_text_input_v3::ContentPurpose::Password,
                },
                Request::Commit
            ]
        );
        assert_eq!(session.commits, 3);
    }

    #[test]
    fn text_that_changed_for_another_reason_than_the_input_method_says_so() {
        let mut session = enabled("a");
        assert_eq!(
            session.want(WINDOW, Some(&state("ab"))),
            [Request::Cause(ChangeCause::Other), surrounding("ab"), Request::Commit]
        );
    }

    #[test]
    fn the_text_the_input_method_changed_says_nothing_of_its_cause() {
        let mut session = enabled("a");
        session.commit_text(Some("b".into()));
        let done = session.done(1);
        assert_eq!(done.events, told(WINDOW, [TextInputEvent::Commit("b".into())]));
        assert_eq!(session.want(WINDOW, Some(&state("ab"))), [surrounding("ab"), Request::Commit]);
        // The answer is spent: the next change is somebody else's.
        assert_eq!(
            session.want(WINDOW, Some(&state("abc"))),
            [Request::Cause(ChangeCause::Other), surrounding("abc"), Request::Commit]
        );
    }

    #[test]
    fn a_change_after_a_composition_alone_is_said_to_be_another_s() {
        let mut session = enabled("a");
        session.preedit(Some("b".into()), -1, -1);
        assert_eq!(session.done(1).events, told(WINDOW, [compose("b")]));
        // The composition is not in the text: a click that moves the caret
        // is the person's.
        let moved = TextInputState { cursor: 0..0, ..state("a") };
        assert_eq!(
            session.want(WINDOW, Some(&moved)),
            [
                Request::Cause(ChangeCause::Other),
                Request::Surrounding { text: "a".into(), cursor: 0, anchor: 0 },
                Request::Commit
            ]
        );
    }

    #[test]
    fn the_answer_to_a_deletion_is_the_first_state_sent_after_it_and_no_later_one() {
        let mut session = enabled("ab");
        session.delete(1, 0);
        session.done(1);
        // The answer moves the caret rectangle alone, and spends the cause.
        let moved =
            TextInputState { caret: Rect { x: 4, y: 0, width: 1, height: 10 }, ..state("ab") };
        assert_eq!(
            session.want(WINDOW, Some(&moved)).first(),
            Some(&Request::Rectangle { x: 4, y: 0, width: 1, height: 10 })
        );
        assert_eq!(
            session.want(WINDOW, Some(&TextInputState { caret: moved.caret, ..state("a") })),
            [Request::Cause(ChangeCause::Other), surrounding("a"), Request::Commit]
        );
    }

    #[test]
    fn a_secret_field_s_text_is_never_sent_whatever_the_app_put_in_it() {
        let mut session = entered();
        for hints in [
            ContentHints { hidden_text: true, ..ContentHints::default() },
            ContentHints { sensitive_data: true, ..ContentHints::default() },
        ] {
            let field = TextInputState { hints, ..state("hunter2") };
            let requests = session.want(WINDOW, Some(&field));
            assert!(
                !requests.iter().any(|request| matches!(
                    request,
                    Request::Surrounding { .. } | Request::Cause(_)
                )),
                "{requests:?}"
            );
            assert!(session.want(WINDOW, Some(&state("x"))).contains(&surrounding("x")));
        }
    }

    #[test]
    fn no_field_in_focus_disables_text_input_once() {
        let mut session = enabled("a");
        assert_eq!(session.want(WINDOW, None), [Request::Disable, Request::Commit]);
        assert!(session.want(WINDOW, None).is_empty());
        assert_eq!(session.commits, 2);
    }

    #[test]
    fn a_field_after_a_disable_is_sent_whole_with_an_enable() {
        let mut session = enabled("a");
        session.want(WINDOW, None);
        let again = session.want(WINDOW, Some(&state("a")));
        assert_eq!(again.first(), Some(&Request::Enable));
        assert_eq!(again.len(), 5);
        assert_eq!(session.commits, 3);
    }

    #[test]
    fn leaving_the_window_forgets_what_the_compositor_held() {
        let mut session = enabled("a");
        assert_eq!(session.leave(), None);
        assert!(session.want(WINDOW, Some(&state("b"))).is_empty());
        let on_enter = session.enter(WINDOW);
        assert_eq!(on_enter.first(), Some(&Request::Enable));
        assert!(on_enter.contains(&surrounding("b")));
    }

    #[test]
    fn a_window_that_closes_has_nothing_more_to_say() {
        let mut session = enabled("a");
        session.forget(WINDOW);
        assert!(session.want(WINDOW, None).is_empty());
        assert_eq!(session.done(1), Done::default());
        assert!(session.enter(WINDOW).is_empty());
    }

    #[test]
    fn a_done_is_told_as_a_deletion_then_a_commit_then_a_composition() {
        let mut session = enabled("ab");
        session.preedit(Some("kan".into()), 0, 3);
        session.commit_text(Some("a".into()));
        session.delete(1, 2);
        let cursor = Some(0..3);
        assert_eq!(
            session.done(1).events,
            told(
                WINDOW,
                [
                    TextInputEvent::DeleteAround { before: 1, after: 2 },
                    TextInputEvent::Commit("a".into()),
                    TextInputEvent::Compose { text: "kan".into(), cursor },
                ]
            )
        );
    }

    #[test]
    fn what_the_input_method_asked_is_told_once() {
        let mut session = enabled("a");
        session.commit_text(Some("b".into()));
        assert_eq!(session.done(1).events, told(WINDOW, [TextInputEvent::Commit("b".into())]));
        assert_eq!(session.done(1).events, []);
    }

    #[test]
    fn an_empty_commit_or_composition_asks_nothing() {
        let mut session = enabled("a");
        session.preedit(Some(String::new()), 0, 0);
        session.commit_text(Some(String::new()));
        session.delete(0, 0);
        assert_eq!(session.done(1).events, []);
        session.preedit(None, -1, -1);
        session.commit_text(None);
        assert_eq!(session.done(1).events, []);
    }

    #[test]
    fn a_composition_the_next_done_leaves_out_is_ended() {
        let mut session = enabled("a");
        session.preedit(Some("ka".into()), 2, 2);
        session.done(1);
        assert_eq!(session.done(1).events, told(WINDOW, [compose("")]));
        assert_eq!(session.done(1).events, []);
    }

    #[test]
    fn a_commit_or_a_new_composition_replaces_the_one_shown_without_ending_it_first() {
        let mut session = enabled("a");
        session.preedit(Some("ka".into()), -1, -1);
        session.done(1);
        session.preedit(Some("kan".into()), -1, -1);
        assert_eq!(session.done(1).events, told(WINDOW, [compose("kan")]));
        session.commit_text(Some("寒".into()));
        assert_eq!(session.done(1).events, told(WINDOW, [TextInputEvent::Commit("寒".into())]));
        assert_eq!(session.done(1).events, []);
    }

    #[test]
    fn a_deletion_ends_the_composition_shown_before_it() {
        let mut session = enabled("a");
        session.preedit(Some("ka".into()), -1, -1);
        session.done(1);
        session.delete(1, 0);
        session.preedit(Some("k".into()), -1, -1);
        assert_eq!(
            session.done(1).events,
            told(
                WINDOW,
                [compose(""), TextInputEvent::DeleteAround { before: 1, after: 0 }, compose("k")]
            )
        );
    }

    #[test]
    fn leaving_the_window_ends_the_composition_shown() {
        let mut session = enabled("a");
        assert_eq!(session.leave(), None);
        let mut session = enabled("a");
        session.preedit(Some("ka".into()), -1, -1);
        session.done(1);
        assert_eq!(session.leave(), told(WINDOW, [compose("")]).pop());
        assert_eq!(session.leave(), None);
    }

    #[test]
    fn what_the_input_method_asked_before_the_enter_or_after_the_disable_is_dropped() {
        let mut session = entered();
        session.commit_text(Some("late".into()));
        assert_eq!(session.done(0), Done::default());
        let mut session = enabled("a");
        session.want(WINDOW, None);
        session.commit_text(Some("late".into()));
        assert_eq!(session.done(2), Done::default());
        // What was dropped is not told with the next done.
        session.want(WINDOW, Some(&state("a")));
        assert_eq!(session.done(3).events, []);
    }

    #[test]
    fn a_done_that_counts_every_commit_asks_the_app_and_sends_nothing() {
        let mut session = enabled("a");
        session.want(WINDOW, Some(&TextInputState { purpose: ContentPurpose::Url, ..state("a") }));
        session.commit_text(Some("b".into()));
        let done = session.done(2);
        assert_eq!(done.events, told(WINDOW, [TextInputEvent::Commit("b".into())]));
        assert_eq!(done.requests, []);
    }

    #[test]
    fn a_done_that_missed_a_commit_is_told_but_the_state_waits_for_one_that_counts_all() {
        let mut session = enabled("a");
        session.want(WINDOW, Some(&state("ab")));
        assert_eq!(session.commits, 2);
        session.commit_text(Some("x".into()));
        let late = session.done(1);
        assert_eq!(late.events, told(WINDOW, [TextInputEvent::Commit("x".into())]));
        assert_eq!(late.requests, []);
        // What the app says meanwhile is held.
        assert!(session.want(WINDOW, Some(&state("abx"))).is_empty());
        assert_eq!(session.commits, 2);
        // The `done` that counts both commits has the state sent again,
        // the app's latest, all of it. The change is the input method's
        // own, as the late `done` told.
        let counted = session.done(2);
        assert_eq!(counted.events, []);
        assert_eq!(
            counted.requests,
            [
                surrounding("abx"),
                Request::ContentType {
                    hint: zwp_text_input_v3::ContentHint::None,
                    purpose: zwp_text_input_v3::ContentPurpose::Normal,
                },
                Request::Rectangle { x: 0, y: 0, width: 0, height: 0 },
                Request::Commit,
            ]
        );
        assert_eq!(session.commits, 3);
        // And only once.
        assert_eq!(session.done(3).requests, []);
    }

    #[test]
    fn the_state_sent_again_says_the_text_changed_for_another_reason_when_the_app_changed_it() {
        let mut session = enabled("a");
        session.want(WINDOW, Some(&state("ab")));
        session.done(1);
        session.want(WINDOW, Some(&state("abc")));
        let requests = session.done(2).requests;
        assert_eq!(
            requests,
            [
                Request::Cause(ChangeCause::Other),
                surrounding("abc"),
                Request::ContentType {
                    hint: zwp_text_input_v3::ContentHint::None,
                    purpose: zwp_text_input_v3::ContentPurpose::Normal,
                },
                Request::Rectangle { x: 0, y: 0, width: 0, height: 0 },
                Request::Commit,
            ]
        );
    }

    #[test]
    fn a_field_that_loses_the_focus_while_the_state_waits_is_disabled_at_once() {
        let mut session = enabled("a");
        session.want(WINDOW, Some(&state("ab")));
        session.done(1);
        assert_eq!(session.want(WINDOW, None), [Request::Disable, Request::Commit]);
        assert_eq!(session.done(3), Done::default());
    }

    #[test]
    fn the_count_of_commits_wraps_as_the_serial_does() {
        let mut session = enabled("a");
        session.commits = u32::MAX;
        session.want(WINDOW, Some(&state("ab")));
        assert_eq!(session.commits, 0);
        assert_eq!(session.done(0).requests, []);
        assert!(!session.behind);
    }

    #[test]
    fn the_caret_of_a_composition_is_in_its_text_or_hidden() {
        assert_eq!(preedit_cursor("kana", 1, 3), Some(1..3));
        assert_eq!(preedit_cursor("kana", 2, 2), Some(2..2));
        assert_eq!(preedit_cursor("kana", 3, 1), Some(1..3));
        assert_eq!(preedit_cursor("kana", -1, -1), None);
        assert_eq!(preedit_cursor("kana", 0, -1), None);
        assert_eq!(preedit_cursor("kana", 2, 90), Some(2..4));
        // The second byte of "é" is inside the character.
        assert_eq!(preedit_cursor("é", 1, 2), Some(0..2));
    }

    #[test]
    fn surrounding_text_that_fits_is_sent_whole_with_the_selection_in_it() {
        let field = TextInputState { cursor: 1..5, ..state("héllo wörld") };
        assert_eq!(
            surrounding_request(&field),
            Request::Surrounding { text: "héllo wörld".into(), cursor: 5, anchor: 1 }
        );
    }

    #[test]
    fn surrounding_text_beyond_the_limit_is_cut_around_the_caret_between_characters() {
        let text = "é".repeat(5000);
        let caret = 6000;
        let field = TextInputState { cursor: caret..caret, ..state(&text) };
        let Request::Surrounding { text: sent, cursor, anchor } = surrounding_request(&field)
        else {
            panic!("a surrounding text request");
        };
        assert!(sent.len() <= SURROUNDING_MOST, "{} bytes", sent.len());
        assert!(sent.len() >= SURROUNDING_MOST - 1);
        assert_eq!(cursor, anchor);
        let cursor = usize::try_from(cursor).unwrap();
        assert_eq!(&sent[cursor..cursor + 2], "é");
        assert_eq!(sent.len() - cursor, 2000);
        assert_eq!(cursor, 2000);
    }

    #[test]
    fn surrounding_text_cut_at_the_start_or_the_end_keeps_the_caret_where_it_was() {
        let text = "a".repeat(9000);
        let at_start = TextInputState { cursor: 10..10, ..state(&text) };
        let Request::Surrounding { text: sent, cursor, .. } = surrounding_request(&at_start) else {
            panic!("a surrounding text request");
        };
        assert_eq!((sent.len(), cursor), (SURROUNDING_MOST, 10));
        let at_end = TextInputState { cursor: 8990..8990, ..state(&text) };
        let Request::Surrounding { text: sent, cursor, .. } = surrounding_request(&at_end) else {
            panic!("a surrounding text request");
        };
        assert_eq!((sent.len(), cursor), (SURROUNDING_MOST, 3990));
    }

    #[test]
    fn a_selection_wider_than_the_limit_is_held_inside_what_is_sent() {
        let text = "a".repeat(9000);
        let field = TextInputState { cursor: 100..8000, ..state(&text) };
        let Request::Surrounding { text: sent, cursor, anchor } = surrounding_request(&field)
        else {
            panic!("a surrounding text request");
        };
        let length = i32::try_from(sent.len()).unwrap();
        assert!((0..=length).contains(&cursor) && (0..=length).contains(&anchor));
    }

    #[test]
    fn a_zero_byte_in_the_text_is_sent_as_a_space_that_keeps_every_offset() {
        let field = TextInputState { cursor: 1..1, ..state("a\0b") };
        assert_eq!(
            surrounding_request(&field),
            Request::Surrounding { text: "a b".into(), cursor: 1, anchor: 1 }
        );
    }

    #[test]
    fn a_selection_beyond_the_text_or_inside_a_character_is_brought_to_the_text() {
        let field = TextInputState { cursor: 1..99, ..state("é") };
        assert_eq!(
            surrounding_request(&field),
            Request::Surrounding { text: "é".into(), cursor: 2, anchor: 0 }
        );
    }

    #[test]
    fn a_selection_made_leftward_is_sent_with_its_caret_before_its_anchor() {
        let field = TextInputState { cursor: Range { start: 5, end: 1 }, ..state("héllo wörld") };
        assert_eq!(
            surrounding_request(&field),
            Request::Surrounding { text: "héllo wörld".into(), cursor: 1, anchor: 5 }
        );
        // A long one is cut around its caret, which stays in what is sent.
        let text = "a".repeat(9000);
        let field = TextInputState { cursor: Range { start: 8000, end: 100 }, ..state(&text) };
        assert_eq!(
            surrounding_request(&field),
            Request::Surrounding {
                text: "a".repeat(SURROUNDING_MOST),
                cursor: 100,
                anchor: signed(SURROUNDING_MOST)
            }
        );
    }

    #[test]
    fn every_hint_and_purpose_is_the_protocols() {
        use zwp_text_input_v3::ContentHint as Hint;
        assert_eq!(hint_of(ContentHints::default()), Hint::None);
        let all = ContentHints {
            completion: true,
            spellcheck: true,
            auto_capitalization: true,
            lowercase: true,
            uppercase: true,
            titlecase: true,
            hidden_text: true,
            sensitive_data: true,
            latin: true,
            multiline: true,
        };
        assert_eq!(hint_of(all).bits(), 0x3ff);
        let one = ContentHints { sensitive_data: true, multiline: true, ..ContentHints::default() };
        assert_eq!(hint_of(one), Hint::SensitiveData | Hint::Multiline);
        let purposes = [
            ContentPurpose::Normal,
            ContentPurpose::Alpha,
            ContentPurpose::Digits,
            ContentPurpose::Number,
            ContentPurpose::Phone,
            ContentPurpose::Url,
            ContentPurpose::Email,
            ContentPurpose::Name,
            ContentPurpose::Password,
            ContentPurpose::Pin,
            ContentPurpose::Date,
            ContentPurpose::Time,
            ContentPurpose::Datetime,
            ContentPurpose::Terminal,
        ];
        for (value, purpose) in (0..).zip(purposes) {
            assert_eq!(u32::from(purpose_of(purpose)), value, "{purpose:?}");
        }
    }
}
