// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle develop --news`: a run of an app, followed and written down as
//! lines of news (`dkv::develop::News`) for `dukovo` on the developer's
//! computer, usually at the other end of an SSH connection. The pieces of a
//! trace (`--trace`) come between the lines as its runner says them.
//!
//! The run is a `bundle run` of its own, whose standard output and error are
//! pipes of this program's and which writes what happens to the app (it runs,
//! it ended and why) to a third (`--news-to`). What the app itself writes can
//! so never pass for news: it is always the text of a line.
//!
//! The run ends before this program does. When that is asked to end, or
//! nobody reads the news any more, the run is sent SIGTERM, and what is left
//! of it [`STOP_TIME`] later is killed. SIGUSR1 is handed on to it, which
//! tells an app that its words and pictures are others.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, OwnedFd, RawFd};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use dkv::develop::{News, Said, Told, between_lines};
use sysapi::numbered;
use sysapi::poll::{PollFd, poll};

use super::end;

/// How long the run has to end once it was asked to: what a runner gives the
/// app, five seconds, and one more to say how it ended.
const STOP_TIME: Duration = Duration::from_secs(6);
/// How long what the app wrote last is waited for once it ended: a program it
/// left behind may hold its output for good.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// How often it is looked at whether a run ended whose news ended or that was
/// asked to end. A command that runs with the person's access has no runner
/// that says so.
const LOOK: Duration = Duration::from_millis(100);
/// The most read at once of what the app writes. Every byte of it may take
/// six in a line of news, which is well within the longest there is
/// (`dkv::develop::LINE_MOST`).
const READ_MOST: usize = 16 << 10;
/// The most read at once of the news, where a trace comes in larger pieces: as
/// much as a pipe holds.
const NEWS_MOST: usize = 64 << 10;
/// How much of the end of its standard error is kept for a panic's message.
const ERROR_KEPT: usize = 16 << 10;

/// Which of the run's pipes one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pipe {
    News,
    Out,
    Err,
}

const PIPES: [Pipe; 3] = [Pipe::News, Pipe::Out, Pipe::Err];

/// Runs the command that `start` makes, which writes its news to the
/// descriptor `start` is given, and writes all that comes of it to `to`,
/// until it ended: its exit status. `sent` gives the numbers of the signals
/// this program was sent. SIGUSR1 is the run's, and any other has it stopped
/// first. `asks` has the permissions the app asks for.
///
/// # Errors
///
/// When it cannot be started, or followed.
pub(super) fn follow(
    start: impl FnOnce(RawFd) -> Command,
    asks: Vec<String>,
    sent: impl AsFd,
    to: &File,
) -> io::Result<i32> {
    let (news, its_end) = sysapi::fd::pipe()?;
    let number = numbered::keep(its_end);
    numbered::set_close_on_exec(number, false)?;
    let spawned = start(number).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    numbered::close(number)?;
    let mut run = spawned?;
    let out = run.stdout.take().map(OwnedFd::from);
    let err = run.stderr.take().map(OwnedFd::from);
    let mut following = Following {
        run,
        asks,
        to,
        is_read: true,
        pipes: [Some(news), out, err],
        told: Told::default(),
        texts: [Text::default(), Text::default()],
        error: String::new(),
        end: None,
        stopped: false,
        kill_at: None,
    };
    let status = following.until_it_ends(sent.as_fd());
    if status.is_err() {
        // Nothing follows it any more.
        let _ = following.run.kill();
        let _ = following.run.wait();
    }
    Ok(following.last_news(status?))
}

/// A run that is followed.
struct Following<'a> {
    run: Child,
    /// The permissions the app asks for.
    asks: Vec<String>,
    to: &'a File,
    /// Whether somebody reads `to` still, as far as is known.
    is_read: bool,
    /// The pipes of [`PIPES`], each until its end.
    pipes: [Option<OwnedFd>; 3],
    /// What came of the news.
    told: Told,
    /// What came of its output and its error.
    texts: [Text; 2],
    /// The end of its standard error.
    error: String,
    /// What its runner said of its end.
    end: Option<News>,
    /// It was asked to end.
    stopped: bool,
    /// When it is killed.
    kill_at: Option<Instant>,
}

impl Following<'_> {
    /// Follows it until it ended and all it wrote was read.
    fn until_it_ends(&mut self, sent: std::os::fd::BorrowedFd<'_>) -> io::Result<ExitStatus> {
        let mut ended: Option<(ExitStatus, Instant)> = None;
        loop {
            if ended.is_none() && self.is_looked_at() {
                ended = self.run.try_wait()?.map(|status| (status, Instant::now() + LAST_WORDS));
            }
            if let Some((status, until)) = ended
                && (self.pipes.iter().all(Option::is_none) || Instant::now() >= until)
            {
                return Ok(status);
            }
            if self.kill_at.is_some_and(|at| Instant::now() >= at) {
                self.kill_at = None;
                self.run.kill()?;
            }
            let looks = self.is_looked_at().then_some(LOOK);
            let left = self.kill_at.map(|at| at.saturating_duration_since(Instant::now()));
            let time = looks.into_iter().chain(left).min();
            let (ready, asked) = self.wait(sent, time)?;
            for pipe in ready {
                self.read(pipe)?;
            }
            if asked || !self.is_read {
                self.stop();
            }
        }
    }

    /// Whether it is looked at every [`LOOK`] whether the run ended. Its news
    /// ends as it does, so until then there is no need; one that was asked to
    /// end is waited for whatever holds its news.
    fn is_looked_at(&self) -> bool {
        self.stopped || self.pipe(Pipe::News).is_none()
    }

    fn pipe(&self, pipe: Pipe) -> Option<&OwnedFd> {
        self.pipes[pipe as usize].as_ref()
    }

    /// Waits for `time` at most: the pipes with something to read, and
    /// whether the run is to stop, as `sent` says or as nobody reads the
    /// news any more.
    fn wait(
        &mut self,
        sent: std::os::fd::BorrowedFd<'_>,
        time: Option<Duration>,
    ) -> io::Result<(Vec<Pipe>, bool)> {
        let readable =
            |pipe: Pipe| PollFd::optional(self.pipe(pipe).map(|fd| fd.as_fd()), libc::POLLIN);
        let [news, out, err] = PIPES.map(readable);
        // Of the other end of the news, only that it is gone.
        let reader = PollFd::optional(self.is_read.then(|| self.to.as_fd()), 0);
        let mut fds = [news, out, err, PollFd::new(sent, libc::POLLIN), reader];
        match poll(&mut fds, time) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok((Vec::new(), false)),
            done => done?,
        };
        let [.., mut asked, gone] = fds.each_ref().map(|fd| fd.revents() != 0);
        let ready = PIPES.into_iter().zip(&fds).filter(|(_, fd)| fd.revents() != 0);
        let ready = ready.map(|(pipe, _)| pipe).collect();
        if gone {
            self.is_read = false;
        }
        if asked {
            let mut signals = [0; 16];
            let read = sysapi::fd::read(sent, &mut signals)?;
            let is_for_it = |&&signal: &&u8| i32::from(signal) == libc::SIGUSR1;
            let for_it = signals[..read].iter().filter(is_for_it).count();
            if for_it > 0 {
                self.signal(libc::SIGUSR1);
            }
            asked = for_it < read;
        }
        Ok((ready, asked))
    }

    /// Reads what `pipe` has, once, and says it.
    fn read(&mut self, pipe: Pipe) -> io::Result<()> {
        let Some(from) = self.pipe(pipe) else { return Ok(()) };
        let mut buffer = vec![0u8; if pipe == Pipe::News { NEWS_MOST } else { READ_MOST }];
        let read = match sysapi::fd::read(from, &mut buffer) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok(()),
            read => read?,
        };
        if read == 0 {
            self.pipes[pipe as usize] = None;
        }
        let bytes = &buffer[..read];
        match pipe {
            Pipe::News => self.hear(bytes),
            Pipe::Out => {
                let text = self.texts[0].take(bytes);
                if !text.is_empty() {
                    self.say(&News::Out { text });
                }
            }
            Pipe::Err => {
                let text = self.texts[1].take(bytes);
                if !text.is_empty() {
                    keep_end(&mut self.error, &text, ERROR_KEPT);
                    self.say(&News::Err { text });
                }
            }
        }
        Ok(())
    }

    /// Takes in `bytes` of the news of its runner: what it says of the end
    /// is kept, as the end is said last.
    fn hear(&mut self, bytes: &[u8]) {
        let mut told = std::mem::take(&mut self.told);
        told.take(bytes, |said| match said {
            Said::Line(line) => {
                if let Some(news) = std::str::from_utf8(line).ok().and_then(News::read) {
                    self.heard(news);
                }
            }
            Said::Trace(piece) => {
                // The rest of a trace comes after the app has ended, and may
                // take a while. While it comes, the run has the time.
                if self.kill_at.is_some() {
                    self.kill_at = Some(Instant::now() + STOP_TIME);
                }
                self.write(&between_lines(piece));
            }
        });
        self.told = told;
    }

    /// The runner says `news`.
    fn heard(&mut self, news: News) {
        match news {
            News::Ended { .. } => self.end = Some(news),
            News::Started { id, name, version, .. } => {
                let process = Some(std::process::id());
                self.say(&News::Started { id, name, version, process });
            }
            news => self.say(&news),
        }
    }

    fn say(&mut self, news: &News) {
        self.write(format!("{}\n", news.line()).as_bytes());
    }

    /// Writes `bytes`, as long as somebody reads them.
    fn write(&mut self, bytes: &[u8]) {
        if self.is_read && self.to.write_all(bytes).is_err() {
            self.is_read = false;
        }
    }

    /// Asks the run to end, once.
    fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.kill_at = Some(Instant::now() + STOP_TIME);
        self.signal(libc::SIGTERM);
    }

    /// Sends the run `signal`.
    fn signal(&mut self, signal: libc::c_int) {
        // One that was waited for has its number no more.
        if let (Ok(None), Ok(number)) = (self.run.try_wait(), i32::try_from(self.run.id())) {
            let _ = sysapi::process::kill(number, signal);
        }
    }

    /// Says how it ended with `status`: its exit status as a shell has it.
    fn last_news(&mut self, status: ExitStatus) -> i32 {
        let code = status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0));
        // Nobody saw which of its permissions it used, so all of them count
        // as used.
        let unseen = (Vec::new(), std::mem::take(&mut self.asks));
        let of_itself = || end::of(code, self.run.id().into(), unseen);
        let said = self.end.take().unwrap_or_else(of_itself);
        let news = end::last(code, said, &self.error, self.stopped);
        self.say(&news);
        code
    }
}

/// Text that comes in pieces, which may end within a character.
#[derive(Debug, Default)]
struct Text(Vec<u8>);

impl Text {
    /// The text of what came before and is not said yet, and of `bytes`: up
    /// to a character that is not whole, or with nothing in `bytes`, all.
    fn take(&mut self, bytes: &[u8]) -> String {
        self.0.extend_from_slice(bytes);
        let whole = if bytes.is_empty() { self.0.len() } else { whole_of(&self.0) };
        let rest = self.0.split_off(whole);
        let text = std::mem::replace(&mut self.0, rest);
        String::from_utf8_lossy(&text).into_owned()
    }
}

/// How many of `bytes` come before a character at their end that may go on in
/// what comes next.
fn whole_of(bytes: &[u8]) -> usize {
    // A character has at most four bytes, so one that is not whole at most
    // three, and its first says how many there are.
    for back in 1..=bytes.len().min(3) {
        let at = bytes.len() - back;
        let length = match bytes[at] {
            0x80..=0xbf => continue,
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf7 => 4,
            _ => 1,
        };
        return if length > back { at } else { bytes.len() };
    }
    bytes.len()
}

/// Adds `text` to `kept`, of which at most the last `most` bytes stay.
fn keep_end(kept: &mut String, text: &str, most: usize) {
    kept.push_str(text);
    let over = kept.len().saturating_sub(most);
    kept.drain(..kept.ceil_char_boundary(over));
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, Read};

    use super::*;

    /// The news of a run of the shell program `script`, in which `$news` is
    /// where its runner writes, and its exit status. `during` has the pipe
    /// that stops it and the other end of the news.
    fn news_of(
        script: &str,
        during: impl FnOnce(OwnedFd, File) -> Vec<News> + Send + 'static,
    ) -> (Vec<News>, i32) {
        let start = |number: RawFd| {
            let mut command = Command::new("sh");
            command.args(["-c", script]).env("news", format!("/proc/self/fd/{number}"));
            command
        };
        news_of_start(start, during)
    }

    /// As [`news_of`], of the run that `start` makes.
    fn news_of_start(
        start: impl FnOnce(RawFd) -> Command,
        during: impl FnOnce(OwnedFd, File) -> Vec<News> + Send + 'static,
    ) -> (Vec<News>, i32) {
        let (reads, writes) = sysapi::fd::pipe().unwrap();
        let (sent, asks) = sysapi::fd::pipe().unwrap();
        let reader = std::thread::spawn(move || during(asks, File::from(reads)));
        let to = File::from(writes);
        let asks = vec!["runs-with-your-access".into()];
        let code = follow(start, asks, &sent, &to).unwrap();
        drop(to);
        (reader.join().unwrap(), code)
    }

    /// All the news there is until its end.
    fn all(asks: OwnedFd, mut from: File) -> Vec<News> {
        let mut text = String::new();
        from.read_to_string(&mut text).unwrap();
        drop(asks);
        text.lines().map(|line| News::read(line).expect("nothing but news is written")).collect()
    }

    fn text_of(news: &[News], error: bool) -> String {
        let text = news.iter().filter_map(|news| match news {
            News::Out { text } if !error => Some(text.as_str()),
            News::Err { text } if error => Some(text.as_str()),
            _ => None,
        });
        text.collect()
    }

    fn end_of(news: &[News]) -> (i32, Option<&str>) {
        match news.last() {
            Some(News::Ended { code, why, .. }) => (*code, why.as_deref()),
            other => panic!("the end is said last: {other:?}"),
        }
    }

    #[test]
    fn what_a_run_does_is_written_as_news_and_nothing_else_is() {
        let script = r#"
            echo '{"kind":"started","id":"org.example.notes.dev","name":"Notes","version":"1.2.0"}' >$news
            echo '{"kind":"ended","code":0,"why":null,"frames":[],"refused":[2],"used":["display"]}' >$news
            echo 'not news' >$news
            printf '{"kind":"started","id":"x","name":"x","version":"x"}\n\303'
            sleep 0.1; printf '\251\n'
            echo oh >&2
            exit 3"#;
        let (news, code) = news_of(script, all);
        assert_eq!(code, 3);
        let started = news.iter().filter(|news| matches!(news, News::Started { .. })).count();
        assert_eq!(started, 1, "what the app writes is no news: {news:?}");
        assert!(text_of(&news, false).ends_with("}\n\u{e9}\n"), "{news:?}");
        assert_eq!(text_of(&news, true), "oh\n");
        assert_eq!(end_of(&news), (3, None));
        let News::Ended { refused, used, .. } = news.last().unwrap() else { unreachable!() };
        assert_eq!((refused.as_slice(), used.len()), (&[2][..], 1), "its runner's word is kept");
    }

    #[test]
    fn a_panic_is_why_a_run_ended() {
        let script = "printf \"thread 'main' (3) panicked at src/main.rs:4:9:\\nno disk\\n\" >&2; \
                      exit 101";
        let (news, code) = news_of(script, all);
        assert_eq!(code, 101);
        assert_eq!(end_of(&news), (101, Some("panicked at src/main.rs:4:9: no disk")));
        // It has no runner, which would say what it used.
        let News::Ended { refused, used, .. } = news.last().unwrap() else { unreachable!() };
        assert_eq!((refused.len(), used.as_slice()), (0, &["runs-with-your-access".into()][..]));
    }

    #[test]
    fn a_run_that_is_stopped_ends_before_it_is_said_to() {
        let script = "trap 'echo bye; exit 0' TERM; echo ready; while :; do sleep 0.05; done";
        let (news, code) = news_of(script, |asks, mut from| {
            let mut first = [0; 1];
            from.read_exact(&mut first).unwrap();
            sysapi::fd::write(&asks, &[libc::SIGINT as u8]).unwrap();
            let mut rest = String::from("{");
            from.read_to_string(&mut rest).unwrap();
            rest.lines().map(|line| News::read(line).unwrap()).collect()
        });
        assert_eq!(code, 0);
        assert_eq!(text_of(&news, false), "ready\nbye\n");
        assert_eq!(end_of(&news), (0, None));
    }

    #[test]
    fn a_run_is_handed_the_signal_that_its_words_are_others_and_goes_on() {
        let script = r#"
            trap 'echo again' USR1; trap 'echo bye; exit 0' TERM
            echo '{"kind":"started","id":"org.example.notes.dev","name":"Notes","version":"1.2.0"}' >$news
            while :; do sleep 0.05; done"#;
        let (news, code) = news_of(script, |asks, from| {
            let mut lines = std::io::BufReader::new(from).lines().map(Result::unwrap);
            let mut news = vec![News::read(&lines.next().unwrap()).unwrap()];
            for signal in [libc::SIGUSR1, libc::SIGTERM] {
                sysapi::fd::write(&asks, &[signal as u8]).unwrap();
                news.push(News::read(&lines.next().unwrap()).unwrap());
            }
            news.extend(lines.map(|line| News::read(&line).unwrap()));
            news
        });
        assert_eq!(code, 0);
        let News::Started { process, .. } = news[0] else { panic!("{news:?}") };
        assert_eq!(process, Some(std::process::id()), "who is sent the signal");
        assert_eq!(text_of(&news, false), "again\nbye\n");
    }

    #[test]
    fn a_run_is_stopped_when_nobody_reads_its_news() {
        let script = "trap 'exit 5' TERM; echo ready; while :; do sleep 0.05; done";
        let (_, code) = news_of(script, |_, mut from| {
            from.read_exact(&mut [0; 1]).unwrap();
            Vec::new()
        });
        assert_eq!(code, 5);
    }

    #[test]
    fn a_program_left_behind_does_not_hold_the_end_back() {
        let started = Instant::now();
        // As `bundle run`, which hands the news on to nothing it starts.
        let start = |number: RawFd| {
            numbered::set_close_on_exec(number, true).unwrap();
            let mut command = Command::new("sh");
            command.args(["-c", "sleep 30 & echo $!"]);
            command
        };
        let (news, code) = news_of_start(start, all);
        assert_eq!(code, 0);
        assert!(started.elapsed() < Duration::from_secs(20), "it is not waited for");
        let left = text_of(&news, false).trim().parse().unwrap();
        sysapi::process::kill(left, libc::SIGKILL).unwrap();
    }

    #[test]
    fn a_run_that_is_stopped_ends_whoever_holds_its_news() {
        let started = Instant::now();
        // The trap comes first: the signal follows the first line at once.
        let script = "trap 'exit 5' TERM; sleep 30 & echo $!; while :; do sleep 0.05; done";
        let (news, code) = news_of(script, |asks, from| {
            let mut from = std::io::BufReader::new(from);
            let mut first = String::new();
            std::io::BufRead::read_line(&mut from, &mut first).unwrap();
            sysapi::fd::write(&asks, &[libc::SIGTERM as u8]).unwrap();
            from.read_to_string(&mut first).unwrap();
            first.lines().map(|line| News::read(line).unwrap()).collect()
        });
        assert_eq!(code, 5);
        assert!(started.elapsed() < Duration::from_secs(20), "its news is not waited for");
        let left = text_of(&news, false).trim().parse().unwrap();
        sysapi::process::kill(left, libc::SIGKILL).unwrap();
    }

    #[test]
    fn text_is_cut_between_characters_alone() {
        let mut text = Text::default();
        let word = "a\u{20ac}\u{1f600}z".as_bytes();
        let pieces: String = word.iter().map(|byte| text.take(&[*byte])).collect();
        assert_eq!(pieces, "a\u{20ac}\u{1f600}z");
        assert_eq!(text.take(&[0xff, b'b', 0xe2]), "\u{fffd}b");
        assert_eq!(text.take(&[]), "\u{fffd}", "what never came is said at the end");
        assert_eq!(whole_of(&[0x80, 0x80, 0x80, 0x80]), 4, "no character is that long");
    }

    #[test]
    fn a_line_of_the_longest_text_is_news() {
        let text = "\u{1}".repeat(READ_MOST);
        assert!(News::read(&News::Out { text }.line()).is_some());
    }

    #[test]
    fn the_end_of_what_is_written_is_kept() {
        let mut kept = String::from("ab\u{20ac}");
        keep_end(&mut kept, "cd", 4);
        assert_eq!(kept, "cd", "no character is cut");
        keep_end(&mut kept, "", 4);
        assert_eq!(kept, "cd");
    }
}
