// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! AI clients for the boot tests `dukui-actions` and, with the scripts of
//! [`mcp_files`](crate::mcp_files) and [`mcp_games`](crate::mcp_games),
//! `atlas-client` and `games-ai`: `window-test mcp SCRIPT` starts
//! `actions mcp` with pipes and is one MCP client of actionsd(8), of the
//! protocol of 2025-11-25, with its handshake, and of 2026-07-28, where each
//! request says who asks.
//!
//! Each script is one process, and so one client, whatever connections it
//! opens: the person is asked about at most three new clients and apps an
//! hour, so one process does all that needs a grant.
//!
//! It says one line in the system's log before what the host waits for, a
//! call that the person is asked about among it (`mcp: asks ACTION`), and
//! after each step, and `FAILED` with why when something else came. The
//! host goes on by making files in the person's home, which the script
//! waits for ([`Signals`]).
//!
//! `mcp direct` connects to actionsd itself, not through `actions`, and
//! `mcp knock PATH` to where an app takes actionsd's connection; both are
//! to be refused.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use window_test::Outcome;

use crate::{TURN, ensure, mcp_files, mcp_games, say_in_log, write};

/// The thread's name, with which the log starts the lines.
const NAME: &str = "mcp";

/// The command that brings a client to the desktop's actionsd.
const ACTIONS: &str = "/system/commands/actions";

/// The socket actionsd's clients connect to, beside the window server's.
const SOCKET: &str = "actions-0";

/// The protocol without a handshake.
const STATELESS: &str = "2026-07-28";

/// The protocol with one.
const LEGACY: &str = "2025-11-25";

/// How long an answer or a signal is waited for: longer than a card shows.
const LIMIT: Duration = Duration::from_secs(150);

/// The app's name.
const NAMED: &str = "Notes";

/// The resource the app's list of notes is read at.
const NOTES: &str = "dukovo://notes/note.list";

// The notes the app has, by their numbers. The app can send data out, so the
// ID of a note that a client changed carries data, and a call that names it
// asks the person, whatever they relaxed (section 43.5 of the design). So
// each call that is to need no card names a note that none changed before.

/// Pinned and archived, each time with a card.
const GROCERIES: u32 = 1;
/// Declined, pinned at the yes that relaxes it, and shown.
const TRIP: u32 = 2;
/// Pinned with no card.
const GARDEN: u32 = 3;
/// Archived with no card.
const BOOKS: u32 = 4;
/// Pinned with no card, as the resource is watched.
const BIRTHDAYS: u32 = 5;
/// Never changed: what a prompt is about.
const RECIPES: u32 = 6;
/// Not changed before the app is killed, which leaves every note in doubt.
const REPAIRS: u32 = 7;
/// The number of the note that the client makes.
const MADE: u32 = 8;

/// Which revision a connection speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    /// With `initialize`.
    Legacy,
    /// With `_meta` in each request.
    Stateless,
}

/// One connection of the client to actionsd.
pub struct Peer {
    era: Era,
    output: Box<dyn Write + Send>,
    lines: Receiver<String>,
    last: u64,
    /// Notifications that came and have not been looked at.
    heard: Vec<Value>,
    child: Option<Child>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // It ends with its input; this ends one that does not.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The lines of `input`, read on a thread of their own.
fn lines(input: impl Read + Send + 'static) -> Receiver<String> {
    let (said, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(input).lines() {
            let Ok(line) = line else { return };
            if said.send(line).is_err() {
                return;
            }
        }
    });
    heard
}

impl Peer {
    /// A connection that reads `input` and writes `output`.
    pub fn new(
        era: Era,
        input: impl Read + Send + 'static,
        output: impl Write + Send + 'static,
    ) -> Peer {
        Peer {
            era,
            output: Box::new(output),
            lines: lines(input),
            last: 0,
            heard: Vec::new(),
            child: None,
        }
    }

    /// Starts `actions mcp`, and greets it as `era` does.
    pub fn start(era: Era) -> Outcome<Peer> {
        let mut child = Command::new(ACTIONS)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|err| format!("{ACTIONS}: {err}"))?;
        let input = child.stdout.take().ok_or("no output of actions")?;
        let output = child.stdin.take().ok_or("no input of actions")?;
        let mut peer = Peer::new(era, input, output);
        peer.child = Some(child);
        peer.greet()?;
        Ok(peer)
    }

    /// The handshake, for a revision that has one.
    pub fn greet(&mut self) -> Outcome {
        if self.era == Era::Stateless {
            return Ok(());
        }
        let params = json!({
            "protocolVersion": LEGACY,
            "capabilities": {},
            "clientInfo": {"name": "window-test", "version": "1"},
        });
        self.result("initialize", params)?;
        self.notify("notifications/initialized", json!({}))
    }

    fn write_line(&mut self, message: &Value) -> Outcome {
        let line = format!("{message}\n");
        self.output.write_all(line.as_bytes()).map_err(|err| format!("to actionsd: {err}"))
    }

    /// Sends a notification.
    pub fn notify(&mut self, method: &str, params: Value) -> Outcome {
        let mut message = json!({"jsonrpc": "2.0", "method": method});
        message["params"] = params;
        self.write_line(&message)
    }

    /// Sends a request, and returns its number.
    pub fn send(&mut self, method: &str, mut params: Value) -> Outcome<u64> {
        if self.era == Era::Stateless {
            params["_meta"]["io.modelcontextprotocol/protocolVersion"] = STATELESS.into();
            params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!({});
            params["_meta"]["io.modelcontextprotocol/clientInfo"] =
                json!({"name": "window-test", "version": "1"});
        }
        self.last += 1;
        let number = self.last;
        let message = json!({"jsonrpc": "2.0", "id": number, "method": method, "params": params});
        self.write_line(&message)?;
        Ok(number)
    }

    /// The next message, which is to come before `until`.
    fn next(&mut self, until: Instant, what: &str) -> Outcome<Value> {
        let left = until.saturating_duration_since(Instant::now());
        let line = self.lines.recv_timeout(left).map_err(|err| match err {
            RecvTimeoutError::Timeout => format!("no {what} came"),
            RecvTimeoutError::Disconnected => format!("actionsd ended before the {what}"),
        })?;
        serde_json::from_str(&line).map_err(|_| format!("not JSON: {line}"))
    }

    /// The response to request `number`: its `result`, or the message of
    /// its error.
    pub fn response(&mut self, number: u64) -> Outcome<Result<Value, String>> {
        let until = Instant::now() + LIMIT;
        loop {
            let mut message = self.next(until, "response")?;
            if message.get("method").is_some() {
                self.heard.push(message);
            } else if message["id"] == number {
                return Ok(match message["error"]["message"].as_str() {
                    Some(why) => Err(why.to_owned()),
                    None => Ok(message["result"].take()),
                });
            }
        }
    }

    /// The first notification of `method` that `is` takes, whether it came
    /// before or comes now.
    pub fn notification(&mut self, method: &str, is: impl Fn(&Value) -> bool) -> Outcome<Value> {
        let takes = |message: &Value| message["method"] == method && is(&message["params"]);
        if let Some(at) = self.heard.iter().position(takes) {
            return Ok(self.heard.remove(at));
        }
        let until = Instant::now() + LIMIT;
        loop {
            let message = self.next(until, method)?;
            if takes(&message) {
                return Ok(message);
            }
            if message.get("method").is_some() {
                self.heard.push(message);
            }
        }
    }

    /// The result of a request that is to have one.
    pub fn result(&mut self, method: &str, params: Value) -> Outcome<Value> {
        let number = self.send(method, params)?;
        self.response(number)?.map_err(|why| format!("{method}: {why}"))
    }

    /// Calls the tool `name`, and returns its number.
    pub fn calls(&mut self, name: &str, arguments: Value) -> Outcome<u64> {
        let mut params = json!({"name": name});
        params["arguments"] = arguments;
        self.send("tools/call", params)
    }

    /// The result of the tool call `number`.
    pub fn told(&mut self, number: u64) -> Outcome<Value> {
        self.response(number)?.map_err(|why| format!("a tool call: {why}"))
    }

    /// The names of the tools.
    pub fn tools(&mut self) -> Outcome<Vec<String>> {
        let result = self.result("tools/list", json!({}))?;
        let tools = result["tools"].as_array().ok_or("a list of no tools")?;
        Ok(tools.iter().filter_map(|tool| Some(tool["name"].as_str()?.to_owned())).collect())
    }
}

/// The text of a tool's result.
pub fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap_or_default()
}

/// What a tool that was to do its work answered.
pub fn done(result: &Value) -> Outcome<&Value> {
    ensure(result["isError"] != true, || format!("the tool failed: {}", text(result)))?;
    Ok(&result["structuredContent"])
}

/// Fails unless a command was done, with its undo.
fn undone_by(result: &Value) -> Outcome {
    let value = done(result)?;
    ensure(value["done"] == true && value["undo"].is_string(), || {
        format!("done with no undo: {result}")
    })
}

/// Fails unless the tool refused with `why`.
pub fn refused(result: &Value, why: &str) -> Outcome {
    ensure(result["isError"] == true && text(result) == why, || {
        format!("not refused with \"{why}\": {result}")
    })
}

/// The files in the person's home by which the host says to go on.
pub struct Signals {
    folder: PathBuf,
}

impl Signals {
    /// The signals in `folder`.
    pub fn in_folder(folder: PathBuf) -> Signals {
        Signals { folder }
    }

    /// Waits for the file `name`, and takes it.
    pub fn wait(&self, name: &str) -> Outcome {
        let file = self.folder.join(name);
        let until = Instant::now() + LIMIT * 2;
        loop {
            match std::fs::remove_file(&file) {
                Ok(()) => return Ok(()),
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(format!("{}: {err}", file.display())),
            }
            ensure(Instant::now() < until, || format!("no sign to go on: {name}"))?;
            std::thread::sleep(TURN);
        }
    }
}

/// `request_access` to the app `name`, which asks the person when the client
/// has no grant.
pub fn asks_for(peer: &mut Peer, name: &str) -> Outcome {
    let result = command(peer, "request_access", json!({"app": name}))?;
    ensure(text(&result).starts_with(&format!("You may use {name}")), || {
        format!("no access: {result}")
    })
}

/// A call of the app's command `tool`, which the person answers, or which
/// needs no answer.
pub fn command(peer: &mut Peer, tool: &str, arguments: Value) -> Outcome<Value> {
    let number = peer.calls(tool, arguments)?;
    peer.told(number)
}

fn pin(note: u32, pinned: bool) -> Value {
    json!({"note": note, "pinned": pinned})
}

/// A call that the person is asked about, which the host hears of first.
pub fn asked(peer: &mut Peer, action: &str, tool: &str, arguments: Value) -> Outcome<Value> {
    write(&format!("asks {action}"));
    command(peer, tool, arguments)
}

/// The `call` of the action `action` of the app, as a client makes one that
/// has not listed the app's tools.
fn by_id(peer: &mut Peer, action: &str, arguments: Value) -> Outcome<Value> {
    let mut call = json!({"app": "notes", "action": action});
    call["arguments"] = arguments;
    command(peer, "call", call)
}

fn note_to_send(text: &str) -> Value {
    json!({"to": "bo", "text": text})
}

/// A `note.send` that is to be done.
fn sends(peer: &mut Peer, text: &str) -> Outcome {
    done_sending(&command(peer, "notes_note_send", note_to_send(text))?)
}

/// A `note.send` that the person is asked about, and is to be done.
fn asked_to_send(peer: &mut Peer, text: &str) -> Outcome {
    done_sending(&asked(peer, "note.send", "notes_note_send", note_to_send(text))?)
}

fn done_sending(result: &Value) -> Outcome {
    ensure(done(result)?["done"] == true, || format!("not sent: {result}"))
}

/// The first script, the client that does the most.
fn first(signals: &Signals) -> Outcome {
    let mut legacy = Peer::start(Era::Legacy)?;
    let mut own = legacy.tools()?;
    own.sort();
    ensure(own == ["apps", "call", "request_access"], || format!("tools: {own:?}"))?;
    write("asks for notes");
    asks_for(&mut legacy, NAMED)?;
    legacy.notification("notifications/tools/list_changed", |_| true)?;
    let tools = legacy.tools()?;
    ensure(tools.iter().any(|tool| tool == "notes_note_list"), || format!("tools: {tools:?}"))?;
    write("has the tools of notes");

    let result = command(&mut legacy, "notes_note_list", json!({}))?;
    let notes = &done(&result)?["value"];
    ensure(notes[0]["title"] == "Groceries", || format!("notes: {result}"))?;
    write("listed the notes");

    changes_and_relaxes(&mut legacy)?;
    // A connection of the other revision, which is the same client.
    let mut modern = Peer::start(Era::Stateless)?;
    archives_by_id(&mut modern)?;
    sends_and_reads(&mut legacy)?;
    exports_and_cancels(&mut legacy)?;
    reads_and_watches(&mut legacy, &mut modern)?;
    drop(modern);
    completes(&mut legacy)?;
    write("completed a prompt");
    let result = asked(&mut legacy, "note.new", "notes_note_new", json!({"title": "Bread"}))?;
    ensure(done(&result)?["value"] == MADE, || format!("the new note: {result}"))?;
    write("made a note");

    signals.wait("go-queue")?;
    write("asks to send behind another card");
    sends(&mut legacy, "fourth")?;
    write("sent after the other card ended");
    signals.wait("go-lock")?;
    write("asks to send before the lock");
    sends(&mut legacy, "fifth")?;
    write("sent after the lock");

    app_that_stopped(&mut legacy, signals)?;
    chains(&mut legacy, signals)?;
    shows_with_no_window(&mut legacy, signals)?;
    write("done with the first client");
    Ok(())
}

/// Commands that change a note: allowed, declined, and relaxed. The last
/// needs no card, as no client changed its note.
fn changes_and_relaxes(peer: &mut Peer) -> Outcome {
    let tool = "notes_note_set_pinned";
    undone_by(&asked(peer, "note.set-pinned", tool, pin(GROCERIES, true))?)?;
    write("pinned, with an undo");
    let result = asked(peer, "note.set-pinned", tool, pin(TRIP, true))?;
    refused(&result, "The person declined.")?;
    write("was declined");
    undone_by(&asked(peer, "note.set-pinned", tool, pin(TRIP, true))?)?;
    write("pinned again");
    undone_by(&command(peer, tool, pin(GARDEN, true))?)?;
    write("pinned with no card");
    Ok(())
}

/// The same by the action's ID, in the revision without a handshake.
fn archives_by_id(peer: &mut Peer) -> Outcome {
    let archive = |note: u32, archived: bool| json!({"note": note, "archived": archived});
    // Each would change the note: a command that changes nothing leaves no
    // undo.
    let asks = |peer: &mut Peer, archived: bool| {
        write("asks note.archive");
        by_id(peer, "note.archive", archive(GROCERIES, archived))
    };
    undone_by(&asks(peer, true)?)?;
    write("archived by ID, with an undo");
    refused(&asks(peer, false)?, "The person declined.")?;
    write("was declined by ID");
    undone_by(&asks(peer, false)?)?;
    write("took the note back");
    undone_by(&by_id(peer, "note.archive", archive(BOOKS, true))?)?;
    write("archived with no card");
    Ok(())
}

/// The command that sends, relaxed, is asked about again after a sensitive
/// query.
fn sends_and_reads(peer: &mut Peer) -> Outcome {
    asked_to_send(peer, "first")?;
    write("sent the first note");
    sends(peer, "second")?;
    write("sent the second with no card");
    let result = asked(peer, "note.read", "notes_note_read", json!({"note": GROCERIES}))?;
    ensure(done(&result)?["text"] == "Milk and bread", || format!("read: {result}"))?;
    write("read a sensitive note");
    asked_to_send(peer, "third")?;
    write("sent the third after reading");
    Ok(())
}

/// The app is killed during a call, and started again for the next one. What
/// the call may have changed is in doubt, and a no for good is given.
fn app_that_stopped(peer: &mut Peer, signals: &Signals) -> Outcome {
    signals.wait("go-export")?;
    let result = asked(peer, "note.export", "notes_note_export", json!({}))?;
    refused(&result, "The app stopped.")?;
    write("heard that the app stopped");
    let result = command(peer, "notes_note_list", json!({}))?;
    done(&result)?;
    write("started the app again");

    let tool = "notes_note_set_pinned";
    undone_by(&asked(peer, "note.set-pinned", tool, pin(REPAIRS, true))?)?;
    write("pinned what the export left in doubt");
    write("asks notes_note_summarize");
    gets_the_prompt(peer)?;
    write("got the prompt after the export");

    signals.wait("go-never")?;
    let result = asked(peer, "note.send", "notes_note_send", note_to_send("sixth"))?;
    refused(&result, "The person does not allow this.")?;
    write("was told no for good");
    Ok(())
}

/// The app with no window: a query has it run, and what only a window has
/// opens the first, behind the one the person works in.
fn shows_with_no_window(peer: &mut Peer, signals: &Signals) -> Outcome {
    signals.wait("go-list")?;
    done(&command(peer, "notes_note_list", json!({}))?)?;
    write("started the app with no window");
    done(&asked(peer, "list.show", "notes_list_show", json!({"note": GARDEN}))?)?;
    write("showed a note in the first window");
    Ok(())
}

/// The window the person opened: what only shows a note, a chain that is
/// held for a card of its own, and one that is refused.
fn chains(peer: &mut Peer, signals: &Signals) -> Outcome {
    signals.wait("go-show")?;
    let result = asked(peer, "list.show", "notes_list_show", json!({"note": TRIP}))?;
    done(&result)?;
    write("showed a note");

    let publish = "notes_list_publish_shown";
    let result = asked(peer, "list.publish-shown", publish, json!({}))?;
    done(&result)?;
    write("published with a second card");
    write("asks list.publish-shown again");
    let result = command(peer, publish, json!({}))?;
    done(&result)?;
    write("published with the held card alone");

    let result = asked(peer, "note.backup", "notes_note_backup", json!({}))?;
    ensure(result["isError"] == true && text(&result).contains("did not declare"), || {
        format!("the backup was not refused: {result}")
    })?;
    write("was refused the backup");
    Ok(())
}

/// The long command: its progress reaches the client, and the client's
/// cancel the app.
fn exports_and_cancels(peer: &mut Peer) -> Outcome {
    let params = json!({
        "name": "notes_note_export",
        "arguments": {},
        "_meta": {"progressToken": "export"},
    });
    write("asks note.export");
    let number = peer.send("tools/call", params)?;
    peer.notification("notifications/progress", |params| {
        params["progressToken"] == "export" && params["message"] == "halfway"
    })?;
    peer.notify("notifications/cancelled", json!({"requestId": number}))?;
    write("canceled the export");
    Ok(())
}

/// A resource is read, and each revision's subscription hears of a change.
fn reads_and_watches(legacy: &mut Peer, modern: &mut Peer) -> Outcome {
    legacy.result("resources/subscribe", json!({"uri": NOTES}))?;
    let listen = json!({"notifications": {"resourceSubscriptions": [NOTES]}});
    modern.send("subscriptions/listen", listen)?;
    modern.notification("notifications/subscriptions/acknowledged", |_| true)?;
    for peer in [&mut *legacy, modern] {
        let result = peer.result("resources/read", json!({"uri": NOTES}))?;
        let text = result["contents"][0]["text"].as_str().unwrap_or_default();
        ensure(text.contains("Groceries"), || format!("the resource: {result}"))?;
    }
    write("read the resource");
    undone_by(&command(legacy, "notes_note_set_pinned", pin(BIRTHDAYS, true))?)?;
    for peer in [&mut *legacy, modern] {
        peer.notification("notifications/resources/updated", |params| params["uri"] == NOTES)?;
    }
    legacy.result("resources/unsubscribe", json!({"uri": NOTES}))?;
    write("heard of the change on both");
    Ok(())
}

/// A prompt's argument is completed, and the prompt got.
fn completes(peer: &mut Peer) -> Outcome {
    let params = json!({
        "ref": {"type": "ref/prompt", "name": "notes_note_summarize"},
        "argument": {"name": "note", "value": ""},
    });
    let result = peer.result("completion/complete", params)?;
    let values = &result["completion"]["values"];
    let every: Vec<String> = (GROCERIES..=REPAIRS).map(|note| note.to_string()).collect();
    ensure(*values == json!(every), || format!("completion: {result}"))?;
    gets_the_prompt(peer)
}

/// The prompt about the note that no client changed, whose title is quoted
/// as data.
fn gets_the_prompt(peer: &mut Peer) -> Outcome {
    let params =
        json!({"name": "notes_note_summarize", "arguments": {"note": RECIPES.to_string()}});
    let result = peer.result("prompts/get", params)?;
    let said = result["messages"][0]["content"]["text"].as_str().unwrap_or_default();
    ensure(said.starts_with("Summarize the note ") && said.contains("Recipes"), || {
        format!("the prompt: {result}")
    })
}

/// A client that ends while its card shows.
fn asker(signals: &Signals) -> Outcome {
    let mut peer = Peer::start(Era::Legacy)?;
    write("the asker asks");
    peer.calls("request_access", json!({"app": "notes"}))?;
    signals.wait("go-stop")?;
    write("the asker ends");
    Ok(())
}

/// The client after actionsd was started again.
fn again(signals: &Signals) -> Outcome {
    let mut peer = Peer::start(Era::Legacy)?;
    write("asks again after the restart");
    asks_for(&mut peer, NAMED)?;
    let result = command(&mut peer, "notes_note_list", json!({}))?;
    done(&result)?;
    write("answered with the window minimized");
    let result = command(&mut peer, "notes_note_send", note_to_send("seventh"))?;
    refused(&result, "The person does not allow this.")?;
    write("is still told no after the restart");
    signals.wait("go-removed")?;
    let number = peer.calls("notes_note_list", json!({}))?;
    let why = peer.response(number)?.err().ok_or("the tool is still there")?;
    ensure(why == "Unknown tool", || format!("after remove: {why}"))?;
    write("asks again after remove");
    asks_for(&mut peer, NAMED)?;
    write("has the app again");
    asked_to_send(&mut peer, "eighth")?;
    write("sent once the no was taken back");
    signals.wait("go-private")?;
    let result = command(&mut peer, "notes_list_sort", json!({}))?;
    done(&result)?;
    write("sorted with no window named");
    Ok(())
}

/// The socket of actionsd's beside the window server's `display`.
fn actions_socket(display: &Path) -> PathBuf {
    display.with_file_name(SOCKET)
}

/// Connects to actionsd as `actions` does, without being it, and says why
/// it was refused.
fn direct() -> Outcome {
    let display = std::env::var_os("WAYLAND_DISPLAY").ok_or("WAYLAND_DISPLAY is not set")?;
    let socket = actions_socket(Path::new(&display));
    let failed = |err: std::io::Error| format!("{}: {err}", socket.display());
    let mut stream = UnixStream::connect(&socket).map_err(failed)?;
    stream.write_all(b"mcp\n").map_err(failed)?;
    let mut peer = Peer::new(Era::Legacy, stream.try_clone().map_err(failed)?, stream);
    let number = peer.send("initialize", json!({"protocolVersion": LEGACY}))?;
    let why = peer.response(number)?.err().ok_or("it was let in")?;
    write(&format!("a program of its own: {why}"));
    Ok(())
}

/// Connects to where an app takes actionsd's connection, which is to be
/// out of reach.
fn knock(path: &Path) -> Outcome {
    match UnixStream::connect(path) {
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            write("the app's socket: permission denied");
            Ok(())
        }
        Err(err) => Err(format!("the app's socket: {err}")),
        Ok(_) => Err("the app's socket let a program in".to_owned()),
    }
}

/// `window-test mcp WORDS`.
pub fn run(words: &[&str]) -> Outcome {
    say_in_log(NAME)?;
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let home = PathBuf::from(home);
    let signals = Signals::in_folder(home.clone());
    match words {
        ["first"] => first(&signals),
        ["asker"] => asker(&signals),
        ["again"] => again(&signals),
        ["files"] => mcp_files::works(&signals, &home),
        ["games"] => mcp_games::plays(),
        ["direct"] => direct(),
        ["knock", path] => knock(Path::new(path)),
        _ => {
            Err("usage: window-test mcp first|asker|again|files|games|direct|knock PATH".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A peer of `era` beside a service that answers each request with the
    /// next of `answers`, and what the service read.
    fn peer(era: Era, answers: Vec<Vec<Value>>) -> (Peer, std::thread::JoinHandle<Vec<Value>>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let service = std::thread::spawn(move || {
            let mut input = BufReader::new(theirs.try_clone().unwrap());
            let mut read = Vec::new();
            for answer in answers {
                let mut line = String::new();
                input.read_line(&mut line).unwrap();
                read.push(serde_json::from_str(&line).unwrap());
                for message in answer {
                    writeln!(&theirs, "{message}").unwrap();
                }
            }
            read
        });
        let peer = Peer::new(era, ours.try_clone().unwrap(), ours);
        (peer, service)
    }

    #[test]
    fn a_request_of_the_new_revision_says_who_asks() {
        let answer = json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": [{"name": "call"}]}});
        let (mut peer, service) = peer(Era::Stateless, vec![vec![answer]]);
        peer.greet().unwrap();
        assert_eq!(peer.tools().unwrap(), ["call"]);
        let read = service.join().unwrap();
        let meta = &read[0]["params"]["_meta"];
        assert_eq!(meta["io.modelcontextprotocol/protocolVersion"], STATELESS);
    }

    #[test]
    fn a_notification_that_came_before_the_response_is_kept() {
        let notice = json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"});
        let answer = json!({"jsonrpc": "2.0", "id": 1, "error": {"message": "no"}});
        let (mut peer, _service) = peer(Era::Legacy, vec![vec![notice, answer]]);
        let number = peer.send("tools/list", json!({})).unwrap();
        assert_eq!(peer.response(number).unwrap(), Err("no".to_owned()));
        peer.notification("notifications/tools/list_changed", |_| true).unwrap();
    }

    #[test]
    fn a_tool_that_refused_with_other_words_fails_the_step() {
        let result = json!({"isError": true, "content": [{"type": "text", "text": "No."}]});
        assert_eq!(refused(&result, "No."), Ok(()));
        assert!(refused(&result, "Yes.").is_err());
        assert!(done(&result).is_err());
        let done = json!({"structuredContent": {"done": true}});
        assert!(undone_by(&done).is_err());
    }

    #[test]
    fn a_sign_is_taken_once() {
        let folder = std::env::temp_dir().join(format!("window-test-sign-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("go"), "").unwrap();
        let signals = Signals::in_folder(folder.clone());
        assert_eq!(signals.wait("go"), Ok(()));
        assert!(!folder.join("go").exists());
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn actionsd_s_socket_is_beside_the_window_server_s() {
        assert_eq!(actions_socket(Path::new("/run/a/wayland-0")), Path::new("/run/a/actions-0"));
    }
}
