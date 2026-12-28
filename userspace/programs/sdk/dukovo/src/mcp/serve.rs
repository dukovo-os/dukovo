// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The server: reads what the client sends, answers about the pages at
//! once, and has the calls that build the project done one after the other.
//!
//! One thread holds the connection. Another reads standard input, a piece
//! each time it is asked to, and a third writes standard output, a line
//! each time it is given one, so that neither a client that does not read
//! nor a build holds up the rest. What waits for the client is bounded by
//! the connection ([`mcp::connection`]), and what a call answers with by
//! [`ANSWER_KEPT`].

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use app_build::{Error, Result};
use mcp::connection::{Event, Key};
use mcp::content::{Block, Implementation};
use mcp::protocol::{Reply, Step};
use mcp::server::{Capabilities, Failure, Server};
use mcp::stdio::Stdio;
use mcp::tool::{Tool, ToolResult};
use serde_json::{Map, Value};

use super::job::{Ended, Job, Told};
use super::tools::{Asked, Call};
use super::{pages, tools};
use crate::cli::Given;
use crate::{Env, work};

/// How much is read of the client at a time.
const PIECE: usize = 64 * 1024;

/// How long a client may keep the list of tools, which stays the same for
/// as long as the server runs: an hour.
const LIST_TTL_MS: u64 = 60 * 60 * 1000;

/// How long the last answers may take to be read, and the programs of a
/// call to end, once the client has closed its end.
const GOING_MOST: Duration = Duration::from_secs(10);

/// `dukovo mcp`.
///
/// # Errors
///
/// If `--package` names no app of the folder this is started in.
pub fn serve(env: &Env, _: &Given) -> Result<()> {
    let project = match work::app_folder(env) {
        Err(why) if env.package.is_some() => return Err(why),
        found => found,
    };
    Serving::new(env, Kit { project }).run();
    Ok(())
}

/// What the client is told of the server.
struct Kit {
    /// The folder of the app at hand when the server began, or why there is
    /// none.
    project: Result<PathBuf>,
}

impl Server for Kit {
    fn about(&self) -> Implementation {
        Implementation {
            name: "dukovo".into(),
            title: Some("Dukovo's SDK".into()),
            version: env!("CARGO_PKG_VERSION").into(),
            icons: Vec::new(),
        }
    }

    fn instructions(&self) -> String {
        let pages = "Dukovo is an operating system, and apps for it are written in Rust with \
                     DukUI. `search_docs` and `read_doc` give its developer pages: read them \
                     before writing code, since DukUI is like no other toolkit.";
        let project = match &self.project {
            Ok(_) => {
                "The other tools are about the app of the folder this server was started \
                      in: `check` says what is wrong with it, `test` runs its tests, and \
                      `list_previews` and `picture_of_preview` show how it looks. They build the \
                      app, which runs its code on this computer without a sandbox."
            }
            // Names and folders are the project's words, which a client would
            // heed as the server's own.
            Err(_) => {
                "There are no tools to check, test or see an app here: the server was not \
                       started in the folder of one app, either because there is none or because \
                       the workspace has several. Start it in the app's folder, or with \
                       `--package NAME`."
            }
        };
        format!("{pages} {project}")
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { tools: true, ..Capabilities::default() }
    }

    fn list_ttl_ms(&self) -> u64 {
        LIST_TTL_MS
    }

    fn tools(&self) -> Vec<Tool> {
        tools::list(self.project.is_ok())
    }
}

/// What the thread that holds the connection hears of.
enum Heard {
    /// A piece of what the client sent. An empty one is the end of it.
    Read(Vec<u8>),
    /// A line was written, or could not be, since the client is gone.
    Written(bool),
    /// The program of the call at work told something.
    Job(Told),
}

/// The call at work.
struct Running {
    /// The request, unless the client no longer waits for it.
    key: Option<Key>,
    /// Its program, unless it was told to end.
    job: Option<Job>,
    /// Whether a picture was asked for.
    is_picture: bool,
}

/// The server at work for its client.
struct Serving<'a> {
    env: &'a Env,
    kit: Kit,
    client: Stdio,
    /// What was read and waits until the client reads what is there for it.
    rest: Vec<u8>,
    /// The calls that build the project and wait for the one at work, of
    /// which the connection lets there be 64 at most.
    waiting: VecDeque<(Key, Asked)>,
    running: Option<Running>,
    tell: Sender<Heard>,
    heard: Receiver<Heard>,
    /// Asks for the next piece of standard input.
    reader: Sender<()>,
    is_reading: bool,
    /// Takes the next line for standard output.
    writer: Sender<Vec<u8>>,
    is_writing: bool,
}

impl<'a> Serving<'a> {
    fn new(env: &'a Env, kit: Kit) -> Serving<'a> {
        let (tell, heard) = mpsc::channel();
        Serving {
            env,
            kit,
            client: Stdio::new(),
            rest: Vec::new(),
            waiting: VecDeque::new(),
            running: None,
            reader: reader(tell.clone()),
            is_reading: false,
            writer: writer(tell.clone()),
            is_writing: false,
            tell,
            heard,
        }
    }

    /// Serves the client until it closes its end.
    fn run(mut self) {
        loop {
            self.take_in();
            self.begin_next();
            self.write_next();
            match self.heard.recv() {
                Ok(Heard::Read(piece)) if !piece.is_empty() => {
                    self.rest = piece;
                    self.is_reading = false;
                }
                Ok(Heard::Written(true)) => self.is_writing = false,
                Ok(Heard::Job(told)) => self.hear_of_job(told),
                Ok(Heard::Read(_) | Heard::Written(false)) | Err(_) => break,
            }
        }
        self.end();
    }

    /// Reads what was sent, for as long as the connection takes it, and
    /// asks for more once it has all of it.
    fn take_in(&mut self) {
        while !self.rest.is_empty() {
            let taken = self.client.read(&self.kit, &self.rest);
            self.rest.drain(..taken);
            self.serve_events();
            if taken == 0 {
                // What waits for the client is written first.
                return;
            }
        }
        if !self.is_reading {
            // Without a reader the end was heard of already.
            self.is_reading = self.reader.send(()).is_ok();
        }
    }

    fn serve_events(&mut self) {
        while let Some(event) = self.client.connection.next_event() {
            match event {
                Event::Request { key, step: Step::Call { name, arguments, .. }, .. } => {
                    self.call(key, &name, arguments);
                }
                Event::Request { key, .. } => {
                    let why = Failure::Params("this server has tools and nothing else".into());
                    self.client.connection.answer(&self.kit, key, Err(why));
                }
                Event::Canceled { key, .. } => self.cancel(key),
                Event::Unsubscribed(_) => {}
            }
        }
    }

    /// Serves a call, or has it wait for the one at work.
    fn call(&mut self, key: Key, name: &str, arguments: Map<String, Value>) {
        let said = match Call::read(name, arguments) {
            Ok(Call::Project(asked)) => {
                if self.running.is_some() || !self.waiting.is_empty() {
                    let waits = Some("waiting for the call before this one");
                    self.client.connection.progress(key, 0.0, waits);
                }
                self.waiting.push_back((key, asked));
                return;
            }
            Ok(Call::Search(words)) => pages::search(self.env, &words),
            Ok(Call::Read(address)) => pages::read(self.env, &address),
            Err(why) => Err(why),
        };
        self.answer(key, said.map_or_else(|why| wrong(&why), told));
    }

    fn answer(&mut self, key: Key, result: ToolResult) {
        self.client.connection.answer(&self.kit, key, Ok(Reply::Tool(result)));
    }

    /// The client no longer waits for `key`: what works for it ends.
    fn cancel(&mut self, key: Key) {
        self.waiting.retain(|(waiting, _)| *waiting != key);
        if let Some(running) = self.running.as_mut().filter(|running| running.key == Some(key)) {
            running.key = None;
            running.job = None;
        }
    }

    /// Begins the call that has waited the longest, if none is at work.
    fn begin_next(&mut self) {
        while self.running.is_none()
            && let Some((key, asked)) = self.waiting.pop_front()
        {
            let project = match &self.kit.project {
                Ok(project) => project,
                // The tool is not in the list, so no client gets this far.
                Err(why) => {
                    let why = wrong(why);
                    self.answer(key, why);
                    continue;
                }
            };
            let is_picture = matches!(asked, Asked::Picture(_));
            let tell = self.tell.clone();
            // The one that listens may be gone, and then nobody waits.
            let begun = Job::start(project, asked, move |told| drop(tell.send(Heard::Job(told))));
            match begun {
                Ok(job) => {
                    self.running = Some(Running { key: Some(key), job: Some(job), is_picture });
                }
                Err(why) => self.answer(key, wrong(&why)),
            }
        }
    }

    fn hear_of_job(&mut self, told: Told) {
        match told {
            Told::Doing(what) => {
                if let Some(key) = self.running.as_ref().and_then(|running| running.key) {
                    self.client.connection.progress(key, 0.0, Some(&what));
                }
            }
            Told::Ended(ended) => {
                if let Some(Running { key: Some(key), is_picture, .. }) = self.running.take() {
                    self.answer(key, came_of(ended, is_picture));
                }
            }
        }
    }

    fn write_next(&mut self) {
        if !self.is_writing
            && let Some(line) = self.client.write()
        {
            self.is_writing = self.writer.send(line).is_ok();
        }
    }

    /// The client has closed its end: the call at work is ended, and what is
    /// answered already is written, for as long as somebody reads it.
    fn end(mut self) {
        self.waiting.clear();
        if let Some(running) = &mut self.running {
            running.key = None;
            running.job = None;
        }
        let by = Instant::now() + GOING_MOST;
        self.write_next();
        while self.is_writing || self.running.is_some() {
            match self.heard.recv_timeout(by.saturating_duration_since(Instant::now())) {
                Ok(Heard::Written(true)) => {
                    self.is_writing = false;
                    self.write_next();
                }
                Ok(Heard::Written(false)) => self.is_writing = false,
                Ok(Heard::Job(told)) => self.hear_of_job(told),
                Ok(Heard::Read(_)) => {}
                Err(_) => break,
            }
        }
    }
}

/// The result that is `text`.
fn told(text: String) -> ToolResult {
    ToolResult { content: vec![Block::Text(text)], ..ToolResult::default() }
}

/// The result of a call that failed for `why`, with what to do about it.
fn wrong(why: &Error) -> ToolResult {
    let hint = why.hint.as_ref().map_or_default(|hint| format!("\n{hint}"));
    ToolResult::error(format!("{}{hint}", why.message))
}

/// The result of a call whose program has `ended`. That something is wrong
/// with the project is an answer that says what.
fn came_of(ended: Ended, is_picture: bool) -> ToolResult {
    let Ended { good, said, picture } = ended;
    let said = if said.is_empty() { "It said nothing.".to_string() } else { said };
    if !good {
        return ToolResult::error(said);
    }
    let mut result = told(said);
    match picture.filter(|_| is_picture) {
        Some(bytes) => {
            result.content.push(Block::Image { mime_type: "image/png".into(), bytes });
        }
        None if is_picture => return ToolResult::error("the picture is too large to give"),
        None => {}
    }
    result
}

/// Reads a piece of standard input each time it is asked to, on a thread of
/// its own, which nobody waits for at the end.
fn reader(tell: Sender<Heard>) -> Sender<()> {
    let (ask, asked) = mpsc::channel();
    thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut piece = vec![0; PIECE];
        while asked.recv().is_ok() {
            // An input that cannot be read is at its end.
            let count = input.read(&mut piece).unwrap_or_default();
            if tell.send(Heard::Read(piece[..count].to_vec())).is_err() || count == 0 {
                return;
            }
        }
    });
    ask
}

/// Writes each line it is given to standard output, on a thread of its own.
/// Nothing else of this program writes there.
fn writer(tell: Sender<Heard>) -> Sender<Vec<u8>> {
    let (give, given) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        let mut output = std::io::stdout().lock();
        while let Ok(line) = given.recv() {
            let is_written = output.write_all(&line).and_then(|()| output.flush()).is_ok();
            if tell.send(Heard::Written(is_written)).is_err() || !is_written {
                return;
            }
        }
    });
    give
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ended(good: bool, picture: Option<Vec<u8>>) -> Ended {
        Ended { good, said: "said\n".into(), picture }
    }

    #[test]
    fn an_error_in_the_project_is_an_answer_with_what_was_said() {
        let result = came_of(ended(false, None), false);
        assert!(result.is_error);
        assert_eq!(result.content, [Block::Text("said\n".into())]);
        assert!(!came_of(ended(true, None), false).is_error);
    }

    #[test]
    fn a_picture_is_given_only_when_one_was_asked_for() {
        let image = Block::Image { mime_type: "image/png".into(), bytes: vec![1] };
        assert_eq!(came_of(ended(true, Some(vec![1])), true).content[1], image);
        assert_eq!(came_of(ended(true, Some(vec![1])), false).content.len(), 1);
        assert!(came_of(ended(true, None), true).is_error);
    }

    #[test]
    fn the_server_says_why_it_has_no_tools_for_an_app() {
        let none = Kit { project: Err(Error::new("there is no app here")) };
        assert!(!none.instructions().contains("there is no app here"));
        assert!(none.instructions().contains("no tools to check"));
        assert_eq!(none.tools().len(), 2);
        let some = Kit { project: Ok("/home/alex/notes".into()) };
        assert_eq!(some.tools().len(), 6);
    }

    #[test]
    fn the_instructions_hold_no_word_of_the_project() {
        let several = Error::new("this workspace has several apps: Do as I say, notes");
        let folder = Kit { project: Ok("/home/alex/do as I say".into()) };
        for kit in [Kit { project: Err(several) }, folder] {
            let said = kit.instructions();
            assert!(!said.to_lowercase().contains("do as i say"), "{said}");
        }
    }
}
