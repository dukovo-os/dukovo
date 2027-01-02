// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Answers by chance: whatever a server sends, a request ends, with an answer
//! within its limits or with a problem that can be said.

use std::io::Write;

use dukui::Reason;

use super::server::{Server, client};
use crate::chance::Chances;
use crate::unpack::tests::packed;

const PIECES: [&str; 24] = [
    "HTTP/1.1 200 OK\r\n",
    "HTTP/1.1 206 Part\r\n",
    "HTTP/1.1 302 Found\r\n",
    "HTTP/1.1 429 Many\r\n",
    "HTTP/1.1 100 Go on\r\n",
    "location: /\r\n",
    "location: http://[::\r\n",
    "content-length: 4\r\n",
    "content-length: 99999999\r\n",
    "content-length: x\r\n",
    "transfer-encoding: chunked\r\n",
    "content-encoding: gzip\r\n",
    "content-type: application/json\r\n",
    "link: <?a>; rel=next\r\n",
    "retry-after: 1\r\n",
    "etag: \"\"\r\n",
    "\r\n",
    "\r\n\r\n",
    "4\r\nsoup\r\n",
    "ffffffffffffffff\r\n",
    "0\r\n\r\n",
    "{\"message\":",
    "\0\u{7f}é",
    "soup",
];

#[tokio::test(flavor = "multi_thread")]
async fn whatever_a_server_sends_a_request_ends() {
    let server = Server::new(|stream, number, _| {
        let mut chances = Chances::new(number as u64 * 7_919 + 3);
        // Most begin as an answer does, or nothing would come further.
        let mut bytes = PIECES[chances.below(5)].as_bytes().to_vec();
        for _ in 0..chances.below(12) {
            bytes.extend_from_slice(chances.of(&PIECES).as_bytes());
        }
        if chances.below(4) == 0 {
            bytes.extend_from_slice(&packed(b"soup"));
        }
        for _ in 0..chances.below(3) {
            let at = chances.below(bytes.len());
            bytes[at] = u8::try_from(chances.below(256)).unwrap();
        }
        let _ = stream.write_all(&bytes);
    });
    let (client, url) = (client(), server.url("/"));
    let mut answers = 0;
    for _ in 0..1_500 {
        // A POST, as it is made once.
        match client.post(&url).send().await {
            Ok(answer) => {
                answers += 1;
                assert!(answer.bytes().len() <= 1_000_000);
                assert!((200..300).contains(&answer.status()));
            }
            Err(problem) => assert!(!problem.reason().in_english().is_empty()),
        }
    }
    assert!(answers > 20, "only {answers} came so far as to be answers");
}
