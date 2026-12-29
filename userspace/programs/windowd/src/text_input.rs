// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text input (`zwp_text_input_v3`, ADR 1034): a program says which of
//! its fields takes text, and what is around the cursor, and an input
//! method sends the text the person composes.
//!
//! windowd is the input method's side of the protocol: no program of
//! the person's is one. Text goes to the program whose window has the
//! keyboard and to no other: a text input is entered when its program
//! gets the keyboard and left when it loses it ([`TextInput::focus_changed`]),
//! and what a program asks of a text input while it has no window with
//! the keyboard is dropped as it comes, as the protocol has a compositor
//! ignore requests from a leave to the next enter. A text input is
//! enabled only by a commit that came while its program had the
//! keyboard, and it is disabled again, with all it held, when the
//! program loses the keyboard. One text input of a program is enabled at
//! a time: an enable while another is, the protocol has ignored.
//!
//! What windowd keeps of a text input is the object's own
//! ([`Kept`]), so a request reaches it without a search, and a program
//! with many text inputs slows no other program's. Each program's
//! objects are listed apart, for the enter and the leave.
//!
//! What windowd sends an input method's way ([`TextInput::preedit`],
//! [`TextInput::commit_text`], [`TextInput::delete_around`]) reaches
//! the text input the focused program enabled and carries the serial
//! of that text input's last commit, so a program that has committed
//! since ignores it. The test input (`dukovo_test_input_v1`, ADR 1039)
//! calls them in a test image, and reads [`TextInput::focused`] to say
//! what the program holds. The on-screen keyboard and the input methods
//! (Phases 27 and 43) are the other callers, which is why a window
//! server of a release image builds them without a caller.
//!
//! The text around the cursor is kept only in a test image, for the
//! test input to tell, and never of a field whose hints say its text is
//! hidden or sensitive: a release windowd has no reader of it.
//!
//! Where the cursor is on the window ([`TextInput::caret`]) is what the
//! desktop's list of copies opens beside (ADR 1206).
//!
//! Left out: the cause of a change of text, which only a prediction of
//! the next word needs.
//!
//! When a field does not take text, look at `text_input_state` in a
//! test image, and at the program's own enable and commit.

#![cfg_attr(
    not(feature = "test-input"),
    allow(dead_code, reason = "the callers are the test input, and Phases 27 and 43")
)]

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::{
    self, ZwpTextInputManagerV3,
};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{
    self, ContentHint, ContentPurpose, ZwpTextInputV3,
};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Logical, Rectangle};

use crate::shell::Shell;

/// The most bytes of text around the cursor a program may send, as
/// `zwp_text_input_v3.set_surrounding_text` has it. A longer text is
/// dropped.
pub const SURROUNDING_MOST: usize = 4000;

/// What a program told of the field its text input is enabled for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    /// The content purpose, as `zwp_text_input_v3` numbers it.
    pub purpose: u32,
    /// The content hints, as the bits they are.
    pub hints: u32,
    /// The text around the cursor, which the test input tells: empty for
    /// a field whose hints say its text is hidden or sensitive.
    #[cfg(feature = "test-input")]
    pub surrounding: String,
    /// The cursor's place in the text around it, in bytes: 0 for a field
    /// whose text is hidden or sensitive.
    pub cursor: i32,
    /// The cursor's place on the window's own surface, with a height, once
    /// the program told it.
    pub caret: Option<Rectangle<i32, Logical>>,
}

impl Field {
    /// Whether the hints say that the field's text is hidden, as a
    /// password's, or sensitive, as a one-time code's.
    fn is_secret(&self) -> bool {
        let secret = ContentHint::HiddenText | ContentHint::SensitiveData;
        self.hints & secret.bits() != 0
    }

    /// Whether what is typed into it is nobody else's to see: a password, a
    /// PIN or what the hints call hidden or sensitive.
    pub fn is_for_secrets(&self) -> bool {
        let secret = [ContentPurpose::Password, ContentPurpose::Pin];
        self.is_secret() || secret.iter().any(|purpose| self.purpose == u32::from(*purpose))
    }

    /// Takes in the text around the cursor, `text`, with the cursor at
    /// byte `cursor` of it, keeping the text only where a reader of it
    /// may: in a test image, of a field that is not secret.
    fn take_text(&mut self, text: String, cursor: i32) {
        self.cursor = cursor;
        #[cfg(feature = "test-input")]
        {
            self.surrounding = text;
        }
        #[cfg(not(feature = "test-input"))]
        drop(text);
    }

    /// Forgets what the field's text was, if it is secret.
    fn forget_secret(&mut self) {
        if self.is_secret() {
            self.take_text(String::new(), 0);
        }
    }
}

/// What a program asked of a text input since its last commit.
#[derive(Debug, Default)]
struct Pending {
    enable: Option<bool>,
    surrounding: Option<(String, i32)>,
    /// The hints, then the purpose.
    content: Option<(u32, u32)>,
    caret: Option<Rectangle<i32, Logical>>,
}

/// What windowd keeps of one text input object, as the object's own.
#[derive(Debug, Default)]
pub struct Kept(Mutex<Instance>);

impl Kept {
    fn locked(&self) -> MutexGuard<'_, Instance> {
        // Each change is a few assignments that leave it whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What windowd keeps of one text input.
#[derive(Debug, Default)]
struct Instance {
    /// How many commits the program made. An event of windowd's carries
    /// it, and a program that committed again ignores the event.
    serial: u32,
    pending: Pending,
    /// What the program last committed while it had the keyboard, if it
    /// enabled the text input.
    field: Option<Field>,
}

impl Instance {
    /// Takes in what the program committed. An enable is taken only if
    /// `may_enable`: no other text input of the program is enabled.
    fn commit(&mut self, may_enable: bool) {
        let pending = std::mem::take(&mut self.pending);
        match pending.enable {
            // A text input that is enabled starts from the defaults, as
            // the first time.
            Some(true) if may_enable => self.field = Some(Field::default()),
            Some(false) => self.field = None,
            _ => {}
        }
        let Some(field) = &mut self.field else { return };
        if let Some((hints, purpose)) = pending.content {
            (field.hints, field.purpose) = (hints, purpose);
        }
        if let Some(caret) = pending.caret {
            field.caret = (caret.size.h > 0 && caret.size.w >= 0).then_some(caret);
        }
        if let Some((text, cursor)) = pending.surrounding {
            field.take_text(text, cursor);
        }
        field.forget_secret();
    }

    /// The text input starts over, as after a leave or an enter: it is
    /// disabled, and what was asked of it is dropped.
    fn reset(&mut self) {
        self.pending = Pending::default();
        self.field = None;
    }
}

/// What windowd keeps of `object`.
fn kept(object: &ZwpTextInputV3) -> Option<&Kept> {
    object.data::<Kept>()
}

/// Whether the text input `object` and the surface are of one program.
fn of_one_program(object: &ZwpTextInputV3, surface: &WlSurface) -> bool {
    object.client().is_some_and(|client| surface.client().is_some_and(|its| its == client))
}

/// The text inputs of the programs, and the window that has the
/// keyboard.
#[derive(Debug)]
pub struct TextInput {
    /// Each program's text input objects.
    programs: HashMap<ClientId, Vec<ZwpTextInputV3>>,
    /// The surface that has the keyboard, which the text inputs of its
    /// program were entered for.
    focus: Option<WlSurface>,
    /// The text input that the program with the keyboard enabled: the
    /// only one that text goes to.
    enabled: Option<ZwpTextInputV3>,
    /// Whether what [`TextInput::focused`] gives may have changed.
    changed: bool,
    /// Kept for as long as programs may ask for text input.
    _offered: GlobalId,
}

impl TextInput {
    /// No text input is made yet. The global is offered on `display`
    /// for as long as it lives.
    pub fn offer(display: &DisplayHandle) -> TextInput {
        let offered = display.create_global::<Shell, ZwpTextInputManagerV3, ()>(1, ());
        TextInput {
            programs: HashMap::new(),
            focus: None,
            enabled: None,
            changed: false,
            _offered: offered,
        }
    }

    /// The text input objects of the program of `surface`.
    fn of_program(&self, surface: &WlSurface) -> &[ZwpTextInputV3] {
        let objects = surface.client().and_then(|client| self.programs.get(&client.id()));
        objects.map_or(&[], Vec::as_slice)
    }

    /// The keyboard is with `surface` now, or with none. The text inputs
    /// of the program that had it are left, and those of the program
    /// that has it are entered; each starts disabled, with nothing asked
    /// of it, and the program enables it again for the field the person
    /// is in.
    pub fn focus_changed(&mut self, surface: Option<&WlSurface>) {
        if self.focus.as_ref() == surface {
            return;
        }
        self.enabled = None;
        if let Some(left) = self.focus.take() {
            for object in self.of_program(&left) {
                if let Some(kept) = kept(object) {
                    kept.locked().reset();
                }
                if left.is_alive() {
                    object.leave(&left);
                }
            }
        }
        if let Some(entered) = surface.filter(|surface| surface.is_alive()) {
            for object in self.of_program(entered) {
                if let Some(kept) = kept(object) {
                    kept.locked().reset();
                }
                object.enter(entered);
            }
        }
        self.focus = surface.cloned();
        self.changed = true;
    }

    /// Whether the keyboard is with a window of `program`'s.
    fn has_focus(&self, program: &Client) -> bool {
        let focus = self.focus.as_ref().filter(|focus| focus.is_alive());
        focus.and_then(Resource::client).is_some_and(|its| its == *program)
    }

    /// The text input the program with the keyboard enabled, and what
    /// windowd keeps of it.
    fn enabled(&self) -> Option<(&ZwpTextInputV3, &Kept)> {
        let object = self.enabled.as_ref()?;
        Some((object, kept(object)?))
    }

    /// What the program with the keyboard last committed of the text
    /// input it enabled, or none if it enabled none.
    pub fn focused(&self) -> Option<Field> {
        self.enabled().and_then(|(_, kept)| kept.locked().field.clone())
    }

    /// Whether what the person types is nobody else's to see, or may be:
    /// windowd cannot tell where the program with the keyboard says nothing
    /// of its field.
    pub fn takes_secrets(&self) -> bool {
        self.focused().is_none_or(|field| field.is_for_secrets())
    }

    /// The surface with the keyboard, and where on it the text cursor is,
    /// if its program says so.
    pub fn caret(&self) -> Option<(&WlSurface, Rectangle<i32, Logical>)> {
        self.focus.as_ref().zip(self.focused()?.caret)
    }

    /// Whether [`TextInput::focused`] may have changed since this was
    /// last called.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Shows `text` in the focused field as text being composed, with
    /// the cursor from byte `begin` to byte `end` of it, or both -1 for
    /// none.
    pub fn preedit(&self, text: &str, begin: i32, end: i32) {
        if let Some((object, kept)) = self.enabled() {
            object.preedit_string(Some(text.to_owned()), begin, end);
            object.done(kept.locked().serial);
        }
    }

    /// Has the focused field take in `text`, in place of the text being
    /// composed.
    pub fn commit_text(&self, text: &str) {
        if let Some((object, kept)) = self.enabled() {
            object.commit_string(Some(text.to_owned()));
            object.done(kept.locked().serial);
        }
    }

    /// Has the focused field delete `before` bytes before the cursor
    /// and `after` bytes after it.
    pub fn delete_around(&self, before: u32, after: u32) {
        if let Some((object, kept)) = self.enabled() {
            object.delete_surrounding_text(before, after);
            object.done(kept.locked().serial);
        }
    }

    /// The program, which has the keyboard, committed the text input
    /// `object`.
    fn committed(&mut self, object: &ZwpTextInputV3, kept: &Kept) {
        let others_enabled = self.enabled.as_ref().is_some_and(|enabled| enabled != object);
        let mut instance = kept.locked();
        instance.commit(!others_enabled);
        let enabled = instance.field.is_some();
        drop(instance);
        if enabled && !others_enabled {
            self.enabled = Some(object.clone());
        } else if !enabled && self.enabled.as_ref() == Some(object) {
            self.enabled = None;
        }
        self.changed = true;
    }

    /// A program made the text input `object`, which is entered at once
    /// if the program has the keyboard.
    fn made(&mut self, object: ZwpTextInputV3) {
        let Some(program) = object.client() else { return };
        let entered = self.focus.as_ref().filter(|focus| focus.is_alive());
        if let Some(focus) = entered.filter(|focus| of_one_program(&object, focus)) {
            object.enter(focus);
        }
        self.programs.entry(program.id()).or_default().push(object);
    }

    /// The text input `object` of `program` is gone, with its program
    /// or before it.
    fn gone(&mut self, program: &ClientId, object: &ZwpTextInputV3) {
        if let Some(objects) = self.programs.get_mut(program) {
            objects.retain(|kept| kept != object);
            if objects.is_empty() {
                self.programs.remove(program);
            }
        }
        if self.enabled.as_ref() == Some(object) {
            self.enabled = None;
        }
        self.changed = true;
    }
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for Shell {
    fn bind(
        _shell: &mut Shell,
        _display: &DisplayHandle,
        _client: &Client,
        manager: New<ZwpTextInputManagerV3>,
        (): &(),
        init: &mut DataInit<'_, Shell>,
    ) {
        init.init(manager, ());
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for Shell {
    fn request(
        shell: &mut Shell,
        _client: &Client,
        _manager: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        (): &(),
        _display: &DisplayHandle,
        init: &mut DataInit<'_, Shell>,
    ) {
        // There is one seat. `destroy` leaves the text inputs the
        // manager made, as the protocol says.
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, seat: _ } = request {
            shell.text_input.made(init.init(id, Kept::default()));
        }
    }
}

impl Dispatch<ZwpTextInputV3, Kept> for Shell {
    fn request(
        shell: &mut Shell,
        client: &Client,
        object: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        kept: &Kept,
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        use zwp_text_input_v3::Request;
        let text_input = &mut shell.text_input;
        if matches!(request, Request::Commit) {
            // Every commit counts for the serial of `done`, as the
            // protocol has it, the dropped ones too.
            let mut instance = kept.locked();
            instance.serial = instance.serial.wrapping_add(1);
            drop(instance);
            if text_input.has_focus(client) {
                text_input.committed(object, kept);
            }
            return;
        }
        // A program that has not the keyboard could otherwise enable a
        // text input and be sent what the person types in another
        // window, or have its requests kept without end.
        if !text_input.has_focus(client) {
            return;
        }
        let mut instance = kept.locked();
        let pending = &mut instance.pending;
        match request {
            Request::Enable => pending.enable = Some(true),
            Request::Disable => pending.enable = Some(false),
            // A longer text than the protocol allows is dropped.
            Request::SetSurroundingText { text, cursor, anchor: _ } => {
                if text.len() <= SURROUNDING_MOST {
                    pending.surrounding = Some((text, cursor));
                }
            }
            Request::SetContentType { hint, purpose } => {
                pending.content = Some((u32::from(hint), u32::from(purpose)));
            }
            Request::SetCursorRectangle { x, y, width, height } => {
                pending.caret = Some(Rectangle::new((x, y).into(), (width, height).into()));
            }
            // The cause of a change is left out (the module's
            // documentation); `destroy` is told of in `destroyed`.
            _ => {}
        }
    }

    fn destroyed(shell: &mut Shell, program: ClientId, object: &ZwpTextInputV3, _kept: &Kept) {
        shell.text_input.gone(&program, object);
    }
}

#[cfg(test)]
mod tests {
    use super::{ContentHint, Field, Instance, Rectangle};

    /// A text input enabled for a field of `hints` that holds `text`,
    /// with the cursor at its end.
    fn enabled(hints: ContentHint, text: &str) -> Instance {
        let mut instance = Instance::default();
        instance.pending.enable = Some(true);
        instance.pending.content = Some((hints.bits(), 0));
        let end = i32::try_from(text.len()).unwrap();
        instance.pending.surrounding = Some((text.to_owned(), end));
        instance.commit(true);
        instance
    }

    #[test]
    fn a_hidden_or_sensitive_field_keeps_none_of_its_text() {
        for hints in [ContentHint::HiddenText, ContentHint::SensitiveData] {
            let field = enabled(hints, "hunter2").field.unwrap();
            assert_eq!(field, Field { hints: hints.bits(), ..Field::default() });
        }
    }

    #[test]
    fn a_field_whose_hints_turn_sensitive_forgets_its_text() {
        let mut instance = enabled(ContentHint::empty(), "tea");
        assert_eq!(instance.field.as_ref().map(|field| field.cursor), Some(3));
        instance.pending.content = Some((ContentHint::SensitiveData.bits(), 0));
        instance.commit(true);
        let sensitive = Field { hints: ContentHint::SensitiveData.bits(), ..Field::default() };
        assert_eq!(instance.field, Some(sensitive));
    }

    #[test]
    fn the_cursor_s_place_is_kept_until_the_program_says_that_it_shows_none() {
        let mut instance = enabled(ContentHint::empty(), "tea");
        let caret = |instance: &Instance| instance.field.as_ref().unwrap().caret;
        assert_eq!(caret(&instance), None);
        let place = Rectangle::new((40, 12).into(), (0, 16).into());
        instance.pending.caret = Some(place);
        instance.commit(true);
        instance.commit(true);
        assert_eq!(caret(&instance), Some(place));
        instance.pending.caret = Some(Rectangle::default());
        instance.commit(true);
        assert_eq!(caret(&instance), None);
    }

    #[test]
    fn an_enable_that_is_not_allowed_leaves_the_text_input_disabled() {
        let mut instance = Instance::default();
        instance.pending.enable = Some(true);
        instance.pending.surrounding = Some(("tea".to_owned(), 3));
        instance.commit(false);
        assert_eq!(instance.field, None);
        assert!(instance.pending.surrounding.is_none());
    }
}
