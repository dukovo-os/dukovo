// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a screen of the sign-in shows, as plain data: the page, the
//! corners, the clock and which control has the focus.
//!
//! sessiond(8) decides what shows and builds a [`View`]; [`crate::draw`]
//! turns it into pixels and says where each [`Control`] lies, and
//! [`crate::spoken`] says it for the screen reader. A password field's
//! view holds the number of characters typed and nothing else of them
//! ([`FieldText::Hidden`]). The order the focus moves in with Tab is
//! [`View::controls`], so that the keys, the pointer and the reader
//! agree on what the controls are.

use std::sync::Arc;

/// What a screen shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// The time, as the machine's time zone and hour cycle show it:
    /// `9:41`.
    pub time: String,
    /// The date: `Friday, December 11`.
    pub date: String,
    /// The page in the middle.
    pub page: Page,
    /// The corners at the bottom.
    pub corners: Corners,
    /// The control with the focus, which Enter and Space use.
    pub focus: Option<Control>,
    /// A line shown for a moment under the page: "This is the system's
    /// own screen." when the secure key is pressed at the sign-in.
    pub notice: Option<String>,
    /// The level shown for a moment over the screen, near its bottom:
    /// the brightness, the touchpad or the charger changed.
    pub level: Option<window_frame::level::Level>,
}

/// The page in the middle of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// The people on the machine, as tiles.
    People(People),
    /// A person's panel at the sign-in or the lock screen, or the name
    /// and password of a machine that does not show its people.
    Panel(Panel),
    /// A new password chosen at the sign-in (ADR 1115).
    NewPassword(NewPassword),
    /// The secure screen of the secure key (Ctrl+Alt+Delete).
    Secure(Secure),
    /// A password changed from the secure screen.
    ChangePassword(ChangePassword),
    /// What shutting down or restarting would end, and an
    /// administrator's password when one is needed.
    PowerCheck(PowerCheck),
    /// A line alone: the desktop starts again, or did not start.
    Note(Note),
    /// A password or an answer a program asks for, or a check that the
    /// person is at the screen, on the secure screen (sections 4.8 and
    /// 4.9 of the design).
    Prompt(Prompt),
    /// Work on files is running while the person leaves.
    Unfinished(Unfinished),
}

/// The tiles of the people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct People {
    /// Every tile, in authd's order.
    pub tiles: Vec<TileView>,
    /// The first tile shown: more than [`TILES_SHOWN`] scroll.
    pub first: usize,
}

/// How many tiles show in a row at most.
pub const TILES_SHOWN: usize = 6;

/// The side a tile's picture is drawn at, in points.
pub const TILE_PICTURE: i32 = 112;

/// The side of the picture over a person's name on a page of theirs, in
/// points.
pub const PERSON_PICTURE: i32 = 144;

/// A tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileView {
    /// What it says: the full name, or else the account's name.
    pub shown: String,
    /// The account's name.
    pub account: String,
    /// Whether the person has a screen session: `Signed in` under the
    /// name.
    pub signed_in: bool,
    /// The person's picture, decoded and scaled to the side it is drawn
    /// at (B, G, R and A bytes), when they have one that decoded.
    pub picture: Option<Arc<Vec<u8>>>,
    /// The guest's tile, when it is: what its line under the name says.
    pub guest: Option<GuestState>,
}

impl TileView {
    /// The line under the name: `Signed in`, or the guest's.
    pub fn under(&self) -> Option<&'static str> {
        match self.guest {
            Some(state) => Some(state.words()),
            None => self.signed_in.then_some("Signed in"),
        }
    }
}

/// What the guest's tile says (ADR 1126).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestState {
    /// It may sign in: no password asked.
    Free,
    /// A guest session runs; picking the tile returns to it.
    InUse,
    /// The last guest's session is being erased (SES-103).
    GettingReady,
}

impl GuestState {
    /// Its words, under `Guest`.
    pub fn words(self) -> &'static str {
        match self {
            GuestState::Free => "No password",
            GuestState::InUse => "In use",
            GuestState::GettingReady => "Getting ready",
        }
    }
}

/// Whose panel it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    /// The full name, or else the account's name.
    pub shown: String,
    /// The account's name, shown small under a full name.
    pub account: String,
    /// Their picture, as [`TileView::picture`] has it.
    pub picture: Option<Arc<Vec<u8>>>,
}

/// A person's panel, or the hidden list's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    /// Signing in or unlocking.
    pub purpose: Purpose,
    /// Whose panel it is; none on a machine that does not show its
    /// people, where the name is typed ([`Panel::name`]).
    pub person: Option<Person>,
    /// The name field of a machine that does not show its people.
    pub name: Option<FieldView>,
    /// The password field, or the button of an account whose password
    /// is empty, whose lock is a curtain and not a door.
    pub password: Entry,
    /// The lines under the field: a wrong password, a wait, a refusal,
    /// Caps Lock, the keyboard's layout.
    pub lines: Vec<Line>,
    /// The link under the field to the other way to prove who one is, if
    /// there is one: [`Button::UseSecurityKey`], or back,
    /// [`Button::UseYourPassword`].
    pub other_way: Option<Button>,
    /// Whether the field takes nothing until the secure key is pressed
    /// (`secure-key = "required"`): the panel says to press it.
    pub needs_secure_key: bool,
    /// Whether authd is checking what was given: the field and its
    /// buttons wait.
    pub checking: bool,
    /// Whether Back shows: not on a machine with one person, whose
    /// panel shows alone, nor where the name is typed.
    pub back: bool,
}

/// Why a panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// To sign in: Back returns to the tiles.
    SignIn,
    /// To unlock a session: the panel says `Locked`, and has Switch
    /// user.
    Unlock,
}

/// What a panel takes the password in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A field, with the arrow button beside it.
    Field(FieldView),
    /// One button, for an account whose password is empty.
    Button,
    /// Ask for more time, on the lock screen of a managed person whose
    /// hours are over, after their right password (section 4.15 of the
    /// design).
    AskForTime,
}

/// A field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldView {
    /// Which field it is.
    pub field: Field,
    /// What it holds.
    pub text: FieldText,
}

/// What a field holds, as the screen may show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldText {
    /// A password: this many characters, shown as dots.
    Hidden(usize),
    /// A name, shown as typed.
    Shown(String),
}

impl FieldText {
    /// Whether nothing is in it, so that its label shows in its place.
    pub fn is_empty(&self) -> bool {
        match self {
            FieldText::Hidden(chars) => *chars == 0,
            FieldText::Shown(text) => text.is_empty(),
        }
    }
}

/// A line of words under a field, with the mark before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The mark before it.
    pub mark: Mark,
    /// The words.
    pub words: String,
}

/// What a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Plain words: the keyboard's layout, a note.
    Plain,
    /// Something went wrong: the password is not right, the account
    /// cannot sign in.
    Wrong,
    /// A wait: the clock before `Wait 4 seconds: 4 wrong tries.`, and before
    /// what a security key waits for.
    Wait,
    /// A warning: the triangle before `Caps Lock is on`.
    Warning,
}

/// The new password chosen at a sign-in, which an administrator asked
/// for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPassword {
    /// Whose it is.
    pub person: Person,
    /// The new password, then the same again.
    pub new: FieldView,
    /// The same again.
    pub again: FieldView,
    /// authd's words on the password policy, and what went wrong.
    pub lines: Vec<Line>,
    /// Whether authd is checking it.
    pub checking: bool,
}

/// The secure screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secure {
    /// `Ana Lima (ana)` when a session is in front; none at the
    /// sign-in, which says that no one is signed in here.
    pub signed_in_as: Option<String>,
    /// The choices, in order, each a button: Lock, Switch user, Sign
    /// out and Change a password while a session is in front, and
    /// Cancel.
    pub choices: Vec<Button>,
}

/// A password changed from the secure screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangePassword {
    /// Whose it is.
    pub person: Person,
    /// The password now, the new one and the new one again.
    pub fields: [FieldView; 3],
    /// authd's words, and what went wrong.
    pub lines: Vec<Line>,
    /// Whether authd is checking it.
    pub checking: bool,
}

/// What shutting down or restarting would end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerCheck {
    /// What the machine is to do.
    pub action: PowerItem,
    /// The heading: `Ana Lima is signed in` or `2 other people are
    /// signed in`.
    pub heading: String,
    /// What follows from it.
    pub words: String,
    /// An administrator's name and password, when one is needed.
    pub administrator: Option<[FieldView; 2]>,
    /// What went wrong.
    pub lines: Vec<Line>,
    /// Whether authd is checking the password.
    pub checking: bool,
}

/// A prompt of the secure screen, over the session's dimmed picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The heading: `Terminal wants to run a command as administrator`.
    pub heading: String,
    /// The command line the program runs, in monospace, if it says one.
    pub command: Option<Command>,
    /// The files that an administrator's job is about, if it is one.
    pub files: Option<Files>,
    /// Who asked, in plain words: `Asked by elevate, started in
    /// Terminal by ana`.
    pub asked_by: Option<String>,
    /// The words over the field or the answers: `Type ana's password to
    /// allow it.`, a question's words, or an app's reason in quotes.
    pub words: String,
    /// Whether the words are a warning: an app asks for what other apps
    /// keep.
    pub warning: bool,
    /// The password field, with the arrow button beside it, when a
    /// password is asked for.
    pub password: Option<FieldView>,
    /// For a locked drive, what else there is to say about its key; the
    /// drive's picture then stands in place of the shield.
    pub key: Option<DriveKey>,
    /// The link under the lines to the other way to prove who one is, as
    /// [`Panel::other_way`].
    pub other_way: Option<Button>,
    /// What went wrong, and Caps Lock.
    pub lines: Vec<Line>,
    /// The answers, in order, each a button.
    pub choices: Vec<Button>,
    /// Whether the password is being checked: the field and the answers
    /// wait.
    pub checking: bool,
    /// The keyboard's layout, of a question asked before anyone can sign
    /// in: its name stands in the corner, where it is a button that changes
    /// it, in place of the line about the secure key, which does nothing
    /// there.
    pub keyboard: Option<String>,
}

/// What a prompt for the key of a locked drive has under its field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriveKey {
    /// Whether the key is to be kept in the person's keyring; none where it
    /// cannot be.
    pub keep: Option<bool>,
    /// What asks for the drive's other key in place of this one, if it has
    /// two: [`Button::UseRecoveryKey`] or [`Button::UsePassword`].
    pub instead: Option<Button>,
}

/// The files shown in a prompt, and what is done with them besides what its
/// heading says. The system wrote all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    /// Each file, or the first ones and how many more there are.
    pub names: Vec<String>,
    /// Where they are, where they go, and what they get.
    pub places: Vec<String>,
    /// What to think of before the yes.
    pub warnings: Vec<String>,
}

/// The question to one who leaves a session while work on files is running
/// in it, over the session's dimmed picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    /// What runs: `Copying 214 files is not finished`.
    pub heading: String,
    /// How long it still takes, and what can be done.
    pub words: String,
    /// How much of it is done, in hundredths, where that is known: a bar
    /// shows it.
    pub percent: Option<u8>,
    /// How the session is left.
    pub leaving: Leaving,
}

/// How a person leaves their session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaving {
    /// They sign out.
    SignOut,
    /// The machine shuts down.
    ShutDown,
    /// It restarts.
    Restart,
}

/// A command line shown in a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// The words shown: the first line, cut to fit with `…`, until Show
    /// all is chosen, and then all of them, wrapped.
    pub shown: String,
    /// Whether it is cut, so that Show all shows after it.
    pub cut: bool,
}

/// A line alone in the middle, with the button under it, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The words.
    pub words: String,
    /// Its button: Try again after a desktop that did not start.
    pub button: Option<Button>,
}

/// The corners at the bottom of every screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Corners {
    /// The keyboard's layout, short: `EN`.
    pub layout: String,
    /// The accessibility menu, when it is open: whether each aid is on,
    /// in [`Aid::ALL`]'s order.
    pub aids: Option<[bool; 5]>,
    /// Whether the power menu is open.
    pub power_menu: bool,
    /// The battery, on a machine that has one.
    pub battery: Option<Battery>,
}

/// The battery in the corner, left of the power button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Battery {
    /// How full it is, in percent.
    pub percent: u8,
    /// Whether the charger is plugged in.
    pub charging: bool,
    /// What the screen reader says, and the corner shows while the
    /// battery has the focus: `72%, about 3 h 10 min left`.
    pub words: String,
}

/// Something on a screen the person can choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// A tile, by its place among all of them.
    Tile(usize),
    /// The arrow that shows the tiles before the first shown.
    TilesBefore,
    /// The arrow that shows the tiles after the last shown.
    TilesAfter,
    /// A field.
    Field(Field),
    /// The arrow button beside a panel's last field.
    Go,
    /// Whether a drive's key is kept in the keyring, a tick box.
    Keep,
    /// A button.
    Button(Button),
    /// The accessibility button, bottom left.
    Aids,
    /// A switch of the open accessibility menu.
    Aid(Aid),
    /// The keyboard's layout, beside it.
    Layout,
    /// The battery, left of the power button. It does nothing when it
    /// is chosen: what that means is the caller's to decide.
    Battery,
    /// The power button, bottom right.
    Power,
    /// Sleep, the open power menu's first item.
    Sleep,
    /// An item of the open power menu.
    PowerItem(PowerItem),
}

/// A field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The name, on a machine that does not show its people.
    Name,
    /// The password.
    Password,
    /// The password now, to change it.
    Current,
    /// A new password.
    New,
    /// The new password again.
    Again,
    /// An administrator's name.
    AdministratorName,
    /// An administrator's password.
    AdministratorPassword,
    /// The password of a locked drive.
    DrivePassword,
    /// The recovery key of a locked drive: its digits, shown in groups.
    RecoveryKey,
    /// The passphrase or the recovery key of the system's disk.
    Passphrase,
    /// The PIN of the system's disk.
    Pin,
    /// The PIN of a security key or card.
    KeyPin,
}

impl Field {
    /// Its label, shown in it while it is empty and over it on the
    /// pages with several.
    pub fn label(self) -> &'static str {
        match self {
            Field::Name => "Name",
            Field::Password => "Password",
            Field::Current => "Current password",
            Field::New => "New password",
            Field::Again => "Type it again",
            Field::AdministratorName => "Administrator",
            Field::AdministratorPassword | Field::DrivePassword => "Password",
            Field::RecoveryKey => "The 48 digits of the recovery key",
            Field::Passphrase => "Passphrase or recovery key",
            Field::Pin => "PIN",
            Field::KeyPin => "Security key PIN",
        }
    }
}

/// A button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Back to the tiles.
    Back,
    /// To the tiles, from a lock screen or the secure screen.
    SwitchUser,
    /// Sign in: an account whose password is empty, or a new password.
    SignIn,
    /// Unlock: an account whose password is empty.
    Unlock,
    /// Lock, on the secure screen.
    Lock,
    /// Sign out, on the secure screen.
    SignOut,
    /// Change a password, on the secure screen; Change on its page.
    ChangePassword,
    /// Cancel.
    Cancel,
    /// Shut down, after the check.
    ShutDown,
    /// Restart, after the check.
    Restart,
    /// Try again, after a desktop that did not start.
    TryAgain,
    /// Allow, at a prompt for a password.
    Allow,
    /// Allow once, at an app's question.
    AllowOnce,
    /// Always allow, at an app's question.
    AlwaysAllow,
    /// Don't allow, at an app's question: the safe answer.
    DontAllow,
    /// Yes, at a question of `bundle grant`.
    Yes,
    /// No, at a question of `bundle grant`: the safe answer.
    No,
    /// Confirm, when an app asks to make sure it is the person.
    Confirm,
    /// Show all of a command line that was cut.
    ShowAll,
    /// Ask for more time, on the time-up lock screen.
    AskForTime,
    /// Stop the work that is running, and leave.
    StopAnd(Leaving),
    /// Stay, and leave the work running.
    Stay,
    /// Leave when the work is done.
    WhenDone(Leaving),
    /// Type a locked drive's recovery key and not its password.
    UseRecoveryKey,
    /// Type a locked drive's password and not its recovery key.
    UsePassword,
    /// Type the passphrase of the system's disk, or its recovery key, and no
    /// PIN.
    UsePassphrase,
    /// Use a security key or card and not what is typed.
    UseSecurityKey,
    /// Type the password and not a security key's PIN.
    UseYourPassword,
    /// Show what is typed.
    Show,
    /// Show dots again.
    Hide,
}

impl Button {
    /// Its words.
    pub fn words(self) -> &'static str {
        match self {
            Button::Back => "Back",
            Button::SwitchUser => "Switch user",
            Button::SignIn => "Sign in",
            Button::Unlock => "Unlock",
            Button::Lock => "Lock",
            Button::SignOut => "Sign out",
            Button::ChangePassword => "Change a password",
            Button::Cancel => "Cancel",
            Button::ShutDown => "Shut down",
            Button::Restart => "Restart",
            Button::TryAgain => "Try again",
            Button::Allow => "Allow",
            Button::AllowOnce => "Allow once",
            Button::AlwaysAllow => "Always allow",
            Button::DontAllow => "Don't allow",
            Button::Yes => "Yes",
            Button::No => "No",
            Button::Confirm => "Confirm",
            Button::ShowAll => "Show all",
            Button::AskForTime => "Ask for more time",
            Button::StopAnd(Leaving::SignOut) => "Stop it and sign out",
            Button::StopAnd(Leaving::ShutDown) => "Stop it and shut down",
            Button::StopAnd(Leaving::Restart) => "Stop it and restart",
            Button::Stay => "Stay",
            Button::WhenDone(Leaving::SignOut) => "Sign out when done",
            Button::WhenDone(Leaving::ShutDown) => "Shut down when done",
            Button::WhenDone(Leaving::Restart) => "Restart when done",
            Button::UseRecoveryKey => "Use the recovery key instead",
            Button::UsePassword => "Use the password instead",
            Button::UsePassphrase => "Use the passphrase instead",
            Button::UseSecurityKey => "Use a security key",
            Button::UseYourPassword => "Use your password",
            Button::Show => "Show",
            Button::Hide => "Hide",
        }
    }
}

/// An aid of the accessibility menu (section 4.13 of the design).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    /// The screen reader speaks the screens.
    ScreenReader,
    /// The screens are shown twice as large around the focus.
    Magnifier,
    /// The high-contrast colors.
    HighContrast,
    /// Larger text and controls.
    LargerText,
    /// Shift, Ctrl and Alt pressed and let go alone hold for the next
    /// key.
    StickyKeys,
}

impl Aid {
    /// Every aid, in the menu's order.
    pub const ALL: [Aid; 5] =
        [Aid::ScreenReader, Aid::Magnifier, Aid::HighContrast, Aid::LargerText, Aid::StickyKeys];

    /// Its place in [`Aid::ALL`].
    pub fn index(self) -> usize {
        Aid::ALL.iter().position(|&aid| aid == self).unwrap_or(0)
    }

    /// Its words.
    pub fn words(self) -> &'static str {
        match self {
            Aid::ScreenReader => "Screen reader",
            Aid::Magnifier => "Magnifier",
            Aid::HighContrast => "High contrast",
            Aid::LargerText => "Larger text",
            Aid::StickyKeys => "Sticky keys",
        }
    }

    /// Its word in sessiond's state file and on the link to a session's
    /// window server (`access WORD on|off`).
    pub fn word(self) -> &'static str {
        match self {
            Aid::ScreenReader => "screen-reader",
            Aid::Magnifier => "magnifier",
            Aid::HighContrast => "high-contrast",
            Aid::LargerText => "larger-text",
            Aid::StickyKeys => "sticky-keys",
        }
    }

    /// The aid whose word is `word`.
    pub fn of(word: &str) -> Option<Aid> {
        Aid::ALL.into_iter().find(|aid| aid.word() == word)
    }
}

/// The power menu's items and their words, from the top.
pub const POWER_MENU: [(Control, &str); 3] = [
    (Control::Sleep, "Sleep"),
    (Control::PowerItem(PowerItem::ShutDown), PowerItem::ShutDown.words()),
    (Control::PowerItem(PowerItem::Restart), PowerItem::Restart.words()),
];

/// An item of the power menu that ends every session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerItem {
    /// The machine powers off.
    ShutDown,
    /// The machine restarts.
    Restart,
}

impl PowerItem {
    /// Its words.
    pub const fn words(self) -> &'static str {
        match self {
            PowerItem::ShutDown => "Shut down",
            PowerItem::Restart => "Restart",
        }
    }
}

/// The control of the link `to` the other way to prove who one is. While
/// authd checks what was given it leads only back from a key: one that blinks
/// is not waited for by somebody who cannot find it.
pub(crate) fn other_way(to: Option<Button>, checking: bool) -> Option<Control> {
    to.filter(|to| !checking || *to == Button::UseYourPassword).map(Control::Button)
}

impl View {
    /// Puts in each picture the screens draw from `picture`, which is
    /// given the account's name and the side in points
    /// ([`TILE_PICTURE`], [`PERSON_PICTURE`]): the shown tiles', and the
    /// person's over their panel or their new password. A tile scrolled
    /// out of sight gets none, so that only what shows is decoded.
    pub fn give_pictures(&mut self, mut picture: impl FnMut(&str, i32) -> Option<Arc<Vec<u8>>>) {
        match &mut self.page {
            Page::People(people) => {
                let end = (people.first + TILES_SHOWN).min(people.tiles.len());
                let first = people.first.min(end);
                for tile in &mut people.tiles[first..end] {
                    tile.picture = picture(&tile.account, TILE_PICTURE);
                }
            }
            Page::Panel(Panel { person: Some(person), .. })
            | Page::NewPassword(NewPassword { person, .. }) => {
                person.picture = picture(&person.account, PERSON_PICTURE);
            }
            _ => {}
        }
    }

    /// The controls the person can reach, in the order Tab moves the
    /// focus: the page's, then the corners', each open menu's items
    /// after its button. A control that waits for authd's answer is
    /// left out. A prompt has no corners: it asks one thing.
    pub fn controls(&self) -> Vec<Control> {
        let mut controls = self.page.controls();
        if self.page.is_over_a_session() {
            return controls;
        }
        controls.push(Control::Aids);
        if self.corners.aids.is_some() {
            controls.extend(Aid::ALL.map(Control::Aid));
        }
        controls.push(Control::Layout);
        if self.corners.battery.is_some() {
            controls.push(Control::Battery);
        }
        controls.push(Control::Power);
        if self.corners.power_menu {
            controls.extend(POWER_MENU.map(|(control, _)| control));
        }
        controls
    }

    /// The control after `from` in Tab's order, or before it when
    /// `back`, around the end; the first, or the last, when nothing
    /// has the focus or what had it is gone.
    pub fn next_control(&self, from: Option<Control>, back: bool) -> Option<Control> {
        let controls = self.controls();
        let count = controls.len();
        let at = from.and_then(|from| controls.iter().position(|&control| control == from));
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => count.checked_sub(1)?,
            (Some(at), false) => (at + 1) % count,
            (Some(at), true) => (at + count - 1) % count,
        };
        controls.get(next).copied()
    }
}

impl Page {
    /// Whether the page is a question over a session, which shows nothing
    /// but that: no clock, no name of the system and no corners.
    pub fn is_over_a_session(&self) -> bool {
        matches!(self, Page::Prompt(_) | Page::Unfinished(_))
    }

    /// The page's own controls, in Tab's order.
    fn controls(&self) -> Vec<Control> {
        match self {
            Page::People(people) => {
                let shown = people.first..(people.first + TILES_SHOWN).min(people.tiles.len());
                let mut controls = Vec::new();
                if people.first > 0 {
                    controls.push(Control::TilesBefore);
                }
                controls.extend(shown.map(Control::Tile));
                if people.first + TILES_SHOWN < people.tiles.len() {
                    controls.push(Control::TilesAfter);
                }
                controls
            }
            Page::Panel(panel) => panel.controls(),
            Page::NewPassword(new) if new.checking => Vec::new(),
            Page::NewPassword(_) => vec![
                Control::Field(Field::New),
                Control::Field(Field::Again),
                Control::Button(Button::SignIn),
                Control::Button(Button::Back),
            ],
            Page::Secure(secure) => secure.choices.iter().copied().map(Control::Button).collect(),
            Page::ChangePassword(change) if change.checking => Vec::new(),
            Page::ChangePassword(change) => {
                let mut controls: Vec<Control> =
                    change.fields.iter().map(|field| Control::Field(field.field)).collect();
                controls.push(Control::Button(Button::ChangePassword));
                controls.push(Control::Button(Button::Cancel));
                controls
            }
            Page::PowerCheck(check) if check.checking => Vec::new(),
            Page::PowerCheck(check) => {
                let mut controls = Vec::new();
                if let Some(fields) = &check.administrator {
                    controls.extend(fields.iter().map(|field| Control::Field(field.field)));
                }
                controls.push(Control::Button(match check.action {
                    PowerItem::ShutDown => Button::ShutDown,
                    PowerItem::Restart => Button::Restart,
                }));
                controls.push(Control::Button(Button::Cancel));
                controls
            }
            Page::Note(note) => note.button.map(Control::Button).into_iter().collect(),
            Page::Unfinished(page) => page.choices().map(Control::Button).to_vec(),
            Page::Prompt(prompt) => {
                let mut controls = Vec::new();
                let link = other_way(prompt.other_way, prompt.checking);
                if prompt.command.as_ref().is_some_and(|command| command.cut) {
                    controls.push(Control::Button(Button::ShowAll));
                }
                if !prompt.checking {
                    if let Some(field) = &prompt.password {
                        controls.extend([Control::Field(field.field), Control::Go]);
                    }
                    if let Some(key) = &prompt.key {
                        controls.extend(key.keep.map(|_| Control::Keep));
                        controls.extend(key.instead.map(Control::Button));
                    }
                }
                controls.extend(link);
                if !prompt.checking {
                    controls.extend(prompt.choices.iter().copied().map(Control::Button));
                    controls.extend(prompt.keyboard.as_ref().map(|_| Control::Layout));
                }
                controls
            }
        }
    }
}

impl Unfinished {
    /// The answers, in order.
    pub fn choices(&self) -> [Button; 3] {
        [Button::StopAnd(self.leaving), Button::Stay, Button::WhenDone(self.leaving)]
    }
}

impl Panel {
    fn controls(&self) -> Vec<Control> {
        let mut controls = Vec::new();
        if !self.checking && !self.needs_secure_key {
            if let Some(name) = &self.name {
                controls.push(Control::Field(name.field));
            }
            match (&self.password, self.purpose) {
                (Entry::Field(field), _) => {
                    controls.extend([Control::Field(field.field), Control::Go]);
                }
                (Entry::Button, Purpose::SignIn) => controls.push(Control::Button(Button::SignIn)),
                (Entry::Button, Purpose::Unlock) => controls.push(Control::Button(Button::Unlock)),
                (Entry::AskForTime, _) => controls.push(Control::Button(Button::AskForTime)),
            }
        }
        if !self.needs_secure_key {
            controls.extend(other_way(self.other_way, self.checking));
        }
        match self.purpose {
            Purpose::SignIn if self.back => controls.push(Control::Button(Button::Back)),
            Purpose::SignIn => {}
            Purpose::Unlock => controls.push(Control::Button(Button::SwitchUser)),
        }
        controls
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corners() -> Corners {
        Corners { layout: "EN".into(), aids: None, power_menu: false, battery: None }
    }

    fn view(page: Page) -> View {
        View {
            time: "9:41".into(),
            date: "Friday, December 11".into(),
            page,
            corners: corners(),
            focus: None,
            notice: None,
            level: None,
        }
    }

    fn tiles(count: usize, first: usize) -> Page {
        let tile = |at: usize| TileView {
            shown: format!("Person {at}"),
            account: format!("p{at}"),
            signed_in: false,
            picture: None,
            guest: None,
        };
        Page::People(People { tiles: (0..count).map(tile).collect(), first })
    }

    fn panel(purpose: Purpose) -> Panel {
        Panel {
            purpose,
            person: Some(Person { shown: "Ana Lima".into(), account: "ana".into(), picture: None }),
            name: None,
            password: Entry::Field(FieldView {
                field: Field::Password,
                text: FieldText::Hidden(0),
            }),
            lines: Vec::new(),
            other_way: None,
            needs_secure_key: false,
            checking: false,
            back: true,
        }
    }

    #[test]
    fn pictures_are_asked_for_the_shown_tiles_and_the_panel_alone() {
        let asked = |view: &mut View| {
            let mut asked = Vec::new();
            view.give_pictures(|account, side| {
                asked.push((account.to_owned(), side));
                Some(Arc::new(vec![7u8; 4]))
            });
            asked
        };
        let mut people = view(tiles(9, 2));
        let shown: Vec<_> = (2..8).map(|at| (format!("p{at}"), TILE_PICTURE)).collect();
        assert_eq!(asked(&mut people), shown);
        let Page::People(people) = &people.page else { unreachable!() };
        let pictured: Vec<_> = people.tiles.iter().map(|tile| tile.picture.is_some()).collect();
        assert_eq!(pictured, [false, false, true, true, true, true, true, true, false]);

        let mut lock = view(Page::Panel(panel(Purpose::Unlock)));
        assert_eq!(asked(&mut lock), [("ana".to_owned(), PERSON_PICTURE)]);
        let Page::Panel(Panel { person: Some(person), .. }) = &lock.page else { unreachable!() };
        assert!(person.picture.is_some());

        let mut note = view(Page::Note(Note { words: "x".into(), button: None }));
        assert!(asked(&mut note).is_empty());
    }

    #[test]
    fn tab_goes_through_the_shown_tiles_then_the_corners_and_around() {
        let mut people = view(tiles(8, 0));
        let expected = [
            Control::Tile(0),
            Control::Tile(1),
            Control::Tile(2),
            Control::Tile(3),
            Control::Tile(4),
            Control::Tile(5),
            Control::TilesAfter,
            Control::Aids,
            Control::Layout,
            Control::Power,
        ];
        assert_eq!(people.controls(), expected);
        assert_eq!(people.next_control(None, false), Some(Control::Tile(0)));
        assert_eq!(people.next_control(None, true), Some(Control::Power));
        assert_eq!(people.next_control(Some(Control::Power), false), Some(Control::Tile(0)));
        assert_eq!(people.next_control(Some(Control::Tile(0)), true), Some(Control::Power));
        people.page = tiles(8, 2);
        assert_eq!(people.controls()[0], Control::TilesBefore);
        assert_eq!(people.controls()[1], Control::Tile(2));
        assert!(!people.controls().contains(&Control::TilesAfter));
        // A tile that scrolled away has the focus no more: Tab starts
        // again at the first.
        assert_eq!(people.next_control(Some(Control::Tile(0)), false), Some(Control::TilesBefore));
    }

    #[test]
    fn the_battery_comes_after_the_layout_and_before_the_power_button_when_there_is_one() {
        let mut screen = view(tiles(1, 0));
        let without = [Control::Tile(0), Control::Aids, Control::Layout, Control::Power];
        assert_eq!(screen.controls(), without);
        screen.corners.battery =
            Some(Battery { percent: 72, charging: false, words: "72%".into() });
        let with =
            [Control::Tile(0), Control::Aids, Control::Layout, Control::Battery, Control::Power];
        assert_eq!(screen.controls(), with);
        assert_eq!(screen.next_control(Some(Control::Layout), false), Some(Control::Battery));
        assert_eq!(screen.next_control(Some(Control::Power), true), Some(Control::Battery));
    }

    #[test]
    fn an_open_menu_s_items_follow_its_button() {
        let mut screen = view(tiles(1, 0));
        screen.corners.aids = Some([false; 5]);
        screen.corners.power_menu = true;
        let controls = screen.controls();
        let aids = controls.iter().position(|&c| c == Control::Aids).unwrap();
        assert_eq!(controls[aids + 1], Control::Aid(Aid::ScreenReader));
        assert_eq!(controls[aids + 5], Control::Aid(Aid::StickyKeys));
        assert_eq!(controls[aids + 6], Control::Layout);
        assert_eq!(
            controls[controls.len() - 3..],
            [
                Control::Sleep,
                Control::PowerItem(PowerItem::ShutDown),
                Control::PowerItem(PowerItem::Restart)
            ]
        );
    }

    #[test]
    fn a_panel_s_field_waits_while_authd_checks_and_until_the_secure_key() {
        let mut unlock = panel(Purpose::Unlock);
        let field = Control::Field(Field::Password);
        assert_eq!(unlock.controls(), [field, Control::Go, Control::Button(Button::SwitchUser)]);
        unlock.checking = true;
        assert_eq!(unlock.controls(), [Control::Button(Button::SwitchUser)]);
        unlock.checking = false;
        unlock.needs_secure_key = true;
        assert_eq!(unlock.controls(), [Control::Button(Button::SwitchUser)]);
        let mut empty = panel(Purpose::SignIn);
        empty.password = Entry::Button;
        assert_eq!(
            empty.controls(),
            [Control::Button(Button::SignIn), Control::Button(Button::Back)]
        );
        // The hidden list has a name field and nothing to go back to.
        let mut hidden = panel(Purpose::SignIn);
        hidden.person = None;
        hidden.back = false;
        hidden.name = Some(FieldView { field: Field::Name, text: FieldText::Shown(String::new()) });
        assert_eq!(hidden.controls(), [Control::Field(Field::Name), field, Control::Go]);
    }

    #[test]
    fn a_key_that_is_asked_may_be_left_for_the_password_and_nothing_else() {
        let (field, go) = (Control::Field(Field::Password), Control::Go);
        let (to_key, to_password) = (Button::UseSecurityKey, Button::UseYourPassword);
        let back = Control::Button(Button::Back);
        let mut panel = panel(Purpose::SignIn);
        panel.other_way = Some(to_key);
        assert_eq!(panel.controls(), [field, go, Control::Button(to_key), back]);
        // A password that authd checks is not left.
        panel.checking = true;
        assert_eq!(panel.controls(), [back]);
        panel.other_way = Some(to_password);
        assert_eq!(panel.controls(), [Control::Button(to_password), back]);
        (panel.checking, panel.needs_secure_key) = (false, true);
        assert_eq!(panel.controls(), [back]);
    }

    #[test]
    fn the_aids_have_one_word_each_both_ways() {
        for aid in Aid::ALL {
            assert_eq!(Aid::of(aid.word()), Some(aid));
            assert_eq!(Aid::ALL[aid.index()], aid);
        }
        assert_eq!(Aid::of("zoom"), None);
    }

    #[test]
    fn a_field_with_nothing_shows_its_label() {
        assert!(FieldText::Hidden(0).is_empty());
        assert!(!FieldText::Hidden(3).is_empty());
        assert!(FieldText::Shown(String::new()).is_empty());
        assert!(!FieldText::Shown("ana".into()).is_empty());
    }
}
