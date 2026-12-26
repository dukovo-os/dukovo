// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stand-in for an AI client: it starts `dukovo mcp` and speaks to it
//! through its pipes.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::computer::Computer;

/// How long an answer is waited for: long enough for a computer that is
/// busy with other tests.
pub const PATIENCE: Duration = Duration::from_mins(1);

/// A client that has begun to speak to its server.
pub struct Client {
    server: Child,
    to_server: Option<ChildStdin>,
    from_server: Receiver<Value>,
    /// What came besides the answers that were waited for.
    heard: Vec<Value>,
    asked: u64,
}

impl Client {
    /// Starts the server in the folder `here` of `computer`.
    pub fn start(computer: &Computer, here: &str) -> Client {
        let mut server = computer.dukovo(here);
        server.arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut server = server.spawn().unwrap();
        let from = BufReader::new(server.stdout.take().unwrap());
        let (tell, from_server) = mpsc::channel();
        thread::spawn(move || {
            for line in from.lines() {
                let line = line.unwrap();
                // Whatever else a program wrote there would end a client.
                let message: Value = serde_json::from_str(&line).unwrap_or_else(
                    |why| json!({ "jsonrpc": "none", "why": why.to_string(), "line": line }),
                );
                if tell.send(message).is_err() {
                    return;
                }
            }
        });
        let to_server = server.stdin.take();
        let mut client = Client { server, to_server, from_server, heard: Vec::new(), asked: 0 };
        let hello = json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": { "name": "a test", "version": "1" },
        });
        let begun = client.ask("initialize", &hello);
        assert_eq!(begun["result"]["serverInfo"]["name"], "dukovo", "{begun}");
        client.tell("notifications/initialized", &json!({}));
        client
    }

    pub fn send(&mut self, line: &str) {
        let to = self.to_server.as_mut().unwrap();
        to.write_all(line.as_bytes()).and_then(|()| to.write_all(b"\n")).unwrap();
    }

    pub fn tell(&mut self, method: &str, params: &Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string());
    }

    /// Asks, and gives the ID that the answer will have.
    pub fn begin(&mut self, method: &str, params: &Value) -> u64 {
        let mut params = params.clone();
        self.asked += 1;
        params["_meta"] = json!({ "progressToken": self.asked });
        let asked =
            json!({ "jsonrpc": "2.0", "id": self.asked, "method": method, "params": params });
        self.send(&asked.to_string());
        self.asked
    }

    /// Asks for the tool `name`, and gives the ID that the answer will have.
    pub fn begin_call(&mut self, name: &str, arguments: &Value) -> u64 {
        self.begin("tools/call", &json!({ "name": name, "arguments": arguments }))
    }

    /// Waits for the first message that `is_it`.
    pub fn wait(&mut self, is_it: impl Fn(&Value) -> bool) -> Value {
        if let Some(at) = self.heard.iter().position(&is_it) {
            return self.heard.remove(at);
        }
        let by = Instant::now() + PATIENCE;
        loop {
            let left = by.saturating_duration_since(Instant::now());
            let message = self.from_server.recv_timeout(left).unwrap_or_else(|why| {
                panic!("nothing more came ({why}) after {:?}", self.heard);
            });
            assert_eq!(message["jsonrpc"], "2.0", "this is not of the protocol: {message}");
            if is_it(&message) {
                return message;
            }
            self.heard.push(message);
        }
    }

    pub fn answer(&mut self, id: u64) -> Value {
        self.wait(|message| message["id"] == id)
    }

    /// Whether an answer to `id` has come, among what was heard so far.
    #[cfg(unix)]
    pub fn has_answer(&self, id: u64) -> bool {
        self.heard.iter().any(|message| message["id"] == id)
    }

    /// The words of the progress told about `id` so far.
    #[cfg(unix)]
    pub fn progress(&self, id: u64) -> Vec<String> {
        let of_it = self.heard.iter().filter(|message| message["params"]["progressToken"] == id);
        of_it.filter_map(|message| Some(message["params"]["message"].as_str()?.into())).collect()
    }

    pub fn ask(&mut self, method: &str, params: &Value) -> Value {
        let id = self.begin(method, params);
        self.answer(id)
    }

    /// Calls the tool `name` and gives its result.
    pub fn call(&mut self, name: &str, arguments: &Value) -> Value {
        let id = self.begin_call(name, arguments);
        self.answer(id)["result"].take()
    }

    /// Calls the tool `name`, and gives the text of what comes and whether
    /// it is an error.
    pub fn text(&mut self, name: &str, arguments: &Value) -> (String, bool) {
        text_of(&self.call(name, arguments))
    }

    /// The names of the tools there are.
    pub fn tools(&mut self) -> Vec<String> {
        let listed = self.ask("tools/list", &json!({}));
        let tools = listed["result"]["tools"].as_array().unwrap();
        tools.iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect()
    }

    /// Closes the server's input, and gives how it ended and what it wrote
    /// to standard error.
    pub fn close(mut self) -> (ExitStatus, String) {
        drop(self.to_server.take());
        let status = self.ended();
        let mut said = String::new();
        self.server.stderr.take().unwrap().read_to_string(&mut said).unwrap();
        (status, said)
    }

    /// Ends the server as a system does that has no more room for it.
    #[cfg(unix)]
    pub fn kill(mut self) {
        self.server.kill().unwrap();
        self.ended();
    }

    fn ended(&mut self) -> ExitStatus {
        let by = Instant::now() + PATIENCE;
        loop {
            if let Some(status) = self.server.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < by, "the server runs on");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // It has ended already, unless the test failed.
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

/// The text of the tool's result `result`, and whether it is an error.
pub fn text_of(result: &Value) -> (String, bool) {
    let text = result["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{result}"));
    (text.to_string(), result["isError"] == true)
}
