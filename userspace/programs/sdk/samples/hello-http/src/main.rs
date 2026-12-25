//! A small HTTP service: `GET /` says hello, and `GET /health` says that it
//! is well.
//!
//! A fixed number of threads answer, each one connection at a time, and no
//! request holds one for longer than a few seconds, so that a slow or a rude
//! client costs no more than that.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// The program's name, as its log lines say it.
const NAME: &str = env!("CARGO_PKG_NAME");

/// The port when `PORT` does not name one.
const PORT: u16 = 8080;

/// How many requests are answered at once.
const WORKERS: usize = 4;

/// The most bytes of a request's head: more than a browser sends.
const MOST_HEAD: u64 = 8 << 10;

/// How long a client has to send its head, and to take the answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// The answer to a request: its status and its text.
#[derive(Debug, PartialEq, Eq)]
struct Answer {
    status: &'static str,
    text: &'static str,
}

/// What a request whose first line is `request` is answered with.
fn answer(request: &str) -> Answer {
    let mut words = request.split_whitespace();
    let (status, text) = match (words.next(), words.next(), words.next()) {
        (Some("GET"), Some(path), Some(version)) if version.starts_with("HTTP/1.") => {
            match path.split('?').next() {
                Some("/") => ("200 OK", "Hello from Dukovo\n"),
                Some("/health") => ("200 OK", "ok\n"),
                _ => ("404 Not Found", "there is nothing here\n"),
            }
        }
        (Some(_), Some(_), Some(version)) if version.starts_with("HTTP/1.") => {
            ("405 Method Not Allowed", "only GET is answered\n")
        }
        _ => ("400 Bad Request", "that is no request\n"),
    };
    Answer { status, text }
}

/// Reads one request's head and answers it.
fn serve(stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut head = BufReader::new((&stream).take(MOST_HEAD));
    let mut first = String::new();
    head.read_line(&mut first)?;
    // The answer waits for the empty line that ends the head: closing with
    // bytes unread would reset the connection and lose the answer.
    let mut line = String::new();
    while head.read_line(&mut line)? > 0 && !matches!(line.as_str(), "\r\n" | "\n") {
        line.clear();
    }
    let Answer { status, text } = answer(&first);
    write!(
        &stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    )
}

/// Starts the threads that answer what comes to `listener`, and waits for
/// them.
fn run(listener: TcpListener) {
    let listener = Arc::new(listener);
    let workers: Vec<_> = (0..WORKERS)
        .map(|_| {
            let listener = Arc::clone(&listener);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if let Err(why) = stream.and_then(serve) {
                        eprintln!("{NAME}: a request failed: {why}");
                    }
                }
            })
        })
        .collect();
    for worker in workers {
        // A worker ends only by panicking, which it has then said.
        let _ = worker.join();
    }
}

fn main() -> io::Result<()> {
    let port = match std::env::var("PORT") {
        Ok(text) => text
            .parse()
            .map_err(|_| io::Error::other(format!("PORT `{text}` is no port")))?,
        Err(_) => PORT,
    };
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
    println!("{NAME} listens on port {port}");
    run(listener);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use super::*;

    /// A running service on a free port of this computer.
    fn started() -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || run(listener));
        address
    }

    fn ask(address: SocketAddr, request: &str) -> String {
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut said = String::new();
        stream.read_to_string(&mut said).unwrap();
        said
    }

    #[test]
    fn health_answers_ok() {
        let said = ask(started(), "GET /health HTTP/1.1\r\nHost: here\r\n\r\n");
        assert!(said.starts_with("HTTP/1.1 200 OK\r\n"), "{said}");
        assert!(said.ends_with("\r\n\r\nok\n"), "{said}");
    }

    #[test]
    fn what_is_not_there_and_what_is_no_get_are_refused() {
        let address = started();
        let status = |request: &str| ask(address, request).lines().next().unwrap().to_string();
        assert_eq!(
            status("GET /none HTTP/1.1\r\n\r\n"),
            "HTTP/1.1 404 Not Found"
        );
        assert_eq!(
            status("POST / HTTP/1.1\r\n\r\n"),
            "HTTP/1.1 405 Method Not Allowed"
        );
        assert_eq!(status("hello\r\n\r\n"), "HTTP/1.1 400 Bad Request");
        assert_eq!(answer("GET /?name=a HTTP/1.0").status, "200 OK");
    }

    #[test]
    fn a_client_that_says_nothing_holds_up_nobody() {
        let address = started();
        let idle: Vec<TcpStream> = (0..WORKERS - 1)
            .map(|_| TcpStream::connect(address).unwrap())
            .collect();
        assert!(ask(address, "GET / HTTP/1.1\r\n\r\n").contains("Hello"));
        drop(idle);
    }
}
