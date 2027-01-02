// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Apps, clients and folders for the tests of the parts.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use consent::Client;
use serde_json::{Value, json};
use sysapi::dir::Dir;

use crate::catalog::{App, From};
use crate::now::Now;
use crate::who::{AppKey, Identity, Named, Owner};

/// The afternoon of 2026-12-22, a while after the machine started.
pub const NOW: Now = Now { tick: Duration::from_hours(100), wall: 1_797_949_800 };

/// A folder of a test's own, which goes with it.
pub struct Scratch {
    pub path: PathBuf,
}

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        // A number too, as two tests can give the same name.
        static MADE: AtomicU32 = AtomicU32::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let folder = format!("actionsd-{}-{number}-{name}", std::process::id());
        let path = std::env::temp_dir().join(folder);
        // It is there only after a run that was stopped.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Scratch { path }
    }

    pub fn dir(&self) -> Dir {
        Dir::open(self.path.to_str().unwrap()).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // What is left is in the system's folder for such files.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub fn key(id: &str) -> AppKey {
    AppKey { id: format!("org.example.{id}"), key: "K".into() }
}

/// An action of the model `note`, as the bundle build writes one, whose
/// arguments are `properties`.
pub fn action(id: &str, kind: &str, risk: &str, properties: &Value) -> Value {
    json!({
        "id": id,
        "kind": kind,
        "owner": "model",
        "name": id.replace(['.', '-'], "_"),
        "description": "Does it.",
        "label": id.replace('.', "-"),
        "input_schema": {
            "type": "object",
            "properties": properties,
            "additionalProperties": false,
            "$defs": {
                "note-id": {"type": "string", "pattern": "^[0-9]{1,20}$"},
                "tag-id": {"type": "integer", "minimum": 0, "maximum": 255},
                "color": {"type": "string", "enum": ["red", "blue"]},
            },
        },
        "risk": risk,
        "scriptable": true,
    })
}

/// The app `id`, named `name`, with these actions. `sends_out` says
/// whether it can send data out.
pub fn app(id: &str, name: &str, sends_out: bool, list: &[Value]) -> App {
    let actions = json!({
        "sends_out": sends_out, "ids": ["note-id", "tag-id", "document-id"], "list": list,
    });
    App {
        key: key(id),
        name: name.into(),
        version: "1.0".into(),
        short: id.into(),
        from: From::Other,
        folder: PathBuf::from("/applications").join(id),
        actions: serde_json::from_value(actions).unwrap(),
    }
}

fn note() -> Value {
    json!({"note": {"$ref": "#/$defs/note-id"}})
}

/// An app that keeps notes and sends nothing out.
pub fn notes() -> App {
    app(
        "notes",
        "Notes",
        false,
        &[
            action("note.list", "query", "read", &json!({})),
            action("note.text", "query", "sensitive", &note()),
            action("note.show", "command", "view", &note()),
            action("note.set-pinned", "command", "change", &note()),
            action("note.erase", "command", "destructive", &note()),
        ],
    )
}

/// An app that opens two of its commands to the pages of a partner.
pub fn scanner() -> App {
    let mut scan = action("scanner.scan", "command", "change", &note());
    scan["bridge"] = json!(["https://partner.example"]);
    let mut tidy = action("scanner.tidy", "command", "change", &json!({}));
    tidy["bridge"] = json!(["https://partner.example"]);
    let erase = action("scanner.erase", "command", "destructive", &note());
    app("scanner", "Scanner", false, &[scan, tidy, erase])
}

/// An app that can send data out.
pub fn mail() -> App {
    let mut send = action("draft.send", "command", "change", &json!({"to": {"type": "string"}}));
    send["always_ask"] = true.into();
    send["uses"] = json!(["mail.send"]);
    app(
        "mail",
        "Mail",
        true,
        &[
            action("message.list", "query", "read", &json!({})),
            action("message.open", "command", "view", &note()),
            action("draft.set-subject", "command", "change", &json!({"to": {"type": "string"}})),
            send,
        ],
    )
}

/// The process `process`, which the person ran in a terminal.
pub fn program(process: u64) -> Named {
    let terminal = consent::App { id: "org.dukovo.terminal".into(), name: "Terminal".into() };
    Named {
        identity: Identity::Process { process },
        owner: Owner::Terminal,
        inside: None,
        local: true,
        shown: Client::Program {
            owner: terminal,
            terminal: true,
            path: "/home/a/agent".into(),
            command: String::new(),
        },
        name: "Terminal's client".into(),
    }
}

/// The person, typing at the prompt of `shell`.
pub fn typing(shell: u64) -> Named {
    let terminal = consent::App { id: "org.dukovo.terminal".into(), name: "Terminal".into() };
    Named {
        identity: Identity::Typed { shell },
        shown: Client::Typed { terminal, window: 1 },
        name: "What you type in Terminal window 1".into(),
        ..program(shell)
    }
}

/// An app that declared itself a client.
pub fn assistant() -> App {
    app("assistant", "Assistant", false, &[])
}

/// The client that [`assistant`] is.
pub fn declared() -> Named {
    let app = assistant();
    Named {
        identity: Identity::App(app.key.clone()),
        owner: Owner::App(app.key.clone()),
        shown: Client::App { app: consent::App { id: app.key.id, name: app.name.clone() } },
        name: app.name,
        ..program(0)
    }
}

/// A plug-in of [`assistant`]'s.
pub fn plugin(name: &str, process: u64) -> Named {
    let app = assistant();
    Named {
        identity: Identity::Plugin { app: app.key.clone(), name: name.into(), process },
        name: format!("{name} in Assistant"),
        shown: Client::Plugin {
            app: consent::App { id: app.key.id.clone(), name: app.name },
            name: name.into(),
        },
        ..declared()
    }
}

/// A program of a sign-in over SSH.
pub fn remote(process: u64) -> Named {
    Named {
        owner: Owner::Remote,
        local: false,
        name: "A client over SSH".into(),
        ..program(process)
    }
}
