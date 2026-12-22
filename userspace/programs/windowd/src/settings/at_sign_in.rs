// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command the desktop starts with when the person signs in at a
//! console (desktop(1), ADR 0850): `at_sign_in` in the person's own
//! settings file, a list of the command's words. A person who keeps
//! none has no desktop started for them.
//!
//! `desktop --at-sign-in` keeps it, and `desktop --signed-in`, which a
//! sign-in shell on a console runs, reads it. The system's file sets
//! it for nobody: whether a desktop starts is each person's to say.

use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

/// The key.
pub const KEY: &str = "at_sign_in";

/// The words of the command `value` keeps, which is the key's.
///
/// # Errors
///
/// What `value` is instead of a command's words.
pub fn words(value: &Value) -> Result<Vec<String>, String> {
    let list = value.as_array().ok_or("`at_sign_in` is not a list of a command's words")?;
    let word = |word: &Value| {
        let text = word.as_str().map(str::to_owned);
        text.ok_or_else(|| format!("`at_sign_in` has {word}, which is not a word of a command"))
    };
    let words = list.iter().map(word).collect::<Result<Vec<String>, String>>()?;
    match words.first() {
        Some(program) if program.is_empty() => {
            Err("`at_sign_in` names no program: its first word is empty".to_owned())
        }
        _ => Ok(words),
    }
}

/// The command a settings file with `text` keeps: its words, or none
/// when it keeps no command.
///
/// # Errors
///
/// Why the text keeps none that can be told: it is not what a settings
/// file is, or the key is not a command's words.
pub fn command_in(text: &str) -> Result<Vec<String>, String> {
    let root = serde_json::from_str::<Value>(text).map_err(|err| format!("not JSON: {err}"))?;
    let root = root.as_object().ok_or("not a JSON object")?;
    root.get(KEY).map_or_else(|| Ok(Vec::new()), words)
}

/// The command the settings file `file` keeps, as [`command_in`] reads
/// it. A file that is not there keeps none.
///
/// # Errors
///
/// Why the file keeps none that can be told, for the person to read.
pub fn kept(file: &Path) -> Result<Vec<String>, String> {
    match fs::read_to_string(file) {
        Ok(text) => command_in(&text).map_err(|why| format!("{}: {why}", file.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("{}: {error}", file.display())),
    }
}

/// Whether a screen session of a person with the settings file `file`
/// starts with the system's terminal: they keep no command, or that one
/// alone, or the file keeps none that can be told, which `login --screen`
/// says as it starts the terminal (login(1)). An empty list is the wish
/// to start nothing.
pub fn is_the_terminal(file: &Path) -> bool {
    let Ok(text) = fs::read_to_string(file) else { return true };
    let root = serde_json::from_str::<Value>(&text).ok();
    let kept = root.as_ref().and_then(|root| root.as_object()?.get(KEY));
    kept.is_none_or(|value| words(value).map_or(true, |words| words == [crate::terminal::PROGRAM]))
}

/// The text of a settings file that had `text`, or was not there, once
/// it keeps `command`, or keeps none if that is empty. Everything else
/// in the file stays; its keys are written in the alphabet's order.
///
/// # Errors
///
/// Why the command cannot be put into the text: the text is not what a
/// settings file is, and is not to be written over.
pub fn with_command(text: Option<&str>, command: &[String]) -> Result<String, String> {
    let mut root = match text {
        Some(text) => {
            serde_json::from_str::<Value>(text).map_err(|err| format!("not JSON: {err}"))?
        }
        None => Value::Object(Map::new()),
    };
    let object = root.as_object_mut().ok_or("not a JSON object")?;
    if command.is_empty() {
        object.remove(KEY);
    } else {
        let words = command.iter().cloned().map(Value::String).collect();
        object.insert(KEY.to_owned(), Value::Array(words));
    }
    let mut text = serde_json::to_string_pretty(&root).map_err(|err| err.to_string())?;
    text.push('\n');
    Ok(text)
}

/// Keeps `command` in the settings file `file`, as [`with_command`]
/// does, or keeps none if it is empty. No file is begun to keep none
/// in.
///
/// # Errors
///
/// Why the file was not written, for the person to read.
pub fn keep(file: &Path, command: &[String]) -> Result<(), String> {
    super::rewrite(file, |before| match before {
        None if command.is_empty() => Ok(None),
        before => with_command(before, command).map(Some),
    })
}

#[cfg(test)]
mod tests {
    use super::super::Settings;
    use super::*;

    fn command(words: &[&str]) -> Vec<String> {
        words.iter().map(|&word| word.to_owned()).collect()
    }

    #[test]
    fn a_command_is_kept_word_by_word_and_everything_else_stays() {
        let before = r#"{ "pointer": { "speed": 0.5 }, "theme": "dusk" }"#;
        let terminal = command(&["terminal", "--title", "", "two words"]);
        let after = with_command(Some(before), &terminal).unwrap();
        assert_eq!(command_in(&after), Ok(terminal));
        let read: Value = serde_json::from_str(&after).unwrap();
        assert_eq!(read["pointer"]["speed"], 0.5);
        assert_eq!(read["theme"], "dusk");
        // Another takes its place, and none leaves the file as it was.
        let other = with_command(Some(&after), &command(&["files"])).unwrap();
        assert_eq!(command_in(&other), Ok(command(&["files"])));
        let off = with_command(Some(&other), &[]).unwrap();
        assert_eq!(command_in(&off), Ok(Vec::new()));
        let read: Value = serde_json::from_str(&off).unwrap();
        assert_eq!(read, serde_json::json!({ "pointer": { "speed": 0.5 }, "theme": "dusk" }));
        // A file that is not there is begun.
        let new = with_command(None, &command(&["files"])).unwrap();
        assert_eq!(new, "{\n  \"at_sign_in\": [\n    \"files\"\n  ]\n}\n");
    }

    #[test]
    fn what_is_no_command_is_named_and_starts_nothing() {
        assert_eq!(command_in("{}"), Ok(Vec::new()));
        assert_eq!(command_in(r#"{ "at_sign_in": [] }"#), Ok(Vec::new()));
        for (text, why) in [
            (r#"{ "at_sign_in": "files" }"#, "`at_sign_in` is not a list of a command's words"),
            (r#"{ "at_sign_in": ["files", 3] }"#, "`at_sign_in` has 3, which is not a word"),
            (r#"{ "at_sign_in": ["", "files"] }"#, "`at_sign_in` names no program"),
            ("[]", "not a JSON object"),
            ("{ nope", "not JSON"),
        ] {
            let wrong = command_in(text).unwrap_err();
            assert!(wrong.starts_with(why), "{text}: {wrong}");
        }
        // A key that is wrong is written over by a command; a file
        // that is not settings is left.
        let over = with_command(Some(r#"{ "at_sign_in": "files" }"#), &command(&["files"]));
        assert_eq!(command_in(&over.unwrap()), Ok(command(&["files"])));
        assert_eq!(
            with_command(Some("[]"), &command(&["files"])).unwrap_err(),
            "not a JSON object"
        );
        // The window server, which reads the same files, says what is
        // wrong with the key and is not stopped by it.
        let mut settings = Settings::default();
        assert_eq!(settings.lay("personal", r#"{ "at_sign_in": ["files"] }"#), [""; 0]);
        let wrong = settings.lay("personal", r#"{ "at_sign_in": 3, "pointer": { "speed": 1 } }"#);
        assert_eq!(wrong, ["personal: `at_sign_in` is not a list of a command's words"]);
        assert_eq!(settings.pointer_speed, 1.0);
    }

    #[test]
    fn the_person_s_file_keeps_the_command_and_none_is_begun_to_keep_none() {
        let folder =
            std::env::temp_dir().join(format!("windowd-at-sign-in-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = folder.join("home/.config/windowd.json");
        assert_eq!(kept(&file), Ok(Vec::new()));
        keep(&file, &[]).unwrap();
        assert!(!folder.exists());
        keep(&file, &command(&["terminal"])).unwrap();
        assert_eq!(kept(&file), Ok(command(&["terminal"])));
        keep(&file, &[]).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "{}\n");
        // A file that is not settings is not written over, and says so.
        fs::write(&file, "not settings").unwrap();
        let refused = keep(&file, &command(&["terminal"])).unwrap_err();
        assert!(refused.contains("windowd.json: not JSON"), "{refused}");
        assert!(kept(&file).unwrap_err().contains("windowd.json: not JSON"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "not settings");
        fs::remove_dir_all(&folder).unwrap();
    }
}
