// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app with actions, `org.example.notes`: the app's side of the boot
//! test `dukui-actions` (ADRs 1044, 1045 and 1098), where actionsd(8) and
//! `actions` are the real ones.
//!
//! `window-test ai-app` runs in the app's sandbox. It listens in its own
//! `/tmp`, where bundled(8) brings actionsd to it, and speaks
//! [`dukui_actions_protocol`] as a scripted app: two notes in memory, words
//! for its cards, answers, undo, progress, cancel, and a window of
//! window-test's when a command shows one. It ends when actionsd lets it
//! go. A sandbox has no way to the log, so it says what it is told in the
//! file `said` of its own data, which `window-test relays` passes on.
//!
//! `window-test mcp manifest FILE` adds the `actions` section to the
//! manifest that `bundle new` wrote ([`write_manifest`]).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use dukui_actions_protocol::frame::{Frames, frame};
use dukui_actions_protocol::{
    Arguments, AskNumber, Call, CallNumber, End, FromApp, Go, Line, Message, Piece, Shown, ToApp,
    VERSION,
};
use serde_json::{Value, json};
use sysapi::poll::wait_readable;
use window_test::{Client, Outcome};

use crate::{TURN, say_in, write};

/// The bundle's ID, after which actionsd's way to the app is named.
const ID: &str = "org.example.notes";

/// The app's name, as cards and answers say it. `bundle new` has only the
/// folder's name to give.
const APP_NAME: &str = "Notes";

/// The file among the app's own data that has what it says.
const SAID: &str = "said";

/// Where the app listens, in the `/tmp` that is its own.
const FOLDER: &str = "/tmp/runtime/dukui";

/// The display permission, which the app needs for its window.
const DISPLAY: &str = "display";

/// A note of the app's.
#[derive(Debug)]
struct Note {
    id: &'static str,
    title: &'static str,
    text: &'static str,
    pinned: bool,
    archived: bool,
}

/// What the app does besides telling actionsd, in the order to do it.
#[derive(Debug, PartialEq)]
pub enum Out {
    /// Tells actionsd.
    Send(FromApp),
    /// Says a line in the log.
    Say(String),
    /// Shows its window.
    Show,
}

/// A call that waits for the person's yes.
#[derive(Debug)]
struct Asked {
    action: String,
    arguments: Arguments,
    client: String,
    shown: Shown,
}

/// The app's state.
#[derive(Debug)]
pub struct Notes {
    notes: [Note; 2],
    /// How many times it ran each action, and was asked about each.
    runs: BTreeMap<String, u32>,
    asks: BTreeMap<String, u32>,
    waiting: BTreeMap<CallNumber, Asked>,
    watched: Vec<u32>,
    exporting: Option<CallNumber>,
}

impl Default for Notes {
    fn default() -> Notes {
        let note = |id, title, text| Note { id, title, text, pinned: false, archived: false };
        Notes {
            notes: [note("1", "Groceries", "Milk and bread"), note("2", "Trip", "Train at nine")],
            runs: BTreeMap::new(),
            asks: BTreeMap::new(),
            waiting: BTreeMap::new(),
            watched: Vec::new(),
            exporting: None,
        }
    }
}

fn counted(counts: &mut BTreeMap<String, u32>, action: &str) -> u32 {
    let count = counts.entry(action.to_owned()).or_default();
    *count += 1;
    *count
}

fn text<'a>(arguments: &'a Arguments, name: &str) -> &'a str {
    arguments.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// What the app says to actionsd first: how things are, with no window.
pub fn hello() -> FromApp {
    FromApp::Hello {
        version: VERSION,
        windows: Vec::new(),
        documents: Vec::new(),
        marks: Vec::new(),
    }
}

impl Notes {
    /// What the app does about `message`.
    pub fn take(&mut self, message: ToApp) -> Vec<Out> {
        match message {
            ToApp::Call(call) => self.call(call),
            ToApp::Run { call, said_yes_to } => match self.waiting.remove(&call) {
                Some(asked) if asked.shown.digest() == said_yes_to => {
                    self.run(call, &asked.action, &asked.arguments, &asked.client)
                }
                _ => {
                    let why = "the yes is for other words than the card's".to_owned();
                    vec![
                        Out::Say(format!("FAILED {why}")),
                        Out::Send(ended(call, End::Failed { why })),
                    ]
                }
            },
            ToApp::Cancel { call } => {
                self.waiting.remove(&call);
                if self.exporting.take_if(|exporting| *exporting == call).is_some() {
                    vec![Out::Say("cancels note.export".to_owned())]
                } else {
                    Vec::new()
                }
            }
            ToApp::Watch { queries } => {
                self.watched = queries.iter().map(|query| query.number).collect();
                Vec::new()
            }
            ToApp::Complete { ask, typed, .. } => self.complete(ask, &typed),
            ToApp::Prompt { ask, arguments, .. } => self.prompt(ask, &arguments),
            // It leaves no marks, and holds no work of its own.
            ToApp::Hello { .. } | ToApp::Answered { .. } | ToApp::EndMarks { .. } => Vec::new(),
        }
    }

    fn call(&mut self, call: Call) -> Vec<Out> {
        let Call { call, client, action, arguments, go, .. } = call;
        match go {
            Go::Run => self.run(call, &action, &arguments, &client.name),
            Go::Ask => {
                let shown = self.shown(&action, &arguments);
                let count = counted(&mut self.asks, &action);
                let said = format!("asks {action} for {}, {count}", client.name);
                let asked = Asked { action, arguments, client: client.name, shown: shown.clone() };
                self.waiting.insert(call, asked);
                vec![Out::Say(said), Out::Send(FromApp::Ready { call, shown })]
            }
        }
    }

    fn note(&self, arguments: &Arguments) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == text(arguments, "note"))
    }

    /// The words of the card about a call of `action`.
    fn shown(&self, action: &str, arguments: &Arguments) -> Shown {
        let words = match action {
            "note.read" => "read the note",
            "note.set-pinned" => "pin or unpin the note",
            "note.archive" => "archive the note",
            "note.send" => "send a note",
            "note.export" => "export your notes",
            _ => "do something",
        };
        let mut says = vec![Piece::Words(words.to_owned())];
        if let Some(note) = self.note(arguments) {
            says.push(Piece::Name(note.title.to_owned()));
        }
        let lines = ["to", "text"]
            .into_iter()
            .filter_map(|name| {
                let value = arguments.get(name)?.as_str()?;
                Some(Line { label: name.to_owned(), value: value.to_owned() })
            })
            .collect();
        Shown { says, lines, question: String::new(), items: Vec::new(), acts_on: None }
    }

    fn run(
        &mut self,
        call: CallNumber,
        action: &str,
        arguments: &Arguments,
        client: &str,
    ) -> Vec<Out> {
        let count = counted(&mut self.runs, action);
        let mut out = vec![Out::Say(format!("runs {action} for {client}, {count}"))];
        let note = self.notes.iter_mut().find(|note| note.id == text(arguments, "note"));
        let end = match (action, note) {
            ("note.list", _) => {
                let notes: Vec<Value> = self
                    .notes
                    .iter()
                    .map(|note| json!({"id": note.id, "title": note.title, "pinned": note.pinned}))
                    .collect();
                End::Value { value: json!({ "notes": notes }) }
            }
            ("note.read", Some(note)) => {
                End::Value { value: json!({"title": note.title, "text": note.text}) }
            }
            ("note.set-pinned" | "note.archive", Some(note)) => {
                let (name, state) = if action == "note.archive" {
                    ("archived", &mut note.archived)
                } else {
                    ("pinned", &mut note.pinned)
                };
                let to = arguments.get(name).and_then(Value::as_bool).unwrap_or_default();
                let changed = *state != to;
                *state = to;
                let undo = Some(format!("Set {} back", note.title));
                out.push(Out::Send(ended(call, End::Done { undo })));
                if changed && !self.watched.is_empty() {
                    let queries = self.watched.clone();
                    out.push(Out::Send(FromApp::Changed { queries }));
                }
                return out;
            }
            ("note.send", _) => {
                out.push(Out::Say(format!("sends {}", text(arguments, "text"))));
                End::Done { undo: None }
            }
            ("note.export", _) => {
                self.exporting = Some(call);
                out.push(Out::Say(format!("exports as process {}", std::process::id())));
                out.push(Out::Send(FromApp::Progress {
                    call,
                    part: Some(0.5),
                    text: "halfway".to_owned(),
                }));
                return out;
            }
            ("note.show", Some(note)) => {
                out.push(Out::Say(format!("shows {}", note.title)));
                out.push(Out::Show);
                End::Done { undo: None }
            }
            _ => End::Failed { why: format!("{action} is nothing the app does") },
        };
        out.push(Out::Send(ended(call, end)));
        out
    }

    fn complete(&mut self, ask: AskNumber, typed: &str) -> Vec<Out> {
        let values = self.notes.iter().map(|note| note.id);
        let values = values.filter(|id| id.starts_with(typed)).map(str::to_owned).collect();
        vec![
            Out::Say("completes a note".to_owned()),
            Out::Send(FromApp::Completed { ask, values, more: false }),
        ]
    }

    fn prompt(&mut self, ask: AskNumber, arguments: &Arguments) -> Vec<Out> {
        let messages = match self.note(arguments) {
            Some(note) => Ok(vec![Message::Text {
                assistant: false,
                text: format!("Summarize the note {}.", note.title),
            }]),
            None => Err("there is no such note".to_owned()),
        };
        vec![Out::Say("says the prompt".to_owned()), Out::Send(FromApp::Prompted { ask, messages })]
    }
}

fn ended(call: CallNumber, end: End) -> FromApp {
    FromApp::Ended { call, end, touched: Vec::new() }
}

/// An action of the manifest, with the parts that vary.
fn action(id: &str, kind: &str, risk: &str, input: &Value) -> Value {
    let name = id.replace(['.', '-'], "_");
    json!({
        "id": id,
        "kind": kind,
        "owner": "model",
        "name": name,
        "description": format!("What {id} does in this app."),
        "label": id.replace('.', "-"),
        "input_schema": input,
        "risk": risk,
        "scriptable": true,
    })
}

/// A schema of an object with `properties`, each of them required.
fn object(properties: &Value) -> Value {
    let required: Vec<&String> =
        properties.as_object().into_iter().flat_map(|p| p.keys()).collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
        "$defs": {"note-id": {"type": "string", "pattern": "^[0-9]{1,20}$"}},
    })
}

/// What a command answers: that it is done, and how to undo it.
fn done() -> Value {
    json!({
        "type": "object",
        "properties": {"done": {"type": "boolean", "const": true}, "undo": {"type": "string"}},
        "required": ["done"],
        "additionalProperties": false,
    })
}

/// The `actions` section of the app's manifest.
pub fn actions() -> Value {
    let note = json!({"$ref": "#/$defs/note-id"});
    let flag = json!({"type": "boolean"});
    let words = json!({"type": "string", "maxLength": 100});
    let of_note = json!({ "note": note });
    let mut list = action("note.list", "query", "read", &object(&json!({})));
    list["output_schema"] = object(&json!({"notes": {
        "type": "array",
        "items": {
            "type": "object",
            "properties": {"id": note, "title": {"type": "string"}, "pinned": flag},
            "required": ["id", "title", "pinned"],
            "additionalProperties": false,
        },
    }}));
    let mut read = action("note.read", "query", "sensitive", &object(&of_note));
    let answer = json!({"title": {"type": "string"}, "text": {"type": "string"}});
    read["output_schema"] = object(&answer);
    let pinned = object(&json!({"note": note, "pinned": flag}));
    let archived = object(&json!({"note": note, "archived": flag}));
    let sent = object(&json!({"to": words, "text": words}));
    let mut commands = [
        action("note.set-pinned", "command", "change", &pinned),
        action("note.archive", "command", "change", &archived),
        action("note.send", "command", "change", &sent),
        action("note.export", "command", "change", &object(&json!({}))),
        action("note.show", "command", "view", &object(&of_note)),
    ];
    for command in &mut commands {
        command["output_schema"] = done();
        command["local"] = true.into();
    }
    // What leaves the machine is not `local`, and says what it uses.
    commands[2]["local"] = false.into();
    commands[2]["uses"] = json!(["network.outbound"]);
    commands[3]["long"] = true.into();
    commands[4]["owner"] = "component".into();
    let mut prompt = action("note.summarize", "prompt", "read", &object(&of_note));
    list["local"] = true.into();
    read["local"] = true.into();
    prompt["local"] = true.into();
    let mut all = vec![list, read];
    all.extend(commands);
    all.push(prompt);
    json!({
        "description": "Keeps your notes.",
        "kinds": ["notes"],
        "sends_out": true,
        "ids": ["note-id"],
        "list": all,
    })
}

/// `manifest`, the text of a manifest.json, with the app's name, its
/// `actions` and the permission to show its window.
pub fn with_actions(manifest: &str) -> Outcome<String> {
    let mut manifest: Value =
        serde_json::from_str(manifest).map_err(|err| format!("the manifest: {err}"))?;
    let object = manifest.as_object_mut().ok_or("the manifest is no object")?;
    object.insert("name".to_owned(), APP_NAME.into());
    object.insert("permissions".to_owned(), json!({ DISPLAY: {"need": "required"} }));
    object.insert("actions".to_owned(), actions());
    serde_json::to_string_pretty(&manifest).map_err(|err| err.to_string())
}

/// Rewrites the manifest.json at `file` with [`with_actions`].
pub fn write_manifest(file: &Path) -> Outcome {
    let failed = |err: std::io::Error| format!("{}: {err}", file.display());
    let manifest = std::fs::read_to_string(file).map_err(failed)?;
    std::fs::write(file, with_actions(&manifest)?).map_err(failed)
}

/// The app at the other end of `stream`, until that ends. `show` shows the
/// window, and `turn` keeps it going between the messages.
pub fn serve(
    mut stream: UnixStream,
    show: &mut dyn FnMut() -> Outcome,
    turn: &mut dyn FnMut() -> Outcome,
) -> Outcome {
    let lost = |err: std::io::Error| format!("actionsd's connection: {err}");
    let send = |stream: &mut UnixStream, message: &FromApp| -> Outcome {
        let bytes = frame(message).map_err(|fault| fault.to_string())?;
        stream.write_all(&bytes).map_err(lost)
    };
    send(&mut stream, &hello())?;
    let mut notes = Notes::default();
    let mut frames = Frames::<ToApp>::default();
    let mut chunk = [0; 4096];
    loop {
        // By poll: Dukovo's local sockets take no read timeout.
        if wait_readable(&stream, TURN).map_err(lost)? {
            match stream.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(count) => frames.take(&chunk[..count]),
                Err(err) if err.kind() == ErrorKind::ConnectionReset => return Ok(()),
                Err(err) => return Err(lost(err)),
            }
        }
        while let Some(message) = frames.message().map_err(|fault| fault.to_string())? {
            for out in notes.take(message) {
                match out {
                    Out::Send(message) => send(&mut stream, &message)?,
                    Out::Say(line) => write(&line),
                    Out::Show => show()?,
                }
            }
        }
        turn()?;
    }
}

/// The app's program.
pub fn run() -> Outcome {
    let failed = |what: &str| {
        let what = what.to_owned();
        move |err: std::io::Error| format!("{what}: {err}")
    };
    let data = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let said = Path::new(&data).join(SAID);
    let said = File::options().append(true).create(true).open(said).map_err(failed(SAID))?;
    say_in(said)?;
    write(&format!("runs as process {}", std::process::id()));
    std::fs::create_dir_all(FOLDER).map_err(failed(FOLDER))?;
    let socket = format!("{FOLDER}/{ID}.sock");
    // One that an earlier run of the app left is in the way.
    match std::fs::remove_file(&socket) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(failed(&socket)(err)),
        _ => {}
    }
    let listener = UnixListener::bind(&socket).map_err(failed(&socket))?;
    let (stream, _) = listener.accept().map_err(failed("accepting"))?;
    let window = std::cell::RefCell::new(None::<Client>);
    let mut show = || -> Outcome {
        let mut window = window.borrow_mut();
        if window.is_none() {
            write("opens a window");
            let mut client = Client::of_environment()?;
            client.show((320, 200), 1)?;
            *window = Some(client);
        }
        Ok(())
    };
    let mut turn = || -> Outcome {
        if let Some(client) = window.borrow_mut().as_mut() {
            client.listen(TURN)?;
        }
        Ok(())
    };
    serve(stream, &mut show, &mut turn)
}

#[cfg(test)]
mod tests {
    use dukui_actions_protocol::{Client as Asker, Watched};

    use super::*;

    fn call(number: CallNumber, action: &str, arguments: &Value, go: Go) -> ToApp {
        ToApp::Call(Call {
            call: number,
            client: Asker { number: 1, name: "a client".to_owned() },
            action: action.to_owned(),
            arguments: arguments.as_object().unwrap().clone(),
            window: None,
            target: None,
            go,
        })
    }

    fn ready(out: &[Out]) -> Shown {
        match out {
            [Out::Say(_), Out::Send(FromApp::Ready { shown, .. })] => shown.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn says(out: &[Out]) -> Vec<&str> {
        out.iter()
            .filter_map(|out| if let Out::Say(line) = out { Some(line.as_str()) } else { None })
            .collect()
    }

    #[test]
    fn a_command_runs_only_on_the_yes_to_its_own_words() {
        let mut notes = Notes::default();
        let pin = json!({"note": "1", "pinned": true});
        let shown = ready(&notes.take(call(1, "note.set-pinned", &pin, Go::Ask)));
        let out = notes.take(ToApp::Run { call: 1, said_yes_to: shown.digest() });
        assert_eq!(says(&out), ["runs note.set-pinned for a client, 1"]);
        assert!(out.contains(&Out::Send(ended(
            1,
            End::Done { undo: Some("Set Groceries back".to_owned()) }
        ))));
        ready(&notes.take(call(2, "note.set-pinned", &pin, Go::Ask)));
        let other = ready(&Notes::default().take(call(3, "note.send", &json!({}), Go::Ask)));
        let out = notes.take(ToApp::Run { call: 2, said_yes_to: other.digest() });
        assert_eq!(says(&out), ["FAILED the yes is for other words than the card's"]);
    }

    #[test]
    fn a_change_is_told_to_whoever_watches() {
        let mut notes = Notes::default();
        let watched =
            Watched { number: 7, query: "note.list".to_owned(), arguments: Arguments::new() };
        notes.take(ToApp::Watch { queries: vec![watched] });
        let pin = json!({"note": "2", "pinned": true});
        let changed = Out::Send(FromApp::Changed { queries: vec![7] });
        assert!(notes.take(call(1, "note.set-pinned", &pin, Go::Run)).contains(&changed));
        assert!(!notes.take(call(2, "note.set-pinned", &pin, Go::Run)).contains(&changed));
    }

    #[test]
    fn a_long_command_reports_progress_and_takes_its_cancel() {
        let mut notes = Notes::default();
        let out = notes.take(call(4, "note.export", &json!({}), Go::Run));
        assert!(matches!(out.last(), Some(Out::Send(FromApp::Progress { call: 4, .. }))));
        assert_eq!(says(&notes.take(ToApp::Cancel { call: 4 })), ["cancels note.export"]);
        assert_eq!(notes.take(ToApp::Cancel { call: 4 }), []);
    }

    #[test]
    fn a_note_is_completed_and_said_in_the_prompt() {
        let mut notes = Notes::default();
        let out = notes.take(ToApp::Complete {
            ask: 1,
            action: "note.summarize".to_owned(),
            argument: "note".to_owned(),
            typed: "2".to_owned(),
        });
        let completed = FromApp::Completed { ask: 1, values: vec!["2".to_owned()], more: false };
        assert!(out.contains(&Out::Send(completed)));
        let arguments = json!({"note": "1"}).as_object().unwrap().clone();
        let out =
            notes.take(ToApp::Prompt { ask: 2, prompt: "note.summarize".to_owned(), arguments });
        let text = "Summarize the note Groceries.".to_owned();
        let messages = Ok(vec![Message::Text { assistant: false, text }]);
        assert!(out.contains(&Out::Send(FromApp::Prompted { ask: 2, messages })));
    }

    #[test]
    fn the_app_greets_and_answers_over_its_connection_until_that_ends() {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let app = std::thread::spawn(move || serve(theirs, &mut || Ok(()), &mut || Ok(())));
        let asks = call(1, "note.list", &json!({}), Go::Run);
        ours.write_all(&frame(&asks).unwrap()).unwrap();
        let mut frames = Frames::<FromApp>::default();
        let mut got = Vec::new();
        while got.len() < 2 {
            let mut chunk = [0; 512];
            let count = ours.read(&mut chunk).unwrap();
            assert_ne!(count, 0);
            frames.take(&chunk[..count]);
            while let Some(message) = frames.message().unwrap() {
                got.push(message);
            }
        }
        assert_eq!(got[0], hello());
        assert!(matches!(got[1], FromApp::Ended { end: End::Value { .. }, .. }));
        drop(ours);
        assert_eq!(app.join().unwrap(), Ok(()));
    }

    #[test]
    fn the_manifest_with_the_actions_is_one_the_system_reads() {
        let text = manifest::bundle::template(ID, "notes", "alice", "MIT");
        let read = manifest::bundle::from_json(&with_actions(&text).unwrap());
        let errors: Vec<String> =
            read.as_ref().err().into_iter().flatten().map(|e| e.message.clone()).collect();
        assert_eq!(errors, Vec::<String>::new());
        let read = read.unwrap();
        assert_eq!(read.name.to_string(), APP_NAME);
        let actions = read.actions.unwrap();
        let ids: Vec<String> = actions.list.iter().map(|a| a.id.to_string()).collect();
        assert_eq!(ids.len(), 8, "{ids:?}");
    }
}
