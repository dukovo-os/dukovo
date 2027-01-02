// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program in the places of actionsd(8) and of its command `actions`,
//! and as an app beside them: the guest's side of the boot test
//! `consent-cards` (ADRs 1048, 1097 and 1098).
//!
//! The test's machine has links of both names to this program, so the
//! window server of a screen session starts it as it starts actionsd,
//! with what the system gives that service, once a client connects
//! ([`serve`]). The clients are what the host types in the session's
//! terminal: `actions call ASK` hands the service one ask, and prints
//! what it answered ([`call`]). Nukesh tells the service of a line the
//! person typed, as it tells actionsd.
//!
//! | Ask | What the service does |
//! |---|---|
//! | `who` | nothing more than say who asks, as it does for each |
//! | `card` | has a card shown that asks for the person's apps, until it is answered |
//! | `start ID` | has the app started |
//! | `app PROCESS` | asks bundled which app the process is |
//! | `end` | ends, so that the window server starts it again for the next client |
//!
//! `actions poses` asks the service nothing: it tries what would have a
//! program of the person's pass for an app to the desktop ([`poses`]).
//!
//! `notes` is an app's program, in its sandbox: it proposes a shortcut
//! ([`app`]).
//!
//! All of them say in the system's log what the system told them, where
//! the host reads it. A sandbox has no way to the log, so the app says it
//! in a file of its own data, and `relays NAME FILE`, which runs as root,
//! passes that on ([`relays`]).

use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::fd::RawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

use ::consent::{App, Asks, Card, Client as Asker, Rule};
use sysapi::dir::Dir;
use sysapi::fd::handed_down;
use sysapi::lineage::{self, FileId, Lineage, Process};
use window_protocols::client::{CardTold, Consent, ConsentTold as Told, ShortcutTold};
use window_protocols::consent::How;
use window_test::{Client, Outcome};

use crate::{PATIENCE, STEP_PATIENCE, TURN, ensure, say_in, say_in_log, write};

/// The threads' names, with which the log starts their lines.
const SERVICE: &str = "actionsd";
const POSER: &str = "poser";

/// The programs whose files the service knows its clients' by.
const ACTIONS: &str = "/system/commands/actions";
const SHELL: &str = "/system/commands/nukesh";

/// The socket the clients connect to, beside the window server's.
const SOCKET: &str = "actions-0";

/// Where authd answers, and how a runner asks it for the desktop.
const AUTHD: &str = "/system/live/authd/socket";
const DESKTOP_PLEASE: &[u8] = b"app-desktop\0";

/// The file among the app's own data that has what it says.
const SAID: &str = "said";

/// The file in the service's folder that has a line for each start.
const STARTS: &str = "starts";

/// The one client the service has, by the number the window server knows
/// it by.
const CLIENT: u32 = 1;

/// The numbers in `argument`, if it is what the window server starts the
/// service with: those of its four descriptors.
pub fn handed(argument: &str) -> Option<[RawFd; 4]> {
    let numbers: Option<Vec<RawFd>> =
        argument.split(',').map(|number| number.parse().ok()).collect();
    numbers?.try_into().ok()
}

/// An error of `what`, in words.
fn failed(what: &str) -> impl Fn(std::io::Error) -> String {
    move |err| format!("{what}: {err}")
}

/// The service, until its desktop ends or a client ends it.
pub fn serve(handed: [RawFd; 4]) -> Outcome {
    say_in_log(SERVICE)?;
    let take =
        |number| handed_down(number).map_err(|err| format!("its descriptor {number}: {err}"));
    let [clients, store, bundled, desktop] = handed;
    let listener = UnixListener::from(take(clients)?);
    // authd made the socket, and pays for the lineages until this asks.
    lineage::keep(&listener).map_err(failed("its clients' lineages"))?;
    let starts = started(&Dir::from(take(store)?))?;
    let bundled = BufReader::new(UnixStream::from(take(bundled)?));
    let mut desktop = Client::on(UnixStream::from(take(desktop)?))?;
    let consent = desktop.asks_the_person()?;
    let mut service = Service {
        desktop,
        consent,
        bundled,
        login: 0,
        terminals: Vec::new(),
        typed: None,
        serial: 0,
    };
    let serial = service.serial();
    service.consent.ask_rule(serial, "").map_err(|err| err.to_string())?;
    let rule = service.told(|told| match told {
        Told::Rule { rule, .. } => Some(*rule),
        _ => None,
    })?;
    write(&format!(
        "start {starts}: session {}, terminals {:?}, AI clients {rule:?}",
        service.login, service.terminals
    ));
    loop {
        let waits = sysapi::poll::wait_readable(&listener, TURN);
        // The desktop's end is the service's.
        if service.desktop.listen(Duration::ZERO).is_err() {
            return Ok(());
        }
        if waits.map_err(failed("its clients' socket"))? {
            let (stream, _) = listener.accept().map_err(failed("a client"))?;
            if !service.answer(&stream)? {
                return Ok(());
            }
        }
    }
}

/// Notes a start in the service's folder, which is its person's alone, and
/// says how many there were.
fn started(folder: &Dir) -> Outcome<usize> {
    let its = folder.stat().map_err(failed("its folder"))?;
    let (owner, mode) = (its.st_uid, its.st_mode & 0o7777);
    let own = sysapi::process::uid();
    ensure(owner == own && mode == 0o700, || {
        format!("its folder is {owner}'s, with the mode {mode:o}, and the service is {own}'s")
    })?;
    let mut noted = String::new();
    let mut file = match folder.open_writable(STARTS) {
        Ok(file) => {
            let mut file = File::from(file);
            file.read_to_string(&mut noted).map_err(failed("its starts"))?;
            file
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            File::from(folder.create_new(STARTS, 0o600).map_err(failed("a file in its folder"))?)
        }
        Err(err) => return Err(format!("its starts: {err}")),
    };
    // What was read is before where it writes.
    file.write_all(b"started\n").map_err(failed("its starts"))?;
    let owner = file.metadata().map_err(failed("its starts"))?.uid();
    ensure(owner == own, || format!("a file it made is {owner}'s, and the service is {own}'s"))?;
    Ok(noted.lines().count() + 1)
}

/// The service as it runs.
struct Service {
    desktop: Client,
    consent: Consent,
    bundled: BufReader<UnixStream>,
    /// The login session its desktop serves.
    login: u64,
    /// The terminals the system started there.
    terminals: Vec<u64>,
    /// The process that nukesh said the person typed, if the window server
    /// says they pressed Enter for it.
    typed: Option<u64>,
    /// The last serial it asked the window server with.
    serial: u32,
}

impl Service {
    fn serial(&mut self) -> u32 {
        self.serial += 1;
        self.serial
    }

    /// Takes in what the window server says until `of` finds what it waits
    /// for in it.
    fn told<T>(&mut self, of: impl Fn(&Told) -> Option<T>) -> Outcome<T> {
        let until = Instant::now() + PATIENCE;
        loop {
            self.desktop.listen(TURN)?;
            let mut found = None;
            for told in self.consent.told() {
                match told {
                    Told::Session(login) => self.login = login,
                    Told::Terminal(process) => self.terminals.push(process),
                    told => found = found.or_else(|| of(&told)),
                }
            }
            if let Some(found) = found {
                return Ok(found);
            }
            ensure(Instant::now() < until, || "the window server does not answer".to_owned())?;
        }
    }

    /// Answers the client on `stream`. Returns whether the service goes on.
    fn answer(&mut self, mut stream: &UnixStream) -> Outcome<bool> {
        let lineage = lineage::of(stream).map_err(failed("a client's lineage"))?;
        let mut said = String::new();
        BufReader::new(stream).read_line(&mut said).map_err(failed("a client's line"))?;
        let words: Vec<&str> = said.split_whitespace().collect();
        let answer = match words[..] {
            ["typed", process] => {
                let process = process.parse().map_err(|_| format!("a shell said {said:?}"))?;
                self.hears_of_typed(process, &lineage)?
            }
            ["call", ref asks @ ..] => {
                self.names(&lineage)?;
                match *asks {
                    ["who"] => "said".to_owned(),
                    ["card"] => self.card(&lineage)?,
                    ["start", id] => self.start(id)?,
                    ["app", process] => self.app_of(process)?,
                    ["end"] => return Ok(false),
                    _ => return Err(format!("a client asked for {asks:?}")),
                }
            }
            _ => return Err(format!("a client said {said:?}")),
        };
        // A client that ended meanwhile hears no answer.
        let _ = stream.write_all(format!("{answer}\n").as_bytes());
        Ok(true)
    }

    /// The shell of `lineage` says that the person typed the line whose
    /// child is `process`. It is taken from a nukesh that a terminal the
    /// system started made, and only for an Enter that the person pressed
    /// there.
    fn hears_of_typed(&mut self, process: u64, lineage: &Lineage) -> Outcome<String> {
        let [shell, terminal, ..] = &lineage.processes[..] else {
            return Err(format!("a shell with no parent spoke of a typed line: {lineage:?}"));
        };
        let serial = self.serial();
        let pseudo_terminal = shell.terminal.unwrap_or_default();
        let asked = self.consent.typed(serial, terminal.number, pseudo_terminal);
        asked.map_err(|err| err.to_string())?;
        // Before the answer the window server told of each new terminal.
        let entered = self.told(|told| match told {
            Told::WasTyped { typed, .. } => Some(*typed),
            _ => None,
        })?;
        let vouches =
            is(shell, SHELL)? && shell.programs == 1 && self.terminals.contains(&terminal.number);
        write(&format!("a typed line: a shell that may say so {vouches}, Enter {entered}"));
        self.typed = (vouches && entered).then_some(process);
        Ok("heard".to_owned())
    }

    /// Says who the client is that `lineage` is of.
    fn names(&mut self, lineage: &Lineage) -> Outcome {
        let Some(command) = lineage.processes.first() else {
            return Err("a client with no lineage".to_owned());
        };
        ensure(is(command, ACTIONS)?, || format!("a client is no `actions`: {command:?}"))?;
        let typed = self.typed.take() == Some(command.number);
        let who = if typed { "the person" } else { "a program" };
        let place = if command.login == self.login { "here" } else { "elsewhere" };
        let mut above = Vec::new();
        for process in lineage.processes.iter().skip(1).take(2) {
            above.push(Path::new(&process.path).file_name().unwrap_or_default().to_string_lossy());
        }
        write(&format!("{who} asks {place}, by {}", above.join(" of ")));
        Ok(())
    }

    /// Has a card shown that asks for the person's apps, and waits for its
    /// answer.
    fn card(&mut self, lineage: &Lineage) -> Outcome<String> {
        let asks = card(lineage).write().map_err(|fault| format!("the card: {fault:?}"))?;
        let shown = self.consent.card(CLIENT, false, &asks).map_err(failed("the card"))?;
        self.consent
            .client(CLIENT, "Test client", "Waits for an answer")
            .map_err(|err| err.to_string())?;
        let until = Instant::now() + STEP_PATIENCE;
        let answer = loop {
            self.desktop.listen(TURN)?;
            let mut answered = None;
            for told in shown.told() {
                match told {
                    CardTold::Shown => write("its card shows"),
                    CardTold::MayAct(serial) => write(&format!("it may act with {serial}")),
                    CardTold::Answered { answer, .. } => answered = Some(answer),
                }
            }
            if let Some(answer) = answered {
                break answer;
            }
            ensure(Instant::now() < until, || "nobody answered the card".to_owned())?;
        };
        self.consent.client_gone(CLIENT).map_err(|err| err.to_string())?;
        write(&format!("its card was answered: {answer:?}"));
        Ok(format!("{answer:?}"))
    }

    /// Has the app `id` started.
    fn start(&mut self, id: &str) -> Outcome<String> {
        let serial = self.serial();
        self.consent.start(serial, id, How::Quiet).map_err(|err| err.to_string())?;
        let (process, why) = self.told(|told| match told {
            Told::Started { process, why, .. } => Some((*process, why.clone())),
            _ => None,
        })?;
        let said = if process == 0 { why } else { "started".to_owned() };
        write(&format!("the app {id}: {said}"));
        Ok(said)
    }

    /// What bundled says of the process `process`, but for the key its app
    /// is signed with.
    fn app_of(&mut self, process: &str) -> Outcome<String> {
        let asked = self.bundled.get_mut().write_all(format!("run-of\t{process}\n").as_bytes());
        asked.map_err(failed("bundled"))?;
        let mut answer = String::new();
        self.bundled.read_line(&mut answer).map_err(failed("bundled"))?;
        let said = match answer.trim_end().split('\t').collect::<Vec<_>>()[..] {
            ["run", id, _, how, version] => format!("{id} {version}, {how}"),
            _ => answer.trim_end().to_owned(),
        };
        write(&format!("process {process}: {said}"));
        Ok(said)
    }
}

/// Whether `process` ran the program whose file is at `path`, whatever the
/// path it was run by.
fn is(process: &Process, path: &str) -> Outcome<bool> {
    let file = std::fs::metadata(path).map_err(failed(path))?;
    Ok(process.file == Some(FileId::of(&file)))
}

/// The card that asks for the person's apps, for the client of `lineage`.
fn card(lineage: &Lineage) -> Card {
    let owner = App { id: "org.dukovo.terminal".to_owned(), name: "Terminal".to_owned() };
    let path = lineage.processes.get(1).map(|client| client.path.to_string_lossy().into_owned());
    let client = Asker::Program {
        owner,
        terminal: true,
        path: path.unwrap_or_else(|| "/".to_owned()),
        command: String::new(),
    };
    Card { client, name: "Terminal's client".to_owned(), asks: Asks::Use { rule: Rule::Allowed } }
}

/// `actions call ASK`, which says what the service answered.
pub fn call(asks: &[&str]) -> Outcome {
    let desktop = std::env::var_os("WAYLAND_DISPLAY").ok_or("WAYLAND_DISPLAY is not set")?;
    let socket = Path::new(&desktop).with_file_name(SOCKET);
    let mut stream = UnixStream::connect(&socket).map_err(failed("the service's socket"))?;
    let asked = stream.write_all(format!("call {}\n", asks.join(" ")).as_bytes());
    asked.map_err(failed("the service"))?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).map_err(failed("the service"))?;
    print!("{answer}");
    Ok(())
}

/// `actions poses`: says how the system refuses to have this program, which
/// the person runs with their own access, bring a window as an app's: the
/// window server's socket for the runners of apps, and authd, which connects
/// there for each runner it started.
pub fn poses() -> Outcome {
    say_in_log(POSER)?;
    let desktop = std::env::var("WAYLAND_DISPLAY").map_err(|err| err.to_string())?;
    let runners = desktop + display::apps::SUFFIX;
    let refused = match UnixStream::connect(&runners) {
        Ok(_) => return Err(format!("{runners} takes any program")),
        Err(err) => err.kind(),
    };
    let mut authd = UnixStream::connect(AUTHD).map_err(failed("authd"))?;
    authd.write_all(DESKTOP_PLEASE).map_err(failed("authd"))?;
    authd.shutdown(std::net::Shutdown::Write).map_err(failed("authd"))?;
    let mut answer = String::new();
    BufReader::new(authd).read_line(&mut answer).map_err(failed("authd"))?;
    write(&format!("the desktop: {refused}; authd: {}", answer.trim_end()));
    Ok(())
}

/// Has an app say its lines in a file of its own data from now on, which
/// [`relays`] passes on.
pub fn say_in_own_data() -> Outcome {
    let its_data = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let said = Path::new(&its_data).join(SAID);
    let said = File::options().append(true).create(true).open(&said).map_err(failed(SAID))?;
    say_in(said)
}

/// The app `notes`: it proposes a shortcut and says what it is told of it.
/// One that `only_proposes` ends once the person answered. One that runs
/// on ends when the key is pressed a second time, or with the desktop.
pub fn app(only_proposes: bool) -> Outcome {
    say_in_own_data()?;
    write(&format!("runs as process {}", std::process::id()));
    let mut client = Client::of_environment()?;
    let shortcuts = client.proposes_shortcuts()?;
    let proposed = shortcuts.propose("note", "Take a note", "Ctrl+Alt+N");
    proposed.map_err(|err| err.to_string())?;
    // The window server has it once it answers what came after.
    client.caught_up()?;
    write("has proposed its key");
    let mut presses = 0;
    while client.listen(TURN).is_ok() {
        for told in shortcuts.told() {
            match told {
                ShortcutTold::Accepted { key, .. } => {
                    write(&format!("has the key {key}"));
                    if only_proposes {
                        return Ok(());
                    }
                }
                ShortcutTold::Pressed(command) => {
                    presses += 1;
                    write(&format!("is told of {command}, {presses}"));
                    if presses == 2 {
                        return Ok(());
                    }
                }
                ShortcutTold::Released(_) => {}
                told => return Err(format!("its shortcut: {told:?}")),
            }
        }
    }
    Ok(())
}

/// Says in the log, as the app `name` does it, each line the app adds to
/// `file`, from its first on. It waits for the app to make the file, and
/// never ends by itself.
pub fn relays(name: &str, file: &Path) -> Outcome {
    say_in_log(name)?;
    let mut said = loop {
        match File::open(file) {
            Ok(file) => break BufReader::new(file),
            Err(err) if err.kind() == ErrorKind::NotFound => std::thread::sleep(TURN),
            Err(err) => return Err(format!("what the app says: {err}")),
        }
    };
    let mut line = String::new();
    loop {
        said.read_line(&mut line).map_err(failed("what the app says"))?;
        // The rest of a line may be yet to come.
        if let Some(whole) = line.strip_suffix('\n') {
            write(whole);
            line.clear();
        } else {
            std::thread::sleep(TURN);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::DirBuilderExt;

    use super::*;

    #[test]
    fn the_service_is_started_with_four_numbers_and_nothing_else() {
        assert_eq!(handed("5,6,7,12"), Some([5, 6, 7, 12]));
        for other in ["", "5", "5,6,7", "5,6,7,8,9", "5,6,7,x", "steps"] {
            assert_eq!(handed(other), None, "{other:?}");
        }
    }

    #[test]
    fn each_start_is_noted_in_the_folder_it_is_handed() {
        let path = std::env::temp_dir().join(format!("window-test-starts-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        for starts in 1..=3 {
            let folder = Dir::from(OwnedFd::from(File::open(&path).unwrap()));
            assert_eq!(started(&folder), Ok(starts));
        }
        std::fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn its_card_is_one_the_window_server_reads() {
        let process = |path: &str| Process {
            number: 7,
            user: 1000,
            login: 5,
            login_kind: None,
            terminal: Some(3),
            foreground: true,
            file: None,
            programs: 1,
            path: path.into(),
            path_cut: false,
        };
        let processes = vec![process(ACTIONS), process(SHELL)];
        let card = card(&Lineage { processes, cut: false });
        assert_eq!(Card::read(&card.write().unwrap()), Ok(card));
    }
}
