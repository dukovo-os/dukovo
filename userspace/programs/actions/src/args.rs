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
       actions data NUMBER

With no command, list what AI clients may do, and what was refused for
good.

  mcp               serve MCP on standard input and output
  call TOOL [JSON]  call one tool with the arguments of a JSON object
  remove            take back what a client may do
  log               show what clients did
  remote            say or set whether clients from outside the desktop
                    are let in
  stop              stop every client, or let them go on with off
  data NUMBER       ask for a run that reaches an app's data (for bundle)

      --as-plugin NAME  run for a plug-in of the app that starts it
      --text            print the answer's text, not its value
      --since DAY       only from this day on, as 2026-12-31
      --app ID          only of this app
      --client NAME     only of this client
      --json            print lines of JSON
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
    /// `actions data`: for the run that waits under this number.
    Data { run: u64 },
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
