// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command line of actions(1).
//!
//! The subcommand is the first argument and nothing else. nukesh vouches
//! for every `actions` line the person types but those whose first argument
//! is `mcp`, whose input could be another program's (nukesh(1)), so no
//! other spelling may reach that subcommand.

use std::ffi::OsString;

use actions::manage::Request;
use actions::{PLUGIN_NAME_MOST, plugin_name_ok};
use serde_json::{Map, Value};

/// What `--help` says.
pub const USAGE: &str = "\
usage: actions [--json]
       actions mcp [--as-plugin NAME]
       actions call [--text] TOOL [JSON]
       actions remove CLIENT [APP]
       actions log [--since DAY] [--app ID] [--client NAME] [--json] [--wait]
       actions remote [on|off]
       actions stop [on|off]
       actions box --folder FOLDER [--read FOLDER] [--internet] [--name NAME]
                   [PROGRAM [ARGUMENT]...]
       actions box NAME
       actions box list [--json]
       actions box remove NAME
       actions data NUMBER
       actions page [log CLIENT | ACT]

With no command, list what AI clients may do, and what was refused for
good.

  mcp               serve MCP on standard input and output
  call TOOL [JSON]  call one tool with the arguments of a JSON object
  remove            take back what a client may do
  log               show what clients did
  remote            say or set whether clients from outside the desktop
                    are let in
  stop              stop every client, or let them go on with off
  box               run a program, or a shell, that has these folders alone
  data NUMBER       ask for a run that reaches an app's data (for bundle)
  page              print the page about AI clients as it changes, what one
                    of them did, or do what was pressed on it (for Settings)

      --as-plugin NAME  run for a plug-in of the app that starts it
      --text            print the answer's text, not its value
      --since DAY       only from this day on, as 2026-12-31
      --app ID          only of this app
      --client NAME     only of this client
      --json            print lines of JSON
      --folder FOLDER   a folder that the box may change
      --read FOLDER     a folder that the box may read
      --internet        the box reaches the internet
      --name NAME       what the box is called (else as its first folder)
      --wait            wait for a key after the log
      --help            show this help
      --version         show the version
";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub enum Asked {
    /// `--help`.
    Help,
    /// `--version`.
    Version,
    /// `actions mcp`.
    Mcp { plugin: Option<String> },
    /// `actions call`.
    Call { tool: String, arguments: Map<String, Value>, text: bool },
    /// A request of the person's own.
    Person { request: Request, json: bool, wait: bool },
    /// `actions box`.
    Box(BoxAsked),
    /// `actions data`: for the run that waits under this number.
    Data { run: u64 },
}

/// What `actions box` asks for.
#[derive(Debug, PartialEq)]
pub enum BoxAsked {
    /// A box of these folders, each with whether it may be changed.
    Make {
        folders: Vec<(String, bool)>,
        internet: bool,
        name: Option<String>,
        program: Vec<String>,
    },
    /// The box of this name, as it was made.
    Start(String),
    List {
        json: bool,
    },
    Remove(String),
}

/// The options and operands after a subcommand.
struct Words {
    /// Each option that was given, with its value if it takes one.
    options: Vec<(String, Option<String>)>,
    operands: Vec<String>,
}

impl Words {
    /// Splits `words`. The options in `valued` take a value, those in
    /// `bare` none; any other is refused, and `--` ends them.
    fn of(words: &[String], valued: &[&str], bare: &[&str]) -> Result<Words, String> {
        let mut read = Words { options: Vec::new(), operands: Vec::new() };
        let mut words = words.iter();
        let mut ended = false;
        while let Some(word) = words.next() {
            if !ended && word == "--" {
                ended = true;
                continue;
            }
            let Some(long) = word.strip_prefix('-').filter(|rest| !ended && !rest.is_empty())
            else {
                read.operands.push(word.clone());
                continue;
            };
            let long = long.strip_prefix('-').unwrap_or_default();
            let (name, joined) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (long, None),
            };
            let value = if valued.contains(&name) {
                let value = joined.or_else(|| words.next().cloned());
                Some(value.ok_or_else(|| format!("--{name} takes a value"))?)
            } else if bare.contains(&name) && joined.is_none() {
                None
            } else {
                return Err(format!("unknown option {word}"));
            };
            read.options.push((name.to_owned(), value));
        }
        Ok(read)
    }

    fn has(&self, name: &str) -> bool {
        self.options.iter().any(|(given, _)| given == name)
    }

    /// The last value given for the option `name`.
    fn value(&self, name: &str) -> Option<String> {
        self.options.iter().rev().find(|(given, _)| given == name)?.1.clone()
    }
}

/// What `rest`, the operands of `command`, turn a thing to; none only asks.
fn on_or_off(command: &str, rest: &[String]) -> Result<Option<bool>, String> {
    match Words::of(rest, &[], &[])?.operands.as_slice() {
        [] => Ok(None),
        [word] if word == "on" => Ok(Some(true)),
        [word] if word == "off" => Ok(Some(false)),
        _ => Err(format!("{command} takes on or off")),
    }
}

/// Reads the arguments after the command's name.
pub fn read(arguments: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let words = arguments
        .map(|word| word.into_string().map_err(|word| format!("{word:?} is not text")))
        .collect::<Result<Vec<_>, _>>()?;
    let person = |request, json| Asked::Person { request, json, wait: false };
    let Some((first, rest)) = words.split_first() else {
        return Ok(person(Request::List, false));
    };
    match first.as_str() {
        "--help" => Ok(Asked::Help),
        "--version" => Ok(Asked::Version),
        "--json" if rest.is_empty() => Ok(person(Request::List, true)),
        "mcp" => mcp(rest),
        "call" => call(rest),
        "remove" => {
            let words = Words::of(rest, &[], &[])?;
            let (client, app) = match words.operands.as_slice() {
                [client] => (client.clone(), None),
                [client, app] => (client.clone(), Some(app.clone())),
                _ => return Err("remove takes a client, and at most one app".into()),
            };
            Ok(person(Request::Remove { client, app }, false))
        }
        "log" => log(rest),
        "remote" => Ok(person(Request::Remote { on: on_or_off("remote", rest)? }, false)),
        // Whoever types this in a hurry wants it done, not to be told how it
        // is.
        "stop" => {
            let on = on_or_off("stop", rest)?.unwrap_or(true);
            Ok(person(Request::Stop { on: Some(on) }, false))
        }
        "box" => read_box(rest).map(Asked::Box),
        "page" => page(rest),
        "data" => match rest {
            [run] => match actions::number(run) {
                Some(run) => Ok(Asked::Data { run }),
                None => Err(format!("{run} is no number of a run")),
            },
            _ => Err("data takes the number of a run".into()),
        },
        other => Err(format!("unknown command {other}")),
    }
}

/// Reads what follows `page`: nothing, the client whose log it is, or what was
/// pressed there as JSON.
fn page(rest: &[String]) -> Result<Asked, String> {
    let request = match rest {
        [] => Request::Page,
        [act] => match serde_json::from_str(act) {
            Ok(act) => Request::Act { act },
            Err(why) => return Err(format!("this is nothing that is done on the page: {why}")),
        },
        [log, client] if log == "log" => Request::Did { client: client.clone() },
        _ => return Err("page takes a client's log, or one thing to do".into()),
    };
    Ok(Asked::Person { request, json: true, wait: false })
}

fn mcp(rest: &[String]) -> Result<Asked, String> {
    let words = Words::of(rest, &["as-plugin"], &[])?;
    if !words.operands.is_empty() {
        return Err("mcp takes no operand".into());
    }
    let plugin = words.value("as-plugin");
    if plugin.as_deref().is_some_and(|name| !plugin_name_ok(name)) {
        return Err(format!(
            "a plug-in's name is 1 to {PLUGIN_NAME_MOST} bytes with no control character"
        ));
    }
    Ok(Asked::Mcp { plugin })
}

/// Reads what follows `box`. The first word that is no option begins the
/// program, whose own options are not looked at.
fn read_box(rest: &[String]) -> Result<BoxAsked, String> {
    match rest {
        [word] if word == "list" => return Ok(BoxAsked::List { json: false }),
        [word, json] if word == "list" && json == "--json" => {
            return Ok(BoxAsked::List { json: true });
        }
        [word, name] if word == "remove" => return Ok(BoxAsked::Remove(name.clone())),
        [word, ..] if word == "list" => return Err("box list takes at most --json".into()),
        [word, ..] if word == "remove" => return Err("box remove takes the name of a box".into()),
        [name] if !name.starts_with('-') => return Ok(BoxAsked::Start(name.clone())),
        [name, ..] if !name.starts_with('-') => {
            return Err(format!(
                "box {name} takes nothing more: it starts what the box was made for. For another \
                 program give the box's folders with --folder"
            ));
        }
        _ => {}
    }
    let (mut folders, mut internet, mut name) = (Vec::new(), false, None);
    let mut words = rest.iter();
    let mut program = Vec::new();
    while let Some(word) = words.next() {
        let (option, joined) = match word.split_once('=') {
            Some((option, value)) => (option, Some(value.to_owned())),
            None => (word.as_str(), None),
        };
        let mut value = || {
            let value = joined.clone().or_else(|| words.next().cloned());
            value.ok_or_else(|| format!("{option} takes a value"))
        };
        match option {
            "--folder" => folders.push((value()?, true)),
            "--read" => folders.push((value()?, false)),
            "--name" => name = Some(value()?),
            "--internet" if joined.is_none() => internet = true,
            "--" => {
                program.extend(words.by_ref().cloned());
            }
            _ if word.starts_with('-') => return Err(format!("unknown option {word}")),
            _ => {
                program.push(word.clone());
                program.extend(words.by_ref().cloned());
            }
        }
    }
    if folders.is_empty() {
        return Err("a box needs a folder: actions box --folder FOLDER".into());
    }
    Ok(BoxAsked::Make { folders, internet, name, program })
}

fn call(rest: &[String]) -> Result<Asked, String> {
    let words = Words::of(rest, &[], &["text"])?;
    let (tool, json) = match words.operands.as_slice() {
        [tool] => (tool, "{}"),
        [tool, json] => (tool, json.as_str()),
        _ => return Err("call takes a tool, and at most one JSON object".into()),
    };
    let arguments = serde_json::from_str(json)
        .map_err(|err| format!("the arguments are not a JSON object: {err}"))?;
    Ok(Asked::Call { tool: tool.clone(), arguments, text: words.has("text") })
}

fn log(rest: &[String]) -> Result<Asked, String> {
    let words = Words::of(rest, &["since", "app", "client"], &["json", "wait"])?;
    if !words.operands.is_empty() {
        return Err("log takes no operand".into());
    }
    let since = words.value("since").map(|day| start_of(&day)).transpose()?;
    let request = Request::Log { since, app: words.value("app"), client: words.value("client") };
    Ok(Asked::Person { request, json: words.has("json"), wait: words.has("wait") })
}

/// The year, month and day of `day`, written as 2026-12-31.
fn date(day: &str) -> Option<(i64, u32, u32)> {
    let digits = |text: &str, count: usize| {
        (text.len() == count && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse::<u32>().ok())
            .flatten()
    };
    let mut parts = day.split('-');
    let year = digits(parts.next()?, 4)?;
    let month = digits(parts.next()?, 2)?;
    let day = digits(parts.next()?, 2)?;
    parts.next().is_none().then_some((i64::from(year), month, day))
}

/// When the day `day` begins in the system's time zone, in seconds since
/// 1970.
fn start_of(day: &str) -> Result<u64, String> {
    let wrong = || format!("{day} is no day: write it as 2026-12-31");
    let (year, month, day) = date(day).ok_or_else(wrong)?;
    let civil = sysapi::time::Civil {
        year,
        month,
        day,
        hour: 0,
        minute: 0,
        second: 0,
        weekday: 0,
        yearday: 0,
    };
    let (seconds, found) = sysapi::time::from_local(&civil).map_err(|_| wrong())?;
    // A day past its month's end is moved into the next one.
    if (found.year, found.month, found.day) != (year, month, day) {
        return Err(wrong());
    }
    u64::try_from(seconds).map_err(|_| wrong())
}

#[cfg(test)]
mod tests {
    use actions::page::Act;
    use serde_json::json;

    use super::*;

    fn of(words: &[&str]) -> Result<Asked, String> {
        read(words.iter().map(OsString::from))
    }

    fn person(request: Request) -> Result<Asked, String> {
        Ok(Asked::Person { request, json: false, wait: false })
    }

    #[test]
    fn only_a_first_argument_of_mcp_serves_mcp() {
        assert_eq!(of(&["mcp"]), Ok(Asked::Mcp { plugin: None }));
        let plugin = Ok(Asked::Mcp { plugin: Some("Web search".into()) });
        assert_eq!(of(&["mcp", "--as-plugin", "Web search"]), plugin);
        assert_eq!(of(&["mcp", "--as-plugin=Web search"]), plugin);
        for words in [
            &["--", "mcp"][..],
            &["--json", "mcp"],
            &["--as-plugin", "a", "mcp"],
            &["call", "--", "mcp", "{}", "x"],
            &["MCP"],
        ] {
            assert!(!matches!(of(words), Ok(Asked::Mcp { .. })), "{words:?}");
        }
    }

    #[test]
    fn a_plugin_s_name_has_a_length_and_no_control_character() {
        let long = "a".repeat(PLUGIN_NAME_MOST + 1);
        for name in ["", "a\nb", long.as_str()] {
            assert!(of(&["mcp", "--as-plugin", name]).is_err(), "{name:?}");
        }
        assert!(of(&["mcp", "--as-plugin"]).is_err());
        assert!(of(&["mcp", "extra"]).is_err());
    }

    #[test]
    fn a_call_takes_a_tool_and_a_json_object() {
        let call = |arguments: Value, text| {
            let Value::Object(arguments) = arguments else { unreachable!() };
            Ok(Asked::Call { tool: "notes_note_new".into(), arguments, text })
        };
        assert_eq!(of(&["call", "notes_note_new"]), call(json!({}), false));
        assert_eq!(
            of(&["call", "--text", "notes_note_new", r#"{"a":1}"#]),
            call(json!({ "a": 1 }), true)
        );
        for words in [
            &["call"][..],
            &["call", "a", "[1]"],
            &["call", "a", "{"],
            &["call", "a", "{}", "{}"],
            &["call", "--json", "a"],
        ] {
            assert!(of(words).is_err(), "{words:?}");
        }
    }

    #[test]
    fn the_person_s_requests_are_read() {
        assert_eq!(of(&[]), person(Request::List));
        let listed = Asked::Person { request: Request::List, json: true, wait: false };
        assert_eq!(of(&["--json"]), Ok(listed));
        let remove = |app: Option<&str>| {
            person(Request::Remove { client: "A client".into(), app: app.map(str::to_owned) })
        };
        assert_eq!(of(&["remove", "A client"]), remove(None));
        assert_eq!(of(&["remove", "A client", "Notes"]), remove(Some("Notes")));
        assert_eq!(of(&["remote"]), person(Request::Remote { on: None }));
        assert_eq!(of(&["remote", "on"]), person(Request::Remote { on: Some(true) }));
        assert_eq!(of(&["remote", "off"]), person(Request::Remote { on: Some(false) }));
        assert_eq!(of(&["stop"]), person(Request::Stop { on: Some(true) }));
        assert_eq!(of(&["stop", "on"]), person(Request::Stop { on: Some(true) }));
        assert_eq!(of(&["stop", "off"]), person(Request::Stop { on: Some(false) }));
        let log = Request::Log { since: None, app: Some("a".into()), client: Some("b".into()) };
        assert_eq!(
            of(&["log", "--app=a", "--client", "b", "--json"]),
            Ok(Asked::Person { request: log, json: true, wait: false })
        );
        let whole = Request::Log { since: None, app: None, client: None };
        assert_eq!(
            of(&["log", "--wait"]),
            Ok(Asked::Person { request: whole, json: false, wait: true })
        );
    }

    #[test]
    fn a_box_is_made_of_folders_and_a_program() {
        let make = |folders: &[(&str, bool)], internet, name: Option<&str>, program: &[&str]| {
            Ok(Asked::Box(BoxAsked::Make {
                folders: folders.iter().map(|(path, write)| ((*path).into(), *write)).collect(),
                internet,
                name: name.map(str::to_owned),
                program: program.iter().map(|word| (*word).into()).collect(),
            }))
        };
        assert_eq!(of(&["box", "--folder", "Code"]), make(&[("Code", true)], false, None, &[]));
        assert_eq!(
            of(&[
                "box",
                "--folder=a",
                "--read",
                "b",
                "--internet",
                "--name",
                "n",
                "git",
                "-C",
                "x"
            ]),
            make(&[("a", true), ("b", false)], true, Some("n"), &["git", "-C", "x"])
        );
        assert_eq!(
            of(&["box", "--folder", "a", "--", "--odd", "--folder"]),
            make(&[("a", true)], false, None, &["--odd", "--folder"])
        );
        for words in [
            &["box"][..],
            &["box", "--internet"],
            &["box", "--folder"],
            &["box", "--internet=yes", "--folder", "a"],
            &["box", "--home", "--folder", "a"],
        ] {
            assert!(of(words).is_err(), "{words:?}");
        }
    }

    #[test]
    fn a_box_is_started_listed_and_removed_by_its_name() {
        let asked = |asked| Ok(Asked::Box(asked));
        assert_eq!(of(&["box", "Code"]), asked(BoxAsked::Start("Code".into())));
        assert_eq!(of(&["box", "list"]), asked(BoxAsked::List { json: false }));
        assert_eq!(of(&["box", "list", "--json"]), asked(BoxAsked::List { json: true }));
        assert_eq!(of(&["box", "remove", "Code"]), asked(BoxAsked::Remove("Code".into())));
        for words in [&["box", "Code", "git"][..], &["box", "remove"], &["box", "list", "x"]] {
            assert!(of(words).is_err(), "{words:?}");
        }
    }

    #[test]
    fn the_page_is_followed_or_has_one_thing_done() {
        let asks = |request| Ok(Asked::Person { request, json: true, wait: false });
        assert_eq!(of(&["page"]), asks(Request::Page));
        assert_eq!(of(&["page", "log", "0f"]), asks(Request::Did { client: "0f".into() }));
        let act = Act::TakeBack { client: "0f".into(), app: Some("org.example.notes".into()) };
        let words = r#"{"does":"take-back","client":"0f","app":"org.example.notes"}"#;
        assert_eq!(of(&["page", words]), asks(Request::Act { act }));
        for words in
            [&["page", "stop"][..], &["page", "{}"], &["page", words, words], &["page", "log"]]
        {
            assert!(of(words).is_err(), "{words:?}");
        }
    }

    #[test]
    fn a_run_is_asked_for_by_its_number() {
        assert_eq!(of(&["data", "7"]), Ok(Asked::Data { run: 7 }));
    }

    #[test]
    fn a_command_line_that_asks_for_nothing_known_is_refused() {
        for words in [
            &["list"][..],
            &["remove"],
            &["remove", "a", "b", "c"],
            &["remove", "--all"],
            &["remote", "maybe"],
            &["stop", "now"],
            &["log", "today"],
            &["log", "--since"],
            &["log", "--json=yes"],
            &["--wait"],
            &["-x"],
            &["data"],
            &["data", "+7"],
            &["data", "7", "8"],
        ] {
            assert!(of(words).is_err(), "{words:?}");
        }
    }

    #[test]
    fn a_day_is_one_the_calendar_has() {
        assert_eq!(date("2026-12-31"), Some((2026, 12, 31)));
        for day in ["2026-1-1", "26-01-01", "2026-01-01-01", "today", "2026-+1-01"] {
            assert_eq!(date(day), None, "{day}");
        }
        assert!(start_of("2026-02-30").is_err());
        let (first, second) = (start_of("2026-03-01").unwrap(), start_of("2026-03-02").unwrap());
        assert_eq!(second - first, 86400);
    }
}
