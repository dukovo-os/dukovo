// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A server that sends what a test says, byte by byte, and keeps what it was
//! asked.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use dukui::Url;
use rcgen::{CertificateParams, DnType, KeyPair};
use rustls::pki_types::CertificateDer;

use crate::clock::Clock;
use crate::transport::Transport;
use crate::web::{ForTests, Web};
use crate::{Client, ClientBuilder, Limits};

/// What a server was asked.
#[derive(Clone, Debug)]
pub(super) struct Asked {
    /// The first line and the headers, in small letters but for the line.
    pub(super) head: String,
    pub(super) body: Vec<u8>,
}

impl Asked {
    /// The value of the header `name`.
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        let lines = self.head.lines().skip(1);
        lines.filter_map(|line| line.split_once(": ")).find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    /// The method and the address: `GET /recipes`.
    pub(super) fn line(&self) -> &str {
        self.head.lines().next().unwrap().trim_end_matches(" HTTP/1.1")
    }
}

pub(super) struct Server {
    at: SocketAddr,
    asked: Arc<Mutex<Vec<Asked>>>,
    ended: Arc<AtomicBool>,
}

impl Server {
    /// A server that has `answer` write to each connection, with the number
    /// of the request from 0 on and what it says.
    pub(super) fn new(
        answer: impl Fn(&mut TcpStream, usize, &Asked) + Send + Sync + 'static,
    ) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let ended = Arc::new(AtomicBool::new(false));
        let (kept, over, answer) = (Arc::clone(&asked), Arc::clone(&ended), Arc::new(answer));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if over.load(Ordering::Relaxed) {
                    break;
                }
                let (kept, answer) = (Arc::clone(&kept), Arc::clone(&answer));
                thread::spawn(move || {
                    let mut stream = stream;
                    let Some(asked) = read(&stream) else { return };
                    let number = {
                        let mut kept = kept.lock().unwrap();
                        kept.push(asked.clone());
                        kept.len() - 1
                    };
                    answer(&mut stream, number, &asked);
                });
            }
        });
        Server { at, asked, ended }
    }

    /// A server that gives each request the next of `answers`, and the last
    /// from then on.
    pub(super) fn giving(answers: Vec<Vec<u8>>) -> Server {
        Server::new(move |stream, number, _| {
            let _ = stream.write_all(&answers[number.min(answers.len() - 1)]);
        })
    }

    pub(super) fn address(&self) -> SocketAddr {
        self.at
    }

    /// The address of `path` on it.
    pub(super) fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}{path}", self.at)).unwrap()
    }

    pub(super) fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    /// The lines of what it was asked.
    pub(super) fn lines(&self) -> Vec<String> {
        self.asked().iter().map(|asked| asked.line().to_owned()).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.at);
    }
}

fn read(stream: &TcpStream) -> Option<Asked> {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            break;
        }
        match line.split_once(": ") {
            Some((name, value)) => {
                head.push_str(&format!("{}: {}\n", name.to_ascii_lowercase(), value.trim_end()));
            }
            None => head.push_str(&format!("{}\n", line.trim_end())),
        }
    }
    let mut asked = Asked { head, body: Vec::new() };
    let size = asked.header("content-length").map_or(0, |size| size.parse().unwrap());
    asked.body.resize(size, 0);
    reader.read_exact(&mut asked.body).ok()?;
    Some(asked)
}

/// An answer with the line `status`, such as `200 OK`, these headers and the
/// body, after which the connection closes.
pub(super) fn answer(status: &str, headers: &[&str], body: impl AsRef<[u8]>) -> Vec<u8> {
    let body = body.as_ref();
    let mut more = headers.join("\r\n");
    if !more.is_empty() {
        more.push_str("\r\n");
    }
    let head = format!(
        "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {}\r\n{more}\r\n",
        body.len()
    );
    [head.into_bytes(), body.to_vec()].concat()
}

/// Limits that a test need not wait long for.
pub(super) fn short() -> Limits {
    Limits { connect: Duration::from_secs(5), quiet: Duration::from_millis(400), size: 1_000_000 }
}

/// A client of the tests' servers, whose waits between repeats are counted
/// and not waited for when `counted`.
pub(super) fn client_of(builder: ClientBuilder, only: ForTests, counted: bool) -> Client {
    let (_, limits) = builder.agent();
    let clock = if counted { Clock::Counted(Arc::default()) } else { Clock::Machine };
    builder.over(Transport::Web(Web::for_tests(limits, only)), clock, true)
}

/// The servers `named`, whose names there is no other way to find.
pub(super) fn named(named: &[(&str, &Server)]) -> ForTests {
    let names = named.iter().map(|(name, server)| ((*name).to_owned(), server.address()));
    ForTests { names: names.collect(), authority: nobody() }
}

/// An authority that vouches for no server of the tests.
pub(super) fn nobody() -> CertificateDer<'static> {
    let key = KeyPair::generate().unwrap();
    let mut about = CertificateParams::new(Vec::new()).unwrap();
    about.distinguished_name.push(DnType::CommonName, "Nobody");
    about.self_signed(&key).unwrap().der().clone()
}

/// A client with short limits, for servers that are found by their address.
pub(super) fn client() -> Client {
    client_of(Client::builder("tests/1").limits(short()), named(&[]), true)
}

/// The same, which waits in truth.
pub(super) fn patient() -> Client {
    client_of(Client::builder("tests/1").limits(short()), named(&[]), false)
}
