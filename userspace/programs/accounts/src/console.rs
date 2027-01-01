// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the web console asks authd(8) (ADR 0514): signing people in with
//! a password and a second step, starting each session's worker,
//! unlocking a session to make changes, running its elevated commands and
//! the person's own (ADR 1150), checking API tokens, each person's own
//! second steps and tokens, and the MCP clients an administrator lets in
//! (ADR 0690).
//!
//! These are [`Request::Console`](crate::request::Request::Console)'s,
//! sent as any request is, with `console` and a verb first:
//!
//! ```text
//! console\0begin\0192.0.2.7\0chase\0secret\0
//! console\0trusted\09f86d081...\0e3b0c442...\0
//! console\0code\09f86d081...\0123456\0
//! console\0challenge\0sign-in\09f86d081...\0duke-nas.local\0
//! console\0passkey\0alone\0192.0.2.7\0<challenge>\0https://duke-nas.local:9090\0duke-nas.local\0<id>\0<client data>\0<authenticator data>\0<signature>\0<user handle>\0
//! console\0start\09f86d081...\0trust\0Firefox on Linux\0
//! console\0unlock\03f9a...\0password\0secret\0
//! console\0extend\03f9a...\0
//! console\0elevate\0session\03f9a...\0LANG=C.UTF-8\0--\0service\0restart\0nginx\0
//! console\0run\0session\03f9a...\0LANG=C.UTF-8\0--\0containers\0stop\0web\0--json\0
//! console\0token\0dkv_ansible_...\0192.0.2.7\0
//! console\0terminal\03f9a...\0own\0xterm-256color\0shell\0\0LANG=en_US.UTF-8\0
//! console\0terminal\03f9a...\0own\0xterm-256color\0container\0web\0LANG=en_US.UTF-8\0
//! console\0follow\03f9a...\0log\0all\0nginx\0\0warning\0timed out\0\0
//! console\0follow\03f9a...\0containers\0machine\0web\0stats\0logs\0200\0
//! console\0follow-end\03f9a...\04321\0
//! console\0steps\0
//! console\0token-add\0\0ansible\0*\0365\0
//! console\0client-add\0\0night-watch\0https\0logs,services:read\090\0
//! console\0client-pass\0workstation\0192.0.2.7\0
//! console\0client\0646b705f...\0192.0.2.7\0
//! console\0client-read\0646b705f...\0logs.read-all\07b7d\0
//! console\0permission-words\03f9a...\0mine\0io.podman.podman\0runs-with-your-access\0
//! console\0permission-give\03f9a...\0mine\0io.podman.podman\0runs-with-your-access\0b5bb9d80...\0password\0secret\0
//! console\0permission-proven\04321\01000\0io.podman.podman\0runs-with-your-access\0b5bb9d80...\0
//! ```
//!
//! Binary fields (challenges, IDs, client data, authenticator data,
//! signatures, user handles, tickets and tokens) go as hexadecimal, so
//! that no NUL in them ends a field. The first group of requests is
//! root's to ask: admind's, which runs as root, the two that an
//! administrator asks inside elevate, about every account's MCP clients,
//! and `permission-proven`, which is bundled's (ADR 1430).
//! The second, from `steps` on, is the person's own, about their own
//! account, asked by their worker or by `admin` at their terminal.

use crate::request::hex;
use crate::wipe;

/// Why a passkey is asked for.
#[derive(Clone, PartialEq, Eq)]
pub enum Purpose {
    /// The second step of the sign-in with this ticket.
    SignIn(Vec<u8>),
    /// A sign-in with a passkey alone, which names its account, for a
    /// browser at this address.
    Alone(String),
    /// Unlocking the session with this ID.
    Unlock(String),
    /// Allowing an app a permission from the session with this ID.
    Permission(String, Allowing),
}

/// What a person allows from the web console (ADR 1430): one permission
/// of one app, as the version they saw asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allowing {
    /// Whose access it is about: the machine's, which is root's and an
    /// administrator's to give, or else that of the session's own account.
    pub machine: bool,
    /// The app's full ID.
    pub id: String,
    /// The permission, by its name in manifest.json(5)'s list.
    pub permission: String,
    /// The SHA-256 of the signed list of the version whose question the
    /// person read, in hexadecimal.
    pub list: String,
}

/// A passkey's answer to a challenge, as the browser gave it.
#[derive(Clone, PartialEq, Eq)]
pub struct Assertion {
    /// The challenge it answers.
    pub challenge: Vec<u8>,
    /// The console's origin the browser was at.
    pub origin: String,
    /// The relying party's ID.
    pub relying_party: String,
    /// The passkey's credential ID.
    pub credential: Vec<u8>,
    /// The browser's client data, as JSON.
    pub client_data: Vec<u8>,
    /// The authenticator's data.
    pub authenticator_data: Vec<u8>,
    /// The signature.
    pub signature: Vec<u8>,
    /// The user handle, which a passkey alone gives.
    pub user_handle: Vec<u8>,
}

/// How a person proves again that it is them: to unlock a session, or to
/// allow an app a permission.
#[derive(Clone, PartialEq, Eq)]
pub enum Proof {
    /// Their password.
    Password(Vec<u8>),
    /// A code from their authenticator app.
    Code(Vec<u8>),
    /// A passkey, answering a challenge given for [`Purpose::Unlock`] or
    /// [`Purpose::Permission`].
    Passkey(Assertion),
}

/// How an MCP client connects (ADR 0690).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Through its owner's own SSH sign-in, which runs `admin mcp`: it
    /// holds no secret, and is given a pass each time it connects.
    Ssh,
    /// Over HTTPS, with a token of its own.
    Https,
}

impl Way {
    /// Its word in a request, in a client's record and in a list.
    pub fn word(self) -> &'static str {
        match self {
            Way::Ssh => "ssh",
            Way::Https => "https",
        }
    }

    /// The way whose word is `word`.
    pub fn of(word: &[u8]) -> Option<Way> {
        match word {
            b"ssh" => Some(Way::Ssh),
            b"https" => Some(Way::Https),
            _ => None,
        }
    }
}

/// Whose right a command of the console's runs by: an elevated one, or the
/// person's own ([`Console::Run`]).
#[derive(Clone, PartialEq, Eq)]
pub enum Elevator {
    /// An unlocked session's, by its ID.
    Session(String),
    /// An API token's, for an action of one area of the console.
    Token {
        /// The token, as the request brought it.
        token: Vec<u8>,
        /// The action's area, which the token's scopes must name, or be
        /// `*`.
        area: String,
    },
}

/// What a follow of the log shows (ADR 0518): `log`'s options, each
/// left out when it is not given. authd checks them and writes the
/// command itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// One service's records (`--service`).
    pub service: Option<String>,
    /// The kernel's records (`--kernel`).
    pub kernel: bool,
    /// The records of a source that is neither a service nor the kernel
    /// as a whole (`--source`): `bmc` or `hardware`.
    pub source: Option<String>,
    /// The least urgent level shown (`--priority`).
    pub priority: Option<String>,
    /// What a record's text matches (`--grep`).
    pub grep: Option<String>,
}

/// Whose containers a request is about (ADR 1150).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    /// The person's own.
    Mine,
    /// The machine's, which are root's.
    Machine,
}

impl Owner {
    /// Its word in a request and in the console's API.
    pub fn word(self) -> &'static str {
        match self {
            Owner::Mine => "mine",
            Owner::Machine => "machine",
        }
    }

    /// The owner whose word is `word`.
    pub fn of(word: &[u8]) -> Option<Owner> {
        match word {
            b"mine" => Some(Owner::Mine),
            b"machine" => Some(Owner::Machine),
            _ => None,
        }
    }
}

/// What a follow of containers shows (ADR 1150): `containers follow`'s
/// options. authd checks them and writes the command itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Containers {
    /// Whose containers.
    pub owner: Owner,
    /// One container (`NAME`); each of the owner's when it is not given.
    pub name: Option<String>,
    /// Whether it tells what they use (`--stats`).
    pub stats: bool,
    /// Whether it tells the lines of the one container's log (`--logs`).
    pub logs: bool,
    /// How many of the log's last lines come first (`--lines`).
    pub lines: u32,
}

/// What a follow shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// The log (ADR 0518): `log --output json --follow --lines 0` with
    /// `filter`'s options, of the person's own programs, or with `all` the
    /// whole of it, as root.
    Log {
        /// Whether the whole log is read, as root.
        all: bool,
        /// What is shown of it.
        filter: Filter,
    },
    /// Containers (ADR 1150): `containers follow --output json`, of the
    /// person's own, or of the machine's, as root.
    Containers(Containers),
}

impl What {
    /// Whether it runs as root, for an administrator whose session is
    /// unlocked.
    pub fn elevated(&self) -> bool {
        match self {
            What::Log { all, .. } => *all,
            What::Containers(asked) => asked.owner == Owner::Machine,
        }
    }

    /// Its fields in a request, its kind first.
    fn fields(&self) -> Vec<Vec<u8>> {
        let given = |text: &Option<String>| text.as_deref().unwrap_or("").as_bytes().to_vec();
        let flag = |set: bool, word: &[u8]| if set { word.to_vec() } else { Vec::new() };
        match self {
            What::Log { all, filter } => vec![
                b"log".to_vec(),
                if *all { b"all".to_vec() } else { b"own".to_vec() },
                given(&filter.service),
                flag(filter.kernel, b"kernel"),
                given(&filter.priority),
                given(&filter.grep),
                given(&filter.source),
            ],
            What::Containers(Containers { owner, name, stats, logs, lines }) => vec![
                b"containers".to_vec(),
                owner.word().as_bytes().to_vec(),
                given(name),
                flag(*stats, b"stats"),
                flag(*logs, b"logs"),
                lines.to_string().into_bytes(),
            ],
        }
    }

    /// Reads back [`What::fields`].
    fn decode(fields: &[&[u8]]) -> Option<What> {
        let given = |field: &[u8]| -> Option<Option<String>> {
            if field.is_empty() { Some(None) } else { text(field).map(Some) }
        };
        Some(match *fields {
            [
                b"log",
                whose @ (b"own" | b"all"),
                service,
                kernel @ (b"" | b"kernel"),
                priority,
                grep,
                source,
            ] => What::Log {
                all: whose == b"all",
                filter: Filter {
                    service: given(service)?,
                    kernel: kernel == b"kernel",
                    source: given(source)?,
                    priority: given(priority)?,
                    grep: given(grep)?,
                },
            },
            [
                b"containers",
                owner,
                name,
                stats @ (b"" | b"stats"),
                logs @ (b"" | b"logs"),
                lines,
            ] => What::Containers(Containers {
                owner: Owner::of(owner)?,
                name: given(name)?,
                stats: stats == b"stats",
                logs: logs == b"logs",
                lines: text(lines)?.parse().ok()?,
            }),
            _ => return None,
        })
    }
}

/// What a pane of the console's terminal runs (ADRs 0517 and 1151). authd
/// checks a name and writes the command itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pane {
    /// The account's login shell.
    Shell,
    /// A shell in the container with this name (`containers shell NAME`).
    Container(String),
    /// A shell in the devbox with this name (`devbox enter NAME`).
    Devbox(String),
}

impl Pane {
    /// Its two fields in a request: its kind, and the name if it has one.
    fn fields(&self) -> [&[u8]; 2] {
        match self {
            Pane::Shell => [b"shell", b""],
            Pane::Container(name) => [b"container", name.as_bytes()],
            Pane::Devbox(name) => [b"devbox", name.as_bytes()],
        }
    }

    /// Reads back [`Pane::fields`].
    fn decode(kind: &[u8], name: &[u8]) -> Option<Pane> {
        match (kind, name) {
            (b"shell", b"") => Some(Pane::Shell),
            (b"container", name) => Some(Pane::Container(text(name)?)),
            (b"devbox", name) => Some(Pane::Devbox(text(name)?)),
            _ => None,
        }
    }
}

/// A request of the web console's.
#[derive(Clone, PartialEq, Eq)]
pub enum Console {
    /// Begin signing `name` in with `password`, for a browser at `from`
    /// (an address). The answer is `ok done TICKET` when no second step
    /// is needed, `ok step TICKET KINDS` when one is (`KINDS` from `app`,
    /// `passkey` and `recovery`, joined by commas), or `ok needs-step
    /// TICKET` when the sign-in rules ask for one the account has not
    /// got; a wrong password is answered once the next try may be made.
    /// An account whose password is to be changed at its next sign-in is
    /// answered `ok new-password TICKET` in place of `done` or
    /// `needs-step`, and after its second step `ok new-password` in place
    /// of `ok done` (ADR 1115).
    Begin {
        /// The browser's address.
        from: String,
        /// The account.
        name: String,
        /// The password typed.
        password: Vec<u8>,
    },
    /// Skip the second step of sign-in `ticket` for a browser that
    /// "Trust this browser for 30 days" gave `token`.
    Trusted {
        /// The sign-in's ticket.
        ticket: Vec<u8>,
        /// The browser's token.
        token: Vec<u8>,
    },
    /// An app's code or a recovery code for sign-in `ticket`.
    Code {
        /// The sign-in's ticket.
        ticket: Vec<u8>,
        /// The code typed.
        code: Vec<u8>,
    },
    /// The new password of sign-in `ticket`, whose account is to have
    /// its password changed at its next sign-in (ADR 1115). The answer
    /// is `ok done` or `ok needs-step`, what the sign-in needs next.
    NewPassword {
        /// The sign-in's ticket.
        ticket: Vec<u8>,
        /// The new password typed.
        password: Vec<u8>,
    },
    /// A passkey challenge, for `purpose`, for relying party
    /// `relying_party`. The answer is `ok` and the challenge, then the
    /// IDs of the account's passkeys for that relying party, all in
    /// hexadecimal, separated by spaces (none for [`Purpose::Alone`]).
    Challenge {
        /// What it is for.
        purpose: Purpose,
        /// The relying party's ID.
        relying_party: String,
    },
    /// A passkey's answer, for `purpose`. A passkey alone is answered as
    /// `begin` is when no step is needed: `ok done TICKET NAME`.
    Passkey {
        /// What it is for.
        purpose: Purpose,
        /// The answer.
        assertion: Assertion,
    },
    /// Start the session of sign-in `ticket`, once done: its worker,
    /// with the three descriptors sent: the pipe it reads admind's calls
    /// from, the pipe it writes replies to, and the log.
    /// With `trust`, the browser, described by `browser`, is trusted for
    /// 30 days. The answer is `ok PROCESS SESSION`, and the browser's
    /// token when it is trusted.
    Start {
        /// The sign-in's ticket.
        ticket: Vec<u8>,
        /// Whether to trust the browser for 30 days.
        trust: bool,
        /// The browser, in the person's words for it: "Firefox on Linux".
        browser: String,
    },
    /// Unlock session `session` for 15 minutes. The answer is `ok` and
    /// when it locks, in Unix seconds.
    Unlock {
        /// The session.
        session: String,
        /// How the person proved it is them.
        proof: Proof,
    },
    /// Keep session `session` unlocked for 15 minutes from now, while it
    /// is unlocked.
    Extend {
        /// The session.
        session: String,
    },
    /// Lock session `session` now.
    Lock {
        /// The session.
        session: String,
    },
    /// Session `session` ended: signed out, timed out, or ended from the
    /// console by `by` (ADR 0562), an administrator or the account itself
    /// from another of its sessions. authd's audit line names `by`, and
    /// when it is another account, the person is told at their next
    /// sign-in.
    End {
        /// The session.
        session: String,
        /// Who ended it from the console's Accounts page, if someone did.
        by: Option<String>,
    },
    /// Run `command` as an administrator, as `elevate` does, by `by`'s
    /// right, with the four descriptors sent: its 0, 1 and 2, and the
    /// pipe of signals. Answered as `elevate` is.
    Elevate {
        /// Whose right.
        by: Elevator,
        /// The language settings, as `NAME=value`.
        language: Vec<String>,
        /// The command and its arguments.
        command: Vec<Vec<u8>>,
    },
    /// Run `command` as the person whose session or token `by` names, with
    /// their own rights, in their resource domain, which it holds as a
    /// shell of theirs does (ADR 1150), with the four descriptors sent, as
    /// [`Console::Elevate`]'s are. It asks for no unlocked session and no
    /// administrator. Answered as `elevate` is.
    Run {
        /// Whose command: `area` is the action's, as for `elevate`.
        by: Elevator,
        /// The language settings, as `NAME=value`.
        language: Vec<String>,
        /// The command and its arguments.
        command: Vec<Vec<u8>>,
    },
    /// Whether `token` is an API token, used from `from`. The answer is
    /// `ok NAME SCOPES UNTIL`.
    Token {
        /// The token.
        token: Vec<u8>,
        /// The address it came from.
        from: String,
    },
    /// Start a worker for `token`'s owner, as [`Console::Start`] does.
    TokenStart {
        /// The token.
        token: Vec<u8>,
    },
    /// Whether `token` is an MCP client's token or pass (ADR 0690), used
    /// from `from`. The answer is `ok OWNER NAME WAY SCOPES UNTIL`.
    Client {
        /// The token or the pass.
        token: Vec<u8>,
        /// The address it came from; empty for a pass, which comes from
        /// this machine.
        from: String,
    },
    /// Start a worker for the owner of the MCP client whose token or pass
    /// is `token`, as [`Console::Start`] does.
    ClientStart {
        /// The token or the pass.
        token: Vec<u8>,
    },
    /// Run the console's read `action` with `arguments` as an
    /// administrator, for the MCP client whose token or pass is `token`,
    /// with the four descriptors sent, as [`Console::Elevate`]'s are.
    /// authd does not run the command an action names: it starts `admind
    /// --read`, which runs the console's reads and nothing else
    /// (ADR 0691). Answered as `elevate` is.
    ClientRead {
        /// The token or the pass.
        token: Vec<u8>,
        /// The action's ID.
        action: String,
        /// The action's arguments, as JSON.
        arguments: Vec<u8>,
    },
    /// The words of the question that allowing app `id` `permission` asks
    /// (ADR 1430), with the four descriptors sent, as
    /// [`Console::Elevate`]'s are. authd starts a program that prints them
    /// as JSON. Answered as `elevate` is.
    PermissionWords {
        /// The session's ID.
        session: String,
        /// As [`Allowing::machine`].
        machine: bool,
        /// The app's full ID.
        id: String,
        /// The permission.
        permission: String,
    },
    /// Allow an app a permission, once `proof` shows that it is the
    /// session's person who does (ADR 1430), with the four descriptors
    /// sent, as [`Console::Elevate`]'s are. Answered as `elevate` is.
    PermissionGive {
        /// The session's ID.
        session: String,
        /// What is allowed.
        allowing: Allowing,
        /// The proof, which an unlocked session gives too.
        proof: Proof,
    },
    /// Whether `process` is the program authd started for a yes that was
    /// proved, to allow `uid` just this. Once: the yes is used up by it.
    /// bundled asks it before it keeps the yes, so that no other program
    /// of root's can say one (ADR 0493).
    PermissionProven {
        /// The process that asked bundled.
        process: u64,
        /// Whose permission is given.
        uid: u32,
        /// The app's full ID.
        id: String,
        /// The permission.
        permission: String,
        /// As [`Allowing::list`].
        list: String,
    },
    /// Whether `owner` has an MCP client `name` that may still connect,
    /// which admind asks before it shows or runs what a client asked
    /// for. Answered as [`Console::Client`] is.
    ClientOf {
        /// Whose client.
        owner: String,
        /// Its name.
        name: String,
    },
    /// Every account's MCP clients, as JSON, with none of their secrets:
    /// an administrator's to ask, inside elevate.
    ClientsAll,
    /// Remove `owner`'s MCP client `name`: an administrator's to ask,
    /// inside elevate.
    ClientRemoveOf {
        /// Whose client.
        owner: String,
        /// Its name.
        name: String,
    },
    /// Start `pane` for session `session` on the terminal sent, the one
    /// descriptor, whose other side admind keeps (ADR 0517): as the person,
    /// as an SSH session on a terminal is started, or, with `admin`, as
    /// root for an administrator whose session is unlocked, which ends when
    /// the session locks. The answer is `ok PROCESS`; authd does not hold
    /// the request.
    Terminal {
        /// The console session.
        session: String,
        /// Whether it is root's.
        admin: bool,
        /// The terminal's type, as `TERM`.
        term: String,
        /// What it runs.
        pane: Pane,
        /// The browser's language settings, as `NAME=value`.
        language: Vec<String>,
    },
    /// Follow `what` for session `session` (ADRs 0518 and 1150): a
    /// command that authd writes itself, from options it checks, on the two
    /// descriptors sent, the write ends of the pipes admind reads its output
    /// and its errors from. As the person, or for the whole log and the
    /// machine's containers as root for an administrator whose session is
    /// unlocked, which ends when the session locks. The answer is `ok
    /// PROCESS`; authd does not hold the request.
    Follow {
        /// The console session.
        session: String,
        /// What is followed.
        what: What,
    },
    /// Administrator `by` ended terminal `title` of account `name` from the
    /// console's Accounts page (ADR 0562). admind ends it; authd writes the
    /// audit line and tells `name` at their next sign-in.
    TerminalEnded {
        /// The terminal's account.
        name: String,
        /// The administrator who ended it.
        by: String,
        /// The terminal's name, as its owner gave it.
        title: String,
    },
    /// End the follow `process` of session `session`, which admind no
    /// longer reads (ADR 0518).
    FollowEnd {
        /// The console session.
        session: String,
        /// The follow's process, as `follow` answered it.
        process: i32,
    },
    /// The asker's own second steps and tokens, as lines of the answer.
    Steps,
    /// Begin adding an authenticator app: the answer is `ok` and the
    /// `otpauth://` URI, for the machine named `host`.
    AppBegin {
        /// The asker's password, or empty when they unlocked their
        /// session.
        proof: Vec<u8>,
        /// The machine's name, for the app to show.
        host: String,
    },
    /// Finish adding the app with a code from it. The first second step
    /// also makes the recovery codes, which the answer gives, once.
    AppConfirm {
        /// The code.
        code: Vec<u8>,
    },
    /// Remove the authenticator app.
    AppRemove {
        /// As for [`Console::AppBegin`].
        proof: Vec<u8>,
    },
    /// Begin adding a passkey for `relying_party`: the answer is `ok`, the
    /// challenge, the user handle, and the IDs of the asker's passkeys
    /// there already, in hexadecimal, separated by spaces.
    PasskeyBegin {
        /// As for [`Console::AppBegin`].
        proof: Vec<u8>,
        /// The relying party's ID.
        relying_party: String,
    },
    /// Add the passkey the browser made, named `name`.
    PasskeyAdd {
        /// The challenge it answers.
        challenge: Vec<u8>,
        /// The console's origin.
        origin: String,
        /// The relying party's ID.
        relying_party: String,
        /// The person's name for it.
        name: String,
        /// The browser's client data.
        client_data: Vec<u8>,
        /// The attestation object.
        attestation: Vec<u8>,
    },
    /// Remove the passkey with credential ID `id`.
    PasskeyRemove {
        /// As for [`Console::AppBegin`].
        proof: Vec<u8>,
        /// Its ID.
        id: Vec<u8>,
    },
    /// Rename the passkey with credential ID `id`.
    PasskeyRename {
        /// Its ID.
        id: Vec<u8>,
        /// Its new name.
        name: String,
    },
    /// Make 10 new recovery codes, in place of those there are: the
    /// answer gives them, once.
    Codes {
        /// As for [`Console::AppBegin`].
        proof: Vec<u8>,
    },
    /// Trust no browser of the asker's any more.
    TrustedForget,
    /// Make an API token: the answer gives it, once.
    TokenAdd {
        /// As for [`Console::AppBegin`].
        proof: Vec<u8>,
        /// Its name.
        name: String,
        /// The areas it may act in, or `*`.
        scopes: Vec<String>,
        /// The days it lasts, 1 to 366.
        days: u32,
    },
    /// Remove the API token named `name`.
    TokenRemove {
        /// Its name.
        name: String,
    },
    /// The asker's own MCP clients, as JSON, with none of their secrets.
    Clients,
    /// Let an MCP client in (ADR 0690). The answer gives the token of
    /// one that connects over HTTPS, once, and nothing for one that
    /// connects over SSH.
    ClientAdd {
        /// As for [`Console::AppBegin`].
        proof: Vec<u8>,
        /// Its name.
        name: String,
        /// How it connects.
        way: Way,
        /// What it may reach: an area, for all of its reads and to ask
        /// for its changes, an area with `:read`, for the reads its owner
        /// has before unlocking, or `*` in place of the area.
        scopes: Vec<String>,
        /// The days it lasts, 1 to 366.
        days: u32,
    },
    /// Remove the asker's MCP client named `name`.
    ClientRemove {
        /// Its name.
        name: String,
    },
    /// A pass for the asker's MCP client `name`, which connects over
    /// SSH: what `admin mcp` gives admind in place of a token. The answer
    /// is `ok PASS UNTIL`.
    ClientPass {
        /// The client's name.
        name: String,
        /// The address the asker's SSH session says it came from, or
        /// nothing. The list of clients shows it as where the client was
        /// last used from; it is the asker's word, and proves nothing.
        from: String,
    },
}

/// The bytes of hexadecimal `text`, or `None`.
pub fn from_hex(text: &[u8]) -> Option<Vec<u8>> {
    let (pairs, odd) = text.as_chunks::<2>();
    if !odd.is_empty() {
        return None;
    }
    let digit = |byte: u8| char::from(byte).to_digit(16);
    pairs.iter().map(|&[high, low]| u8::try_from(digit(high)? * 16 + digit(low)?).ok()).collect()
}

impl Purpose {
    fn fields(&self) -> (&'static [u8], Vec<u8>) {
        match self {
            Purpose::SignIn(ticket) => (b"sign-in", hex(ticket).into_bytes()),
            Purpose::Alone(from) => (b"alone", from.as_bytes().to_vec()),
            Purpose::Unlock(session) => (b"unlock", session.as_bytes().to_vec()),
            Purpose::Permission(session, allowing) => {
                (b"permission", format!("{session} {}", allowing.words().join(" ")).into_bytes())
            }
        }
    }

    fn decode(kind: &[u8], value: &[u8]) -> Option<Purpose> {
        match kind {
            b"sign-in" => Some(Purpose::SignIn(from_hex(value)?)),
            b"alone" => Some(Purpose::Alone(String::from_utf8(value.to_vec()).ok()?)),
            b"unlock" => Some(Purpose::Unlock(String::from_utf8(value.to_vec()).ok()?)),
            b"permission" => {
                let value = text(value)?;
                let words: Vec<&str> = value.split(' ').collect();
                let [session, whose, id, permission, list] = *words else { return None };
                let allowing = Allowing::of([whose, id, permission, list].map(str::as_bytes))?;
                Some(Purpose::Permission(session.into(), allowing))
            }
            _ => None,
        }
    }
}

impl Allowing {
    /// Its four words in a request.
    fn words(&self) -> [&str; 4] {
        [whose(self.machine), &self.id, &self.permission, &self.list]
    }

    /// Reads back [`Allowing::words`].
    fn of([whose, id, permission, list]: [&[u8]; 4]) -> Option<Allowing> {
        Some(Allowing {
            machine: is_machine(whose)?,
            id: text(id)?,
            permission: text(permission)?,
            list: text(list)?,
        })
    }
}

/// The word of a request for whose access a permission is about.
fn whose(machine: bool) -> &'static str {
    if machine { "machine" } else { "mine" }
}

/// Reads back [`whose`].
fn is_machine(word: &[u8]) -> Option<bool> {
    match word {
        b"machine" => Some(true),
        b"mine" => Some(false),
        _ => None,
    }
}

impl Proof {
    /// Its kind and what proves it, the last fields of a request.
    fn fields(&self) -> Vec<Vec<u8>> {
        match self {
            Proof::Password(password) => vec![b"password".to_vec(), password.clone()],
            Proof::Code(code) => vec![b"code".to_vec(), code.clone()],
            Proof::Passkey(assertion) => {
                let mut fields = vec![b"passkey".to_vec()];
                fields.extend(assertion.fields());
                fields
            }
        }
    }

    /// Reads back [`Proof::fields`].
    fn decode(fields: &[&[u8]]) -> Option<Proof> {
        Some(match *fields {
            [b"password", password] => Proof::Password(password.to_vec()),
            [b"code", code] => Proof::Code(code.to_vec()),
            [b"passkey", ref assertion @ ..] => Proof::Passkey(Assertion::decode(assertion)?),
            _ => return None,
        })
    }
}

impl Assertion {
    fn fields(&self) -> Vec<Vec<u8>> {
        vec![
            hex(&self.challenge).into_bytes(),
            self.origin.as_bytes().to_vec(),
            self.relying_party.as_bytes().to_vec(),
            hex(&self.credential).into_bytes(),
            hex(&self.client_data).into_bytes(),
            hex(&self.authenticator_data).into_bytes(),
            hex(&self.signature).into_bytes(),
            hex(&self.user_handle).into_bytes(),
        ]
    }

    fn decode(fields: &[&[u8]]) -> Option<Assertion> {
        let [challenge, origin, party, credential, client, data, signature, handle] = fields else {
            return None;
        };
        Some(Assertion {
            challenge: from_hex(challenge)?,
            origin: String::from_utf8(origin.to_vec()).ok()?,
            relying_party: String::from_utf8(party.to_vec()).ok()?,
            credential: from_hex(credential)?,
            client_data: from_hex(client)?,
            authenticator_data: from_hex(data)?,
            signature: from_hex(signature)?,
            user_handle: from_hex(handle)?,
        })
    }
}

/// `field` as text, if it is UTF-8.
fn text(field: &[u8]) -> Option<String> {
    String::from_utf8(field.to_vec()).ok()
}

/// Each of `fields` as text, if each is UTF-8.
fn texts(fields: &[&[u8]]) -> Option<Vec<String>> {
    fields.iter().map(|field| text(field)).collect()
}

/// The fields of a request to run a command, after its `verb`: whose right,
/// the language settings, `--`, and the command's words.
fn command_fields(
    verb: &[u8],
    by: &Elevator,
    language: &[String],
    command: &[Vec<u8>],
) -> Vec<Vec<u8>> {
    let mut fields = vec![verb.to_vec()];
    match by {
        Elevator::Session(session) => {
            fields.extend([b"session".to_vec(), session.as_bytes().to_vec()]);
        }
        Elevator::Token { token, area } => {
            fields.extend([b"token".to_vec(), hex(token).into_bytes(), area.as_bytes().to_vec()]);
        }
    }
    fields.extend(language.iter().map(|setting| setting.as_bytes().to_vec()));
    fields.push(b"--".to_vec());
    fields.extend(command.iter().cloned());
    fields
}

/// Reads back [`command_fields`], after the verb. A command has at least
/// its program.
fn command_of(fields: &[&[u8]]) -> Option<(Elevator, Vec<String>, Vec<Vec<u8>>)> {
    let (by, rest) = match *fields {
        [b"session", session, ref rest @ ..] => (Elevator::Session(text(session)?), rest),
        [b"token", token, area, ref rest @ ..] => {
            (Elevator::Token { token: from_hex(token)?, area: text(area)? }, rest)
        }
        _ => return None,
    };
    let split = rest.iter().position(|field| *field == b"--")?;
    let language = texts(&rest[..split])?;
    let command: Vec<Vec<u8>> = rest[split + 1..].iter().map(|word| word.to_vec()).collect();
    (!command.is_empty()).then_some((by, language, command))
}

impl Console {
    /// Its fields after `console`, as [`Request::encode`] sends them.
    ///
    /// [`Request::encode`]: crate::request::Request::encode
    pub fn fields(&self) -> Vec<Vec<u8>> {
        let words = |words: &[&[u8]]| words.iter().map(|w| w.to_vec()).collect::<Vec<_>>();
        match self {
            Console::Begin { from, name, password } => {
                words(&[b"begin", from.as_bytes(), name.as_bytes(), password])
            }
            Console::Trusted { ticket, token } => {
                words(&[b"trusted", hex(ticket).as_bytes(), hex(token).as_bytes()])
            }
            Console::Code { ticket, code } => words(&[b"code", hex(ticket).as_bytes(), code]),
            Console::NewPassword { ticket, password } => {
                words(&[b"new-password", hex(ticket).as_bytes(), password])
            }
            Console::Challenge { purpose, relying_party } => {
                let (kind, value) = purpose.fields();
                words(&[b"challenge", kind, &value, relying_party.as_bytes()])
            }
            Console::Passkey { purpose, assertion } => {
                let (kind, value) = purpose.fields();
                let mut fields = words(&[b"passkey", kind, &value]);
                fields.extend(assertion.fields());
                fields
            }
            Console::Start { ticket, trust, browser } => words(&[
                b"start",
                hex(ticket).as_bytes(),
                if *trust { b"trust" } else { b"once" },
                browser.as_bytes(),
            ]),
            Console::Unlock { session, proof } => {
                let mut fields = words(&[b"unlock", session.as_bytes()]);
                fields.extend(proof.fields());
                fields
            }
            Console::Extend { session } => words(&[b"extend", session.as_bytes()]),
            Console::Lock { session } => words(&[b"lock", session.as_bytes()]),
            Console::End { session, by: None } => words(&[b"end", session.as_bytes()]),
            Console::End { session, by: Some(by) } => {
                words(&[b"end", session.as_bytes(), b"by", by.as_bytes()])
            }
            Console::Elevate { by, language, command } => {
                command_fields(b"elevate", by, language, command)
            }
            Console::Run { by, language, command } => command_fields(b"run", by, language, command),
            Console::Token { token, from } => {
                words(&[b"token", hex(token).as_bytes(), from.as_bytes()])
            }
            Console::TokenStart { token } => words(&[b"token-start", hex(token).as_bytes()]),
            Console::Client { token, from } => {
                words(&[b"client", hex(token).as_bytes(), from.as_bytes()])
            }
            Console::ClientStart { token } => words(&[b"client-start", hex(token).as_bytes()]),
            Console::ClientRead { token, action, arguments } => words(&[
                b"client-read",
                hex(token).as_bytes(),
                action.as_bytes(),
                hex(arguments).as_bytes(),
            ]),
            Console::PermissionWords { session, machine, id, permission } => words(&[
                b"permission-words",
                session.as_bytes(),
                whose(*machine).as_bytes(),
                id.as_bytes(),
                permission.as_bytes(),
            ]),
            Console::PermissionGive { session, allowing, proof } => {
                let mut fields = words(&[b"permission-give", session.as_bytes()]);
                fields.extend(allowing.words().map(|word| word.as_bytes().to_vec()));
                fields.extend(proof.fields());
                fields
            }
            Console::PermissionProven { process, uid, id, permission, list } => words(&[
                b"permission-proven",
                process.to_string().as_bytes(),
                uid.to_string().as_bytes(),
                id.as_bytes(),
                permission.as_bytes(),
                list.as_bytes(),
            ]),
            Console::ClientOf { owner, name } => {
                words(&[b"client-of", owner.as_bytes(), name.as_bytes()])
            }
            Console::ClientsAll => words(&[b"clients-all"]),
            Console::ClientRemoveOf { owner, name } => {
                words(&[b"client-remove-of", owner.as_bytes(), name.as_bytes()])
            }
            Console::Terminal { session, admin, term, pane, language } => {
                let whose: &[u8] = if *admin { b"admin" } else { b"own" };
                let mut fields = words(&[b"terminal", session.as_bytes(), whose, term.as_bytes()]);
                fields.extend(pane.fields().map(<[u8]>::to_vec));
                fields.extend(language.iter().map(|s| s.as_bytes().to_vec()));
                fields
            }
            Console::Follow { session, what } => {
                let mut fields = words(&[b"follow", session.as_bytes()]);
                fields.extend(what.fields());
                fields
            }
            Console::TerminalEnded { name, by, title } => {
                words(&[b"terminal-ended", name.as_bytes(), by.as_bytes(), title.as_bytes()])
            }
            Console::FollowEnd { session, process } => {
                words(&[b"follow-end", session.as_bytes(), process.to_string().as_bytes()])
            }
            Console::Steps => words(&[b"steps"]),
            Console::AppBegin { proof, host } => words(&[b"app-begin", proof, host.as_bytes()]),
            Console::AppConfirm { code } => words(&[b"app-confirm", code]),
            Console::AppRemove { proof } => words(&[b"app-remove", proof]),
            Console::PasskeyBegin { proof, relying_party } => {
                words(&[b"passkey-begin", proof, relying_party.as_bytes()])
            }
            Console::PasskeyAdd {
                challenge,
                origin,
                relying_party,
                name,
                client_data,
                attestation,
            } => words(&[
                b"passkey-add",
                hex(challenge).as_bytes(),
                origin.as_bytes(),
                relying_party.as_bytes(),
                name.as_bytes(),
                hex(client_data).as_bytes(),
                hex(attestation).as_bytes(),
            ]),
            Console::PasskeyRemove { proof, id } => {
                words(&[b"passkey-remove", proof, hex(id).as_bytes()])
            }
            Console::PasskeyRename { id, name } => {
                words(&[b"passkey-rename", hex(id).as_bytes(), name.as_bytes()])
            }
            Console::Codes { proof } => words(&[b"codes", proof]),
            Console::TrustedForget => words(&[b"trusted-forget"]),
            Console::TokenAdd { proof, name, scopes, days } => words(&[
                b"token-add",
                proof,
                name.as_bytes(),
                scopes.join(",").as_bytes(),
                days.to_string().as_bytes(),
            ]),
            Console::TokenRemove { name } => words(&[b"token-remove", name.as_bytes()]),
            Console::Clients => words(&[b"clients"]),
            Console::ClientAdd { proof, name, way, scopes, days } => words(&[
                b"client-add",
                proof,
                name.as_bytes(),
                way.word().as_bytes(),
                scopes.join(",").as_bytes(),
                days.to_string().as_bytes(),
            ]),
            Console::ClientRemove { name } => words(&[b"client-remove", name.as_bytes()]),
            Console::ClientPass { name, from } => {
                words(&[b"client-pass", name.as_bytes(), from.as_bytes()])
            }
        }
    }

    /// The request whose fields after `console` are `fields`.
    pub fn decode(fields: &[&[u8]]) -> Option<Console> {
        let scopes_of = |field: &[u8]| -> Option<Vec<String>> {
            Some(text(field)?.split(',').filter(|s| !s.is_empty()).map(String::from).collect())
        };
        Some(match *fields {
            [b"begin", from, name, password] => {
                Console::Begin { from: text(from)?, name: text(name)?, password: password.to_vec() }
            }
            [b"trusted", ticket, token] => {
                Console::Trusted { ticket: from_hex(ticket)?, token: from_hex(token)? }
            }
            [b"code", ticket, code] => {
                Console::Code { ticket: from_hex(ticket)?, code: code.to_vec() }
            }
            [b"new-password", ticket, password] => {
                Console::NewPassword { ticket: from_hex(ticket)?, password: password.to_vec() }
            }
            [b"challenge", kind, value, party] => Console::Challenge {
                purpose: Purpose::decode(kind, value)?,
                relying_party: text(party)?,
            },
            [b"passkey", kind, value, ref assertion @ ..] => Console::Passkey {
                purpose: Purpose::decode(kind, value)?,
                assertion: Assertion::decode(assertion)?,
            },
            [b"start", ticket, trust @ (b"trust" | b"once"), browser] => Console::Start {
                ticket: from_hex(ticket)?,
                trust: trust == b"trust",
                browser: text(browser)?,
            },
            [b"unlock", session, ref proof @ ..] => {
                Console::Unlock { session: text(session)?, proof: Proof::decode(proof)? }
            }
            [b"extend", session] => Console::Extend { session: text(session)? },
            [b"lock", session] => Console::Lock { session: text(session)? },
            [b"end", session] => Console::End { session: text(session)?, by: None },
            [b"end", session, b"by", by] => {
                Console::End { session: text(session)?, by: Some(text(by)?) }
            }
            [b"elevate", ref rest @ ..] => {
                let (by, language, command) = command_of(rest)?;
                Console::Elevate { by, language, command }
            }
            [b"run", ref rest @ ..] => {
                let (by, language, command) = command_of(rest)?;
                Console::Run { by, language, command }
            }
            [b"token", token, from] => {
                Console::Token { token: from_hex(token)?, from: text(from)? }
            }
            [b"token-start", token] => Console::TokenStart { token: from_hex(token)? },
            [
                b"terminal",
                session,
                whose @ (b"own" | b"admin"),
                term,
                kind,
                name,
                ref language @ ..,
            ] => Console::Terminal {
                session: text(session)?,
                admin: whose == b"admin",
                term: text(term)?,
                pane: Pane::decode(kind, name)?,
                language: texts(language)?,
            },
            [b"follow", session, ref what @ ..] => {
                Console::Follow { session: text(session)?, what: What::decode(what)? }
            }
            [b"terminal-ended", name, by, title] => {
                Console::TerminalEnded { name: text(name)?, by: text(by)?, title: text(title)? }
            }
            [b"follow-end", session, process] => Console::FollowEnd {
                session: text(session)?,
                process: text(process)?.parse().ok().filter(|process: &i32| *process > 0)?,
            },
            [b"steps"] => Console::Steps,
            [b"app-begin", proof, host] => {
                Console::AppBegin { proof: proof.to_vec(), host: text(host)? }
            }
            [b"app-confirm", code] => Console::AppConfirm { code: code.to_vec() },
            [b"app-remove", proof] => Console::AppRemove { proof: proof.to_vec() },
            [b"passkey-begin", proof, party] => {
                Console::PasskeyBegin { proof: proof.to_vec(), relying_party: text(party)? }
            }
            [b"passkey-add", challenge, origin, party, name, client, attestation] => {
                Console::PasskeyAdd {
                    challenge: from_hex(challenge)?,
                    origin: text(origin)?,
                    relying_party: text(party)?,
                    name: text(name)?,
                    client_data: from_hex(client)?,
                    attestation: from_hex(attestation)?,
                }
            }
            [b"passkey-remove", proof, id] => {
                Console::PasskeyRemove { proof: proof.to_vec(), id: from_hex(id)? }
            }
            [b"passkey-rename", id, name] => {
                Console::PasskeyRename { id: from_hex(id)?, name: text(name)? }
            }
            [b"codes", proof] => Console::Codes { proof: proof.to_vec() },
            [b"trusted-forget"] => Console::TrustedForget,
            [b"token-add", proof, name, scopes, days] => Console::TokenAdd {
                proof: proof.to_vec(),
                name: text(name)?,
                scopes: scopes_of(scopes)?,
                days: text(days)?.parse().ok()?,
            },
            [b"token-remove", name] => Console::TokenRemove { name: text(name)? },
            [b"client", token, from] => {
                Console::Client { token: from_hex(token)?, from: text(from)? }
            }
            [b"client-start", token] => Console::ClientStart { token: from_hex(token)? },
            [b"client-read", token, action, arguments] => Console::ClientRead {
                token: from_hex(token)?,
                action: text(action)?,
                arguments: from_hex(arguments)?,
            },
            [b"permission-words", session, whose, id, permission] => Console::PermissionWords {
                session: text(session)?,
                machine: is_machine(whose)?,
                id: text(id)?,
                permission: text(permission)?,
            },
            [b"permission-give", session, whose, id, permission, list, ref proof @ ..] => {
                Console::PermissionGive {
                    session: text(session)?,
                    allowing: Allowing::of([whose, id, permission, list])?,
                    proof: Proof::decode(proof)?,
                }
            }
            [b"permission-proven", process, uid, id, permission, list] => {
                Console::PermissionProven {
                    process: text(process)?.parse().ok()?,
                    uid: text(uid)?.parse().ok()?,
                    id: text(id)?,
                    permission: text(permission)?,
                    list: text(list)?,
                }
            }
            [b"client-of", owner, name] => {
                Console::ClientOf { owner: text(owner)?, name: text(name)? }
            }
            [b"clients-all"] => Console::ClientsAll,
            [b"client-remove-of", owner, name] => {
                Console::ClientRemoveOf { owner: text(owner)?, name: text(name)? }
            }
            [b"clients"] => Console::Clients,
            [b"client-add", proof, name, way, scopes, days] => Console::ClientAdd {
                proof: proof.to_vec(),
                name: text(name)?,
                way: Way::of(way)?,
                scopes: scopes_of(scopes)?,
                days: text(days)?.parse().ok()?,
            },
            [b"client-remove", name] => Console::ClientRemove { name: text(name)? },
            [b"client-pass", name, from] => {
                Console::ClientPass { name: text(name)?, from: text(from)? }
            }
            _ => return None,
        })
    }

    /// Whether root asks it, which is admind, bundled for
    /// [`Console::PermissionProven`] or, for the two about every account's
    /// MCP clients, an administrator inside elevate, rather than the
    /// person whose account it is about.
    pub fn is_admind(&self) -> bool {
        matches!(
            self,
            Console::Begin { .. }
                | Console::Trusted { .. }
                | Console::Code { .. }
                | Console::NewPassword { .. }
                | Console::Challenge { .. }
                | Console::Passkey { .. }
                | Console::Start { .. }
                | Console::Unlock { .. }
                | Console::Extend { .. }
                | Console::Lock { .. }
                | Console::End { .. }
                | Console::Elevate { .. }
                | Console::Run { .. }
                | Console::Token { .. }
                | Console::TokenStart { .. }
                | Console::Client { .. }
                | Console::ClientStart { .. }
                | Console::ClientRead { .. }
                | Console::PermissionWords { .. }
                | Console::PermissionGive { .. }
                | Console::PermissionProven { .. }
                | Console::ClientOf { .. }
                | Console::ClientsAll
                | Console::ClientRemoveOf { .. }
                | Console::Terminal { .. }
                | Console::Follow { .. }
                | Console::FollowEnd { .. }
                | Console::TerminalEnded { .. }
        )
    }

    /// Its secrets wiped: passwords, codes, tickets, tokens and passes.
    pub fn wipe(&mut self) {
        match self {
            Console::Begin { password, .. } => wipe(password),
            Console::Trusted { ticket, token } => {
                wipe(ticket);
                wipe(token);
            }
            Console::Code { ticket, code } => {
                wipe(ticket);
                wipe(code);
            }
            Console::NewPassword { ticket, password } => {
                wipe(ticket);
                wipe(password);
            }
            Console::Challenge { purpose: Purpose::SignIn(ticket), .. }
            | Console::Passkey { purpose: Purpose::SignIn(ticket), .. }
            | Console::Start { ticket, .. } => wipe(ticket),
            Console::Unlock { proof: Proof::Password(secret) | Proof::Code(secret), .. }
            | Console::PermissionGive {
                proof: Proof::Password(secret) | Proof::Code(secret),
                ..
            }
            | Console::Elevate { by: Elevator::Token { token: secret, .. }, .. }
            | Console::Run { by: Elevator::Token { token: secret, .. }, .. }
            | Console::Token { token: secret, .. }
            | Console::TokenStart { token: secret }
            | Console::Client { token: secret, .. }
            | Console::ClientStart { token: secret }
            | Console::ClientRead { token: secret, .. }
            | Console::ClientAdd { proof: secret, .. }
            | Console::AppBegin { proof: secret, .. }
            | Console::AppConfirm { code: secret }
            | Console::AppRemove { proof: secret }
            | Console::PasskeyBegin { proof: secret, .. }
            | Console::PasskeyRemove { proof: secret, .. }
            | Console::Codes { proof: secret }
            | Console::TokenAdd { proof: secret, .. } => wipe(secret),
            Console::Challenge { .. }
            | Console::Passkey { .. }
            | Console::Unlock { proof: Proof::Passkey(_), .. }
            | Console::PermissionGive { proof: Proof::Passkey(_), .. }
            | Console::PermissionWords { .. }
            | Console::PermissionProven { .. }
            | Console::Extend { .. }
            | Console::Lock { .. }
            | Console::End { .. }
            | Console::Elevate { by: Elevator::Session(_), .. }
            | Console::Run { by: Elevator::Session(_), .. }
            | Console::Terminal { .. }
            | Console::Follow { .. }
            | Console::FollowEnd { .. }
            | Console::TerminalEnded { .. }
            | Console::Steps
            | Console::PasskeyAdd { .. }
            | Console::PasskeyRename { .. }
            | Console::TrustedForget
            | Console::TokenRemove { .. }
            | Console::ClientOf { .. }
            | Console::ClientsAll
            | Console::ClientRemoveOf { .. }
            | Console::Clients
            | Console::ClientRemove { .. }
            | Console::ClientPass { .. } => {}
        }
    }

    /// Its verb, for the log: what it is, never what it holds.
    pub fn verb(&self) -> &'static str {
        match self {
            Console::Begin { .. } => "begin",
            Console::Trusted { .. } => "trusted",
            Console::Code { .. } => "code",
            Console::NewPassword { .. } => "new-password",
            Console::Challenge { .. } => "challenge",
            Console::Passkey { .. } => "passkey",
            Console::Start { .. } => "start",
            Console::Unlock { .. } => "unlock",
            Console::Extend { .. } => "extend",
            Console::Lock { .. } => "lock",
            Console::End { .. } => "end",
            Console::Elevate { .. } => "elevate",
            Console::Run { .. } => "run",
            Console::Token { .. } => "token",
            Console::TokenStart { .. } => "token-start",
            Console::Terminal { .. } => "terminal",
            Console::Follow { .. } => "follow",
            Console::FollowEnd { .. } => "follow-end",
            Console::TerminalEnded { .. } => "terminal-ended",
            Console::Steps => "steps",
            Console::AppBegin { .. } => "app-begin",
            Console::AppConfirm { .. } => "app-confirm",
            Console::AppRemove { .. } => "app-remove",
            Console::PasskeyBegin { .. } => "passkey-begin",
            Console::PasskeyAdd { .. } => "passkey-add",
            Console::PasskeyRemove { .. } => "passkey-remove",
            Console::PasskeyRename { .. } => "passkey-rename",
            Console::Codes { .. } => "codes",
            Console::TrustedForget => "trusted-forget",
            Console::TokenAdd { .. } => "token-add",
            Console::TokenRemove { .. } => "token-remove",
            Console::Client { .. } => "client",
            Console::ClientStart { .. } => "client-start",
            Console::ClientRead { .. } => "client-read",
            Console::PermissionWords { .. } => "permission-words",
            Console::PermissionGive { .. } => "permission-give",
            Console::PermissionProven { .. } => "permission-proven",
            Console::ClientOf { .. } => "client-of",
            Console::ClientsAll => "clients-all",
            Console::ClientRemoveOf { .. } => "client-remove-of",
            Console::Clients => "clients",
            Console::ClientAdd { .. } => "client-add",
            Console::ClientRemove { .. } => "client-remove",
            Console::ClientPass { .. } => "client-pass",
        }
    }
}

impl std::fmt::Debug for Console {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Names and places only: never a password, code, ticket or token.
        match self {
            Console::Begin { from, name, .. } => {
                write!(f, "Console::Begin {{ from: {from:?}, name: {name:?} }}")
            }
            Console::Elevate { command, .. } => {
                let command: Vec<_> = command.iter().map(|w| String::from_utf8_lossy(w)).collect();
                write!(f, "Console::Elevate {{ command: {command:?} }}")
            }
            Console::Run { command, .. } => {
                let command: Vec<_> = command.iter().map(|w| String::from_utf8_lossy(w)).collect();
                write!(f, "Console::Run {{ command: {command:?} }}")
            }
            Console::Token { from, .. } => write!(f, "Console::Token {{ from: {from:?} }}"),
            Console::PasskeyRename { name, .. } | Console::PasskeyAdd { name, .. } => {
                write!(f, "Console::{} {{ name: {name:?} }}", self.verb())
            }
            Console::TokenAdd { name, scopes, days, .. } => write!(
                f,
                "Console::TokenAdd {{ name: {name:?}, scopes: {scopes:?}, days: {days} }}"
            ),
            Console::TokenRemove { name } => write!(f, "Console::TokenRemove {{ name: {name:?} }}"),
            Console::Client { from, .. } => write!(f, "Console::Client {{ from: {from:?} }}"),
            Console::ClientRead { action, .. } => {
                write!(f, "Console::ClientRead {{ action: {action:?} }}")
            }
            Console::ClientOf { owner, name } | Console::ClientRemoveOf { owner, name } => {
                write!(f, "Console::{} {{ owner: {owner:?}, name: {name:?} }}", self.verb())
            }
            Console::ClientAdd { name, way, scopes, days, .. } => write!(
                f,
                "Console::ClientAdd {{ name: {name:?}, way: {way:?}, scopes: {scopes:?}, days: \
                 {days} }}"
            ),
            Console::ClientRemove { name } | Console::ClientPass { name, .. } => {
                write!(f, "Console::{} {{ name: {name:?} }}", self.verb())
            }
            _ => write!(f, "Console::{}", self.verb()),
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        self.wipe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assertion() -> Assertion {
        Assertion {
            challenge: vec![1; 32],
            origin: "https://duke-nas.local:9090".into(),
            relying_party: "duke-nas.local".into(),
            credential: vec![0, 2, 0],
            client_data: br#"{"type":"webauthn.get"}"#.to_vec(),
            authenticator_data: vec![0; 37],
            signature: vec![0x30, 0x45, 0],
            user_handle: Vec::new(),
        }
    }

    fn log_follow(all: bool, filter: Filter) -> Console {
        Console::Follow { session: "3f9a".into(), what: What::Log { all, filter } }
    }

    fn podman(machine: bool) -> Allowing {
        Allowing {
            machine,
            id: "io.podman.podman".into(),
            permission: "runs-with-your-access".into(),
            list: "b5".repeat(32),
        }
    }

    fn give(allowing: Allowing, proof: Proof) -> Console {
        Console::PermissionGive { session: "3f9a".into(), allowing, proof }
    }

    fn round_trip(request: &Console) -> Option<Console> {
        let fields = request.fields();
        let borrowed: Vec<&[u8]> = fields.iter().map(Vec::as_slice).collect();
        Console::decode(&borrowed)
    }

    #[test]
    fn what_is_asked_of_an_apps_permission_goes_over_the_socket() {
        for request in [
            Console::Challenge {
                purpose: Purpose::Permission("3f9a".into(), podman(true)),
                relying_party: "example.org".into(),
            },
            Console::PermissionWords {
                session: "3f9a".into(),
                machine: false,
                id: "org.nodejs.node@24".into(),
                permission: "runs-with-your-access".into(),
            },
            give(podman(false), Proof::Password(b"a\x01b".to_vec())),
            give(podman(true), Proof::Code(b"123456".to_vec())),
            give(podman(true), Proof::Passkey(assertion())),
            Console::PermissionProven {
                process: 4321,
                uid: 0,
                id: podman(true).id,
                permission: podman(true).permission,
                list: podman(true).list,
            },
        ] {
            assert_eq!(round_trip(&request).as_ref(), Some(&request), "{request:?}");
        }
    }

    #[test]
    fn every_request_reads_back_as_sent() {
        let requests = vec![
            Console::Begin {
                from: "192.0.2.7".into(),
                name: "chase".into(),
                password: b"a\x01b".to_vec(),
            },
            Console::Trusted { ticket: vec![9; 32], token: vec![0; 32] },
            Console::Code { ticket: vec![9; 32], code: b"123456".to_vec() },
            Console::NewPassword { ticket: vec![9; 32], password: b"a\x01b".to_vec() },
            Console::Challenge {
                purpose: Purpose::SignIn(vec![9; 32]),
                relying_party: "duke-nas.local".into(),
            },
            Console::Challenge {
                purpose: Purpose::Alone("192.0.2.7".into()),
                relying_party: "example.org".into(),
            },
            Console::Challenge {
                purpose: Purpose::Unlock("3f9a".into()),
                relying_party: "example.org".into(),
            },
            Console::Passkey {
                purpose: Purpose::Alone("192.0.2.7".into()),
                assertion: assertion(),
            },
            Console::Passkey { purpose: Purpose::SignIn(vec![1]), assertion: assertion() },
            Console::Start { ticket: vec![9; 32], trust: true, browser: "Firefox on Linux".into() },
            Console::Start { ticket: vec![9; 32], trust: false, browser: String::new() },
            Console::Unlock { session: "3f9a".into(), proof: Proof::Password(b"secret".to_vec()) },
            Console::Unlock { session: "3f9a".into(), proof: Proof::Code(b"123456".to_vec()) },
            Console::Unlock { session: "3f9a".into(), proof: Proof::Passkey(assertion()) },
            Console::Extend { session: "3f9a".into() },
            Console::Lock { session: "3f9a".into() },
            Console::End { session: "3f9a".into(), by: None },
            Console::End { session: "3f9a".into(), by: Some("owner".into()) },
            Console::TerminalEnded {
                name: "helper".into(),
                by: "owner".into(),
                title: "build logs".into(),
            },
            Console::Elevate {
                by: Elevator::Session("3f9a".into()),
                language: vec!["LANG=C.UTF-8".into()],
                command: vec![b"service".to_vec(), b"restart".to_vec(), b"--".to_vec()],
            },
            Console::Elevate {
                by: Elevator::Token { token: vec![5; 40], area: "services".into() },
                language: vec![],
                command: vec![b"id".to_vec()],
            },
            Console::Run {
                by: Elevator::Session("3f9a".into()),
                language: vec!["LANG=C.UTF-8".into()],
                command: vec![b"containers".to_vec(), b"stop".to_vec(), b"--".to_vec()],
            },
            Console::Run {
                by: Elevator::Token { token: vec![5; 40], area: "containers".into() },
                language: vec![],
                command: vec![b"id".to_vec()],
            },
            Console::Token { token: vec![5; 40], from: "2001:db8::7".into() },
            Console::TokenStart { token: vec![5; 40] },
            Console::Terminal {
                session: "3f9a".into(),
                admin: false,
                term: "xterm-256color".into(),
                pane: Pane::Shell,
                language: vec!["LANG=en_US.UTF-8".into(), "LC_TIME=de_DE.UTF-8".into()],
            },
            Console::Terminal {
                session: "3f9a".into(),
                admin: true,
                term: "xterm-256color".into(),
                pane: Pane::Container("web".into()),
                language: vec![],
            },
            Console::Terminal {
                session: "3f9a".into(),
                admin: false,
                term: "xterm-256color".into(),
                pane: Pane::Devbox("dev".into()),
                language: vec!["LANG=en_US.UTF-8".into()],
            },
            log_follow(false, Filter::default()),
            log_follow(
                true,
                Filter {
                    service: Some("nginx".into()),
                    kernel: false,
                    priority: Some("warning".into()),
                    grep: Some("timed out".into()),
                    source: None,
                },
            ),
            log_follow(true, Filter { source: Some("bmc".into()), ..Filter::default() }),
            log_follow(false, Filter { kernel: true, ..Filter::default() }),
            Console::Follow {
                session: "3f9a".into(),
                what: What::Containers(Containers {
                    owner: Owner::Mine,
                    name: None,
                    stats: true,
                    logs: false,
                    lines: 0,
                }),
            },
            Console::Follow {
                session: "3f9a".into(),
                what: What::Containers(Containers {
                    owner: Owner::Machine,
                    name: Some("web".into()),
                    stats: true,
                    logs: true,
                    lines: 200,
                }),
            },
            Console::FollowEnd { session: "3f9a".into(), process: 4321 },
            Console::Steps,
            Console::AppBegin { proof: Vec::new(), host: "duke-nas".into() },
            Console::AppConfirm { code: b"123456".to_vec() },
            Console::AppRemove { proof: b"secret".to_vec() },
            Console::PasskeyBegin { proof: Vec::new(), relying_party: "duke-nas.local".into() },
            Console::PasskeyAdd {
                challenge: vec![1; 32],
                origin: "https://duke-nas.local:9090".into(),
                relying_party: "duke-nas.local".into(),
                name: "YubiKey 5C".into(),
                client_data: b"{}".to_vec(),
                attestation: vec![0xa3],
            },
            Console::PasskeyRemove { proof: Vec::new(), id: vec![1, 2] },
            Console::PasskeyRename { id: vec![1, 2], name: "Phone".into() },
            Console::Codes { proof: Vec::new() },
            Console::TrustedForget,
            Console::TokenAdd {
                proof: Vec::new(),
                name: "ansible".into(),
                scopes: vec!["*".into()],
                days: 365,
            },
            Console::TokenAdd {
                proof: Vec::new(),
                name: "nas".into(),
                scopes: vec!["snapshots".into(), "services:read".into()],
                days: 30,
            },
            Console::TokenRemove { name: "ansible".into() },
            Console::Client { token: b"dkc_chase_00ff".to_vec(), from: "192.0.2.7".into() },
            Console::Client { token: b"dkp_chase_00ff".to_vec(), from: String::new() },
            Console::ClientStart { token: b"dkc_chase_00ff".to_vec() },
            Console::ClientRead {
                token: b"dkp_chase_00ff".to_vec(),
                action: "logs.read-all".into(),
                arguments: br#"{"service":"nginx","grep":"a\u0000b"}"#.to_vec(),
            },
            Console::ClientRead {
                token: vec![0, 255],
                action: "storage.health".into(),
                arguments: Vec::new(),
            },
            Console::ClientOf { owner: "chase".into(), name: "workstation".into() },
            Console::ClientsAll,
            Console::ClientRemoveOf { owner: "alice".into(), name: "alice-laptop".into() },
            Console::Clients,
            Console::ClientAdd {
                proof: b"a\x01b".to_vec(),
                name: "night-watch".into(),
                way: Way::Https,
                scopes: vec!["logs".into(), "services:read".into()],
                days: 90,
            },
            Console::ClientAdd {
                proof: Vec::new(),
                name: "workstation".into(),
                way: Way::Ssh,
                scopes: vec!["*:read".into(), "services".into()],
                days: 366,
            },
            Console::ClientRemove { name: "night-watch".into() },
            Console::ClientPass { name: "workstation".into(), from: "192.0.2.7".into() },
            Console::ClientPass { name: "workstation".into(), from: String::new() },
        ];
        for request in &requests {
            assert_eq!(round_trip(request).as_ref(), Some(request), "{request:?}");
        }
    }

    #[test]
    fn malformed_requests_are_refused() {
        for fields in [
            &[&b"begin"[..], b"a", b"b"][..],
            &[b"trusted", b"zz", b"00"],
            &[b"code", b"123", b"1"],
            &[b"new-password", b"zz", b"secret"],
            &[b"new-password", b"00"],
            &[b"challenge", b"alone", b"\xff", b"party"],
            &[b"challenge", b"other", b"", b"party"],
            &[b"passkey", b"alone", b"", b"00"],
            &[b"start", b"00", b"always", b""],
            &[b"unlock", b"s", b"fingerprint", b"x"],
            &[b"elevate", b"session", b"s", b"LANG=C"],
            &[b"elevate", b"session", b"s", b"--"],
            &[b"elevate", b"password", b"s", b"--", b"id"],
            &[b"run", b"session", b"s", b"--"],
            &[b"run", b"session", b"s", b"id"],
            &[b"run", b"token", b"zz", b"containers", b"--", b"id"],
            &[b"run", b"token", b"00", b"--", b"id"],
            &[b"token-add", b"", b"n", b"*", b"many"],
            &[b"steps", b"more"],
            &[b"terminal", b"s", b"root", b"xterm", b"shell", b""],
            &[b"terminal", b"s", b"own"],
            // A pane has its kind and its name, and a shell has none.
            &[b"terminal", b"s", b"own", b"xterm"],
            &[b"terminal", b"s", b"own", b"xterm", b"shell"],
            &[b"terminal", b"s", b"own", b"xterm", b"shell", b"web"],
            &[b"terminal", b"s", b"own", b"xterm", b"command", b"id"],
            &[b"terminal", b"s", b"own", b"xterm", b"container", b"\xff"],
            &[b"terminal", b"s", b"own", b"xterm", b"shell", b"", b"\xff"],
            // A follow of the log has its nine fields, and says whose and
            // kernel or nothing in its own words; a NUL in one of them is
            // one more.
            &[b"follow", b"s", b"log", b"root", b"", b"", b"", b"", b""],
            &[b"follow", b"s", b"log", b"own", b"", b"yes", b"", b"", b""],
            &[b"follow", b"s", b"log", b"own", b"", b"", b"", b""],
            &[b"follow", b"s", b"log", b"own", b"a", b"b", b"", b"", b"", b""],
            &[b"follow", b"s", b"log", b"own", b"\xff", b"", b"", b"", b""],
            &[b"follow", b"s", b"log", b"own", b"", b"", b"", b"", b"\xff"],
            &[b"follow", b"s", b"own", b"", b"", b"", b"", b""],
            &[b"follow", b"s", b"containers", b"root", b"", b"stats", b"", b"0"],
            &[b"follow", b"s", b"containers", b"mine", b"", b"yes", b"", b"0"],
            &[b"follow", b"s", b"containers", b"mine", b"", b"stats", b"", b"-1"],
            &[b"follow", b"s", b"containers", b"mine", b"", b"stats", b""],
            &[b"follow", b"s", b"containers", b"mine", b"\xff", b"", b"", b"0"],
            &[b"follow", b"s"],
            &[b"follow-end", b"s", b"0"],
            &[b"follow-end", b"s", b"-1"],
            &[b"follow-end", b"s", b"x"],
            &[b"follow-end", b"s"],
            // An MCP client's token and a read's arguments go as
            // hexadecimal, its way is one of the two, and each request
            // has its own number of fields.
            &[b"client", b"zz", b"192.0.2.7"],
            &[b"client", b"00"],
            &[b"client-start", b"0"],
            &[b"client-read", b"00", b"logs.read-all", b"{}"],
            &[b"client-read", b"00", b"\xff", b"7b7d"],
            &[b"client-read", b"00", b"logs.read-all"],
            // Whose access is one of two words, a give carries what the
            // person saw and a proof, and a challenge's words are five.
            &[b"permission-words", b"s", b"root", b"a.b", b"p"],
            &[b"permission-words", b"s", b"mine", b"a.b"],
            &[b"permission-give", b"s", b"mine", b"a.b", b"p", b"l"],
            &[b"permission-give", b"s", b"mine", b"a.b", b"p", b"password", b"x"],
            &[b"permission-give", b"s", b"mine", b"a.b", b"p", b"l", b"yes", b"x"],
            &[b"permission-give", b"s", b"all", b"a.b", b"p", b"l", b"code", b"1"],
            &[b"permission-proven", b"-1", b"0", b"a.b", b"p", b"l"],
            &[b"permission-proven", b"4", b"root", b"a.b", b"p", b"l"],
            &[b"challenge", b"permission", b"s mine a.b p", b"party"],
            &[b"challenge", b"permission", b"s mine a.b p l more", b"party"],
            &[b"challenge", b"permission", b"s all a.b p l", b"party"],
            &[b"client-of", b"chase"],
            &[b"clients-all", b"chase"],
            &[b"client-remove-of", b"alice"],
            &[b"clients", b"all"],
            &[b"client-add", b"", b"n", b"telnet", b"*", b"30"],
            &[b"client-add", b"", b"n", b"ssh", b"*", b"many"],
            &[b"client-add", b"", b"n", b"ssh", b"*"],
            &[b"client-remove"],
            &[b"client-pass", b"\xff", b""],
            &[b"client-pass", b"workstation"],
            &[b"nothing"],
        ] {
            assert_eq!(Console::decode(fields), None, "{fields:?}");
        }
    }

    #[test]
    fn hexadecimal_reads_back() {
        assert_eq!(from_hex(b""), Some(vec![]));
        assert_eq!(from_hex(b"00ff7A"), Some(vec![0, 255, 0x7a]));
        assert_eq!(from_hex(b"0"), None);
        assert_eq!(from_hex(b"0g"), None);
        assert_eq!(from_hex(b"+1"), None);
    }

    #[test]
    fn debug_shows_no_secret() {
        let shown = format!(
            "{:?} {:?} {:?}",
            Console::Begin {
                from: "x".into(),
                name: "chase".into(),
                password: b"hunter2".to_vec()
            },
            Console::Unlock { session: "s".into(), proof: Proof::Code(b"654321".to_vec()) },
            Console::TokenStart { token: b"dkv_secret".to_vec() },
        );
        let clients = format!(
            "{:?} {:?} {:?} {:?}",
            Console::Client { token: b"dkc_token".to_vec(), from: "x".into() },
            Console::ClientStart { token: b"dkp_pass".to_vec() },
            Console::ClientRead {
                token: b"dkp_other".to_vec(),
                action: "logs.read-all".into(),
                arguments: br#"{"grep":"needle"}"#.to_vec()
            },
            Console::ClientAdd {
                proof: b"hunter3".to_vec(),
                name: "n".into(),
                way: Way::Ssh,
                scopes: vec!["*".into()],
                days: 1
            },
        );
        for secret in ["dkc_token", "dkp_pass", "dkp_other", "needle", "hunter3"] {
            assert!(!clients.contains(secret), "{clients}");
        }
        let given = format!("{:?}", give(podman(true), Proof::Password(b"hunter4".to_vec())));
        assert!(!given.contains("hunter4"), "{given}");
        for secret in ["hunter2", "654321", "dkv_secret"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}
