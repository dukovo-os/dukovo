// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens, borrowed from consoled (consoled(8), ADR 0713).
//!
//! consoled has the screens and lends them to a borrower, a desktop or
//! the graphical sign-in, which then stands in the console that showed.
//! The borrower keeps the connection it asked on: through it consoled
//! knows the borrower still wants its console, and the borrower says
//! which console is to show when it gives the screens back for one.
//! When the person chooses the borrower's console again, consoled lends
//! the screens again and the display layer says EVENT_FRONT.
//!
//! On the same connection consoled says what is asked for on the
//! borrower's console: a password, an answer, or nothing any more (ADR
//! 0846). A desktop never reads one: it shows that one waits, and the
//! person presses the secure key to give it at consoled's own prompt.
//!
//! consoled also says whether something reads the screens to the
//! person: readerd, a braille display, or both (ADR 0882). While
//! something does, the borrower writes on the connection what its
//! screen reader has said and the text screen it shows in braille,
//! which consoled passes on as it does its own. Nothing here waits for
//! consoled to read: what cannot be written at once is kept
//! ([`Out`]), and of speech that piles up the plain lines are dropped.
//! Until consoled has said that something reads, none of those lines
//! is written, so a consoled that does not know them never reads one.
//!
//! When the connection ends, as when consoled is started again, the
//! borrower keeps the screens, and asks the consoled that is there to
//! stand in its console again (ADR 0849): on consoled's other socket,
//! with a descriptor of its holder to lend to ([`lendable`]), a second
//! after the connection went and then ever more slowly ([`Retry`]).
//! Once consoled lets it, that connection is the loan's as the first
//! was. A consoled that refuses is not asked again.
//!
//! The window server of a screen session has no loan of consoled's: the
//! screens are sessiond's to lend. When something reads them, sessiond
//! hands it a connection on which the same lines go about who reads, what
//! is said and what shows in braille ([`Borrowed::read_over`], ADR
//! 1188), and what stands above of consoled is sessiond's. That
//! connection's end is the end of the reading, and nothing is asked again:
//! sessiond hands over another when there is one to have.
//!
//! The log lines start with the borrower's name, `desktop:` or
//! `sessiond:`, then `consoled`.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use display::loan::reader::{Readers, Screen, Speech};
use display::loan::{self, Answer, Ask, LINE_MAX, SOCKET, STANDS, Stands, Told};
use radix_abi::capability::Rights;
use sysapi::{kernel, net};

use crate::retry::Retry;

/// The most reads of consoled's connection in one turn of the loop. It
/// writes a line when a prompt comes or goes, so one read has them all,
/// and what a read leaves wakes the next wait.
const READS_MOST: usize = 4;

/// How many lines of speech wait to be written at most, and how many
/// changes of the voice's rate. Of more, a plain line and a change are
/// dropped: the person hears the newest of what stops or replaces the
/// rest, as readerd(8) has it.
const SPEECH_MOST: usize = 64;

/// How long a borrower that takes the place of one that ended asks for the
/// screens while they are still away, and how long after each try. What the
/// one before had open closes in the same moment as it ends, but not before
/// its place can be taken.
const GIVEN_BACK_WITHIN: Duration = Duration::from_secs(2);
const ASKS_EVERY: Duration = Duration::from_millis(20);

/// What a thing that waits to be written is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// The console the borrower leaves for, or another line that
    /// asks consoled to act ([`Borrowed::tell`]).
    Console,
    /// A line of speech.
    Speech,
    /// A change of the voice's rate, which nothing takes the place of.
    Rate,
    /// A text screen for a braille display: its first line and its
    /// rows, which are written together.
    Screen,
}

/// What waits to be written to consoled, the next first.
#[derive(Debug, Default)]
struct Out {
    waits: VecDeque<(Kind, Vec<u8>)>,
    /// How many bytes of the first were written.
    written: usize,
}

impl Out {
    /// Drops what waits of `kind`, but not what is written in part:
    /// consoled has read the beginning of that.
    fn drop_all(&mut self, kind: Kind) {
        let mut place = 0;
        let written = self.written;
        self.waits.retain(|(waits, _)| {
            place += 1;
            *waits != kind || (place == 1 && written > 0)
        });
    }

    /// Writes as much of what waits as `consoled` takes now.
    fn write(&mut self, mut consoled: &UnixStream) -> io::Result<()> {
        while let Some((_, bytes)) = self.waits.front() {
            match consoled.write(&bytes[self.written..]) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(wrote) => self.written += wrote,
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(err) => return Err(err),
            }
            if self.written == bytes.len() {
                self.waits.pop_front();
                self.written = 0;
            }
        }
        Ok(())
    }
}

/// A copy of the description `holder` of the borrower's holder of the
/// screens for consoled to lend the screens to. The display layer lets
/// a program lend to a description it may read, so the copy can be
/// read and passed on and no more: less than consoled has of the
/// description it makes for a first loan.
///
/// # Errors
///
/// When the kernel makes no copy, as with no place left for one.
pub fn lendable(holder: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    kernel::narrowed(holder, Rights::READ.union(Rights::COPY)).map_err(kernel::io_error)
}

/// consoled's answer in `bytes`, which is their first line, and what
/// it wrote after it. The answer is a few bytes, which come whole: one
/// with no line end is no answer.
fn answer_and_rest(bytes: &[u8]) -> (&str, &[u8]) {
    match bytes.iter().position(|&byte| byte == b'\n') {
        Some(end) => (str::from_utf8(&bytes[..end]).unwrap_or_default(), &bytes[end + 1..]),
        None => ("", &[]),
    }
}

/// Why consoled did not lend the screens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unlent {
    /// Another program has the screens, or no screen shows the
    /// consoles.
    Busy,
    /// consoled does not lend them to this program, or not from the
    /// console it was started at.
    Refused,
    /// consoled could not lend them; its log says why.
    Failed,
    /// No answer of consoled's came: what went wrong, in words.
    Other(String),
}

impl Unlent {
    /// What went wrong, for the log, for each kind but
    /// [`Unlent::Refused`], whose words are the borrower's to say.
    pub fn words(&self) -> String {
        match self {
            Unlent::Busy => {
                "another program has the screens, or no screen shows the consoles".to_owned()
            }
            Unlent::Refused => "consoled does not lend this program the screens".to_owned(),
            Unlent::Failed => "consoled could not lend the screens; its log says why".to_owned(),
            Unlent::Other(words) => words.clone(),
        }
    }
}

/// What `ask` is answered, which is asked `every` so often `within` that time
/// while another has the screens.
fn once_given_back<T>(
    within: Duration,
    every: Duration,
    mut ask: impl FnMut() -> Result<T, Unlent>,
) -> Result<T, Unlent> {
    let began = Instant::now();
    loop {
        match ask() {
            Err(Unlent::Busy) if began.elapsed() < within => thread::sleep(every),
            answer => return answer,
        }
    }
}

/// The loan.
#[derive(Debug)]
pub struct Borrowed {
    /// The borrower's name, which starts its log lines.
    who: &'static str,
    /// The connection to consoled, until consoled ends.
    consoled: Option<UnixStream>,
    /// The console the borrower stands in.
    console: u32,
    /// What consoled wrote of a line that is not whole yet.
    line: Vec<u8>,
    /// What consoled wrote after its answer, in the read that had the
    /// answer, until it is heard ([`Borrowed::hear`]).
    early: Vec<u8>,
    /// What reads the screens to the person, as consoled last said.
    readers: Readers,
    /// The text screen the screen reader last had shown, while
    /// something reads. The reader sends a screen once, so a braille
    /// display that is connected later is shown this one.
    screen: Option<Screen>,
    /// What waits to be written to consoled.
    out: Out,
    /// Where consoled is asked to let the borrower stand in its console
    /// again.
    stands: PathBuf,
    /// The connection it was asked on, until it answers.
    asking: Option<UnixStream>,
    /// When it is next asked, while the connection is gone.
    retry: Retry,
}

impl Borrowed {
    /// Asks consoled for the screens for the borrower `who`, whose name
    /// starts the log lines. Returns the loan and the holder of the
    /// screens, which is in front.
    ///
    /// # Errors
    ///
    /// Why the screens were not lent.
    pub fn ask(who: &'static str) -> Result<(Borrowed, OwnedFd), Unlent> {
        let failed = |err: io::Error| Unlent::Other(format!("{SOCKET}: {err}"));
        let consoled = UnixStream::connect(SOCKET).map_err(failed)?;
        let mut line = [0u8; LINE_MAX];
        let mut passed = Vec::new();
        let read = net::receive_with_fds(&consoled, &mut line, &mut passed, 1).map_err(failed)?;
        // Its first lines, as who reads the screens, may come with the
        // answer.
        let (answer, rest) = answer_and_rest(&line[..read]);
        match (Answer::parse(answer), passed.pop()) {
            (Some(Answer::Lent(console)), Some(holder)) => {
                // Its lines from here on are read when they come.
                consoled.set_nonblocking(true).map_err(failed)?;
                let mut borrowed = Borrowed::over(who, consoled, console, Path::new(STANDS));
                borrowed.early = rest.to_vec();
                Ok((borrowed, holder))
            }
            (Some(Answer::Busy), _) => Err(Unlent::Busy),
            (Some(Answer::Refused), _) => Err(Unlent::Refused),
            (Some(Answer::Failed), _) => Err(Unlent::Failed),
            _ => Err(Unlent::Other(format!("consoled answered `{answer}`"))),
        }
    }

    /// As [`Borrowed::ask`], for a borrower that takes the place of one that
    /// ended a moment ago: the screens may still be on their way back from
    /// that one, and are asked for until they are.
    ///
    /// # Errors
    ///
    /// Why the screens were not lent.
    pub fn ask_after_another(who: &'static str) -> Result<(Borrowed, OwnedFd), Unlent> {
        once_given_back(GIVEN_BACK_WITHIN, ASKS_EVERY, || Borrowed::ask(who))
    }

    /// No loan: the screens of a screen session come from sessiond
    /// over its holder, so there is no consoled to hear, to write to
    /// or to ask again. Every call on it does nothing until something
    /// reads the session's screens ([`Borrowed::read_over`]).
    pub fn none() -> Borrowed {
        Borrowed {
            who: "desktop",
            consoled: None,
            console: 0,
            line: Vec::new(),
            early: Vec::new(),
            readers: Readers::default(),
            screen: None,
            out: Out::default(),
            stands: PathBuf::new(),
            asking: None,
            retry: Retry::none(),
        }
    }

    /// The loan of borrower `who` that stands in `console`, over the
    /// connection `consoled`, which asks at `stands` to stand there
    /// again.
    fn over(who: &'static str, consoled: UnixStream, console: u32, stands: &Path) -> Borrowed {
        Borrowed {
            who,
            consoled: Some(consoled),
            console,
            line: Vec::new(),
            early: Vec::new(),
            readers: Readers::default(),
            screen: None,
            out: Out::default(),
            stands: stands.to_owned(),
            asking: None,
            retry: Retry::none(),
        }
    }

    /// Something reads the screens of the session to the person, over the
    /// connection `end` that sessiond handed over, in the place of one it
    /// handed over before.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with; nothing reads then.
    pub fn read_over(&mut self, end: OwnedFd) -> io::Result<()> {
        *self = Borrowed::none();
        let sessiond = UnixStream::from(end);
        sessiond.set_nonblocking(true)?;
        self.consoled = Some(sessiond);
        Ok(())
    }

    /// Whether this is a loan of consoled's, with a console the borrower
    /// stands in, and not a session's connection to sessiond.
    fn is_loan(&self) -> bool {
        self.console != 0
    }

    /// Whether consoled told something with its answer that is not
    /// heard yet: there is no need to wait for it to write.
    pub fn told_early(&self) -> bool {
        !self.early.is_empty()
    }

    /// The connection, to wait on: it is readable when consoled wrote a
    /// line, answered, or ended.
    pub fn consoled(&self) -> Option<BorrowedFd<'_>> {
        self.consoled.as_ref().or(self.asking.as_ref()).map(AsFd::as_fd)
    }

    /// Whether something waits to be written to consoled: the
    /// connection is then to be waited on until it takes more
    /// ([`Borrowed::write`]).
    pub fn writes(&self) -> bool {
        self.consoled.is_some() && !self.out.waits.is_empty()
    }

    /// Writes what waits for consoled, as much as it takes now. A
    /// consoled that cannot be written to is found gone when it is
    /// next heard.
    pub fn write(&mut self) {
        let Some(consoled) = &self.consoled else { return };
        if self.out.write(consoled).is_err() {
            self.out = Out::default();
        }
    }

    /// Has `speech`, which the borrower's screen reader asked for, said
    /// to the person, if readerd listens: at once and in the place of
    /// the speech that waits if it is not plain.
    pub fn say(&mut self, speech: Speech) {
        if !self.readers.speech || self.consoled.is_none() {
            return;
        }
        let kind = match speech {
            Speech::Faster | Speech::Slower => Kind::Rate,
            Speech::Say(_) => Kind::Speech,
            // What stops the speech or replaces it leaves at most the
            // line written in part to wait before it.
            Speech::Now(_) | Speech::Stop => {
                self.out.drop_all(Kind::Speech);
                Kind::Speech
            }
        };
        let waiting = self.out.waits.iter().filter(|(waits, _)| *waits == kind).count();
        if waiting < SPEECH_MOST {
            self.out.waits.push_back((kind, Ask::Speech(speech).line().into_bytes()));
        }
        self.write();
    }

    /// Has `screen`, the text screen of the borrower's screen reader,
    /// show on the braille display, in the place of a screen that
    /// waits. With no display connected it is kept for one that is
    /// connected later.
    pub fn show(&mut self, screen: &Screen) {
        if !self.readers.any() {
            return;
        }
        self.screen = Some(screen.clone());
        self.show_kept();
    }

    /// Has the text screen that is kept show on the braille display, if
    /// one is connected.
    fn show_kept(&mut self) {
        let Some(screen) = &self.screen else { return };
        if !self.readers.braille || self.consoled.is_none() {
            return;
        }
        let mut lines = Ask::Braille(screen.shape).line().into_bytes();
        for row in &screen.rows {
            lines.extend(Ask::Row(row.clone()).line().into_bytes());
        }
        self.out.drop_all(Kind::Screen);
        self.out.waits.push_back((Kind::Screen, lines));
        self.write();
    }

    /// When consoled is next asked to let the borrower stand in its
    /// console again, on the monotonic clock, while the connection is
    /// gone.
    pub fn due(&self) -> Option<u64> {
        self.retry.due()
    }

    /// Asks consoled to let the borrower stand in its console again, if
    /// that is due at `now_ns`. `holder` gives a descriptor of the
    /// borrower's holder of the screens for consoled to lend them to
    /// ([`lendable`]). The answer is read when it comes
    /// ([`Borrowed::hear`]).
    pub fn stand_again(&mut self, now_ns: u64, holder: impl FnOnce() -> io::Result<OwnedFd>) {
        if !self.retry.is_due(now_ns) {
            return;
        }
        let asked = holder().and_then(|holder| {
            let consoled = net::connect_now(&self.stands)?;
            let line = Stands(self.console).line();
            net::send_with_fds(&consoled, line.as_bytes(), &[holder.as_fd()])?;
            Ok(consoled)
        });
        match asked {
            Ok(consoled) => {
                self.asking = Some(consoled);
                self.retry.tried();
            }
            // Not there yet, or not one that hears this.
            Err(_) => self.retry.failed(now_ns),
        }
    }

    /// Reads consoled's answer to [`Borrowed::stand_again`], at
    /// `now_ns`. Returns what it wrote after an answer that lets the
    /// borrower stand, which is the loan's connection from then on.
    fn answered(&mut self, now_ns: u64) -> Vec<u8> {
        let Some(mut asking) = self.asking.take() else { return Vec::new() };
        let mut bytes = [0u8; 4 * LINE_MAX];
        let read = match asking.read(&mut bytes) {
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                self.asking = Some(asking);
                return Vec::new();
            }
            // It ended before it answered.
            Err(_) => 0,
            Ok(read) => read,
        };
        let (answer, rest) = answer_and_rest(&bytes[..read]);
        if Stands::parse(answer) == Some(Stands(self.console)) {
            eprintln!("{}: consoled lets it stand in console {} again", self.who, self.console);
            (self.consoled, self.retry) = (Some(asking), Retry::none());
            return rest.to_vec();
        }
        if Answer::parse(answer) == Some(Answer::Refused) {
            eprintln!(
                "{}: consoled does not let it stand in console {} again: the consoles show \
                 when it ends",
                self.who, self.console
            );
            self.retry = Retry::none();
        } else {
            // Another program stands in a console, or this consoled
            // ended too.
            self.retry.failed(now_ns);
        }
        Vec::new()
    }

    /// Reads what consoled wrote, at `now_ns`, and returns what it
    /// told.
    ///
    /// When consoled ended, or wrote what is no line of its, the
    /// connection is closed. The borrower keeps the screens, and the
    /// consoled that starts in its place stands under it
    /// (radix-display(2), STAND_UNDER), and is asked to let the borrower
    /// stand in its console again. The prompts of the consoled that
    /// ended are gone with it, so nothing is asked for.
    pub fn hear(&mut self, now_ns: u64) -> Vec<Told> {
        let mut after_answer = std::mem::take(&mut self.early);
        after_answer.extend(self.answered(now_ns));
        let Some(consoled) = &self.consoled else { return Vec::new() };
        let mut told = Vec::new();
        let mut ended = false;
        match loan::said(&mut self.line, &after_answer, LINE_MAX, Told::parse) {
            Some(said) => told.extend(said),
            None => ended = true,
        }
        let mut bytes = [0u8; 4 * LINE_MAX];
        for _ in 0..READS_MOST {
            if ended {
                break;
            }
            match (&*consoled).read(&mut bytes) {
                Ok(0) => ended = true,
                Ok(read) => match loan::said(&mut self.line, &bytes[..read], LINE_MAX, Told::parse)
                {
                    Some(said) => {
                        told.extend(said);
                        continue;
                    }
                    None => ended = true,
                },
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                Err(_) => ended = true,
            }
            break;
        }
        if ended {
            self.consoled = None;
            self.line.clear();
            self.out = Out::default();
            if self.is_loan() {
                eprintln!(
                    "{}: consoled is away: it keeps the screens, and asks to stand in console {} \
                     again",
                    self.who, self.console
                );
                self.retry = Retry::away(now_ns);
                told.push(Told::Prompt(None));
            }
            // What read the screens to the person was that consoled's
            // to pass things to.
            if self.readers.any() {
                told.push(Told::Reader(Readers::default()));
            }
        }
        for said in &told {
            if let Told::Reader(readers) = said {
                let connected = readers.braille && !self.readers.braille;
                self.readers = *readers;
                if !readers.any() {
                    // The reader ends with what read, and the next one
                    // sends a screen of its own.
                    self.screen = None;
                }
                if connected {
                    self.show_kept();
                }
            }
        }
        told
    }

    /// Whether the borrower is to give the screens back so that
    /// `console` shows, which this tells consoled. Not for the
    /// borrower's own console, and not while consoled is away: until one
    /// lets the borrower stand in its console again, none would lend
    /// the screens back.
    ///
    /// # Errors
    ///
    /// What write(2) fails with, but not for a consoled that takes no
    /// more now: the line is then written when it does.
    pub fn leaves_for(&mut self, console: u32) -> io::Result<bool> {
        let Some(consoled) = self.consoled.as_ref().filter(|_| console != self.console) else {
            return Ok(false);
        };
        // After the line that is written in part, and before the
        // speech that waits: the borrower is leaving.
        let line = (Kind::Console, Ask::Console(console).line().into_bytes());
        let after = usize::from(self.out.written > 0).min(self.out.waits.len());
        self.out.waits.insert(after, line);
        self.out.write(consoled)?;
        Ok(true)
    }

    /// Asks consoled for `ask`, which is not speech or a text screen:
    /// that the borrower's console show ([`Ask::Show`]), or that the
    /// machine power off or restart ([`Ask::Power`]). It goes before the
    /// speech that waits. Nothing is asked while consoled is away.
    /// Returns whether it was asked: false if consoled is away or its
    /// connection failed.
    #[must_use]
    pub fn tell(&mut self, ask: &Ask) -> bool {
        let Some(consoled) = &self.consoled else { return false };
        let line = (Kind::Console, ask.line().into_bytes());
        let after = usize::from(self.out.written > 0).min(self.out.waits.len());
        self.out.waits.insert(after, line);
        if self.out.write(consoled).is_err() {
            self.out = Out::default();
            return false;
        }
        true
    }

    /// What reads the screens to the person, as consoled last said.
    pub fn readers(&self) -> Readers {
        self.readers
    }
}

#[cfg(test)]
mod tests {
    use display::loan::Asked;

    use super::*;

    const PASSWORD: Told = Told::Prompt(Some(Asked::Password));
    const QUESTION: Told = Told::Prompt(Some(Asked::Question));
    const NOTHING: Told = Told::Prompt(None);

    /// A loan whose consoled is the other end returned, of a desktop
    /// that stands in console 2 and asks nowhere to stand there again.
    fn lent() -> (Borrowed, UnixStream) {
        lent_at(Path::new("/nowhere/stands"))
    }

    /// As [`lent`], of a desktop that asks at `stands`.
    fn lent_at(stands: &Path) -> (Borrowed, UnixStream) {
        let (ours, consoled) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (Borrowed::over("desktop", ours, 2, stands), consoled)
    }

    #[test]
    fn the_screens_that_are_on_their_way_back_are_asked_for_until_they_are_there() {
        let long = Duration::from_secs(60);
        let mut answers = vec![Ok("lent"), Err(Unlent::Busy), Err(Unlent::Busy)];
        let lent = once_given_back(long, Duration::ZERO, || answers.pop().unwrap());
        assert_eq!((lent, answers), (Ok("lent"), vec![]));
        // One that keeps them is asked no longer than the time it is given,
        // and an answer that will not change is taken at once.
        let mut asked = 0;
        for why in [Unlent::Busy, Unlent::Refused] {
            let within = if why == Unlent::Busy { Duration::ZERO } else { long };
            let refused = once_given_back(within, Duration::ZERO, || {
                asked += 1;
                Err::<(), _>(why.clone())
            });
            assert_eq!(refused, Err(why));
        }
        assert_eq!(asked, 2);
    }

    #[test]
    fn no_loan_hears_asks_and_writes_nothing() {
        let mut borrowed = Borrowed::none();
        assert_eq!(borrowed.hear(0), []);
        assert!(borrowed.consoled().is_none() && !borrowed.writes() && !borrowed.told_early());
        assert_eq!(borrowed.due(), None);
        assert!(!borrowed.leaves_for(3).unwrap());
        borrowed.stand_again(u64::MAX, || panic!("asks no consoled"));
        assert_eq!(borrowed.due(), None);
    }

    #[test]
    fn a_session_s_connection_is_read_over_and_its_end_asks_for_nothing() {
        let mut borrowed = Borrowed::none();
        // Nothing reads: what the reader has said goes nowhere.
        borrowed.say(Speech::Now("early".to_owned()));
        let (ours, mut sessiond) = UnixStream::pair().unwrap();
        borrowed.read_over(ours.into()).unwrap();
        sessiond.write_all(b"reader speech\n").unwrap();
        let speech = Readers { speech: true, braille: false };
        assert_eq!(borrowed.hear(0), [Told::Reader(speech)]);
        borrowed.say(Speech::Now("hello".to_owned()));
        let mut read = [0u8; 64];
        let count = sessiond.read(&mut read).unwrap();
        assert_eq!(&read[..count], b"now hello\n");
        // Another takes its place: what was told on the first is over.
        let (ours, second) = UnixStream::pair().unwrap();
        borrowed.read_over(ours.into()).unwrap();
        assert_eq!(borrowed.readers(), Readers::default());
        (&second).write_all(b"reader speech\n").unwrap();
        assert_eq!(borrowed.hear(0), [Told::Reader(speech)]);
        // sessiond hangs up: nothing reads, and nobody is asked again.
        drop(second);
        assert_eq!(borrowed.hear(500), [Told::Reader(Readers::default())]);
        assert!(borrowed.consoled().is_none());
        assert_eq!(borrowed.due(), None);
    }

    #[test]
    fn consoled_s_lines_are_heard_as_they_come_and_its_end_asks_for_nothing() {
        let (mut borrowed, mut consoled) = lent();
        assert_eq!(borrowed.hear(0), []);
        consoled.write_all(b"prompt password\npro").unwrap();
        assert_eq!(borrowed.hear(0), [PASSWORD]);
        consoled.write_all(b"mpt none\nprompt question\n").unwrap();
        assert_eq!(borrowed.hear(0), [NOTHING, QUESTION]);
        assert!(borrowed.consoled().is_some());
        assert_eq!(borrowed.due(), None);
        // consoled ended with a prompt waiting: the prompt went with it.
        drop(consoled);
        assert_eq!(borrowed.hear(500), [NOTHING]);
        assert!(borrowed.consoled().is_none());
        assert_eq!(borrowed.hear(600), []);
        assert!(!borrowed.leaves_for(3).unwrap());
        // It is asked a second later to let the desktop stand again.
        assert_eq!(borrowed.due(), Some(500 + SECOND));
    }

    #[test]
    fn a_consoled_that_writes_what_is_no_line_of_its_is_heard_no_more() {
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(b"prompt password\nlent 2\nprompt password\n").unwrap();
        assert_eq!(borrowed.hear(0), [NOTHING]);
        assert!(borrowed.consoled().is_none());
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(&[b'p'; LINE_MAX]).unwrap();
        assert_eq!(borrowed.hear(0), [NOTHING]);
        assert!(borrowed.consoled().is_none());
    }

    /// A consoled that listens in a folder of the test's own, which is
    /// gone with it.
    struct Consoled {
        folder: PathBuf,
        stands: std::os::unix::net::UnixListener,
    }

    impl Consoled {
        fn new(test: &str) -> Consoled {
            let folder =
                std::env::temp_dir().join(format!("windowd-stands-{}-{test}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            let stands = std::os::unix::net::UnixListener::bind(folder.join("stands")).unwrap();
            Consoled { folder, stands }
        }

        fn path(&self) -> PathBuf {
            self.folder.join("stands")
        }

        /// The program that asked, the line it wrote, and whether a
        /// descriptor came with it.
        fn asked(&self) -> (UnixStream, String, bool) {
            let (asker, _) = self.stands.accept().unwrap();
            let mut line = [0u8; LINE_MAX];
            let mut passed = Vec::new();
            let read = net::receive_with_fds(&asker, &mut line, &mut passed, 1).unwrap();
            (asker, String::from_utf8_lossy(&line[..read]).into_owned(), !passed.is_empty())
        }
    }

    impl Drop for Consoled {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// A descriptor in the place of one that names the holder.
    fn holder() -> io::Result<OwnedFd> {
        Ok(OwnedFd::from(UnixStream::pair()?.0))
    }

    /// Fails if `holder` is asked for: no try is due.
    fn no_holder() -> io::Result<OwnedFd> {
        panic!("consoled is asked when no try is due")
    }

    const SECOND: u64 = 1_000_000_000;

    #[test]
    fn the_desktop_stands_in_its_console_again_under_the_consoled_that_is_there() {
        let again = Consoled::new("again");
        let (mut borrowed, consoled) = lent_at(&again.path());
        drop(consoled);
        assert_eq!(borrowed.hear(0), [NOTHING]);
        // Not before the second is over.
        borrowed.stand_again(SECOND - 1, no_holder);
        borrowed.stand_again(SECOND, holder);
        let (mut asker, line, with_holder) = again.asked();
        assert_eq!((line.as_str(), with_holder), ("stands 2\n", true));
        // The answer is waited for, and nothing else is tried.
        assert!(borrowed.consoled().is_some());
        assert_eq!(borrowed.due(), None);
        assert_eq!(borrowed.hear(SECOND), []);
        assert!(!borrowed.leaves_for(3).unwrap());
        // It may, and a password is asked for at once.
        asker.write_all(b"stands 2\nprompt password\npro").unwrap();
        assert_eq!(borrowed.hear(2 * SECOND), [PASSWORD]);
        asker.write_all(b"mpt none\n").unwrap();
        assert_eq!(borrowed.hear(2 * SECOND), [NOTHING]);
        assert_eq!(borrowed.due(), None);
        // The connection is the loan's: the desktop leaves for a
        // console on it.
        assert!(borrowed.leaves_for(3).unwrap());
        let mut line = [0u8; LINE_MAX];
        let read = asker.read(&mut line).unwrap();
        assert_eq!(&line[..read], b"console 3\n");
        // And when this consoled ends too, the next is asked.
        drop(asker);
        assert_eq!(borrowed.hear(10 * SECOND), [NOTHING]);
        assert_eq!(borrowed.due(), Some(11 * SECOND));
    }

    #[test]
    fn a_consoled_that_is_away_or_busy_is_asked_ever_more_slowly_and_one_that_refuses_no_more() {
        let again = Consoled::new("busy");
        let (mut borrowed, consoled) = lent_at(&again.path());
        drop(consoled);
        borrowed.hear(0);
        // Another program stands in a console.
        borrowed.stand_again(SECOND, holder);
        let (mut asker, ..) = again.asked();
        asker.write_all(b"busy\n").unwrap();
        assert_eq!(borrowed.hear(SECOND), []);
        assert!(borrowed.consoled().is_none());
        assert_eq!(borrowed.due(), Some(3 * SECOND));
        // It ends before it answers.
        borrowed.stand_again(3 * SECOND, holder);
        drop(again.asked());
        assert_eq!(borrowed.hear(3 * SECOND), []);
        assert_eq!(borrowed.due(), Some(7 * SECOND));
        // It answers another console than the desktop's.
        borrowed.stand_again(7 * SECOND, holder);
        let (mut asker, ..) = again.asked();
        asker.write_all(b"stands 3\n").unwrap();
        assert_eq!(borrowed.hear(7 * SECOND), []);
        assert_eq!(borrowed.due(), Some(15 * SECOND));
        // No holder to name, and nothing listens.
        borrowed.stand_again(15 * SECOND, || Err(io::Error::other("no descriptor is left")));
        assert_eq!(borrowed.due(), Some(31 * SECOND));
        let path = again.path();
        drop(again);
        borrowed.stand_again(31 * SECOND, holder);
        assert_eq!(borrowed.due(), Some(63 * SECOND));
        // It refuses: that is its last word.
        let refuses = Consoled {
            folder: path.parent().unwrap().to_owned(),
            stands: {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::os::unix::net::UnixListener::bind(&path).unwrap()
            },
        };
        borrowed.stand_again(63 * SECOND, holder);
        let (mut asker, ..) = refuses.asked();
        asker.write_all(b"refused\n").unwrap();
        assert_eq!(borrowed.hear(63 * SECOND), []);
        assert_eq!(borrowed.due(), None);
        assert!(borrowed.consoled().is_none());
    }

    #[test]
    fn the_desktop_says_which_console_it_leaves_for_but_not_its_own() {
        let (mut borrowed, mut consoled) = lent();
        assert!(!borrowed.leaves_for(2).unwrap());
        assert!(borrowed.leaves_for(3).unwrap());
        let mut line = [0u8; LINE_MAX];
        let read = consoled.read(&mut line).unwrap();
        assert_eq!(Ask::parse(str::from_utf8(&line[..read]).unwrap()), Some(Ask::Console(3)));
    }

    /// What both read the screens to the person.
    const BOTH: Readers = Readers { speech: true, braille: true };

    /// What consoled has to read now, as the borrower's lines.
    fn asked(mut consoled: &UnixStream) -> Vec<Ask> {
        consoled.set_nonblocking(true).unwrap();
        let mut bytes = Vec::new();
        let mut some = [0u8; 4096];
        loop {
            match consoled.read(&mut some) {
                Ok(0) | Err(_) => break,
                Ok(read) => bytes.extend_from_slice(&some[..read]),
            }
        }
        let lines = str::from_utf8(&bytes).unwrap().lines();
        lines.map(|line| Ask::parse(line).expect("no line of a borrower's")).collect()
    }

    /// A text screen of one row, `row`.
    fn screen(row: &str) -> Screen {
        Screen::of(&[row.to_owned()], 0, 0)
    }

    fn say(words: &str) -> Speech {
        Speech::Say(words.to_owned())
    }

    #[test]
    fn nothing_of_the_reader_s_is_written_until_consoled_says_that_something_reads() {
        let (mut borrowed, mut consoled) = lent();
        borrowed.say(say("early"));
        borrowed.show(&screen("early"));
        assert!(!borrowed.writes());
        assert_eq!(asked(&consoled), []);
        // readerd listens, and no braille display is there.
        let speech = Readers { speech: true, braille: false };
        consoled.write_all(Told::Reader(speech).line().as_bytes()).unwrap();
        assert_eq!(borrowed.hear(0), [Told::Reader(speech)]);
        borrowed.say(say("Notes, window"));
        borrowed.say(Speech::Faster);
        borrowed.show(&screen("Notes"));
        assert_eq!(asked(&consoled), [say("Notes, window"), Speech::Faster].map(Ask::Speech));
        // A display is connected, and readerd is gone: the display is
        // shown the screen the reader sent before it was there, which
        // the reader does not send again.
        let braille = Readers { speech: false, braille: true };
        consoled.write_all(Told::Reader(braille).line().as_bytes()).unwrap();
        assert_eq!(borrowed.hear(0), [Told::Reader(braille)]);
        let notes = [Ask::Braille(screen("Notes").shape), Ask::Row("Notes".into())];
        assert_eq!(asked(&consoled), notes);
        borrowed.say(say("unheard"));
        borrowed.show(&screen("Mail"));
        assert_eq!(asked(&consoled), [Ask::Braille(screen("Mail").shape), Ask::Row("Mail".into())]);
    }

    #[test]
    fn what_consoled_tells_with_its_answer_is_heard_without_waiting_for_more() {
        let speech = Readers { speech: true, braille: false };
        let came = format!("{}{}", Answer::Lent(1).line(), Told::Reader(speech).line());
        let (answer, rest) = answer_and_rest(came.as_bytes());
        assert_eq!(Answer::parse(answer), Some(Answer::Lent(1)));
        let (mut borrowed, _consoled) = lent();
        borrowed.early = rest.to_vec();
        assert!(borrowed.told_early());
        assert_eq!(borrowed.hear(0), [Told::Reader(speech)]);
        assert!(!borrowed.told_early());
        // An answer that did not come whole is none.
        assert_eq!(answer_and_rest(b"lent"), ("", &[][..]));
    }

    #[test]
    fn a_screen_is_not_kept_past_what_read_it() {
        let (mut borrowed, mut consoled) = lent();
        let speech = Readers { speech: true, braille: false };
        consoled.write_all(Told::Reader(speech).line().as_bytes()).unwrap();
        borrowed.hear(0);
        borrowed.show(&screen("Notes"));
        // Nothing reads: the reader is ended, and its screen is no
        // longer what the desktop shows.
        consoled.write_all(Told::Reader(Readers::default()).line().as_bytes()).unwrap();
        borrowed.hear(0);
        consoled.write_all(Told::Reader(BOTH).line().as_bytes()).unwrap();
        assert_eq!(borrowed.hear(0), [Told::Reader(BOTH)]);
        assert_eq!(asked(&consoled), []);
        // The same display, told of again, is not sent the screen twice.
        borrowed.show(&screen("Mail"));
        let mail = [Ask::Braille(screen("Mail").shape), Ask::Row("Mail".into())];
        assert_eq!(asked(&consoled), mail);
        consoled.write_all(Told::Reader(BOTH).line().as_bytes()).unwrap();
        borrowed.hear(0);
        assert_eq!(asked(&consoled), []);
    }

    #[test]
    fn a_line_written_in_part_is_not_dropped_with_the_others_of_its_kind() {
        let waits = || {
            let kinds = [Kind::Speech, Kind::Screen, Kind::Speech, Kind::Rate, Kind::Console];
            kinds.into_iter().map(|kind| (kind, b"line\n".to_vec())).collect()
        };
        let kinds = |out: &Out| out.waits.iter().map(|(kind, _)| *kind).collect::<Vec<Kind>>();
        // consoled has read the beginning of the first line.
        let mut out = Out { waits: waits(), written: 2 };
        out.drop_all(Kind::Speech);
        assert_eq!(kinds(&out), [Kind::Speech, Kind::Screen, Kind::Rate, Kind::Console]);
        out.drop_all(Kind::Screen);
        assert_eq!(kinds(&out), [Kind::Speech, Kind::Rate, Kind::Console]);
        // It has read nothing of it.
        let mut out = Out { waits: waits(), written: 0 };
        out.drop_all(Kind::Speech);
        assert_eq!(kinds(&out), [Kind::Screen, Kind::Rate, Kind::Console]);
    }

    /// Has `borrowed` say lines until consoled, which reads nothing,
    /// takes no more: long ones, and then short ones, as where a line
    /// goes in whole or not at all a short one may fit where a long one
    /// does not. Returns those consoled is to read: the ones written
    /// whole, and the last if a part of it was written. That one waits
    /// then, or one that waits whole and is dropped with the speech that
    /// waits.
    fn fill(borrowed: &mut Borrowed) -> Vec<Ask> {
        let mut said = Vec::new();
        for words in ["word ".repeat(700), "a".to_owned()] {
            borrowed.out.drop_all(Kind::Speech);
            while !borrowed.writes() {
                borrowed.say(say(&words));
                said.push(Ask::parse(&Ask::Speech(say(&words)).line()).unwrap());
                assert!(said.len() < 20_000, "the connection never filled");
            }
            if borrowed.out.written == 0 {
                said.pop();
            }
        }
        said
    }

    #[test]
    fn what_consoled_does_not_take_waits_and_the_newest_takes_the_place_of_what_waited() {
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(Told::Reader(BOTH).line().as_bytes()).unwrap();
        borrowed.hear(0);
        let said = fill(&mut borrowed);
        borrowed.say(say("waits"));
        borrowed.show(&screen("first"));
        borrowed.say(Speech::Slower);
        // Words said at once take the place of the speech that waits,
        // but not of a change of the voice's rate, and a screen that of
        // the screen that waits.
        borrowed.say(Speech::Now("newest".to_owned()));
        borrowed.show(&screen("second"));
        borrowed.say(say("after"));
        // The console the desktop leaves for goes before them all.
        assert!(borrowed.leaves_for(3).unwrap());
        let mut read = Vec::new();
        while borrowed.writes() {
            read.extend(asked(&consoled));
            borrowed.write();
        }
        read.extend(asked(&consoled));
        assert_eq!(read[..said.len()], said);
        let rest = [
            Ask::Console(3),
            Ask::Speech(Speech::Slower),
            Ask::Speech(Speech::Now("newest".to_owned())),
            Ask::Braille(screen("second").shape),
            Ask::Row("second".into()),
            Ask::Speech(say("after")),
        ];
        assert_eq!(read[said.len()..], rest);
    }

    #[test]
    fn of_plain_speech_that_piles_up_no_more_than_may_wait_is_kept() {
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(Told::Reader(BOTH).line().as_bytes()).unwrap();
        borrowed.hear(0);
        fill(&mut borrowed);
        for _ in 0..2 * SPEECH_MOST {
            borrowed.say(say("more"));
            borrowed.say(Speech::Faster);
        }
        let waiting = |borrowed: &Borrowed, kind: Kind| {
            borrowed.out.waits.iter().filter(|(waits, _)| *waits == kind).count()
        };
        assert_eq!(waiting(&borrowed, Kind::Speech), SPEECH_MOST);
        assert_eq!(waiting(&borrowed, Kind::Rate), SPEECH_MOST);
        // A stop is never dropped, and takes the place of the speech
        // that waits whole.
        borrowed.say(Speech::Stop);
        assert_eq!(waiting(&borrowed, Kind::Speech), 1 + usize::from(borrowed.out.written > 0));
        assert_eq!(borrowed.out.waits.back(), Some(&(Kind::Speech, b"stop\n".to_vec())));
        assert_eq!(waiting(&borrowed, Kind::Rate), SPEECH_MOST);
    }

    #[test]
    fn when_consoled_ends_nothing_reads_and_what_waited_for_it_is_dropped() {
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(Told::Reader(BOTH).line().as_bytes()).unwrap();
        assert_eq!(borrowed.hear(0), [Told::Reader(BOTH)]);
        fill(&mut borrowed);
        drop(consoled);
        assert_eq!(borrowed.hear(0), [NOTHING, Told::Reader(Readers::default())]);
        assert!(!borrowed.writes());
        borrowed.say(say("unheard"));
        borrowed.show(&screen("unseen"));
        assert!(borrowed.out.waits.is_empty());
    }
}
