// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shell on a pseudo-terminal, with the test for the terminal at its other
//! end and the person who types there.

use std::fs;
use std::io::{Read as _, Write as _};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::Processor;
use laid_line::{Reader, ToShell, ToTerminal};
use sysapi::fd;
use sysapi::poll::{self, PollFd};
use sysapi::terminal::{self, WindowSize};

/// The prompt of the shells here.
pub const PROMPT: &str = "ready> ";

/// How long something may take that is to come.
pub const SOON: Duration = Duration::from_secs(20);

/// How long no key comes before Enter runs a line (`QUIET` of `laid.rs`).
pub const QUIET: Duration = Duration::from_millis(500);

/// The size of a screen: its lines and columns.
#[derive(Clone, Copy)]
pub struct Size(pub u16, pub u16);

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.0.into()
    }

    fn screen_lines(&self) -> usize {
        self.0.into()
    }

    fn columns(&self) -> usize {
        self.1.into()
    }
}

/// Hands on what the screen answers the shell.
pub struct Answers(mpsc::Sender<String>);

impl EventListener for Answers {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(answer) = event {
            let _ = self.0.send(answer);
        }
    }
}

/// A shell on a pseudo-terminal, and Terminal's end of the connection.
pub struct Shell {
    pub child: Child,
    pub master: OwnedFd,
    pub screen: Term<Answers>,
    pub parser: Processor,
    answers: mpsc::Receiver<String>,
    /// What the shell wrote, as it came.
    pub wrote: Vec<u8>,
    pub terminal: UnixStream,
    reader: Reader,
    /// What the shell said to Terminal and was not looked at yet.
    pub said: Vec<ToTerminal>,
    /// The number of the prompt that it waits at.
    pub prompted: u32,
    pub home: PathBuf,
}

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

impl Shell {
    pub fn start() -> Shell {
        Shell::with(Size(24, 80), "")
    }

    /// The shell in a terminal of `size`, with `startup` in its startup file,
    /// once its first prompt waits.
    pub fn with(size: Size, startup: &str) -> Shell {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!("nukesh-laid-{}-{made}", std::process::id()));
        fs::create_dir_all(home.join(".config/nukesh")).unwrap();
        let settings = "[git]\nabbreviations = true\n";
        fs::write(home.join(".config/nukesh/settings.toml"), settings).unwrap();
        fs::write(home.join(".nukeshrc"), format!("PS1='{PROMPT}'\n{startup}\n")).unwrap();

        let window = WindowSize { rows: size.0, cols: size.1, ..WindowSize::default() };
        let pty = terminal::open_pty(Some(window)).unwrap();
        fd::set_nonblocking(&pty.master, true).unwrap();
        let (terminal, shells) = UnixStream::pair().unwrap();
        terminal.set_nonblocking(true).unwrap();
        // The leader of a session that opens a terminal has it for its own.
        // The connection comes as descriptor 5 from there.
        let script = r#"exec 5<&0; exec 0<>"$1" 1>&0 2>&0; exec "$0" --lines-from 5"#;
        let child = Command::new("setsid")
            .args(["sh", "-c", script, env!("CARGO_BIN_EXE_nukesh")])
            .arg(&pty.path)
            .current_dir(&home)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", &home)
            .env("TERM", "xterm-256color")
            .stdin(Stdio::from(OwnedFd::from(shells)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (send, answers) = mpsc::channel();
        let mut shell = Shell {
            child,
            master: pty.master,
            screen: Term::new(Config::default(), &size, Answers(send)),
            parser: Processor::new(),
            answers,
            wrote: Vec::new(),
            terminal,
            reader: Reader::default(),
            said: Vec::new(),
            prompted: 0,
            home,
        };
        shell.waits();
        shell
    }

    /// Takes in what comes within `time`, and returns whether something did.
    pub fn take_in(&mut self, time: Duration) -> bool {
        let mut waited = [
            PollFd::new(self.master.as_fd(), libc::POLLIN),
            PollFd::new(self.terminal.as_fd(), libc::POLLIN),
        ];
        let ready = poll::poll(&mut waited, Some(time)).unwrap();
        let mut bytes = [0; 4096];
        while let Ok(count @ 1..) = fd::read(&self.master, &mut bytes) {
            self.wrote.extend_from_slice(&bytes[..count]);
            self.parser.advance(&mut self.screen, &bytes[..count]);
            for answer in self.answers.try_iter() {
                fd::write(&self.master, answer.as_bytes()).unwrap();
            }
        }
        while let Ok(count @ 1..) = self.terminal.read(&mut bytes) {
            self.reader.push(&bytes[..count]);
        }
        while let Some(message) = self.reader.take().unwrap() {
            self.said.push(message);
        }
        ready > 0
    }

    /// Takes in all that comes for `time`.
    pub fn pass(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            self.take_in(left);
        }
    }

    /// The lines of the screen, without the blanks at their ends, up to the
    /// last one that shows something.
    pub fn shown(&self) -> Vec<String> {
        let grid = self.screen.grid();
        let row = |line| {
            let cells = (0..self.screen.columns()).map(|column| {
                let at = Point::new(Line(line), Column(column));
                grid[at].c
            });
            cells.collect::<String>().trim_end().to_owned()
        };
        let lines = i32::try_from(self.screen.screen_lines()).unwrap();
        let mut shown: Vec<String> = (0..lines).map(row).collect();
        while shown.last().is_some_and(String::is_empty) {
            shown.pop();
        }
        shown
    }

    /// The lines of the screen from the last prompt on.
    pub fn prompt(&self) -> Vec<String> {
        let shown = self.shown();
        let at = shown.iter().rposition(|line| line.starts_with(PROMPT.trim_end()));
        shown[at.unwrap_or(0)..].to_vec()
    }

    /// Takes in what comes until `holds`.
    pub fn until(&mut self, what: &str, holds: impl Fn(&Shell) -> bool) {
        let until = Instant::now() + SOON;
        while !holds(self) {
            assert!(
                Instant::now() < until,
                "{what} did not come; said {:?}; on the screen:\n{}",
                self.said,
                self.shown().join("\n")
            );
            self.take_in(Duration::from_millis(50));
        }
    }

    /// Takes in what comes until the last prompt and what follows are `lines`.
    pub fn shows(&mut self, lines: &[&str]) {
        self.until(&format!("{lines:?}"), |shell| shell.prompt() == lines);
    }

    /// Waits for the shell's next word to Terminal, which is to be `message`.
    pub fn says(&mut self, message: ToTerminal) {
        self.until(&format!("{message:?}"), |shell| !shell.said.is_empty());
        assert_eq!(self.said.remove(0), message);
    }

    /// Waits for the shell to say that its next prompt waits.
    pub fn waits(&mut self) {
        self.prompted += 1;
        self.says(ToTerminal::Waits { prompt: self.prompted });
    }

    /// Types `keys`.
    pub fn types(&mut self, keys: &str) {
        assert_eq!(fd::write(&self.master, keys.as_bytes()).unwrap(), keys.len());
    }

    /// Asks the shell to put `text` at its prompt, as Terminal does.
    pub fn lay(&mut self, number: u32, text: &str) {
        let (prompt, from) = (self.prompted, "Fern".into());
        let message = ToShell::Lay { number, prompt, text: text.into(), from };
        self.terminal.write_all(&laid_line::encode(&message)).unwrap();
    }

    /// Runs `command`, which the person types, to its end.
    pub fn runs(&mut self, command: &str) {
        self.types(&format!("{command}\r"));
        self.says(ToTerminal::Runs);
        self.waits();
    }

    /// The text of the file `name` in the shell's home.
    pub fn file(&self, name: &str) -> String {
        fs::read_to_string(self.home.join(name)).unwrap_or_default()
    }
}
