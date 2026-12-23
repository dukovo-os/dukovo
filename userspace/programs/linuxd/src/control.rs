// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The control socket of a container's linuxd (ADR 0952): the way Hull
//! saves linuxd's state into a checkpoint's image and gives it back to a
//! new linuxd at restore.
//!
//! The kernel's checkpoint carries a container's processes, memory and open
//! files, and none of what linuxd keeps for them: the netlink sockets
//! behind the files programs hold on `.netlink/<id>` (`netlink`). Hull
//! starts linuxd with a connected stream socket on descriptor 5, beside the
//! filesystem's connection and root, and keeps the other end. Every
//! request and every answer is one line of JSON ending in a newline:
//!
//! ```text
//! {"request":"describe"}
//! {"ok":true,"state":{"version":1,"netlink":{"last":3,"sockets":{"1":{...}}}}}
//!
//! {"request":"adopt","state":{"version":1,"netlink":{...}}}
//! {"ok":true}
//!
//! {"ok":false,"error":"socket 1: its type 9 is neither SOCK_RAW nor SOCK_DGRAM"}
//! ```
//!
//! `describe` changes nothing. `adopt` is for a linuxd that has made no
//! socket yet, and takes all of the state or none of it. The state is
//! [`State`]; processes in it are named by their numbers in the container's
//! space, which a restore keeps, and each socket by the number in the name
//! of its file, which is the file's node number less `NODE_BASE`.
//!
//! linuxd is its domain's server (radix-resource-domain(2)'s `set_server`):
//! a freeze never holds its threads, so Hull may ask while the container is
//! frozen and settled. The thread that serves this socket never calls the
//! kernel for a program and never waits for one: it holds only the sockets'
//! table, briefly, as a worker does.
//!
//! The container's keeper holds the other end for as long as it runs, so
//! the end of the stream means that the keeper has gone. Nothing else could
//! end the container then: the kernel lets a process signal those of its
//! own session or resource domain, and only linuxd is in the container's.
//! linuxd ends every other process of the domain ([`end_rest`]) and then
//! itself. It goes by the domain and not by the number space, which a
//! container may share with another that lives on: process 1 is that one's
//! then, and in its domain.
//!
//! When a checkpoint misses a socket's state, run `{"request":"describe"}`
//! through the socket by hand from a program that holds Hull's end and
//! compare it with the `.netlink` folder of linuxd's filesystem. The host
//! tests of this module cover the requests and the errors.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::fs::container::Container;
use crate::netlink::{self, Netlinks};

/// The version of [`State`]. `adopt` refuses another.
pub const VERSION: u32 = 1;

/// The longest request, in bytes: far above the queues of a container's
/// sockets, and a bound on what a damaged image makes linuxd read.
const REQUEST_MAX: u64 = 1 << 27;

/// Everything linuxd keeps of a container that its files and the kernel's
/// checkpoint do not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// [`VERSION`] when linuxd wrote it.
    pub version: u32,
    /// The netlink sockets.
    pub netlink: netlink::State,
}

/// What Hull asks for: `describe`, or `adopt` with the `state` to take
/// back. It is not an enum tagged by `request`: serde reads a tagged enum
/// through a buffer that gives the numbers naming the sockets, which JSON
/// writes as text, back as text, and refuses them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    request: String,
    state: Option<State>,
}

/// What linuxd answers: the state to a `describe`, nothing to an `adopt`
/// that worked, and the reason for one that did not.
#[derive(Serialize)]
struct Reply<'a> {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<&'a State>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// The state of one container's linuxd, and the numbers of its processes.
pub struct Control {
    netlinks: Arc<Netlinks>,
    container: Box<dyn Container>,
}

impl Control {
    /// The control of `netlinks`, whose processes are named by `container`'s
    /// number space.
    pub fn new(netlinks: Arc<Netlinks>, container: Box<dyn Container>) -> Control {
        Control { netlinks, container }
    }

    /// The state as it is now.
    fn describe(&self) -> State {
        State {
            version: VERSION,
            netlink: self.netlinks.describe(&|machine| self.container.local(machine)),
        }
    }

    /// Takes `state` back, all of it or none.
    fn adopt(&self, state: &State) -> Result<(), String> {
        if state.version != VERSION {
            return Err(format!(
                "the state is of version {}, and this linuxd takes version {VERSION}",
                state.version
            ));
        }
        self.netlinks.adopt(&state.netlink, &|local| self.container.machine(local))
    }

    /// The answer to one request line, without its newline.
    pub fn answer(&self, line: &[u8]) -> Vec<u8> {
        let request: Request = match serde_json::from_slice(line) {
            Ok(request) => request,
            Err(error) => {
                return reply(None, Some(format!("not a describe or adopt request: {error}")));
            }
        };
        match (request.request.as_str(), request.state) {
            ("describe", None) => reply(Some(&self.describe()), None),
            ("adopt", Some(state)) => reply(None, self.adopt(&state).err()),
            ("describe", Some(_)) => reply(None, Some("describe takes no state".to_string())),
            ("adopt", None) => reply(None, Some("adopt needs the state to take".to_string())),
            (other, _) => {
                reply(None, Some(format!("{other:?} is neither a describe nor an adopt request")))
            }
        }
    }

    /// Answers the requests on `stream` one at a time until Hull closes
    /// its end or a request cannot be read.
    pub fn serve(&self, stream: &UnixStream) {
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = Vec::new();
            match (&mut reader).take(REQUEST_MAX + 1).read_until(b'\n', &mut line) {
                Ok(0) => return,
                Ok(_) => {}
                Err(error) => {
                    eprintln!("linuxd: cannot read the control socket: {error}");
                    return;
                }
            }
            let (mut answer, stop) = if line.ends_with(b"\n") {
                (self.answer(&line), false)
            } else if line.len() as u64 > REQUEST_MAX {
                // The rest of the request is still to come, so no later
                // line can be told from it: say why, and stop.
                let error = format!("a request is longer than {REQUEST_MAX} bytes");
                (reply(None, Some(error)), true)
            } else {
                // Hull closed its end in the middle of a request.
                return;
            };
            answer.push(b'\n');
            if let Err(error) = (&mut &*stream).write_all(&answer) {
                eprintln!("linuxd: cannot write the control socket: {error}");
                return;
            }
            if stop {
                return;
            }
        }
    }
}

/// Waits for the keeper's end of `stream` to close, passing over what
/// still comes on it.
pub fn wait_for_the_keepers_end(mut stream: &UnixStream) {
    // A stream that cannot be read has no other end either.
    let _ = io::copy(&mut stream, &mut io::sink());
}

/// The processes of the container's resource domain, as the end of a
/// container whose keeper has gone asks after them.
pub trait Domain {
    /// The machine numbers of those that have not ended, but for this
    /// linuxd's own.
    ///
    /// # Errors
    ///
    /// If they cannot be listed.
    fn others(&self) -> io::Result<Vec<u64>>;

    /// Kills the process whose machine number is `machine`.
    ///
    /// # Errors
    ///
    /// The kernel's refusal.
    fn kill(&self, machine: u64) -> io::Result<()>;
}

/// How long to wait between two looks at what still lives in the domain.
const LOOK: Duration = Duration::from_millis(20);

/// Kills every other process of `domain`, and those they made before they
/// ended, until none is left.
///
/// # Errors
///
/// The processes that still live after `time`, and why one could not be
/// killed; or that they cannot be listed.
pub fn end_rest(domain: &dyn Domain, time: Duration) -> Result<(), String> {
    let began = Instant::now();
    loop {
        let left =
            domain.others().map_err(|error| format!("cannot list its processes: {error}"))?;
        if left.is_empty() {
            return Ok(());
        }
        let refused = left.iter().filter_map(|&machine| domain.kill(machine).err()).last();
        if began.elapsed() >= time {
            let left: Vec<String> = left.iter().map(u64::to_string).collect();
            let why = refused.map_or_else(String::new, |error| format!(": {error}"));
            return Err(format!("still running are {}{why}", left.join(", ")));
        }
        std::thread::sleep(LOOK.min(time));
    }
}

/// The JSON of an answer.
fn reply(state: Option<&State>, error: Option<String>) -> Vec<u8> {
    let answer = Reply { ok: error.is_none(), state, error };
    serde_json::to_vec(&answer)
        .unwrap_or_else(|_| br#"{"ok":false,"error":"the answer cannot be written"}"#.to_vec())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::fs::container::Fake;
    use crate::netlink::{NoFiles, SocketRecord};

    /// The container's 1 and 2 are the machine's 100 and 200 here.
    fn control() -> Control {
        let container = Fake::new(&[(1, 100), (2, 200)]);
        Control::new(Arc::new(Netlinks::new(Box::new(NoFiles))), Box::new(container))
    }

    fn json_of(bytes: &[u8]) -> Value {
        serde_json::from_slice(bytes).unwrap()
    }

    /// The JSON of a socket as `describe` writes it, bound and with one
    /// queued datagram, made by container process 2.
    fn socket() -> Value {
        json!({
            "kind": 3, "portid": 77, "bound": true, "groups": 1, "sndbuf": 212992,
            "rcvbuf": 212992, "pass_cred": false, "options": 0,
            "queue": ["0a0b"], "dump": null, "max_receive": 0, "overrun": false,
            "origin": {"process": 2, "space": {"control": false}}
        })
    }

    fn adopt_request(netlink: &Value) -> Vec<u8> {
        let request = json!({
            "request": "adopt", "state": {"version": VERSION, "netlink": netlink}
        });
        serde_json::to_vec(&request).unwrap()
    }

    #[test]
    fn describe_of_a_new_linuxd_is_an_empty_state() {
        let answer = json_of(&control().answer(br#"{"request":"describe"}"#));
        assert_eq!(
            answer,
            json!({"ok": true, "state": {"version": 1, "netlink": {"last": 0, "sockets": {}}}})
        );
    }

    #[test]
    fn adopt_then_describe_gives_the_state_back() {
        let control = control();
        let netlink = json!({"last": 5, "sockets": {"4": socket()}});
        assert_eq!(json_of(&control.answer(&adopt_request(&netlink))), json!({"ok": true}));
        let described = json_of(&control.answer(br#"{"request":"describe"}"#));
        assert_eq!(described["state"]["netlink"], netlink);
    }

    #[test]
    fn a_restored_container_gets_the_machine_numbers_its_processes_have_now() {
        let control = control();
        let netlink = json!({"last": 1, "sockets": {"1": socket()}});
        control.answer(&adopt_request(&netlink));
        // Container process 2 is machine process 200, whatever it was
        // before, and describes as 2 again.
        let state = control.describe();
        assert_eq!(state.netlink.sockets[&1].origin.process, 2);
        let record: &SocketRecord = &state.netlink.sockets[&1];
        assert_eq!(record.queue, ["0a0b"]);
    }

    #[test]
    fn adopt_twice_is_refused_and_the_first_state_stays() {
        let control = control();
        let netlink = json!({"last": 1, "sockets": {"1": socket()}});
        assert_eq!(json_of(&control.answer(&adopt_request(&netlink)))["ok"], true);
        let again = json_of(&control.answer(&adopt_request(&json!({"last": 0, "sockets": {}}))));
        assert_eq!(again["ok"], false);
        assert!(again["error"].as_str().unwrap().contains("made netlink sockets already"));
        let described = json_of(&control.answer(br#"{"request":"describe"}"#));
        assert_eq!(described["state"]["netlink"], netlink);
    }

    #[test]
    fn a_state_of_another_version_is_refused() {
        let request = json!({
            "request": "adopt",
            "state": {"version": 2, "netlink": {"last": 0, "sockets": {}}}
        });
        let answer = json_of(&control().answer(&serde_json::to_vec(&request).unwrap()));
        assert_eq!(answer["ok"], false);
        assert!(answer["error"].as_str().unwrap().contains("version 2"));
    }

    #[test]
    fn a_damaged_socket_is_refused_and_the_error_names_it() {
        let mut damaged = socket();
        damaged["queue"] = json!(["0g"]);
        let netlink = json!({"last": 1, "sockets": {"1": damaged}});
        let control = control();
        let answer = json_of(&control.answer(&adopt_request(&netlink)));
        assert_eq!(answer["ok"], false);
        assert!(answer["error"].as_str().unwrap().starts_with("socket 1: a datagram has a digit"));
        // Nothing was taken: the state is still empty.
        assert_eq!(control.describe().netlink.last, 0);
    }

    #[test]
    fn a_request_that_is_not_one_is_an_error_not_a_stop() {
        let control = control();
        for line in [
            &b""[..],
            b"describe",
            b"{\"request\":\"describe\",\"extra\":1}",
            b"{\"request\":\"adopt\",\"state\":{\"version\":1}}",
            b"\xff\xfe",
        ] {
            let answer = json_of(&control.answer(line));
            assert_eq!(answer["ok"], false, "{line:?}");
            assert!(answer["error"].as_str().unwrap().starts_with("not a describe or adopt"));
        }
        let state = r#""state":{"version":1,"netlink":{"last":0,"sockets":{}}}"#;
        let wrong = [
            (
                r#"{"request":"freeze"}"#.to_string(),
                r#""freeze" is neither a describe nor an adopt request"#,
            ),
            (r#"{"request":"adopt"}"#.to_string(), "adopt needs the state to take"),
            (format!(r#"{{"request":"describe",{state}}}"#), "describe takes no state"),
        ];
        for (line, why) in wrong {
            let answer = json_of(&control.answer(line.as_bytes()));
            assert_eq!(answer, json!({"ok": false, "error": why}), "{line}");
        }
    }

    #[test]
    fn requests_on_a_stream_are_answered_one_line_each_until_the_peer_closes() {
        let (hull, linuxd) = UnixStream::pair().unwrap();
        let thread = std::thread::spawn(move || control().serve(&linuxd));
        let mut asking = &hull;
        let mut answers = BufReader::new(&hull);
        let mut line = String::new();
        for _ in 0..2 {
            asking.write_all(b"{\"request\":\"describe\"}\n").unwrap();
            line.clear();
            answers.read_line(&mut line).unwrap();
            assert_eq!(json_of(line.as_bytes())["ok"], true);
        }
        asking.write_all(b"nonsense\n").unwrap();
        line.clear();
        answers.read_line(&mut line).unwrap();
        assert_eq!(json_of(line.as_bytes())["ok"], false);
        drop(answers);
        drop(hull);
        thread.join().unwrap();
    }

    #[test]
    fn the_keeper_has_gone_only_once_its_end_is_closed() {
        let (hull, linuxd) = UnixStream::pair().unwrap();
        let (told, gone) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            wait_for_the_keepers_end(&linuxd);
            told.send(()).unwrap();
        });
        // The rest of a request that was refused is no end.
        (&hull).write_all(&[b'x'; 4096]).unwrap();
        assert!(gone.recv_timeout(Duration::from_millis(100)).is_err());
        drop(hull);
        gone.recv().unwrap();
        thread.join().unwrap();
    }

    /// A domain of processes that end when they are killed, each leaving
    /// the ones it had made by then; `kept` refuse the signal.
    #[derive(Default)]
    struct Processes {
        live: std::cell::RefCell<Vec<u64>>,
        made: std::cell::RefCell<std::collections::BTreeMap<u64, u64>>,
        kept: Vec<u64>,
    }

    impl Domain for Processes {
        fn others(&self) -> io::Result<Vec<u64>> {
            Ok(self.live.borrow().clone())
        }

        fn kill(&self, machine: u64) -> io::Result<()> {
            if self.kept.contains(&machine) {
                return Err(io::Error::from_raw_os_error(libc::EPERM));
            }
            let mut live = self.live.borrow_mut();
            assert!(live.contains(&machine), "{machine} is no process of the domain");
            live.retain(|&other| other != machine);
            live.extend(self.made.borrow_mut().remove(&machine));
            Ok(())
        }
    }

    #[test]
    fn a_container_in_anothers_number_space_is_ended_and_the_other_is_left() {
        // Machine process 100 is number 1 of the space these two are in,
        // and another container's: `kill` takes none that is not listed.
        assert_eq!(control().container.machine(1), Some(100));
        let domain = Processes { live: vec![200, 201].into(), ..Processes::default() };
        assert_eq!(end_rest(&domain, Duration::from_secs(5)), Ok(()));
        assert!(domain.live.borrow().is_empty());
    }

    #[test]
    fn a_process_made_before_its_parent_ended_is_ended_too() {
        let made = std::collections::BTreeMap::from([(200, 300), (300, 301)]);
        let domain =
            Processes { live: vec![200].into(), made: made.into(), ..Processes::default() };
        assert_eq!(end_rest(&domain, Duration::from_secs(5)), Ok(()));
        assert!(domain.live.borrow().is_empty() && domain.made.borrow().is_empty());
    }

    #[test]
    fn a_process_that_cannot_be_ended_is_named() {
        let domain =
            Processes { live: vec![200, 201].into(), kept: vec![201], ..Default::default() };
        let why = end_rest(&domain, Duration::from_millis(5)).unwrap_err();
        assert!(why.starts_with("still running are 201: Operation not permitted"), "{why}");
    }

    #[test]
    fn a_request_cut_off_by_the_peer_closing_ends_the_service() {
        let (hull, linuxd) = UnixStream::pair().unwrap();
        let thread = std::thread::spawn(move || control().serve(&linuxd));
        (&hull).write_all(br#"{"request":"descr"#).unwrap();
        drop(hull);
        thread.join().unwrap();
    }
}
