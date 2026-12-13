// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! linuxd's part of a container (ADR 0952, linuxd(8)): what linuxd keeps
//! that the kernel's checkpoint does not, its netlink sockets, carried in
//! the image as `linuxd.json`.
//!
//! linuxd serves a control socket on its descriptor 5, whose other end
//! the keeper holds. A checkpoint asks `describe` once the container is
//! frozen and settled, so that no program makes or closes a socket
//! meanwhile; a restore asks the new linuxd to `adopt` the state once the
//! processes are made, as linuxd names a socket's process by its number in
//! the container's space and finds the machine's number of it then, and
//! before any file is opened on a socket or any thread runs. Each request
//! and answer is one line of JSON, as `linuxd/src/control.rs` gives them.
//!
//! A program's netlink socket is a file of linuxd's filesystem,
//! `.netlink/<id>`, whose node number is [`NODE_BASE`] plus `<id>`: that
//! is how the kernel's record of an open file, which has no path in the
//! container's view, is joined to linuxd's record of the socket behind it
//! ([`State::socket_of`]), and a restore opens the file again by that path
//! beneath linuxd's root.
//!
//! The image is untrusted: [`State::check`] reads what Hull itself relies
//! on, and linuxd checks each socket's record whole as it adopts it.

use std::collections::BTreeMap;

use radix_checkpoint::file::{FileKind, FileRecord};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hull::assemble::System;

/// The version of linuxd's state this Hull writes and reads: linuxd's
/// `control::VERSION`, which `adopt` checks again.
pub const VERSION: u32 = 1;

/// Where the node numbers of linuxd's socket files start: linuxd's
/// `netlink::NODE_BASE`.
pub const NODE_BASE: u64 = 1 << 62;

/// Everything linuxd keeps of a container that its files and the kernel's
/// checkpoint do not: `linuxd.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// [`VERSION`] when linuxd described it.
    pub version: u32,
    pub netlink: Netlink,
}

impl Default for State {
    /// The state of a linuxd that has made no socket.
    fn default() -> State {
        State { version: VERSION, netlink: Netlink::default() }
    }
}

/// linuxd's netlink sockets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Netlink {
    /// The number the last socket made was given.
    pub last: u64,
    /// Each open socket's record, by the number in the name of its file:
    /// linuxd's to read.
    pub sockets: BTreeMap<u64, Value>,
}

/// What the keeper asks: `describe`, or `adopt` with the state.
#[derive(Serialize)]
struct Request<'a> {
    request: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<&'a State>,
}

/// What linuxd answers.
#[derive(Deserialize)]
struct Answer {
    ok: bool,
    state: Option<State>,
    error: Option<String>,
}

impl State {
    /// The number of the netlink socket whose file `record` is, if it is
    /// one of those this state holds.
    ///
    /// linuxd's socket files lie outside the container's view, so the
    /// kernel records no path for them: a file with one is the
    /// container's own, whatever its node number, as a filesystem that a
    /// program of the container serves may give a node any number.
    #[must_use]
    pub fn socket_of(&self, record: &FileRecord<'_>) -> Option<u64> {
        if record.kind != FileKind::File || record.path.is_some() {
            return None;
        }
        let id = record.node?.number.checked_sub(NODE_BASE)?;
        self.netlink.sockets.contains_key(&id).then_some(id)
    }

    /// Checks what a restore relies on: the version, and each socket's
    /// number below the last, which is below the node numbers' room.
    ///
    /// # Errors
    ///
    /// The first thing wrong.
    pub fn check(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!(
                "linuxd's state is of version {}, and this Hull reads version {VERSION}",
                self.version
            ));
        }
        let last = self.netlink.last;
        if last >= NODE_BASE {
            return Err(format!("the last netlink socket's number, {last}, is too large"));
        }
        if let Some(id) = self.netlink.sockets.keys().find(|&&id| id == 0 || id > last) {
            return Err(format!(
                "the netlink socket {id} is not between 1 and the last number, {last}"
            ));
        }
        Ok(())
    }
}

/// Asks linuxd, on its control socket in slot `control`, for its state.
///
/// # Errors
///
/// What failed: the request, or linuxd's refusal in its words.
pub fn describe(sys: &mut dyn System, control: u32) -> Result<State, String> {
    let answer = ask(sys, control, &Request { request: "describe", state: None })?;
    answer.state.ok_or_else(|| "linuxd described no state".into())
}

/// Gives linuxd, on its control socket in slot `control`, the state
/// `state` to take back, all of it or none.
///
/// # Errors
///
/// What failed: the request, or linuxd's refusal in its words.
pub fn adopt(sys: &mut dyn System, control: u32, state: &State) -> Result<(), String> {
    ask(sys, control, &Request { request: "adopt", state: Some(state) }).map(drop)
}

/// Sends `request` and reads linuxd's answer to it.
fn ask(sys: &mut dyn System, control: u32, request: &Request<'_>) -> Result<Answer, String> {
    let line = serde_json::to_vec(request)
        .map_err(|error| format!("the {} request: {error}", request.request))?;
    let line = sys.ask_linuxd(control, &line)?;
    let answer: Answer = serde_json::from_slice(&line)
        .map_err(|error| format!("linuxd's answer is not one: {error}"))?;
    if answer.ok {
        return Ok(answer);
    }
    let why = answer.error.unwrap_or_else(|| "it gave no reason".into());
    Err(format!("linuxd refused: {why}"))
}

#[cfg(test)]
mod tests {
    use radix_abi::checkpoint::RecordKind;
    use radix_checkpoint::Writer;
    use radix_checkpoint::file::NodeState;
    use radix_checkpoint::tags;

    use serde_json::json;

    use super::*;

    /// A state of two sockets, 2 and 5, of five made.
    fn state() -> State {
        let sockets = [(2, json!({"kind": 3})), (5, json!({"kind": 2}))];
        State { version: VERSION, netlink: Netlink { last: 5, sockets: sockets.into() } }
    }

    /// The record of a file of `kind` whose node is `number`.
    fn file(kind: FileKind, number: u64, path: Option<&[u8]>) -> Vec<u8> {
        let mut buf = vec![0u8; radix_checkpoint::MAX];
        let mut writer = Writer::new(&mut buf, RecordKind::File);
        writer.u64(tags::file::TOKEN, 1);
        writer.u64(tags::file::KIND, kind.raw());
        if let Some(path) = path {
            writer.bytes(tags::file::PATH, path);
        }
        NodeState { kind: 1, size: 0, links: 1, number }.write(&mut writer);
        let len = writer.finish().unwrap();
        buf.truncate(len);
        buf
    }

    #[test]
    fn a_file_is_joined_to_the_socket_its_node_number_names() {
        let state = state();
        let socket_of = |kind, number, path| {
            state.socket_of(&FileRecord::read(&file(kind, number, path)).unwrap())
        };
        assert_eq!(socket_of(FileKind::File, NODE_BASE + 5, None), Some(5));
        // A socket linuxd does not hold, a node below the sockets', a file
        // of another kind, and a file in the container's view, as a
        // filesystem the container serves may number its nodes so, are
        // none.
        assert_eq!(socket_of(FileKind::File, NODE_BASE + 3, None), None);
        assert_eq!(socket_of(FileKind::File, 5, None), None);
        assert_eq!(socket_of(FileKind::Directory, NODE_BASE + 5, None), None);
        assert_eq!(socket_of(FileKind::File, NODE_BASE + 5, Some(b"/mnt/fuse/node")), None);
    }

    #[test]
    fn the_state_is_linuxds_json_and_reads_back_the_same() {
        let text =
            r#"{"version":1,"netlink":{"last":5,"sockets":{"2":{"kind":3},"5":{"kind":2}}}}"#;
        let read: State = serde_json::from_str(text).unwrap();
        assert_eq!(read, state());
        assert_eq!(serde_json::to_string(&read).unwrap(), text);
    }

    /// A change to a state, and what its refusal says.
    type Case = (fn(&mut State), &'static str);

    #[test]
    fn a_state_hull_cannot_restore_is_refused_by_what_is_wrong() {
        state().check().unwrap();
        let cases: [Case; 4] = [
            (|state| state.version = 2, "of version 2"),
            (|state| state.netlink.last = NODE_BASE, "too large"),
            (|state| state.netlink.last = 4, "socket 5 is not between 1 and the last number, 4"),
            (
                |state| {
                    state.netlink.sockets.insert(0, json!({}));
                },
                "socket 0 is not between",
            ),
        ];
        for (change, said) in cases {
            let mut state = state();
            change(&mut state);
            let why = state.check().unwrap_err();
            assert!(why.contains(said), "{why}");
        }
    }
}
