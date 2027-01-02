// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd(8) is asked, and what it answers.
//!
//! A program connects to [`SOCKET`](crate::SOCKET), writes one request
//! and shuts its connection for writing; authd answers with one line and
//! closes it. A request is its verb and its fields, each ended by a NUL,
//! since no name or password a terminal sends holds one:
//!
//! ```text
//! check\0alice\0secret\0
//! passwd\0alice\0old secret\0new secret\0
//! add\0bob\0Bob Smith\0admin\0his secret\0
//! add\0dana\0Dana\0managed\0chase,alice\0her secret\0
//! needs-owner\0
//! owner\0chase\0Chase\0her secret\0
//! session\0alice\0secret\0linux\0
//! reset\0alice\0new secret\0
//! disable\0bob\0
//! enable\0bob\0
//! remove\0bob\0
//! rename\0bob\0robert\0
//! group-add\0family\0alice,bob\0
//! group-remove\0family\0
//! group-rename\0family\0household\0
//! group-members\0family\0set\0alice,bob\0
//! group-members\0family\0change\0carol\0bob\0
//! set\0bob\0full-name\0Bob Smith\0admin\0no\0
//! set\0dana\0managers\0chase\0
//! rules\0dana\0
//! rules\0dana\0ask\0\0
//! rules\0dana\0password\0secret\0installs\0never\0hours\0mon-fri 07:00-20:00;sat,sun 08:00-21:00\0
//! ask-time\030\0
//! install-check\01002\0first\0org.example.meander\0RWQf6...\0Meander\01.4.0\0Example Games\0network\0
//! asks\0
//! asks\0password\0secret\0
//! ai-actions\01002\0\0
//! ai-actions\01002\0python3 export.py\0
//! ask-ai-actions\01002\0python3 export.py\0
//! answer\07\0yes\0ask\0\0
//! elevate\0command\0ask\0\0linux\0/users/alice\0\0LANG=C.UTF-8\0--\0dmesg\0-w\0
//! unlock\0password\0secret\0
//! forget\0
//! prompts\0
//! prompted\07\0password\0secret\0
//! share-password\0alice\0secret\0set\0for windows\0
//! share-signin\0192.0.2.7\04e544c4d...\04e544c4d...\04e544c4d...\0
//! end-shares\0
//! nfs-worker\01000\0
//! ssh-key\0alice\0000000b7373682d6564...\0
//! ssh-password\0192.0.2.7 51234 192.0.2.1 22\0alice\0secret\0
//! ssh-session\0192.0.2.7 51234 192.0.2.1 22\0alice\0key\000000020...\0000000b...\0xterm\0shell\0\0LANG=C.UTF-8\0
//! ssh-session\0192.0.2.7 51234 192.0.2.1 22\0alice\0ticket\09f86d081...\0\0\0subsystem\0sftp\0
//! ssh-session\0192.0.2.7 51234 192.0.2.1 22\0alice\0key\000000020...\0000000b...\0\0forward\0\0
//! ssh-ended\09f86d081...\0
//! console\0begin\0192.0.2.7\0chase\0secret\0
//! job\0alice\0crontab alice\0/users/alice\0backup --quiet\0SHELL=/bin/sh\0
//! keep-running\0
//! keep-running\0on\0
//! ssh-failed\0192.0.2.7 51234 192.0.2.1 22\0root\0
//! blocked\0
//! unblock\0203.0.113.9\0
//! never-block\0192.168.1.0/24\0
//! never-block\0192.168.1.0/24\0remove\0
//! help-start\060\0\0\0xterm-256color\0\0
//! help-start\030\000000b7373682d6564...\0open-ssh\0xterm-256color\0her secret\0
//! help-end\0
//! help-log\0
//! help-log\0k7q2mx\0
//! help-allow-elevate\0her secret\0
//! ssh-help-key\0000000b7373682d6564...\0
//! ssh-help\0192.0.2.7 51234 192.0.2.1 22\0code\0KQ7RM2XW9HTP4BZE\0
//! ssh-help\0192.0.2.7 51234 192.0.2.1 22\0key\000000020...\0000000b...\0
//! ssh-help-ended\0k7q2mx\0
//! tiles\0
//! screen-session\0alice\0secret\0
//! screen-new-password\09f86d081...\0new secret\0
//! screen-ready\0412\0
//! screen-terminal\0412\0
//! screen-terminal\0412\0log\0
//! screen-terminal\0412\0log\0Assistant\0
//! screen-unlock\0412\0secret\0
//! end-screen-session\0412\0asked\0
//! end-program\0412\0803\0
//! go-on-program\0412\0803\0
//! screen-events\0
//! screen-sessions\0412,530\0
//! app-desktop\0
//! app-again\0
//! files\0"serve"\0
//! session-of\0412\0
//! guest\0on\0
//! guest\0off\0now\0
//! set-picture\0alice\0
//! set-picture\0alice\0remove\0
//! ask-time-for\0kim\030\0secret\0
//! screen-start\0alice\0auto\0
//! screen-start\0alice\0asked\0terminal\0
//! security-keys\0alice\0
//! security-key-add\0alice\0secret\0security-key\0Blue key\0sign-in,elevate\0her PIN\0\0
//! security-key-remove\0alice\02\0
//! key-proof\0alice\0elevate\0her PIN\0
//! ```
//!
//! The web console's requests, `console` and a verb, are in
//! [`console`](crate::console) (ADR 0514).
//!
//! A `help-start` request (ADR 0540) comes with three descriptors: the
//! help screen's terminal, where authd starts the owner's shell, and the
//! read end of the pipe that carries the screen to the helper and the
//! write end of the one that brings their typing back, which authd hands
//! sshd once the helper signs in (pipes, as a socket cannot be sent,
//! ADR 0091). Its answer is `ok` and [`HelpStarted`]'s words, and its
//! connection then stays open: authd writes it [`HelpEvent`] lines until
//! the session ends, and ends the session when it closes. A right
//! `ssh-help` is answered `ok` and the session's ID with four
//! descriptors: those two pipes' ends, the read end of a pipe whose end
//! tells sshd the session ended, and the transcript.
//!
//! An answer is `ok`, maybe with words after it, or `no` and why, then a
//! newline. authd tells who asks by the user its connection gives
//! (SO_PEERCRED), never by what the request says.
//!
//! A `session` request comes with a terminal, sent with its first bytes
//! (SCM_RIGHTS), and its answer is `ok` and the number of the session's
//! first process; the connection then stays open until that process
//! ends, when authd writes [`ended`]'s line and closes it (ADR 0250).
//!
//! A right `app-desktop` or `app-again` (ADR 1098) is answered `ok` with one
//! descriptor, the runner's connection to its window server or to bundled.
//!
//! An `ssh-session` request (ADR 0347) comes with a terminal, or with
//! the three descriptors the session is to have as its 0, 1 and 2, and
//! is answered as a `session` request is, its connection then waiting
//! for the session's end. It shows that the person signed in with what
//! the client signed with their key, or with the ticket authd answered
//! an `ssh-password` request with (ADR 0348), which holds for the
//! connection that asked until it sends `ssh-ended`.
//!
//! A `job` request (ADR 0478) comes with one descriptor, where the job's
//! standard output and error go, and is answered as a `session` request
//! is: `ok` and the job's process, and [`ended`]'s line when it ends.
//!
//! An `elevate` request (ADR 0219) comes with the three descriptors the
//! command is to have as its 0, 1 and 2, and a pipe's read end, sent
//! together with its first bytes. Its answer is `ok password` when a
//! password is needed and none came, or `ok` and the command's process,
//! after which the connection works as a session's: authd writes
//! [`stopped`]'s line when the command stops and [`ended`]'s when it
//! ends, and reads [`signal`]'s and [`CONTINUE`] lines from the pipe.
//!
//! The requests of security keys and smart cards (ADR 0990) ask keysd(8),
//! and are answered once the person touched the key, 90 seconds later at
//! most. A `key-proof` is answered `ok` and a ticket, which goes where the
//! password goes in the request that it is for, once, within a minute:
//! `session`, `screen-session`, `screen-unlock`, `check`, `elevate`,
//! `unlock`, and what the consoles' and the secure screen's prompts answer.
//!
//! The screen sessions' requests (ADR 1120) are sessiond's, which runs
//! as the account [`SESSION`](crate::SESSION), and their answers are in
//! [`screens`](crate::screens). A `screen-session` or
//! `screen-new-password` request comes with the session's display holder
//! and sessiond's end of its link to the window server, and authd hands
//! both to the session's keeper. A `screen-events` connection stays
//! open for authd's lines.
//!
//! The consoles' own password prompt (ADR 0251): consoled(8) asks
//! `prompts`, and its connection stays open for authd to write
//! [`Prompt`] lines to. An `elevate` or `unlock` request that says `ask`
//! for its password, from a pane on a console, is then not answered
//! `ok password`: authd has consoled ask for the password where no
//! program can draw or read, and consoled answers with a `prompted`
//! request, which authd takes as the password the first request came
//! with. On any other terminal, or with no consoled, `ask` is answered
//! as `none` is.

use crate::console::Console;
use crate::group::Members;
use crate::item::About;
use crate::lifecycle::LifecycleChange;
use crate::managed::{self, AiActions, Allows, Installs, Places, RulesChange};
use crate::policy::{self, Policy};
use crate::security_keys::{KeyKind, KeyUse};
use crate::wipe;

/// The hexadecimal of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0xf)]));
    }
    text
}

/// The bytes of `text`, hexadecimal.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

/// The longest request authd reads, in bytes: room for a share sign-in's
/// three NTLM messages, in hexadecimal, for the command an SSH client
/// asks to run ([`SSH_COMMAND_MAX`]), and for a person's job
/// ([`JOB_TEXT_MAX`]).
pub const REQUEST_MAX: usize = 192 * 1024;

/// The most bytes of a job's command and environment together: what
/// at(1) queues, 128 KiB, with room to spare, and less than the kernel
/// takes for a program's arguments and environment (EXEC_MAX, 256 KiB).
pub const JOB_TEXT_MAX: usize = 160 * 1024;

/// The longest command an SSH client may ask to run, in bytes: what
/// [`REQUEST_MAX`] leaves room for, with the rest of the request.
pub const SSH_COMMAND_MAX: usize = 32 * 1024;

/// The kinds of key whose signatures authd checks for an SSH sign-in
/// (ADR 0347). The last two are a security key's (ADR 0990).
pub const SSH_KEY_ALGORITHMS: &[&str] = &[
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

/// The longest value of a language setting an SSH session takes.
pub const SSH_SETTING_MAX: usize = 256;

/// Whether `setting`, `NAME=value`, is one of an SSH client's language
/// settings a session takes, as Debian's sshd takes LANG and LC_*
/// (AcceptEnv): `LANG`, `LANGUAGE` or an `LC_` name, with a value of
/// printable characters.
pub fn ssh_language(setting: &str) -> bool {
    let Some((name, value)) = setting.split_once('=') else { return false };
    let named = name == "LANG"
        || name == "LANGUAGE"
        || name.strip_prefix("LC_").is_some_and(|rest| {
            !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
        });
    named && value.len() <= SSH_SETTING_MAX && value.bytes().all(|b| b.is_ascii_graphic())
}

/// How an app opens that a desktop starts (ADR 1098).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// Its first window comes to the front.
    InFront,
    /// Its first window waits behind the one in front.
    Behind,
    /// It opens no window until the person asks for one.
    Nothing,
    /// Its program has no window and runs in a terminal's, in front.
    InTerminal,
}

impl Opens {
    fn word(self) -> &'static [u8] {
        match self {
            Opens::InFront => b"shown",
            Opens::Behind => b"quiet",
            Opens::Nothing => b"windowless",
            Opens::InTerminal => b"terminal",
        }
    }

    fn of(word: &[u8]) -> Option<Opens> {
        let all = [Opens::InFront, Opens::Behind, Opens::Nothing, Opens::InTerminal];
        all.into_iter().find(|how| how.word() == word)
    }
}

/// What a terminal that authd starts in a screen session shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalShows {
    /// The person's shell.
    Shell,
    /// The log of what AI clients did.
    Log,
    /// What the clients of this name did.
    LogOf(String),
}

/// Whom a program of the system's is started for on a desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartedFor {
    /// The person, whose program it is.
    Person,
    /// The person as the administrator, through elevate(8).
    Administrator,
    /// An AI client whose call needs it: it opens no window until a call
    /// needs one (ADR 1266).
    Client,
}

impl StartedFor {
    fn word(self) -> &'static [u8] {
        match self {
            StartedFor::Person => b"person",
            StartedFor::Administrator => b"administrator",
            StartedFor::Client => b"client",
        }
    }

    fn of(word: &[u8]) -> Option<StartedFor> {
        let all = [StartedFor::Person, StartedFor::Administrator, StartedFor::Client];
        all.into_iter().find(|whom| whom.word() == word)
    }
}

/// A launcher of an app's, which says what of the app starts (ADR 1203).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launched {
    /// The launcher's ID in the bundle.
    pub launcher: String,
    /// The ID of the launcher's task, if one was chosen.
    pub task: Option<String>,
}

/// A request. Its `Debug` leaves out the passwords.
#[derive(PartialEq, Eq)]
pub enum Request {
    /// Whether `password` is user `name`'s.
    Check {
        /// The user.
        name: String,
        /// The password to check.
        password: Vec<u8>,
    },
    /// Change user `name`'s password from `current` to `new`. Root, or
    /// from 13b.6 an administrator inside elevate, gives no current one.
    Passwd {
        /// The user.
        name: String,
        /// Its password now; empty from root.
        current: Vec<u8>,
        /// Its new password.
        new: Vec<u8>,
    },
    /// Make the account `name`, with its group and home: root's to ask.
    Add {
        /// Its name.
        name: String,
        /// Its full name, which may be empty.
        full_name: String,
        /// Whether it is an administrator's, a Standard one or a managed
        /// one.
        kind: Kind,
        /// Its password, which may be empty.
        password: Vec<u8>,
        /// Its end date, and whether its password is to be changed at its
        /// first sign-in (ADR 1115).
        lifecycle: LifecycleChange,
    },
    /// Whether the machine needs its owner's account made: `ok yes` when
    /// no account can be signed in to, `ok no` otherwise. Anyone may ask.
    NeedsOwner,
    /// Make the owner's account, an administrator's, as sign-in does at
    /// first boot: only while no account can be signed in to, and
    /// root's to ask.
    Owner {
        /// Its name.
        name: String,
        /// Its full name, which may be empty.
        full_name: String,
        /// Its password, which may be empty.
        password: Vec<u8>,
    },
    /// Sign `name` in on the terminal sent with the request: start their
    /// shell there, as them, if `password` is theirs. Root's to ask, as
    /// sign-in programs run as root.
    Session {
        /// The user.
        name: String,
        /// The password to check.
        password: Vec<u8>,
        /// The terminal's type, for `TERM`.
        term: String,
        /// A command for the session to run, with the shell's `-c`, in
        /// place of a login shell, as the failure notice's report key
        /// runs `report failure`; the session ends with it. A request
        /// without one, as older sign-in programs send, starts the shell.
        command: Option<String>,
        /// The number of the console the terminal is, for `XDG_VTNR`, if
        /// it is one of consoled's: a sign-in at a serial port has none.
        console: Option<u32>,
    },
    /// Set administrator `name`'s password to `password`, from the
    /// startup-trouble menu (ADR 0253): root's to ask, and only while the
    /// kernel was started with `startup-trouble`. Every administrator is
    /// told at their next sign-in.
    Reset {
        /// The administrator.
        name: String,
        /// Their new password, which may be empty.
        password: Vec<u8>,
    },
    /// Disable account `name` (ADR 0220): everything that acts for it
    /// ends at once, and nothing signs in to it until it is enabled
    /// again, with the password it had. Root's to ask; the answer is `ok`
    /// and how many of its processes ended.
    Disable {
        /// The account.
        name: String,
    },
    /// Enable account `name` again. Root's to ask.
    Enable {
        /// The account.
        name: String,
    },
    /// Account `name`'s second steps and API tokens, with none of their
    /// secrets, answered as the person's own [`Console::Steps`] is.
    /// Root's to ask.
    StepsOf {
        /// The account.
        name: String,
    },
    /// Remove account `name`'s second steps, for a person who lost the
    /// phone or key: the authenticator app, the passkeys, the recovery
    /// codes and the trusted browsers go, and the person is told at their
    /// next sign-in. Its API tokens stay. Root's to ask; the answer is `ok`
    /// and how many of each went: the app (0 or 1), passkeys, recovery
    /// codes and trusted browsers, separated by spaces.
    StepsReset {
        /// The account.
        name: String,
    },
    /// Remove account `name`'s API token named `token`. Root's to ask.
    TokenRemoveOf {
        /// The account.
        name: String,
        /// The token's name.
        token: String,
    },
    /// Account `name`'s security keys and smart cards, answered as
    /// [`KeysShown`](crate::security_keys::KeysShown) writes them: root's to
    /// ask, sessiond's, and their own. With no name, whether anyone of this
    /// computer signs in with one, `ok yes` or `ok no`, which a sign-in that
    /// takes typed names asks, as it may not show who has one: root's and
    /// sessiond's.
    SecurityKeys {
        /// The account, or nothing.
        name: String,
    },
    /// Register the security key that is plugged in, or a key of the card
    /// that is, as account `name`'s: their own to ask, at the computer, with
    /// their password, or root's with none. It is answered once the key was
    /// touched, `ok` and its number.
    SecurityKeyAdd {
        /// The account.
        name: String,
        /// Its password; empty from root.
        password: Vec<u8>,
        /// What is added.
        kind: KeyKind,
        /// What the person calls it ([`label_ok`](crate::security_keys::label_ok)).
        label: String,
        /// What it stands in for the password at.
        uses: Vec<KeyUse>,
        /// Its PIN, or nothing for a security key that checks a finger.
        pin: Vec<u8>,
        /// The public half of the card's key, a DER SubjectPublicKeyInfo;
        /// empty for a security key, which makes one.
        card_key: Vec<u8>,
    },
    /// Remove account `name`'s key `number`: their own to ask, or root's.
    SecurityKeyRemove {
        /// The account.
        name: String,
        /// The key's number.
        number: u32,
    },
    /// Have one of account `name`'s keys prove that they are at the computer,
    /// for `purpose`: the sign-in programs' and the trusted prompts' to ask,
    /// and their own where no trusted prompt asks for the password. It is
    /// answered once the key was touched, `ok` and a ticket.
    KeyProof {
        /// The account.
        name: String,
        /// What the ticket is for.
        purpose: KeyUse,
        /// The key's PIN, or nothing for one that checks a finger.
        pin: Vec<u8>,
    },
    /// Hang up, or kill, account `name`'s session at the machine whose
    /// leader is process `session`: one that authd started for it, at a
    /// terminal, over SSH or as a console terminal's pane (ADR 0562). Its
    /// processes are below authd, which alone may signal them, as the
    /// kernel lets a process signal only its own session's and those below
    /// it. `kill` sends SIGKILL; otherwise SIGHUP, as a closed terminal
    /// does. Root's to ask; the answer is `ok` and how many of the
    /// session's processes it was sent to.
    EndSession {
        /// The account.
        name: String,
        /// The process that leads the session.
        session: u64,
        /// SIGKILL rather than SIGHUP.
        kill: bool,
    },
    /// Remove account `name`: what acts for it ends, as with `Disable`,
    /// its lines go from the account files, and its number is never given
    /// again. Root's to ask; the answer is `ok` and its home, which the
    /// asker keeps, archives or deletes.
    Remove {
        /// The account.
        name: String,
    },
    /// Make the account `name` of a bundle's service (ADR 0385), whose
    /// home is `home`, its data folder, and whose full name `whose` says
    /// whose service it is; one made already with that home is kept. Root's
    /// to ask; the answer is `ok` and its number. It is removed as any
    /// account is.
    Service {
        /// The account.
        name: String,
        /// The bundle whose service it is.
        whose: String,
        /// Its home.
        home: String,
    },
    /// Make the group `name` of a socket that bundle `whose` offers to
    /// others (ADR 0477): its service account's name and `-socket`, with
    /// no members, a number as a service's account has. Root's to ask;
    /// the answer is `ok` and its number. A group of that name that the
    /// bundle made before is kept; one that is not its own is refused.
    /// It goes when its service's account is removed.
    SocketGroup {
        /// The group.
        name: String,
        /// The bundle that offers the socket.
        whose: String,
    },
    /// Rename account `name` to `new`, with its own group and its home in
    /// `/users`, while nothing acts for it. Root's to ask.
    Rename {
        /// The account.
        name: String,
        /// Its new name.
        new: String,
    },
    /// Make the group `name` (ADR 1114) with `members`, people's accounts.
    /// Root's to ask; the answer is `ok` and its number.
    GroupAdd {
        /// The group.
        name: String,
        /// Its members.
        members: Vec<String>,
    },
    /// Remove the group `name` that people made, whose number is never
    /// given again. Root's to ask; the answer is `ok` and its number.
    GroupRemove {
        /// The group.
        name: String,
    },
    /// Rename the group `name` that people made to `new`, keeping its
    /// number. Root's to ask.
    GroupRename {
        /// The group.
        name: String,
        /// Its new name.
        new: String,
    },
    /// Change the members of the group `name` that people made. Root's to
    /// ask; the answer is `ok` and its members after, joined by commas.
    GroupMembers {
        /// The group.
        name: String,
        /// The change.
        change: Members,
    },
    /// Change account `name`'s settings, those given. Root's to ask, but
    /// anyone may change their own full name, as with chfn(1).
    Set {
        /// The account.
        name: String,
        /// Its new full name, which may be empty.
        full_name: Option<String>,
        /// Whether it is to be an administrator's.
        admin: Option<bool>,
        /// Whether it is to elevate without a password (ADR 0328).
        without_password: Option<bool>,
        /// Whether it may sign in to the web console without being an
        /// administrator, in the console group (ADR 0514).
        console: Option<bool>,
        /// Whether its jobs may run while its person is signed out (ADR
        /// 0478): `false` bars it, whatever they chose.
        jobs_signed_out: Option<bool>,
        /// Its managers, by name, which make it managed (ADR 1110); none
        /// makes it a Standard account again.
        managers: Option<Vec<String>>,
        /// Its end date, and whether its password is to be changed at its
        /// next sign-in (ADR 1115).
        lifecycle: LifecycleChange,
    },
    /// The end date of account `name`, whether its password is to be
    /// changed at its next sign-in, and when it was last set (ADR 1115):
    /// root's to ask, and the account's own. The answer is a
    /// [`crate::lifecycle::Lifecycle`]'s text.
    Lifecycle {
        /// The account.
        name: String,
    },
    /// Turns the password policy on, as `policy` says, or with `None` off
    /// (ADR 1116): root's to ask.
    PasswordPolicy {
        /// The policy.
        policy: Option<Policy>,
    },
    /// Run a command as an administrator, with the admin set (ADR 0219):
    /// an administrator's to ask, and after their password unless their
    /// terminal pane typed it in the last 15 minutes.
    Elevate {
        /// What runs: a command, or root's shell.
        mode: Mode,
        /// The asker's password, if it typed one.
        password: Option<Vec<u8>>,
        /// With no password: whether the console may ask for it.
        ask: bool,
        /// The terminal's type, for `TERM`.
        term: String,
        /// The directory the command starts in.
        directory: Vec<u8>,
        /// The path of the socket of the desktop the asker is in, for
        /// the command's windows to show there (ADR 0843); empty for
        /// none.
        display: Vec<u8>,
        /// The asker's language settings, `LANG`, `LANGUAGE` and `LC_*`,
        /// as `NAME=value`.
        language: Vec<String>,
        /// The command and its arguments: for a shell, what it runs with
        /// `-c`, if anything.
        command: Vec<Vec<u8>>,
    },
    /// Runs the app `id` in its sandbox for the program that asks, in the
    /// asker's process group and at its terminal (ADR 1098): authd starts
    /// the app's runner, so that nothing of the person's makes it. Comes
    /// with the app's three descriptors and the runner's end of the link
    /// on which the asker says what to run and hears how it ended.
    RunApp {
        /// The bundle's full ID.
        id: String,
        /// The path of the socket of the desktop the asker is in; empty
        /// for none.
        display: Vec<u8>,
    },
    /// Runs one command of the asker's that finds the data of the app `id`
    /// (ADR 1099), beside the asker as [`Request::RunApp`] runs the app:
    /// from a runner of authd's, which nothing of the person's makes, so
    /// that the folder reaches that command alone. Comes with the same
    /// four descriptors.
    RunData {
        /// The bundle's full ID.
        id: String,
    },
    /// The runner that asks, which authd started for an app in a screen
    /// session, wants the window server of that session: `ok`, with one
    /// descriptor, a connection to its socket for runners on which authd
    /// noted which app it is (ADR 1098). As the runner starts, and when
    /// another window server took the place of the last.
    AppDesktop,
    /// The runner that asks, which authd started for an app on a desktop, is
    /// to start its app again, which was updated while it ran (ADR 1093):
    /// `ok`, with one descriptor, a connection to bundled for another run of
    /// that app.
    AppAgain,
    /// A program of the system asks for an administrator's work: that a plan
    /// be done once an administrator allowed it on the trusted prompt, or
    /// what became of those it had done (ADR 1272).
    Administrator {
        /// What it asks, a line of JSON whose words are file-work's
        /// (`administrator::Ask`).
        asked: String,
        /// The person's password, once the trusted prompt has it, as in
        /// [`Request::Files`].
        password: Option<Vec<u8>>,
    },
    /// The window server of a screen session is there to say whether the
    /// person did what an [`Request::Administrator`] names: the connection
    /// stays open, and authd writes a [`PressAsked`] a line on it.
    Presses,
    /// That window server's answer to one of them.
    Pressed {
        /// The number of the question.
        id: u64,
        /// The window that they did it in, by a number that the window server
        /// gives no other window, or 0 where it was in none that it can name;
        /// none if they did not do it.
        window: Option<u64>,
    },
    /// The window server of a screen session says that something ended the
    /// leases of a window that it numbered in a [`Request::Pressed`], or, with
    /// none, those of them all (ADR 1272).
    Left {
        /// The window.
        window: Option<u64>,
    },
    /// The window server of a screen session says what the person has become
    /// of the administrator's work that their AI clients began (ADR 1271).
    ClientsWork(ClientsWork),
    /// The file service of a person, docd(8), which authd started, asks for
    /// what it cannot do as them (ADR 1222).
    Files {
        /// What it asks, a line of JSON whose words are file-work's
        /// (`allow::Asked`).
        asked: String,
        /// The person's password, once the trusted prompt has it. authd puts
        /// it here: no request brings one.
        password: Option<Vec<u8>>,
    },
    /// A program of the person at the screen has something done with a drive
    /// (ADR 1223): `ok` once it is, or `no` and why not, a line of JSON
    /// whose words are file-work's (`drives::Refused`).
    Drives {
        /// What it asks, a line of JSON (`drives::Ask`).
        asked: String,
        /// What the person typed, once the trusted prompt has it. authd
        /// puts it here: no request brings one.
        typed: Option<Prompted>,
    },
    /// Unlock elevate in the asker's terminal pane for 15 minutes, or for
    /// 15 more, as `sudo -v` does: after the password, unless it is
    /// unlocked already.
    Unlock {
        /// The asker's password, if it typed one.
        password: Option<Vec<u8>>,
        /// With no password: whether the console may ask for it.
        ask: bool,
    },
    /// Lock elevate in the asker's terminal pane again, as `sudo -k`
    /// does. Anyone may ask.
    Forget,
    /// Ask for passwords and answers (ADR 0251): authd writes [`Prompt`]
    /// lines on this connection, which stays open. On the consoles,
    /// `prompts`, root's to ask, as consoled runs as root; on the screen
    /// sessions' secure screen, `prompts screen`, the account `session`'s
    /// (ADR 1123). A later one of either kind takes over from the
    /// earlier.
    Prompts {
        /// Whether it is sessiond's, for the screen sessions.
        screen: bool,
    },
    /// What the person at the console typed for prompt `id`, from the
    /// program that asked [`Request::Prompts`].
    Prompted {
        /// The prompt's number, from its [`Prompt::Ask`] or
        /// [`Prompt::Choose`].
        id: u64,
        /// What came of it.
        typed: Prompted,
    },
    /// Ask the person at the console of `terminal`, `name`, a question of
    /// bundled(8)'s about an app's permission (ADR 0224), which consoled
    /// draws where no program can: root's to ask. authd answers with what
    /// they chose ([`Choice::word`]), `cancelled` when they closed it, or
    /// `elsewhere` when the terminal is not a console's or nothing asks
    /// on the consoles.
    Choose {
        /// The asker's terminal, as /processes names it, or `none`.
        terminal: String,
        /// The asker's login session (ADR 1121), 0 for none: a question
        /// asked in a screen session is asked on its secure screen.
        login: u64,
        /// Whose question it is.
        name: String,
        /// What kind of question, which decides its keys and colours.
        question: Question,
        /// The question's words, one line of at most [`PROMPT_SHOWN_MAX`]
        /// characters, in the system's own words.
        text: String,
    },
    /// Set or clear `name`'s sharing password, which Windows PCs sign in
    /// to shares with (ADR 0228): their own to ask, with the password
    /// they sign in to Dukovo with, or root's, with none.
    SharePassword {
        /// The person.
        name: String,
        /// Their sign-in password; empty from root.
        current: Vec<u8>,
        /// The new sharing password, or none to clear it.
        new: Option<Vec<u8>>,
    },
    /// A Windows PC signs in to the shares (ADR 0228): smbd(8)'s, which
    /// runs as root, to ask. authd checks the NTLMv2 AUTHENTICATE message
    /// against the sharing password of the account it names, then starts
    /// smbd's worker as that person, with the three descriptors sent with
    /// the request: the pipe the worker reads its session from, the
    /// connection, and where it logs. The answer is `ok`, the account's
    /// name and the session key in hexadecimal.
    ShareSignIn {
        /// The PC's address, for the records of sign-ins.
        from: String,
        /// The NEGOTIATE message, as the PC sent it.
        negotiate: Vec<u8>,
        /// The CHALLENGE message smbd answered with.
        challenge: Vec<u8>,
        /// The AUTHENTICATE message.
        authenticate: Vec<u8>,
    },
    /// End every share session, as `share off` does: root's to ask. The
    /// answer is `ok` and how many ended.
    EndShares,
    /// Start an NFS worker (ADR 0343): nfsd(8)'s, which runs as root, to
    /// ask. authd starts `nfsd --worker` as the person numbered `uid`,
    /// or as no one for root and a number with no person's account, in
    /// a view of the folders of the shares NFS serves alone, with the
    /// three descriptors sent with the request: the read end of nfsd's
    /// pipe to it, the write end of its pipe back, and where it logs. The
    /// answer is `ok` and the name it runs as.
    NfsWorker {
        /// The number of the person an NFS call names.
        uid: u32,
    },
    /// Whether the public key `key` may sign `name` in over SSH (ADR
    /// 0347), which sshd(8) asks before a client signs with it: sshd's,
    /// which runs as root, to ask. The answer is `ok` for a key in the
    /// person's `~/.ssh/authorized_keys`, and `no` for any other key,
    /// name or account, alike.
    SshKey {
        /// The account.
        name: String,
        /// The key, as SSH carries it (RFC 4253 6.6): its algorithm's
        /// name, then its numbers.
        key: Vec<u8>,
    },
    /// Whether `password` is `name`'s, for an SSH client at `connection`
    /// (ADR 0348): sshd(8)'s, which runs as root, to ask, once
    /// sshd_config(5) lets passwords sign in. The answer to a right one is
    /// `ok` and a ticket, in hexadecimal, which starts the person's
    /// sessions on that connection ([`SshProof::Ticket`]) until sshd says
    /// [`Request::SshEnded`]; a wrong one is answered as `check`'s is,
    /// once the next try may be made, counted for the client's address.
    SshPassword {
        /// The client's address and port, then this machine's, as
        /// `SSH_CONNECTION` says them: `192.0.2.7 51234 192.0.2.1 22`.
        connection: String,
        /// The account.
        name: String,
        /// The password the client sent.
        password: Vec<u8>,
    },
    /// Sign `name` in over SSH and start their session (ADR 0347):
    /// sshd(8)'s, which runs as root, to ask. authd checks `proof`
    /// itself: the signature with the key the signed request names, and
    /// that the key is in the person's `~/.ssh/authorized_keys`; or that
    /// it gave the ticket to this connection for `name`. Then it starts
    /// the session, as a `session` request's, with the descriptors sent:
    /// a terminal, or three for its 0, 1 and 2.
    SshSession {
        /// The client's address and port, then this machine's, as
        /// `SSH_CONNECTION` says them: `192.0.2.7 51234 192.0.2.1 22`.
        connection: String,
        /// The account.
        name: String,
        /// How the person signed in.
        proof: SshProof,
        /// The terminal's type, for `TERM`, on a terminal.
        term: String,
        /// What the client asked to run.
        run: SshRun,
        /// The client's language settings, `LANG`, `LANGUAGE` and
        /// `LC_*`, as `NAME=value`.
        language: Vec<String>,
    },
    /// The connection that an [`SshProof::Ticket`] was given to ended:
    /// sshd(8)'s to say, from the process that asked for it.
    SshEnded {
        /// The ticket.
        ticket: Vec<u8>,
    },
    /// Keep `secret` in the asker's keyring (ADR 0393) as the entry
    /// `name`, in place of one of that name: anyone's to ask, in their own
    /// keyring, while it is open.
    KeyringSet {
        /// The entry's name: at most [`KEYRING_NAME_MAX`] bytes of text,
        /// with no control characters.
        name: String,
        /// Its secret: at most [`KEYRING_SECRET_MAX`] bytes, of any kind.
        secret: Vec<u8>,
    },
    /// The secret of the entry `name` in the asker's keyring: the answer
    /// is `ok` and the secret in hexadecimal.
    KeyringGet {
        /// The entry.
        name: String,
    },
    /// The names of the entries in the asker's keyring: the answer is
    /// `ok` and the names, separated by tabs.
    KeyringList,
    /// What the entries in the asker's keyring are (ADR 0986): the answer is
    /// `ok`, and for each entry its name and what
    /// [`About::text`](crate::item::About::text) says of it, all separated
    /// by tabs. No secret is among it.
    KeyringItems,
    /// The entry `name` of the asker's keyring, whole: the answer is `ok`,
    /// what [`About::whole_text`](crate::item::About::whole_text) says of
    /// it, a tab, and the secret in hexadecimal.
    KeyringItem {
        /// The entry.
        name: String,
    },
    /// Keep the entry `name` in the asker's keyring with its kind and its
    /// details. authd keeps its dates and a password's earlier ones.
    KeyringItemSet {
        /// The entry's name, as [`Request::KeyringSet`]'s.
        name: String,
        /// Its kind and its details; the rest of it is not looked at.
        about: About,
        /// Its secret, or `None` to leave the one it has.
        secret: Option<Vec<u8>>,
    },
    /// Whether the asker's SSH agent may serve the program `process` of
    /// theirs (ADR 0987), which may not be one in a help screen, as the
    /// keyring is shut there.
    SshAgentServes {
        /// The program's number, from its connection.
        process: u64,
    },
    /// Remove the entry `name` from the asker's keyring.
    KeyringRemove {
        /// The entry.
        name: String,
    },
    /// Open the asker's keyring with their password, as a sign-in with
    /// one does: for a session that started without it, such as one
    /// over SSH with a key. A wrong password waits as at a sign-in.
    KeyringUnlock {
        /// The asker's password.
        password: Vec<u8>,
    },
    /// Close the asker's keyring now, until they sign in with their
    /// password again or ask [`Request::KeyringUnlock`].
    KeyringLock,
    /// The Kerberos tickets in the keyring of the person numbered `uid`
    /// (ADR 0399): nfs(1)'s to ask, which runs as root and calls a server
    /// with `sec=krb5` as whoever uses the mount, as Linux's rpc.gssd
    /// reads each person's ticket cache. A person may ask for their own;
    /// an app in a sandbox may not ask at all. The answer is `ok` and the
    /// entries named `krb5 ...`, one to a line, each name and its secret
    /// in hexadecimal with a tab between.
    KerberosTickets {
        /// The person's number.
        uid: u32,
    },
    /// The web console's requests (ADR 0514), in [`console`](crate::console).
    Console(Console),
    /// Run a person's job (ADR 0478): timerd(8)'s, which runs as root, to
    /// ask. authd starts `/bin/sh -c COMMAND` as `owner`, in `folder`,
    /// with the descriptor sent with the request as its standard output
    /// and error, while they are signed in, or while they are not when
    /// they keep their jobs running ([`Request::SetKeepRunning`]); root's
    /// always. The answer is `ok` and the job's process, and the
    /// connection then waits for its end, as a session's does; a job that
    /// does not run is refused with one of the `JOB_` words.
    Job {
        /// Whose it is: the account's name.
        owner: String,
        /// What the log calls it: `crontab alice`, `at 12`.
        label: String,
        /// The folder it starts in.
        folder: String,
        /// The command, which `/bin/sh -c` runs.
        command: String,
        /// Its environment, `NAME=value` each, over a session's.
        environment: Vec<String>,
    },
    /// Whether the asker's jobs run while they are signed out: anyone's
    /// to ask, of their own. The answer is `ok` and [`KeepRunning`]'s
    /// words.
    KeepRunning,
    /// Set whether the asker's jobs run while they are signed out: on,
    /// off, or `None` for the system's default. Anyone's to ask, of their
    /// own; answered as [`Request::KeepRunning`] is.
    SetKeepRunning {
        /// What they choose.
        chosen: Option<bool>,
    },
    /// An SSH connection that tried to sign in, was refused each time,
    /// and ended (ADR 0479): sshd(8)'s to say, which runs as root, once
    /// as the connection ends, when no password of its was checked, as
    /// authd counted those already. authd counts it as a failed sign-in
    /// from the client's address.
    SshFailed {
        /// The connection, as SSH_CONNECTION says it.
        connection: String,
        /// The account it last tried to sign in to, or empty.
        name: String,
    },
    /// The addresses blocked for guessing passwords (ADR 0479): an
    /// administrator's to ask, inside elevate. The answer is `ok` and
    /// each block's [`BlockedEntry::words`], a tab between them.
    Blocked,
    /// Lift the block of `address`, an IPv4 address or an IPv6 network of
    /// 64 bits, and forget its blocks before, so that its next is a
    /// first: an administrator's to ask, inside elevate.
    Unblock {
        /// The address.
        address: String,
    },
    /// Never block `network`, or block it again when `remove`, as
    /// blocking.toml(5)'s `never` lists it: an administrator's to ask,
    /// inside elevate. authd answers [`NEVER_CHANGED`], or
    /// [`NEVER_AS_IT_WAS`] when the list was as asked already, and wrote
    /// nothing.
    NeverBlock {
        /// An address, or a network as `192.168.1.0/24`.
        network: String,
        /// Whether it is taken out of `never`.
        remove: bool,
    },
    /// Start a help session (ADR 0540) for `minutes`, the asker's, a
    /// person's, with their shell on the terminal sent with it, for a
    /// helper who signs in as [`HELP_NAME`] with the code authd answers
    /// with, or with `key` alone. With `open_ssh`, an administrator's,
    /// sshd is started for the session when it is off, after their
    /// `password`.
    HelpStart {
        /// How long it lasts: [`HELP_MINUTES_MIN`] to
        /// [`HELP_MINUTES_MAX`].
        minutes: u32,
        /// The helper's SSH public key, as its blob, in place of a code.
        key: Option<Vec<u8>>,
        /// Whether sshd is to be started for it alone.
        open_ssh: bool,
        /// The terminal type of the asker's terminal, which shows the
        /// help screen, as TERM says it.
        term: String,
        /// The asker's password, with `open_ssh`; empty otherwise.
        password: Vec<u8>,
    },
    /// End the asker's help session.
    HelpEnd,
    /// The help sessions' transcripts: the asker's own, or every one for
    /// root. With `id`, that one's lines; without, the list, each
    /// [`HelpKept::words`], a tab between them.
    HelpLog {
        /// The session.
        id: Option<String>,
    },
    /// Let elevate run in the asker's help screen for
    /// [`HELP_ELEVATE_MINUTES`], after their `password`: an
    /// administrator's to ask, from outside the help screen.
    HelpAllowElevate {
        /// Their password.
        password: Vec<u8>,
    },
    /// Whether `key` may sign a helper in, before the client signs with
    /// it: sshd's to ask.
    SshHelpKey {
        /// The key, as its blob.
        key: Vec<u8>,
    },
    /// Sign a helper in to the help session `proof` shows, from
    /// `connection`: sshd's to ask.
    SshHelp {
        /// The connection, as SSH_CONNECTION says it.
        connection: String,
        /// What the helper signed in with.
        proof: HelpProof,
    },
    /// The helper's connection to the help session `id` ended: sshd's to
    /// say, from the process that signed them in.
    SshHelpEnded {
        /// The session.
        id: String,
    },
    /// The rules of the managed account `name`, or with `change` a change
    /// to them (ADR 1110). Root, the system's own accounts and its managers
    /// read them; root and its managers change them. A manager gives their
    /// password for both, unless their terminal pane typed it in the last 15
    /// minutes. Anyone else, the account itself included, has one refusal.
    Rules {
        /// The account.
        name: String,
        /// What changes, or `None` to read them.
        change: Option<RulesChange>,
        /// The manager's password, when it came.
        password: Option<Vec<u8>>,
        /// Whether the console may ask for the password, as for
        /// [`Request::Unlock`].
        ask: bool,
    },
    /// More time past their hours, which the managed person who asks
    /// asks their managers for (ADR 1111). The answer is [`SENT`] on every
    /// account.
    AskTime {
        /// How many minutes, 1 to [`managed::MORE_MAX`].
        minutes: u32,
    },
    /// Whether a person may install a bundle for themselves, which
    /// bundled(8) asks before it does, and which files an ask for a
    /// managed person whose rule is to ask (ADR 1113): bundled's to ask.
    InstallCheck(InstallCheck),
    /// The asks the one who asks may see (ADR 1111): every one for root and
    /// the system's own accounts, those of the accounts they manage for a
    /// manager, with their password as for [`Request::Rules`], and none for
    /// anyone else.
    Asks {
        /// The manager's password, when it came.
        password: Option<Vec<u8>>,
        /// Whether the console may ask for the password.
        ask: bool,
    },
    /// The `ai-actions` rule of the account numbered `number` (ADR 1110),
    /// `allowed` when it is not managed: root's and the system's own
    /// accounts' to ask. With a client's name, what holds for that client:
    /// `allowed` too where the rule is to ask and the last ask for it was
    /// answered yes.
    AiActions {
        /// The person's number.
        number: u32,
        /// The client's name, as [`Request::AskAiActions`] has it, or
        /// empty for the rule itself.
        client: String,
    },
    /// Files an ask for a manager's yes to the AI client `client` acting for
    /// the person numbered `number` (ADR 1111): a system account's or root's
    /// to ask. It is filed only where the rule is to ask; elsewhere the
    /// answer is the rule's word.
    AskAiActions {
        /// The person's number.
        number: u32,
        /// The client's name, as a manager reads it.
        client: String,
    },
    /// Answers the ask `id`: root's, or a manager's of the account that
    /// asked, with their password as for [`Request::Rules`].
    AnswerAsk {
        /// The ask.
        id: u64,
        /// Whether the answer is yes.
        yes: bool,
        /// The manager's password, when it came.
        password: Option<Vec<u8>>,
        /// Whether the console may ask for the password.
        ask: bool,
    },
    /// The sign-in screen's tiles (ADR 1120), each a
    /// [`Tile`](crate::screens::Tile): the account
    /// [`SESSION`](crate::SESSION)'s to ask.
    Tiles,
    /// Opens `name`'s screen session (ADR 1120) if `password` is theirs:
    /// the account `session`'s to ask, with two descriptors sent with its
    /// first bytes, the session's display holder and sessiond's end of
    /// its link to the window server. Answered `ok N`, the session's
    /// number, or with a [`ScreenRefusal`](crate::screens::ScreenRefusal).
    ScreenSession {
        /// The person.
        name: String,
        /// The password to check.
        password: Vec<u8>,
    },
    /// The new password of the person whose `screen-session` was refused
    /// with `change-password TICKET` (ADR 1115), with the same two
    /// descriptors: answered as `screen-session` is.
    ScreenNewPassword {
        /// The ticket the refusal gave.
        ticket: Vec<u8>,
        /// The new password.
        new: Vec<u8>,
    },
    /// The window server of screen session `number` is up and in front:
    /// authd starts the person's first program in it. Answered `ok`, or
    /// `ok PROCESS` where that is the system's terminal, started with no
    /// program of the person's between (ADR 1098).
    ScreenReady {
        /// The session.
        number: u64,
        /// Whether the person's settings name no command of their own to
        /// start with.
        terminal: bool,
    },
    /// The person in screen session `number` pressed Ctrl+Alt+T: authd
    /// starts a terminal in it, as their own program in their own
    /// domain, as it starts their first (sessiond's to ask). For the log
    /// its first program is `actions log --wait` in place of the shell:
    /// the person chose Open the actions log.
    ScreenTerminal {
        /// The session.
        number: u64,
        /// What it shows.
        shows: TerminalShows,
    },
    /// The desktop of screen session `number` starts the app `id` in it,
    /// as it starts a terminal: with no program of the person's between
    /// (ADR 1098). One started for a call an AI client made does not open
    /// in front, and has no `activation`.
    ScreenApp {
        /// The session.
        number: u64,
        /// The bundle's full ID.
        id: String,
        /// How it opens.
        opens: Opens,
        /// What of it starts: a launcher the person chose, or with none its
        /// first command.
        launched: Option<Launched>,
        /// The activation token of the window server's, by which its window
        /// comes forward, also one of the app that runs already.
        activation: Option<String>,
    },
    /// The person in screen session `number` chose a launcher of the
    /// system's own (launchers(5)): authd starts its program as it starts a
    /// terminal, and in one if the launcher says so. Answered `ok PROCESS`,
    /// or `ok PROCESS terminal` where the process is the system's terminal.
    ScreenProgram {
        /// The session.
        number: u64,
        /// The launcher's ID, the name of its file.
        name: String,
        /// The ID of the launcher's task, if one was chosen.
        task: Option<String>,
        /// The folder it starts in, if one was chosen: an absolute path. It
        /// starts in the person's home folder where they may not enter it.
        folder: Option<String>,
        /// Whom it is started for.
        whom: StartedFor,
        /// As that of [`Request::ScreenApp`]. The system's terminal is given
        /// none, as all that is typed in it would have it.
        activation: Option<String>,
    },
    /// The person in screen session `number` chose a command of their own on
    /// the desktop (launchers(5)): authd starts it as them, in no shell.
    /// Answered `ok PROCESS`, or `ok PROCESS terminal` where the process is
    /// the system's terminal. sessiond's to ask.
    ScreenRun {
        /// The session.
        number: u64,
        /// Whether its window opens in front.
        shown: bool,
        /// Whether it runs in the system's terminal, whose window stays once
        /// it ended.
        terminal: bool,
        /// Whether it runs as the administrator, through elevate(8) in the
        /// terminal.
        administrator: bool,
        /// As that of [`Request::ScreenApp`], for one with windows of its own.
        activation: Option<String>,
        /// The folder it starts in: a whole path, or empty for the person's
        /// home.
        folder: String,
        /// The program, a path or a name to find on the person's `PATH`, and
        /// its arguments.
        words: Vec<String>,
    },
    /// The window server of screen session `number` starts actionsd(8), the
    /// service that answers AI clients for the session's person, and asks
    /// for what it needs: `ok`, with two descriptors, the folder in which
    /// it keeps what it knows of them and a connection to bundled that
    /// speaks for their account (ADR 1098). sessiond's to ask.
    ScreenAiService {
        /// The session.
        number: u64,
    },
    /// The desktop of screen session `number` asks for the notifications:
    /// `ok`, with one descriptor, a connection to notifyd(8) that shows and
    /// answers those of the session's person (ADR 1205). sessiond's to ask.
    ScreenNotifications {
        /// The session.
        number: u64,
    },
    /// Unlocks screen session `number` if `password` is its person's.
    ScreenUnlock {
        /// The session.
        number: u64,
        /// The password to check.
        password: Vec<u8>,
    },
    /// Ends screen session `number`: hangs up its processes, or, when
    /// `forced`, kills them. The account `session`'s or root's to ask.
    EndScreenSession {
        /// The session.
        number: u64,
        /// Whether its processes are killed rather than hung up.
        forced: bool,
    },
    /// Ends the program that `process` is of in screen session `number`,
    /// which does not answer its window server: the app with its runner, or
    /// the process with what it started. Answered `ok` and how many
    /// processes it had. sessiond's to ask, for the session's person.
    EndProgram {
        /// The session.
        number: u64,
        /// The process whose window does not answer.
        process: u64,
    },
    /// Has the program that `process` is of in screen session `number`,
    /// which the person paused, go on: all of its processes. Answered `ok`
    /// and how many they were. sessiond's to ask, for the session's person.
    GoOnProgram {
        /// The session.
        number: u64,
        /// The process whose window is paused.
        process: u64,
    },
    /// The screen sessions' events: the connection stays open, and authd
    /// writes it [`ScreenEvent`](crate::screens::ScreenEvent) lines.
    ScreenEvents,
    /// After sessiond or authd started again: which of the screen
    /// sessions `numbers` authd still keeps, each a
    /// [`KeptScreen`](crate::screens::KeptScreen).
    ScreenSessions {
        /// The sessions sessiond knows.
        numbers: Vec<u64>,
    },
    /// Set the power mode's tune(8) profile (ADR 1209): sessiond's, for
    /// the person in front.
    PowerMode {
        /// The profile.
        profile: String,
    },
    /// Unmount the volume `name` of volumed's list (ADR 1209): sessiond's,
    /// for the person in front. Answered with what to show them.
    EjectVolume {
        /// Its name.
        name: String,
        /// The person's account, which alone is told what came of it.
        account: String,
    },
    /// Who login session `login` is (ADR 1121), as a
    /// [`LoginReport`](crate::screens::LoginReport): root's, the account
    /// `session`'s, and the services' that authd lists to ask.
    SessionOf {
        /// The login session's number.
        login: u64,
    },
    /// Turns the guest on, making its account, or off, removing it (ADR
    /// 1126): root's to ask. `now` ends a guest session that runs first,
    /// which is refused otherwise; it goes with `off` alone.
    Guest {
        /// Whether the guest is to be on.
        on: bool,
        /// Whether a guest session that runs is ended for it.
        now: bool,
    },
    /// Sets account `name`'s picture (ADR 1127) from the memory file sent
    /// with the request's first bytes, or removes it when `remove`: the
    /// person's own, or root's for anyone; never the guest's. authd checks
    /// the kind, size and header and never decodes it.
    SetPicture {
        /// The account.
        name: String,
        /// Whether the picture is removed, with no file sent.
        remove: bool,
    },
    /// More time past managed person `name`'s hours, asked at their lock
    /// screen when time is up (ADR 1111): the account `session`'s to ask,
    /// with the person's own password, as [`Request::AskTime`] from them.
    AskTimeFor {
        /// The person.
        name: String,
        /// Their password.
        password: Vec<u8>,
        /// How many minutes, 1 to [`managed::MORE_MAX`].
        minutes: u32,
    },
    /// Opens `name`'s screen session with no password, as root's `session
    /// start` and the boot's automatic sign-in ask sessiond to: the
    /// account `session`'s to ask, with the two descriptors of
    /// [`Request::ScreenSession`], and answered as it is. `command`, when
    /// not empty, takes the place of the person's `at_sign_in` list.
    ScreenStart {
        /// The person.
        name: String,
        /// Whether it is the automatic sign-in, which an administrator's
        /// account is refused (SES-104).
        auto: bool,
        /// The program and its arguments to start in place of the
        /// person's own; empty for theirs.
        command: Vec<String>,
    },
}

/// What kind of account [`Request::Add`] makes (ADR 1110).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An administrator's, in the admins group.
    Administrator,
    /// A Standard account.
    Standard,
    /// A Standard account with rules its managers, named here, set.
    Managed(Vec<String>),
}

/// The longest field of an [`InstallCheck`] that a person reads, in bytes:
/// bundled cuts names to fewer characters than this for its sheets.
pub const INSTALL_FIELD_MAX: usize = 200;

/// What bundled(8) says of a bundle a person is about to install for
/// themselves, for [`Request::InstallCheck`] (ADR 1113).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallCheck {
    /// The person's number.
    pub number: u32,
    /// Whether it replaces a version they have, and then asks for
    /// [`InstallCheck::asks_for`] more than that one did.
    pub update: bool,
    /// Its ID.
    pub id: String,
    /// Its publisher's key, as bundled writes it.
    pub key: String,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its publisher's name, as its manifest gives it.
    pub publisher: String,
    /// What it asks for, as its sheet names it: everything for a first
    /// install, what is more for an update.
    pub asks_for: Vec<String>,
}

impl InstallCheck {
    /// The request's fields, after its verb.
    fn fields(&self) -> [Vec<u8>; 8] {
        let kind: &[u8] = if self.update { b"update" } else { b"first" };
        [
            self.number.to_string().into_bytes(),
            kind.to_vec(),
            self.id.clone().into_bytes(),
            self.key.clone().into_bytes(),
            self.name.clone().into_bytes(),
            self.version.clone().into_bytes(),
            self.publisher.clone().into_bytes(),
            self.asks_for.join("\n").into_bytes(),
        ]
    }

    /// The check in `fields`, after its verb; `None` for fields that are
    /// not one, or a text a person reads longer than
    /// [`INSTALL_FIELD_MAX`] or holding a control character.
    fn from_fields(fields: &[&[u8]]) -> Option<InstallCheck> {
        let [number, kind, id, key, name, version, publisher, asks_for] = fields else {
            return None;
        };
        let text = |field: &[u8]| {
            let text = std::str::from_utf8(field).ok()?;
            let shown = text.len() <= INSTALL_FIELD_MAX && !text.chars().any(char::is_control);
            shown.then(|| text.to_string())
        };
        let update = match *kind {
            b"first" => false,
            b"update" => true,
            _ => return None,
        };
        let asks_for = std::str::from_utf8(asks_for).ok()?;
        let asks_for: Vec<String> = asks_for
            .split('\n')
            .filter(|item| !item.is_empty())
            .map(|item| text(item.as_bytes()))
            .collect::<Option<_>>()?;
        Some(InstallCheck {
            number: std::str::from_utf8(number).ok()?.parse().ok()?,
            update,
            id: text(id)?,
            key: text(key)?,
            name: text(name)?,
            version: text(version)?,
            publisher: text(publisher)?,
            asks_for,
        })
    }
}

/// The fields of a change to a managed account's rules, after the
/// account's name and the password: a key and a value each.
fn rules_fields(change: &RulesChange) -> Vec<Vec<u8>> {
    let mut fields = Vec::new();
    if let Some(installs) = change.installs {
        fields.extend([b"installs".to_vec(), installs.word().as_bytes().to_vec()]);
    }
    if let Some(places) = change.places {
        fields.extend([b"places".to_vec(), places.to_string().into_bytes()]);
    }
    if let Some(hours) = &change.hours {
        fields.extend([b"hours".to_vec(), managed::windows_text(hours).into_bytes()]);
    }
    if let Some(more) = change.more {
        fields.extend([b"more".to_vec(), more.to_string().into_bytes()]);
    }
    if let Some(ai_actions) = change.ai_actions {
        fields.extend([b"ai-actions".to_vec(), ai_actions.word().as_bytes().to_vec()]);
    }
    if let Some(connecting) = change.connecting {
        fields.extend([b"connecting".to_vec(), connecting.word().as_bytes().to_vec()]);
    }
    if let Some(sharing) = change.sharing {
        fields.extend([b"sharing".to_vec(), sharing.word().as_bytes().to_vec()]);
    }
    fields
}

/// The change in `pairs`, as [`rules_fields`] made them; `None` for pairs
/// that are not one, or that change nothing.
fn rules_change(pairs: &[&[u8]]) -> Option<RulesChange> {
    let (pairs, rest) = pairs.as_chunks::<2>();
    if !rest.is_empty() || pairs.is_empty() {
        return None;
    }
    let mut change = RulesChange::default();
    for [key, value] in pairs {
        let value = std::str::from_utf8(value).ok()?;
        match *key {
            b"installs" if change.installs.is_none() => {
                change.installs = Some(Installs::parse(value)?);
            }
            b"places" if change.places.is_none() => {
                change.places = Some(Places::parse(value).ok()?);
            }
            b"hours" if change.hours.is_none() => {
                change.hours = Some(managed::parse_windows(value).ok()?);
            }
            b"more" if change.more.is_none() => {
                let minutes: u32 = value.parse().ok()?;
                if minutes > managed::MORE_MAX {
                    return None;
                }
                change.more = Some(minutes);
            }
            b"ai-actions" if change.ai_actions.is_none() => {
                change.ai_actions = Some(AiActions::parse(value)?);
            }
            b"connecting" if change.connecting.is_none() => {
                change.connecting = Some(Allows::parse(value)?);
            }
            b"sharing" if change.sharing.is_none() => {
                change.sharing = Some(Allows::parse(value)?);
            }
            _ => return None,
        }
    }
    Some(change)
}

/// The managers' names, as a field gives them: with commas between.
fn names_of(field: &str) -> Vec<String> {
    field.split(',').filter(|name| !name.is_empty()).map(str::to_string).collect()
}

/// The fields of a [`Request::GroupMembers`] change: `set` and the
/// members, or `change`, those put in and those taken out.
fn members_fields(change: &Members) -> Vec<Vec<u8>> {
    match change {
        Members::Set(members) => vec![b"set".to_vec(), members.join(",").into_bytes()],
        Members::Change { add, remove } => {
            vec![b"change".to_vec(), add.join(",").into_bytes(), remove.join(",").into_bytes()]
        }
    }
}

/// What a helper signs in to a help session with (ADR 0540).
#[derive(Clone, PartialEq, Eq)]
pub enum HelpProof {
    /// The session's code, as typed for the SSH password.
    Code(String),
    /// The session's key: what the client signed and its signature, as
    /// [`SshProof::Key`].
    Key {
        /// What the client signed.
        signed: Vec<u8>,
        /// The signature.
        signature: Vec<u8>,
    },
}

/// authd's answer to [`Request::NeverBlock`] that changed the list.
pub const NEVER_CHANGED: &str = "changed";

/// authd's answer to [`Request::NeverBlock`] that found the list as asked.
pub const NEVER_AS_IT_WAS: &str = "as it was";

/// The name a helper signs in with over SSH (ADR 0540): no account's, and
/// one no account may take.
pub const HELP_NAME: &str = "help";

/// The shortest help session, in minutes.
pub const HELP_MINUTES_MIN: u32 = 5;

/// The longest help session, in minutes: 8 hours.
pub const HELP_MINUTES_MAX: u32 = 480;

/// A help session's length unless it is given one, in minutes.
pub const HELP_MINUTES_DEFAULT: u32 = 60;

/// How long elevate runs in a help screen once its owner allows it, in
/// minutes.
pub const HELP_ELEVATE_MINUTES: u32 = 15;

/// The characters of a help session's code: 32, with no I, O, 0 or 1,
/// which look alike, so that each holds 5 bits.
pub const HELP_CODE_LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// How many characters a help session's code has: 80 bits.
pub const HELP_CODE_LENGTH: usize = 16;

/// The file that is there while a help session waits for a code, which
/// sshd looks for to take passwords for [`HELP_NAME`].
pub const HELP_WAITING: &str = "/system/live/authd/help-waiting";

/// The file that is there while sshd runs for a help session alone
/// (`--open-ssh`): sshd then takes [`HELP_NAME`]'s sign-ins and no other.
pub const HELP_ONLY: &str = "/system/live/authd/help-only";

/// Where the help sessions' transcripts are kept, `ID.log` each.
pub const HELP_FOLDER: &str = "/system/state/help";

/// Why authd refuses what would ask for a password inside a help screen,
/// where the helper could fake the question and read the answer.
pub const HELP_NO_PASSWORDS: &str = "in a help session, nothing asks for your password: run it \
                                     from another terminal";

/// `typed`, a help session's code as a person types it, without its
/// dashes and spaces and in capitals, if it is one.
#[must_use]
pub fn help_code(typed: &str) -> Option<String> {
    let code: String =
        typed.chars().filter(|c| *c != '-' && *c != ' ').map(|c| c.to_ascii_uppercase()).collect();
    let letters = code.bytes().all(|b| HELP_CODE_LETTERS.contains(&b));
    (code.len() == HELP_CODE_LENGTH && letters).then_some(code)
}

/// `code` as it is shown: in fours, with dashes between them.
#[must_use]
pub fn help_code_shown(code: &str) -> String {
    code.as_bytes()
        .chunks(4)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

/// The most a help session's transcript holds, in bytes: sshd ends the
/// helper's connection before a line would take it past this, so that
/// nothing the helper types goes unkept.
pub const HELP_TRANSCRIPT_MAX: u64 = 1 << 20;

/// A help session's transcript line (ADR 0540): `SECONDS KIND TEXT`,
/// with what `text` holds that is not printable shown as
/// [`help_printable`] shows it, so that one line stays one. authd writes
/// the session's steps, and sshd each line the helper types.
#[must_use]
pub fn help_transcript_line(seconds: u64, kind: &str, text: &[u8]) -> String {
    format!("{seconds} {kind} {}\n", help_printable(text))
}

/// `bytes` as a transcript keeps them: control characters as `^X`, other
/// bytes outside printable ASCII as `\xNN`, and a backslash doubled.
#[must_use]
pub fn help_printable(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for &byte in bytes {
        match byte {
            b'\\' => text.push_str("\\\\"),
            b' '..=b'~' => text.push(char::from(byte)),
            0..=0x1f => {
                text.push('^');
                text.push(char::from(byte + 0x40));
            }
            0x7f => text.push_str("^?"),
            _ => text.push_str(&format!("\\x{byte:02x}")),
        }
    }
    text
}

/// The longest line of a helper's a transcript keeps as one: a longer
/// one, such as a paste with no line end, is kept in lines of this many
/// bytes.
pub const HELP_LINE_MAX: usize = 1024;

/// What a helper types, cut into the lines a help session's transcript
/// keeps (ADR 0540): a carriage return or a line feed ends a line, a line
/// feed right after a carriage return ends none, and a line ends once it
/// has [`HELP_LINE_MAX`] bytes.
#[derive(Default)]
pub struct HelpLines {
    /// What was typed since the end of the last line.
    line: Vec<u8>,
    /// Whether the last byte ended a line with a carriage return.
    after_return: bool,
}

impl HelpLines {
    /// Takes `bytes`, as typed, and gives each line they end.
    pub fn take(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut ended = Vec::new();
        for &byte in bytes {
            match byte {
                b'\n' if self.after_return => self.after_return = false,
                b'\r' | b'\n' => {
                    ended.push(std::mem::take(&mut self.line));
                    self.after_return = byte == b'\r';
                }
                _ => {
                    self.after_return = false;
                    self.line.push(byte);
                    if self.line.len() >= HELP_LINE_MAX {
                        ended.push(std::mem::take(&mut self.line));
                    }
                }
            }
        }
        ended
    }

    /// The line not ended yet.
    #[must_use]
    pub fn rest(&self) -> &[u8] {
        &self.line
    }

    /// The line not ended yet, ended, if anything was typed of it: as the
    /// helper's connection ends.
    pub fn end(&mut self) -> Option<Vec<u8>> {
        (!self.line.is_empty()).then(|| std::mem::take(&mut self.line))
    }
}

/// What authd answers a `help-start` with: `ID UNTIL CODE HOSTKEY`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpStarted {
    /// The session's ID, a few lowercase letters and digits.
    pub id: String,
    /// When it ends, in seconds since 1970.
    pub until: i64,
    /// The code, or `None` when a key signs the helper in.
    pub code: Option<String>,
    /// The fingerprint of sshd's host key, `SHA256:...`, if it has one.
    pub host_key: Option<String>,
}

impl HelpStarted {
    /// Its words in authd's answer.
    #[must_use]
    pub fn words(&self) -> String {
        format!(
            "{} {} {} {}",
            self.id,
            self.until,
            self.code.as_deref().unwrap_or("-"),
            self.host_key.as_deref().unwrap_or("-")
        )
    }

    /// The answer `words` says, as [`HelpStarted::words`] made them.
    #[must_use]
    pub fn from_words(words: &str) -> Option<HelpStarted> {
        let [id, until, code, host_key] = words.split(' ').collect::<Vec<_>>()[..] else {
            return None;
        };
        let given = |word: &str| (word != "-").then(|| word.to_string());
        Some(HelpStarted {
            id: id.to_string(),
            until: until.parse().ok()?,
            code: given(code),
            host_key: given(host_key),
        })
    }
}

/// Why a help session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpEnded {
    /// Its owner ended it: Ctrl-], or `help-session end`.
    Owner,
    /// Its time was up.
    Deadline,
    /// The helper's connection closed.
    Helper,
    /// The shell in the help screen ended.
    Session,
    /// Wrong codes spent its code, and no key signs a helper in.
    Spent,
    /// It could not start.
    Refused,
}

impl HelpEnded {
    /// Its word in a line.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            HelpEnded::Owner => "owner",
            HelpEnded::Deadline => "deadline",
            HelpEnded::Helper => "helper",
            HelpEnded::Session => "session",
            HelpEnded::Spent => "spent",
            HelpEnded::Refused => "refused",
        }
    }

    /// The one `word` names.
    #[must_use]
    pub fn from_word(word: &str) -> Option<HelpEnded> {
        [
            HelpEnded::Owner,
            HelpEnded::Deadline,
            HelpEnded::Helper,
            HelpEnded::Session,
            HelpEnded::Spent,
            HelpEnded::Refused,
        ]
        .into_iter()
        .find(|ended| ended.word() == word)
    }
}

/// What authd tells help-session(1) about its session, a line each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpEvent {
    /// The helper signed in from `address`, with the key whose
    /// fingerprint is `key`, or `code`.
    Helper {
        /// Their address.
        address: String,
        /// Their key's fingerprint, or `code`.
        key: String,
    },
    /// So many minutes are left.
    Left {
        /// The minutes.
        minutes: u32,
    },
    /// Its owner let elevate run for so many minutes.
    Elevate {
        /// The minutes.
        minutes: u32,
    },
    /// Five wrong codes spent the code.
    Spent,
    /// It ended, and why.
    Ended(HelpEnded),
}

impl HelpEvent {
    /// Its line, with its newline.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            HelpEvent::Helper { address, key } => format!("helper {address} {key}\n"),
            HelpEvent::Left { minutes } => format!("left {minutes}\n"),
            HelpEvent::Elevate { minutes } => format!("elevate {minutes}\n"),
            HelpEvent::Spent => "spent\n".into(),
            HelpEvent::Ended(why) => format!("ended {}\n", why.word()),
        }
    }

    /// The event `line` says, without its newline.
    #[must_use]
    pub fn parse(line: &str) -> Option<HelpEvent> {
        let words: Vec<&str> = line.trim_end_matches('\n').split(' ').collect();
        match words[..] {
            ["helper", address, key] => {
                Some(HelpEvent::Helper { address: address.into(), key: key.into() })
            }
            ["left", minutes] => Some(HelpEvent::Left { minutes: minutes.parse().ok()? }),
            ["elevate", minutes] => Some(HelpEvent::Elevate { minutes: minutes.parse().ok()? }),
            ["spent"] => Some(HelpEvent::Spent),
            ["ended", why] => HelpEnded::from_word(why).map(HelpEvent::Ended),
            _ => None,
        }
    }
}

/// A help session's transcript, as authd lists them: `ID OWNER STARTED
/// ENDED`, the times in seconds since 1970, ENDED 0 while it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpKept {
    /// The session's ID.
    pub id: String,
    /// Whose it was.
    pub owner: String,
    /// When it started.
    pub started: i64,
    /// When it ended, or 0.
    pub ended: i64,
}

impl HelpKept {
    /// Its words in authd's answer.
    #[must_use]
    pub fn words(&self) -> String {
        format!("{} {} {} {}", self.id, self.owner, self.started, self.ended)
    }

    /// The transcript `words` says.
    #[must_use]
    pub fn from_words(words: &str) -> Option<HelpKept> {
        let [id, owner, started, ended] = words.split(' ').collect::<Vec<_>>()[..] else {
            return None;
        };
        Some(HelpKept {
            id: id.into(),
            owner: owner.into(),
            started: started.parse().ok()?,
            ended: ended.parse().ok()?,
        })
    }
}

/// Why authd refuses a password from an address it blocked (ADR 0479),
/// unread: the answer begins with it, and says for how long.
pub const BLOCKED: &str = "this address is blocked for guessing passwords";

/// A block, as authd answers [`Request::Blocked`]: `ADDRESS UNTIL TIMES
/// WHY`, as `203.0.113.9 1794652320 2 5 wrong passwords over SSH in 2
/// minutes, for root`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedEntry {
    /// The address, or the IPv6 network of 64 bits, as
    /// `2001:db8:4:7::/64`.
    pub address: String,
    /// When it ends, in seconds since 1970.
    pub until: i64,
    /// How many blocks of it came one after another, each within a day
    /// of the end of the one before, this one counted.
    pub times: u32,
    /// Why it was blocked.
    pub why: String,
}

impl BlockedEntry {
    /// Its words in authd's answer, kept to one line with no tab.
    #[must_use]
    pub fn words(&self) -> String {
        let why: String = self.why.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        format!("{} {} {} {why}", self.address, self.until, self.times)
    }

    /// The block `words` says, as [`BlockedEntry::words`] made them.
    #[must_use]
    pub fn from_words(words: &str) -> Option<BlockedEntry> {
        let [address, until, times, why] = words.splitn(4, ' ').collect::<Vec<_>>()[..] else {
            return None;
        };
        Some(BlockedEntry {
            address: address.to_string(),
            until: until.parse().ok()?,
            times: times.parse().ok()?,
            why: why.to_string(),
        })
    }

    /// The answer to [`Request::Blocked`] that lists `entries`.
    #[must_use]
    pub fn list(entries: &[BlockedEntry]) -> String {
        entries.iter().map(BlockedEntry::words).collect::<Vec<_>>().join("\t")
    }

    /// The blocks an answer to [`Request::Blocked`] lists, those that
    /// read.
    #[must_use]
    pub fn parse_list(answer: &str) -> Vec<BlockedEntry> {
        answer.split('\t').filter_map(BlockedEntry::from_words).collect()
    }
}

/// Whether a person's jobs run while they are signed out (ADR 0478), as
/// authd answers [`Request::KeepRunning`]: `CHOSEN DEFAULT BAR`, each a
/// word, as `default off allowed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepRunning {
    /// What they chose, or `None` for the system's default.
    pub chosen: Option<bool>,
    /// The system's default, off unless /system/settings/jobs.toml says
    /// otherwise (the `server` preset turns it on).
    pub default: bool,
    /// Whether an administrator barred it for their account.
    pub barred: bool,
}

impl KeepRunning {
    /// Whether their jobs run while they are signed out.
    #[must_use]
    pub fn on(self) -> bool {
        !self.barred && self.chosen.unwrap_or(self.default)
    }

    /// Its words in authd's answer.
    #[must_use]
    pub fn words(self) -> String {
        let word = |on: bool| if on { "on" } else { "off" };
        format!(
            "{} {} {}",
            self.chosen.map_or("default", word),
            word(self.default),
            if self.barred { "barred" } else { "allowed" }
        )
    }

    /// The setting `words` says, as [`KeepRunning::words`] made them.
    #[must_use]
    pub fn from_words(words: &str) -> Option<KeepRunning> {
        let on = |word: &str| match word {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        match words.split(' ').collect::<Vec<_>>()[..] {
            [chosen, default, bar] => Some(KeepRunning {
                chosen: if chosen == "default" { None } else { Some(on(chosen)?) },
                default: on(default)?,
                barred: match bar {
                    "barred" => true,
                    "allowed" => false,
                    _ => return None,
                },
            }),
            _ => None,
        }
    }
}

/// The most jobs authd runs at once (ADR 0478): timerd starts no more,
/// and holds the rest until one ends.
pub const JOBS_MAX: usize = 16;

/// The most commands that run at once as an administrator for the web
/// console, everyone's together (ADR 0514): admind asks for no more.
pub const CONSOLE_ELEVATED_MAX: usize = 32;

/// The most of people's own commands that authd runs at once for the web
/// console, everyone's together (ADR 1150): admind asks for no more, and
/// has a task wait until one ends.
pub const CONSOLE_RUNS_MAX: usize = 24;

/// Why a job did not run: its owner is signed out, and does not keep
/// their jobs running.
pub const JOB_SIGNED_OUT: &str = "its owner is signed out and does not keep their jobs running: crontab --keep-running on \
     turns that on";
/// Why a job did not run: its owner is signed out, and an administrator
/// barred their jobs from running then.
pub const JOB_BARRED: &str =
    "its owner is signed out, and an administrator barred their jobs from running then";
/// Why a job did not run: its owner's account is disabled.
pub const JOB_DISABLED: &str = "its owner's account is disabled";
/// Why a job did not run: its owner's account ended (ADR 1115).
pub const JOB_ENDED: &str = "its owner's account has ended";
/// Why a job did not run: its owner's account is managed, and outside its
/// sign-in hours (ADR 1112).
pub const JOB_OUT_OF_HOURS: &str = "its owner is outside their sign-in hours";
/// Why a job did not run: its owner is no person's account, nor root's.
pub const JOB_NO_USER: &str = "its owner is no person's account";
/// Why a job did not run: its owner is the guest, who has no jobs (ADR
/// 1126).
pub const JOB_GUEST: &str = "its owner is the guest, whose jobs never run";

/// The longest name of an entry in a keyring, in bytes.
pub const KEYRING_NAME_MAX: usize = 256;

/// The longest secret a keyring keeps, in bytes: room for a token, a
/// passphrase, or a few Kerberos tickets; in hexadecimal it fits in
/// [`REQUEST_MAX`].
pub const KEYRING_SECRET_MAX: usize = 16 * 1024;

/// Whether `name` may name an entry in a keyring: text of at most
/// [`KEYRING_NAME_MAX`] bytes, with no control characters, so that a list
/// of names separated by tabs reads back.
pub fn keyring_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= KEYRING_NAME_MAX && !name.chars().any(char::is_control)
}

/// What the names of the entries begin with that the app `id` keeps in its
/// person's keyring (ADR 0396).
pub fn keyring_of_app(id: &str) -> String {
    format!("app {id} ")
}

/// How a person signed in over SSH, which authd checks again for each
/// session (ADRs 0347 and 0348).
#[derive(Clone, PartialEq, Eq)]
pub enum SshProof {
    /// With a key: what the client signed and its signature.
    Key {
        /// What the client signed (RFC 4252 7): the session's
        /// identifier, then its sign-in request up to the signature.
        signed: Vec<u8>,
        /// The signature: its algorithm's name, then its bytes.
        signature: Vec<u8>,
    },
    /// With a password: the ticket authd answered it with
    /// ([`Request::SshPassword`]).
    Ticket(Vec<u8>),
}

/// What an SSH client asked a session to run (RFC 4254 6.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshRun {
    /// The person's shell.
    Shell,
    /// A command, which their shell runs.
    Command(Vec<u8>),
    /// The SFTP subsystem, which scp uses too: OpenSSH's sftp-server
    /// (ADR 0348).
    Sftp,
    /// The connection's forwarder, `sshd --forward`, which makes the
    /// connections the client forwards and listens on the ports it asks
    /// for, with the network of the person's session (ADR 0349).
    Forward,
}

/// The length of a ticket authd gives for a password over SSH, in bytes.
pub const SSH_TICKET_LENGTH: usize = 32;

/// What came of a prompt on a console.
#[derive(PartialEq, Eq)]
pub enum Prompted {
    /// The password typed.
    Password(Vec<u8>),
    /// What was typed to open a locked drive, at a [`Prompt::ScreenDrive`].
    DriveKey {
        /// The drive's password or its recovery key.
        key: Vec<u8>,
        /// Whether it is to be kept in the person's keyring.
        keep: bool,
    },
    /// What the person chose at a [`Prompt::Choose`].
    Chose(Choice),
    /// The person closed the prompt, with Esc or Ctrl+C.
    Cancelled,
    /// The terminal is not a console's: the asker asks itself.
    Elsewhere,
}

impl Prompted {
    /// Overwrites what was typed.
    pub fn wipe(&mut self) {
        match self {
            Prompted::Password(typed) | Prompted::DriveKey { key: typed, .. } => wipe(typed),
            Prompted::Chose(_) | Prompted::Cancelled | Prompted::Elsewhere => {}
        }
    }
}

/// Shows what kind of answer it is, and never a password's bytes.
impl std::fmt::Debug for Prompted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Prompted::Password(_) => write!(f, "Password(..)"),
            Prompted::DriveKey { keep, .. } => write!(f, "DriveKey {{ keep: {keep} }}"),
            Prompted::Chose(choice) => write!(f, "Chose({})", choice.word()),
            Prompted::Cancelled => write!(f, "Cancelled"),
            Prompted::Elsewhere => write!(f, "Elsewhere"),
        }
    }
}

/// The kind of a [`Request::Choose`] question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// An app asks for a permission: once, always, or don't allow.
    Permission,
    /// The same, for one that reaches what other apps keep: with a
    /// warning.
    Warning,
    /// Giving an app a permission with `bundle grant`: yes or no.
    Grant,
    /// Having an app open files or links by itself: yes or no.
    Opener,
}

impl Question {
    /// Its word in a request and a prompt line.
    pub fn word(self) -> &'static str {
        match self {
            Question::Permission => "permission",
            Question::Warning => "warning",
            Question::Grant => "grant",
            Question::Opener => "opener",
        }
    }

    /// The question its word names.
    pub fn from_word(word: &str) -> Option<Question> {
        [Question::Permission, Question::Warning, Question::Grant, Question::Opener]
            .into_iter()
            .find(|q| q.word() == word)
    }
}

/// What the person chose at a permission prompt. A yes is
/// [`Choice::Always`] and a no [`Choice::Never`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Allow it this time only.
    Once,
    /// Allow it from now on.
    Always,
    /// Don't allow it.
    Never,
}

impl Choice {
    /// Its word in a request and in authd's answer.
    pub fn word(self) -> &'static str {
        match self {
            Choice::Once => "once",
            Choice::Always => "always",
            Choice::Never => "never",
        }
    }

    /// The choice its word names.
    pub fn from_word(word: &str) -> Option<Choice> {
        [Choice::Once, Choice::Always, Choice::Never].into_iter().find(|c| c.word() == word)
    }
}

/// authd's answer to a [`Request::Choose`] the person closed.
pub const CANCELLED: &str = "cancelled";
/// authd's answer to a [`Request::Choose`] no console can ask.
pub const ELSEWHERE: &str = "elsewhere";

/// What an [`Request::Elevate`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The command, found in the system's own commands.
    Command,
    /// Root's shell, in the directory asked for (`sudo -s`).
    Shell,
    /// Root's shell as a login shell, in root's home (`sudo -i`).
    Login,
}

impl Mode {
    fn word(self) -> &'static [u8] {
        match self {
            Mode::Command => b"command",
            Mode::Shell => b"shell",
            Mode::Login => b"login",
        }
    }

    fn of(word: &[u8]) -> Option<Mode> {
        match word {
            b"command" => Some(Mode::Command),
            b"shell" => Some(Mode::Shell),
            b"login" => Some(Mode::Login),
            _ => None,
        }
    }
}

/// What `ok` says to an `elevate`, `unlock`, `rules` or `answer` request
/// that needs a password and came without one.
pub const NEEDS_PASSWORD: &str = "password";

/// What `ok` says to a [`Request::InstallCheck`] for a person who may
/// install the bundle.
pub const INSTALL_ALLOWED: &str = "allowed";

/// What `ok` says to a [`Request::AskTime`] on every account, so that it
/// tells nothing of whether the account is managed.
pub const SENT: &str = "sent";

/// What `ok` says, followed by the ask's number, to a
/// [`Request::InstallCheck`] or [`Request::AskAiActions`] that filed an ask
/// for the person's managers: `asked 12`.
pub const ASKED: &str = "asked ";

/// The number of the ask an answer of [`ASKED`] names.
pub fn asked(answer: &str) -> Option<u64> {
    answer.strip_prefix(ASKED)?.parse().ok()
}

/// Why a wrong password, or a name there is not, is refused: the same
/// words for both.
pub const WRONG_PASSWORD: &str = "the name or the password is wrong";

/// The fields of an optional password: whether there is one, or whether
/// the console may ask for it, then it.
fn password_fields(password: &Option<Vec<u8>>, ask: bool) -> [&[u8]; 2] {
    match password {
        Some(password) => [b"password", password],
        None if ask => [b"ask", b""],
        None => [b"none", b""],
    }
}

/// `texts` as the last fields of a request, no more of them than up to the
/// last that is there. One before that which is not there is an empty field.
fn up_to_the_last(texts: [Option<&String>; 3]) -> impl Iterator<Item = &[u8]> {
    let there = texts.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
    texts.into_iter().take(there).map(|text| text.map_or(&[][..], |text| text.as_bytes()))
}

/// The texts that [`up_to_the_last`] made `fields` of; none if they are no
/// such.
fn those_there(fields: &[&[u8]]) -> Option<[Option<String>; 3]> {
    let mut texts = [None, None, None];
    for (at, field) in fields.iter().enumerate() {
        let text = std::str::from_utf8(field).ok()?;
        *texts.get_mut(at)? = Some(text.to_owned()).filter(|text| !text.is_empty());
    }
    Some(texts)
}

/// Whether `name` is an AI client's as a manager reads it: a text there
/// is, of at most [`INSTALL_FIELD_MAX`] bytes, with no control character.
fn is_client_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= INSTALL_FIELD_MAX && !name.chars().any(char::is_control)
}

/// The optional password in `kind` and `password`, and whether the
/// console may ask for one, as [`password_fields`] made them.
fn password_of(kind: &[u8], password: &[u8]) -> Option<(Option<Vec<u8>>, bool)> {
    match kind {
        b"password" => Some((Some(password.to_vec()), false)),
        b"none" if password.is_empty() => Some((None, false)),
        b"ask" if password.is_empty() => Some((None, true)),
        _ => None,
    }
}

/// The lifecycle change in `pairs`, the fields after an `add`'s
/// password: none for none, and `None` for pairs that are not one.
fn lifecycle_of(pairs: &[&[u8]]) -> Option<LifecycleChange> {
    let (pairs, rest) = pairs.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let mut lifecycle = LifecycleChange::default();
    for [key, value] in pairs {
        if !lifecycle.take(key, value).ok()? {
            return None;
        }
    }
    Some(lifecycle)
}

impl Request {
    /// What is sent.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Request::Pressed { id, window: Some(window) } => {
                return format!("pressed\0{id}\0yes\0{window}\0").into_bytes();
            }
            Request::Pressed { id, window: None } => {
                return format!("pressed\0{id}\0no\0").into_bytes();
            }
            Request::Left { window: Some(window) } => {
                return format!("left\0{window}\0").into_bytes();
            }
            Request::Left { window: None } => return b"left\0all\0".to_vec(),
            Request::ClientsWork(work) => {
                return format!("clients-work\0{}\0", work.word()).into_bytes();
            }
            _ => {}
        }
        if let Request::Console(console) = self {
            let mut fields = console.fields();
            let mut bytes = b"console\0".to_vec();
            for field in &mut fields {
                bytes.extend_from_slice(field);
                bytes.push(0);
                wipe(field);
            }
            return bytes;
        }
        let id_text;
        let hexed;
        let number;
        let joined;
        let owned: Vec<Vec<u8>>;
        // A secret's hexadecimal, wiped once the request is made.
        let mut secret_hex = Vec::new();
        let fields: Vec<&[u8]> = match self {
            Request::Check { name, password } => vec![b"check", name.as_bytes(), password],
            Request::Passwd { name, current, new } => {
                vec![b"passwd", name.as_bytes(), current, new]
            }
            Request::Add { name, full_name, kind, password, lifecycle } => {
                let mut fields: Vec<&[u8]> = vec![b"add", name.as_bytes(), full_name.as_bytes()];
                match kind {
                    Kind::Administrator => fields.push(b"admin"),
                    Kind::Standard => fields.push(b"user"),
                    Kind::Managed(managers) => {
                        joined = managers.join(",");
                        fields.extend([b"managed".as_slice(), joined.as_bytes()]);
                    }
                }
                fields.push(password);
                // Its lifecycle's pairs come after the password.
                owned = lifecycle.fields();
                fields.extend(owned.iter().map(Vec::as_slice));
                fields
            }
            Request::NeedsOwner => vec![b"needs-owner"],
            Request::Owner { name, full_name, password } => {
                vec![b"owner", name.as_bytes(), full_name.as_bytes(), password]
            }
            Request::Session { name, password, term, command, console } => {
                let mut fields: Vec<&[u8]> =
                    vec![b"session", name.as_bytes(), password, term.as_bytes()];
                // The console's number is the field after the command's,
                // which is then there, empty for no command.
                match (command, console) {
                    (command, Some(console)) => {
                        number = console.to_string();
                        fields.push(command.as_deref().unwrap_or_default().as_bytes());
                        fields.push(number.as_bytes());
                    }
                    (Some(command), None) => fields.push(command.as_bytes()),
                    (None, None) => {}
                }
                fields
            }
            Request::Reset { name, password } => vec![b"reset", name.as_bytes(), password],
            Request::Disable { name } => vec![b"disable", name.as_bytes()],
            Request::Enable { name } => vec![b"enable", name.as_bytes()],
            Request::StepsOf { name } => vec![b"steps-of", name.as_bytes()],
            Request::StepsReset { name } => vec![b"steps-reset", name.as_bytes()],
            Request::TokenRemoveOf { name, token } => {
                vec![b"token-remove-of", name.as_bytes(), token.as_bytes()]
            }
            Request::SecurityKeys { name } => vec![b"security-keys", name.as_bytes()],
            Request::SecurityKeyAdd { name, password, kind, label, uses, pin, card_key } => {
                hexed = [KeyUse::words(uses), hex(card_key), String::new()];
                let (uses, card_key) = (hexed[0].as_bytes(), hexed[1].as_bytes());
                let (name, kind) = (name.as_bytes(), kind.word().as_bytes());
                vec![
                    b"security-key-add",
                    name,
                    password,
                    kind,
                    label.as_bytes(),
                    uses,
                    pin,
                    card_key,
                ]
            }
            Request::SecurityKeyRemove { name, number: key } => {
                number = key.to_string();
                vec![b"security-key-remove", name.as_bytes(), number.as_bytes()]
            }
            Request::KeyProof { name, purpose, pin } => {
                vec![b"key-proof", name.as_bytes(), purpose.word().as_bytes(), pin]
            }
            Request::EndSession { name, session, kill } => {
                number = session.to_string();
                let signal: &[u8] = if *kill { b"kill" } else { b"hang-up" };
                vec![b"end-session", name.as_bytes(), number.as_bytes(), signal]
            }
            Request::Remove { name } => vec![b"remove", name.as_bytes()],
            Request::Service { name, whose, home } => {
                vec![b"service", name.as_bytes(), whose.as_bytes(), home.as_bytes()]
            }
            Request::SocketGroup { name, whose } => {
                vec![b"socket-group", name.as_bytes(), whose.as_bytes()]
            }
            Request::Rename { name, new } => vec![b"rename", name.as_bytes(), new.as_bytes()],
            Request::GroupAdd { name, members } => {
                joined = members.join(",");
                vec![b"group-add", name.as_bytes(), joined.as_bytes()]
            }
            Request::GroupRemove { name } => vec![b"group-remove", name.as_bytes()],
            Request::GroupRename { name, new } => {
                vec![b"group-rename", name.as_bytes(), new.as_bytes()]
            }
            Request::GroupMembers { name, change } => {
                owned = members_fields(change);
                let mut fields: Vec<&[u8]> = vec![b"group-members", name.as_bytes()];
                fields.extend(owned.iter().map(Vec::as_slice));
                fields
            }
            Request::Set {
                name,
                full_name,
                admin,
                without_password,
                console,
                jobs_signed_out,
                managers,
                lifecycle,
            } => {
                let mut fields: Vec<&[u8]> = vec![b"set", name.as_bytes()];
                if let Some(full_name) = full_name {
                    fields.extend([b"full-name".as_slice(), full_name.as_bytes()]);
                }
                let yes = |yes: bool| -> &[u8] { if yes { b"yes" } else { b"no" } };
                if let Some(admin) = admin {
                    fields.extend([b"admin".as_slice(), yes(*admin)]);
                }
                if let Some(without) = without_password {
                    fields.extend([b"without-password".as_slice(), yes(*without)]);
                }
                if let Some(console) = console {
                    fields.extend([b"console".as_slice(), yes(*console)]);
                }
                if let Some(allowed) = jobs_signed_out {
                    let word: &[u8] = if *allowed { b"allowed" } else { b"never" };
                    fields.extend([b"jobs-signed-out".as_slice(), word]);
                }
                if let Some(managers) = managers {
                    joined = managers.join(",");
                    fields.extend([b"managers".as_slice(), joined.as_bytes()]);
                }
                owned = lifecycle.fields();
                fields.extend(owned.iter().map(Vec::as_slice));
                fields
            }
            Request::Lifecycle { name } => vec![b"lifecycle", name.as_bytes()],
            Request::PasswordPolicy { policy: None } => vec![b"password-policy", b"off"],
            Request::PasswordPolicy { policy: Some(policy) } => {
                number = policy.least.to_string();
                let yes = |yes: bool| -> &[u8] { if yes { b"yes" } else { b"no" } };
                vec![
                    b"password-policy",
                    b"least",
                    number.as_bytes(),
                    b"common",
                    yes(policy.common),
                    b"name",
                    yes(policy.name),
                ]
            }
            Request::Elevate {
                mode,
                password,
                ask,
                term,
                directory,
                display,
                language,
                command,
            } => {
                let mut fields: Vec<&[u8]> = vec![b"elevate", mode.word()];
                fields.extend(password_fields(password, *ask));
                fields.extend([term.as_bytes(), directory.as_slice(), display.as_slice()]);
                fields.extend(language.iter().map(String::as_bytes));
                fields.push(b"--");
                fields.extend(command.iter().map(Vec::as_slice));
                fields
            }
            Request::RunApp { id, display } => vec![b"run-app", id.as_bytes(), display],
            Request::RunData { id } => vec![b"run-data", id.as_bytes()],
            Request::AppDesktop => vec![b"app-desktop"],
            Request::AppAgain => vec![b"app-again"],
            Request::Administrator { asked, .. } => vec![b"administrator", asked.as_bytes()],
            Request::Presses => vec![b"presses"],
            // Encoded above.
            Request::Pressed { .. } | Request::Left { .. } | Request::ClientsWork(_) => Vec::new(),
            Request::Files { asked, .. } => vec![b"files", asked.as_bytes()],
            Request::Drives { asked, .. } => vec![b"drives", asked.as_bytes()],
            Request::Unlock { password, ask } => {
                let [kind, password] = password_fields(password, *ask);
                vec![b"unlock", kind, password]
            }
            Request::Forget => vec![b"forget"],
            Request::Prompts { screen: false } => vec![b"prompts"],
            Request::Prompts { screen: true } => vec![b"prompts", b"screen"],
            Request::Prompted { id, typed } => {
                id_text = id.to_string();
                let (kind, password): (&[u8], &[u8]) = match typed {
                    Prompted::Password(password) => (b"password", password),
                    Prompted::DriveKey { key, keep: true } => (b"drive-key-keep", key),
                    Prompted::DriveKey { key, keep: false } => (b"drive-key", key),
                    Prompted::Chose(choice) => (choice.word().as_bytes(), b""),
                    Prompted::Cancelled => (b"cancelled", b""),
                    Prompted::Elsewhere => (b"elsewhere", b""),
                };
                vec![b"prompted", id_text.as_bytes(), kind, password]
            }
            Request::Choose { terminal, login, name, question, text } => {
                id_text = login.to_string();
                vec![
                    b"choose",
                    terminal.as_bytes(),
                    id_text.as_bytes(),
                    name.as_bytes(),
                    question.word().as_bytes(),
                    text.as_bytes(),
                ]
            }
            Request::SharePassword { name, current, new } => {
                let (kind, new): (&[u8], &[u8]) = match new {
                    Some(new) => (b"set", new),
                    None => (b"clear", b""),
                };
                vec![b"share-password", name.as_bytes(), current, kind, new]
            }
            Request::ShareSignIn { from, negotiate, challenge, authenticate } => {
                hexed = [hex(negotiate), hex(challenge), hex(authenticate)];
                let [negotiate, challenge, authenticate] = &hexed;
                vec![
                    b"share-signin",
                    from.as_bytes(),
                    negotiate.as_bytes(),
                    challenge.as_bytes(),
                    authenticate.as_bytes(),
                ]
            }
            Request::EndShares => vec![b"end-shares"],
            Request::NfsWorker { uid } => {
                number = uid.to_string();
                vec![b"nfs-worker", number.as_bytes()]
            }
            Request::SshKey { name, key } => {
                hexed = [hex(key), String::new(), String::new()];
                vec![b"ssh-key", name.as_bytes(), hexed[0].as_bytes()]
            }
            Request::SshPassword { connection, name, password } => {
                vec![b"ssh-password", connection.as_bytes(), name.as_bytes(), password]
            }
            Request::SshSession { connection, name, proof, term, run, language } => {
                let proven: &[u8] = match proof {
                    SshProof::Key { signed, signature } => {
                        hexed = [hex(signed), hex(signature), String::new()];
                        b"key"
                    }
                    SshProof::Ticket(ticket) => {
                        hexed = [hex(ticket), String::new(), String::new()];
                        b"ticket"
                    }
                };
                let (kind, what): (&[u8], &[u8]) = match run {
                    SshRun::Shell => (b"shell", b""),
                    SshRun::Command(command) => (b"command", command),
                    SshRun::Sftp => (b"subsystem", b"sftp"),
                    SshRun::Forward => (b"forward", b""),
                };
                let mut fields: Vec<&[u8]> = vec![
                    b"ssh-session",
                    connection.as_bytes(),
                    name.as_bytes(),
                    proven,
                    hexed[0].as_bytes(),
                    hexed[1].as_bytes(),
                    term.as_bytes(),
                    kind,
                    what,
                ];
                fields.extend(language.iter().map(String::as_bytes));
                fields
            }
            Request::SshEnded { ticket } => {
                hexed = [hex(ticket), String::new(), String::new()];
                vec![b"ssh-ended", hexed[0].as_bytes()]
            }
            Request::KeyringSet { name, secret } => {
                secret_hex = hex(secret).into_bytes();
                vec![b"keyring-set", name.as_bytes(), &secret_hex]
            }
            Request::KeyringGet { name } => vec![b"keyring-get", name.as_bytes()],
            Request::KeyringList => vec![b"keyring-list"],
            Request::KeyringItems => vec![b"keyring-items"],
            Request::SshAgentServes { process } => {
                hexed = [process.to_string(), String::new(), String::new()];
                vec![b"ssh-agent-serves", hexed[0].as_bytes()]
            }
            Request::KeyringItem { name } => vec![b"keyring-item", name.as_bytes()],
            Request::KeyringItemSet { name, about, secret } => {
                hexed = [about.text(), String::new(), String::new()];
                let mut fields = vec![b"keyring-item-set", name.as_bytes(), hexed[0].as_bytes()];
                if let Some(secret) = secret {
                    secret_hex = hex(secret).into_bytes();
                    fields.push(&secret_hex);
                }
                fields
            }
            Request::KeyringRemove { name } => vec![b"keyring-remove", name.as_bytes()],
            Request::KeyringUnlock { password } => vec![b"keyring-unlock", password],
            Request::KeyringLock => vec![b"keyring-lock"],
            Request::KerberosTickets { uid } => {
                number = uid.to_string();
                vec![b"kerberos-tickets", number.as_bytes()]
            }
            Request::Console(_) => unreachable!("sent above"),
            Request::Job { owner, label, folder, command, environment } => {
                let mut fields: Vec<&[u8]> = vec![
                    b"job",
                    owner.as_bytes(),
                    label.as_bytes(),
                    folder.as_bytes(),
                    command.as_bytes(),
                ];
                fields.extend(environment.iter().map(String::as_bytes));
                fields
            }
            Request::KeepRunning => vec![b"keep-running"],
            Request::SetKeepRunning { chosen } => {
                let word: &[u8] = match chosen {
                    Some(true) => b"on",
                    Some(false) => b"off",
                    None => b"default",
                };
                vec![b"keep-running", word]
            }
            Request::SshFailed { connection, name } => {
                vec![b"ssh-failed", connection.as_bytes(), name.as_bytes()]
            }
            Request::Blocked => vec![b"blocked"],
            Request::Unblock { address } => vec![b"unblock", address.as_bytes()],
            Request::NeverBlock { network, remove: false } => {
                vec![b"never-block", network.as_bytes()]
            }
            Request::NeverBlock { network, remove: true } => {
                vec![b"never-block", network.as_bytes(), b"remove"]
            }
            Request::HelpStart { minutes, key, open_ssh, term, password } => {
                number = minutes.to_string();
                hexed =
                    [key.as_deref().map_or_else(String::new, hex), String::new(), String::new()];
                let open: &[u8] = if *open_ssh { b"open-ssh" } else { b"" };
                vec![
                    b"help-start",
                    number.as_bytes(),
                    hexed[0].as_bytes(),
                    open,
                    term.as_bytes(),
                    password,
                ]
            }
            Request::HelpEnd => vec![b"help-end"],
            Request::HelpLog { id: None } => vec![b"help-log"],
            Request::HelpLog { id: Some(id) } => vec![b"help-log", id.as_bytes()],
            Request::HelpAllowElevate { password } => vec![b"help-allow-elevate", password],
            Request::SshHelpKey { key } => {
                hexed = [hex(key), String::new(), String::new()];
                vec![b"ssh-help-key", hexed[0].as_bytes()]
            }
            Request::SshHelp { connection, proof: HelpProof::Code(code) } => {
                vec![b"ssh-help", connection.as_bytes(), b"code", code.as_bytes()]
            }
            Request::SshHelpEnded { id } => vec![b"ssh-help-ended", id.as_bytes()],
            Request::Rules { name, change, password, ask } => {
                let mut fields: Vec<&[u8]> = vec![b"rules", name.as_bytes()];
                if change.is_some() || password.is_some() || *ask {
                    fields.extend(password_fields(password, *ask));
                }
                if let Some(change) = change {
                    owned = rules_fields(change);
                    fields.extend(owned.iter().map(Vec::as_slice));
                }
                fields
            }
            Request::AskTime { minutes } => {
                number = minutes.to_string();
                vec![b"ask-time", number.as_bytes()]
            }
            Request::InstallCheck(check) => {
                owned = check.fields().into();
                let mut fields: Vec<&[u8]> = vec![b"install-check"];
                fields.extend(owned.iter().map(Vec::as_slice));
                fields
            }
            Request::Asks { password, ask } => {
                let mut fields: Vec<&[u8]> = vec![b"asks"];
                if password.is_some() || *ask {
                    fields.extend(password_fields(password, *ask));
                }
                fields
            }
            Request::AiActions { number: person, client } => {
                number = person.to_string();
                vec![b"ai-actions", number.as_bytes(), client.as_bytes()]
            }
            Request::AskAiActions { number: person, client } => {
                number = person.to_string();
                vec![b"ask-ai-actions", number.as_bytes(), client.as_bytes()]
            }
            Request::AnswerAsk { id, yes, password, ask } => {
                id_text = id.to_string();
                let answer: &[u8] = if *yes { b"yes" } else { b"no" };
                let mut fields: Vec<&[u8]> = vec![b"answer", id_text.as_bytes(), answer];
                fields.extend(password_fields(password, *ask));
                fields
            }
            Request::Tiles => vec![b"tiles"],
            Request::ScreenSession { name, password } => {
                vec![b"screen-session", name.as_bytes(), password]
            }
            Request::ScreenNewPassword { ticket, new } => {
                hexed = [hex(ticket), String::new(), String::new()];
                vec![b"screen-new-password", hexed[0].as_bytes(), new]
            }
            Request::ScreenReady { number: session, terminal } => {
                number = session.to_string();
                let mut fields: Vec<&[u8]> = vec![b"screen-ready", number.as_bytes()];
                fields.extend(terminal.then_some(&b"terminal"[..]));
                fields
            }
            Request::ScreenTerminal { number: session, shows } => {
                number = session.to_string();
                let mut fields: Vec<&[u8]> = vec![b"screen-terminal", number.as_bytes()];
                match shows {
                    TerminalShows::Shell => {}
                    TerminalShows::Log => fields.push(b"log"),
                    TerminalShows::LogOf(client) => fields.extend([b"log", client.as_bytes()]),
                }
                fields
            }
            Request::ScreenAiService { number: session } => {
                number = session.to_string();
                vec![b"screen-ai-service", number.as_bytes()]
            }
            Request::ScreenNotifications { number: session } => {
                number = session.to_string();
                vec![b"screen-notifications", number.as_bytes()]
            }
            Request::ScreenApp { number: session, id, opens, launched, activation } => {
                number = session.to_string();
                let mut fields =
                    vec![b"screen-app", number.as_bytes(), id.as_bytes(), opens.word()];
                let launcher = launched.as_ref().map(|launched| &launched.launcher);
                let task = launched.as_ref().and_then(|launched| launched.task.as_ref());
                fields.extend(up_to_the_last([launcher, task, activation.as_ref()]));
                fields
            }
            Request::ScreenProgram { number: session, name, task, folder, whom, activation } => {
                number = session.to_string();
                let mut fields =
                    vec![b"screen-program", number.as_bytes(), whom.word(), name.as_bytes()];
                let more = [task.as_ref(), folder.as_ref(), activation.as_ref()];
                fields.extend(up_to_the_last(more));
                fields
            }
            Request::ScreenRun {
                number: session,
                shown,
                terminal,
                administrator,
                activation,
                folder,
                words,
            } => {
                number = session.to_string();
                let opens: &[u8] = if *shown { b"shown" } else { b"quiet" };
                let place: &[u8] = if *terminal { b"terminal" } else { b"window" };
                let whose: &[u8] = if *administrator { b"administrator" } else { b"person" };
                let mut fields = vec![b"screen-run", number.as_bytes(), opens, place, whose];
                fields.push(activation.as_deref().unwrap_or_default().as_bytes());
                fields.push(folder.as_bytes());
                fields.extend(words.iter().map(String::as_bytes));
                fields
            }
            Request::ScreenUnlock { number: session, password } => {
                number = session.to_string();
                vec![b"screen-unlock", number.as_bytes(), password]
            }
            Request::EndScreenSession { number: session, forced } => {
                number = session.to_string();
                let how: &[u8] = if *forced { b"forced" } else { b"asked" };
                vec![b"end-screen-session", number.as_bytes(), how]
            }
            Request::EndProgram { number: session, process } => {
                number = session.to_string();
                joined = process.to_string();
                vec![b"end-program", number.as_bytes(), joined.as_bytes()]
            }
            Request::GoOnProgram { number: session, process } => {
                number = session.to_string();
                joined = process.to_string();
                vec![b"go-on-program", number.as_bytes(), joined.as_bytes()]
            }
            Request::ScreenEvents => vec![b"screen-events"],
            Request::ScreenSessions { numbers } => {
                joined = numbers.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
                vec![b"screen-sessions", joined.as_bytes()]
            }
            Request::PowerMode { profile } => vec![b"power-mode", profile.as_bytes()],
            Request::EjectVolume { name, account } => {
                vec![b"eject-volume", name.as_bytes(), account.as_bytes()]
            }
            Request::SessionOf { login } => {
                number = login.to_string();
                vec![b"session-of", number.as_bytes()]
            }
            Request::Guest { on: true, .. } => vec![b"guest", b"on"],
            Request::Guest { on: false, now: false } => vec![b"guest", b"off"],
            Request::Guest { on: false, now: true } => vec![b"guest", b"off", b"now"],
            Request::SetPicture { name, remove: false } => vec![b"set-picture", name.as_bytes()],
            Request::SetPicture { name, remove: true } => {
                vec![b"set-picture", name.as_bytes(), b"remove"]
            }
            Request::AskTimeFor { name, password, minutes } => {
                number = minutes.to_string();
                vec![b"ask-time-for", name.as_bytes(), number.as_bytes(), password]
            }
            Request::ScreenStart { name, auto, command } => {
                let how: &[u8] = if *auto { b"auto" } else { b"asked" };
                let mut fields: Vec<&[u8]> = vec![b"screen-start", name.as_bytes(), how];
                fields.extend(command.iter().map(String::as_bytes));
                fields
            }
            Request::SshHelp { connection, proof: HelpProof::Key { signed, signature } } => {
                hexed = [hex(signed), hex(signature), String::new()];
                vec![
                    b"ssh-help",
                    connection.as_bytes(),
                    b"key",
                    hexed[0].as_bytes(),
                    hexed[1].as_bytes(),
                ]
            }
        };
        let mut bytes = Vec::new();
        for field in fields {
            bytes.extend_from_slice(field);
            bytes.push(0);
        }
        wipe(&mut secret_hex);
        bytes
    }

    /// The request in `bytes`, all of what came.
    pub fn decode(bytes: &[u8]) -> Result<Request, String> {
        let malformed = || "a request authd does not know".to_string();
        if bytes.len() > REQUEST_MAX {
            return Err("a request longer than authd reads".into());
        }
        let body = bytes.strip_suffix(&[0]).ok_or_else(malformed)?;
        let fields: Vec<&[u8]> = body.split(|&b| b == 0).collect();
        let text = |field: &[u8]| String::from_utf8(field.to_vec()).map_err(|_| malformed());
        match fields[..] {
            [b"check", name, password] => {
                Ok(Request::Check { name: text(name)?, password: password.to_vec() })
            }
            [b"passwd", name, current, new] => Ok(Request::Passwd {
                name: text(name)?,
                current: current.to_vec(),
                new: new.to_vec(),
            }),
            [b"add", name, full_name, kind @ (b"admin" | b"user"), password, ref pairs @ ..] => {
                Ok(Request::Add {
                    name: text(name)?,
                    full_name: text(full_name)?,
                    kind: if kind == b"admin" { Kind::Administrator } else { Kind::Standard },
                    password: password.to_vec(),
                    lifecycle: lifecycle_of(pairs).ok_or_else(malformed)?,
                })
            }
            [b"add", name, full_name, b"managed", managers, password, ref pairs @ ..] => {
                Ok(Request::Add {
                    name: text(name)?,
                    full_name: text(full_name)?,
                    kind: Kind::Managed(names_of(&text(managers)?)),
                    password: password.to_vec(),
                    lifecycle: lifecycle_of(pairs).ok_or_else(malformed)?,
                })
            }
            [b"needs-owner"] => Ok(Request::NeedsOwner),
            [b"reset", name, password] => {
                Ok(Request::Reset { name: text(name)?, password: password.to_vec() })
            }
            [b"disable", name] => Ok(Request::Disable { name: text(name)? }),
            [b"enable", name] => Ok(Request::Enable { name: text(name)? }),
            [b"steps-of", name] => Ok(Request::StepsOf { name: text(name)? }),
            [b"steps-reset", name] => Ok(Request::StepsReset { name: text(name)? }),
            [b"token-remove-of", name, token] => {
                Ok(Request::TokenRemoveOf { name: text(name)?, token: text(token)? })
            }
            [b"security-keys", name] => Ok(Request::SecurityKeys { name: text(name)? }),
            [b"security-key-add", name, password, kind, label, uses, pin, card_key] => {
                Ok(Request::SecurityKeyAdd {
                    name: text(name)?,
                    password: password.to_vec(),
                    kind: KeyKind::of(&text(kind)?).ok_or_else(malformed)?,
                    label: text(label)?,
                    uses: KeyUse::list(&text(uses)?).ok_or_else(malformed)?,
                    pin: pin.to_vec(),
                    card_key: unhex(&text(card_key)?).ok_or_else(malformed)?,
                })
            }
            [b"security-key-remove", name, number] => Ok(Request::SecurityKeyRemove {
                name: text(name)?,
                number: text(number)?.parse().map_err(|_| malformed())?,
            }),
            [b"key-proof", name, purpose, pin] => Ok(Request::KeyProof {
                name: text(name)?,
                purpose: KeyUse::of(&text(purpose)?).ok_or_else(malformed)?,
                pin: pin.to_vec(),
            }),
            [b"end-session", name, session, signal] => {
                let kill = match signal {
                    b"kill" => true,
                    b"hang-up" => false,
                    _ => return Err(malformed()),
                };
                let session = text(session)?.parse().map_err(|_| malformed())?;
                Ok(Request::EndSession { name: text(name)?, session, kill })
            }
            [b"remove", name] => Ok(Request::Remove { name: text(name)? }),
            [b"service", name, whose, home] => {
                Ok(Request::Service { name: text(name)?, whose: text(whose)?, home: text(home)? })
            }
            [b"socket-group", name, whose] => {
                Ok(Request::SocketGroup { name: text(name)?, whose: text(whose)? })
            }
            [b"rename", name, new] => Ok(Request::Rename { name: text(name)?, new: text(new)? }),
            [b"group-add", name, members] => {
                Ok(Request::GroupAdd { name: text(name)?, members: names_of(&text(members)?) })
            }
            [b"group-remove", name] => Ok(Request::GroupRemove { name: text(name)? }),
            [b"group-rename", name, new] => {
                Ok(Request::GroupRename { name: text(name)?, new: text(new)? })
            }
            [b"group-members", name, b"set", members] => Ok(Request::GroupMembers {
                name: text(name)?,
                change: Members::Set(names_of(&text(members)?)),
            }),
            [b"group-members", name, b"change", add, remove] => Ok(Request::GroupMembers {
                name: text(name)?,
                change: Members::Change {
                    add: names_of(&text(add)?),
                    remove: names_of(&text(remove)?),
                },
            }),
            [b"set", name, ref settings @ ..] => {
                let (mut full_name, mut admin, mut without_password) = (None, None, None);
                let mut console = None;
                let mut jobs_signed_out = None;
                let mut managers = None;
                let mut lifecycle = LifecycleChange::default();
                let (pairs, rest) = settings.as_chunks::<2>();
                if !rest.is_empty() || pairs.is_empty() {
                    return Err(malformed());
                }
                for [key, value] in pairs {
                    if lifecycle.take(key, value).map_err(|()| malformed())? {
                        continue;
                    }
                    match (*key, *value) {
                        (b"full-name", value) if full_name.is_none() => {
                            full_name = Some(text(value)?);
                        }
                        (b"admin", value @ (b"yes" | b"no")) if admin.is_none() => {
                            admin = Some(value == b"yes");
                        }
                        (b"without-password", value @ (b"yes" | b"no"))
                            if without_password.is_none() =>
                        {
                            without_password = Some(value == b"yes");
                        }
                        (b"console", value @ (b"yes" | b"no")) if console.is_none() => {
                            console = Some(value == b"yes");
                        }
                        (b"jobs-signed-out", value @ (b"allowed" | b"never"))
                            if jobs_signed_out.is_none() =>
                        {
                            jobs_signed_out = Some(value == b"allowed");
                        }
                        (b"managers", value) if managers.is_none() => {
                            managers = Some(names_of(&text(value)?));
                        }
                        _ => return Err(malformed()),
                    }
                }
                Ok(Request::Set {
                    name: text(name)?,
                    full_name,
                    admin,
                    without_password,
                    console,
                    jobs_signed_out,
                    managers,
                    lifecycle,
                })
            }
            [b"lifecycle", name] => Ok(Request::Lifecycle { name: text(name)? }),
            [b"password-policy", b"off"] => Ok(Request::PasswordPolicy { policy: None }),
            [b"password-policy", b"least", least, b"common", common, b"name", name] => {
                let yes = |value: &[u8]| match value {
                    b"yes" => Ok(true),
                    b"no" => Ok(false),
                    _ => Err(malformed()),
                };
                let least = text(least)?.parse().map_err(|_| malformed())?;
                if !policy::LEAST.contains(&least) {
                    return Err(malformed());
                }
                let policy = Policy { least, common: yes(common)?, name: yes(name)? };
                Ok(Request::PasswordPolicy { policy: Some(policy) })
            }
            [b"owner", name, full_name, password] => Ok(Request::Owner {
                name: text(name)?,
                full_name: text(full_name)?,
                password: password.to_vec(),
            }),
            [b"session", name, password, term, ref rest @ ..] => {
                // Older sign-in programs send no command, and a session
                // runs one command at most. The console's number comes
                // after the command's field, which is empty for none.
                let (command, console) = match rest {
                    [] => (None, None),
                    [command] => match text(command)? {
                        command if command.is_empty() => return Err(malformed()),
                        command => (Some(command), None),
                    },
                    [command, console] => {
                        let console = text(console)?.parse().map_err(|_| malformed())?;
                        (Some(text(command)?).filter(|c| !c.is_empty()), Some(console))
                    }
                    _ => return Err(malformed()),
                };
                Ok(Request::Session {
                    name: text(name)?,
                    password: password.to_vec(),
                    term: text(term)?,
                    command,
                    console,
                })
            }
            [b"elevate", mode, kind, password, term, directory, display, ref rest @ ..] => {
                let mode = Mode::of(mode).ok_or_else(malformed)?;
                let (password, ask) = password_of(kind, password).ok_or_else(malformed)?;
                // The language settings, up to the first `--`; the command
                // after it.
                let split = rest.iter().position(|f| *f == b"--").ok_or_else(malformed)?;
                let language = rest[..split]
                    .iter()
                    .map(|f| text(f).ok().filter(|t| t.contains('=')).ok_or_else(malformed))
                    .collect::<Result<Vec<_>, _>>()?;
                let command: Vec<Vec<u8>> = rest[split + 1..].iter().map(|f| f.to_vec()).collect();
                if mode == Mode::Command && command.is_empty() {
                    return Err(malformed());
                }
                Ok(Request::Elevate {
                    mode,
                    password,
                    ask,
                    term: text(term)?,
                    directory: directory.to_vec(),
                    display: display.to_vec(),
                    language,
                    command,
                })
            }
            [b"app-desktop"] => Ok(Request::AppDesktop),
            [b"app-again"] => Ok(Request::AppAgain),
            [b"administrator", asked] => {
                Ok(Request::Administrator { asked: text(asked)?, password: None })
            }
            [b"presses"] => Ok(Request::Presses),
            [b"pressed", id, b"no"] => Ok(Request::Pressed {
                id: text(id)?.parse().map_err(|_| malformed())?,
                window: None,
            }),
            [b"pressed", id, b"yes", window] => Ok(Request::Pressed {
                id: text(id)?.parse().map_err(|_| malformed())?,
                window: Some(text(window)?.parse().map_err(|_| malformed())?),
            }),
            [b"left", b"all"] => Ok(Request::Left { window: None }),
            [b"left", window] => {
                Ok(Request::Left { window: Some(text(window)?.parse().map_err(|_| malformed())?) })
            }
            [b"clients-work", word] => {
                let work = ClientsWork::of(&text(word)?).ok_or_else(malformed)?;
                Ok(Request::ClientsWork(work))
            }
            [b"files", asked] => Ok(Request::Files { asked: text(asked)?, password: None }),
            [b"drives", asked] => Ok(Request::Drives { asked: text(asked)?, typed: None }),
            [b"run-app", id, display] => {
                Ok(Request::RunApp { id: text(id)?, display: display.to_vec() })
            }
            [b"run-data", id] => Ok(Request::RunData { id: text(id)? }),
            [b"unlock", kind, password] => {
                let (password, ask) = password_of(kind, password).ok_or_else(malformed)?;
                Ok(Request::Unlock { password, ask })
            }
            [b"forget"] => Ok(Request::Forget),
            [b"prompts"] => Ok(Request::Prompts { screen: false }),
            [b"prompts", b"screen"] => Ok(Request::Prompts { screen: true }),
            [b"prompted", id, kind, password] => {
                let id = text(id)?.parse().map_err(|_| malformed())?;
                let typed = match (kind, password) {
                    (b"password", password) => Prompted::Password(password.to_vec()),
                    (b"drive-key-keep", key) => {
                        Prompted::DriveKey { key: key.to_vec(), keep: true }
                    }
                    (b"drive-key", key) => Prompted::DriveKey { key: key.to_vec(), keep: false },
                    (b"cancelled", b"") => Prompted::Cancelled,
                    (b"elsewhere", b"") => Prompted::Elsewhere,
                    (kind, b"") => {
                        let choice = std::str::from_utf8(kind).ok().and_then(Choice::from_word);
                        Prompted::Chose(choice.ok_or_else(malformed)?)
                    }
                    _ => return Err(malformed()),
                };
                Ok(Request::Prompted { id, typed })
            }
            [b"choose", terminal, login, name, question, words] => {
                let login = text(login)?.parse().map_err(|_| malformed())?;
                let question = Question::from_word(&text(question)?).ok_or_else(malformed)?;
                let (terminal, name, words) = (text(terminal)?, text(name)?, text(words)?);
                let one_line = |t: &str| !t.is_empty() && !t.chars().any(char::is_control);
                if !one_line(&terminal) || !one_line(&name) || !one_line(&words) {
                    return Err(malformed());
                }
                Ok(Request::Choose { terminal, login, name, question, text: words })
            }
            [b"share-password", name, current, kind, new] => {
                let new = match (kind, new) {
                    (b"set", new) => Some(new.to_vec()),
                    (b"clear", b"") => None,
                    _ => return Err(malformed()),
                };
                Ok(Request::SharePassword { name: text(name)?, current: current.to_vec(), new })
            }
            [b"share-signin", from, negotiate, challenge, authenticate] => {
                let bytes = |field: &[u8]| {
                    std::str::from_utf8(field).ok().and_then(unhex).ok_or_else(malformed)
                };
                Ok(Request::ShareSignIn {
                    from: text(from)?,
                    negotiate: bytes(negotiate)?,
                    challenge: bytes(challenge)?,
                    authenticate: bytes(authenticate)?,
                })
            }
            [b"end-shares"] => Ok(Request::EndShares),
            [b"nfs-worker", uid] => {
                let uid = std::str::from_utf8(uid).ok().and_then(|u| u.parse().ok());
                Ok(Request::NfsWorker { uid: uid.ok_or_else(malformed)? })
            }
            [b"ssh-key", name, key] => {
                let key = std::str::from_utf8(key).ok().and_then(unhex).ok_or_else(malformed)?;
                Ok(Request::SshKey { name: text(name)?, key })
            }
            [b"ssh-password", connection, name, password] => Ok(Request::SshPassword {
                connection: text(connection)?,
                name: text(name)?,
                password: password.to_vec(),
            }),
            [
                b"ssh-session",
                connection,
                name,
                proven,
                first,
                second,
                term,
                kind,
                what,
                ref rest @ ..,
            ] => {
                let bytes = |field: &[u8]| {
                    std::str::from_utf8(field).ok().and_then(unhex).ok_or_else(malformed)
                };
                let proof = match proven {
                    b"key" => SshProof::Key { signed: bytes(first)?, signature: bytes(second)? },
                    b"ticket" if second.is_empty() => {
                        let ticket = bytes(first)?;
                        if ticket.len() != SSH_TICKET_LENGTH {
                            return Err(malformed());
                        }
                        SshProof::Ticket(ticket)
                    }
                    _ => return Err(malformed()),
                };
                let run = match (kind, what) {
                    (b"shell", b"") => SshRun::Shell,
                    (b"command", command) if command.len() <= SSH_COMMAND_MAX => {
                        SshRun::Command(command.to_vec())
                    }
                    (b"subsystem", b"sftp") => SshRun::Sftp,
                    (b"forward", b"") => SshRun::Forward,
                    _ => return Err(malformed()),
                };
                let language = rest
                    .iter()
                    .map(|f| text(f).ok().filter(|t| t.contains('=')).ok_or_else(malformed))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Request::SshSession {
                    connection: text(connection)?,
                    name: text(name)?,
                    proof,
                    term: text(term)?,
                    run,
                    language,
                })
            }
            [b"ssh-ended", ticket] => {
                let ticket = std::str::from_utf8(ticket).ok().and_then(unhex);
                match ticket.filter(|t| t.len() == SSH_TICKET_LENGTH) {
                    Some(ticket) => Ok(Request::SshEnded { ticket }),
                    None => Err(malformed()),
                }
            }
            [b"keyring-set", name, secret] => {
                let secret = std::str::from_utf8(secret).ok().and_then(unhex);
                match secret.filter(|s| s.len() <= KEYRING_SECRET_MAX) {
                    Some(secret) => Ok(Request::KeyringSet { name: text(name)?, secret }),
                    None => Err(malformed()),
                }
            }
            [b"keyring-get", name] => Ok(Request::KeyringGet { name: text(name)? }),
            [b"keyring-list"] => Ok(Request::KeyringList),
            [b"keyring-items"] => Ok(Request::KeyringItems),
            [b"ssh-agent-serves", process] => {
                let process = text(process)?.parse().map_err(|_| malformed())?;
                Ok(Request::SshAgentServes { process })
            }
            [b"keyring-item", name] => Ok(Request::KeyringItem { name: text(name)? }),
            [b"keyring-item-set", name, about, ref secret @ ..] => {
                let about = std::str::from_utf8(about).ok().and_then(About::parse);
                let about = about.ok_or_else(malformed)?;
                let secret = match secret {
                    [] => None,
                    [secret] => {
                        let secret = std::str::from_utf8(secret).ok().and_then(unhex);
                        let fits = |secret: &Vec<u8>| secret.len() <= KEYRING_SECRET_MAX;
                        Some(secret.filter(fits).ok_or_else(malformed)?)
                    }
                    _ => return Err(malformed()),
                };
                Ok(Request::KeyringItemSet { name: text(name)?, about, secret })
            }
            [b"keyring-remove", name] => Ok(Request::KeyringRemove { name: text(name)? }),
            [b"keyring-unlock", password] => {
                Ok(Request::KeyringUnlock { password: password.to_vec() })
            }
            [b"keyring-lock"] => Ok(Request::KeyringLock),
            [b"kerberos-tickets", uid] => {
                let uid = std::str::from_utf8(uid).ok().and_then(|u| u.parse().ok());
                Ok(Request::KerberosTickets { uid: uid.ok_or_else(malformed)? })
            }
            [b"console", ref rest @ ..] => {
                Console::decode(rest).map(Request::Console).ok_or_else(malformed)
            }
            [b"job", owner, label, folder, command, ref environment @ ..] => {
                let environment = environment
                    .iter()
                    .map(|f| {
                        text(f)
                            .ok()
                            .filter(|t| t.find('=').is_some_and(|at| at > 0))
                            .ok_or_else(malformed)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let size = command.len() + environment.iter().map(String::len).sum::<usize>();
                let (owner, label, folder) = (text(owner)?, text(label)?, text(folder)?);
                let one_line = |t: &str| !t.is_empty() && !t.chars().any(char::is_control);
                if command.is_empty()
                    || size > JOB_TEXT_MAX
                    || !one_line(&owner)
                    || !one_line(&label)
                    || !folder.starts_with('/')
                {
                    return Err(malformed());
                }
                Ok(Request::Job { owner, label, folder, command: text(command)?, environment })
            }
            [b"keep-running"] => Ok(Request::KeepRunning),
            [b"keep-running", word] => {
                let chosen = match word {
                    b"on" => Some(true),
                    b"off" => Some(false),
                    b"default" => None,
                    _ => return Err(malformed()),
                };
                Ok(Request::SetKeepRunning { chosen })
            }
            [b"ssh-failed", connection, name] => {
                Ok(Request::SshFailed { connection: text(connection)?, name: text(name)? })
            }
            [b"blocked"] => Ok(Request::Blocked),
            [b"unblock", address] => Ok(Request::Unblock { address: text(address)? }),
            [b"never-block", network] => {
                Ok(Request::NeverBlock { network: text(network)?, remove: false })
            }
            [b"never-block", network, b"remove"] => {
                Ok(Request::NeverBlock { network: text(network)?, remove: true })
            }
            [b"help-start", minutes, key, open, term, password] => {
                let minutes = std::str::from_utf8(minutes).ok().and_then(|m| m.parse().ok());
                let key = match key {
                    [] => None,
                    key => {
                        Some(std::str::from_utf8(key).ok().and_then(unhex).ok_or_else(malformed)?)
                    }
                };
                let open_ssh = match open {
                    b"open-ssh" => true,
                    b"" => false,
                    _ => return Err(malformed()),
                };
                Ok(Request::HelpStart {
                    minutes: minutes.ok_or_else(malformed)?,
                    key,
                    open_ssh,
                    term: text(term)?,
                    password: password.to_vec(),
                })
            }
            [b"help-end"] => Ok(Request::HelpEnd),
            [b"ssh-help-ended", id] => Ok(Request::SshHelpEnded { id: text(id)? }),
            [b"rules", name] => {
                Ok(Request::Rules { name: text(name)?, change: None, password: None, ask: false })
            }
            [b"rules", name, kind, password, ref pairs @ ..] => {
                let (password, ask) = password_of(kind, password).ok_or_else(malformed)?;
                // With no pair, the fields are a manager's password to
                // read with, so there is one, or the console is to ask.
                let change = match pairs {
                    [] if password.is_some() || ask => None,
                    _ => Some(rules_change(pairs).ok_or_else(malformed)?),
                };
                Ok(Request::Rules { name: text(name)?, change, password, ask })
            }
            [b"ask-time", minutes] => {
                let minutes: u32 = text(minutes)?.parse().map_err(|_| malformed())?;
                if !(1..=managed::MORE_MAX).contains(&minutes) {
                    return Err(malformed());
                }
                Ok(Request::AskTime { minutes })
            }
            [b"install-check", ref fields @ ..] => {
                Ok(Request::InstallCheck(InstallCheck::from_fields(fields).ok_or_else(malformed)?))
            }
            [b"asks"] => Ok(Request::Asks { password: None, ask: false }),
            [b"asks", kind @ (b"password" | b"ask"), password] => {
                let (password, ask) = password_of(kind, password).ok_or_else(malformed)?;
                Ok(Request::Asks { password, ask })
            }
            [b"ai-actions", number, client] => {
                let number = text(number)?.parse().map_err(|_| malformed())?;
                let client = text(client)?;
                if !client.is_empty() && !is_client_name(&client) {
                    return Err(malformed());
                }
                Ok(Request::AiActions { number, client })
            }
            [b"ask-ai-actions", number, client] => {
                let number = text(number)?.parse().map_err(|_| malformed())?;
                let client = text(client)?;
                if !is_client_name(&client) {
                    return Err(malformed());
                }
                Ok(Request::AskAiActions { number, client })
            }
            [b"answer", id, answer @ (b"yes" | b"no"), kind, password] => {
                let id = text(id)?.parse().map_err(|_| malformed())?;
                let (password, ask) = password_of(kind, password).ok_or_else(malformed)?;
                Ok(Request::AnswerAsk { id, yes: answer == b"yes", password, ask })
            }
            [b"tiles"] => Ok(Request::Tiles),
            [b"screen-session", name, password] => {
                Ok(Request::ScreenSession { name: text(name)?, password: password.to_vec() })
            }
            [b"screen-new-password", ticket, new] => {
                let ticket = std::str::from_utf8(ticket).ok().and_then(unhex);
                let ticket = ticket.filter(|t| !t.is_empty()).ok_or_else(malformed)?;
                Ok(Request::ScreenNewPassword { ticket, new: new.to_vec() })
            }
            [b"screen-ready", number] => Ok(Request::ScreenReady {
                number: text(number)?.parse().map_err(|_| malformed())?,
                terminal: false,
            }),
            [b"screen-ready", number, b"terminal"] => Ok(Request::ScreenReady {
                number: text(number)?.parse().map_err(|_| malformed())?,
                terminal: true,
            }),
            [b"screen-terminal", number, ref shows @ ..] => Ok(Request::ScreenTerminal {
                number: text(number)?.parse().map_err(|_| malformed())?,
                shows: match shows {
                    [] => TerminalShows::Shell,
                    [b"log"] => TerminalShows::Log,
                    [b"log", client] => {
                        let client = text(client)?;
                        if !is_client_name(&client) {
                            return Err(malformed());
                        }
                        TerminalShows::LogOf(client)
                    }
                    _ => return Err(malformed()),
                },
            }),
            [b"screen-ai-service", number] => Ok(Request::ScreenAiService {
                number: text(number)?.parse().map_err(|_| malformed())?,
            }),
            [b"screen-notifications", number] => Ok(Request::ScreenNotifications {
                number: text(number)?.parse().map_err(|_| malformed())?,
            }),
            [b"screen-app", number, id, how, ref more @ ..] => {
                let [launcher, task, activation] = those_there(more).ok_or_else(malformed)?;
                if launcher.is_none() && task.is_some() {
                    return Err(malformed());
                }
                Ok(Request::ScreenApp {
                    number: text(number)?.parse().map_err(|_| malformed())?,
                    id: text(id)?,
                    opens: Opens::of(how).ok_or_else(malformed)?,
                    launched: launcher.map(|launcher| Launched { launcher, task }),
                    activation,
                })
            }
            [b"screen-program", number, whom, name, ref more @ ..] => {
                let [task, folder, activation] = those_there(more).ok_or_else(malformed)?;
                Ok(Request::ScreenProgram {
                    number: text(number)?.parse().map_err(|_| malformed())?,
                    name: text(name)?,
                    task,
                    folder,
                    whom: StartedFor::of(whom).ok_or_else(malformed)?,
                    activation,
                })
            }
            [
                b"screen-run",
                number,
                opens @ (b"shown" | b"quiet"),
                place @ (b"terminal" | b"window"),
                whose @ (b"person" | b"administrator"),
                activation,
                folder,
                ref words @ ..,
            ] => Ok(Request::ScreenRun {
                number: text(number)?.parse().map_err(|_| malformed())?,
                shown: opens == b"shown",
                terminal: place == b"terminal",
                administrator: whose == b"administrator",
                activation: Some(text(activation)?).filter(|text| !text.is_empty()),
                folder: text(folder)?,
                words: words.iter().map(|word| text(word)).collect::<Result<_, _>>()?,
            }),
            [b"screen-unlock", number, password] => Ok(Request::ScreenUnlock {
                number: text(number)?.parse().map_err(|_| malformed())?,
                password: password.to_vec(),
            }),
            [b"end-screen-session", number, how @ (b"forced" | b"asked")] => {
                Ok(Request::EndScreenSession {
                    number: text(number)?.parse().map_err(|_| malformed())?,
                    forced: how == b"forced",
                })
            }
            [b"end-program", number, process] => Ok(Request::EndProgram {
                number: text(number)?.parse().map_err(|_| malformed())?,
                process: text(process)?.parse().map_err(|_| malformed())?,
            }),
            [b"go-on-program", number, process] => Ok(Request::GoOnProgram {
                number: text(number)?.parse().map_err(|_| malformed())?,
                process: text(process)?.parse().map_err(|_| malformed())?,
            }),
            [b"screen-events"] => Ok(Request::ScreenEvents),
            [b"screen-sessions", numbers] => {
                let numbers = text(numbers)?;
                let numbers = numbers
                    .split(',')
                    .filter(|n| !n.is_empty())
                    .map(str::parse)
                    .collect::<Result<Vec<u64>, _>>()
                    .map_err(|_| malformed())?;
                Ok(Request::ScreenSessions { numbers })
            }
            [b"power-mode", profile] => Ok(Request::PowerMode { profile: text(profile)? }),
            [b"eject-volume", name, account] => {
                Ok(Request::EjectVolume { name: text(name)?, account: text(account)? })
            }
            [b"session-of", login] => {
                Ok(Request::SessionOf { login: text(login)?.parse().map_err(|_| malformed())? })
            }
            [b"guest", b"on"] => Ok(Request::Guest { on: true, now: false }),
            [b"guest", b"off"] => Ok(Request::Guest { on: false, now: false }),
            [b"guest", b"off", b"now"] => Ok(Request::Guest { on: false, now: true }),
            [b"set-picture", name] => Ok(Request::SetPicture { name: text(name)?, remove: false }),
            [b"set-picture", name, b"remove"] => {
                Ok(Request::SetPicture { name: text(name)?, remove: true })
            }
            [b"ask-time-for", name, minutes, password] => {
                let minutes: u32 = text(minutes)?.parse().map_err(|_| malformed())?;
                if !(1..=managed::MORE_MAX).contains(&minutes) {
                    return Err(malformed());
                }
                Ok(Request::AskTimeFor { name: text(name)?, password: password.to_vec(), minutes })
            }
            [b"screen-start", name, how @ (b"auto" | b"asked"), ref command @ ..] => {
                Ok(Request::ScreenStart {
                    name: text(name)?,
                    auto: how == b"auto",
                    command: command.iter().map(|arg| text(arg)).collect::<Result<_, _>>()?,
                })
            }
            [b"help-log"] => Ok(Request::HelpLog { id: None }),
            [b"help-log", id] => Ok(Request::HelpLog { id: Some(text(id)?) }),
            [b"help-allow-elevate", password] => {
                Ok(Request::HelpAllowElevate { password: password.to_vec() })
            }
            [b"ssh-help-key", key] => {
                let key = std::str::from_utf8(key).ok().and_then(unhex).ok_or_else(malformed)?;
                Ok(Request::SshHelpKey { key })
            }
            [b"ssh-help", connection, b"code", code] => Ok(Request::SshHelp {
                connection: text(connection)?,
                proof: HelpProof::Code(text(code)?),
            }),
            [b"ssh-help", connection, b"key", signed, signature] => {
                let unhexed = |f: &[u8]| std::str::from_utf8(f).ok().and_then(unhex);
                let (Some(signed), Some(signature)) = (unhexed(signed), unhexed(signature)) else {
                    return Err(malformed());
                };
                Ok(Request::SshHelp {
                    connection: text(connection)?,
                    proof: HelpProof::Key { signed, signature },
                })
            }
            _ => Err(malformed()),
        }
    }

    /// Overwrites the passwords it holds.
    pub fn wipe(&mut self) {
        match self {
            Request::Check { password, .. }
            | Request::Add { password, .. }
            | Request::Owner { password, .. }
            | Request::Session { password, .. }
            | Request::ScreenSession { password, .. }
            | Request::ScreenUnlock { password, .. }
            | Request::AskTimeFor { password, .. }
            | Request::Reset { password, .. } => wipe(password),
            Request::SecurityKeyAdd { password, pin, .. } => {
                wipe(password);
                wipe(pin);
            }
            Request::KeyProof { pin, .. } => wipe(pin),
            Request::ScreenNewPassword { ticket, new } => {
                wipe(ticket);
                wipe(new);
            }
            Request::Passwd { current, new, .. } => {
                wipe(current);
                wipe(new);
            }
            Request::Elevate { password, .. }
            | Request::Administrator { password, .. }
            | Request::Files { password, .. }
            | Request::Unlock { password, .. }
            | Request::Rules { password, .. }
            | Request::Asks { password, .. }
            | Request::AnswerAsk { password, .. } => {
                if let Some(password) = password {
                    wipe(password);
                }
            }
            Request::Prompted { typed, .. } => typed.wipe(),
            Request::Drives { typed, .. } => typed.iter_mut().for_each(Prompted::wipe),
            Request::SharePassword { current, new, .. } => {
                wipe(current);
                if let Some(new) = new {
                    wipe(new);
                }
            }
            Request::SshPassword { password, .. } | Request::KeyringUnlock { password } => {
                wipe(password);
            }
            Request::SshSession { proof: SshProof::Ticket(ticket), .. }
            | Request::SshEnded { ticket } => wipe(ticket),
            Request::KeyringSet { secret, .. }
            | Request::KeyringItemSet { secret: Some(secret), .. } => wipe(secret),
            Request::HelpStart { password, .. } | Request::HelpAllowElevate { password } => {
                wipe(password);
            }
            Request::SshHelp { proof: HelpProof::Code(code), .. } => {
                let mut bytes = std::mem::take(code).into_bytes();
                wipe(&mut bytes);
            }
            Request::NeedsOwner
            | Request::Forget
            | Request::KeyringGet { .. }
            | Request::KeyringList
            | Request::KeyringItems
            | Request::SshAgentServes { .. }
            | Request::KeyringItem { .. }
            | Request::KeyringItemSet { secret: None, .. }
            | Request::KeyringRemove { .. }
            | Request::KeyringLock
            | Request::KerberosTickets { .. }
            // Its own Drop wipes it.
            | Request::Console(_)
            | Request::Prompts { .. }
            | Request::Choose { .. }
            | Request::Disable { .. }
            | Request::Enable { .. }
            | Request::StepsOf { .. }
            | Request::StepsReset { .. }
            | Request::TokenRemoveOf { .. }
            | Request::SecurityKeys { .. }
            | Request::SecurityKeyRemove { .. }
            | Request::EndSession { .. }
            | Request::Remove { .. }
            | Request::Service { .. }
            | Request::SocketGroup { .. }
            | Request::Rename { .. }
            | Request::GroupAdd { .. }
            | Request::GroupRemove { .. }
            | Request::GroupRename { .. }
            | Request::GroupMembers { .. }
            | Request::Set { .. }
            | Request::Lifecycle { .. }
            | Request::PasswordPolicy { .. }
            | Request::ShareSignIn { .. }
            | Request::EndShares
            | Request::NfsWorker { .. }
            | Request::SshKey { .. }
            | Request::SshSession { proof: SshProof::Key { .. }, .. }
            | Request::Job { .. }
            | Request::KeepRunning
            | Request::SetKeepRunning { .. }
            | Request::SshFailed { .. }
            | Request::Blocked
            | Request::Unblock { .. }
            | Request::NeverBlock { .. }
            | Request::HelpEnd
            | Request::HelpLog { .. }
            | Request::SshHelpKey { .. }
            | Request::SshHelpEnded { .. }
            | Request::SshHelp { proof: HelpProof::Key { .. }, .. }
            | Request::AskTime { .. }
            | Request::InstallCheck(_)
            | Request::AiActions { .. }
            | Request::AskAiActions { .. }
            | Request::Tiles
            | Request::ScreenReady { .. }
            | Request::ScreenTerminal { .. }
            | Request::ScreenApp { .. }
            | Request::ScreenProgram { .. }
            | Request::ScreenRun { .. }
            | Request::ScreenAiService { .. }
            | Request::ScreenNotifications { .. }
            | Request::RunApp { .. }
            | Request::RunData { .. }
            | Request::AppDesktop
            | Request::AppAgain
            | Request::EndScreenSession { .. }
            | Request::EndProgram { .. }
            | Request::GoOnProgram { .. }
            | Request::Presses
            | Request::Pressed { .. }
            | Request::Left { .. }
            | Request::ClientsWork(_)
            | Request::ScreenEvents
            | Request::ScreenSessions { .. }
            | Request::PowerMode { .. }
            | Request::EjectVolume { .. }
            | Request::SessionOf { .. }
            | Request::Guest { .. }
            | Request::SetPicture { .. }
            | Request::ScreenStart { .. } => {}
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Request::Check { name, .. } => write!(f, "Check {{ name: {name:?} }}"),
            Request::Passwd { name, .. } => write!(f, "Passwd {{ name: {name:?} }}"),
            Request::Add { name, full_name, kind, lifecycle, .. } => write!(
                f,
                "Add {{ name: {name:?}, full_name: {full_name:?}, kind: {kind:?}, lifecycle: \
                 {lifecycle:?} }}"
            ),
            Request::NeedsOwner => write!(f, "NeedsOwner"),
            Request::Reset { name, .. } => write!(f, "Reset {{ name: {name:?} }}"),
            Request::Disable { name } => write!(f, "Disable {{ name: {name:?} }}"),
            Request::Enable { name } => write!(f, "Enable {{ name: {name:?} }}"),
            Request::StepsOf { name } => write!(f, "StepsOf {{ name: {name:?} }}"),
            Request::StepsReset { name } => write!(f, "StepsReset {{ name: {name:?} }}"),
            Request::TokenRemoveOf { name, token } => {
                write!(f, "TokenRemoveOf {{ name: {name:?}, token: {token:?} }}")
            }
            Request::SecurityKeys { name } => write!(f, "SecurityKeys {{ name: {name:?} }}"),
            Request::SecurityKeyAdd { name, kind, label, uses, .. } => {
                let (kind, uses) = (kind.word(), KeyUse::words(uses));
                write!(f, "SecurityKeyAdd {{ name: {name:?}, {kind} {label:?} for {uses} }}")
            }
            Request::SecurityKeyRemove { name, number } => {
                write!(f, "SecurityKeyRemove {{ name: {name:?}, number: {number} }}")
            }
            Request::KeyProof { name, purpose, .. } => {
                write!(f, "KeyProof {{ name: {name:?}, purpose: {} }}", purpose.word())
            }
            Request::EndSession { name, session, kill } => {
                write!(f, "EndSession {{ name: {name:?}, session: {session}, kill: {kill} }}")
            }
            Request::Remove { name } => write!(f, "Remove {{ name: {name:?} }}"),
            Request::Service { name, whose, home } => {
                write!(f, "Service {{ name: {name:?}, whose: {whose:?}, home: {home:?} }}")
            }
            Request::SocketGroup { name, whose } => {
                write!(f, "SocketGroup {{ name: {name:?}, whose: {whose:?} }}")
            }
            Request::Rename { name, new } => {
                write!(f, "Rename {{ name: {name:?}, new: {new:?} }}")
            }
            Request::GroupAdd { name, members } => {
                write!(f, "GroupAdd {{ name: {name:?}, members: {members:?} }}")
            }
            Request::GroupRemove { name } => write!(f, "GroupRemove {{ name: {name:?} }}"),
            Request::GroupRename { name, new } => {
                write!(f, "GroupRename {{ name: {name:?}, new: {new:?} }}")
            }
            Request::GroupMembers { name, change } => {
                write!(f, "GroupMembers {{ name: {name:?}, change: {change:?} }}")
            }
            Request::Set {
                name,
                full_name,
                admin,
                without_password,
                console,
                jobs_signed_out,
                managers,
                lifecycle,
            } => {
                write!(
                    f,
                    "Set {{ name: {name:?}, full_name: {full_name:?}, admin: {admin:?}, \
                     without_password: {without_password:?}, console: {console:?}, \
                     jobs_signed_out: {jobs_signed_out:?}, managers: {managers:?}, \
                     lifecycle: {lifecycle:?} }}"
                )
            }
            Request::Lifecycle { name } => write!(f, "Lifecycle {{ name: {name:?} }}"),
            Request::PasswordPolicy { policy } => {
                write!(f, "PasswordPolicy {{ policy: {policy:?} }}")
            }
            Request::Owner { name, full_name, .. } => {
                write!(f, "Owner {{ name: {name:?}, full_name: {full_name:?} }}")
            }
            Request::Session { name, term, command, console, .. } => {
                write!(
                    f,
                    "Session {{ name: {name:?}, term: {term:?}, command: {command:?}, \
                     console: {console:?} }}"
                )
            }
            Request::Elevate { mode, password, ask, term, command, .. } => {
                let typed = password.is_some();
                let command: Vec<_> = command.iter().map(|w| String::from_utf8_lossy(w)).collect();
                write!(
                    f,
                    "Elevate {{ mode: {mode:?}, password: {typed}, ask: {ask}, term: {term:?}, \
                     command: {command:?} }}"
                )
            }
            Request::Unlock { password, ask } => {
                write!(f, "Unlock {{ password: {}, ask: {ask} }}", password.is_some())
            }
            Request::Forget => write!(f, "Forget"),
            Request::Prompts { screen } => write!(f, "Prompts {{ screen: {screen} }}"),
            Request::Prompted { id, typed } => {
                let typed = match typed {
                    Prompted::Password(_) => "Password",
                    Prompted::DriveKey { .. } => "DriveKey",
                    Prompted::Chose(choice) => choice.word(),
                    Prompted::Cancelled => "Cancelled",
                    Prompted::Elsewhere => "Elsewhere",
                };
                write!(f, "Prompted {{ id: {id}, typed: {typed} }}")
            }
            Request::Choose { terminal, login, name, question, text } => write!(
                f,
                "Choose {{ terminal: {terminal:?}, login: {login}, name: {name:?}, question: \
                 {question:?}, text: {text:?} }}"
            ),
            Request::SharePassword { name, new, .. } => {
                write!(f, "SharePassword {{ name: {name:?}, clear: {} }}", new.is_none())
            }
            Request::ShareSignIn { from, .. } => write!(f, "ShareSignIn {{ from: {from:?} }}"),
            Request::EndShares => write!(f, "EndShares"),
            Request::NfsWorker { uid } => write!(f, "NfsWorker {{ uid: {uid} }}"),
            Request::SshKey { name, .. } => write!(f, "SshKey {{ name: {name:?} }}"),
            Request::SshPassword { connection, name, .. } => {
                write!(f, "SshPassword {{ connection: {connection:?}, name: {name:?} }}")
            }
            Request::SshSession { connection, name, proof, term, run, .. } => {
                let proof = match proof {
                    SshProof::Key { .. } => "Key",
                    SshProof::Ticket(_) => "Ticket",
                };
                let run = match run {
                    SshRun::Shell => "Shell",
                    SshRun::Command(_) => "Command",
                    SshRun::Sftp => "Sftp",
                    SshRun::Forward => "Forward",
                };
                write!(
                    f,
                    "SshSession {{ connection: {connection:?}, name: {name:?}, proof: {proof}, \
                     term: {term:?}, run: {run} }}"
                )
            }
            Request::SshEnded { .. } => write!(f, "SshEnded"),
            Request::KeyringSet { name, .. } => write!(f, "KeyringSet {{ name: {name:?} }}"),
            Request::KeyringGet { name } => write!(f, "KeyringGet {{ name: {name:?} }}"),
            Request::KeyringList => write!(f, "KeyringList"),
            Request::KeyringItems => write!(f, "KeyringItems"),
            Request::SshAgentServes { process } => {
                write!(f, "SshAgentServes {{ process: {process} }}")
            }
            Request::KeyringItem { name } => write!(f, "KeyringItem {{ name: {name:?} }}"),
            Request::KeyringItemSet { name, about, .. } => {
                write!(f, "KeyringItemSet {{ name: {name:?}, kind: {:?} }}", about.kind)
            }
            Request::KeyringRemove { name } => write!(f, "KeyringRemove {{ name: {name:?} }}"),
            Request::KeyringUnlock { .. } => write!(f, "KeyringUnlock"),
            Request::KeyringLock => write!(f, "KeyringLock"),
            Request::KerberosTickets { uid } => write!(f, "KerberosTickets {{ uid: {uid} }}"),
            Request::Console(console) => write!(f, "{console:?}"),
            Request::Job { owner, label, folder, .. } => {
                write!(f, "Job {{ owner: {owner:?}, label: {label:?}, folder: {folder:?} }}")
            }
            Request::KeepRunning => write!(f, "KeepRunning"),
            Request::SetKeepRunning { chosen } => {
                write!(f, "SetKeepRunning {{ chosen: {chosen:?} }}")
            }
            Request::SshFailed { connection, name } => {
                write!(f, "SshFailed {{ connection: {connection:?}, name: {name:?} }}")
            }
            Request::Blocked => write!(f, "Blocked"),
            Request::Unblock { address } => write!(f, "Unblock {{ address: {address:?} }}"),
            Request::NeverBlock { network, remove } => {
                write!(f, "NeverBlock {{ network: {network:?}, remove: {remove} }}")
            }
            Request::HelpStart { minutes, key, open_ssh, term, .. } => write!(
                f,
                "HelpStart {{ minutes: {minutes}, key: {}, open_ssh: {open_ssh}, term: {term:?} }}",
                key.is_some()
            ),
            Request::HelpEnd => write!(f, "HelpEnd"),
            Request::HelpLog { id } => write!(f, "HelpLog {{ id: {id:?} }}"),
            Request::HelpAllowElevate { .. } => write!(f, "HelpAllowElevate"),
            Request::SshHelpKey { .. } => write!(f, "SshHelpKey"),
            Request::SshHelpEnded { id } => write!(f, "SshHelpEnded {{ id: {id:?} }}"),
            Request::Rules { name, change, password, ask } => write!(
                f,
                "Rules {{ name: {name:?}, change: {change:?}, password: {}, ask: {ask} }}",
                password.is_some()
            ),
            Request::AskTime { minutes } => write!(f, "AskTime {{ minutes: {minutes} }}"),
            Request::InstallCheck(check) => write!(f, "{check:?}"),
            Request::Asks { password, ask } => {
                write!(f, "Asks {{ password: {}, ask: {ask} }}", password.is_some())
            }
            Request::AiActions { number, client } => {
                write!(f, "AiActions {{ number: {number}, client: {client:?} }}")
            }
            Request::AskAiActions { number, client } => {
                write!(f, "AskAiActions {{ number: {number}, client: {client:?} }}")
            }
            Request::AnswerAsk { id, yes, password, ask } => write!(
                f,
                "AnswerAsk {{ id: {id}, yes: {yes}, password: {}, ask: {ask} }}",
                password.is_some()
            ),
            Request::SshHelp { connection, proof } => {
                let proof = match proof {
                    HelpProof::Code(_) => "code",
                    HelpProof::Key { .. } => "key",
                };
                write!(f, "SshHelp {{ connection: {connection:?}, proof: {proof} }}")
            }
            Request::Tiles => write!(f, "Tiles"),
            Request::ScreenSession { name, .. } => write!(f, "ScreenSession {{ name: {name:?} }}"),
            Request::ScreenNewPassword { .. } => write!(f, "ScreenNewPassword"),
            Request::ScreenReady { number, terminal } => {
                write!(f, "ScreenReady {{ number: {number}, terminal: {terminal} }}")
            }
            Request::ScreenTerminal { number, shows } => {
                write!(f, "ScreenTerminal {{ number: {number}, shows: {shows:?} }}")
            }
            Request::ScreenAiService { number } => {
                write!(f, "ScreenAiService {{ number: {number} }}")
            }
            Request::ScreenNotifications { number } => {
                write!(f, "ScreenNotifications {{ number: {number} }}")
            }
            // Whoever reads a token first has the window come forward by it,
            // so only that there is one shows.
            Request::ScreenApp { number, id, opens, launched, activation } => write!(
                f,
                "ScreenApp {{ number: {number}, id: {id:?}, opens: {opens:?}, launched: \
                 {launched:?}, activation: {} }}",
                activation.is_some()
            ),
            Request::ScreenProgram { number, name, task, folder, whom, activation } => write!(
                f,
                "ScreenProgram {{ number: {number}, name: {name:?}, task: {task:?}, \
                 folder: {folder:?}, whom: {whom:?}, activation: {} }}",
                activation.is_some()
            ),
            // The arguments may hold a secret, so only their number shows.
            Request::ScreenRun {
                number,
                shown,
                terminal,
                administrator,
                activation,
                folder,
                words,
            } => write!(
                f,
                "ScreenRun {{ number: {number}, shown: {shown}, terminal: {terminal}, \
                 administrator: {administrator}, activation: {}, folder: {folder:?}, \
                 program: {:?}, words: {} }}",
                activation.is_some(),
                words.first(),
                words.len()
            ),
            Request::AppDesktop => f.write_str("AppDesktop"),
            Request::AppAgain => f.write_str("AppAgain"),
            Request::Administrator { asked, password } => {
                write!(f, "Administrator {{ asked: {asked:?}, password: {} }}", password.is_some())
            }
            Request::Files { asked, password } => {
                write!(f, "Files {{ asked: {asked:?}, password: {} }}", password.is_some())
            }
            Request::Drives { asked, typed } => {
                write!(f, "Drives {{ asked: {asked:?}, typed: {typed:?} }}")
            }
            Request::RunApp { id, display } => {
                let display = String::from_utf8_lossy(display);
                write!(f, "RunApp {{ id: {id:?}, display: {display:?} }}")
            }
            Request::RunData { id } => write!(f, "RunData {{ id: {id:?} }}"),
            Request::ScreenUnlock { number, .. } => {
                write!(f, "ScreenUnlock {{ number: {number} }}")
            }
            Request::EndScreenSession { number, forced } => {
                write!(f, "EndScreenSession {{ number: {number}, forced: {forced} }}")
            }
            Request::EndProgram { number, process } => {
                write!(f, "EndProgram {{ number: {number}, process: {process} }}")
            }
            Request::GoOnProgram { number, process } => {
                write!(f, "GoOnProgram {{ number: {number}, process: {process} }}")
            }
            Request::ScreenEvents => write!(f, "ScreenEvents"),
            Request::Presses => write!(f, "Presses"),
            Request::Pressed { id, window } => {
                write!(f, "Pressed {{ id: {id}, window: {window:?} }}")
            }
            Request::Left { window } => write!(f, "Left {{ window: {window:?} }}"),
            Request::ClientsWork(work) => write!(f, "ClientsWork({work:?})"),
            Request::ScreenSessions { numbers } => {
                write!(f, "ScreenSessions {{ numbers: {numbers:?} }}")
            }
            Request::SessionOf { login } => write!(f, "SessionOf {{ login: {login} }}"),
            Request::Guest { on, now } => write!(f, "Guest {{ on: {on}, now: {now} }}"),
            Request::SetPicture { name, remove } => {
                write!(f, "SetPicture {{ name: {name:?}, remove: {remove} }}")
            }
            Request::AskTimeFor { name, minutes, .. } => {
                write!(f, "AskTimeFor {{ name: {name:?}, minutes: {minutes} }}")
            }
            Request::ScreenStart { name, auto, command } => {
                write!(f, "ScreenStart {{ name: {name:?}, auto: {auto}, command: {command:?} }}")
            }
            Request::PowerMode { profile } => write!(f, "PowerMode {{ profile: {profile:?} }}"),
            Request::EjectVolume { name, account } => {
                write!(f, "EjectVolume {{ name: {name:?}, account: {account:?} }}")
            }
        }
    }
}

/// authd's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Done, with what there is to say.
    Done(String),
    /// Not done, and why, in words for the person who asked.
    Refused(String),
}

impl Answer {
    /// Its line.
    pub fn encode(&self) -> String {
        let one_line = |text: &str| text.replace(['\n', '\r'], " ");
        match self {
            Answer::Done(text) if text.is_empty() => "ok\n".into(),
            Answer::Done(text) => format!("ok {}\n", one_line(text)),
            Answer::Refused(why) => format!("no {}\n", one_line(why)),
        }
    }

    /// The answer in `line`; one authd would not give is a refusal that
    /// says so.
    pub fn decode(line: &str) -> Answer {
        let line = line.trim_end_matches('\n');
        match line.split_once(' ').unwrap_or((line, "")) {
            ("ok", text) => Answer::Done(text.into()),
            ("no", why) if !why.is_empty() => Answer::Refused(why.into()),
            _ => Answer::Refused(format!("authd answered `{line}`")),
        }
    }
}

/// The line authd writes on a `session` connection when the session's
/// first process ends with wait status `status`.
pub fn ended(status: i32) -> String {
    format!("ended {status}\n")
}

/// The wait status in a line [`ended`] made.
pub fn ended_status(line: &str) -> Option<i32> {
    line.trim_end_matches('\n').strip_prefix("ended ")?.parse().ok()
}

/// The line authd writes on an `elevate` connection when the command
/// stops with signal `signal`, as Ctrl+Z stops it.
pub fn stopped(signal: i32) -> String {
    format!("stopped {signal}\n")
}

/// The signal in a line [`stopped`] made.
pub fn stopped_signal(line: &str) -> Option<i32> {
    line.trim_end_matches('\n').strip_prefix("stopped ")?.parse().ok()
}

/// The line elevate writes to its pipe to authd to have it send the
/// command `signal`, as a terminal would.
pub fn signal(signal: i32) -> String {
    format!("signal {signal}\n")
}

/// The line elevate writes to its pipe to authd to have the stopped
/// command go on, as `fg` has elevate do.
pub const CONTINUE: &str = "continue\n";

/// What a line elevate wrote to its pipe asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relay {
    /// Send the command this signal.
    Signal(i32),
    /// Have the stopped command go on.
    Continue,
}

impl Relay {
    /// The line `line`, without its newline, asks for, if it is one of
    /// [`signal`]'s or [`CONTINUE`].
    pub fn decode(line: &str) -> Option<Relay> {
        if line == CONTINUE.trim_end() {
            return Some(Relay::Continue);
        }
        let number: i32 = line.strip_prefix("signal ")?.parse().ok()?;
        (1..=64).contains(&number).then_some(Relay::Signal(number))
    }
}

/// The longest command line a [`Prompt::Ask`] shows, in characters.
pub const PROMPT_SHOWN_MAX: usize = 256;

/// authd's question to the window server of a screen session, on its
/// connection of [`Request::Presses`]: whether the person did in a window of
/// a program, a moment ago, what the program names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PressAsked {
    /// The number of the question, for [`Request::Pressed`].
    pub id: u64,
    /// The program's process.
    pub process: u64,
    /// The serial of the event it was told of the act by, 0 for an act that
    /// reaches a program as no event.
    pub serial: u32,
}

impl PressAsked {
    /// The longest line, with room.
    pub const LINE_MAX: usize = 128;

    /// Its line.
    #[must_use]
    pub fn encode(&self) -> String {
        format!("press {} {} {}\n", self.id, self.process, self.serial)
    }

    /// The question in `line`, which has its end no more.
    #[must_use]
    pub fn decode(line: &str) -> Option<PressAsked> {
        let mut words = line.strip_prefix("press ")?.split(' ');
        let asked = PressAsked {
            id: words.next()?.parse().ok()?,
            process: words.next()?.parse().ok()?,
            serial: words.next()?.parse().ok()?,
        };
        words.next().is_none().then_some(asked)
    }
}

/// What becomes of the administrator's work that an AI client began, once the
/// person stopped every client ([`Request::ClientsWork`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientsWork {
    /// It waits, once the part that is being done is over.
    Waits,
    /// It goes on.
    GoesOn,
    /// It ends there. The parts that were done stay done.
    Ends,
}

impl ClientsWork {
    fn word(self) -> &'static str {
        match self {
            ClientsWork::Waits => "waits",
            ClientsWork::GoesOn => "goes-on",
            ClientsWork::Ends => "ends",
        }
    }

    fn of(word: &str) -> Option<ClientsWork> {
        [ClientsWork::Waits, ClientsWork::GoesOn, ClientsWork::Ends]
            .into_iter()
            .find(|work| work.word() == word)
    }
}

/// authd's word to the window server of a screen session, on the connection
/// of [`Request::Presses`]: how many pieces of work that AI clients of the
/// person began wait there to go on or to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkWaits(pub usize);

impl WorkWaits {
    /// Its line.
    #[must_use]
    pub fn encode(self) -> String {
        format!("waits {}\n", self.0)
    }

    /// What `line`, which has its end no more, says.
    #[must_use]
    pub fn decode(line: &str) -> Option<WorkWaits> {
        line.strip_prefix("waits ")?.parse().ok().map(WorkWaits)
    }
}

/// The most characters of [`PlanWords::heading`] and of each other text of
/// a [`PlanWords`].
pub const PLAN_WORDS_MAX: usize = 160;

/// The most lines [`PlanWords::what`] has.
pub const PLAN_WHAT_MOST: usize = 4;

/// The most lines [`PlanWords::places`] and [`PlanWords::warnings`] have.
pub const PLAN_LINES_MOST: usize = 4;

/// What an administrator is asked to allow, whatever kind of plan it is
/// (ADRs 1222 and 1272), in authd's own words. Only names, places and
/// values in it are anyone else's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanWords {
    /// What it does, as a question.
    pub heading: String,
    /// What it is about, a line each: the files, or the first of them and
    /// how many more, or each setting with what it becomes.
    pub what: Vec<String>,
    /// Where that is and where it goes, how it came about and who asks.
    pub places: Vec<String>,
    /// What else it means, to be thought about before the yes.
    pub warnings: Vec<String>,
}

impl PlanWords {
    /// Its text in a prompt's line: each of its texts after a mark, with a
    /// tab between two, which none of them can hold.
    #[must_use]
    pub fn encode(&self) -> String {
        let marked = |mark: char, texts: &[String], most: usize| -> Vec<String> {
            let cut = |text: &String| text.chars().map(plain).take(PLAN_WORDS_MAX).collect();
            let texts = texts.iter().take(most).map(cut);
            texts.map(|text: String| format!("{mark}{text}")).collect()
        };
        let mut texts = marked('?', std::slice::from_ref(&self.heading), 1);
        texts.extend(marked('-', &self.what, PLAN_WHAT_MOST));
        texts.extend(marked('/', &self.places, PLAN_LINES_MOST));
        texts.extend(marked('!', &self.warnings, PLAN_LINES_MOST));
        texts.join("\t")
    }

    /// The words that [`PlanWords::encode`] gave `text`.
    #[must_use]
    pub fn decode(text: &str) -> Option<PlanWords> {
        let mut work = PlanWords::default();
        let mut texts = text.split('\t');
        work.heading = texts.next()?.strip_prefix('?').filter(|text| !text.is_empty())?.into();
        for text in texts {
            let mut rest = text.chars();
            let (list, most) = match rest.next()? {
                '-' => (&mut work.what, PLAN_WHAT_MOST),
                '/' => (&mut work.places, PLAN_LINES_MOST),
                '!' => (&mut work.warnings, PLAN_LINES_MOST),
                _ => return None,
            };
            if list.len() == most {
                return None;
            }
            list.push(rest.as_str().to_owned());
        }
        Some(work)
    }
}

/// What opens a locked drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveLock {
    /// Its password.
    Password,
    /// Its recovery key.
    RecoveryKey,
    /// Either.
    Either,
}

impl DriveLock {
    /// Its word in a prompt's line.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            DriveLock::Password => "password",
            DriveLock::RecoveryKey => "recovery-key",
            DriveLock::Either => "either",
        }
    }

    /// The one whose [`word`](DriveLock::word) is `word`.
    #[must_use]
    pub fn from_word(word: &str) -> Option<DriveLock> {
        [DriveLock::Password, DriveLock::RecoveryKey, DriveLock::Either]
            .into_iter()
            .find(|lock| lock.word() == word)
    }
}

/// `c`, or `?` for a control character.
fn plain(c: char) -> char {
    if c.is_control() { '?' } else { c }
}

/// Whether a prompt comes again because what was typed was wrong, as a word
/// of its line.
fn again_word(again: bool) -> &'static str {
    if again { "again" } else { "first" }
}

fn is_again(word: &str) -> Option<bool> {
    match word {
        "first" => Some(false),
        "again" => Some(true),
        _ => None,
    }
}

/// A line authd writes on a `prompts` connection: [`Prompt::Ask`] and
/// [`Prompt::Choose`] on consoled's, [`Prompt::ScreenAsk`],
/// [`Prompt::ScreenPlan`], [`Prompt::ScreenDrive`] and
/// [`Prompt::ScreenChoose`] on sessiond's, [`Prompt::Done`] on both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// Ask `name` for their password on the console of `terminal`, as
    /// `pts/N`, to run `shown`, or to unlock elevate there if it is empty.
    Ask {
        /// The prompt's number, for the answer.
        id: u64,
        /// The terminal, as /processes names it.
        terminal: String,
        /// Whose password it is.
        name: String,
        /// The command line, one line of at most [`PROMPT_SHOWN_MAX`]
        /// characters; empty for an unlock.
        shown: String,
    },
    /// Ask `name` the question `text` on the console of `terminal`, as
    /// `pts/N`, with the keys and colours of `question`.
    Choose {
        /// The prompt's number, for the answer.
        id: u64,
        /// The terminal, as /processes names it.
        terminal: String,
        /// Whose question it is.
        name: String,
        /// Its kind.
        question: Question,
        /// Its words, one line of at most [`PROMPT_SHOWN_MAX`] characters.
        text: String,
    },
    /// Ask `name` for their password on the secure screen of screen
    /// session `session` (ADR 1123), for the program `asker`, started in
    /// the app `app`, to run `shown`, or to unlock elevate if it is
    /// empty.
    ScreenAsk {
        /// The prompt's number, for the answer.
        id: u64,
        /// The screen session's number.
        session: u64,
        /// Whose password it is.
        name: String,
        /// The file name of the asker's program, as /processes names it:
        /// never words the asker chose.
        asker: String,
        /// The same of the app it was started in: its ancestor just
        /// below the session's first program.
        app: String,
        /// The full ID of the app in whose run the asker is, or empty:
        /// by it the window server names the app, and the AI client that
        /// may be behind the ask.
        bundle: String,
        /// The command line, one line of at most [`PROMPT_SHOWN_MAX`]
        /// characters; empty for an unlock.
        shown: String,
    },
    /// Ask `name` for their password on the secure screen of screen session
    /// `session`, to have `work` done as root (ADR 1222).
    ScreenPlan {
        /// The prompt's number, for the answer.
        id: u64,
        /// The screen session's number.
        session: u64,
        /// Whose password it is.
        name: String,
        /// Whether the one they typed before was wrong.
        again: bool,
        /// What is to be done.
        work: PlanWords,
    },
    /// Ask `name` for what opens a locked drive on the secure screen of
    /// screen session `session` (ADR 1223).
    ScreenDrive {
        /// The prompt's number, for the answer.
        id: u64,
        /// The screen session's number.
        session: u64,
        /// Who is asked.
        name: String,
        /// Whether what they typed before did not open it.
        again: bool,
        /// What opens it.
        lock: DriveLock,
        /// Whether it can be kept in their keyring, which is open.
        keeps: bool,
        /// What the drive is called.
        drive: String,
        /// Its size and what locked it, in authd's words.
        about: String,
    },
    /// Ask `name` the question `text` on the secure screen of screen
    /// session `session`, with the answers of `question`.
    ScreenChoose {
        /// The prompt's number, for the answer.
        id: u64,
        /// The screen session's number.
        session: u64,
        /// Whose question it is.
        name: String,
        /// Its kind.
        question: Question,
        /// Its words, one line of at most [`PROMPT_SHOWN_MAX`] characters.
        text: String,
    },
    /// Prompt `id`, whose line comes next, may be answered with a security
    /// key or card as well as with the password (ADR 0990): the prompter has
    /// [`Request::KeyProof`] ask it, and answers with the ticket it gets.
    Key {
        /// The prompt's number.
        id: u64,
    },
    /// Prompt `id` is no longer wanted: its asker went away.
    Done {
        /// The prompt's number.
        id: u64,
    },
}

impl Prompt {
    /// Its line. A field with a space or a control character in it would
    /// not come back the same, so a terminal's or name's are left as they
    /// are only if they have none; the command line takes the rest.
    pub fn encode(&self) -> String {
        let word = |text: &str| -> String {
            let word: String = text
                .chars()
                .map(|c| if c.is_whitespace() || c.is_control() { '?' } else { c })
                .collect();
            if word.is_empty() { "?".into() } else { word }
        };
        let line =
            |text: &str| -> String { text.chars().map(plain).take(PROMPT_SHOWN_MAX).collect() };
        match self {
            Prompt::Ask { id, terminal, name, shown } => {
                format!("ask {id} {} {} {}\n", word(terminal), word(name), line(shown))
            }
            Prompt::Choose { id, terminal, name, question, text } => {
                let (terminal, name, question) = (word(terminal), word(name), question.word());
                format!("choose {id} {terminal} {name} {question} {}\n", line(text))
            }
            Prompt::ScreenAsk { id, session, name, asker, app, bundle, shown } => {
                let (name, asker, app, shown) = (word(name), word(asker), word(app), line(shown));
                let is_one = manifest::bundle::check_full_id(bundle).is_ok();
                let bundle = if is_one { bundle.as_str() } else { "-" };
                format!("screen-ask {id} {session} {name} {asker} {app} {bundle} {shown}\n")
            }
            Prompt::ScreenPlan { id, session, name, again, work } => {
                let (name, again) = (word(name), again_word(*again));
                format!("screen-plan {id} {session} {name} {again} {}\n", work.encode())
            }
            Prompt::ScreenDrive { id, session, name, again, lock, keeps, drive, about } => {
                let (name, again, lock) = (word(name), again_word(*again), lock.word());
                let keeps = if *keeps { "keeps" } else { "-" };
                let (drive, about) = (line(drive), line(about));
                format!(
                    "screen-drive {id} {session} {name} {again} {lock} {keeps} {drive}\t{about}\n"
                )
            }
            Prompt::ScreenChoose { id, session, name, question, text } => {
                let (name, question, text) = (word(name), question.word(), line(text));
                format!("screen-choose {id} {session} {name} {question} {text}\n")
            }
            Prompt::Key { id } => format!("key {id}\n"),
            Prompt::Done { id } => format!("done {id}\n"),
        }
    }

    /// The prompt line in `line`, without or with its newline.
    pub fn decode(line: &str) -> Option<Prompt> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        let (verb, rest) = line.split_once(' ')?;
        match verb {
            "ask" => {
                let mut fields = rest.splitn(4, ' ');
                let id = fields.next()?.parse().ok()?;
                let terminal = fields.next().filter(|t| !t.is_empty())?.to_string();
                let name = fields.next().filter(|n| !n.is_empty())?.to_string();
                let shown = fields.next()?.to_string();
                Some(Prompt::Ask { id, terminal, name, shown })
            }
            "choose" => {
                let mut fields = rest.splitn(5, ' ');
                let id = fields.next()?.parse().ok()?;
                let terminal = fields.next().filter(|t| !t.is_empty())?.to_string();
                let name = fields.next().filter(|n| !n.is_empty())?.to_string();
                let question = Question::from_word(fields.next()?)?;
                let text = fields.next().filter(|t| !t.is_empty())?.to_string();
                Some(Prompt::Choose { id, terminal, name, question, text })
            }
            "screen-ask" => {
                let mut fields = rest.splitn(7, ' ');
                let id = fields.next()?.parse().ok()?;
                let session = fields.next()?.parse().ok()?;
                let name = fields.next().filter(|n| !n.is_empty())?.to_string();
                let asker = fields.next().filter(|a| !a.is_empty())?.to_string();
                let app = fields.next().filter(|a| !a.is_empty())?.to_string();
                let bundle = match fields.next()? {
                    "-" => String::new(),
                    id => {
                        manifest::bundle::check_full_id(id).ok()?;
                        id.to_string()
                    }
                };
                let shown = fields.next()?.to_string();
                Some(Prompt::ScreenAsk { id, session, name, asker, app, bundle, shown })
            }
            "screen-plan" => {
                let mut fields = rest.splitn(5, ' ');
                let id = fields.next()?.parse().ok()?;
                let session = fields.next()?.parse().ok()?;
                let name = fields.next().filter(|n| !n.is_empty())?.to_string();
                let again = is_again(fields.next()?)?;
                let work = PlanWords::decode(fields.next()?)?;
                Some(Prompt::ScreenPlan { id, session, name, again, work })
            }
            "screen-drive" => {
                let mut fields = rest.splitn(7, ' ');
                let id = fields.next()?.parse().ok()?;
                let session = fields.next()?.parse().ok()?;
                let name = fields.next().filter(|n| !n.is_empty())?.to_string();
                let again = is_again(fields.next()?)?;
                let lock = DriveLock::from_word(fields.next()?)?;
                let keeps = match fields.next()? {
                    "keeps" => true,
                    "-" => false,
                    _ => return None,
                };
                let (drive, about) = fields.next()?.split_once('\t')?;
                if drive.is_empty() {
                    return None;
                }
                let (drive, about) = (drive.to_string(), about.to_string());
                Some(Prompt::ScreenDrive { id, session, name, again, lock, keeps, drive, about })
            }
            "screen-choose" => {
                let mut fields = rest.splitn(5, ' ');
                let id = fields.next()?.parse().ok()?;
                let session = fields.next()?.parse().ok()?;
                let name = fields.next().filter(|n| !n.is_empty())?.to_string();
                let question = Question::from_word(fields.next()?)?;
                let text = fields.next().filter(|t| !t.is_empty())?.to_string();
                Some(Prompt::ScreenChoose { id, session, name, question, text })
            }
            "key" => Some(Prompt::Key { id: rest.parse().ok()? }),
            "done" => Some(Prompt::Done { id: rest.parse().ok()? }),
            _ => None,
        }
    }
}
