// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who a client is (ADR 1045), from the kernel's report of who connected,
//! made as it connected (ADR 1097), and what the system's services say of
//! the processes in it.
//!
//! **A process is trusted for who started it, never for the file it
//! runs.** Whoever makes a process keeps every right to it, also after it
//! ran another program: it can write that program's memory and choose its
//! arguments. So a client has a name that lasts only where no program of
//! the person's stands between it and the system: it is the first process
//! of an app that authd started, or the shell of a terminal that authd
//! started, in which the person typed the line. Every other client is one
//! process, whatever it runs, and is known by the app or the terminal it
//! came from, its owner.
//!
//! The report begins with the program `actions`, which is the only one the
//! service takes a connection from. Its parent is the client. No program
//! is passed over: `env` and `nice` become what they run, and a shell that
//! runs a script is what the client is. One stands between for a run that
//! reaches an app's data: `bundle` asks for it through `actions`, and is
//! the program the report is read from.
//!
//! A program in a box (ADR 1311) is known by the box: the person typed the
//! line `actions box`, whose process became the box's runner, and every
//! process that comes from it is in the box. That process is named here as
//! any other when it tells of the box, and only a line the person typed
//! makes one ([`Facts::boxes`]).
//!
//! [`name`] is a function of what it is given and nothing else, so each
//! way to be taken for someone else is a report in its tests. What it does
//! not know yet of a process it says ([`Unnamed::Ask`]), and is called
//! again with the answer.

use std::collections::BTreeMap;
use std::fmt;

use actions::boxes::Boxed;
use consent::{App, Client, Over};
use sysapi::lineage::{FileId, Lineage, LoginKind, Process};

use crate::who::{AppKey, Identity, Named, Owner};

#[cfg(test)]
mod tests;

/// The longest name of a plug-in, in characters. A longer one is cut,
/// since an app gives it.
const PLUGIN_NAME_MAX: usize = 64;

/// What the service knows when a client connects.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    /// The file in the sealed image of the command that the client ran:
    /// `actions`, or `bundle`.
    pub command: FileId,
    /// The file of `nukesh` in the sealed image.
    pub shell: FileId,
    /// The account the service answers for.
    pub account: u32,
    /// The account's name.
    pub account_name: &'a str,
    /// The login session its desktop serves, 0 when nobody could say.
    pub session: u64,
    /// The terminals the system started in that session, in the order it
    /// did.
    pub terminals: &'a [u64],
    /// The system's terminal, as cards name it.
    pub terminal: &'a App,
    /// What bundled(8) said of the processes asked about so far.
    pub runs: &'a BTreeMap<u64, Known>,
    /// Whether the connection said it is for a plug-in, and its name.
    pub plugin: Option<&'a str>,
    /// Whether nukesh and the terminal vouched that the person typed the
    /// line whose process is the first of the report
    /// ([`crate::typed`]).
    pub typed: bool,
    /// Whether the connection is for the person's own requests (`manage`).
    pub manage: bool,
    /// The file of Settings in the sealed image, and that of authd(8), where
    /// the image has them.
    pub settings: Option<FileId>,
    /// See [`Facts::settings`].
    pub authd: Option<FileId>,
    /// The boxes the person started, each by the process that runs it.
    pub boxes: &'a BTreeMap<u64, Boxed>,
}

/// What bundled said of a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    /// It is the first process of this app's sandbox.
    App(Run),
    /// It is no app that authd started.
    NoApp,
}

/// An app that runs, as bundled and its signed manifest say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The app.
    pub app: AppKey,
    /// Its name.
    pub name: String,
    /// Whether the system launched it, with the arguments its manifest
    /// gives and none of a program's.
    pub launched: bool,
    /// The programs of the version that runs which its manifest declares
    /// clients (`actions.client`).
    pub clients: Vec<FileId>,
}

/// Why a client has no name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unnamed {
    /// Not yet: bundled is to say first what it knows of this process.
    Ask(u64),
    /// Never: the client is refused.
    Refused(Refused),
}

/// Why a client is refused before it says anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It is another program than the command every client runs.
    NotCommand,
    /// It runs as another account.
    OtherAccount,
    /// Nothing the system started answers for it.
    NoOwner,
    /// It is in an app that bundled does not know, as it started after the
    /// app did.
    AppUnknown,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refused::NotCommand => "Connect through the command `actions mcp`.",
            Refused::OtherAccount => "This desktop is another account's.",
            Refused::NoOwner => {
                "actionsd cannot tell who this client is. Run it from an app or a terminal window, \
                 and outside tmux."
            }
            Refused::AppUnknown => "Start the app again.",
        })
    }
}

/// Names the client whose connection the kernel reported as `lineage`.
///
/// # Errors
///
/// [`Unnamed`]: what has to be asked first, or why it is refused.
pub fn name(lineage: &Lineage, facts: &Facts<'_>) -> Result<Named, Unnamed> {
    let refused = |why| Err(Unnamed::Refused(why));
    let Some((command, above)) = lineage.processes.split_first() else {
        return refused(Refused::NotCommand);
    };
    if command.file != Some(facts.command) {
        return refused(Refused::NotCommand);
    }
    let Some(client) = above.first() else { return refused(Refused::NoOwner) };
    if command.user != facts.account || client.user != facts.account {
        return refused(Refused::OtherAccount);
    }
    let is_remote =
        facts.session == 0 || client.login != facts.session || command.login != facts.session;
    match owner(above, facts)? {
        // What the system does for it is held to the app all the same.
        Some(Above::App { run, .. }) if is_remote => {
            Ok(Named { inside: Some(run.app.clone()), ..remote(client, facts) })
        }
        None if ends_in_a_runner(above, facts.account) => refused(Refused::AppUnknown),
        _ if is_remote => Ok(remote(client, facts)),
        Some(Above::App { run, first }) => Ok(in_app(command, client, run, first, facts)),
        Some(Above::Box { boxed }) => Ok(in_box(client, boxed)),
        Some(Above::Terminal { window }) => Ok(in_terminal(command, client, above, window, facts)),
        None => refused(Refused::NoOwner),
    }
}

/// Whether the connection that the kernel reported as `lineage` is of the
/// command `actions`, run by the Settings that `facts` name, in the session.
///
/// authd started that Settings itself, and it runs one program since: nothing
/// of the person's chose its arguments, its environment or its files, or can
/// write to its memory. So what it asks for its page is the person's to read.
pub fn is_settings(lineage: &Lineage, facts: &Facts<'_>) -> bool {
    let [command, settings, starter, ..] = &lineage.processes[..] else { return false };
    let theirs = |process: &Process| {
        process.user == facts.account
            && process.programs == 1
            && facts.session != 0
            && process.login == facts.session
    };
    let runs = |process: &Process, file: Option<FileId>| file.is_some() && file == process.file;
    theirs(command)
        && runs(command, Some(facts.command))
        && theirs(settings)
        && runs(settings, facts.settings)
        && starter.user == 0
        && runs(starter, facts.authd)
}

/// The nearest of a client and what is above it that the system started.
enum Above<'a> {
    /// An app, whose first process may be the client.
    App { run: &'a Run, first: bool },
    /// A box, whose runner the person started in a terminal.
    Box { boxed: &'a Boxed },
    /// A terminal, the one of this number in the session, from 1.
    Terminal { window: u32 },
}

fn owner<'a>(above: &[Process], facts: &Facts<'a>) -> Result<Option<Above<'a>>, Unnamed> {
    for (at, process) in above.iter().enumerate() {
        if let Some(boxed) = facts.boxes.get(&process.number) {
            return Ok(Some(Above::Box { boxed }));
        }
        if let Some(place) = facts.terminals.iter().position(|one| *one == process.number) {
            let window = u32::try_from(place + 1).unwrap_or(u32::MAX);
            return Ok(Some(Above::Terminal { window }));
        }
        match facts.runs.get(&process.number) {
            Some(Known::App(run)) => return Ok(Some(Above::App { run, first: at == 0 })),
            Some(Known::NoApp) => {}
            None => return Err(Unnamed::Ask(process.number)),
        }
    }
    Ok(None)
}

/// Whether the last process of the account's is an app's runner, which
/// authd starts. It chooses between two refusals, so the path a program
/// was run by, which the program that ran it chose, is good enough.
fn ends_in_a_runner(above: &[Process], account: u32) -> bool {
    let last = above.iter().take_while(|process| process.user == account).last();
    last.is_some_and(|runner| runner.path == "/system/commands/bundle")
}

/// A client in the sandbox of `run`'s app, which is its `first` process or
/// one that came from it.
fn in_app(command: &Process, client: &Process, run: &Run, first: bool, facts: &Facts<'_>) -> Named {
    let app = App { id: run.app.id.clone(), name: run.name.clone() };
    let owner = Owner::App(run.app.clone());
    let named = |identity, shown| Named {
        identity,
        owner,
        inside: None,
        local: true,
        shown,
        name: run.name.clone(),
    };
    let declared = run.launched && client.file.is_some_and(|file| run.clients.contains(&file));
    if !first || !declared {
        return Named {
            name: clients_of(&run.name),
            ..named(process(client), program(client, app, false))
        };
    }
    let Some(plugin) = facts.plugin else {
        return named(Identity::App(run.app.clone()), Client::App { app });
    };
    let plugin: String = plugin.chars().take(PLUGIN_NAME_MAX).collect();
    // The app starts one `actions` for each plug-in, and tells them apart
    // by nothing else that the kernel sees.
    let identity =
        Identity::Plugin { app: run.app.clone(), name: plugin.clone(), process: command.number };
    Named {
        name: format!("{plugin} in {}", run.name),
        ..named(identity, Client::Plugin { app, name: plugin })
    }
}

/// A client in the terminal that is the session's `window`th.
fn in_terminal(
    command: &Process,
    client: &Process,
    above: &[Process],
    window: u32,
    facts: &Facts<'_>,
) -> Named {
    let terminal = facts.terminal.clone();
    // The terminal chose what its shell runs, and the shell has run one
    // program since: nothing the person ran had a hand in it.
    let own_shell = client.file == Some(facts.shell)
        && client.programs == 1
        && above.get(1).is_some_and(|parent| facts.terminals.contains(&parent.number));
    // The window that shows the actions log runs `actions` itself, with no
    // shell and no line to vouch for, and so does a launcher that says so.
    // `person` lets it read the log alone, and a connection that speaks MCP
    // from there is no line of the person's.
    let own_command =
        facts.manage && facts.terminals.contains(&client.number) && command.programs == 1;
    if own_shell && facts.typed || own_command {
        return Named {
            identity: Identity::Typed { shell: client.number },
            owner: Owner::Terminal,
            inside: None,
            local: true,
            name: format!("What you type in {} window {window}", terminal.name),
            shown: Client::Typed { terminal, window },
        };
    }
    Named {
        identity: process(client),
        owner: Owner::Terminal,
        inside: None,
        local: true,
        name: clients_of(&terminal.name),
        shown: program(client, terminal, true),
    }
}

/// A client in the box `boxed`. What it is called begins with the program
/// the box was made for, or in a box with a shell with the file it runs,
/// and always says the box.
fn in_box(client: &Process, boxed: &Boxed) -> Named {
    let path = path_of(client);
    let program = if boxed.program.is_empty() {
        path.rsplit('/').next().unwrap_or_default().to_owned()
    } else {
        boxed.program_name().to_owned()
    };
    Named {
        identity: Identity::Boxed(boxed.clone()),
        owner: Owner::Terminal,
        inside: None,
        local: true,
        name: format!("{program} in the box {}", boxed.name),
        shown: Client::Boxed { program, name: boxed.name.clone(), path },
    }
}

/// A client outside the login session the desktop serves.
fn remote(client: &Process, facts: &Facts<'_>) -> Named {
    let over = match client.login_kind {
        Some(LoginKind::Ssh) => Over::Ssh,
        Some(LoginKind::Web) => Over::Web,
        Some(LoginKind::Console) => Over::Console,
        Some(LoginKind::Job) => Over::Job,
        _ => Over::Other,
    };
    let user = facts.account_name.to_owned();
    let how = match over {
        Over::Ssh => "over SSH",
        Over::Web => "in the web console",
        Over::Console => "at a console",
        Over::Job => "in a job",
        Over::Other => "outside this desktop",
    };
    Named {
        identity: process(client),
        owner: Owner::Remote,
        inside: None,
        local: false,
        name: format!("A client {how}"),
        shown: Client::Remote {
            user,
            over,
            from: String::new(),
            path: path_of(client),
            command: String::new(),
        },
    }
}

fn process(client: &Process) -> Identity {
    Identity::Process { process: client.number }
}

fn program(client: &Process, owner: App, terminal: bool) -> Client {
    Client::Program { owner, terminal, path: path_of(client), command: String::new() }
}

/// What other cards call a client that is one process of `owner`'s.
fn clients_of(owner: &str) -> String {
    format!("{owner}'s client")
}

fn path_of(client: &Process) -> String {
    client.path.to_string_lossy().into_owned()
}
