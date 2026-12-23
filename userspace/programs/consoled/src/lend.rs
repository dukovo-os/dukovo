// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lending the screens to a program that draws them itself, such as a
//! desktop (ADR 0702, ADR 0713).
//!
//! consoled has the screens from the kernel's log, and the display layer
//! lets only the program in front pass them on (radix-display(2)). So a
//! program that wants them asks consoled, on [`SOCKET`]. Connecting is
//! the request, and consoled answers with one line (`display::loan`):
//!
//! ```text
//! lent 2
//! busy
//! failed
//! refused
//! ```
//!
//! Who asks is what the kernel says of the connection, never what the
//! program says: the screens are lent to root's programs, and to a
//! program of the session whose terminal is the console that shows,
//! which is a program the person at the screens started there. Any
//! other is `refused`.
//!
//! With `lent` comes a descriptor (SCM_RIGHTS): a holder of
//! _/devices/display/control_ of the borrower's own, which is in front.
//! The number is the console the borrower stands in, the one that
//! showed. The screens show the consoles until the borrower's first
//! change. `busy` says consoled does not have the screens to lend:
//! another program has borrowed them or stands in a console, or no
//! screen shows the consoles. `failed` says the loan could not be made,
//! and consoled's log says why.
//!
//! The borrower gives the screens back with RETURN, and the consoles
//! show again within a frame. Or it ends, by closing the descriptor or
//! by ending itself, as one that crashes or is started again does. Its
//! last picture then stays on the screens for five seconds
//! ([`crate::screen::BORROWER_WAIT`]), and a program that borrows the
//! screens within them draws its first frame over that picture: a
//! desktop that starts again shows no console between. After the five
//! seconds the consoles show.
//!
//! A borrower that keeps the connection open stands in its console for
//! as long as it does. Before it gives the screens back for another
//! console it says which:
//!
//! ```text
//! console 3
//! ```
//!
//! and when the person chooses the borrower's console again, consoled
//! lends it the screens again, with what it last showed: it reads
//! EVENT_FRONT. For that consoled keeps the borrower's description open
//! too, until the borrower closes the connection, which a borrower that
//! ends does. One that says anything else is not heard again.
//!
//! consoled writes such a borrower a line when what is asked for on its
//! console changes: what the prompt there shows first, or that nothing
//! is asked for any more (ADR 0846):
//!
//! ```text
//! prompt password
//! prompt question
//! prompt none
//! ```
//!
//! The borrower shows the person that one waits. It reads no key of the
//! answer: the person presses the secure key, and consoled, in front,
//! asks on the console's bottom line as on any console.
//!
//! A borrower whose connection is gone, though it and consoled are
//! there, asks to stand in its console again (ADR 0849): consoled was
//! started again under it, or stopped hearing it. It connects to
//! [`STANDS`] and writes one line, with a descriptor of its holder
//! that consoled may read, as the display layer asks of the description
//! the screens are lent to:
//!
//! ```text
//! stands 2
//! ```
//!
//! consoled answers with the same line if the program is one it would
//! lend the screens to in that console, root's or one of the session
//! whose terminal the console is, and no other program stands in a
//! console; with `busy` if one does; with `refused` otherwise. The
//! connection is then the borrower's as above. Nothing is lent by the
//! answer, unless the person is at that console and consoled has the
//! screens: the borrower has them then, as when its console is chosen.
//! One program asks at a time, and one that connects and says nothing
//! is let go when the next does.
//!
//! consoled alone speaks to readerd(8) and to a braille display, so it
//! reads for a borrower too (ADR 0882). It tells the borrower who
//! reads, when one does and at each change:
//!
//! ```text
//! reader none
//! reader speech
//! reader braille
//! reader both
//! ```
//!
//! and a borrower that was told of one writes what the reader is to
//! say, and the text screen the display is to show, its shape and then
//! its rows:
//!
//! ```text
//! say Terminal, 2 of 5
//! now maximized
//! stop
//! faster
//! slower
//! braille 80 3 2 1
//! row Terminal
//! row # ls
//! row
//! ```
//!
//! Each goes to readerd as the line of the same word, and the screen to
//! the display as a console's would, while the borrower has the
//! screens; what one that does not have them writes is dropped. No
//! line asks for `trusted`: the sound before consoled's own words is
//! never a borrower's to make. What the display's keys type consoled
//! tells the borrower in front, and the console the display asks for,
//! which the borrower gives the screens back for:
//!
//! ```text
//! key U+0061
//! key left shift
//! console 3
//! ```
//!
//! While the screens are lent, and through those five seconds, what is
//! typed on the keyboard is not typed into a console.
//!
//! With `--graphical N` console N, which no text console has, is lent
//! only to sessiond(8): the program whose account is named `session`
//! and numbered as a service's (`crate::graphical`). Its request is
//! answered `lent N` with a holder of its own, as `stands` is, and the
//! screens are lent to it when consoled has them and the console is
//! asked for (at start, by the person, or after a sessiond ended while
//! the person was at it). It ends, for consoled, by the loan's hang-up.

use std::fs::{File, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};

use display::loan::reader::{Readers, Rows, Screen as TextScreen, Speech};
use display::loan::{self, ASK_MAX, Answer, Ask, Asked, LINE_MAX, Power, Stands, Told};
pub use display::loan::{SOCKET, STANDS};
use sysapi::{Pid, kernel, net, users};

use crate::braille;
use crate::descent::session_of;
use crate::graphical;
use crate::screen::{Device, Link, Screen};

/// A borrower that kept its connection: it stands in a console.
#[derive(Debug)]
struct Loan {
    /// The connection, which the borrower writes its lines on.
    stream: UnixStream,
    /// consoled's own descriptor of the borrower's holder, to lend the
    /// screens to again. While it is open the layer does not know of a
    /// borrower that ended, so it is closed as soon as the connection
    /// is.
    holder: Device,
    /// The index of the console the borrower stands in.
    console: usize,
    /// What the borrower wrote of a line that is not whole yet.
    line: Vec<u8>,
    /// What the borrower was last told is asked for on its console.
    prompt: Option<Asked>,
    /// Who the borrower was last told reads the screens.
    readers: Readers,
    /// The rows of the text screen it is writing for the braille
    /// display.
    rows: Rows,
    /// The text screen it last had the braille display show.
    braille: Option<TextScreen>,
}

impl Loan {
    /// The loan of a borrower that has said nothing yet.
    fn new(stream: UnixStream, holder: Device, console: usize) -> Loan {
        Loan {
            stream,
            holder,
            console,
            line: vec![],
            prompt: None,
            readers: Readers::default(),
            rows: Rows::default(),
            braille: None,
        }
    }

    /// Writes the borrower the line that says `told`.
    fn tell(&self, told: Told) -> Wrote {
        let line = told.line();
        match (&self.stream).write(line.as_bytes()) {
            Ok(written) if written == line.len() => Wrote::Whole,
            Ok(_) => Wrote::Part,
            // Full, which it is told again for; or closed, which
            // `hear` finds.
            Err(_) => Wrote::Nothing,
        }
    }
}

/// How much of a line a borrower's connection took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrote {
    /// All of it.
    Whole,
    /// None of it: its end is full, or closed.
    Nothing,
    /// Some of it: nothing says to the borrower where the next line
    /// starts, so it is told no more.
    Part,
}

/// The most reads of a borrower's connection in one turn of the loop.
/// What a read leaves wakes the next wait, so a borrower that writes
/// without end keeps consoled from nothing else.
const READS_MOST: usize = 8;

/// The most things a borrower had said that wait to be passed on; the
/// oldest are dropped for more.
const SPEECH_MOST: usize = 64;

/// What a borrower's connection had to say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// The index of the console it last asked for.
    pub console: Option<usize>,
    /// It asked for its own console to show ([`Ask::Show`]).
    pub show: bool,
    /// It asked for the machine to power off or restart ([`Ask::Power`]).
    pub power: Option<Power>,
    /// It asked for the screen reader's service to run, or not
    /// ([`Ask::Reader`]).
    pub reader: Option<bool>,
    /// It closed the connection, or wrote what is no line of its: it is
    /// heard no more.
    pub left: bool,
}

/// A program that connected to ask to stand in a console again, and has
/// not said in which.
#[derive(Debug)]
struct Asking {
    stream: UnixStream,
    asker: Asker,
}

/// The socket programs ask for the screens on, the one a borrower asks
/// on to stand in its console again, and the borrower that stands in a
/// console.
#[derive(Debug, Default)]
pub struct Lender {
    listener: Option<UnixListener>,
    stands: Option<UnixListener>,
    /// The program that last connected to `stands`, until it has said
    /// where it stands.
    asking: Option<Asking>,
    loan: Option<Loan>,
    /// What the borrower had the screen reader do, until it is passed
    /// on ([`Lender::take_speech`]).
    speech: Vec<Speech>,
}

/// Listens on `path`, which any program may open.
fn listening(path: &str) -> io::Result<UnixListener> {
    let listener = braille::listener(path)?;
    std::fs::set_permissions(path, Permissions::from_mode(0o666))?;
    Ok(listener)
}

impl Lender {
    /// Listens on `path` for the programs that ask for the screens, and
    /// on `stands` for a borrower that asks to stand in its console
    /// again. Any program may open either: who may have the screens is
    /// decided when one asks. If it cannot listen on one, it says why:
    /// the screens stay the consoles', or no borrower stands again.
    pub fn listen(path: &str, stands: &str) -> Lender {
        let listener = listening(path).map_err(|err| {
            eprintln!("consoled: the screens cannot be lent: {path}: {err}");
        });
        let stands = listening(stands).map_err(|err| {
            eprintln!("consoled: no program can stand in a console again: {stands}: {err}");
        });
        Lender { listener: listener.ok(), stands: stands.ok(), ..Lender::default() }
    }

    /// The listening socket, if there is one, to wait on.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.listener.as_ref().map(AsFd::as_fd)
    }

    /// The socket a borrower asks on to stand in its console again, if
    /// there is one, to wait on.
    pub fn stands_fd(&self) -> Option<BorrowedFd<'_>> {
        self.stands.as_ref().map(AsFd::as_fd)
    }

    /// The connection of the program that asked to stand in a console
    /// and has not said in which, if there is one, to wait on.
    pub fn asking_fd(&self) -> Option<BorrowedFd<'_>> {
        self.asking.as_ref().map(|asking| asking.stream.as_fd())
    }

    /// The connection of the borrower that stands in a console, if one
    /// does, to wait on.
    pub fn borrower_fd(&self) -> Option<BorrowedFd<'_>> {
        self.loan.as_ref().map(|loan| loan.stream.as_fd())
    }

    /// The index of the console a borrower stands in, if one does.
    pub fn stands_in(&self) -> Option<usize> {
        self.loan.as_ref().map(|loan| loan.console)
    }

    /// Answers the program that connected: lends it `screen` if it may
    /// have the screens and consoled has them to lend. `shown` is the
    /// index of the console that shows, which the borrower then stands
    /// in, and `session` the session whose terminal that console is.
    /// `graphical` is the index of the graphical console, if there is
    /// one: sessiond's request is for it, and is answered with a holder
    /// to draw with, not with the front (`crate::graphical`).
    pub fn accept(
        &mut self,
        screen: &mut Screen,
        shown: usize,
        session: Option<Pid>,
        graphical: Option<usize>,
    ) {
        let Some(listener) = &self.listener else { return };
        let client = match listener.accept() {
            Ok((client, _)) => client,
            Err(err) if err.kind() == ErrorKind::WouldBlock => return,
            Err(err) => {
                eprintln!(
                    "consoled: a program that asked for the screens could not connect: {err}"
                );
                return;
            }
        };
        let who = asker(&client);
        let sessiond = graphical.filter(|_| is_sessiond(who));
        if sessiond.is_none() && !may_borrow(who, session, session_of) {
            let _ = send(&client, Answer::Refused, None);
            return;
        }
        // A borrower that ended a moment ago closed its connection, and
        // is no reason to refuse the one started in its place.
        self.hear();
        if self.loan.is_some() {
            let _ = send(&client, Answer::Busy, None);
            return;
        }
        if let Some(console) = sessiond {
            self.accept_sessiond(client, screen, console);
            return;
        }
        let borrower = match screen.lend() {
            Ok(borrower) => borrower,
            Err(err) => {
                let busy = err.raw_os_error() == Some(libc::EBUSY);
                if !busy {
                    eprintln!("consoled: cannot lend the screens: {err}");
                }
                let _ = send(&client, if busy { Answer::Busy } else { Answer::Failed }, None);
                return;
            }
        };
        let sent = send(&client, Answer::Lent(shown as u32 + 1), Some(borrower.as_fd()))
            .and_then(|()| client.set_nonblocking(true));
        match sent {
            Ok(()) => {
                eprintln!("consoled: the screens are lent to another program");
                self.loan = Some(Loan::new(client, borrower, shown));
            }
            // consoled's copy of the borrower's description closes
            // here: the layer then knows the borrower by its own alone.
            Err(err) => {
                eprintln!("consoled: the program that asked for the screens left: {err}");
                screen.unlent();
            }
        }
    }

    /// Answers sessiond, which asked for the graphical console, the
    /// console of index `console`, with a holder to draw with. The front
    /// is lent to it when the console is asked for.
    fn accept_sessiond(&mut self, client: UnixStream, screen: &Screen, console: usize) {
        let borrower = match screen.open_borrower() {
            Ok(borrower) => borrower,
            Err(err) => {
                eprintln!("consoled: cannot make a holder for sessiond: {err}");
                let _ = send(&client, Answer::Failed, None);
                return;
            }
        };
        let sent = send(&client, Answer::Lent(console as u32 + 1), Some(borrower.as_fd()))
            .and_then(|()| client.set_nonblocking(true));
        match sent {
            Ok(()) => {
                eprintln!("consoled: sessiond asked for the graphical console");
                self.loan = Some(Loan::new(client, borrower, console));
            }
            Err(err) => eprintln!("consoled: sessiond left before it had the console: {err}"),
        }
    }

    /// The slot of the borrower's holder in consoled's table, which
    /// ATTENTION_PASS names the borrower by as LEND does, if a borrower
    /// stands in the console of index `console`.
    pub fn borrower_slot(&self, console: usize) -> Option<u32> {
        self.loan.as_ref().filter(|loan| loan.console == console).map(|loan| loan.holder.slot())
    }

    /// Reads what the borrower that stands in a console wrote. When it
    /// has closed the connection, consoled's descriptor of its holder is
    /// closed too, and no borrower stands in a console.
    pub fn hear(&mut self) -> Heard {
        let Some(loan) = &mut self.loan else { return Heard::default() };
        let mut heard = Heard::default();
        let mut bytes = [0u8; ASK_MAX];
        for _ in 0..READS_MOST {
            match (&loan.stream).read(&mut bytes) {
                Ok(0) => heard.left = true,
                Ok(read) => {
                    match loan::said(&mut loan.line, &bytes[..read], ASK_MAX, Ask::parse) {
                        Some(asks) => {
                            for ask in asks {
                                match ask {
                                    Ask::Console(console) => {
                                        heard.console = Some(console as usize - 1);
                                    }
                                    Ask::Speech(speech) => self.speech.push(speech),
                                    Ask::Show => heard.show = true,
                                    Ask::Power(power) => heard.power = Some(power),
                                    Ask::Reader(on) => heard.reader = Some(on),
                                    Ask::Braille(shape) => loan.rows.start(shape),
                                    Ask::Row(text) => match loan.rows.row(&text) {
                                        Ok(Some(screen)) => loan.braille = Some(screen),
                                        Ok(None) => {}
                                        // No line of a borrower's there.
                                        Err(_) => heard.left = true,
                                    },
                                }
                            }
                            if !heard.left {
                                continue;
                            }
                        }
                        None => heard.left = true,
                    }
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                Err(_) => heard.left = true,
            }
            break;
        }
        if self.speech.len() > SPEECH_MOST {
            self.speech.drain(..self.speech.len() - SPEECH_MOST);
        }
        if heard.left {
            self.loan = None;
        }
        heard
    }

    /// What the borrower had the screen reader do since this was last
    /// asked, in its order.
    pub fn take_speech(&mut self) -> Vec<Speech> {
        std::mem::take(&mut self.speech)
    }

    /// The text screen the borrower that stands in a console last had
    /// the braille display show, if it had one shown.
    pub fn braille(&self) -> Option<&TextScreen> {
        self.loan.as_ref().and_then(|loan| loan.braille.as_ref())
    }

    /// Tells the borrower that stands in a console what is asked for
    /// there, and who reads the screens, `readers`, each if it is not
    /// what it was last told. `asked` gives what the prompt of the
    /// console of an index shows, if one waits there.
    ///
    /// A borrower that does not read its lines is told when it has: the
    /// line is tried again on the next turn. One that took part of a
    /// line cannot be told the rest where a line starts, so it is told
    /// nothing more, as one that closed its connection.
    pub fn tell(&mut self, asked: impl FnOnce(usize) -> Option<Asked>, readers: Readers) {
        let Some(loan) = &mut self.loan else { return };
        let asked = asked(loan.console);
        let mut wrote = Wrote::Whole;
        if asked != loan.prompt {
            wrote = loan.tell(Told::Prompt(asked));
            if wrote == Wrote::Whole {
                loan.prompt = asked;
            }
        }
        // In the order they changed, as far as a full socket lets it.
        if wrote == Wrote::Whole && readers != loan.readers {
            wrote = loan.tell(Told::Reader(readers));
            if wrote == Wrote::Whole {
                loan.readers = readers;
                // What a display that left showed is not shown the next.
                if !readers.braille {
                    loan.braille = None;
                }
            }
        }
        self.told(wrote);
    }

    /// Tells the borrower that stands in a console what a braille
    /// display's key typed, or the console the display asked for. A
    /// borrower whose connection is full misses it, as it would a key
    /// typed while it does not read its keyboard.
    pub fn pass(&mut self, typed: Told) {
        let Some(loan) = &self.loan else { return };
        let wrote = loan.tell(typed);
        self.told(wrote);
    }

    /// Lets go of a borrower that took part of a line.
    fn told(&mut self, wrote: Wrote) {
        if wrote == Wrote::Part {
            eprintln!("consoled: the program that has the screens does not read what it is told");
            self.loan = None;
        }
    }

    /// Takes in the program that connected to ask to stand in a console
    /// again, if it is one consoled lends the screens to in any:
    /// root's, or one of a session whose terminal is a console.
    /// `sessions` has each console's session, by the console's index.
    /// It is heard when it says in which ([`Lender::stand`]), and the
    /// one before it that has said nothing is let go. sessiond stands
    /// in the graphical console, the one of index `graphical`, if
    /// there is one.
    pub fn accept_standing(&mut self, sessions: &[Option<Pid>], graphical: Option<usize>) {
        let Some(listener) = &self.stands else { return };
        let client = match listener.accept() {
            Ok((client, _)) => client,
            Err(err) if err.kind() == ErrorKind::WouldBlock => return,
            Err(err) => {
                eprintln!(
                    "consoled: a program that asked to stand in a console could not connect: {err}"
                );
                return;
            }
        };
        let asker = asker(&client).filter(|asker| {
            let own = session_of(asker.process);
            graphical.is_some() && is_sessiond(Some(*asker))
                || sessions.iter().any(|&session| may_borrow(Some(*asker), session, |_| own))
        });
        match asker {
            Some(asker) if client.set_nonblocking(true).is_ok() => {
                self.asking = Some(Asking { stream: client, asker });
            }
            _ => drop(send(&client, Answer::Refused, None)),
        }
    }

    /// Hears the program that asked to stand in a console say in
    /// which, and answers it. If it may, it stands there from now on;
    /// and has `screen` at once if that console, the one of index
    /// `shown`, is the one that shows and consoled has the screens to
    /// lend. `sessions` and `graphical` are as for
    /// [`Lender::accept_standing`].
    pub fn stand(
        &mut self,
        screen: &mut Screen,
        shown: usize,
        sessions: &[Option<Pid>],
        graphical: Option<usize>,
    ) {
        let Some(asking) = self.asking.take() else { return };
        let mut line = [0u8; LINE_MAX];
        let mut passed = Vec::new();
        let read = match net::receive_with_fds(&asking.stream, &mut line, &mut passed, 1) {
            // Woken for nothing: it is heard when it has written.
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                self.asking = Some(asking);
                return;
            }
            // It left.
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        // A borrower that ended a moment ago is no reason to refuse the
        // one that asks now.
        self.hear();
        let stands = standing(
            asking.asker,
            &line[..read],
            passed.pop(),
            self.loan.is_some(),
            sessions,
            session_of,
            graphical.filter(|_| is_sessiond(Some(asking.asker))),
        );
        let (console, holder) = match stands {
            Ok(stands) => stands,
            Err(answer) => {
                let _ = send(&asking.stream, answer, None);
                return;
            }
        };
        let said = Stands(console as u32 + 1).line();
        // A few bytes, which a socket nobody has written to takes whole
        // or not at all. One that left stands nowhere.
        if !matches!((&asking.stream).write(said.as_bytes()), Ok(wrote) if wrote == said.len()) {
            return;
        }
        eprintln!("consoled: the program that has the screens stands in tty{} again", console + 1);
        self.loan = Some(Loan::new(asking.stream, Device::handed(File::from(holder)), console));
        if console == shown {
            self.lend_again(screen);
        }
    }

    /// Lends `screen` again to the borrower that stands in a console:
    /// the person chose its console. Returns whether it has the screens;
    /// if not, the console itself shows.
    pub fn lend_again(&mut self, screen: &mut Screen) -> bool {
        let Some(loan) = &self.loan else { return false };
        match screen.lend_to(&loan.holder) {
            Ok(()) => true,
            // It has them, or consoled has them not to lend.
            Err(err) if err.raw_os_error() == Some(libc::EBUSY) => false,
            Err(err) => {
                eprintln!("consoled: cannot lend the screens again: {err}");
                false
            }
        }
    }
}

/// The process at the other end of a connection, as the kernel has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asker {
    /// The user it acted for when it connected.
    user: u32,
    /// Its number.
    process: u64,
}

/// Who connected `client` (radix-file(2)'s `socket_state`).
fn asker(client: &UnixStream) -> Option<Asker> {
    let state = radix_abi::file::socket_state(&kernel::SYS, kernel::slot_of(client)).ok()?;
    Some(Asker { user: state.user, process: state.peer })
}

/// Whether `asker` is sessiond: see [`graphical::is_sessiond`].
fn is_sessiond(asker: Option<Asker>) -> bool {
    asker.is_some_and(|asker| {
        graphical::is_sessiond(asker.user, |user| {
            users::user_by_id(user).ok().flatten().map(|account| account.name)
        })
    })
}

/// Whether `asker` may have the screens: root's program, or one of
/// `session`, the session whose terminal the console that shows is.
/// `session_of` gives a process's session.
fn may_borrow(
    asker: Option<Asker>,
    session: Option<Pid>,
    session_of: impl FnOnce(u64) -> Option<Pid>,
) -> bool {
    let Some(asker) = asker else { return false };
    asker.user == 0
        || session.is_some_and(|session| session > 0 && session_of(asker.process) == Some(session))
}

/// Whether `asker` stands in a console again, which wrote `line` on
/// [`STANDS`] with the descriptor `holder`, if it passed one: the index
/// of the console and the descriptor, or what it is answered instead.
/// `taken` says a program stands in a console already, `sessions` has
/// each console's session by the console's index, and `session_of`
/// gives a process's. `sessiond` is the index of the graphical console
/// if `asker` is sessiond, which stands there and nowhere else.
fn standing(
    asker: Asker,
    line: &[u8],
    holder: Option<OwnedFd>,
    taken: bool,
    sessions: &[Option<Pid>],
    session_of: impl FnOnce(u64) -> Option<Pid>,
    sessiond: Option<usize>,
) -> Result<(usize, OwnedFd), Answer> {
    let said = str::from_utf8(line).ok().and_then(Stands::parse);
    let (Some(Stands(number)), Some(holder)) = (said, holder) else {
        return Err(Answer::Refused);
    };
    let console = number as usize - 1;
    if sessiond.is_some() {
        if sessiond != Some(console) {
            return Err(Answer::Refused);
        }
    } else {
        let session = sessions.get(console).copied().ok_or(Answer::Refused)?;
        if !may_borrow(Some(asker), session, session_of) {
            return Err(Answer::Refused);
        }
    }
    if taken { Err(Answer::Busy) } else { Ok((console, holder)) }
}

/// Sends `answer` on `client`, with the descriptor `passed` if there is
/// one (SCM_RIGHTS). An answer is a few bytes, which a socket nobody has
/// written to takes whole or not at all.
fn send(client: &UnixStream, answer: Answer, passed: Option<BorrowedFd<'_>>) -> io::Result<()> {
    net::send_with_fds(client, answer.line().as_bytes(), passed.as_slice())
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// Reads what `stream` has, and the descriptor that came with it.
    fn receive(stream: &UnixStream) -> (String, Option<OwnedFd>) {
        let mut bytes = [0u8; LINE_MAX];
        let mut passed = Vec::new();
        let n = net::receive_with_fds(stream, &mut bytes, &mut passed, 1).unwrap();
        (String::from_utf8_lossy(&bytes[..n]).into_owned(), passed.pop())
    }

    #[test]
    fn a_loan_is_answered_with_a_descriptor_and_a_refusal_with_none() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        // Any file stands in for the layer's: what is passed is the same
        // open file, which the borrower reads and writes as its own.
        let mut file = tempfile();
        file.write_all(b"the borrower's").unwrap();
        send(&ours, Answer::Lent(2), Some(file.as_fd())).unwrap();
        let (answer, passed) = receive(&theirs);
        assert_eq!(Answer::parse(&answer), Some(Answer::Lent(2)));
        let mut passed = File::from(passed.expect("a descriptor comes with a loan"));
        assert_ne!(passed.as_raw_fd(), file.as_raw_fd());
        passed.seek(SeekFrom::Start(0)).unwrap();
        let mut read = String::new();
        passed.read_to_string(&mut read).unwrap();
        assert_eq!(read, "the borrower's");

        send(&ours, Answer::Busy, None).unwrap();
        let (answer, passed) = receive(&theirs);
        assert_eq!((answer.as_str(), passed.is_none()), ("busy\n", true));
        // A program that asked and left is an error to the sender, which
        // then knows the loan never arrived.
        drop(theirs);
        assert!(send(&ours, Answer::Lent(1), Some(file.as_fd())).is_err());
    }

    /// A file of the caller's own that is gone when it is closed. Each has a
    /// name of its own, as the tests run at the same time in one process.
    fn tempfile() -> File {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("consoled-lend-{}-{made}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let file = File::options().read(true).write(true).create(true).truncate(true).open(&path);
        let _ = std::fs::remove_file(&path);
        file.unwrap()
    }

    #[test]
    fn without_its_socket_nothing_is_lent() {
        let mut lender = Lender::default();
        assert!(lender.fd().is_none() && lender.borrower_fd().is_none());
        assert_eq!((lender.stands_in(), lender.hear()), (None, Heard::default()));
    }

    #[test]
    fn the_screens_are_lent_to_root_and_to_the_session_of_the_console_that_shows() {
        let root = Some(Asker { user: 0, process: 40 });
        let person = Some(Asker { user: 1000, process: 77 });
        let nobody = |_| None;
        let in_session = |session| move |process| (process == 77).then_some(session);
        assert!(may_borrow(root, None, nobody));
        assert!(may_borrow(root, Some(9), in_session(12)));
        assert!(may_borrow(person, Some(12), in_session(12)));
        // Started at another console, or with nobody signed in at the
        // one that shows, or by a process that is gone.
        assert!(!may_borrow(person, Some(9), in_session(12)));
        assert!(!may_borrow(person, None, in_session(12)));
        assert!(!may_borrow(person, Some(0), in_session(0)));
        assert!(!may_borrow(person, Some(12), nobody));
        // And a connection the kernel says nothing of.
        assert!(!may_borrow(None, Some(12), in_session(12)));
    }

    /// A lender whose borrower, the other end returned, stands in the
    /// console of index `console`.
    fn lent(console: usize) -> (Lender, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        theirs.set_nonblocking(true).unwrap();
        let loan = Loan::new(ours, Device::handed(tempfile()), console);
        (Lender { loan: Some(loan), ..Lender::default() }, theirs)
    }

    /// What the borrower's end has to read.
    fn read(mut borrower: &UnixStream) -> String {
        let mut bytes = [0u8; 4 * LINE_MAX];
        match borrower.read(&mut bytes) {
            Ok(read) => String::from_utf8_lossy(&bytes[..read]).into_owned(),
            Err(err) if err.kind() == ErrorKind::WouldBlock => String::new(),
            Err(err) => panic!("{err}"),
        }
    }

    #[test]
    fn a_borrower_s_lines_are_heard_however_the_socket_cuts_them() {
        let (mut lender, mut borrower) = lent(1);
        borrower.write_all(b"cons").unwrap();
        assert_eq!(lender.hear(), Heard::default());
        borrower.write_all(b"ole 3\nconsole 1\ncon").unwrap();
        assert_eq!(lender.hear(), Heard { console: Some(0), ..Heard::default() });
        borrower.write_all(b"sole 12\n").unwrap();
        assert_eq!(lender.hear(), Heard { console: Some(11), ..Heard::default() });
        assert_eq!(lender.stands_in(), Some(1));
        borrower.write_all(b"show\npower restart\nreader off\nreader on\n").unwrap();
        let (power, reader) = (Some(Power::Restart), Some(true));
        let asked = Heard { show: true, power, reader, ..Heard::default() };
        assert_eq!(lender.hear(), asked);
        // What is no line of a borrower's: it is heard no more.
        borrower.write_all(b"prompt none\n").unwrap();
        assert!(lender.hear().left);
        assert_eq!(lender.stands_in(), None);
        let (mut lender, borrower) = lent(1);
        drop(borrower);
        assert!(lender.hear().left);
    }

    #[test]
    fn the_borrower_is_told_what_is_asked_for_on_its_console_when_that_changes() {
        let (mut lender, borrower) = lent(2);
        // Nothing is, which it was not told otherwise.
        let nobody = Readers::default();
        lender.tell(|_| None, nobody);
        assert_eq!(read(&borrower), "");
        let password = |console| (console == 2).then_some(Asked::Password);
        lender.tell(password, nobody);
        lender.tell(password, nobody);
        assert_eq!(read(&borrower), "prompt password\n");
        // The password is typed, and a question was asked meanwhile.
        lender.tell(|_| Some(Asked::Question), nobody);
        lender.tell(|_| None, nobody);
        assert_eq!(read(&borrower), "prompt question\nprompt none\n");
        // A borrower that left is told nothing, and `hear` finds it gone.
        drop(borrower);
        lender.tell(|_| Some(Asked::Password), nobody);
        assert!(lender.hear().left);
        lender.tell(|_| panic!("nobody stands in a console"), nobody);
        Lender::default().tell(|_| panic!("nobody stands in a console"), nobody);
    }

    #[test]
    fn the_borrower_is_told_who_reads_when_one_does_and_at_each_change() {
        let (mut lender, borrower) = lent(0);
        // A borrower that was never told has no reader: nothing says so.
        lender.tell(|_| None, Readers::default());
        assert_eq!(read(&borrower), "");
        let speech = Readers { speech: true, braille: false };
        lender.tell(|_| None, speech);
        lender.tell(|_| None, speech);
        assert_eq!(read(&borrower), "reader speech\n");
        lender.tell(|_| Some(Asked::Password), Readers { speech: true, braille: true });
        assert_eq!(read(&borrower), "prompt password\nreader both\n");
        lender.tell(|_| Some(Asked::Password), Readers::default());
        assert_eq!(read(&borrower), "reader none\n");
    }

    #[test]
    fn what_a_borrower_has_said_and_shown_in_braille_is_kept_to_pass_on() {
        let (mut lender, mut borrower) = lent(0);
        borrower.write_all(b"now Terminal\nsay # \nbraille 8 2 2 1\nrow Terminal\n").unwrap();
        assert_eq!(lender.hear(), Heard::default());
        assert_eq!(
            lender.take_speech(),
            [Speech::Now("Terminal".to_owned()), Speech::Say("# ".to_owned())]
        );
        // The screen shows once its last row is there.
        assert_eq!(lender.braille(), None);
        borrower.write_all(b"row # \nstop\nfaster\nslower\nconsole 2\n").unwrap();
        assert_eq!(lender.hear(), Heard { console: Some(1), ..Heard::default() });
        assert_eq!(lender.take_speech(), [Speech::Stop, Speech::Faster, Speech::Slower]);
        let screen = lender.braille().expect("the screen is whole");
        assert_eq!((screen.shape.x, screen.shape.y), (2, 1));
        assert_eq!(screen.rows, ["Terminal", "# "]);
        // A display that left takes what it showed with it.
        lender.tell(|_| None, Readers { speech: true, braille: true });
        lender.tell(|_| None, Readers { speech: true, braille: false });
        assert_eq!(lender.braille(), None);
        // consoled's own words are never a borrower's to ask for, and a
        // row belongs to a screen.
        borrower.write_all(b"trusted Elevate.\n").unwrap();
        assert!(lender.hear().left);
        let (mut lender, mut borrower) = lent(0);
        borrower.write_all(b"row stray\n").unwrap();
        assert!(lender.hear().left);
    }

    #[test]
    fn a_borrower_that_says_more_than_is_passed_on_loses_the_oldest() {
        let (mut lender, mut borrower) = lent(0);
        for n in 0..SPEECH_MOST + 6 {
            borrower.write_all(format!("say line {n}\n").as_bytes()).unwrap();
        }
        assert_eq!(lender.hear(), Heard::default());
        let speech = lender.take_speech();
        assert_eq!(speech.len(), SPEECH_MOST);
        assert_eq!(speech[0], Speech::Say("line 6".to_owned()));
    }

    #[test]
    fn a_braille_display_s_keys_are_told_the_borrower() {
        use display::loan::reader::{Named, Typed};

        let (mut lender, borrower) = lent(0);
        let left = Typed { key: Named::Left, shift: true, ctrl: false, alt: false };
        lender.pass(Told::Key(left));
        lender.pass(Told::Console(3));
        assert_eq!(read(&borrower), "key left shift\nconsole 3\n");
        Lender::default().pass(Told::Console(3));
    }

    #[test]
    fn a_program_stands_in_a_console_again_if_it_would_be_lent_the_screens_there() {
        let root = Asker { user: 0, process: 40 };
        let person = Asker { user: 1000, process: 77 };
        // Nobody is signed in at the first console; session 12 is on
        // the second, which process 77 is of.
        let sessions = [None, Some(12)];
        let of_twelve = |process| (process == 77).then_some(12);
        let holder = || Some(OwnedFd::from(tempfile()));
        let stands = |asker, line: &[u8], holder, taken| {
            standing(asker, line, holder, taken, &sessions, of_twelve, None)
                .map(|(console, _)| console)
        };
        assert_eq!(stands(person, b"stands 2\n", holder(), false), Ok(1));
        assert_eq!(stands(root, b"stands 1\n", holder(), false), Ok(0));
        assert_eq!(stands(root, b"stands 2", holder(), false), Ok(1));
        // Another program stands in a console.
        assert_eq!(stands(person, b"stands 2\n", holder(), true), Err(Answer::Busy));
        // Not its console, no such console, no holder, and no such line:
        // refused, whether or not another program stands.
        for taken in [false, true] {
            assert_eq!(stands(person, b"stands 1\n", holder(), taken), Err(Answer::Refused));
            assert_eq!(stands(root, b"stands 3\n", holder(), taken), Err(Answer::Refused));
            assert_eq!(stands(root, b"stands 2\n", None, taken), Err(Answer::Refused));
            assert_eq!(stands(root, b"console 2\n", holder(), taken), Err(Answer::Refused));
            assert_eq!(
                stands(root, b"stands 2\nstands 1\n", holder(), taken),
                Err(Answer::Refused)
            );
            assert_eq!(stands(root, &[0xff, b'\n'], holder(), taken), Err(Answer::Refused));
        }
    }

    #[test]
    fn sessiond_stands_in_the_graphical_console_and_no_other() {
        let sessiond = Asker { user: 120, process: 50 };
        let sessions = [None, Some(12)];
        let nobody = |_| None;
        let holder = || Some(OwnedFd::from(tempfile()));
        let stands = |line: &[u8], taken, graphical| {
            standing(sessiond, line, holder(), taken, &sessions, nobody, graphical)
                .map(|(console, _)| console)
        };
        assert_eq!(stands(b"stands 7\n", false, Some(6)), Ok(6));
        assert_eq!(stands(b"stands 7\n", true, Some(6)), Err(Answer::Busy));
        assert_eq!(stands(b"stands 8\n", false, Some(6)), Err(Answer::Refused));
        assert_eq!(stands(b"stands 2\n", false, Some(6)), Err(Answer::Refused));
        // Without the graphical console, or from a program that is not
        // sessiond, console 7 is nobody's.
        assert_eq!(stands(b"stands 7\n", false, None), Err(Answer::Refused));
        let root = Asker { user: 0, process: 40 };
        let by_root = standing(root, b"stands 7\n", holder(), false, &sessions, nobody, None);
        assert_eq!(by_root.err(), Some(Answer::Refused));
    }

    #[test]
    fn sessiond_is_answered_with_a_holder_and_is_not_lent_the_front_by_the_answer() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let file = tempfile();
        send(&ours, Answer::Lent(7), Some(file.as_fd())).unwrap();
        let (answer, passed) = receive(&theirs);
        assert_eq!(Answer::parse(&answer), Some(Answer::Lent(7)));
        assert!(passed.is_some());
        // Its loan names the console, and the slot ATTENTION_PASS names
        // it by is that of consoled's own description of the holder.
        let (mut lender, _borrower) = lent(6);
        assert_eq!(lender.stands_in(), Some(6));
        assert!(lender.borrower_slot(6).is_some());
        assert_eq!(lender.borrower_slot(0), None);
        assert_eq!(Lender::default().borrower_slot(6), None);
        lender.loan = None;
        assert_eq!(lender.borrower_slot(6), None);
    }

    #[test]
    fn a_borrower_that_reads_nothing_is_told_once_it_does() {
        let (mut lender, borrower) = lent(0);
        // Its end fills with lines it does not read.
        let mut asked = None;
        let mut told = 0usize;
        while lender.loan.as_ref().is_some_and(|loan| loan.prompt == asked) {
            asked = if asked.is_none() { Some(Asked::Password) } else { None };
            lender.tell(|_| asked, Readers::default());
            told += 1;
            assert!(told < 1 << 20, "the socket never filled");
        }
        // Still standing unless it took part of a line, and then it is
        // told nothing more.
        let Some(last) = lender.loan.as_ref().map(|loan| loan.prompt) else { return };
        assert_ne!(last, asked);
        while !read(&borrower).is_empty() {}
        lender.tell(|_| asked, Readers::default());
        assert_eq!(read(&borrower), Told::Prompt(asked).line());
    }
}
