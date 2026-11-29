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
//! While the screens are lent, and through those five seconds, what is
//! typed on the keyboard is not typed into a console.

use std::fs::{File, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};

use display::loan::{self, Answer, Ask, Asked, LINE_MAX, Stands, Told};
pub use display::loan::{SOCKET, STANDS};
use sysapi::{Pid, kernel, net};

use crate::braille;
use crate::descent::session_of;
use crate::screen::{Device, Screen};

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
}

/// What a borrower's connection had to say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// The index of the console it last asked for.
    pub console: Option<usize>,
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
        Lender { listener: listener.ok(), stands: stands.ok(), asking: None, loan: None }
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
    pub fn accept(&mut self, screen: &mut Screen, shown: usize, session: Option<Pid>) {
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
        if !may_borrow(asker(&client), session, session_of) {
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
                self.loan = Some(Loan {
                    stream: client,
                    holder: borrower,
                    console: shown,
                    line: vec![],
                    prompt: None,
                });
            }
            // consoled's copy of the borrower's description closes
            // here: the layer then knows the borrower by its own alone.
            Err(err) => {
                eprintln!("consoled: the program that asked for the screens left: {err}");
                screen.unlent();
            }
        }
    }

    /// Reads what the borrower that stands in a console wrote. When it
    /// has closed the connection, consoled's descriptor of its holder is
    /// closed too, and no borrower stands in a console.
    pub fn hear(&mut self) -> Heard {
        let Some(loan) = &mut self.loan else { return Heard::default() };
        let mut heard = Heard::default();
        let mut bytes = [0u8; 4 * LINE_MAX];
        loop {
            match (&loan.stream).read(&mut bytes) {
                Ok(0) => heard.left = true,
                Ok(read) => match loan::said(&mut loan.line, &bytes[..read], Ask::parse) {
                    Some(asks) => {
                        for Ask::Console(console) in asks {
                            heard.console = Some(console as usize - 1);
                        }
                        continue;
                    }
                    None => heard.left = true,
                },
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                Err(_) => heard.left = true,
            }
            break;
        }
        if heard.left {
            self.loan = None;
        }
        heard
    }

    /// Tells the borrower that stands in a console what is asked for
    /// there, if that is not what it was last told. `asked` gives what
    /// the prompt of the console of an index shows, if one waits there.
    ///
    /// A borrower that does not read its lines is told when it has: the
    /// line is tried again on the next turn. One that took part of a
    /// line cannot be told the rest where a line starts, so it is told
    /// nothing more, as one that closed its connection.
    pub fn tell(&mut self, asked: impl FnOnce(usize) -> Option<Asked>) {
        let Some(loan) = &mut self.loan else { return };
        let asked = asked(loan.console);
        if asked == loan.prompt {
            return;
        }
        let line = Told::Prompt(asked).line().as_bytes();
        match (&loan.stream).write(line) {
            Ok(written) if written == line.len() => loan.prompt = asked,
            Ok(_) => {
                eprintln!(
                    "consoled: the program that has the screens does not read what it is told"
                );
                self.loan = None;
            }
            // Full, which it is told again for; or closed, which
            // `hear` finds.
            Err(_) => {}
        }
    }

    /// Takes in the program that connected to ask to stand in a console
    /// again, if it is one consoled lends the screens to in any:
    /// root's, or one of a session whose terminal is a console.
    /// `sessions` has each console's session, by the console's index.
    /// It is heard when it says in which ([`Lender::stand`]), and the
    /// one before it that has said nothing is let go.
    pub fn accept_standing(&mut self, sessions: &[Option<Pid>]) {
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
            sessions.iter().any(|&session| may_borrow(Some(*asker), session, |_| own))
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
    /// lend. `sessions` is as for [`Lender::accept_standing`].
    pub fn stand(&mut self, screen: &mut Screen, shown: usize, sessions: &[Option<Pid>]) {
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
        self.loan = Some(Loan {
            stream: asking.stream,
            holder: Device::handed(File::from(holder)),
            console,
            line: vec![],
            prompt: None,
        });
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
/// gives a process's.
fn standing(
    asker: Asker,
    line: &[u8],
    holder: Option<OwnedFd>,
    taken: bool,
    sessions: &[Option<Pid>],
    session_of: impl FnOnce(u64) -> Option<Pid>,
) -> Result<(usize, OwnedFd), Answer> {
    let said = str::from_utf8(line).ok().and_then(Stands::parse);
    let (Some(Stands(number)), Some(holder)) = (said, holder) else {
        return Err(Answer::Refused);
    };
    let console = number as usize - 1;
    let session = sessions.get(console).copied().ok_or(Answer::Refused)?;
    if !may_borrow(Some(asker), session, session_of) {
        return Err(Answer::Refused);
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

    /// A file of the test's own that is gone when it is closed.
    fn tempfile() -> File {
        let path = std::env::temp_dir().join(format!("consoled-lend-{}", std::process::id()));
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
        let loan = Loan {
            stream: ours,
            holder: Device::handed(tempfile()),
            console,
            line: vec![],
            prompt: None,
        };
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
        assert_eq!(lender.hear(), Heard { console: Some(0), left: false });
        borrower.write_all(b"sole 12\n").unwrap();
        assert_eq!(lender.hear(), Heard { console: Some(11), left: false });
        assert_eq!(lender.stands_in(), Some(1));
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
        lender.tell(|_| None);
        assert_eq!(read(&borrower), "");
        let password = |console| (console == 2).then_some(Asked::Password);
        lender.tell(password);
        lender.tell(password);
        assert_eq!(read(&borrower), "prompt password\n");
        // The password is typed, and a question was asked meanwhile.
        lender.tell(|_| Some(Asked::Question));
        lender.tell(|_| None);
        assert_eq!(read(&borrower), "prompt question\nprompt none\n");
        // A borrower that left is told nothing, and `hear` finds it gone.
        drop(borrower);
        lender.tell(|_| Some(Asked::Password));
        assert!(lender.hear().left);
        lender.tell(|_| panic!("nobody stands in a console"));
        Lender::default().tell(|_| panic!("nobody stands in a console"));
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
            standing(asker, line, holder, taken, &sessions, of_twelve).map(|(console, _)| console)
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
    fn a_borrower_that_reads_nothing_is_told_once_it_does() {
        let (mut lender, borrower) = lent(0);
        // Its end fills with lines it does not read.
        let mut asked = None;
        let mut told = 0usize;
        while lender.loan.as_ref().is_some_and(|loan| loan.prompt == asked) {
            asked = if asked.is_none() { Some(Asked::Password) } else { None };
            lender.tell(|_| asked);
            told += 1;
            assert!(told < 1 << 20, "the socket never filled");
        }
        // Still standing unless it took part of a line, and then it is
        // told nothing more.
        let Some(last) = lender.loan.as_ref().map(|loan| loan.prompt) else { return };
        assert_ne!(last, asked);
        while !read(&borrower).is_empty() {}
        lender.tell(|_| asked);
        assert_eq!(read(&borrower), Told::Prompt(asked).line());
    }
}
