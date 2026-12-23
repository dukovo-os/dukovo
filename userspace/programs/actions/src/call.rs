// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `actions call`: one `tools/call` of MCP's revision without a handshake,
//! and what its answer prints.
//!
//! The call is made once. An answer that is lost is not asked for again,
//! since the command may have run.

use std::io::{BufRead, BufReader, Read, Write};

use mcp::protocol::STATELESS;
use serde_json::{Map, Value, json};

/// The longest answer that is read: an app's largest is 4 MiB, which goes
/// out as a value and again as text, escaped.
const ANSWER_MOST: usize = 16 << 20;

/// The most pages of the list of tools that are read for one tool's schema.
const PAGES_MOST: usize = 256;

/// The request's `_meta`, by which that revision knows the client.
fn meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": STATELESS,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {
            "name": "actions",
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

/// A connection that has sent its greeting, as requests are made on it.
struct Asking<S> {
    stream: BufReader<S>,
    /// The number of the last request.
    number: u64,
}

impl<S: Read + Write> Asking<S> {
    /// Sends the request of `method` and gives its result.
    fn ask(&mut self, method: &str, mut params: Map<String, Value>) -> Result<Value, String> {
        self.number += 1;
        params.insert("_meta".into(), meta());
        let request =
            json!({ "jsonrpc": "2.0", "id": self.number, "method": method, "params": params });
        let lost = |err| format!("actionsd does not take the request: {err}");
        self.stream.get_mut().write_all(format!("{request}\n").as_bytes()).map_err(lost)?;
        loop {
            let mut line = Vec::new();
            let limit = ANSWER_MOST as u64 + 1;
            let read = self.stream.by_ref().take(limit).read_until(b'\n', &mut line);
            read.map_err(|err| format!("no answer from actionsd: {err}"))?;
            if line.len() > ANSWER_MOST {
                return Err("actionsd's answer is too long".into());
            }
            if line.pop() != Some(b'\n') {
                return Err("actionsd closed the connection without an answer".into());
            }
            let mut answer: Value = serde_json::from_slice(&line)
                .map_err(|_| "actionsd's answer is not JSON".to_owned())?;
            // A notification has no ID; a refusal of a request that could
            // not be read has none either, and says why.
            let ours = answer["id"] == self.number
                || (answer["id"].is_null() && !answer["error"].is_null());
            if !ours {
                continue;
            }
            if let Some(why) = answer["error"]["message"].as_str() {
                return Err(why.to_owned());
            }
            return match answer["result"].take() {
                Value::Null => Err("actionsd's answer has no result".into()),
                result => Ok(result),
            };
        }
    }

    /// Whether `tool`'s answers go out as `{"value": ...}`, going by its
    /// output schema on the list of tools.
    fn wraps(&mut self, tool: &str) -> Result<bool, String> {
        let mut params = Map::new();
        for _ in 0..PAGES_MOST {
            let page = self.ask("tools/list", params.clone())?;
            let found = page["tools"].as_array().into_iter().flatten();
            if let Some(found) = found.into_iter().find(|one| one["name"] == tool) {
                return Ok(is_wrapper(&found["outputSchema"]));
            }
            let Some(cursor) = page["nextCursor"].as_str() else { return Ok(false) };
            params.insert("cursor".into(), cursor.into());
        }
        Ok(false)
    }
}

/// Whether `schema` is that of a wrapped value: an object with the one
/// required property `value` and no other (section 43.2 of the design).
fn is_wrapper(schema: &Value) -> bool {
    schema["properties"].as_object().is_some_and(|all| all.len() == 1 && all.contains_key("value"))
        && schema["required"] == json!(["value"])
        && schema["additionalProperties"] == json!(false)
}

/// What a call answered.
#[derive(Debug, PartialEq)]
pub struct Answer {
    /// The value, out of its wrapper.
    value: Option<Value>,
    /// The text blocks.
    text: Vec<String>,
    /// Whether the call failed.
    failed: bool,
}

/// Calls `tool` with `arguments` on `stream`, which has greeted.
///
/// # Errors
///
/// What actionsd refused the request with, or why there is no answer.
pub fn call(
    stream: impl Read + Write,
    tool: &str,
    arguments: Map<String, Value>,
) -> Result<Answer, String> {
    let mut asking = Asking { stream: BufReader::new(stream), number: 0 };
    let mut params = Map::new();
    params.insert("name".into(), tool.into());
    params.insert("arguments".into(), arguments.into());
    let mut result = asking.ask("tools/call", params)?;
    let failed = result["isError"] == true;
    let mut value = match result["structuredContent"].take() {
        Value::Null => None,
        value => Some(value),
    };
    let lone = value.as_ref().and_then(Value::as_object).filter(|fields| fields.len() == 1);
    // An object of the app's own may look the same, so the schema says.
    // The call has run: without the list the answer is printed as it came.
    if lone.is_some_and(|fields| fields.contains_key("value"))
        && asking.wraps(tool).unwrap_or(false)
    {
        value = value.map(|mut wrapped| wrapped["value"].take());
    }
    let blocks = result["content"].as_array().into_iter().flatten();
    let text = blocks.filter_map(|block| block["text"].as_str().map(str::to_owned)).collect();
    Ok(Answer { value, text, failed })
}

/// What standard output is to get of `answer`: its value as a line of JSON,
/// or its text with `text` or when it has no value. A `terminal` gets no
/// control characters of the app's.
///
/// # Errors
///
/// The words of a call that failed.
pub fn shown(answer: &Answer, text: bool, terminal: bool) -> Result<String, String> {
    if answer.failed {
        return Err(printable(&answer.text.join("\n")));
    }
    let said = match &answer.value {
        Some(value) if !text => {
            let json = value.to_string();
            let json = if terminal { inert(&json) } else { json };
            return Ok(json + "\n");
        }
        _ => answer.text.join("\n"),
    };
    let said = if terminal { printable(&said) } else { said };
    Ok(if said.is_empty() || said.ends_with('\n') { said } else { said + "\n" })
}

/// The line of `json` with the control characters that JSON leaves as they
/// are, U+007F to U+009F, written as escapes: the same JSON, which a
/// terminal that takes C1 codes can be given. They stand in strings alone.
pub fn inert(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if ('\u{7f}'..='\u{9f}').contains(&c) {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// `text` with every control character but newline and tab replaced, so
/// that what an app wrote cannot drive the person's terminal.
pub fn printable(text: &str) -> String {
    let harmless = |c: char| !c.is_control() || c == '\n' || c == '\t';
    text.chars().map(|c| if harmless(c) { c } else { char::REPLACEMENT_CHARACTER }).collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::thread::JoinHandle;

    use super::*;

    /// actionsd's end, which answers each request with the next of
    /// `results`, and gives the requests it read.
    fn service(results: Vec<Value>) -> (UnixStream, JoinHandle<Vec<Value>>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let service = std::thread::spawn(move || {
            let mut input = BufReader::new(theirs.try_clone().unwrap());
            let mut read = Vec::new();
            for mut answer in results {
                let mut line = String::new();
                input.read_line(&mut line).unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                answer["id"] = request["id"].clone();
                answer["jsonrpc"] = "2.0".into();
                read.push(request);
                let notice = r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{}}"#;
                writeln!(&theirs, "{notice}\n{answer}").unwrap();
            }
            read
        });
        (ours, service)
    }

    fn result(value: &Value) -> Value {
        json!({ "result": {
            "content": [{ "type": "text", "text": value.to_string() }],
            "structuredContent": value,
        } })
    }

    fn listed(schema: &Value) -> Value {
        json!({ "result": { "tools": [{ "name": "t", "outputSchema": schema }] } })
    }

    fn printed(results: Vec<Value>, text: bool) -> (Result<String, String>, Vec<Value>) {
        let (stream, service) = service(results);
        let said = call(stream, "t", Map::new()).and_then(|answer| shown(&answer, text, true));
        (said, service.join().unwrap())
    }

    #[test]
    fn a_call_is_one_request_of_the_revision_without_a_handshake() {
        let (said, read) = printed(vec![result(&json!({ "a": 1 }))], false);
        assert_eq!(said.unwrap(), "{\"a\":1}\n");
        assert_eq!(read.len(), 1);
        assert_eq!(read[0]["method"], "tools/call");
        assert_eq!(read[0]["params"]["name"], "t");
        assert_eq!(read[0]["params"]["arguments"], json!({}));
        let version = &read[0]["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"];
        assert_eq!(version, STATELESS);
    }

    #[test]
    fn a_value_is_printed_out_of_its_wrapper() {
        let wrapper = mcp::tool::output_schema(json!({ "type": "array" })).schema;
        let wrapped = result(&json!({ "value": [1, 2] }));
        let (said, read) = printed(vec![wrapped.clone(), listed(&wrapper)], false);
        assert_eq!(said.unwrap(), "[1,2]\n");
        assert_eq!(read[1]["method"], "tools/list");
        // An object of the app's own with a member of that name.
        let own = json!({ "type": "object", "properties": { "value": {} } });
        let (said, _) = printed(vec![wrapped, listed(&own)], false);
        assert_eq!(said.unwrap(), "{\"value\":[1,2]}\n");
    }

    #[test]
    fn a_terminal_gets_a_values_c1_codes_as_escapes_and_a_pipe_gets_them_as_they_are() {
        let value = json!({ "text": "a\u{9b}2J\u{9d}\u{7f}é" });
        let answer = Answer { value: Some(value.clone()), text: Vec::new(), failed: false };
        let said = shown(&answer, false, true).unwrap();
        assert_eq!(said, "{\"text\":\"a\\u009b2J\\u009d\\u007fé\"}\n");
        assert_eq!(serde_json::from_str::<Value>(&said).unwrap(), value);
        assert_eq!(shown(&answer, false, false).unwrap(), format!("{value}\n"));
    }

    #[test]
    fn a_failed_call_is_an_error_in_its_own_words() {
        let failed = json!({ "result": {
            "content": [{ "type": "text", "text": "No \u{1b}[2J" }],
            "isError": true,
        } });
        assert_eq!(printed(vec![failed], false).0, Err("No \u{fffd}[2J".into()));
        let refused = json!({ "error": { "code": -32602, "message": "no such tool" } });
        assert_eq!(printed(vec![refused], false).0, Err("no such tool".into()));
    }

    #[test]
    fn text_is_printed_when_asked_for_or_when_there_is_no_value() {
        let plain = json!({ "result": { "content": [{ "type": "text", "text": "a\tb" }] } });
        assert_eq!(printed(vec![plain], false).0.unwrap(), "a\tb\n");
        assert_eq!(printed(vec![result(&json!({ "a": 1 }))], true).0.unwrap(), "{\"a\":1}\n");
    }

    #[test]
    fn a_lost_answer_is_not_asked_for_again() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let service = std::thread::spawn(move || {
            let mut input = BufReader::new(theirs);
            let mut line = String::new();
            input.read_line(&mut line).unwrap();
        });
        let said = call(ours, "t", Map::new()).unwrap_err();
        assert!(said.contains("without an answer"), "{said}");
        service.join().unwrap();
    }
}
