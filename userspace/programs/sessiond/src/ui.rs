// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What sessiond's own screens show, and what the person's keys and
//! clicks do on them (sections 4.2, 4.4, 4.6, 4.7, 4.8 and 4.13 of the
//! design).
//!
//! [`Ui`] keeps the page and its fields, and builds the
//! [`View`] that `session_screens` draws. What a key or a click asks of
//! the rest of sessiond comes back as [`Intent`]s: a sign-in, an unlock,
//! a choice on the secure screen. A password is typed into a
//! [`Secret`] and leaves it only in an intent, as the bytes the request
//! to authd carries and wipes.

use accounts::request::{Choice, DriveLock, Question};
use accounts::screens::{ScreenRefusal, Tile};
use display::screen_link::ago;
use session_screens::Secret;
use session_screens::view::{
    Aid, Battery, Button, ChangePassword, Command, Control, Corners, Entry, Field, FieldText,
    FieldView, Files, GuestState, Line, Mark, NewPassword, Note, Page as PageView, Panel, People,
    Person, PowerCheck, PowerItem, Prompt, Purpose, Secure, TILES_SHOWN, TileView,
    Unfinished as UnfinishedView, View,
};

use window_frame::level::Level;

use crate::by_key::{ByKey, KeyFor};
use crate::drive_key::Way;
use crate::prompts::{Asked, Key, Named, What};
use crate::sessions::Number;
use crate::unfinished::{self, Then};

/// What every page says of a wrong password.
pub const WRONG_PASSWORD: &str = "That password is not right.";

/// The most characters of a command line a prompt shows on its one
/// line, before Show all.
const COMMAND_LINE_MOST: usize = 44;

/// How long the notice of the secure key shows, in nanoseconds.
const NOTICE_FOR: u64 = 3_000_000_000;

/// How long the on-screen level shows, in nanoseconds (section 4.22).
const LEVEL_FOR: u64 = 1_500_000_000;

/// The most characters of a typed name.
const NAME_MOST: usize = 32;

/// A second, in nanoseconds.
const SECOND: u64 = 1_000_000_000;

/// A key the person pressed, as the keyboard's layout reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// A character typed.
    Char(char),
    /// Enter.
    Enter,
    /// Escape.
    Escape,
    /// Tab.
    Tab,
    /// Shift+Tab.
    BackTab,
    /// The arrows.
    Left,
    Right,
    Up,
    Down,
    /// Backspace.
    Backspace,
}

/// What the person asks of the rest of sessiond.
#[derive(Debug, PartialEq, Eq)]
pub enum Intent {
    /// Sign in to the account of this name with this password.
    SignIn {
        /// The account's name.
        name: String,
        /// The password's bytes.
        password: Password,
    },
    /// The new password of a sign-in that authd held back.
    NewPassword {
        /// The account's name.
        name: String,
        /// authd's ticket for the sign-in.
        ticket: Vec<u8>,
        /// The new password's bytes.
        new: Password,
    },
    /// Unlock session `number` with this password.
    Unlock {
        /// The session.
        number: Number,
        /// The password's bytes.
        password: Password,
    },
    /// Ask for more time for session `number`, whose person's hours are
    /// over, with the password they just typed (section 4.15 of the
    /// design).
    AskTime {
        /// The session.
        number: Number,
    },
    /// The person chose a tile: the session it is signed in with, if
    /// any.
    Choose(Option<Number>),
    /// Lock, on the secure screen.
    Lock,
    /// Switch user, on the secure screen.
    Switch,
    /// Sign out, on the secure screen.
    SignOut,
    /// Cancel, on the secure screen: the session is in front again.
    Cancel,
    /// Change the password of the account of this name.
    ChangePassword {
        /// The account's name.
        name: String,
        /// The password now.
        current: Password,
        /// The new one.
        new: Password,
    },
    /// The machine is to power off or restart: sessiond says what it
    /// would end first, if anything.
    Power(PowerItem),
    /// Put the machine to sleep.
    Sleep,
    /// What it would end was seen, and an administrator's password
    /// typed if one was asked for.
    PowerConfirmed {
        /// Power off or restart.
        item: PowerItem,
        /// The administrator's name and password, when asked.
        administrator: Option<(String, Password)>,
    },
    /// An aid of the accessibility menu was turned on or off.
    Aid(Aid, bool),
    /// Have the security key or card of the account of this name asked, with
    /// this PIN.
    AskKey {
        /// The account's name.
        name: String,
        /// What its person proves who they are for.
        what: KeyFor,
        /// The PIN; empty for the key's own fingerprint reader.
        pin: Password,
    },
    /// The answer to prompt `id`.
    Prompted {
        /// Which prompt.
        id: Key,
        /// What the person gave.
        answer: Answer,
    },
}

/// What the person gave at a prompt.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// The password typed.
    Password(Password),
    /// What opens a locked drive, and whether to keep it in the keyring.
    DriveKey { key: Password, keep: bool },
    /// The answer chosen to an app's question.
    Chose(Choice),
    /// What becomes of the running work, and of the session.
    Unfinished(Then),
    /// Cancel or Escape.
    Canceled,
}

/// The bytes of a typed password on their way to authd. They are wiped
/// when it is dropped, so an intent that is never asked of authd leaves
/// nothing behind, and `Debug` never shows them.
#[derive(PartialEq, Eq)]
pub struct Password(Vec<u8>);

impl Password {
    /// Its bytes, for the request that carries them: `accounts`'
    /// `Request` wipes them when it is dropped.
    pub fn take(mut self) -> Vec<u8> {
        std::mem::take(&mut self.0)
    }
}

impl From<Vec<u8>> for Password {
    fn from(bytes: Vec<u8>) -> Password {
        Password(bytes)
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        accounts::wipe(&mut self.0);
    }
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(..)")
    }
}

/// What a page waits for authd to answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checking<'a> {
    /// The sign-in of the account of this name, or its new password.
    SignIn(&'a str),
    /// The unlock of this session.
    Unlock(Number),
    /// The ask for more time of this session.
    AskTime(Number),
    /// The password change of the account of this name.
    ChangePassword(&'a str),
    /// The administrator's password of the power check.
    Power,
    /// The password of a confirming of the person.
    Verify(Key),
}

/// What the screen reader is to say, as the view says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speak {
    /// The page, whole.
    Page,
    /// The control that has the focus.
    Focus(Control),
    /// The lines under a field, which changed.
    Lines,
    /// What was typed in the field with the focus, or taken away: a braille
    /// display shows it, and nothing is said.
    Typed,
}

/// Who a panel is for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Who {
    /// An account picked at the tiles, with its session if it has one.
    Account { name: String, shown: String, session: Option<Number> },
    /// A name typed, where the people are not shown.
    Typed(String),
}

/// A person's panel, or the hidden list's.
struct PanelState {
    who: Who,
    password: Secret,
    /// Whether a security key is asked for in place of the password.
    by_key: ByKey,
    lines: Vec<Line>,
    checking: bool,
    /// Until when a wrong password makes the field wait, and how many
    /// wrong ones came.
    wait: Option<(u64, u32)>,
    back: bool,
    /// The time-up lock after the person's right password: their hours
    /// are over.
    time_up: Option<TimeUp>,
}

/// What the time-up lock says (section 4.15 of the design).
struct TimeUp {
    /// When the person may use the computer again.
    again: String,
    /// Whether they asked for more time.
    asked: bool,
}

/// The page that shows, with what is typed in it.
enum Page {
    People,
    Panel(PanelState),
    NewPassword {
        name: String,
        shown: String,
        ticket: Vec<u8>,
        new: Secret,
        again: Secret,
        lines: Vec<Line>,
        checking: bool,
    },
    Secure {
        signed_in_as: String,
        name: String,
    },
    ChangePassword {
        name: String,
        shown: String,
        fields: [Secret; 3],
        lines: Vec<Line>,
        checking: bool,
    },
    PowerCheck {
        item: PowerItem,
        heading: String,
        words: String,
        administrator: Option<(String, Secret)>,
        lines: Vec<Line>,
        checking: bool,
    },
    Note {
        words: String,
        try_again: Option<String>,
    },
    Prompt(PromptState),
}

/// A prompt that shows.
struct PromptState {
    asked: Asked,
    password: Secret,
    /// Whether a security key is asked for in place of the password.
    by_key: ByKey,
    /// Whether all of a long command shows.
    all_shown: bool,
    /// How the key of a locked drive is given, where one is asked for.
    way: Way,
    /// What a confirming's check said, or what is wrong with a drive's key.
    lines: Vec<Line>,
    /// Whether authd checks the password of a confirming.
    checking: bool,
}

/// sessiond's own screens.
pub struct Ui {
    tiles: Vec<Tile>,
    show_people: bool,
    page: Page,
    first: usize,
    focus: Option<Control>,
    notice: Option<(String, u64)>,
    aids: [bool; 5],
    aids_open: bool,
    power_open: bool,
    caps_lock: bool,
    layout: String,
    secure_key_required: bool,
    secure_key_pressed: bool,
    spoken: Vec<Speak>,
    /// Whether the last guest's session is being erased (SES-103).
    guest_busy: bool,
    /// The battery in the corner, on a machine that has one.
    battery: Option<Battery>,
    /// The on-screen level, until it goes.
    level: Option<(Level, u64)>,
    /// How the last key of a locked drive was given, and for which, to be
    /// asked again in the same way.
    drive_way: Option<(String, Way)>,
}

impl Ui {
    /// The screens at the start: the people, or the name and password
    /// of a machine that does not show them.
    pub fn new(show_people: bool, secure_key_required: bool, layout: String) -> Ui {
        let mut ui = Ui {
            tiles: Vec::new(),
            show_people,
            page: Page::People,
            first: 0,
            focus: None,
            notice: None,
            aids: [false; 5],
            aids_open: false,
            power_open: false,
            caps_lock: false,
            layout,
            secure_key_required,
            secure_key_pressed: false,
            spoken: Vec::new(),
            guest_busy: false,
            battery: None,
            level: None,
            drive_way: None,
        };
        ui.people_screen();
        ui
    }

    /// The tiles authd answered. A panel that shows stays, with its
    /// session's number as the tiles have it now.
    pub fn set_tiles(&mut self, tiles: Vec<Tile>) {
        self.tiles = tiles;
        self.first = self.first.min(self.tiles.len().saturating_sub(1));
        match &mut self.page {
            Page::People => self.people_screen(),
            Page::Panel(PanelState { who: Who::Account { name, session, .. }, .. }) => {
                if let Some(tile) = self.tiles.iter().find(|tile| tile.name == *name) {
                    *session = tile.signed_in;
                }
            }
            _ => {}
        }
    }

    /// The last guest's session is being erased, or no longer.
    pub fn set_guest_busy(&mut self, busy: bool) {
        self.guest_busy = busy;
    }

    /// authd refused to unlock session `number` because its person's
    /// hours are over, after their right password: the panel becomes the
    /// time-up lock, which says when they may use the computer `again`
    /// and offers Ask for more time.
    pub fn time_up(&mut self, number: Number, again: String) {
        if let Page::Panel(state) = &mut self.page
            && matches!(state.who, Who::Account { session: Some(session), .. } if session == number)
        {
            state.time_up = Some(TimeUp { again, asked: false });
            (state.checking, state.lines, state.wait) = (false, Vec::new(), None);
            self.focus = Some(Control::Button(Button::AskForTime));
            self.spoken.push(Speak::Page);
        }
    }

    /// The managers were asked for more time for session `number`.
    pub fn time_asked(&mut self, number: Number) {
        if let Page::Panel(state) = &mut self.page
            && matches!(state.who, Who::Account { session: Some(session), .. } if session == number)
            && let Some(time_up) = &mut state.time_up
        {
            time_up.asked = true;
            state.checking = false;
            self.spoken.push(Speak::Lines);
        }
    }

    /// Session `number`'s person has time again: its lock is the
    /// ordinary one, which their password opens.
    pub fn thawed(&mut self, number: Number) {
        if let Page::Panel(state) = &mut self.page
            && matches!(state.who, Who::Account { session: Some(session), .. } if session == number)
            && state.time_up.take().is_some()
        {
            (state.checking, state.lines) = (false, Vec::new());
            self.focus = Some(Control::Field(Field::Password));
            self.spoken.push(Speak::Page);
        }
    }

    /// The session whose time-up lock shows after its person's right
    /// password, if one does.
    pub fn time_up_shown(&self) -> Option<Number> {
        match &self.page {
            Page::Panel(PanelState {
                who: Who::Account { session: Some(number), .. },
                time_up: Some(_),
                ..
            }) => Some(*number),
            _ => None,
        }
    }

    /// Sets whether the aid is on, as the state file had it.
    pub fn set_aid(&mut self, aid: Aid, on: bool) {
        self.aids[aid.index()] = on;
    }

    /// Caps Lock turned on or off.
    pub fn set_caps_lock(&mut self, on: bool) {
        self.caps_lock = on;
    }

    /// What the screen reader is to say since it was last asked.
    pub fn take_spoken(&mut self) -> Vec<Speak> {
        std::mem::take(&mut self.spoken)
    }

    /// The name of the account whose panel or page shows, if one does.
    pub fn person(&self) -> Option<&str> {
        match &self.page {
            Page::Panel(PanelState { who: Who::Account { name, .. }, .. })
            | Page::NewPassword { name, .. }
            | Page::Secure { name, .. }
            | Page::ChangePassword { name, .. } => Some(name),
            _ => None,
        }
    }

    /// What the page is, in words for the log: which page, and whose.
    /// It says no more than the screens show to anyone who walks up.
    pub fn shown(&self) -> String {
        match &self.page {
            Page::People => "the people".to_owned(),
            Page::Panel(PanelState { who: Who::Typed(_), .. }) => {
                "the name and password".to_owned()
            }
            Page::Panel(PanelState { who: Who::Account { session: Some(number), .. }, .. }) => {
                format!("the lock of session {number}")
            }
            Page::Panel(PanelState { who: Who::Account { name, .. }, .. }) => {
                format!("the panel of {name}")
            }
            Page::NewPassword { name, .. } => format!("the new password of {name}"),
            Page::Secure { name, .. } => format!("the secure screen of {name}"),
            Page::ChangePassword { name, .. } => format!("the password change of {name}"),
            Page::PowerCheck { .. } => "the power check".to_owned(),
            Page::Note { words, .. } => format!("the note `{words}`"),
            Page::Prompt(prompt) => format!("the prompt of session {}", prompt.asked.session),
        }
    }

    /// Which prompt shows, if one does.
    pub fn prompt_shown(&self) -> Option<Key> {
        match &self.page {
            Page::Prompt(prompt) => Some(prompt.asked.id),
            _ => None,
        }
    }

    /// Shows the prompt `asked`, on the secure screen. One that shows
    /// already keeps what was typed. With `proven`, the secure key
    /// brought it, and counts as pressed.
    pub fn prompt_screen(&mut self, asked: &Asked, proven: bool) {
        self.secure_key_pressed |= proven;
        if self.prompt_shown() == Some(asked.id) {
            return;
        }
        let mut prompt = PromptState {
            asked: asked.clone(),
            password: Secret::new(),
            by_key: ByKey::No,
            all_shown: false,
            way: Way::new(DriveLock::Either),
            lines: Vec::new(),
            checking: false,
        };
        if let What::Drive(drive) = &asked.what {
            let before =
                self.drive_way.take().filter(|(name, _)| drive.again && *name == drive.name);
            prompt.way = before.map_or(Way::new(drive.lock), |(_, way)| way);
            if drive.again {
                prompt.lines.push(wrong(prompt.way.refusal()));
            }
        }
        self.show(Page::Prompt(prompt));
    }

    /// The prompt that shows stands as `asked` now, if it is that one. What
    /// has the focus keeps it.
    pub fn prompt_changed(&mut self, asked: &Asked) {
        if let Page::Prompt(prompt) = &mut self.page
            && prompt.asked.id == asked.id
        {
            prompt.asked.what = asked.what.clone();
        }
    }

    /// Shows nothing but the ground while a prompt waits to be named, so
    /// that nothing is there to choose. With `proven`, the secure key
    /// brought it, and counts as pressed.
    pub fn wait_screen(&mut self, proven: bool) {
        self.secure_key_pressed |= proven;
        if !matches!(&self.page, Page::Note { words, .. } if words.is_empty()) {
            self.note_screen("", None);
        }
    }

    /// What the page waits for authd to answer, if it waits.
    pub fn checking(&self) -> Option<Checking<'_>> {
        match &self.page {
            // Its security key is asked first.
            Page::Panel(PanelState { by_key: ByKey::Asked, .. })
            | Page::Prompt(PromptState { by_key: ByKey::Asked, .. }) => None,
            Page::Panel(PanelState { checking: true, who, time_up, .. }) => Some(match who {
                Who::Account { session: Some(number), .. } if time_up.is_some() => {
                    Checking::AskTime(*number)
                }
                Who::Account { session: Some(number), .. } => Checking::Unlock(*number),
                Who::Account { name, .. } | Who::Typed(name) => Checking::SignIn(name),
            }),
            Page::NewPassword { name, checking: true, .. } => Some(Checking::SignIn(name)),
            Page::ChangePassword { name, checking: true, .. } => {
                Some(Checking::ChangePassword(name))
            }
            Page::PowerCheck { checking: true, .. } => Some(Checking::Power),
            Page::Prompt(prompt) if prompt.checking => Some(Checking::Verify(prompt.asked.id)),
            _ => None,
        }
    }

    /// What a security key is being asked for, by the page that shows: no
    /// page waits for any other.
    pub fn asks_key(&self) -> Option<KeyFor> {
        match &self.page {
            Page::Panel(state) if state.by_key == ByKey::Asked => Some(key_for(&state.who)),
            Page::Prompt(prompt) if prompt.by_key == ByKey::Asked => {
                Some(KeyFor::Prompt(prompt.asked.id))
            }
            _ => None,
        }
    }

    /// The security key proved who the person is, for `what`: authd's
    /// `ticket` is given where their password would have been.
    pub fn key_proved(&mut self, what: &KeyFor, ticket: Password) -> Vec<Intent> {
        if self.asks_key().as_ref() != Some(what) {
            return Vec::new();
        }
        match &mut self.page {
            Page::Panel(state) => state.by_key = ByKey::Pin,
            Page::Prompt(prompt) => prompt.by_key = ByKey::Pin,
            _ => {}
        }
        match what.clone() {
            KeyFor::SignIn(name) => vec![Intent::SignIn { name, password: ticket }],
            KeyFor::Unlock(number) => vec![Intent::Unlock { number, password: ticket }],
            KeyFor::Prompt(id) => vec![Intent::Prompted { id, answer: Answer::Password(ticket) }],
        }
    }

    /// The security key proved nothing for `what`, for the reason in
    /// `words`: its PIN is asked again.
    pub fn key_refused(&mut self, what: &KeyFor, words: &str) {
        if self.asks_key().as_ref() == Some(what) {
            self.leave_key();
            self.set_lines(vec![wrong(&format!("{words}."))]);
        }
    }

    /// The security key is no longer asked: its PIN may be typed again.
    fn leave_key(&mut self) {
        let (by_key, checking) = match &mut self.page {
            Page::Panel(state) => (&mut state.by_key, &mut state.checking),
            Page::Prompt(prompt) => (&mut prompt.by_key, &mut prompt.checking),
            _ => return,
        };
        if *by_key == ByKey::Asked {
            (*by_key, *checking) = (ByKey::Pin, false);
            self.focus = Some(Control::Field(Field::KeyPin));
        }
    }

    /// The link under the field: from the password to the security key, or
    /// back. What was typed in the one is never given for the other.
    fn change_way(&mut self) {
        self.leave_key();
        let (by_key, secret, lines) = match &mut self.page {
            Page::Panel(state) if !state.checking => {
                (&mut state.by_key, &mut state.password, &mut state.lines)
            }
            Page::Prompt(prompt) if !prompt.checking => {
                (&mut prompt.by_key, &mut prompt.password, &mut prompt.lines)
            }
            _ => return,
        };
        *by_key = by_key.other();
        secret.clear();
        lines.clear();
        let field = Control::Field(by_key.field());
        self.set_focus(Some(field));
        self.spoken.push(Speak::Lines);
    }

    /// Whether the person of `who` may sign in with a security key. Where the
    /// name is typed it is offered as soon as anyone here may, so that it
    /// does not show whether there is such an account.
    fn offers_key(&self, who: &Who) -> bool {
        self.tiles.iter().any(|tile| match who {
            Who::Account { name, .. } => tile.key && tile.name == *name,
            Who::Typed(_) => tile.key,
        })
    }

    /// Whether the secure screen shows, or a page opened from it: the
    /// password change, the power check.
    pub fn on_secure(&self) -> bool {
        matches!(
            self.page,
            Page::Secure { .. }
                | Page::ChangePassword { .. }
                | Page::PowerCheck { .. }
                | Page::Prompt(_)
        )
    }

    /// The secure key's press no longer counts: sessiond's screens went
    /// behind a session, and the key must be pressed again before a
    /// password is typed on them (section 4.6).
    pub fn secure_key_forgotten(&mut self) {
        self.secure_key_pressed = false;
    }

    /// Shows the panel of the account `name`, as a click on its tile
    /// does, if the people show and it has a tile. Returns the session
    /// it is signed in with, as [`Intent::Choose`] carries it.
    pub fn person_panel(&mut self, name: &str) -> Option<Option<Number>> {
        if !self.show_people {
            return None;
        }
        let tile = self.tiles.iter().find(|tile| tile.name == name)?;
        let (session, back) = (tile.signed_in, self.tiles.len() > 1);
        let who = self.account(name, session);
        self.show(Page::Panel(panel(who, back)));
        Some(session)
    }

    /// Shows the people, or what takes their place: the one person's
    /// panel, or the name and password of a hidden list.
    pub fn people_screen(&mut self) {
        let page = if !self.show_people {
            Page::Panel(panel(Who::Typed(String::new()), false))
        } else if let [one] = &self.tiles[..] {
            Page::Panel(panel(self.account(&one.name, one.signed_in), false))
        } else {
            Page::People
        };
        self.show(page);
    }

    /// Shows the lock screen of session `number`, of the account `name`.
    pub fn lock_screen(&mut self, number: Number, name: &str) {
        if let Page::Panel(PanelState { who: Who::Account { session: Some(session), .. }, .. }) =
            &self.page
            && *session == number
        {
            return;
        }
        self.show(Page::Panel(panel(self.account(name, Some(number)), false)));
    }

    /// Shows a line alone: the desktop starts again, or did not start,
    /// with Try again for the account `try_again`.
    pub fn note_screen(&mut self, words: &str, try_again: Option<String>) {
        self.show(Page::Note { words: words.to_owned(), try_again });
    }

    /// Shows the secure screen over the session of the account `name`.
    pub fn secure_screen(&mut self, name: &str) {
        let shown = self.shown_of(name);
        let signed_in_as =
            if shown == name { name.to_owned() } else { format!("{shown} ({name})") };
        self.show(Page::Secure { signed_in_as, name: name.to_owned() });
    }

    /// Shows what shutting down or restarting would end, with the
    /// fields of an administrator's name and password if `administrator`
    /// (filled with the name given, if any).
    pub fn power_check_screen(
        &mut self,
        item: PowerItem,
        heading: String,
        words: String,
        administrator: Option<Option<String>>,
    ) {
        let administrator = administrator.map(|name| (name.unwrap_or_default(), Secret::new()));
        self.show(Page::PowerCheck {
            item,
            heading,
            words,
            administrator,
            lines: Vec::new(),
            checking: false,
        });
    }

    /// The secure key was pressed at `now` while sessiond's own screens
    /// were in front: what was typed goes, and the screen says it is the
    /// system's own.
    pub fn secure_key(&mut self, now: u64) {
        self.secure_key_pressed = true;
        match &mut self.page {
            Page::Panel(PanelState { password, .. })
            | Page::Prompt(PromptState { password, .. }) => {
                password.clear();
            }
            _ => {}
        }
        self.notice = Some(("This is the system's own screen.".to_owned(), now + NOTICE_FOR));
        self.spoken.push(Speak::Page);
    }

    /// authd refused a sign-in, an unlock or a new password at `now`.
    pub fn refused(&mut self, refusal: ScreenRefusal, now: u64) {
        if let ScreenRefusal::ChangePassword(ticket) = refusal {
            let Page::Panel(PanelState { who, .. }) = &self.page else { return };
            let (name, shown) = match who {
                Who::Account { name, shown, .. } => (name.clone(), shown.clone()),
                Who::Typed(name) => (name.clone(), name.clone()),
            };
            self.show(Page::NewPassword {
                name,
                shown,
                ticket,
                new: Secret::new(),
                again: Secret::new(),
                lines: Vec::new(),
                checking: false,
            });
            return;
        }
        let lines = match refusal {
            ScreenRefusal::Wrong { wait_s, tries } => {
                if let Page::Panel(state) = &mut self.page {
                    state.wait = (wait_s > 0).then(|| (now + wait_s * SECOND, tries));
                }
                vec![wrong(WRONG_PASSWORD)]
            }
            ScreenRefusal::Closed(words)
            | ScreenRefusal::NotNow(words)
            | ScreenRefusal::Busy(words)
            | ScreenRefusal::Failed(words) => vec![wrong(&words)],
            ScreenRefusal::ChangePassword(_) => Vec::new(),
        };
        self.set_lines(lines);
    }

    /// authd refused what the page asked, in `words`: a new password
    /// the policy does not take, a password change, an administrator's
    /// password.
    pub fn failed(&mut self, words: &str) {
        self.set_lines(vec![wrong(words)]);
    }

    /// Tells the person `words` until `until`, on whatever page shows.
    pub fn tell(&mut self, words: String, until: u64) {
        self.notice = Some((words, until));
    }

    /// Takes away what the person is told.
    pub fn untell(&mut self) {
        self.notice = None;
    }

    /// The password was changed from the secure screen.
    pub fn password_changed(&mut self) {
        if let Page::ChangePassword { name, .. } = &self.page {
            let name = name.clone();
            self.secure_screen(&name);
            self.notice = Some(("The password is changed.".to_owned(), u64::MAX));
        }
    }

    /// When the view changes of itself: a wait counts down, or the
    /// notice goes.
    pub fn due(&self) -> Option<u64> {
        let wait = match &self.page {
            Page::Panel(PanelState { wait: Some((until, _)), .. }) => Some(*until),
            _ => None,
        };
        let notice = self.notice.as_ref().map(|(_, until)| *until).filter(|&u| u != u64::MAX);
        let level = self.level.map(|(_, until)| until);
        wait.into_iter().chain(notice).chain(level).min()
    }

    /// Ends at `now` the wait and the notice that are over. Returns
    /// whether the view changed.
    pub fn tick(&mut self, now: u64) -> bool {
        let mut changed = false;
        if let Page::Panel(state) = &mut self.page
            && state.wait.is_some_and(|(until, _)| until <= now)
        {
            state.wait = None;
            changed = true;
        }
        if self.notice.as_ref().is_some_and(|(_, until)| *until <= now) {
            self.notice = None;
            changed = true;
        }
        if self.level.is_some_and(|(_, until)| until <= now) {
            self.level = None;
            changed = true;
        }
        changed
    }

    /// The battery in the corner is now `battery`; whether that changed
    /// it.
    pub fn set_battery(&mut self, battery: Option<Battery>) -> bool {
        let changed = self.battery != battery;
        self.battery = battery;
        changed
    }

    /// Shows `level` from `now` for [`LEVEL_FOR`], in place of one that
    /// shows.
    pub fn show_level(&mut self, level: Level, now: u64) {
        self.level = Some((level, now.saturating_add(LEVEL_FOR)));
    }

    /// The control the pointer clicked.
    pub fn click(&mut self, control: Control) -> Vec<Intent> {
        self.set_focus(Some(control));
        self.activate(control)
    }

    /// A key pressed at `now`.
    pub fn press(&mut self, press: Press, now: u64) -> Vec<Intent> {
        let view = self.view(now, "", "");
        match press {
            Press::Tab | Press::BackTab => {
                let next = view.next_control(self.focus, press == Press::BackTab);
                self.set_focus(next);
                Vec::new()
            }
            Press::Escape => self.escape(),
            Press::Left | Press::Right | Press::Up | Press::Down => {
                self.arrow(press, &view);
                Vec::new()
            }
            Press::Backspace => {
                self.edit(None);
                Vec::new()
            }
            Press::Char(' ') if matches!(self.focus, Some(c) if !matches!(c, Control::Field(_))) => {
                self.focus.map_or_default(|focus| self.activate(focus))
            }
            Press::Char(typed) => {
                self.edit(Some(typed));
                Vec::new()
            }
            Press::Enter => match self.focus {
                Some(Control::Field(_)) | None => self.submit(),
                Some(focus) => self.activate(focus),
            },
        }
    }

    /// What the screens show at `now`, with the clock's words.
    pub fn view(&self, now: u64, time: &str, date: &str) -> View {
        let notice = self.notice.as_ref().map(|(words, _)| words.clone());
        let corners = Corners {
            layout: self.layout.clone(),
            aids: self.aids_open.then_some(self.aids),
            power_menu: self.power_open,
            battery: self.battery.clone(),
        };
        View {
            time: time.to_owned(),
            date: date.to_owned(),
            page: self.page_view(now),
            corners,
            focus: self.focus,
            notice,
            level: self.level.map(|(level, _)| level),
        }
    }

    fn page_view(&self, now: u64) -> PageView {
        match &self.page {
            Page::People => PageView::People(People {
                tiles: self
                    .tiles
                    .iter()
                    .map(|tile| TileView {
                        shown: shown(tile),
                        account: tile.name.clone(),
                        signed_in: tile.signed_in.is_some(),
                        picture: None,
                        guest: tile.guest.then_some(if self.guest_busy {
                            GuestState::GettingReady
                        } else if tile.signed_in.is_some() {
                            GuestState::InUse
                        } else {
                            GuestState::Free
                        }),
                    })
                    .collect(),
                first: self.first,
            }),
            Page::Panel(state) => {
                let (purpose, person, name) = match &state.who {
                    Who::Account { name, shown, session } => {
                        let purpose =
                            if session.is_some() { Purpose::Unlock } else { Purpose::SignIn };
                        let person =
                            Person { shown: shown.clone(), account: name.clone(), picture: None };
                        (purpose, Some(person), None)
                    }
                    Who::Typed(typed) => {
                        let field =
                            FieldView { field: Field::Name, text: FieldText::Shown(typed.clone()) };
                        (Purpose::SignIn, None, Some(field))
                    }
                };
                let mut lines = Vec::new();
                if let Some(time_up) = &state.time_up {
                    lines.push(plain("Time is up. Your programs are paused, not closed."));
                    lines.push(plain(&time_up.again));
                    if time_up.asked {
                        lines.push(plain("Asked. You can unlock when a manager gives more time."));
                    }
                } else if self.is_guest(&state.who) && purpose == Purpose::SignIn {
                    lines.push(plain("No password. Everything is erased at sign-out."));
                }
                lines.extend(state.lines.iter().cloned());
                if let Some((until, tries)) = state.wait.filter(|(until, _)| *until > now) {
                    let seconds = (until - now).div_ceil(SECOND);
                    let unit = if seconds == 1 { "second" } else { "seconds" };
                    lines.push(Line {
                        mark: Mark::Wait,
                        words: format!("Wait {seconds} {unit}: {tries} wrong tries."),
                    });
                }
                let entry = if state.time_up.is_some() {
                    Entry::AskForTime
                } else if self.takes_password(state) {
                    Entry::Field(hidden(state.by_key.field(), &state.password))
                } else {
                    Entry::Button
                };
                let takes = matches!(entry, Entry::Field(_));
                let other_way = state.by_key.link(self.offers_key(&state.who));
                lines.extend(state.by_key.line());
                if self.caps_lock && takes {
                    lines.push(Line { mark: Mark::Warning, words: "Caps Lock is on".to_owned() });
                }
                PageView::Panel(Panel {
                    purpose,
                    person,
                    name,
                    password: entry,
                    other_way: other_way.filter(|_| takes),
                    lines,
                    needs_secure_key: self.secure_key_required && !self.secure_key_pressed,
                    checking: state.checking || state.wait.is_some_and(|(until, _)| until > now),
                    back: state.back,
                })
            }
            Page::NewPassword { name, shown, new, again, lines, checking, .. } => {
                PageView::NewPassword(NewPassword {
                    person: Person { shown: shown.clone(), account: name.clone(), picture: None },
                    new: hidden(Field::New, new),
                    again: hidden(Field::Again, again),
                    lines: lines.clone(),
                    checking: *checking,
                })
            }
            Page::Secure { signed_in_as, .. } => PageView::Secure(Secure {
                signed_in_as: Some(signed_in_as.clone()),
                choices: vec![
                    Button::Lock,
                    Button::SwitchUser,
                    Button::SignOut,
                    Button::ChangePassword,
                    Button::Cancel,
                ],
            }),
            Page::ChangePassword { name, shown, fields, lines, checking } => {
                PageView::ChangePassword(ChangePassword {
                    person: Person { shown: shown.clone(), account: name.clone(), picture: None },
                    fields: [
                        hidden(Field::Current, &fields[0]),
                        hidden(Field::New, &fields[1]),
                        hidden(Field::Again, &fields[2]),
                    ],
                    lines: lines.clone(),
                    checking: *checking,
                })
            }
            Page::PowerCheck { item, heading, words, administrator, lines, checking } => {
                PageView::PowerCheck(PowerCheck {
                    action: *item,
                    heading: heading.clone(),
                    words: words.clone(),
                    administrator: administrator.as_ref().map(|(name, password)| {
                        [
                            FieldView {
                                field: Field::AdministratorName,
                                text: FieldText::Shown(name.clone()),
                            },
                            hidden(Field::AdministratorPassword, password),
                        ]
                    }),
                    lines: lines.clone(),
                    checking: *checking,
                })
            }
            Page::Note { words, try_again } => PageView::Note(Note {
                words: words.clone(),
                button: try_again.as_ref().map(|_| Button::TryAgain),
            }),
            Page::Prompt(prompt) => self.prompt_view(prompt),
        }
    }

    /// The view of `prompt`, with what is typed in its field.
    fn prompt_view(&self, prompt: &PromptState) -> PageView {
        let PromptState { asked, password, by_key: key, all_shown, way, lines, checking } = prompt;
        PageView::Prompt(match &asked.what {
            What::Password { name, asker, app, shown, named, by_key, .. } => {
                // An app authd started has no terminal above it: the window
                // server's name for it stands then.
                let app = match named {
                    Some(named) if known(app).is_none() => &named.app,
                    _ => app,
                };
                let app_shown = program_shown(app);
                let heading = if shown.is_empty() {
                    format!("{app_shown} asks for {name}'s password")
                } else {
                    format!("{app_shown} wants to run a command as administrator")
                };
                let command = (!shown.is_empty()).then(|| command_view(shown, *all_shown));
                let asked_by = match (known(asker), known(app)) {
                    (Some(asker), Some(app)) if asker != app => {
                        Some(format!("Asked by {asker}, started in {app_shown} by {name}"))
                    }
                    (Some(_), _) => Some(format!("Asked by {app_shown}, started by {name}")),
                    (None, _) => None,
                };
                let mut lines = lines.clone();
                lines.extend(key.line());
                if let Some(Named { app, client: Some(behind) }) = named {
                    let (name, command) = (&behind.name, &behind.command);
                    let (app, ago) = (program_shown(app), ago(behind.ago.into()));
                    let words =
                        format!("{name} ran {command} in {app} {ago}. This may be its request.");
                    lines.push(Line { mark: Mark::Warning, words });
                }
                if self.caps_lock {
                    lines.push(Line { mark: Mark::Warning, words: "Caps Lock is on".to_owned() });
                }
                Prompt {
                    heading,
                    command,
                    files: None,
                    asked_by,
                    words: to_allow(name, *key),
                    warning: false,
                    password: Some(hidden(key.field(), password)),
                    key: None,
                    other_way: key.link(*by_key),
                    lines,
                    choices: vec![Button::Allow, Button::Cancel],
                    checking: *checking,
                    keyboard: None,
                }
            }
            What::Files { name, again, work, by_key } => {
                let mut lines = lines.clone();
                // What was wrong with the password is not said of a key.
                if *again && *key == ByKey::No {
                    lines.push(wrong(WRONG_PASSWORD));
                }
                lines.extend(key.line());
                if self.caps_lock {
                    lines.push(Line { mark: Mark::Warning, words: "Caps Lock is on".to_owned() });
                }
                Prompt {
                    heading: work.heading.clone(),
                    command: None,
                    files: Some(Files {
                        names: work.files.clone(),
                        places: work.places.clone(),
                        warnings: work.warnings.clone(),
                    }),
                    asked_by: None,
                    words: to_allow(name, *key),
                    warning: false,
                    password: Some(hidden(key.field(), password)),
                    key: None,
                    other_way: key.link(*by_key),
                    lines,
                    choices: vec![Button::Allow, Button::Cancel],
                    checking: *checking,
                    keyboard: None,
                }
            }
            What::Drive(drive) => {
                let mut lines = lines.clone();
                lines.extend(way.wrong(password).map(|words| wrong(&words)));
                if self.caps_lock && way.field() == Field::DrivePassword {
                    lines.push(Line { mark: Mark::Warning, words: "Caps Lock is on".to_owned() });
                }
                Prompt {
                    heading: format!("Unlock {}", drive.name),
                    command: None,
                    files: None,
                    asked_by: None,
                    words: drive.about.clone(),
                    warning: false,
                    password: Some(hidden(way.field(), password)),
                    key: Some(way.under(drive)),
                    other_way: None,
                    lines,
                    choices: vec![Button::Unlock, Button::Cancel],
                    checking: false,
                    keyboard: None,
                }
            }
            What::Choose { question, text, .. } => {
                let (heading, choices) = match question {
                    Question::Permission | Question::Warning => (
                        "An app asks for a permission",
                        vec![Button::AllowOnce, Button::AlwaysAllow, Button::DontAllow],
                    ),
                    Question::Grant => ("Give an app a permission?", vec![Button::Yes, Button::No]),
                    Question::Opener => {
                        ("Have an app open your files?", vec![Button::Yes, Button::No])
                    }
                };
                Prompt {
                    heading: heading.to_owned(),
                    command: None,
                    files: None,
                    asked_by: None,
                    words: text.clone(),
                    warning: *question == Question::Warning,
                    password: None,
                    key: None,
                    other_way: None,
                    lines: Vec::new(),
                    choices,
                    checking: false,
                    keyboard: None,
                }
            }
            What::Verify { name, app, words, .. } => {
                let mut shown = lines.clone();
                if self.caps_lock {
                    shown.push(Line { mark: Mark::Warning, words: "Caps Lock is on".to_owned() });
                }
                Prompt {
                    heading: format!("{} wants to make sure it's you", program_shown(app)),
                    command: None,
                    files: None,
                    // The app's own words, in quotes: never read as the
                    // system's.
                    asked_by: (!words.is_empty()).then(|| format!("\u{201c}{words}\u{201d}")),
                    words: format!("Type {name}'s password to confirm."),
                    warning: false,
                    password: Some(hidden(Field::Password, password)),
                    key: None,
                    other_way: None,
                    lines: shown,
                    choices: vec![Button::Confirm, Button::Cancel],
                    checking: *checking,
                    keyboard: None,
                }
            }
            What::Unfinished { running, leaving } => {
                return PageView::Unfinished(UnfinishedView {
                    heading: unfinished::heading(running),
                    words: unfinished::words(running, *leaving),
                    percent: running.percent,
                    leaving: *leaving,
                });
            }
        })
    }

    fn show(&mut self, page: Page) {
        self.page = page;
        (self.aids_open, self.power_open) = (false, false);
        self.notice = self.notice.take().filter(|(_, until)| *until != u64::MAX);
        let first = self.view(0, "", "").next_control(None, false);
        // A page with a field starts there; the tiles at the first.
        self.focus = match &self.page {
            Page::Panel(PanelState { who: Who::Typed(_), .. }) => Some(Control::Field(Field::Name)),
            Page::Panel(state) if self.takes_password(state) => {
                Some(Control::Field(Field::Password))
            }
            Page::Panel(_) => first,
            Page::Prompt(prompt) => Some(match &prompt.asked.what {
                What::Password { .. } | What::Files { .. } | What::Verify { .. } => {
                    Control::Field(Field::Password)
                }
                What::Drive(_) => Control::Field(prompt.way.field()),
                // The safe answer has the focus, so that Enter given
                // without reading allows nothing.
                What::Choose { question: Question::Grant | Question::Opener, .. } => {
                    Control::Button(Button::No)
                }
                What::Unfinished { leaving, .. } => Control::Button(Button::WhenDone(*leaving)),
                What::Choose { .. } => Control::Button(Button::DontAllow),
            }),
            _ => first,
        };
        self.spoken.push(Speak::Page);
    }

    fn set_focus(&mut self, focus: Option<Control>) {
        if focus != self.focus {
            self.focus = focus;
            if let Some(focus) = focus {
                self.spoken.push(Speak::Focus(focus));
            }
        }
    }

    fn set_lines(&mut self, lines: Vec<Line>) {
        match &mut self.page {
            Page::Panel(state) => {
                (state.lines, state.checking) = (lines, false);
            }
            Page::NewPassword { lines: now, checking, .. }
            | Page::ChangePassword { lines: now, checking, .. }
            | Page::PowerCheck { lines: now, checking, .. }
            | Page::Prompt(PromptState { lines: now, checking, .. }) => {
                (*now, *checking) = (lines, false);
            }
            _ => return,
        }
        self.spoken.push(Speak::Lines);
    }

    fn account(&self, name: &str, session: Option<Number>) -> Who {
        Who::Account { name: name.to_owned(), shown: self.shown_of(name), session }
    }

    fn shown_of(&self, name: &str) -> String {
        self.tiles.iter().find(|tile| tile.name == name).map_or_else(|| name.to_owned(), shown)
    }

    /// Whether the panel takes a password in a field: not the guest's,
    /// nor one of an account whose password is empty, which have a Sign
    /// in or Unlock button, nor the time-up lock.
    fn takes_password(&self, state: &PanelState) -> bool {
        let button = match &state.who {
            Who::Account { name, .. } => {
                self.tiles.iter().any(|tile| tile.name == *name && (tile.open || tile.guest))
            }
            Who::Typed(_) => false,
        };
        !button && state.time_up.is_none()
    }

    /// Whether the panel is the guest's.
    fn is_guest(&self, who: &Who) -> bool {
        matches!(who, Who::Account { name, .. }
            if self.tiles.iter().any(|tile| tile.name == *name && tile.guest))
    }

    /// The secret of the field that has the focus, if it is a password's.
    fn secret(&mut self) -> Option<&mut Secret> {
        let Some(Control::Field(field)) = self.focus else { return None };
        match (&mut self.page, field) {
            (Page::Panel(state), field) if field == state.by_key.field() => {
                Some(&mut state.password)
            }
            (Page::Prompt(prompt), field) => {
                let its = match prompt.asked.what {
                    What::Password { .. } | What::Files { .. } | What::Verify { .. } => {
                        prompt.by_key.field()
                    }
                    What::Drive(_) => prompt.way.field(),
                    What::Choose { .. } | What::Unfinished { .. } => return None,
                };
                (field == its).then_some(&mut prompt.password)
            }
            (Page::NewPassword { new, .. }, Field::New) => Some(new),
            (Page::NewPassword { again, .. }, Field::Again) => Some(again),
            (Page::ChangePassword { fields, .. }, Field::Current) => Some(&mut fields[0]),
            (Page::ChangePassword { fields, .. }, Field::New) => Some(&mut fields[1]),
            (Page::ChangePassword { fields, .. }, Field::Again) => Some(&mut fields[2]),
            (
                Page::PowerCheck { administrator: Some((_, password)), .. },
                Field::AdministratorPassword,
            ) => Some(password),
            _ => None,
        }
    }

    /// The name field that has the focus, if a name's does.
    fn name_field(&mut self) -> Option<&mut String> {
        match (&mut self.page, self.focus) {
            (
                Page::Panel(PanelState { who: Who::Typed(name), .. }),
                Some(Control::Field(Field::Name)),
            ) => Some(name),
            (
                Page::PowerCheck { administrator: Some((name, _)), .. },
                Some(Control::Field(Field::AdministratorName)),
            ) => Some(name),
            _ => None,
        }
    }

    /// Types `typed` into the field with the focus, or takes its last
    /// character away with none. A field that waits takes nothing.
    fn edit(&mut self, typed: Option<char>) {
        if self.waits() {
            return;
        }
        self.spoken.push(Speak::Typed);
        let drives = match &self.page {
            Page::Prompt(prompt) if matches!(prompt.asked.what, What::Drive(_)) => Some(prompt.way),
            _ => None,
        };
        if let Some(secret) = self.secret() {
            let before = drives.and_then(|way| way.wrong(secret));
            match typed {
                Some(typed) if drives.is_some_and(|way| !way.takes(typed, secret)) => {}
                Some(typed) if !typed.is_control() => {
                    secret.push(typed);
                }
                Some(_) => {}
                None => secret.pop(),
            }
            let now = drives.and_then(|way| way.wrong(secret));
            if now.is_some() && now != before {
                self.spoken.push(Speak::Lines);
            }
            return;
        }
        if let Some(name) = self.name_field() {
            match typed {
                Some(typed) if !typed.is_control() && name.chars().count() < NAME_MOST => {
                    name.push(typed);
                }
                Some(_) => {}
                None => {
                    name.pop();
                }
            }
        }
    }

    /// Whether the page's fields take nothing now: authd checks them, a
    /// wrong password's wait runs, or the secure key is required first.
    fn waits(&self) -> bool {
        match &self.page {
            Page::Panel(state) => {
                state.checking
                    || state.wait.is_some()
                    || (self.secure_key_required && !self.secure_key_pressed)
            }
            Page::NewPassword { checking, .. }
            | Page::ChangePassword { checking, .. }
            | Page::PowerCheck { checking, .. } => *checking,
            Page::Prompt(prompt) => {
                prompt.checking || (self.secure_key_required && !self.secure_key_pressed)
            }
            _ => false,
        }
    }

    fn escape(&mut self) -> Vec<Intent> {
        if self.aids_open || self.power_open {
            (self.aids_open, self.power_open) = (false, false);
            return Vec::new();
        }
        if self.asks_key().is_some() {
            self.leave_key();
            self.set_lines(Vec::new());
            return Vec::new();
        }
        match &mut self.page {
            Page::Panel(state) if state.back && !state.checking => self.people_screen(),
            Page::Panel(state) => state.password.clear(),
            Page::NewPassword { checking: false, .. } => self.people_screen(),
            Page::Secure { .. } => return vec![Intent::Cancel],
            Page::ChangePassword { name, checking: false, .. } => {
                let name = name.clone();
                self.secure_screen(&name);
            }
            Page::PowerCheck { checking: false, .. } => self.people_screen(),
            Page::Prompt(prompt) if !prompt.checking => {
                return vec![Intent::Prompted { id: prompt.asked.id, answer: Answer::Canceled }];
            }
            _ => {}
        }
        Vec::new()
    }

    fn arrow(&mut self, press: Press, view: &View) {
        let controls = view.controls();
        let at = self.focus.and_then(|focus| controls.iter().position(|&c| c == focus));
        match (press, self.focus) {
            (Press::Left | Press::Right, Some(Control::Tile(tile))) => {
                let next = if press == Press::Left {
                    tile.checked_sub(1)
                } else {
                    Some(tile + 1).filter(|&next| next < self.tiles.len())
                };
                if let Some(next) = next {
                    if next < self.first {
                        self.first = next;
                    } else if next >= self.first + TILES_SHOWN {
                        self.first = next + 1 - TILES_SHOWN;
                    }
                    self.set_focus(Some(Control::Tile(next)));
                }
            }
            // The arrows move through a menu and the secure screen's
            // choices as Tab does, and along a row of buttons.
            (Press::Up | Press::Down, Some(_))
            | (Press::Left | Press::Right, Some(Control::Button(_)))
                if at.is_some() =>
            {
                let next = view.next_control(self.focus, matches!(press, Press::Up | Press::Left));
                self.set_focus(next);
            }
            _ => {}
        }
    }

    /// Enter in a field: what the page asks with what is typed.
    fn submit(&mut self) -> Vec<Intent> {
        if self.waits() {
            return Vec::new();
        }
        match &mut self.page {
            Page::Panel(PanelState { who: Who::Typed(name), .. }) if name.is_empty() => {
                self.focus = Some(Control::Field(Field::Name));
                Vec::new()
            }
            Page::Panel(state) if state.by_key == ByKey::Pin => {
                let name = match &state.who {
                    Who::Account { name, .. } | Who::Typed(name) => name.clone(),
                };
                let (what, pin) = (key_for(&state.who), Password(state.password.take()));
                (state.by_key, state.checking, state.lines) = (ByKey::Asked, true, Vec::new());
                self.spoken.push(Speak::Lines);
                vec![Intent::AskKey { name, what, pin }]
            }
            Page::Prompt(prompt) if prompt.by_key == ByKey::Pin => {
                let (What::Password { name, .. } | What::Files { name, .. }) = &prompt.asked.what
                else {
                    return Vec::new();
                };
                let (name, what) = (name.clone(), KeyFor::Prompt(prompt.asked.id));
                let pin = Password(prompt.password.take());
                (prompt.by_key, prompt.checking, prompt.lines) = (ByKey::Asked, true, Vec::new());
                self.spoken.push(Speak::Lines);
                vec![Intent::AskKey { name, what, pin }]
            }
            Page::Panel(state) => {
                let password = Password(state.password.take());
                let intent = match &state.who {
                    Who::Account { session: Some(number), .. } => {
                        Intent::Unlock { number: *number, password }
                    }
                    Who::Account { name, .. } => Intent::SignIn { name: name.clone(), password },
                    Who::Typed(name) => Intent::SignIn { name: name.clone(), password },
                };
                (state.checking, state.lines) = (true, Vec::new());
                vec![intent]
            }
            Page::NewPassword { name, ticket, new, again, lines, checking, .. } => {
                if !new.same(again) {
                    new.clear();
                    again.clear();
                    *lines = vec![wrong("The two passwords are not the same.")];
                    self.focus = Some(Control::Field(Field::New));
                    self.spoken.push(Speak::Lines);
                    return Vec::new();
                }
                again.clear();
                (*checking, *lines) = (true, Vec::new());
                vec![Intent::NewPassword {
                    name: name.clone(),
                    ticket: ticket.clone(),
                    new: Password(new.take()),
                }]
            }
            Page::ChangePassword { name, fields, lines, checking, .. } => {
                if !fields[1].same(&fields[2]) {
                    fields[1].clear();
                    fields[2].clear();
                    *lines = vec![wrong("The two new passwords are not the same.")];
                    self.focus = Some(Control::Field(Field::New));
                    self.spoken.push(Speak::Lines);
                    return Vec::new();
                }
                fields[2].clear();
                (*checking, *lines) = (true, Vec::new());
                let (current, new) = (Password(fields[0].take()), Password(fields[1].take()));
                vec![Intent::ChangePassword { name: name.clone(), current, new }]
            }
            Page::PowerCheck { item, administrator, lines, checking, .. } => {
                let administrator = match administrator {
                    Some((name, _)) if name.is_empty() => {
                        self.focus = Some(Control::Field(Field::AdministratorName));
                        return Vec::new();
                    }
                    Some((name, password)) => Some((name.clone(), Password(password.take()))),
                    None => None,
                };
                (*checking, *lines) = (administrator.is_some(), Vec::new());
                vec![Intent::PowerConfirmed { item: *item, administrator }]
            }
            Page::Prompt(prompt) => {
                let id = prompt.asked.id;
                let answer = match &prompt.asked.what {
                    What::Password { .. } | What::Files { .. } => {
                        Answer::Password(Password(prompt.password.take()))
                    }
                    What::Verify { .. } => {
                        (prompt.checking, prompt.lines) = (true, Vec::new());
                        Answer::Password(Password(prompt.password.take()))
                    }
                    What::Drive(drive) => {
                        prompt.lines.clear();
                        if let Some(why) = prompt.way.unready(&prompt.password) {
                            // What is wrong with a group stands there already.
                            if prompt.way.wrong(&prompt.password).is_none() && !why.is_empty() {
                                prompt.lines.push(wrong(&why));
                            }
                            self.focus = Some(Control::Field(prompt.way.field()));
                            self.spoken.push(Speak::Lines);
                            return Vec::new();
                        }
                        self.drive_way = Some((drive.name.clone(), prompt.way));
                        let keep = prompt.way.keeps(drive);
                        Answer::DriveKey { key: Password(prompt.password.take()), keep }
                    }
                    What::Choose { .. } | What::Unfinished { .. } => return Vec::new(),
                };
                vec![Intent::Prompted { id, answer }]
            }
            Page::People | Page::Secure { .. } | Page::Note { .. } => Vec::new(),
        }
    }

    /// The control `control` chosen: clicked, or Enter or Space on it.
    fn activate(&mut self, control: Control) -> Vec<Intent> {
        match control {
            Control::Tile(at) => {
                let Some(tile) = self.tiles.get(at) else { return Vec::new() };
                let who = self.account(&tile.name, tile.signed_in);
                let session = tile.signed_in;
                self.show(Page::Panel(panel(who, true)));
                vec![Intent::Choose(session)]
            }
            Control::TilesBefore => {
                self.first = self.first.saturating_sub(TILES_SHOWN);
                Vec::new()
            }
            Control::TilesAfter => {
                if self.first + TILES_SHOWN < self.tiles.len() {
                    self.first += TILES_SHOWN;
                }
                Vec::new()
            }
            Control::Field(_) => Vec::new(),
            Control::Go => self.submit(),
            Control::Keep => {
                if let Page::Prompt(prompt) = &mut self.page {
                    prompt.way.tick();
                    self.spoken.push(Speak::Focus(Control::Keep));
                }
                Vec::new()
            }
            Control::Button(button) => self.button(button),
            Control::Aids => {
                (self.aids_open, self.power_open) = (!self.aids_open, false);
                Vec::new()
            }
            Control::Aid(aid) => {
                let on = !self.aids[aid.index()];
                self.aids[aid.index()] = on;
                vec![Intent::Aid(aid, on)]
            }
            // The corner says the battery's words while it has the focus.
            Control::Layout | Control::Battery => Vec::new(),
            Control::Power => {
                (self.power_open, self.aids_open) = (!self.power_open, false);
                Vec::new()
            }
            Control::Sleep => {
                self.power_open = false;
                vec![Intent::Sleep]
            }
            Control::PowerItem(item) => {
                self.power_open = false;
                vec![Intent::Power(item)]
            }
        }
    }

    /// The button `button` pressed.
    fn button(&mut self, button: Button) -> Vec<Intent> {
        if let Button::UseSecurityKey | Button::UseYourPassword = button {
            self.change_way();
            return Vec::new();
        }
        if let Page::Prompt(prompt) = &mut self.page {
            let id = prompt.asked.id;
            let answer = match button {
                Button::Allow | Button::Confirm | Button::Unlock => return self.submit(),
                Button::UseRecoveryKey | Button::UsePassword => {
                    prompt.way.change();
                    prompt.password.clear();
                    prompt.lines.clear();
                    let field = Control::Field(prompt.way.field());
                    self.set_focus(Some(field));
                    return Vec::new();
                }
                Button::ShowAll => {
                    prompt.all_shown = true;
                    self.spoken.push(Speak::Page);
                    return Vec::new();
                }
                Button::AllowOnce => Answer::Chose(Choice::Once),
                Button::AlwaysAllow | Button::Yes => Answer::Chose(Choice::Always),
                Button::DontAllow | Button::No => Answer::Chose(Choice::Never),
                Button::StopAnd(_) => Answer::Unfinished(Then::Stop),
                Button::WhenDone(_) => Answer::Unfinished(Then::WhenDone),
                Button::Cancel | Button::Stay => Answer::Canceled,
                _ => return Vec::new(),
            };
            return vec![Intent::Prompted { id, answer }];
        }
        match button {
            Button::Back | Button::Cancel if matches!(self.page, Page::PowerCheck { .. }) => {
                self.people_screen();
                Vec::new()
            }
            Button::Back => {
                self.people_screen();
                Vec::new()
            }
            Button::SwitchUser if matches!(self.page, Page::Secure { .. }) => vec![Intent::Switch],
            Button::SwitchUser => {
                self.people_screen();
                vec![Intent::Choose(None)]
            }
            Button::SignIn | Button::Unlock | Button::ShutDown | Button::Restart => self.submit(),
            Button::AskForTime => match &mut self.page {
                Page::Panel(PanelState {
                    who: Who::Account { session: Some(number), .. },
                    time_up: Some(TimeUp { asked: false, .. }),
                    checking,
                    lines,
                    ..
                }) if !*checking => {
                    (*checking, *lines) = (true, Vec::new());
                    vec![Intent::AskTime { number: *number }]
                }
                _ => Vec::new(),
            },
            Button::ChangePassword if matches!(self.page, Page::ChangePassword { .. }) => {
                self.submit()
            }
            Button::ChangePassword => {
                let Page::Secure { name, .. } = &self.page else { return Vec::new() };
                let name = name.clone();
                let shown = self.shown_of(&name);
                self.show(Page::ChangePassword {
                    name,
                    shown,
                    fields: [Secret::new(), Secret::new(), Secret::new()],
                    lines: Vec::new(),
                    checking: false,
                });
                Vec::new()
            }
            Button::Lock => vec![Intent::Lock],
            Button::SignOut => vec![Intent::SignOut],
            Button::Cancel => match &self.page {
                Page::ChangePassword { name, .. } => {
                    let name = name.clone();
                    self.secure_screen(&name);
                    Vec::new()
                }
                _ => vec![Intent::Cancel],
            },
            Button::TryAgain => {
                let Page::Note { try_again: Some(name), .. } = &self.page else {
                    return Vec::new();
                };
                let who = self.account(&name.clone(), None);
                self.show(Page::Panel(panel(who, true)));
                Vec::new()
            }
            // A prompt's buttons, which only a prompt's page shows.
            Button::Allow
            | Button::AllowOnce
            | Button::AlwaysAllow
            | Button::DontAllow
            | Button::Yes
            | Button::No
            | Button::Confirm
            | Button::ShowAll
            | Button::UseRecoveryKey
            | Button::UsePassword
            | Button::UsePassphrase
            | Button::UseSecurityKey
            | Button::UseYourPassword
            | Button::Show
            | Button::Hide
            | Button::StopAnd(_)
            | Button::Stay
            | Button::WhenDone(_) => Vec::new(),
        }
    }
}

/// A program's file name as a prompt names it: `terminal` is
/// `Terminal`; one authd could not read is `A program`.
fn program_shown(name: &str) -> String {
    let Some(name) = known(name) else { return "A program".to_owned() };
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// A program's file name, unless authd could not read it (`?`).
fn known(name: &str) -> Option<&str> {
    Some(name).filter(|name| !name.is_empty() && *name != "?")
}

/// The command line `shown` as a prompt shows it: on one line, cut to
/// fit, until Show all.
fn command_view(shown: &str, all_shown: bool) -> Command {
    if all_shown || shown.chars().count() <= COMMAND_LINE_MOST {
        return Command { shown: shown.to_owned(), cut: false };
    }
    let mut cut: String = shown.chars().take(COMMAND_LINE_MOST - 1).collect();
    cut.push('…');
    Command { shown: cut, cut: true }
}

fn panel(who: Who, back: bool) -> PanelState {
    PanelState {
        who,
        password: Secret::new(),
        by_key: ByKey::No,
        lines: Vec::new(),
        checking: false,
        wait: None,
        back,
        time_up: None,
    }
}

/// What a proof for the panel of `who` is for.
fn key_for(who: &Who) -> KeyFor {
    match who {
        Who::Account { session: Some(number), .. } => KeyFor::Unlock(*number),
        Who::Account { name, .. } | Who::Typed(name) => KeyFor::SignIn(name.clone()),
    }
}

/// The words over the field of a prompt for `name`'s yes.
fn to_allow(name: &str, by_key: ByKey) -> String {
    match by_key {
        ByKey::No => format!("Type {name}'s password to allow it."),
        ByKey::Pin | ByKey::Asked => {
            format!("Type the PIN of {name}'s security key to allow it.")
        }
    }
}

fn wrong(words: &str) -> Line {
    Line { mark: Mark::Wrong, words: words.to_owned() }
}

fn plain(words: &str) -> Line {
    Line { mark: Mark::Plain, words: words.to_owned() }
}

fn hidden(field: Field, secret: &Secret) -> FieldView {
    FieldView { field, text: FieldText::Hidden(secret.chars()) }
}

/// A tile's words: its full name, or else its account's.
fn shown(tile: &Tile) -> String {
    if tile.full_name.is_empty() { tile.name.clone() } else { tile.full_name.clone() }
}

#[cfg(test)]
mod tests {
    use accounts::security_keys::words;
    use display::screen_link::Behind;

    use super::*;
    use crate::drive_key::Drive;

    fn tile(name: &str, full: &str, signed_in: Option<Number>) -> Tile {
        Tile {
            name: name.into(),
            full_name: full.into(),
            picture: false,
            signed_in,
            guest: false,
            open: false,
            key: false,
        }
    }

    fn two() -> Ui {
        let mut ui = Ui::new(true, false, "EN".into());
        ui.set_tiles(vec![tile("ana", "Ana Lima", None), tile("ben", "", Some(41))]);
        ui
    }

    fn typed(ui: &mut Ui, text: &str) {
        for c in text.chars() {
            assert_eq!(ui.press(Press::Char(c), 0), []);
        }
    }

    fn password_prompt(id: u64, shown: &str) -> Asked {
        Asked {
            id: Key::Authd(id),
            session: 40,
            what: What::Password {
                name: "ana".into(),
                asker: "elevate".into(),
                app: "terminal".into(),
                bundle: String::new(),
                shown: shown.into(),
                named: None,
                by_key: false,
            },
        }
    }

    fn question(id: u64, question: Question) -> Asked {
        Asked {
            id: Key::Authd(id),
            session: 40,
            what: What::Choose {
                name: "ana".into(),
                question,
                text: "Notes asks to: use your documents folder".into(),
            },
        }
    }

    fn prompt_view(ui: &Ui) -> Prompt {
        match ui.view(0, "", "").page {
            PageView::Prompt(prompt) => prompt,
            page => panic!("{page:?}"),
        }
    }

    #[test]
    fn a_password_prompt_names_the_program_and_gives_what_is_typed() {
        let mut ui = two();
        ui.prompt_screen(&password_prompt(7, "/system/commands/service restart sshd"), false);
        assert_eq!(ui.prompt_shown(), Some(Key::Authd(7)));
        assert_eq!(ui.shown(), "the prompt of session 40");
        assert!(ui.on_secure());
        let view = prompt_view(&ui);
        assert_eq!(view.heading, "Terminal wants to run a command as administrator");
        assert_eq!(view.asked_by.as_deref(), Some("Asked by elevate, started in Terminal by ana"));
        assert_eq!(view.words, "Type ana's password to allow it.");
        assert_eq!(view.choices, [Button::Allow, Button::Cancel]);
        assert_eq!(ui.focus, Some(Control::Field(Field::Password)));
        typed(&mut ui, "s3cret");
        // Shown again, as the loop does each time: what is typed stays.
        ui.prompt_screen(&password_prompt(7, "/system/commands/service restart sshd"), false);
        let view = prompt_view(&ui);
        assert_eq!(view.password.unwrap().text, FieldText::Hidden(6));
        let given = ui.press(Press::Enter, 0);
        let [Intent::Prompted { id: Key::Authd(7), answer: Answer::Password(password) }] =
            &given[..]
        else {
            panic!("{given:?}");
        };
        assert_eq!(*password, Password::from(b"s3cret".to_vec()));
        assert!(!format!("{given:?}").contains("s3cret"));
    }

    #[test]
    fn a_prompt_about_files_says_what_authd_wrote_and_takes_a_password() {
        let mut ui = two();
        let work = accounts::request::FileWork {
            heading: "Copy 2 files into the system's settings?".into(),
            files: vec!["fonts.conf, 3 KB".into(), "local.conf, 1 KB".into()],
            places: vec!["from Downloads to /system/settings/fonts".into()],
            warnings: vec!["This changes how Dukovo works for everyone here.".into()],
        };
        let asked = |id, again| Asked {
            id: Key::Authd(id),
            session: 40,
            what: What::Files { name: "ana".into(), again, work: work.clone(), by_key: false },
        };
        ui.prompt_screen(&asked(7, false), false);
        let view = prompt_view(&ui);
        assert_eq!(view.heading, work.heading);
        let files = view.files.unwrap();
        assert_eq!((&files.names, &files.places), (&work.files, &work.places));
        assert_eq!(files.warnings, work.warnings);
        assert_eq!(view.words, "Type ana's password to allow it.");
        assert_eq!(
            (view.choices.as_slice(), view.lines.len()),
            (&[Button::Allow, Button::Cancel][..], 0)
        );
        assert_eq!(ui.focus, Some(Control::Field(Field::Password)));
        typed(&mut ui, "s3cret");
        assert_eq!(
            ui.press(Press::Enter, 0),
            [Intent::Prompted {
                id: Key::Authd(7),
                answer: Answer::Password(Password::from(b"s3cret".to_vec())),
            }]
        );
        // The next one, after a wrong password, says so, and keeps nothing
        // of what was typed.
        ui.prompt_screen(&asked(8, true), false);
        let view = prompt_view(&ui);
        assert_eq!(view.lines, [wrong("That password is not right.")]);
        assert_eq!(view.password.unwrap().text, FieldText::Hidden(0));
        assert_eq!(
            ui.press(Press::Escape, 0),
            [Intent::Prompted { id: Key::Authd(8), answer: Answer::Canceled }]
        );
    }

    #[test]
    fn a_locked_drive_takes_its_password_or_its_recovery_key() {
        let mut ui = two();
        let asked = |id, again| Asked {
            id: Key::Authd(id),
            session: 40,
            what: What::Drive(Drive {
                person: "ana".into(),
                again,
                lock: DriveLock::Either,
                keeps: true,
                name: "Old laptop".into(),
                about: "465 GB, locked with BitLocker.".into(),
            }),
        };
        let given = |id, key: &str, keep| {
            let answer = Answer::DriveKey { key: Password::from(key.as_bytes().to_vec()), keep };
            [Intent::Prompted { id: Key::Authd(id), answer }]
        };
        ui.prompt_screen(&asked(7, false), false);
        let view = prompt_view(&ui);
        assert_eq!((view.heading.as_str(), view.lines.len()), ("Unlock Old laptop", 0));
        assert_eq!(view.words, "465 GB, locked with BitLocker.");
        // Nothing typed is nothing to try.
        assert_eq!(ui.press(Press::Enter, 0), []);
        typed(&mut ui, "s3 cret");
        assert_eq!(ui.click(Control::Button(Button::Unlock)), given(7, "s3 cret", true));

        // The recovery key: what was typed of the password goes.
        ui.prompt_screen(&asked(8, false), false);
        typed(&mut ui, "s3cret");
        assert_eq!(ui.click(Control::Keep), []);
        assert_eq!(ui.click(Control::Button(Button::UseRecoveryKey)), []);
        assert_eq!(ui.focus, Some(Control::Field(Field::RecoveryKey)));
        let view = prompt_view(&ui);
        assert_eq!(view.password.unwrap().text, FieldText::Hidden(0));
        let under = view.key.unwrap();
        assert_eq!((under.keep, under.instead), (Some(false), Some(Button::UsePassword)));
        typed(&mut ui, "660000-660001");
        assert!(prompt_view(&ui).lines[0].words.starts_with("Group 2 "));
        assert_eq!(ui.press(Press::Enter, 0), []);
        assert_eq!(prompt_view(&ui).lines.len(), 1);
        ui.press(Press::Backspace, 0);
        assert_eq!(prompt_view(&ui).lines, []);
        assert_eq!(ui.press(Press::Enter, 0), []);
        assert!(prompt_view(&ui).lines[0].words.contains("has 48 digits"));
        typed(&mut ui, "0");
        typed(&mut ui, &"660000".repeat(6));
        assert_eq!(ui.press(Press::Enter, 0), given(8, &"660000".repeat(8), false));

        // It is asked again as it was given, and another drive as at first.
        ui.prompt_screen(&asked(9, true), false);
        let view = prompt_view(&ui);
        assert_eq!(view.lines, [wrong("That recovery key does not open this drive.")]);
        assert_eq!(view.key.unwrap().keep, Some(false));
        let canceled = Intent::Prompted { id: Key::Authd(9), answer: Answer::Canceled };
        assert_eq!(ui.press(Press::Escape, 0), [canceled]);
        ui.prompt_screen(&asked(10, false), false);
        assert_eq!(prompt_view(&ui).key.unwrap().instead, Some(Button::UseRecoveryKey));
    }

    #[test]
    fn running_work_asks_whether_to_leave_and_starts_on_leaving_when_it_is_done() {
        use file_work::allow::{Doing, Running};
        use session_screens::view::Leaving;
        let mut ui = two();
        let running = |percent| Running {
            doing: Doing::Copying,
            count: 214,
            left_s: Some(110),
            percent: Some(percent),
            more: 0,
        };
        let asked = |percent| Asked {
            id: Key::Unfinished(40),
            session: 40,
            what: What::Unfinished { running: running(percent), leaving: Leaving::SignOut },
        };
        let answered = |answer| [Intent::Prompted { id: Key::Unfinished(40), answer }];
        ui.prompt_screen(&asked(64), false);
        let PageView::Unfinished(view) = ui.view(0, "", "").page else { panic!() };
        assert_eq!(view.heading, "Copying 214 files is not finished");
        assert_eq!(view.percent, Some(64));
        assert_eq!(ui.focus, Some(Control::Button(Button::WhenDone(Leaving::SignOut))));
        typed(&mut ui, "x");
        assert_eq!(ui.press(Press::Enter, 0), answered(Answer::Unfinished(Then::WhenDone)));
        // What it says keeps up with the work, and the focus stays.
        ui.press(Press::Left, 0);
        assert_eq!(ui.focus, Some(Control::Button(Button::Stay)));
        ui.take_spoken();
        ui.prompt_changed(&asked(65));
        let PageView::Unfinished(view) = ui.view(0, "", "").page else { panic!() };
        assert_eq!(view.percent, Some(65));
        assert_eq!(ui.focus, Some(Control::Button(Button::Stay)));
        assert!(ui.take_spoken().is_empty());
        assert_eq!(ui.press(Press::Enter, 0), answered(Answer::Canceled));
        assert_eq!(
            ui.click(Control::Button(Button::StopAnd(Leaving::SignOut))),
            answered(Answer::Unfinished(Then::Stop))
        );
        assert_eq!(ui.press(Press::Escape, 0), answered(Answer::Canceled));
    }

    /// A prompt of an app authd started, which the window server named
    /// `Disks`.
    fn named_prompt(client: Option<Behind>) -> Asked {
        let mut asked = password_prompt(7, "ls");
        if let What::Password { app, asker, named, .. } = &mut asked.what {
            (*app, *asker) = ("?".into(), "elevate".into());
            *named = Some(Named { app: "disks".into(), client });
        }
        asked
    }

    #[test]
    fn a_prompt_names_the_client_that_may_be_behind_it() {
        let mut ui = two();
        let behind =
            Behind { name: "Terminal's client".into(), command: "Repair Disk".into(), ago: 7200 };
        ui.prompt_screen(&named_prompt(Some(behind)), false);
        let view = prompt_view(&ui);
        assert_eq!(view.heading, "Disks wants to run a command as administrator");
        assert_eq!(view.asked_by.as_deref(), Some("Asked by elevate, started in Disks by ana"));
        let words = "Terminal's client ran Repair Disk in Disks 2 hours ago. This may be its \
                     request.";
        assert_eq!(view.lines, [Line { mark: Mark::Warning, words: words.into() }]);
    }

    #[test]
    fn a_named_app_stands_for_a_program_only_where_none_is_known() {
        let mut ui = two();
        ui.prompt_screen(&named_prompt(None), false);
        let view = prompt_view(&ui);
        assert_eq!(view.heading, "Disks wants to run a command as administrator");
        assert_eq!(view.lines, []);
        // Started in a terminal, the prompt names that.
        let mut asked = named_prompt(None);
        asked.id = Key::Authd(8);
        if let What::Password { app, .. } = &mut asked.what {
            *app = "terminal".into();
        }
        ui.prompt_screen(&asked, false);
        assert_eq!(prompt_view(&ui).heading, "Terminal wants to run a command as administrator");
    }

    #[test]
    fn a_prompt_that_waits_leaves_nothing_to_choose() {
        let mut ui = two();
        ui.secure_screen("ana");
        ui.wait_screen(true);
        assert_eq!(ui.shown(), "the note ``");
        assert_eq!(ui.press(Press::Enter, 0), []);
        assert_eq!(ui.prompt_shown(), None);
    }

    #[test]
    fn a_long_command_is_cut_until_show_all() {
        let mut ui = two();
        let long = format!("/system/commands/user add {}", "x".repeat(60));
        ui.prompt_screen(&password_prompt(7, &long), false);
        let command = prompt_view(&ui).command.unwrap();
        assert!(command.cut);
        assert_eq!(command.shown.chars().count(), COMMAND_LINE_MOST);
        assert!(command.shown.ends_with('…'));
        assert_eq!(ui.click(Control::Button(Button::ShowAll)), []);
        let command = prompt_view(&ui).command.unwrap();
        assert_eq!((command.shown.as_str(), command.cut), (long.as_str(), false));
        // An unlock has no command, and an unknown program is named so.
        let mut unlock = password_prompt(8, "");
        if let What::Password { app, asker, .. } = &mut unlock.what {
            (*app, *asker) = ("?".into(), "?".into());
        }
        ui.prompt_screen(&unlock, false);
        let view = prompt_view(&ui);
        assert_eq!(view.heading, "A program asks for ana's password");
        assert_eq!((view.command, view.asked_by), (None, None));
    }

    #[test]
    fn an_apps_question_starts_on_the_safe_answer_and_escape_cancels() {
        let mut ui = two();
        ui.prompt_screen(&question(9, Question::Warning), false);
        let view = prompt_view(&ui);
        assert!(view.warning);
        assert_eq!(view.choices, [Button::AllowOnce, Button::AlwaysAllow, Button::DontAllow]);
        assert_eq!(ui.focus, Some(Control::Button(Button::DontAllow)));
        // Typing does nothing where there is no field.
        typed(&mut ui, "x");
        assert_eq!(
            ui.press(Press::Enter, 0),
            [Intent::Prompted { id: Key::Authd(9), answer: Answer::Chose(Choice::Never) }]
        );
        assert_eq!(
            ui.click(Control::Button(Button::AllowOnce)),
            [Intent::Prompted { id: Key::Authd(9), answer: Answer::Chose(Choice::Once) }]
        );
        assert_eq!(
            ui.press(Press::Escape, 0),
            [Intent::Prompted { id: Key::Authd(9), answer: Answer::Canceled }]
        );
        ui.prompt_screen(&question(11, Question::Opener), false);
        assert_eq!(prompt_view(&ui).choices, [Button::Yes, Button::No]);
        assert_eq!(ui.focus, Some(Control::Button(Button::No)));
        ui.prompt_screen(&question(10, Question::Grant), false);
        assert_eq!(ui.focus, Some(Control::Button(Button::No)));
        assert_eq!(
            ui.click(Control::Button(Button::Yes)),
            [Intent::Prompted { id: Key::Authd(10), answer: Answer::Chose(Choice::Always) }]
        );
    }

    fn confirming() -> Asked {
        Asked {
            id: Key::Verify(40, 3),
            session: 40,
            what: What::Verify {
                name: "ana".into(),
                app: "notes".into(),
                words: "Show the saved passwords".into(),
                bundle: Some("org.example.notes".into()),
                within_ms: 60_000,
            },
        }
    }

    #[test]
    fn a_confirming_asks_the_persons_password_and_waits_for_authds_check() {
        let mut ui = two();
        ui.prompt_screen(&confirming(), false);
        assert_eq!(ui.prompt_shown(), Some(Key::Verify(40, 3)));
        let view = prompt_view(&ui);
        assert_eq!(view.heading, "Notes wants to make sure it's you");
        assert_eq!(view.asked_by.as_deref(), Some("\u{201c}Show the saved passwords\u{201d}"));
        assert_eq!(view.words, "Type ana's password to confirm.");
        assert_eq!(view.choices, [Button::Confirm, Button::Cancel]);
        assert_eq!(ui.focus, Some(Control::Field(Field::Password)));
        typed(&mut ui, "s3cret");
        let given = ui.click(Control::Button(Button::Confirm));
        let [Intent::Prompted { id: Key::Verify(40, 3), answer: Answer::Password(password) }] =
            &given[..]
        else {
            panic!("{given:?}");
        };
        assert_eq!(*password, Password::from(b"s3cret".to_vec()));
        assert_eq!(ui.checking(), Some(Checking::Verify(Key::Verify(40, 3))));
        assert!(prompt_view(&ui).checking);
        // While authd checks, nothing more is given, and no cancel.
        assert_eq!(ui.press(Press::Enter, 0), []);
        assert_eq!(ui.press(Press::Escape, 0), []);
        ui.failed("That password is not right.");
        assert_eq!(ui.checking(), None);
        let view = prompt_view(&ui);
        assert_eq!(view.lines, [wrong("That password is not right.")]);
        assert_eq!(view.password.unwrap().text, FieldText::Hidden(0));
        assert_eq!(
            ui.press(Press::Escape, 0),
            [Intent::Prompted { id: Key::Verify(40, 3), answer: Answer::Canceled }]
        );
    }

    #[test]
    fn the_secure_key_clears_a_prompts_field_and_lets_it_be_typed_when_required() {
        let mut ui = Ui::new(true, true, "EN".into());
        // Opened by itself, a prompt takes nothing until the key.
        ui.prompt_screen(&password_prompt(7, "ls"), false);
        typed(&mut ui, "ab");
        assert_eq!(prompt_view(&ui).password.unwrap().text, FieldText::Hidden(0));
        ui.secure_key(0);
        typed(&mut ui, "ab");
        assert_eq!(prompt_view(&ui).password.unwrap().text, FieldText::Hidden(2));
        ui.secure_key(0);
        assert_eq!(prompt_view(&ui).password.unwrap().text, FieldText::Hidden(0));
        // One the key brought takes what is typed at once.
        let mut ui = Ui::new(true, true, "EN".into());
        ui.prompt_screen(&password_prompt(8, "ls"), true);
        typed(&mut ui, "ab");
        assert_eq!(prompt_view(&ui).password.unwrap().text, FieldText::Hidden(2));
    }

    #[test]
    fn a_tile_opens_its_panel_and_the_password_signs_in() {
        let mut ui = two();
        assert_eq!(ui.focus, Some(Control::Tile(0)));
        assert_eq!(ui.press(Press::Enter, 0), [Intent::Choose(None)]);
        assert_eq!(ui.focus, Some(Control::Field(Field::Password)));
        typed(&mut ui, "pässword");
        let PageView::Panel(panel) = ui.view(0, "", "").page else { panic!() };
        assert_eq!(
            panel.password,
            Entry::Field(FieldView { field: Field::Password, text: FieldText::Hidden(8) })
        );
        assert_eq!(panel.purpose, Purpose::SignIn);
        let intents = ui.press(Press::Enter, 0);
        assert_eq!(
            intents,
            [Intent::SignIn {
                name: "ana".into(),
                password: Password::from("pässword".as_bytes().to_vec())
            }]
        );
        // The field waits for authd's answer.
        typed(&mut ui, "x");
        assert_eq!(ui.press(Press::Enter, 0), []);
        let PageView::Panel(panel) = ui.view(0, "", "").page else { panic!() };
        assert!(panel.checking);
        assert_eq!(
            panel.password,
            Entry::Field(FieldView { field: Field::Password, text: FieldText::Hidden(0) })
        );
    }

    #[test]
    fn a_signed_in_tile_unlocks_its_session() {
        let mut ui = two();
        ui.press(Press::Right, 0);
        assert_eq!(ui.press(Press::Enter, 0), [Intent::Choose(Some(41))]);
        typed(&mut ui, "pw");
        assert_eq!(
            ui.press(Press::Enter, 0),
            [Intent::Unlock { number: 41, password: Password::from(b"pw".to_vec()) }]
        );
    }

    #[test]
    fn a_wrong_password_waits_and_counts_down() {
        let mut ui = two();
        ui.press(Press::Enter, 0);
        typed(&mut ui, "nope");
        ui.press(Press::Enter, 0);
        ui.refused(ScreenRefusal::Wrong { wait_s: 4, tries: 4 }, 10 * SECOND);
        let PageView::Panel(panel) = ui.view(10 * SECOND + 1, "", "").page else { panic!() };
        assert_eq!(panel.lines[0], wrong("That password is not right."));
        assert_eq!(panel.lines[1].words, "Wait 4 seconds: 4 wrong tries.");
        assert!(panel.checking);
        let PageView::Panel(panel) = ui.view(13 * SECOND, "", "").page else { panic!() };
        assert_eq!(panel.lines[1].words, "Wait 1 second: 4 wrong tries.");
        typed(&mut ui, "x");
        assert_eq!(ui.due(), Some(14 * SECOND));
        assert!(ui.tick(14 * SECOND));
        typed(&mut ui, "yes");
        assert_eq!(
            ui.press(Press::Enter, 14 * SECOND),
            [Intent::SignIn { name: "ana".into(), password: Password::from(b"yes".to_vec()) }]
        );
    }

    /// The two people, Ana of whom signs in with a security key too.
    fn with_a_key(signed_in: Option<Number>) -> Ui {
        let mut ui = two();
        let ana = Tile { key: true, ..tile("ana", "Ana Lima", signed_in) };
        ui.set_tiles(vec![ana, tile("rui", "", None)]);
        ui
    }

    fn panel_view(ui: &Ui) -> Panel {
        match ui.view(0, "", "").page {
            PageView::Panel(panel) => panel,
            page => panic!("{page:?}"),
        }
    }

    fn ticket() -> Password {
        Password::from(b"key-ticket:x".to_vec())
    }

    #[test]
    fn only_the_person_who_has_a_key_is_offered_it() {
        let mut ui = with_a_key(None);
        ui.click(Control::Tile(0));
        assert_eq!(panel_view(&ui).other_way, Some(Button::UseSecurityKey));
        ui.press(Press::Escape, 0);
        ui.click(Control::Tile(1));
        assert_eq!(panel_view(&ui).other_way, None);
        // An account whose password is empty has its button alone.
        let ana = Tile { key: true, open: true, ..tile("ana", "Ana Lima", None) };
        ui.set_tiles(vec![ana, tile("rui", "", None)]);
        ui.click(Control::Tile(0));
        assert_eq!(panel_view(&ui).other_way, None);
        // Where the name is typed, every name is offered it, or none.
        for (key, way) in [(false, None), (true, Some(Button::UseSecurityKey))] {
            let mut ui = Ui::new(false, false, "EN".into());
            ui.set_tiles(vec![Tile { key, ..tile("ana", "Ana Lima", None) }]);
            typed(&mut ui, "nobody");
            assert_eq!(panel_view(&ui).other_way, way);
        }
    }

    #[test]
    fn a_key_signs_in_by_its_pin_and_authds_ticket() {
        let mut ui = with_a_key(None);
        ui.click(Control::Tile(0));
        typed(&mut ui, "half a password");
        ui.take_spoken();
        ui.click(Control::Button(Button::UseSecurityKey));
        let view = panel_view(&ui);
        assert_eq!(view.password, Entry::Field(hidden(Field::KeyPin, &Secret::new())));
        assert_eq!(view.lines[0].words, words::FINGER);
        assert_eq!(view.other_way, Some(Button::UseYourPassword));
        let pin = Control::Field(Field::KeyPin);
        assert!(ui.take_spoken().ends_with(&[Speak::Focus(pin), Speak::Lines]));
        typed(&mut ui, "1234");
        let what = KeyFor::SignIn("ana".into());
        let asked = ui.press(Press::Enter, 0);
        let given = Password::from(b"1234".to_vec());
        assert_eq!(asked, [Intent::AskKey { name: "ana".into(), what: what.clone(), pin: given }]);
        assert!(!format!("{asked:?}").contains("1234"));
        assert_eq!(panel_view(&ui).lines[0].words, words::TOUCH);
        assert_eq!(ui.take_spoken().last(), Some(&Speak::Lines));
        // While it blinks nothing is typed, and no answer of authd's to a
        // sign-in is waited for.
        assert_eq!((ui.asks_key(), ui.checking()), (Some(what.clone()), None));
        typed(&mut ui, "5");
        assert_eq!(ui.press(Press::Enter, 0), []);
        // Another's proof is not this one's.
        assert_eq!(ui.key_proved(&KeyFor::SignIn("rui".into()), ticket()), []);
        ui.key_refused(&KeyFor::Unlock(41), "No");
        assert!(ui.asks_key().is_some());
        let signs_in = Intent::SignIn { name: "ana".into(), password: ticket() };
        assert_eq!(ui.key_proved(&what, ticket()), [signs_in]);
        assert_eq!((ui.asks_key(), ui.checking()), (None, Some(Checking::SignIn("ana"))));
        // It is good once.
        assert_eq!(ui.key_proved(&what, ticket()), []);
    }

    #[test]
    fn a_key_that_proved_nothing_says_why_and_is_asked_again() {
        let mut ui = with_a_key(Some(41));
        ui.click(Control::Tile(0));
        ui.click(Control::Button(Button::UseSecurityKey));
        ui.press(Press::Enter, 0);
        let what = KeyFor::Unlock(41);
        assert_eq!(ui.asks_key(), Some(what.clone()));
        ui.key_refused(&what, "That PIN is wrong");
        let view = panel_view(&ui);
        assert_eq!(view.lines[0], wrong("That PIN is wrong."));
        assert!(!view.checking);
        typed(&mut ui, "1");
        ui.press(Press::Enter, 0);
        let unlocks = Intent::Unlock { number: 41, password: ticket() };
        assert_eq!(ui.key_proved(&what, ticket()), [unlocks]);
    }

    #[test]
    fn a_key_that_is_asked_is_left_by_escape_the_password_and_another_page() {
        let leaves = [
            (None, Some(Field::KeyPin)),
            (Some(Button::UseYourPassword), Some(Field::Password)),
            (Some(Button::Back), None),
        ];
        for (button, field) in leaves {
            let mut ui = with_a_key(None);
            ui.click(Control::Tile(0));
            ui.click(Control::Button(Button::UseSecurityKey));
            ui.press(Press::Enter, 0);
            let left = match button {
                Some(button) => ui.click(Control::Button(button)),
                None => ui.press(Press::Escape, 0),
            };
            assert_eq!(left, []);
            assert_eq!(ui.asks_key(), None);
            assert_eq!(ui.key_proved(&KeyFor::SignIn("ana".into()), ticket()), []);
            let Some(field) = field else { continue };
            assert_eq!(ui.focus, Some(Control::Field(field)));
            typed(&mut ui, "pw");
            let Entry::Field(shown) = panel_view(&ui).password else { panic!() };
            assert_eq!(shown, FieldView { field, text: FieldText::Hidden(2) });
        }
    }

    #[test]
    fn a_prompt_is_answered_with_a_key_where_authd_says_so() {
        let mut asked = password_prompt(7, "ls");
        let mut ui = two();
        ui.prompt_screen(&asked, false);
        assert_eq!(prompt_view(&ui).other_way, None);
        let What::Password { by_key, .. } = &mut asked.what else { panic!() };
        *by_key = true;
        asked.id = Key::Authd(8);
        ui.prompt_screen(&asked, false);
        assert_eq!(prompt_view(&ui).other_way, Some(Button::UseSecurityKey));
        ui.click(Control::Button(Button::UseSecurityKey));
        typed(&mut ui, "1234");
        let what = KeyFor::Prompt(Key::Authd(8));
        let pin = Password::from(b"1234".to_vec());
        let asks = Intent::AskKey { name: "ana".into(), what: what.clone(), pin };
        assert_eq!(ui.press(Press::Enter, 0), [asks]);
        let view = prompt_view(&ui);
        assert!(view.checking);
        assert_eq!(view.words, "Type the PIN of ana's security key to allow it.");
        let answers = |answer| Intent::Prompted { id: Key::Authd(8), answer };
        assert_eq!(ui.key_proved(&what, ticket()), [answers(Answer::Password(ticket()))]);
        // Escape leaves the key first, and then the prompt.
        asked.id = Key::Authd(9);
        ui.prompt_screen(&asked, false);
        ui.click(Control::Button(Button::UseSecurityKey));
        ui.press(Press::Enter, 0);
        assert_eq!(ui.press(Press::Escape, 0), []);
        let canceled = Intent::Prompted { id: Key::Authd(9), answer: Answer::Canceled };
        assert_eq!(ui.press(Press::Escape, 0), [canceled]);
    }

    #[test]
    fn a_password_to_change_is_typed_twice() {
        let mut ui = two();
        ui.press(Press::Enter, 0);
        typed(&mut ui, "old");
        ui.press(Press::Enter, 0);
        ui.refused(ScreenRefusal::ChangePassword(vec![1, 2, 3]), 0);
        assert_eq!(ui.focus, Some(Control::Field(Field::New)));
        typed(&mut ui, "new one");
        ui.press(Press::Tab, 0);
        typed(&mut ui, "new two");
        assert_eq!(ui.press(Press::Enter, 0), []);
        let PageView::NewPassword(page) = ui.view(0, "", "").page else { panic!() };
        assert_eq!(page.lines, [wrong("The two passwords are not the same.")]);
        assert_eq!(page.new.text, FieldText::Hidden(0));
        typed(&mut ui, "new one");
        ui.press(Press::Tab, 0);
        typed(&mut ui, "new one");
        assert_eq!(
            ui.press(Press::Enter, 0),
            [Intent::NewPassword {
                name: "ana".into(),
                ticket: vec![1, 2, 3],
                new: Password::from(b"new one".to_vec())
            }]
        );
    }

    #[test]
    fn the_secure_key_clears_the_field_and_says_whose_screen_it_is() {
        let mut ui = two();
        ui.press(Press::Enter, 0);
        typed(&mut ui, "half");
        ui.secure_key(5 * SECOND);
        let view = ui.view(5 * SECOND, "", "");
        assert_eq!(view.notice.as_deref(), Some("This is the system's own screen."));
        let PageView::Panel(panel) = view.page else { panic!() };
        assert_eq!(
            panel.password,
            Entry::Field(FieldView { field: Field::Password, text: FieldText::Hidden(0) })
        );
        assert!(ui.tick(8 * SECOND));
        assert_eq!(ui.view(8 * SECOND, "", "").notice, None);
    }

    #[test]
    fn with_the_secure_key_required_nothing_is_typed_until_it_is_pressed() {
        let mut ui = Ui::new(true, true, "EN".into());
        ui.set_tiles(vec![tile("ana", "", None)]);
        typed(&mut ui, "pw");
        assert_eq!(ui.press(Press::Enter, 0), []);
        let PageView::Panel(panel) = ui.view(0, "", "").page else { panic!() };
        assert!(panel.needs_secure_key && !panel.back);
        ui.secure_key(0);
        typed(&mut ui, "pw");
        assert_eq!(
            ui.press(Press::Enter, 0),
            [Intent::SignIn { name: "ana".into(), password: Password::from(b"pw".to_vec()) }]
        );
    }

    #[test]
    fn what_is_typed_is_shown_in_braille_by_its_number_of_characters() {
        let mut ui = two();
        ui.press(Press::Enter, 0);
        ui.take_spoken();
        typed(&mut ui, "pw");
        assert_eq!(ui.take_spoken(), [Speak::Typed, Speak::Typed]);
        let view = ui.view(0, "", "");
        let row = session_screens::spoken::control(&view, view.focus.unwrap());
        assert!(row.contains("2 characters") && !row.contains("pw"), "{row}");
        ui.press(Press::Backspace, 0);
        assert_eq!(ui.take_spoken(), [Speak::Typed]);
    }

    #[test]
    fn what_a_page_waits_for_is_known_until_it_is_answered_or_left() {
        let mut ui = two();
        assert_eq!(ui.checking(), None);
        ui.press(Press::Enter, 0);
        typed(&mut ui, "pw");
        ui.press(Press::Enter, 0);
        assert_eq!(ui.checking(), Some(Checking::SignIn("ana")));
        ui.refused(ScreenRefusal::Wrong { wait_s: 0, tries: 1 }, 0);
        assert_eq!(ui.checking(), None);
        // An unlock that the person leaves for the tiles is no longer
        // waited for.
        ui.lock_screen(41, "ben");
        typed(&mut ui, "pw");
        ui.press(Press::Enter, 0);
        assert_eq!(ui.checking(), Some(Checking::Unlock(41)));
        ui.people_screen();
        assert_eq!(ui.checking(), None);
    }

    #[test]
    fn the_person_who_asked_for_the_sign_in_finds_their_tile_chosen() {
        let mut ui = two();
        assert_eq!(ui.person_panel("ben"), Some(Some(41)));
        assert_eq!(ui.person(), Some("ben"));
        assert_eq!(ui.person_panel("ana"), Some(None));
        assert_eq!(ui.person_panel("cy"), None);
        assert_eq!(ui.person(), Some("ana"));
        // A list that is hidden names nobody.
        let mut hidden = Ui::new(false, false, "EN".into());
        hidden.set_tiles(vec![tile("ana", "", None)]);
        assert_eq!(hidden.person_panel("ana"), None);
    }

    #[test]
    fn the_secure_key_counts_until_the_screens_go_behind_a_session() {
        let mut ui = Ui::new(true, true, "EN".into());
        ui.set_tiles(vec![tile("ana", "", None)]);
        ui.secure_key(0);
        ui.secure_key_forgotten();
        typed(&mut ui, "pw");
        assert_eq!(ui.press(Press::Enter, 0), []);
        ui.secure_screen("ana");
        assert!(ui.on_secure());
        ui.people_screen();
        assert!(!ui.on_secure());
    }

    #[test]
    fn a_password_on_its_way_is_never_shown() {
        let password = Password::from(b"hunter2".to_vec());
        assert_eq!(format!("{password:?}"), "Password(..)");
        assert_eq!(password.take(), b"hunter2");
    }

    #[test]
    fn a_hidden_list_asks_for_the_name_first() {
        let mut ui = Ui::new(false, false, "EN".into());
        ui.set_tiles(vec![tile("ana", "Ana Lima", None)]);
        assert_eq!(ui.focus, Some(Control::Field(Field::Name)));
        assert_eq!(ui.press(Press::Enter, 0), []);
        typed(&mut ui, "anx");
        ui.press(Press::Backspace, 0);
        typed(&mut ui, "a");
        ui.press(Press::Tab, 0);
        typed(&mut ui, "pw");
        assert_eq!(
            ui.press(Press::Enter, 0),
            [Intent::SignIn { name: "ana".into(), password: Password::from(b"pw".to_vec()) }]
        );
        // Escape clears; there is nothing to go back to.
        ui.refused(ScreenRefusal::Wrong { wait_s: 0, tries: 1 }, 0);
        assert_eq!(ui.press(Press::Escape, 0), []);
        assert!(matches!(ui.page, Page::Panel(_)));
    }

    #[test]
    fn the_secure_screen_s_choices_and_escape() {
        let mut ui = two();
        ui.secure_screen("ana");
        let PageView::Secure(secure) = ui.view(0, "", "").page else { panic!() };
        assert_eq!(secure.signed_in_as.as_deref(), Some("Ana Lima (ana)"));
        assert_eq!(ui.press(Press::Enter, 0), [Intent::Lock]);
        ui.press(Press::Down, 0);
        assert_eq!(ui.press(Press::Enter, 0), [Intent::Switch]);
        assert_eq!(ui.press(Press::Escape, 0), [Intent::Cancel]);
        ui.press(Press::Down, 0);
        ui.press(Press::Down, 0);
        assert_eq!(ui.press(Press::Char(' '), 0), []);
        assert_eq!(ui.person(), Some("ana"));
        typed(&mut ui, "old");
        ui.press(Press::Tab, 0);
        typed(&mut ui, "new");
        ui.press(Press::Tab, 0);
        typed(&mut ui, "new");
        assert_eq!(
            ui.press(Press::Enter, 0),
            [Intent::ChangePassword {
                name: "ana".into(),
                current: Password::from(b"old".to_vec()),
                new: Password::from(b"new".to_vec())
            }]
        );
        ui.password_changed();
        assert_eq!(ui.view(0, "", "").notice.as_deref(), Some("The password is changed."));
    }

    #[test]
    fn the_power_menu_asks_and_a_check_takes_an_administrator() {
        let mut ui = two();
        assert_eq!(ui.click(Control::Power), []);
        assert!(ui.view(0, "", "").corners.power_menu);
        assert_eq!(ui.click(Control::Sleep), [Intent::Sleep]);
        assert!(!ui.view(0, "", "").corners.power_menu);
        assert_eq!(ui.click(Control::Power), []);
        assert_eq!(
            ui.click(Control::PowerItem(PowerItem::Restart)),
            [Intent::Power(PowerItem::Restart)]
        );
        ui.power_check_screen(
            PowerItem::Restart,
            "2 other people are signed in".into(),
            String::new(),
            Some(None),
        );
        assert_eq!(ui.focus, Some(Control::Field(Field::AdministratorName)));
        assert_eq!(ui.press(Press::Enter, 0), []);
        typed(&mut ui, "root");
        ui.press(Press::Tab, 0);
        typed(&mut ui, "pw");
        assert_eq!(
            ui.press(Press::Enter, 0),
            [Intent::PowerConfirmed {
                item: PowerItem::Restart,
                administrator: Some(("root".into(), Password::from(b"pw".to_vec()))),
            }]
        );
        ui.failed("That password is not right.");
        ui.power_check_screen(
            PowerItem::ShutDown,
            "Ana Lima is signed in".into(),
            String::new(),
            None,
        );
        assert_eq!(
            ui.click(Control::Button(Button::ShutDown)),
            [Intent::PowerConfirmed { item: PowerItem::ShutDown, administrator: None }]
        );
    }

    #[test]
    fn the_aids_menu_turns_each_on_and_off() {
        let mut ui = two();
        ui.click(Control::Aids);
        assert_eq!(ui.click(Control::Aid(Aid::Magnifier)), [Intent::Aid(Aid::Magnifier, true)]);
        assert!(ui.aids[Aid::Magnifier.index()]);
        assert_eq!(ui.click(Control::Aid(Aid::Magnifier)), [Intent::Aid(Aid::Magnifier, false)]);
        assert_eq!(ui.press(Press::Escape, 0), []);
        assert!(ui.view(0, "", "").corners.aids.is_none());
    }

    #[test]
    fn the_tiles_scroll_with_the_arrows() {
        let mut ui = Ui::new(true, false, "EN".into());
        ui.set_tiles((0..9).map(|n| tile(&format!("p{n}"), "", None)).collect());
        for _ in 0..7 {
            ui.press(Press::Right, 0);
        }
        assert_eq!(ui.focus, Some(Control::Tile(7)));
        assert_eq!(ui.first, 2);
        ui.press(Press::Right, 0);
        ui.press(Press::Right, 0);
        assert_eq!(ui.focus, Some(Control::Tile(8)));
        for _ in 0..8 {
            ui.press(Press::Left, 0);
        }
        assert_eq!((ui.focus, ui.first), (Some(Control::Tile(0)), 0));
    }

    #[test]
    fn the_lock_screen_shows_once_for_its_session_and_switch_user_goes_to_the_tiles() {
        let mut ui = two();
        ui.lock_screen(41, "ben");
        typed(&mut ui, "p");
        ui.lock_screen(41, "ben");
        let PageView::Panel(panel) = ui.view(0, "", "").page else { panic!() };
        assert_eq!(panel.purpose, Purpose::Unlock);
        assert_eq!(
            panel.password,
            Entry::Field(FieldView { field: Field::Password, text: FieldText::Hidden(1) })
        );
        assert_eq!(ui.click(Control::Button(Button::SwitchUser)), [Intent::Choose(None)]);
        assert!(matches!(ui.page, Page::People));
    }
}
