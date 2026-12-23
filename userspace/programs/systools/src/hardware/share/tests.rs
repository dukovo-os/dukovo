// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::thread::{self, JoinHandle};

use serde_json::{Value, json};

use super::*;

/// A reportd that answers a connection with each of `answers` in turn, and
/// the requests it was sent.
pub(super) fn reportd(name: &str, answers: Vec<String>) -> (Client, JoinHandle<Vec<Value>>) {
    let dir = std::env::temp_dir().join(format!("hardware-share-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    let served = thread::spawn(move || {
        let mut requests = Vec::new();
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            requests.push(serde_json::from_str(&request).unwrap());
            stream.write_all(format!("{answer}\n").as_bytes()).unwrap();
        }
        requests
    });
    (Client::at(&socket), served)
}

/// A reportd nobody is to ask.
fn absent() -> Client {
    Client::at(Path::new("/nowhere/socket"))
}

/// The line reportd answers with `value`.
pub(super) fn line_of(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap()
}

/// What `command` writes, and how it ends.
fn output(client: &Client, command: Command) -> (Result<i32, String>, String) {
    let mut out = Vec::new();
    let ended = run(client, command, &mut out).map_err(|fail| fail.message);
    (ended, String::from_utf8(out).unwrap())
}

fn parsed(words: &[&str]) -> Result<Command, Fail> {
    parse(&mut Args::new("hardware", words.iter().map(OsString::from).collect()))
}

fn choice(leave_out: &[u32], problems: &[u32]) -> Choice {
    Choice { leave_out: leave_out.to_vec(), problems: problems.to_vec() }
}

#[test]
fn the_command_alone_takes_what_to_leave_out_to_mark_and_to_save() {
    let share = |choice, save: Option<&str>| Command::Share { choice, save: save.map(Into::into) };
    assert_eq!(parsed(&[]).unwrap(), share(choice(&[], &[]), None));
    assert_eq!(
        parsed(&["--leave-out", "2,5", "--problems=1", "--leave-out", "7"]).unwrap(),
        share(choice(&[2, 5, 7], &[1]), None)
    );
    assert_eq!(
        parsed(&["--save", "out.json", "--problems", "3, 4"]).unwrap(),
        share(choice(&[], &[3, 4]), Some("out.json"))
    );
}

#[test]
fn each_command_takes_its_operand_and_its_options() {
    assert_eq!(parsed(&["list"]).unwrap(), Command::List { json: false });
    assert_eq!(parsed(&["list", "--json"]).unwrap(), Command::List { json: true });
    assert_eq!(parsed(&["text", "4f3a9c0e"]).unwrap(), Command::Text("4f3a9c0e".into()));
    assert_eq!(parsed(&["delete", "4f3a9c0e"]).unwrap(), Command::Delete("4f3a9c0e".into()));
    assert_eq!(parsed(&["draft", "--json"]).unwrap(), Command::Draft);
    assert_eq!(
        parsed(&["change", "d1", "--sha256", "ab", "--leave-out", "2", "--json"]).unwrap(),
        Command::Change { draft: "d1".into(), sha256: "ab".into(), choice: choice(&[2], &[]) }
    );
    // Every part is in again when a change names none.
    assert_eq!(
        parsed(&["change", "d1", "--sha256", "ab", "--json"]).unwrap(),
        Command::Change { draft: "d1".into(), sha256: "ab".into(), choice: choice(&[], &[]) }
    );
    assert_eq!(
        parsed(&["send", "d1", "--sha256", "ab", "--json"]).unwrap(),
        Command::Send { draft: "d1".into(), sha256: "ab".into() }
    );
}

#[test]
fn a_mistake_in_the_command_line_says_what_it_is() {
    for (words, message) in [
        (&["upload"][..], "hardware share has no command 'upload'"),
        (&["text"], "hardware share text takes a profile's ID"),
        (&["delete", "a", "b"], "hardware share delete takes a profile's ID"),
        (&["change", "--json"], "hardware share change takes a draft's ID"),
        (&["list", "all"], "hardware share list takes no operand"),
        (&["draft"], "hardware share draft is for a program: give --json"),
        (&["send", "d1", "--sha256", "ab"], "hardware share send is for a program: give --json"),
        (&["send", "d1", "--json"], "hardware share send names the draft's SHA-256 with --sha256"),
        (
            &["change", "d1", "--json"],
            "hardware share change names the draft's SHA-256 with --sha256",
        ),
        (&["--json"], "--json is for hardware share list, draft, change and send"),
        (&["text", "a", "--json"], "--json is for hardware share list, draft, change and send"),
        (&["draft", "--json", "--sha256", "a"], "--sha256 is for hardware share change and send"),
        (&["--sha256", "a"], "--sha256 is for hardware share change and send"),
        (&["list", "--save", "f"], "--save is for hardware share alone"),
        (
            &["list", "--leave-out", "1"],
            "--leave-out and --problems are for hardware share and change",
        ),
        (
            &["delete", "a", "--problems", "1"],
            "--leave-out and --problems are for hardware share and change",
        ),
        (&["--leave-out", "two"], "--leave-out takes part numbers, as 2,5: not 'two'"),
        (&["--problems", "1,"], "--problems takes part numbers, as 2,5: not '1,'"),
        (&["--leave-out"], "an option needs a value"),
        (&["--save"], "an option needs a value"),
        (&["--save", "a", "--save", "b"], "unrecognized option '--save'"),
        (&["--force"], "unrecognized option '--force'"),
    ] {
        let fail = parsed(words).unwrap_err();
        assert_eq!(fail.message, message, "{words:?}");
        assert!(fail.usage, "{words:?}");
    }
}

#[test]
fn a_draft_and_a_change_print_reportds_answer_on_one_line() {
    let drafted = Drafted { draft: "d1".into(), sha256: "h1".into(), ..Drafted::default() };
    let (client, served) = reportd("draft", vec![line_of(&drafted), line_of(&drafted)]);
    let (ended, out) = output(&client, Command::Draft);
    assert_eq!((ended, out), (Ok(0), format!("{}\n", line_of(&drafted))));
    let command =
        Command::Change { draft: "d0".into(), sha256: "h0".into(), choice: choice(&[2], &[1]) };
    let (ended, out) = output(&client, command);
    assert_eq!((ended, out), (Ok(0), format!("{}\n", line_of(&drafted))));
    assert_eq!(
        served.join().unwrap(),
        [
            json!({"ask": "profile"}),
            json!({"ask": "profile-change", "draft": "d0", "sha256": "h0",
                   "choice": {"leave_out": [2], "problems": [1]}}),
        ]
    );
}

#[test]
fn a_send_names_the_draft_and_its_hash_and_prints_what_became_of_it() {
    let shared = Shared { id: "4f3a".into(), counted_from: None, waiting: Some("away".into()) };
    let (client, served) = reportd("send", vec![line_of(&shared)]);
    let command = Command::Send { draft: "d1".into(), sha256: "h1".into() };
    let (ended, out) = output(&client, command);
    assert_eq!(ended, Ok(0));
    assert_eq!(out, "{\"id\":\"4f3a\",\"counted_from\":null,\"waiting\":\"away\"}\n");
    assert_eq!(
        served.join().unwrap(),
        [json!({"ask": "profile-send", "draft": "d1", "sha256": "h1"})]
    );
}

#[test]
fn a_kept_text_is_written_as_it_is_and_a_delete_says_when_it_leaves_the_totals() {
    let text = "{\n  \"format\": \"dukovo-hardware-profile 1\"\n}\n";
    let (client, served) =
        reportd("text", vec![line_of(&KeptText { text: text.into() }), r#"{"ok":true}"#.into()]);
    assert_eq!(output(&client, Command::Text("4f3a9c0e".into())), (Ok(0), text.into()));
    assert_eq!(
        output(&client, Command::Delete("4f3a9c0e".into())),
        (Ok(0), "Deleted. If it was counted, it leaves the totals with the next count.\n".into())
    );
    assert_eq!(
        served.join().unwrap(),
        [
            json!({"ask": "profile-text", "profile": "4f3a9c0e"}),
            json!({"ask": "profile-delete", "profile": "4f3a9c0e"}),
        ]
    );
}

fn shared_before() -> Profiles {
    Profiles {
        enabled: true,
        server: "reports.dukovo.org".into(),
        version: "1.0.0".into(),
        offer: None,
        sent: vec![Sent {
            id: "4f3a9c0e1122334455667788990011aa".into(),
            sent: 1_795_600_000,
            counted_from: "2026-11-26".into(),
            devices: 41,
        }],
        waiting: vec![Waiting {
            id: "0011223344556677889900aabbccddee".into(),
            since: 1_795_700_000,
            tries: 3,
            error: Some("the server did not answer\x1b[2J".into()),
            next: 1_795_800_000,
        }],
    }
}

#[test]
fn the_list_as_json_is_reportds_answer_as_it_is() {
    let (client, served) = reportd("list-json", vec![line_of(&shared_before())]);
    let (ended, out) = output(&client, Command::List { json: true });
    assert_eq!((ended, out), (Ok(0), format!("{}\n", line_of(&shared_before()))));
    assert_eq!(served.join().unwrap(), [json!({"ask": "profiles"})]);
}

#[test]
fn the_tables_show_the_start_of_each_id_and_no_control_character() {
    let shared = shared_before();
    assert_eq!(
        sent_rows(&shared.sent),
        [
            ["ID", "SENT (UTC)", "DEVICES", "COUNTED FROM"],
            ["4f3a9c0e", "2026-11-25 09:46", "41", "2026-11-26"],
        ]
    );
    assert_eq!(
        waiting_rows(&shared.waiting),
        [
            ["ID", "SINCE (UTC)", "TRIES", "WHY"],
            ["00112233", "2026-11-26 13:33", "3", "the server did not answer?[2J"],
        ]
    );
    let untried = Waiting { error: None, ..shared.waiting[0].clone() };
    assert_eq!(waiting_rows(&[untried])[1][3], "-");
}

#[test]
fn a_refusal_is_said_in_reportds_words() {
    let refusal = "only an administrator shares this machine's hardware profile";
    for command in [
        Command::Draft,
        Command::List { json: false },
        Command::Text("4f3a9c0e".into()),
        Command::Delete("4f3a9c0e".into()),
    ] {
        let name = format!("refused-{}", line_of(&format!("{command:?}")).len());
        let (client, served) = reportd(&name, vec![format!("{{\"error\":\"{refusal}\"}}")]);
        assert_eq!(output(&client, command), (Err(refusal.into()), String::new()));
        served.join().unwrap();
    }
    let (ended, _) = output(&absent(), Command::Draft);
    assert!(ended.unwrap_err().starts_with("reportd is not running"));
}
