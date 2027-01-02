// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines the person typed, and the word of them to actionsd.
//!
//! A command the person types at the prompt may use their apps on their
//! own word, so the shell says which line that is, and only where it is
//! sure: whatever is in doubt is not typed, which costs the person a card
//! and nothing else.
//!
//! A line is typed when every character of it came from a key of one read
//! of the line editor. The editor's keys are watched ([`Keys`]): a line
//! made of anything but characters without Ctrl or Alt, Backspace,
//! Delete, Left, Right, Home, End and Enter is not typed, nor is one for
//! which two characters came between two drawings of the prompt, as a
//! paste does that the terminal did not mark. The keys are also typed
//! into a line of this module's own, and the text read must be that
//! line: a hint taken, an abbreviation grown or a history reference put
//! in makes another.
//!
//! What a startup file, a hook or a trap did in the shell lasts, and any
//! program of the person's may have written it. So the keys count only
//! when they come from the shell's own terminal ([`at_own_terminal`]),
//! as the read begins and as it ends: `exec` may have put a
//! pseudo-terminal in its place whose other end a program types at.
//!
//! The command must be one command alone with literal words that an alias
//! put none of in the line ([`Line`]), run from the line itself and never
//! by a trap, a hook or a sourced file, and its input, output and errors
//! the shell's own terminal. Three kinds are told of, those that the
//! person would else be asked about on a card: `actions`, any but `actions
//! mcp`, whose input could be another program's; `bundle data`, whose card
//! then says who typed it; and the command of an app whose arguments
//! reach its data, with arguments (ADR 1099). Its child is held before it
//! runs while actionsd is told ([`Hold`]), through the socket `actions-0`
//! beside the window server's. The environment picks that socket for the
//! child too, and a word that went to another program's vouches for nothing
//! at actionsd.

use std::io::{self, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use reedline::{EditMode, PromptEditMode, PromptViMode, ReedlineEvent, ReedlineRawEvent};
use sysapi::poll::PollFd;

use crate::ast::{Command, CompleteCommand, Sep, SimpleCommand, Word, WordPart};
use crate::parse::{Options, Parser};
use crate::shell::Shell;
use crate::{builtins, sys, trap};

/// The programs whose typed lines are told of: the second is what the link
/// by an app's command leads to.
const ACTIONS: &str = "/system/commands/actions";
const BUNDLE: &str = "/system/commands/bundle";

/// The file beside the links by apps' commands in which bundled(8) lists
/// those whose arguments reach their app's data, a name a line. It spares
/// actionsd being started and asked for every other app's; a line that is
/// told of for nothing gives nothing.
const REACHING: &str = ".arguments-reach-data";

/// The most bytes read of it: the names of far more commands than a person
/// has.
const REACHING_MAX: u64 = 1 << 20;

/// The socket actionsd listens on, in the window server's folder.
const SOCKET: &str = "actions-0";

/// How long the child is held for actionsd's answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(3);

/// What the keys of one read of the editor have made.
#[derive(Debug, Default)]
struct Keyed {
    text: Vec<char>,
    cursor: usize,
    /// Whether something came that leaves the line in doubt.
    doubted: bool,
    /// Whether the last thing that came is Enter.
    entered: bool,
    /// Whether a character came since the prompt was last drawn.
    undrawn: bool,
}

impl Keyed {
    /// Takes the key `code` with `modifiers` into the line.
    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        let bare = modifiers.is_empty();
        match code {
            KeyCode::Char(character) if bare || modifiers == KeyModifiers::SHIFT => {
                // The editor draws after each batch of what it read: a
                // person's keys come one at a time, a paste's together.
                self.doubted |= std::mem::replace(&mut self.undrawn, true);
                self.text.insert(self.cursor, character);
                self.cursor += 1;
            }
            KeyCode::Backspace if bare => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Delete if bare => {
                if self.cursor < self.text.len() {
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Left if bare => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right if bare => self.cursor = (self.cursor + 1).min(self.text.len()),
            KeyCode::Home if bare => self.cursor = 0,
            KeyCode::End if bare => self.cursor = self.text.len(),
            KeyCode::Enter if bare => self.entered = true,
            _ => self.doubted = true,
        }
    }
}

/// The keys of the line being read, as the editor and its prompt see
/// them.
#[derive(Clone, Debug, Default)]
pub struct Keys(Arc<Mutex<Keyed>>);

impl Keys {
    fn line(&self) -> MutexGuard<'_, Keyed> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A read of the editor starts. It is in doubt from the start unless
    /// the editor's line is empty and nothing waits to be read
    /// (`clean`).
    pub fn begin(&self, clean: bool) {
        *self.line() = Keyed { doubted: !clean, ..Keyed::default() };
    }

    /// Something else than the person's keys put text into the line: nothing
    /// that is read now counts as typed.
    pub fn doubt(&self) {
        self.line().doubted = true;
    }

    /// The prompt is drawn.
    pub fn drawn(&self) {
        self.line().undrawn = false;
    }

    /// Takes in what the editor was given, in the edit mode `mode`.
    fn heard(&self, event: &Event, mode: &PromptEditMode) {
        let mut line = self.line();
        // Vi's other modes take keys for commands, which put text in.
        if matches!(mode, PromptEditMode::Vi(PromptViMode::Normal | PromptViMode::Visual)) {
            line.doubted = true;
        }
        // Nothing comes after the Enter that ends a line: a line that
        // goes on is more than the person's one Enter ran.
        line.doubted |= line.entered;
        match *event {
            Event::Key(KeyEvent { code, modifiers, kind: KeyEventKind::Press, .. }) => {
                line.key(code, modifiers);
            }
            Event::Resize(..) => {}
            _ => line.doubted = true,
        }
    }

    /// Whether the person typed `text`, which the editor read.
    pub fn typed(&self, text: &str) -> bool {
        let line = self.line();
        !line.doubted && line.entered && line.text.iter().copied().eq(text.chars())
    }

    /// `inner`, with every event it is given watched.
    pub fn watch(&self, inner: Box<dyn EditMode>) -> Box<dyn EditMode> {
        Box::new(Watched { inner, keys: self.clone() })
    }
}

/// The editor's keys, watched on their way in: every event the editor
/// reads passes here. No key of the shell's switches the edit mode by
/// name, so the trait's own answer to that, that it does not apply,
/// stands.
struct Watched {
    inner: Box<dyn EditMode>,
    keys: Keys,
}

impl EditMode for Watched {
    fn parse_event(&mut self, event: ReedlineRawEvent) -> ReedlineEvent {
        let raw: Event = event.into();
        self.keys.heard(&raw, &self.inner.edit_mode());
        match ReedlineRawEvent::try_from(raw) {
            Ok(event) => self.inner.parse_event(event),
            Err(()) => ReedlineEvent::None,
        }
    }

    fn edit_mode(&self) -> PromptEditMode {
        self.inner.edit_mode()
    }
}

/// A typed line's command, which is told of when the shell runs it.
#[derive(Debug)]
pub struct Line {
    /// Which command of the parsed line: the address tells it from a
    /// trap's or a hook's that has the same words.
    command: *const SimpleCommand,
    words: Vec<String>,
}

impl Line {
    /// The command of `complete` if it is one command with literal words,
    /// standing alone, that may be one to tell of.
    pub fn of(complete: &CompleteCommand) -> Option<Line> {
        let [(list, Sep::Seq)] = complete.items.as_slice() else { return None };
        let pipeline = &list.first;
        if !list.rest.is_empty() || pipeline.bang || pipeline.time.is_some() {
            return None;
        }
        let [Command::Simple(command)] = pipeline.commands.as_slice() else { return None };
        if !command.assigns.is_empty() || !command.redirects.is_empty() {
            return None;
        }
        let words: Vec<String> = command.words.iter().map(literal).collect::<Option<_>>()?;
        // These take their subcommand from the first argument alone.
        let first = words.get(1).map(String::as_str);
        let told = match words.first()?.as_str() {
            "actions" => first != Some("mcp"),
            "bundle" => first == Some("data"),
            // No app's command is run by a name of the shell's own.
            name => first.is_some() && !name.contains('/') && builtins::lookup(name).is_none(),
        };
        told.then_some(Line { command, words })
    }

    /// This line, unless an alias put words in `text`, the line as it was
    /// typed: any program may have written the startup file that made the
    /// alias. `options` are those that `text` was read with.
    pub fn without_alias(self, text: &str, options: &Options) -> Option<Line> {
        let options = Options { aliases: None, ..options.clone() };
        let mut plain = Parser::new(text, "".into(), 1, options);
        let typed = plain.next_command().ok().flatten()?;
        let same = Line::of(&typed).is_some_and(|line| line.words == self.words);
        same.then_some(self)
    }

    /// Whether `command`, which expanded to `fields` and runs the
    /// program at `path`, is this line's, and one to tell of.
    fn is(&self, command: &SimpleCommand, path: &str, fields: &[String]) -> bool {
        std::ptr::eq(self.command, command)
            && fields == self.words
            && match self.words[0].as_str() {
                "actions" => path == ACTIONS,
                "bundle" => path == BUNDLE,
                name => reaches_data(Path::new(path), name),
            }
    }
}

/// Whether the link at `path` is by the command `name` of an app whose
/// arguments reach its data.
fn reaches_data(path: &Path, name: &str) -> bool {
    let is_link = std::fs::read_link(path).is_ok_and(|target| target == Path::new(BUNDLE));
    let list = is_link.then(|| std::fs::File::open(path.with_file_name(REACHING)));
    let Some(Ok(list)) = list else { return false };
    let mut names = String::new();
    list.take(REACHING_MAX).read_to_string(&mut names).is_ok()
        && names.lines().any(|listed| listed == name)
}

/// The text `word` stands for, if it is that text however the shell is
/// set: no expansion of any kind.
fn literal(word: &Word) -> Option<String> {
    let mut text = String::new();
    push_literal(&word.parts, &mut text).then_some(text)
}

/// Adds the text of `parts` to `text`; false at a part that may expand.
fn push_literal(parts: &[WordPart], text: &mut String) -> bool {
    parts.iter().all(|part| match part {
        // Unquoted, these make patterns, braces and home folders.
        WordPart::Lit(plain)
            if !plain.contains(['*', '?', '[', ']', '{', '}', '(', ')', '~', '$', '`']) =>
        {
            text.push_str(plain);
            true
        }
        WordPart::Quoted(quoted) => {
            text.push_str(quoted);
            true
        }
        WordPart::Escaped(character) => {
            text.push(*character);
            true
        }
        // Within double quotes nothing is a pattern, and what is no
        // expansion is quoted.
        WordPart::Double(within) => within.iter().all(|part| match part {
            WordPart::Quoted(quoted) => {
                text.push_str(quoted);
                true
            }
            WordPart::Escaped(character) => {
                text.push(*character);
                true
            }
            _ => false,
        }),
        _ => false,
    })
}

/// A child that does not run its program until actionsd has been told of
/// it.
#[derive(Debug)]
pub struct Hold {
    reader: PipeReader,
    writer: PipeWriter,
    socket: PathBuf,
}

/// Whether each of `descriptors` is the shell's own terminal: the one it
/// took when it started, while that controls its session, told by its
/// device and file number.
pub fn at_own_terminal(shell: &Shell, descriptors: &[i32]) -> bool {
    let Some(own) = shell.tty.filter(|&tty| sys::is_controlling(tty)).and_then(sys::identity)
    else {
        return false;
    };
    descriptors.iter().all(|&fd| sys::identity(fd) == Some(own))
}

/// The hold for the child that is to run `command`, which expanded to
/// `fields` and runs the program at `path`, if that is the command of the
/// line the person typed, in an interactive shell, with nothing but the
/// shell's own terminal for its input, output and errors. The line is
/// spent. None where nobody could be told.
pub fn hold(
    shell: &mut Shell,
    command: Option<&SimpleCommand>,
    path: &str,
    fields: &[String],
) -> Option<Hold> {
    let command = command?;
    shell.typed.as_ref().filter(|line| line.is(command, path, fields))?;
    shell.typed = None;
    // The line has no redirections, so the child gets the shell's.
    if !shell.interactive || shell.subshell > 0 || !at_own_terminal(shell, &[0, 1, 2]) {
        return None;
    }
    let socket = socket(shell.get("WAYLAND_DISPLAY"), shell.get("XDG_RUNTIME_DIR"))?;
    Hold::new(socket).ok()
}

/// actionsd's socket, in the folder of the window server's: `display` is
/// `WAYLAND_DISPLAY`, an absolute path or a name in `runtime`, which is
/// `XDG_RUNTIME_DIR`.
fn socket(display: Option<String>, runtime: Option<String>) -> Option<PathBuf> {
    let display = PathBuf::from(display.filter(|display| !display.is_empty())?);
    let display = if display.is_absolute() {
        display
    } else {
        let runtime = PathBuf::from(runtime?);
        runtime.is_absolute().then(|| runtime.join(display))?
    };
    Some(display.parent()?.join(SOCKET))
}

impl Hold {
    fn new(socket: PathBuf) -> io::Result<Hold> {
        let (reader, writer) = io::pipe()?;
        Ok(Hold { reader, writer, socket })
    }

    /// In the child: waits until the shell lets it go, or has ended.
    pub fn wait(self) {
        let Hold { mut reader, writer, .. } = self;
        drop(writer);
        // Nothing is written: the read ends when the shell closes its
        // end. A read that fails lets the child run, not told of.
        let _ = reader.read_to_end(&mut Vec::new());
    }

    /// In the shell: tells actionsd of the child `process`, waits for its
    /// answer or the child's end, and lets the child go. A shell that
    /// `ignores` SIGPIPE, or `traps` it, has that put back.
    pub fn tell(self, process: i32, ignores: bool, traps: bool) {
        let Hold { reader, writer, socket } = self;
        drop(reader);
        // A socket that closed early must not end the shell.
        if !ignores {
            trap::set(libc::SIGPIPE, trap::Disposition::Ignore);
        }
        // With nobody there, or a socket that fails, the child runs and
        // the person is asked on a card.
        let _ = say(&socket, process, &writer);
        if !ignores {
            let back = if traps { trap::Disposition::Catch } else { trap::Disposition::Default };
            trap::set(libc::SIGPIPE, back);
        }
        drop(writer);
    }
}

/// Writes `typed PROCESS` to the socket at `path` and reads the line that
/// answers it, for as long as [`ANSWER_WITHIN`] and as the process holds
/// its end of the pipe that `held` writes.
fn say(path: &Path, process: i32, held: &PipeWriter) -> io::Result<()> {
    // A service with no room for another connection is not waited for.
    let mut stream = sysapi::net::connect_now(path)?;
    stream.write_all(format!("typed {process}\n").as_bytes())?;
    let until = Instant::now() + ANSWER_WITHIN;
    let mut answer = [0u8; 64];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut waited = [PollFd::new(stream.as_fd(), libc::POLLIN), PollFd::new(held.as_fd(), 0)];
        match sysapi::poll::poll(&mut waited, Some(left)) {
            Ok(0) => continue,
            // Ctrl+C is the child's, which has the terminal: with its end
            // the pipe has no reader.
            Ok(_) if waited[1].revents() != 0 => return Err(io::ErrorKind::BrokenPipe.into()),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
        let count = stream.read(&mut answer)?;
        if count == 0 || answer[..count].contains(&b'\n') {
            return Ok(());
        }
    }
}

/// Whether nothing waits to be read at the terminal: what was sent before
/// the prompt was drawn is no key of the line that is read next.
pub fn nothing_waits() -> bool {
    // The terminal hands a part of a line over only in raw mode.
    if crossterm::terminal::enable_raw_mode().is_err() {
        return false;
    }
    let waits = crossterm::event::poll(Duration::ZERO);
    let restored = crossterm::terminal::disable_raw_mode();
    restored.is_ok() && matches!(waits, Ok(false))
}

#[cfg(test)]
mod at_a_terminal;

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use reedline::{Emacs, Vi};

    use super::*;

    fn of(text: &str) -> Option<Vec<String>> {
        let options = Shell::new("test", false).parse_options();
        let mut parser = Parser::new(text, "test".into(), 1, options);
        let command = parser.next_command().ok().flatten()?;
        Line::of(&command).map(|line| line.words)
    }

    #[test]
    fn only_a_command_alone_with_literal_words_is_typed() {
        for (text, words) in [
            ("bundle data mail -- ls -l", &["bundle", "data", "mail", "--", "ls", "-l"][..]),
            ("mail --export 'a b'", &["mail", "--export", "a b"]),
            ("actions", &["actions"]),
            ("actions log --app notes", &["actions", "log", "--app", "notes"]),
            ("actions remote on", &["actions", "remote", "on"]),
            ("actions remove 'A client' mcp", &["actions", "remove", "A client", "mcp"]),
            ("actions call", &["actions", "call"]),
            ("actions call mail send", &["actions", "call", "mail", "send"]),
            (
                r#"actions call mail send to='a b' text="*~ {x}" n=\$1"#,
                &["actions", "call", "mail", "send", "to=a b", "text=*~ {x}", "n=$1"],
            ),
        ] {
            assert_eq!(of(text).unwrap_or_else(|| panic!("{text}")), words, "{text}");
        }
        for text in [
            "bundle run mail --export",
            "bundle $VERB mail",
            "bundle data mail -- ls | cat",
            "bundle data mail -- sh < file",
            "mail",
            "./mail --export",
            "mail --export $A",
            "actions mcp",
            "actions 'mcp'",
            "actions mcp --as-plugin search",
            "actions $SUBCOMMAND",
            "/system/commands/actions call a",
            "command actions call a",
            "actions call a | cat",
            "actions call a; true",
            "actions call a && true",
            "actions call a &",
            "! actions call a",
            "time actions call a",
            "(actions call a)",
            "{ actions call a; }",
            "A=1 actions call a",
            "actions call a > file",
            "actions call a < file",
            "actions call $A",
            "actions call ${A}",
            "actions call \"$A\"",
            "actions call $(a)",
            "actions call \"$(a)\"",
            "actions call `a`",
            "actions call $((1))",
            "actions call *",
            "actions call a?",
            "actions call [a]",
            "actions call {a,b}",
            "actions call ~",
            "actions call a=~",
            "actions call <(a)",
        ] {
            assert_eq!(of(text), None, "{text}");
        }
    }

    #[test]
    fn a_line_that_an_alias_put_words_in_is_not_typed() {
        let mut shell = Shell::new("test", false);
        for (name, value) in [("ls", "actions call a b"), ("actions", "actions call a")] {
            shell.aliases.insert(name.into(), value.into());
        }
        let line = |text: &str| {
            let aliases = shell.aliases.clone().into_iter().collect();
            let options = Options { aliases: Some(Rc::new(aliases)), ..shell.parse_options() };
            let mut parser = Parser::new(text, "test".into(), 1, options.clone());
            let command = parser.next_command().ok().flatten()?;
            let line = Line::of(&command)?;
            assert!(line.words.len() > 1, "{text} is what it stands for");
            line.without_alias(text, &options).map(|line| line.words)
        };
        for text in ["ls", "ls c", "actions", "actions b"] {
            assert_eq!(line(text), None, "{text}");
        }
        assert_eq!(line("mail --export").unwrap(), ["mail", "--export"]);
    }

    #[test]
    fn an_app_s_command_is_told_of_when_bundled_lists_it() {
        let top = folder("reaching");
        std::os::unix::fs::symlink(BUNDLE, top.join("mail")).unwrap();
        std::os::unix::fs::symlink("/system/commands/true", top.join("true")).unwrap();
        assert!(!reaches_data(&top.join("mail"), "mail"), "there is no list");
        std::fs::write(top.join(REACHING), "notes\nmail\ntrue\n").unwrap();
        assert!(reaches_data(&top.join("mail"), "mail"));
        assert!(!reaches_data(&top.join("true"), "true"), "it leads elsewhere");
        std::fs::write(top.join(REACHING), "mailer\n").unwrap();
        assert!(!reaches_data(&top.join("mail"), "mail"));
        std::fs::remove_dir_all(&top).unwrap();
    }

    /// The keys of a read in which `events` came one at a time.
    fn read(events: &[Event]) -> Keys {
        let keys = Keys::default();
        keys.begin(true);
        let mut watched = keys.watch(Box::new(Emacs::default()));
        for event in events {
            keys.drawn();
            watched.parse_event(ReedlineRawEvent::try_from(event.clone()).unwrap());
        }
        keys
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new(code, modifiers))
    }

    fn bare(code: KeyCode) -> Event {
        key(code, KeyModifiers::NONE)
    }

    fn chars(text: &str) -> Vec<Event> {
        text.chars().map(|c| bare(KeyCode::Char(c))).collect()
    }

    fn line(before: &str, then: &[Event]) -> Keys {
        let mut events = chars(before);
        events.extend_from_slice(then);
        events.push(bare(KeyCode::Enter));
        read(&events)
    }

    #[test]
    fn a_line_of_the_person_s_keys_is_typed() {
        assert!(line("actions call a", &[]).typed("actions call a"));
        let shifted = [key(KeyCode::Char('A'), KeyModifiers::SHIFT), Event::Resize(80, 24)];
        assert!(line("a ", &shifted).typed("a A"));
        // Corrected by hand.
        let edits = [
            bare(KeyCode::Left),
            bare(KeyCode::Backspace),
            bare(KeyCode::Char('x')),
            bare(KeyCode::Home),
            bare(KeyCode::Delete),
            bare(KeyCode::Right),
            bare(KeyCode::Char('y')),
            bare(KeyCode::End),
            bare(KeyCode::Char('z')),
        ];
        assert!(line("abc", &edits).typed("xycz"));
    }

    #[test]
    fn a_line_that_text_came_into_another_way_is_not_typed() {
        // A paste the terminal marks.
        assert!(!line("a ", &[Event::Paste("b".into())]).typed("a b"));
        // A hint taken, an abbreviation grown, a completion put in: the
        // line read is not the one the keys made.
        assert!(!line("act", &[]).typed("actions call a"));
        assert!(!line("act", &[bare(KeyCode::Right)]).typed("actions call a"));
        assert!(!line("act", &[bare(KeyCode::End)]).typed("actions call a"));
        // Completion, history, searches, pickers, the editor, the fixes
        // and every other binding, even where the text ends up the same.
        for event in [
            bare(KeyCode::Tab),
            bare(KeyCode::BackTab),
            bare(KeyCode::Up),
            bare(KeyCode::Down),
            bare(KeyCode::Esc),
            bare(KeyCode::Insert),
            bare(KeyCode::F(1)),
            key(KeyCode::Char('r'), KeyModifiers::CONTROL),
            key(KeyCode::Char('x'), KeyModifiers::CONTROL),
            key(KeyCode::Char('.'), KeyModifiers::ALT),
            key(KeyCode::Char('y'), KeyModifiers::CONTROL),
            key(KeyCode::Right, KeyModifiers::CONTROL),
            key(KeyCode::Enter, KeyModifiers::ALT),
            key(KeyCode::Enter, KeyModifiers::SHIFT),
            Event::FocusGained,
        ] {
            assert!(!line("a", std::slice::from_ref(&event)).typed("a"), "{event:?}");
        }
        // No Enter, and a line that went on past its Enter.
        assert!(!read(&chars("a")).typed("a"));
        assert!(!line("a", &[bare(KeyCode::Enter), bare(KeyCode::Char('b'))]).typed("a\nb"));
    }

    #[test]
    fn characters_that_come_together_are_a_paste_s() {
        let keys = Keys::default();
        keys.begin(true);
        for event in chars("ab") {
            keys.heard(&event, &PromptEditMode::Emacs);
        }
        keys.heard(&bare(KeyCode::Enter), &PromptEditMode::Emacs);
        assert!(!keys.typed("ab"));
        // One character and the Enter after it may come together.
        keys.begin(true);
        keys.heard(&bare(KeyCode::Char('a')), &PromptEditMode::Emacs);
        keys.heard(&bare(KeyCode::Enter), &PromptEditMode::Emacs);
        assert!(keys.typed("a"));
    }

    #[test]
    fn a_read_that_did_not_start_empty_is_not_typed() {
        let keys = Keys::default();
        keys.begin(false);
        keys.heard(&bare(KeyCode::Char('a')), &PromptEditMode::Emacs);
        keys.heard(&bare(KeyCode::Enter), &PromptEditMode::Emacs);
        assert!(!keys.typed("a"));
    }

    #[test]
    fn vi_s_commands_make_a_line_not_typed() {
        let keys = Keys::default();
        keys.begin(true);
        let mut watched = keys.watch(Box::new(Vi::default()));
        for event in [bare(KeyCode::Char('a')), bare(KeyCode::Esc), bare(KeyCode::Enter)] {
            keys.drawn();
            watched.parse_event(ReedlineRawEvent::try_from(event).unwrap());
        }
        assert!(!keys.typed("a"));
        keys.begin(true);
        let normal = PromptEditMode::Vi(PromptViMode::Normal);
        keys.heard(&bare(KeyCode::Char('p')), &normal);
        keys.heard(&bare(KeyCode::Enter), &PromptEditMode::Vi(PromptViMode::Insert));
        assert!(!keys.typed("p"));
    }

    #[test]
    fn actionsd_s_socket_is_beside_the_window_server_s() {
        let at = |display: &str, runtime: Option<&str>| {
            socket(Some(display.into()), runtime.map(str::to_owned))
        };
        let beside = Some(PathBuf::from("/run/u/actions-0"));
        assert_eq!(at("wayland-0", Some("/run/u")), beside);
        assert_eq!(at("/run/u/wayland-0", None), beside);
        assert_eq!(at("wayland-0", None), None);
        assert_eq!(at("wayland-0", Some("run")), None);
        assert_eq!(at("", Some("/run/u")), None);
        assert_eq!(socket(None, Some("/run/u".into())), None);
    }

    /// A folder of the test's own for a socket.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("nukesh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A hold, and a thread that waits on it as the child does, with its
    /// own copies of the pipe's ends; the flag is set when it goes on.
    fn held(socket: PathBuf) -> (Hold, std::thread::JoinHandle<()>, Arc<AtomicBool>) {
        let hold = Hold::new(socket.clone()).unwrap();
        let child = Hold {
            reader: hold.reader.try_clone().unwrap(),
            writer: hold.writer.try_clone().unwrap(),
            socket,
        };
        let ran = Arc::new(AtomicBool::new(false));
        let set = ran.clone();
        let child = std::thread::spawn(move || {
            child.wait();
            set.store(true, Ordering::SeqCst);
        });
        (hold, child, ran)
    }

    #[test]
    fn the_child_does_not_run_before_the_answer() {
        let folder = folder("held");
        let path = folder.join(SOCKET);
        let listener = UnixListener::bind(&path).unwrap();
        let (hold, child, ran) = held(path);
        let shell = std::thread::spawn(move || hold.tell(4321, true, false));
        let (stream, _) = listener.accept().unwrap();
        let mut said = String::new();
        BufReader::new(&stream).read_line(&mut said).unwrap();
        assert_eq!(said, "typed 4321\n");
        std::thread::sleep(Duration::from_millis(200));
        assert!(!ran.load(Ordering::SeqCst));
        (&stream).write_all(b"ok\n").unwrap();
        shell.join().unwrap();
        child.join().unwrap();
        assert!(ran.load(Ordering::SeqCst));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_wait_ends_with_the_child() {
        let folder = folder("ended");
        let path = folder.join(SOCKET);
        let _silent = UnixListener::bind(&path).unwrap();
        let Hold { reader, writer, socket } = Hold::new(path).unwrap();
        let child = reader.try_clone().unwrap();
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(child);
        });
        let from = Instant::now();
        Hold { reader, writer, socket }.tell(1, true, false);
        assert!(from.elapsed() < ANSWER_WITHIN);
        ends.join().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[cfg_attr(
        not(target_os = "linux"),
        ignore = "Dukovo's queue has as many places as a process may have files open"
    )]
    fn a_service_with_no_room_is_not_waited_for() {
        let folder = folder("full");
        let path = folder.join(SOCKET);
        let _listener = UnixListener::bind(&path).unwrap();
        let mut waiting = Vec::new();
        let full = loop {
            match sysapi::net::connect_now(&path) {
                Ok(stream) => waiting.push(stream),
                Err(error) => break error,
            }
        };
        assert_eq!(full.kind(), io::ErrorKind::WouldBlock);
        let (hold, child, _) = held(path);
        let from = Instant::now();
        hold.tell(1, true, false);
        assert!(from.elapsed() < ANSWER_WITHIN);
        child.join().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_child_runs_when_nobody_answers() {
        let folder = folder("silent");
        // No socket at all.
        let (hold, child, _) = held(folder.join(SOCKET));
        hold.tell(1, true, false);
        child.join().unwrap();
        // One that closes without a word.
        let path = folder.join(SOCKET);
        let listener = UnixListener::bind(&path).unwrap();
        let (hold, child, _) = held(path.clone());
        let server = std::thread::spawn(move || drop(listener.accept().unwrap()));
        hold.tell(1, true, false);
        server.join().unwrap();
        child.join().unwrap();
        // One that says nothing is waited for only so long.
        std::fs::remove_file(&path).unwrap();
        let _listener = UnixListener::bind(&path).unwrap();
        let (hold, child, _) = held(path);
        let from = Instant::now();
        hold.tell(1, true, false);
        child.join().unwrap();
        assert!(from.elapsed() >= ANSWER_WITHIN);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
