// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sessiond's sockets (section 7.7 of the design).
//!
//! - `/system/live/sessiond/socket` takes one request a connection, a
//!   line, from anyone; who asks is what the kernel says of the other
//!   end (`socket_peer`): its account and login session, which decide
//!   what it may ask. The answer is one line, `ok ...` or `no WORDS`, as
//!   authd's are.
//! - `/system/live/sessiond/screens` takes the window server of a
//!   screen session that was open before sessiond started again: it
//!   says `up` with its display holder, and the connection becomes the
//!   session's link once sessiond has checked that it is the session's
//!   own window server (`main.rs`).
//!
//! Neither waits for a client: a client that says nothing within
//! [`REQUEST_TIME`] is let go, and the clients in all, of one process and
//! of one account are few. Some places are the system's and the session in
//! front's alone, whose desktop asks for the volume or to lock the screen
//! whatever others do, the person's own programs outside it included.

use std::io::{ErrorKind, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};

use ::display::screen_link::{Step, is_id};
use accounts::request::Answer;
use radix_abi::file;
use radix_abi::process::LoginKind;
use session_screens::view::PowerItem;
use supplies::mode::{Asker, Mode};
use sysapi::{kernel, net};

use crate::sessions::Number;

/// The request socket.
pub const SOCKET: &str = "/system/live/sessiond/socket";

/// The socket a window server connects to after sessiond started again.
pub const SCREENS: &str = "/system/live/sessiond/screens";

/// How long a client has to say its request, in nanoseconds.
pub const REQUEST_TIME: u64 = 5_000_000_000;

/// The most clients at once, and of one process.
const CLIENTS_MOST: usize = 32;
const OF_ONE_MOST: usize = 4;

/// The places among them that root alone takes, those that it and the
/// session in front do, and the most that one account has of the others.
const FOR_ROOT: usize = 4;
const FOR_FRONT: usize = 8;
const OF_ACCOUNT_MOST: usize = 12;

/// The longest request, with its newline.
const LINE_MAX: usize = 256;

/// Who is at the other end of a connection, as the kernel said when it
/// connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    /// Its process.
    pub process: u64,
    /// The user it acts for.
    pub user: u32,
    /// Its login session, 0 for none.
    pub login: u64,
    /// That session's kind, if the kernel named one sessiond knows.
    pub kind: Option<LoginKind>,
}

impl Peer {
    /// The other end of `stream`; nobody if the kernel does not say.
    pub fn of(stream: &UnixStream) -> Peer {
        match file::socket_peer(&kernel::SYS, kernel::slot_of(stream)) {
            Ok(peer) => Peer {
                process: peer.process,
                user: peer.user,
                login: peer.login,
                kind: u8::try_from(peer.login_kind).ok().and_then(LoginKind::from_raw),
            },
            Err(_) => Peer { process: 0, user: u32::MAX, login: 0, kind: None },
        }
    }

    /// Whether it acts for root.
    pub fn is_root(self) -> bool {
        self.user == 0
    }

    /// The screen session it runs in, if it does.
    pub fn screen(self) -> Option<Number> {
        (self.kind == Some(LoginKind::Screen) && self.login != 0).then_some(self.login)
    }
}

/// A request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// The asker's own screen session's state.
    State,
    /// Lock the asker's screen session.
    Lock,
    /// Switch to another person from the asker's screen session.
    Switch,
    /// Sign the asker's screen session out.
    SignOut,
    /// Put the machine to sleep (the person in front).
    Sleep,
    /// Shut the machine down, or start it again, once the asker's screen
    /// session signed out (the person in front): `shut-down`, `restart`.
    Power(PowerItem),
    /// Every screen session (root).
    List,
    /// End a screen session (root).
    End(Number),
    /// Show the graphical sign-in, with the asker's tile chosen (`desktop`
    /// at a text console).
    Show,
    /// Open `name`'s screen session with no password, its first program
    /// `command`, or the account's own when it is empty (root): `start
    /// NAME`, each word of the command after a tab.
    Start {
        /// The account's name.
        name: String,
        /// The words of the command.
        command: Vec<String>,
    },
    /// Keep the connection and say each change of the sessions on it
    /// (root).
    Follow,
    /// The app of a bundle is updated to `version`: each session's window
    /// server says so to the person (root, bundled(8)).
    Updated {
        /// The bundle's ID.
        app: String,
        /// Its new version.
        version: String,
    },
    /// Read the brightness of the panel's backlight, or change it (the
    /// person in front, root): `brightness`, `brightness up`, `brightness
    /// down`, `brightness 60`.
    Brightness(Option<Brighten>),
    /// Whether the screen reader is on, or turn it on or off (the person in
    /// front, root): `reader`, `reader on`, `reader off`.
    Reader(Option<bool>),
    /// Read the volume, or change it by the line of audiod's socket (the
    /// person in front, root): `volume`, `volume 40%`, `volume up`,
    /// `volume down`, `volume mute`, `volume unmute`, `volume output
    /// NAME`.
    Volume(Option<String>),
    /// Read the power mode (anyone in a screen session), or set it (the
    /// person in front): `power-mode`, `power-mode saver`, and `power-mode
    /// saver by KEY NAME` for an AI client.
    PowerMode(Option<(Mode, Option<Asker>)>),
    /// Make a volume safe to pull out (the person in front): `eject
    /// NAME`.
    Eject(String),
    /// session.toml was changed: what it says of idle, sleep and shutting
    /// down counts from now on (root, `session settings`).
    Settings,
}

/// How a `brightness` request changes the brightness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brighten {
    /// A step of the keys', up or down.
    Step(Step),
    /// To this percent, 0 to 100.
    To(u8),
}

impl Request {
    /// The request of `line`.
    ///
    /// # Errors
    ///
    /// Why it is not one, in words.
    pub fn parse(line: &str) -> Result<Request, String> {
        let request = match line.split_once(' ').unwrap_or((line, "")) {
            ("state", "") => Request::State,
            ("lock", "") => Request::Lock,
            ("switch", "") => Request::Switch,
            ("sign-out", "") => Request::SignOut,
            ("sleep", "") => Request::Sleep,
            ("shut-down", "") => Request::Power(PowerItem::ShutDown),
            ("restart", "") => Request::Power(PowerItem::Restart),
            ("list", "") => Request::List,
            ("show", "") => Request::Show,
            ("follow", "") => Request::Follow,
            ("settings", "") => Request::Settings,
            ("start", rest) if !rest.is_empty() => {
                let mut words = rest.split('\t');
                let name = words.next().unwrap_or_default();
                if accounts::check_name(name).is_err() {
                    return Err("start needs an account's name".to_owned());
                }
                let command: Vec<String> = words.map(str::to_owned).collect();
                if command.iter().any(|word| word.is_empty() || word.contains(char::is_control)) {
                    return Err(
                        "a word of the command is empty or holds a control character".into()
                    );
                }
                Request::Start { name: name.to_owned(), command }
            }
            ("updated", rest) => match rest.split(' ').collect::<Vec<_>>()[..] {
                [app, version] if is_id(app) && is_id(version) => {
                    Request::Updated { app: app.to_owned(), version: version.to_owned() }
                }
                _ => return Err("updated needs a bundle's ID and its version".to_owned()),
            },
            ("volume", "") => Request::Volume(None),
            ("volume", rest) => Request::Volume(Some(sound_line(rest)?)),
            ("power-mode", "") => Request::PowerMode(None),
            ("power-mode", rest) => {
                let (name, client) = match rest.split_once(" by ") {
                    Some((name, client)) => {
                        let client = Asker::of(client).ok_or("a client is a key and a name")?;
                        (name, Some(client))
                    }
                    None => (rest, None),
                };
                Request::PowerMode(Some((Mode::of(name).ok_or("no such power mode")?, client)))
            }
            ("eject", name) if !name.is_empty() && !name.contains(['/', '\0']) => {
                Request::Eject(name.to_owned())
            }
            ("brightness", "") => Request::Brightness(None),
            ("brightness", "up") => Request::Brightness(Some(Brighten::Step(Step::Up))),
            ("brightness", "down") => Request::Brightness(Some(Brighten::Step(Step::Down))),
            ("brightness", percent)
                if (1..=3).contains(&percent.len())
                    && percent.bytes().all(|b| b.is_ascii_digit()) =>
            {
                match percent.parse() {
                    Ok(percent) if percent <= 100 => {
                        Request::Brightness(Some(Brighten::To(percent)))
                    }
                    _ => return Err("brightness takes a percent from 0 to 100".to_owned()),
                }
            }
            ("reader", "") => Request::Reader(None),
            ("reader", "on") => Request::Reader(Some(true)),
            ("reader", "off") => Request::Reader(Some(false)),
            ("end", number) if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => {
                Request::End(number.parse().map_err(|_| "no such session".to_owned())?)
            }
            _ => {
                let shown: String = line.chars().take(32).filter(|c| !c.is_control()).collect();
                return Err(format!("`{shown}` is not a request of sessiond's"));
            }
        };
        Ok(request)
    }
}

/// The line of audiod's socket for `volume REST`.
fn sound_line(rest: &str) -> Result<String, String> {
    let percent = |digits: &str| {
        digits.bytes().all(|b| b.is_ascii_digit())
            && digits.parse::<u8>().is_ok_and(|percent| percent <= 100)
    };
    match rest.split_once(' ') {
        None if matches!(rest, "mute" | "unmute") => Ok(rest.to_owned()),
        None if matches!(rest, "up" | "down") || rest.strip_suffix('%').is_some_and(percent) => {
            Ok(format!("volume {rest}"))
        }
        Some(("output", name)) if !name.is_empty() && !name.contains(char::is_control) => {
            Ok(rest.to_owned())
        }
        _ => Err("volume takes 0% to 100%, up, down, mute, unmute or output NAME".to_owned()),
    }
}

/// A connection that has not said all it has to.
#[derive(Debug)]
struct Client {
    id: u64,
    stream: UnixStream,
    peer: Peer,
    line: Vec<u8>,
    until: u64,
    /// The descriptors that came with what it said: a window server's
    /// holder.
    fds: Vec<OwnedFd>,
    /// Whether its request was heard and it waits for the answer.
    heard: bool,
}

/// A request heard.
#[derive(Debug)]
pub struct Heard {
    /// The connection, to answer.
    pub id: u64,
    /// Who asked.
    pub peer: Peer,
    /// The request, or why it is not one.
    pub request: Result<Request, String>,
}

/// A window server that came to the screens socket and said `up`.
#[derive(Debug)]
pub struct Arrived {
    /// Who it is.
    pub peer: Peer,
    /// The connection, which becomes the link.
    pub stream: UnixStream,
    /// Its display holder.
    pub holder: OwnedFd,
}

/// A listening socket and its clients.
#[derive(Debug)]
pub struct Listening {
    listener: UnixListener,
    clients: Vec<Client>,
    next: u64,
    /// Whether a client's line is read a byte at a time, so that
    /// nothing after it is taken from the connection: a window server's
    /// connection to the screens socket becomes its link, and its next
    /// lines are the link's.
    by_byte: bool,
}

impl Listening {
    /// Listens at `path`, for anyone to connect; reads each client's
    /// line a byte at a time when `by_byte`.
    ///
    /// # Errors
    ///
    /// What binding the socket fails with.
    pub fn bind(path: &str, by_byte: bool) -> std::io::Result<Listening> {
        use std::os::unix::fs::PermissionsExt;
        // A socket left by a sessiond that ended; none is there at the
        // first start.
        let _ = std::fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
        listener.set_nonblocking(true)?;
        Ok(Listening { listener, clients: Vec::new(), next: 1, by_byte })
    }

    /// The socket and the clients, to wait on.
    pub fn waited_on(&self) -> Vec<BorrowedFd<'_>> {
        let clients = self.clients.iter().filter(|c| !c.heard).map(|c| c.stream.as_fd());
        std::iter::once(self.listener.as_fd()).chain(clients).collect()
    }

    /// When the first client's time is up.
    pub fn due(&self) -> Option<u64> {
        self.clients.iter().filter(|c| !c.heard).map(|c| c.until).min()
    }

    /// Takes the connections that came, and the lines that came whole,
    /// by `now`, while the session `front` is in front; lets go of clients
    /// whose time is up.
    fn take(&mut self, front: Option<Number>, now: u64) -> Vec<usize> {
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    let peer = Peer::of(&stream);
                    let there: Vec<Peer> = self.clients.iter().map(|c| c.peer).collect();
                    if !has_place(&there, peer, front) {
                        // Said if it takes it; the connection closes either way.
                        let _ = (&stream).write_all(b"no sessiond has too many clients\n");
                        continue;
                    }
                    if stream.set_nonblocking(true).is_err() {
                        continue;
                    }
                    let id = self.next;
                    self.next += 1;
                    self.clients.push(Client {
                        id,
                        stream,
                        peer,
                        line: Vec::new(),
                        until: now.saturating_add(REQUEST_TIME),
                        fds: Vec::new(),
                        heard: false,
                    });
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let mut whole = Vec::new();
        let mut at = 0;
        // A window server's holder comes with its line; a request comes
        // with no descriptor, and any sent with one is closed.
        let (size, keep) = if self.by_byte { (1, 1) } else { (LINE_MAX, 0) };
        while at < self.clients.len() {
            let client = &mut self.clients[at];
            if client.heard {
                at += 1;
                continue;
            }
            match read_line(client, size, keep) {
                Some(true) => {
                    whole.push(at);
                    at += 1;
                }
                Some(false) if client.until > now => at += 1,
                // Gone, too long, or out of time.
                _ => {
                    self.clients.remove(at);
                }
            }
        }
        whole
    }

    /// The requests heard by `now`, while the session `front` is in front.
    pub fn requests(&mut self, front: Option<Number>, now: u64) -> Vec<Heard> {
        let whole = self.take(front, now);
        let mut heard = Vec::new();
        for at in whole {
            let client = &mut self.clients[at];
            client.heard = true;
            let line = String::from_utf8_lossy(&client.line).trim_end_matches('\n').to_owned();
            heard.push(Heard { id: client.id, peer: client.peer, request: Request::parse(&line) });
        }
        heard
    }

    /// Answers the request of connection `id`, and lets it go.
    pub fn answer(&mut self, id: u64, answer: &Answer) {
        if let Some(at) = self.clients.iter().position(|c| c.id == id) {
            let client = self.clients.remove(at);
            // A client that does not take one line at once has gone.
            let _ = (&client.stream).write_all(answer.encode().as_bytes());
        }
    }

    /// The connection of the request `id`, which keeps it: a follower's.
    pub fn take_stream(&mut self, id: u64) -> Option<UnixStream> {
        let at = self.clients.iter().position(|c| c.id == id)?;
        Some(self.clients.remove(at).stream)
    }

    /// The window servers that said `up` with their holder by `now`, while
    /// the session `front` is in front.
    pub fn arrivals(&mut self, front: Option<Number>, now: u64) -> Vec<Arrived> {
        let whole = self.take(front, now);
        let mut arrived = Vec::new();
        for at in whole.into_iter().rev() {
            let client = self.clients.remove(at);
            let line = client.line.strip_suffix(b"\n").unwrap_or(&client.line);
            let mut fds = client.fds.into_iter();
            match (line, fds.next(), fds.next()) {
                (b"up", Some(holder), None) => {
                    arrived.push(Arrived { peer: client.peer, stream: client.stream, holder });
                }
                _ => eprintln!(
                    "sessiond: process {} came to the screens socket without `up` and one holder",
                    client.peer.process
                ),
            }
        }
        arrived
    }
}

/// Whether `peer` has a place beside the clients that are `there`, while the
/// session `front` is in front. With none in front, as while each session's
/// window server comes back to a sessiond that started again, every session on
/// the screens counts as it.
fn has_place(there: &[Peer], peer: Peer, front: Option<Number>) -> bool {
    let count = |same: fn(&Peer, &Peer) -> bool| there.iter().filter(|c| same(c, &peer)).count();
    if count(|one, other| one.process == other.process) >= OF_ONE_MOST {
        return false;
    }
    if peer.is_root() {
        return there.len() < CLIENTS_MOST;
    }
    let for_all = CLIENTS_MOST - FOR_ROOT;
    if peer.screen().is_some_and(|screen| front.is_none_or(|front| front == screen)) {
        return there.len() < for_all;
    }
    let of_account = count(|one, other| one.user == other.user);
    there.len() < for_all - FOR_FRONT && of_account < OF_ACCOUNT_MOST
}

/// Reads what `client` wrote, at most `size` bytes a read, keeping at
/// most `keep` descriptors that come with it. Some(true) once its line
/// came whole, Some(false) while it has not, None if it went or wrote
/// too much.
fn read_line(client: &mut Client, size: usize, keep: usize) -> Option<bool> {
    let mut bytes = [0u8; LINE_MAX];
    loop {
        if client.line.contains(&b'\n') {
            return Some(true);
        }
        let read = net::receive_with_fds(&client.stream, &mut bytes[..size], &mut client.fds, keep);
        match read {
            Ok(0) => return None,
            Ok(read) if client.line.len() + read > LINE_MAX => return None,
            Ok(read) => client.line.extend_from_slice(&bytes[..read]),
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => return Some(false),
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn nobody_in_the_background_takes_every_place() {
        let of = |user: u32, process: u64, login: u64| Peer {
            process,
            user,
            login,
            kind: Some(LoginKind::Screen),
        };
        let mut there = Vec::new();
        let fill = |there: &mut Vec<Peer>, user: u32, login: u64, front: Option<Number>| {
            let before = there.len();
            for process in 0..20 {
                let peer = of(user, login * 100 + process, login);
                while has_place(there, peer, front) {
                    there.push(peer);
                }
            }
            there.len() - before
        };
        // The person's own programs outside their session are no other.
        assert_eq!(fill(&mut there, 1000, 39, Some(40)), OF_ACCOUNT_MOST);
        let others = CLIENTS_MOST - FOR_ROOT - FOR_FRONT;
        assert_eq!(fill(&mut there, 1001, 41, Some(40)), others - OF_ACCOUNT_MOST);
        assert_eq!(fill(&mut there, 1002, 42, Some(40)), 0);
        assert_eq!(fill(&mut there, 1003, 43, None), FOR_FRONT, "nobody is in front");
        there.truncate(others);
        assert_eq!(fill(&mut there, 1000, 40, Some(40)), FOR_FRONT);
        assert_eq!(fill(&mut there, 0, 0, Some(40)), FOR_ROOT);
        let one = there[0];
        assert!(has_place(&[one; OF_ONE_MOST - 1], one, None));
        assert!(!has_place(&[one; OF_ONE_MOST], one, None), "a process has fewer");
    }

    #[test]
    fn requests_are_parsed_and_read_back() {
        for (line, request) in [
            ("state", Request::State),
            ("lock", Request::Lock),
            ("switch", Request::Switch),
            ("sign-out", Request::SignOut),
            ("sleep", Request::Sleep),
            ("shut-down", Request::Power(PowerItem::ShutDown)),
            ("restart", Request::Power(PowerItem::Restart)),
            ("list", Request::List),
            ("end 4021", Request::End(4021)),
            ("show", Request::Show),
            ("follow", Request::Follow),
            ("settings", Request::Settings),
            ("start ana", Request::Start { name: "ana".into(), command: Vec::new() }),
            (
                "start ana\tterminal\t--title\tTwo words",
                Request::Start {
                    name: "ana".into(),
                    command: vec!["terminal".into(), "--title".into(), "Two words".into()],
                },
            ),
            (
                "updated org.dukovo.notes 1.2.0_3",
                Request::Updated { app: "org.dukovo.notes".into(), version: "1.2.0_3".into() },
            ),
            ("brightness", Request::Brightness(None)),
            ("reader", Request::Reader(None)),
            ("reader on", Request::Reader(Some(true))),
            ("reader off", Request::Reader(Some(false))),
            ("brightness up", Request::Brightness(Some(Brighten::Step(Step::Up)))),
            ("brightness down", Request::Brightness(Some(Brighten::Step(Step::Down)))),
            ("volume", Request::Volume(None)),
            ("volume 40%", Request::Volume(Some("volume 40%".into()))),
            ("volume up", Request::Volume(Some("volume up".into()))),
            ("volume mute", Request::Volume(Some("mute".into()))),
            ("volume output usb0", Request::Volume(Some("output usb0".into()))),
            ("power-mode", Request::PowerMode(None)),
            ("power-mode saver", Request::PowerMode(Some((Mode::Saver, None)))),
            (
                "power-mode full by 0f The one by the door",
                Request::PowerMode(Some((
                    Mode::Full,
                    Some(Asker::new("0f", "The one by the door")),
                ))),
            ),
            ("eject My Stick", Request::Eject("My Stick".into())),
            ("brightness 0", Request::Brightness(Some(Brighten::To(0)))),
            ("brightness 060", Request::Brightness(Some(Brighten::To(60)))),
            ("brightness 100", Request::Brightness(Some(Brighten::To(100)))),
        ] {
            assert_eq!(Request::parse(line), Ok(request));
        }
        for wrong in [
            "",
            "end",
            "end x",
            "end -1",
            "lock now",
            "LOCK",
            "reader loud",
            "power-mode saver by 0f",
            "power-mode by 0f a",
            "power off",
            "start",
            "start ../root",
            "start ana\t",
            "start ana\tterminal\t\x1b[2J",
            "follow now",
            "updated org.dukovo.notes",
            "updated org.dukovo.notes 1.2 more",
            "updated org/notes 1.2",
            "brightness 101",
            "brightness 1000",
            "brightness +5",
            "brightness 60%",
            "brightness cycle",
            "brightness up now",
            "volume 40",
            "volume 101%",
            "volume output",
            "power-mode turbo",
            "eject",
            "eject ../etc",
        ] {
            assert!(Request::parse(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_request_is_heard_once_whole_and_answered() {
        let folder = std::env::temp_dir().join(format!("sessiond-socket-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("socket");
        let mut listening = Listening::bind(path.to_str().unwrap(), false).unwrap();
        let mut client = UnixStream::connect(&path).unwrap();
        assert!(listening.requests(None, 0).is_empty());
        client.write_all(b"lo").unwrap();
        assert!(listening.requests(None, 1).is_empty());
        client.write_all(b"ck\n").unwrap();
        let heard = listening.requests(None, 2);
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].request, Ok(Request::Lock));
        listening.answer(heard[0].id, &Answer::Done("locked".into()));
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "ok locked\n");
        // A client that says nothing in time is let go.
        let mut quiet = UnixStream::connect(&path).unwrap();
        listening.requests(None, 3);
        assert_eq!(listening.due(), Some(3 + REQUEST_TIME));
        listening.requests(None, 3 + REQUEST_TIME);
        let mut nothing = Vec::new();
        quiet.read_to_end(&mut nothing).unwrap();
        assert!(nothing.is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
