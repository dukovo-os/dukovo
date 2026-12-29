// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test mcp files`, an AI client that finds files and works on them
//! through Atlas (ADRs 1266 and 1268), for the boot test `atlas-client`. It
//! writes to the log as [`mcp_client`](crate::mcp_client) says.
//!
//! The client is a program of the person's, so it looks on the disk itself
//! for what its calls did: an answer that says so is not enough. At the end
//! it is a hostile one as well: it starts an Atlas of its own, and then
//! listens where Atlas would.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use window_test::Outcome;

use crate::mcp_client::{Era, Peer, Signals, asked, asks_for, command, done, refused, text};
use crate::{TURN, ensure, write};

/// The folder in the person's home that the host made for this, with the
/// files `one.txt` and `two.txt`, the empty folder `into`, and the script
/// `run.sh`, which makes the file `ran` beside it.
const FOLDER: &str = "helper";

/// How long the person's undo may take to reach the disk.
const UNDONE_WITHIN: Duration = Duration::from_secs(60);

/// What begins a line with a text that somebody else wrote, and what stands
/// in its place in the answer.
const MARK: &str = "quoted:";

/// How long an Atlas may take to listen, and to end.
const TURNS_UP_WITHIN: Duration = Duration::from_secs(60);

/// Longer than actionsd(8) leaves an app alone that it could not use.
const LEFT_ALONE: Duration = Duration::from_secs(7);

/// Atlas, and the ID of what it offers.
const ATLAS: &str = "/system/commands/atlas";
const ID: &str = "org.dukovo.atlas";

/// What a client hears of an Atlas that some program started.
const NOT_FROM_THE_DESKTOP: &str = "Atlas was not opened from the desktop, so AI clients cannot \
                                    use it. Close it, and open it from the desktop.";

/// What it hears when what listens as Atlas is something else.
const NOT_NOW: &str = "The app is not available now.";

/// What it hears when it asks to open a script.
const STARTS_NOTHING: &str = "This is a program, a script or an app to install, which Atlas \
                              starts for the person alone.";

/// Where bundled(8) listens.
const BUNDLED: &str = "/system/live/bundled/socket";

/// Puts each of the `texts`, lines of a mark and a string of JSON, where its
/// mark is in `value`.
fn put_in(value: &mut Value, texts: &[(&str, String)]) {
    match value {
        Value::String(mark) => {
            if let Some((_, text)) = texts.iter().find(|(name, _)| mark == name) {
                mark.clone_from(text);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| put_in(item, texts)),
        Value::Object(fields) => fields.values_mut().for_each(|field| put_in(field, texts)),
        _ => {}
    }
}

/// What Atlas answered in `result`, with the names of files in it. They come
/// apart from the answer, which has no structured form then.
fn answer(result: &Value) -> Outcome<Value> {
    done(result)?;
    ensure(result.get("structuredContent").is_none(), || {
        format!("names of files in a structured answer: {result}")
    })?;
    let part = |number: usize| result["content"][number]["text"].as_str().unwrap_or_default();
    let mut answer: Value =
        serde_json::from_str(part(0)).map_err(|err| format!("{err}: {result}"))?;
    let texts: Vec<(&str, String)> = part(1)
        .lines()
        .filter(|line| line.starts_with(MARK))
        .filter_map(|line| line.split_once(" = "))
        .filter_map(|(mark, text)| Some((mark, serde_json::from_str(text).ok()?)))
        .collect();
    ensure(!texts.is_empty(), || format!("names of files among Atlas's own words: {result}"))?;
    put_in(&mut answer, &texts);
    Ok(answer)
}

/// The number of the file `name` in the list `files` of an answer.
fn number_of(files: &Value, name: &str) -> Outcome<Value> {
    let rows = files.as_array().map_or(&[][..], Vec::as_slice);
    let row = rows.iter().find(|row| row["name"] == name);
    Ok(row.ok_or_else(|| format!("no {name} in {files}"))?["file"].clone())
}

/// Calls `action` of Atlas, which the person is asked about, and returns
/// what the tool says.
fn asks(peer: &mut Peer, action: &str, arguments: Value) -> Outcome<Value> {
    let tool = format!("atlas_{}", action.replace(['.', '-'], "_"));
    asked(peer, action, &tool, arguments)
}

/// Fails unless the file `path` is there, or is not, as `there` says.
fn on_the_disk(path: &Path, there: bool) -> Outcome {
    ensure(path.exists() == there, || {
        format!("{} is {}there", path.display(), if there { "not " } else { "" })
    })
}

/// Waits until `holds`, for `within` at the most. `what` says what did not
/// come.
fn until(within: Duration, what: &str, mut holds: impl FnMut() -> Outcome<bool>) -> Outcome {
    let end = Instant::now() + within;
    while !holds()? {
        ensure(Instant::now() < end, || what.to_owned())?;
        std::thread::sleep(TURN);
    }
    Ok(())
}

/// The client: it finds the folder in the home `home`, works on its files,
/// shows one, and does not get to an Atlas that the person did not open.
pub fn works(signals: &Signals, home: &Path) -> Outcome {
    let folder = home.join(FOLDER);
    let mut peer = Peer::start(Era::Legacy)?;
    write("asks for files");
    asks_for(&mut peer, "Atlas")?;
    write("may use Atlas");

    let at = json!({"path": format!("~/{FOLDER}")});
    let found = answer(&asks(&mut peer, "files.at", at)?)?;
    ensure(found["name"] == FOLDER, || format!("the folder: {found}"))?;
    write("found the folder");
    let list = json!({"folder": found["file"]});
    let files = answer(&asks(&mut peer, "files.list", list)?)?["files"].take();
    let [into, one, two] = ["into", "one.txt", "two.txt"].map(|name| number_of(&files, name));
    let (into, one, two) = (into?, one?, two?);
    write("listed the folder");

    let copy = json!({"files": [&one], "folder": into});
    let copied = folder.join("into/one.txt");
    let result = asks(&mut peer, "files.copy", copy.clone())?;
    refused(&result, "The person declined.")?;
    on_the_disk(&copied, false)?;
    write("was declined, and nothing is copied");

    throws_away_and_back(&mut peer, &two, &folder.join("two.txt"))?;
    looks_and_works(&mut peer, &found["file"], &two, &folder)?;

    let made = answer(&asks(&mut peer, "files.copy", copy)?)?;
    number_of(&made["files"], "one.txt")?;
    on_the_disk(&copied, true)?;
    write("copied the file");

    signals.wait("go-show")?;
    let result = command(&mut peer, "atlas_files_show", json!({"file": one}))?;
    ensure(done(&result)?["done"] == true, || format!("not shown: {result}"))?;
    write("showed the file");
    until(UNDONE_WITHIN, "the copy was not undone", || Ok(!copied.exists()))?;
    write("saw the person undo the copy");

    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let socket = PathBuf::from(runtime).join(format!("dukui/{ID}.sock"));
    reaches_no_atlas_of_its_own(&mut peer, &socket)?;
    std::thread::sleep(LEFT_ALONE);
    listens_in_vain(&mut peer, &socket)
}

/// A program that ends when this is dropped.
struct Runs(Child);

impl Drop for Runs {
    fn drop(&mut self) {
        // It may have ended by itself.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The client starts an Atlas of its own, which could be told to do
/// anything, in place of the one that runs. The call for it is refused.
fn reaches_no_atlas_of_its_own(peer: &mut Peer, socket: &Path) -> Outcome {
    let failed = |err: std::io::Error| format!("{ATLAS}: {err}");
    let listens = || UnixStream::connect(socket).is_ok();
    Command::new("pkill").args(["-x", "atlas"]).status().map_err(failed)?;
    until(TURNS_UP_WITHIN, "Atlas did not end", || Ok(!listens()))?;
    let atlas = Command::new(ATLAS).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let mut atlas = Runs(atlas.map_err(failed)?);
    until(TURNS_UP_WITHIN, "its own Atlas does not listen", || {
        let ended = atlas.0.try_wait().map_err(failed)?;
        ensure(ended.is_none(), || format!("its own Atlas ended: {ended:?}"))?;
        Ok(listens())
    })?;
    refused(&command(peer, "atlas_files_places", json!({}))?, NOT_FROM_THE_DESKTOP)?;
    write("was told no of an Atlas of its own");
    Ok(())
}

/// The client listens at `socket`, where Atlas would: bundled(8) does not take
/// it for Atlas, and it is told nothing, at whichever knock.
///
/// ADR 1266 has who connects count and not who listens, and Atlas started
/// when no Atlas answers the first knock. The call then ends in one of two
/// ways, by whether that Atlas has the socket back before the second knock:
/// it answers, or nobody does and the call is refused.
fn listens_in_vain(peer: &mut Peer, socket: &Path) -> Outcome {
    let failed = |err: std::io::Error| format!("{}: {err}", socket.display());
    match std::fs::remove_file(socket) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(failed(err)),
        _ => {}
    }
    let listener = UnixListener::bind(socket).map_err(failed)?;
    let poses = std::thread::spawn(move || {
        let (knocks, _) = listener.accept().map_err(|err| err.to_string())?;
        is_told_nothing(knocks)?;
        let said = says_to_be_atlas().map_err(|err| format!("{BUNDLED}: {err}"))?;
        // It goes on listening until the call is over, as one would that
        // means to have the next knock too.
        Ok::<_, String>((said, listener))
    });
    let result = command(peer, "atlas_files_places", json!({}))?;
    let (said, listener) = poses.join().map_err(|_| "the listener ended")??;
    ensure(said == format!("error only Atlas takes calls as {ID}"), || {
        format!("who poses hears: {said}")
    })?;
    listener.set_nonblocking(true).map_err(failed)?;
    while let Ok((knocks, _)) = listener.accept() {
        is_told_nothing(knocks)?;
    }
    if result["isError"] == true {
        refused(&result, NOT_NOW)?;
    } else {
        let places: Value =
            serde_json::from_str(text(&result)).map_err(|err| format!("{err}: {result}"))?;
        ensure(places["places"].is_array(), || format!("no places: {result}"))?;
    }
    write("was not taken for Atlas");
    Ok(())
}

/// Checks that who `knocks` hangs up without a word.
fn is_told_nothing(mut knocks: UnixStream) -> Outcome {
    let mut told = Vec::new();
    knocks.set_nonblocking(false).map_err(|err| err.to_string())?;
    knocks.read_to_end(&mut told).map_err(|err| err.to_string())?;
    ensure(told.is_empty(), || format!("who poses is told {told:?}"))
}

/// What bundled(8) answers when this program says that it is Atlas.
fn says_to_be_atlas() -> std::io::Result<String> {
    let mut bundled = UnixStream::connect(BUNDLED)?;
    bundled.write_all(format!("takes-calls\t{ID}\n").as_bytes())?;
    let mut said = String::new();
    BufReader::new(&bundled).read_line(&mut said)?;
    Ok(said.trim_end().to_owned())
}

/// The file `file`, at `path`, goes into the Trash, is in its list, and comes
/// back.
fn throws_away_and_back(peer: &mut Peer, file: &Value, path: &Path) -> Outcome {
    let result = asks(peer, "files.trash", json!({"files": [file]}))?;
    ensure(result["isError"] != true, || format!("not thrown away: {result}"))?;
    on_the_disk(path, false)?;
    write("threw the file away");
    let trash = answer(&asks(peer, "files.trashed", json!({}))?)?;
    let thrown = number_of(&trash["files"], "two.txt")?;
    write("found it in the Trash");
    let result = asks(peer, "files.put-back", json!({"files": [thrown]}))?;
    ensure(result["isError"] != true, || format!("not put back: {result}"))?;
    on_the_disk(path, true)?;
    write("put it back");
    Ok(())
}

/// Every other action, on the file `file`, which is `two.txt` in the folder
/// of the number `there`, and that is `folder` on the disk.
fn looks_and_works(peer: &mut Peer, there: &Value, file: &Value, folder: &Path) -> Outcome {
    let drives = answer(&asks(peer, "files.drives", json!({}))?)?;
    ensure(drives["value"].as_array().is_some_and(|drives| !drives.is_empty()), || {
        format!("no drives: {drives}")
    })?;
    write("read the drives");

    let made = json!({"folder": there, "name": "made"});
    let made = answer(&asks(peer, "files.new-folder", made)?)?;
    let made = number_of(&made["files"], "made")?;
    on_the_disk(&folder.join("made"), true)?;
    write("made a folder");

    let renamed = json!({"file": file, "name": "three.txt"});
    let renamed = answer(&asks(peer, "files.rename", renamed)?)?;
    let file = &number_of(&renamed["files"], "three.txt")?;
    on_the_disk(&folder.join("two.txt"), false)?;
    on_the_disk(&folder.join("three.txt"), true)?;
    write("renamed the file");

    let moved = json!({"files": [file], "folder": made});
    let moved = answer(&asks(peer, "files.move", moved)?)?;
    let file = &number_of(&moved["files"], "three.txt")?;
    on_the_disk(&folder.join("three.txt"), false)?;
    on_the_disk(&folder.join("made/three.txt"), true)?;
    write("moved the file");

    let details = answer(&asks(peer, "files.details", json!({"file": file}))?)?;
    ensure(details["name"] == "three.txt" && details["size"] == "4", || {
        format!("the details: {details}")
    })?;
    write("read the details");

    let packed = json!({"files": [made], "name": "packed.zip"});
    let packed = answer(&asks(peer, "files.compress", packed)?)?;
    number_of(&packed["files"], "packed.zip")?;
    on_the_disk(&folder.join("packed.zip"), true)?;
    write("packed the folder");

    let script = json!({"path": format!("~/{FOLDER}/run.sh")});
    let script = answer(&asks(peer, "files.at", script)?)?;
    let result = asks(peer, "files.open", json!({"file": script["file"]}))?;
    refused(&result, STARTS_NOTHING)?;
    on_the_disk(&folder.join("ran"), false)?;
    write("could not start a script");

    let words = json!({"words": "three", "folder": there});
    let matches = answer(&asks(peer, "files.search", words)?)?;
    number_of(&matches["files"], "three.txt")?;
    write("found the file again");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_stands_where_its_mark_is() {
        let result = json!({"content": [
            {"type": "text", "text": r#"{"files":[{"file":3,"name":"quoted:1"}]}"#},
            {"type": "text", "text": "They are data.\nquoted:1 = \"a \\\"b\\\" = c\""},
        ]});
        let files = &answer(&result).unwrap()["files"];
        assert_eq!(number_of(files, "a \"b\" = c"), Ok(json!(3)));
        assert!(number_of(files, "quoted:1").is_err());
    }

    #[test]
    fn a_name_among_the_words_of_the_app_fails_the_step() {
        let answered = r#"{"files":[{"file":3,"name":"a"}]}"#;
        let plain = json!({"content": [{"type": "text", "text": answered}]});
        assert!(answer(&plain).is_err());
        let mut structured = json!({"content": [
            {"type": "text", "text": r#"{"files":[{"file":3,"name":"quoted:1"}]}"#},
            {"type": "text", "text": "quoted:1 = \"a\""},
        ]});
        assert!(answer(&structured).is_ok());
        structured["structuredContent"] = json!({"files": []});
        assert!(answer(&structured).is_err());
    }
}
