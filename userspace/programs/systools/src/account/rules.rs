// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! user(8)'s commands for managed accounts (ADRs 1110 to 1113): `user
//! rules`, which shows or changes an account's rules, `user ask time`,
//! with which a managed person asks for more time, and `user asks` and
//! `user answer`, with which their managers see and answer what they ask.
//!
//! authd checks who may do what. A manager who is not root types their
//! own password to read or change rules and to see or answer asks, unless
//! their terminal pane typed it in the last 15 minutes, as for elevate.
//! Anyone else, a managed person too, is refused the rules and the asks,
//! and `user ask time` says the same on every account.

use accounts::managed::{
    AiActions, Allows, Installs, MORE_MAX, Places, Preset, RulesChange, Window,
};
use accounts::request::{self, Answer, NEEDS_PASSWORD, Request, WRONG_PASSWORD};

use super::{Input, ask, done, own_name};
use crate::args::{Arg, Args};
use crate::authd::managing::{AskShown, AsksShown, RulesShown};
use crate::util::{self, Fail, fail, usage};

/// How many times a wrong password is typed before the command stops,
/// as for elevate.
const TRIES: u32 = 3;

/// Asks authd the request `make` builds, with the password of the one
/// who runs this when authd says it needs it: the console's prompt asks
/// for it where there is one, the terminal otherwise.
fn with_password(make: impl Fn(Option<Vec<u8>>, bool) -> Request) -> Result<Answer, Fail> {
    let mut console = true;
    let mut typed: Option<Vec<u8>> = None;
    let mut wrong = 0;
    loop {
        let password = typed.take();
        let asks = console && password.is_none();
        let mut request = make(password, asks);
        let answer = ask(&request);
        request.wipe();
        match answer? {
            Answer::Done(text) if text == NEEDS_PASSWORD => {
                console = false;
                typed = Some(own_password()?);
            }
            Answer::Refused(why) if why == WRONG_PASSWORD => {
                wrong += 1;
                if wrong >= TRIES {
                    return Err(fail(format!("{TRIES} wrong passwords; nothing changed")));
                }
                eprintln!("Sorry, try again.");
                if !console {
                    typed = Some(own_password()?);
                }
            }
            answer => return Ok(answer),
        }
    }
}

/// The password of the one who runs this, typed at the terminal, or a
/// line of the standard input.
fn own_password() -> Result<Vec<u8>, Fail> {
    let name = own_name()?;
    Input::new().password(&format!("Password for {name}: "))
}

/// `user rules`: an account's rules, or a change to them.
pub(super) fn rules(args: &mut Args) -> Result<i32, Fail> {
    let (mut json, mut name, mut change, mut preset) = (false, None, RulesChange::default(), None);
    let mut hours: Vec<Window> = Vec::new();
    let mut no_hours = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "json" => json = true,
            Arg::Long(l) if l == "preset" => {
                let word = args.text()?;
                let parsed = Preset::parse(&word).ok_or_else(|| {
                    usage(format!("--preset is strict, balanced or light, not `{word}`"))
                })?;
                preset = Some(parsed);
            }
            Arg::Long(l) if l == "installs" => {
                let word = args.text()?;
                let parsed = Installs::parse(&word).ok_or_else(|| {
                    usage(format!("--installs is allowed, ask or never, not `{word}`"))
                })?;
                change.installs = Some(parsed);
            }
            Arg::Long(l) if l == "ai-actions" => {
                change.ai_actions = Some(ai_actions(&args.text()?)?);
            }
            Arg::Long(l) if l == "connecting" => {
                change.connecting = Some(allows("connecting", &args.text()?)?);
            }
            Arg::Long(l) if l == "sharing" => {
                change.sharing = Some(allows("sharing", &args.text()?)?);
            }
            Arg::Long(l) if l == "places" => {
                change.places = Some(Places::parse(&args.text()?).map_err(usage)?);
            }
            Arg::Long(l) if l == "hours" => {
                hours.push(Window::parse(&args.text()?).map_err(usage)?);
            }
            Arg::Long(l) if l == "no-hours" => no_hours = true,
            Arg::Long(l) if l == "more" => change.more = Some(minutes(&args.text()?, 0)?),
            Arg::Operand(operand) if name.is_none() => {
                name = Some(
                    operand.into_string().map_err(|_| fail("no account has that name".into()))?,
                );
            }
            // After the name, as `user rules sam ai-actions ask`.
            Arg::Operand(operand) if operand == "ai-actions" => {
                change.ai_actions = Some(ai_actions(&args.text()?)?);
            }
            Arg::Operand(operand) if operand == "connecting" => {
                change.connecting = Some(allows("connecting", &args.text()?)?);
            }
            Arg::Operand(operand) if operand == "sharing" => {
                change.sharing = Some(allows("sharing", &args.text()?)?);
            }
            other => return Err(args.unknown(&other)),
        }
    }
    if no_hours && !hours.is_empty() {
        return Err(usage("--hours and --no-hours do not go together".into()));
    }
    if no_hours || !hours.is_empty() {
        change.hours = Some(hours);
    }
    if let Some(preset) = preset {
        change = preset_change(preset, change);
    }
    if change.is_empty() {
        let name = match name {
            Some(name) => name,
            None => own_name()?,
        };
        return show_rules(&name, json);
    }
    let name =
        name.ok_or_else(|| usage("user rules needs the account whose rules change".into()))?;
    let answer = with_password(|password, ask| Request::Rules {
        name: name.clone(),
        change: Some(change.clone()),
        password,
        ask,
    })?;
    done(answer, |said| println!("The rules of {name} are changed: {said}."))
}

/// The `ai-actions` rule named `word`.
fn ai_actions(word: &str) -> Result<AiActions, Fail> {
    AiActions::parse(word)
        .ok_or_else(|| usage(format!("ai-actions is allowed, ask or never, not `{word}`")))
}

/// The value `word` of the rule named `rule`.
fn allows(rule: &str, word: &str) -> Result<Allows, Fail> {
    Allows::parse(word).ok_or_else(|| usage(format!("{rule} is allowed or never, not `{word}`")))
}

/// `change` with what `preset` sets for what it does not set itself.
fn preset_change(preset: Preset, change: RulesChange) -> RulesChange {
    let base = preset.rules();
    RulesChange {
        installs: change.installs.or(base.installs),
        places: change.places.or(base.places),
        hours: change.hours.or(base.hours),
        more: change.more,
        ai_actions: change.ai_actions.or(base.ai_actions),
        connecting: change.connecting.or(base.connecting),
        sharing: change.sharing.or(base.sharing),
    }
}

/// Minutes from `text`: `least` to [`MORE_MAX`].
fn minutes(text: &str, least: u32) -> Result<u32, Fail> {
    text.parse::<u32>().ok().filter(|minutes| (least..=MORE_MAX).contains(minutes)).ok_or_else(
        || usage(format!("minutes are a number from {least} to {MORE_MAX}, not `{text}`")),
    )
}

/// Prints the rules of `name`, as JSON with `json`.
fn show_rules(name: &str, json: bool) -> Result<i32, Fail> {
    let answer = with_password(|password, ask| Request::Rules {
        name: name.into(),
        change: None,
        password,
        ask,
    })?;
    done(answer, |text| {
        if json {
            println!("{text}");
            return;
        }
        match serde_json::from_str::<RulesShown>(text) {
            Ok(rules) => print!("{}", rules_text(&rules, util::now_ns() as i64 / 1_000_000_000)),
            Err(err) => eprintln!("user: authd's answer could not be read: {err}"),
        }
    })
}

/// A moment in Unix milliseconds, in words: `20:00 today`, `07:00
/// tomorrow` or `07:00 on Monday`.
fn when(ms: i64, now: i64) -> String {
    let at = ms / 1000;
    let day = |seconds: i64| util::local_time(seconds, "%Y-%m-%d");
    let time = util::local_time(at, "%H:%M");
    if day(at) == day(now) {
        format!("{time} today")
    } else if day(at) == day(now + 24 * 60 * 60) {
        format!("{time} tomorrow")
    } else {
        format!("{time} on {}", util::local_time(at, "%A"))
    }
}

/// The rules, as `user rules` prints them at `now`, in seconds since 1970.
fn rules_text(rules: &RulesShown, now: i64) -> String {
    let places = rules
        .places
        .iter()
        .map(|place| match place.as_str() {
            "screen" => "at this machine",
            "ssh" => "over SSH",
            "shares" => "to the shared folders",
            other => other,
        })
        .collect::<Vec<_>>();
    let hours =
        if rules.hours.is_empty() { "any time".to_string() } else { rules.hours.join("; ") };
    let mut text = format!(
        "{} is managed by {}, with the {} rules.\nInstalls:   {}\nAI actions: {}\nConnecting: {}\nSharing:    {}\nSigns in:   {}\nHours:      {hours}\n",
        rules.account,
        rules.managers.join(", "),
        rules.preset,
        rules.installs,
        rules.ai_actions,
        rules.connecting,
        rules.sharing,
        if places.is_empty() { "nowhere".into() } else { places.join(", ") },
    );
    if let Some(until) = rules.more_until_ms {
        text.push_str(&format!("More time:  until {}\n", when(until, now)));
    }
    let state = match (rules.allowed_until_ms, rules.next_start_ms) {
        (Some(until), _) => format!("may stay until {}", when(until, now)),
        (None, Some(start)) => format!("may sign in from {}", when(start, now)),
        (None, None) if rules.hours.is_empty() => "may sign in at any time".into(),
        (None, None) => "may not sign in until a manager gives more time".into(),
    };
    text.push_str(&format!("Now:        {state}"));
    if rules.frozen {
        text.push_str(", programs paused");
    }
    text.push('\n');
    if !rules.approved.is_empty() {
        text.push_str(&format!("Approved:   {}\n", rules.approved.join(", ")));
    }
    text
}

/// `user ask time MINUTES`: asks one's managers for more time.
pub(super) fn ask_for(args: &mut Args) -> Result<i32, Fail> {
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) if operands.len() < 2 => {
                operands.push(operand.to_string_lossy().into_owned());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let [what, count] = operands.as_slice() else {
        return Err(usage("user ask time MINUTES asks your managers for more time".into()));
    };
    if what != "time" {
        return Err(usage(format!("user ask asks for time, not `{what}`")));
    }
    let minutes = minutes(count, 1)?;
    let answer = ask(&Request::AskTime { minutes })?;
    done(answer, |said| {
        if said == request::SENT {
            println!("Sent.");
        } else {
            println!("{said}");
        }
    })
}

/// `user asks`: the asks one may see.
pub(super) fn asks(args: &mut Args) -> Result<i32, Fail> {
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let answer = with_password(|password, ask| Request::Asks { password, ask })?;
    done(answer, |text| {
        if json {
            println!("{text}");
            return;
        }
        match serde_json::from_str::<AsksShown>(text) {
            Ok(shown) if shown.asks.is_empty() => println!("No asks."),
            Ok(shown) => {
                let now = util::now_ns() as i64 / 1_000_000_000;
                for asked in &shown.asks {
                    println!("{}", ask_line(asked, now));
                }
            }
            Err(err) => eprintln!("user: authd's answer could not be read: {err}"),
        }
    })
}

/// An ask, as `user asks` prints it at `now`.
fn ask_line(asked: &AskShown, now: i64) -> String {
    let what = match (&asked.install, asked.minutes) {
        _ if asked.client.is_some() => {
            format!("actions by {}", asked.client.as_deref().unwrap_or_default())
        }
        (Some(install), _) => {
            let update = if install.update { "an update to " } else { "" };
            let more = if install.asks_for.is_empty() {
                String::new()
            } else {
                format!(", which asks for {}", install.asks_for.join(", "))
            };
            format!("{update}{} {} by {}{more}", install.name, install.version, install.publisher)
        }
        (None, Some(minutes)) => format!("{minutes} more minutes"),
        (None, None) => asked.kind.clone(),
    };
    let state = match (asked.state.as_str(), &asked.by) {
        ("waiting", _) => "waiting".to_string(),
        (state, Some(by)) => format!("{state} from {by}"),
        (state, None) => state.to_string(),
    };
    format!("{:>4}  {}  {}: {what}  ({state})", asked.id, when(asked.asked_ms, now), asked.account)
}

/// `user answer ID yes|no`: answers an ask.
pub(super) fn answer(args: &mut Args) -> Result<i32, Fail> {
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) if operands.len() < 2 => {
                operands.push(operand.to_string_lossy().into_owned());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let [id, word] = operands.as_slice() else {
        return Err(usage("user answer ID yes|no answers an ask: user asks lists them".into()));
    };
    let id: u64 = id.parse().map_err(|_| usage(format!("an ask's number, not `{id}`")))?;
    let yes = match word.as_str() {
        "yes" => true,
        "no" => false,
        other => return Err(usage(format!("an answer is yes or no, not `{other}`"))),
    };
    let answer = with_password(|password, ask| Request::AnswerAsk { id, yes, password, ask })?;
    done(answer, |said| println!("{}.", super::capitalized(said)))
}

/// Gives `name` the `preset` rules.
pub(super) fn apply_preset(name: &str, preset: Preset) -> Result<(), Fail> {
    let change = preset_change(preset, RulesChange::default());
    let mut request =
        Request::Rules { name: name.into(), change: Some(change), password: None, ask: false };
    let answer = ask(&request);
    request.wipe();
    match answer? {
        Answer::Done(_) => Ok(()),
        Answer::Refused(why) => Err(fail(why)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown() -> RulesShown {
        RulesShown {
            format: 1,
            account: "bob".into(),
            managers: vec!["alice".into()],
            preset: "balanced".into(),
            installs: "ask".into(),
            ai_actions: "ask".into(),
            connecting: "allowed".into(),
            sharing: "never".into(),
            places: vec!["screen".into()],
            hours: vec!["mon-fri 07:00-20:00".into()],
            more_until_ms: None,
            allowed_until_ms: None,
            next_start_ms: None,
            frozen: false,
            approved: Vec::new(),
        }
    }

    #[test]
    fn rules_read_as_a_person_says_them() {
        let text = rules_text(&shown(), 0);
        assert!(text.starts_with("bob is managed by alice, with the balanced rules.\n"), "{text}");
        assert!(text.contains("AI actions: ask\n"), "{text}");
        assert!(text.contains("Connecting: allowed\nSharing:    never\n"), "{text}");
        assert!(text.contains("Signs in:   at this machine\n"), "{text}");
        assert!(text.contains("Hours:      mon-fri 07:00-20:00\n"), "{text}");
        assert!(text.contains("may not sign in until a manager gives more time"), "{text}");
    }

    #[test]
    fn a_preset_fills_what_is_not_named() {
        let named = RulesChange { installs: Some(Installs::Never), ..RulesChange::default() };
        let change = preset_change(Preset::Light, named);
        assert_eq!(change.installs, Some(Installs::Never));
        assert_eq!(change.places, Preset::Light.rules().places);
        assert_eq!(change.hours, Preset::Light.rules().hours);
        assert_eq!(change.ai_actions, Some(AiActions::Allowed));
        assert_eq!(
            (change.connecting, change.sharing),
            (Some(Allows::Allowed), Some(Allows::Allowed))
        );
    }

    #[test]
    fn minutes_are_counted_within_their_bounds() {
        assert_eq!(minutes("30", 1).ok(), Some(30));
        assert!(minutes("0", 1).is_err());
        assert_eq!(minutes("0", 0).ok(), Some(0));
        assert!(minutes(&(MORE_MAX + 1).to_string(), 1).is_err());
        assert!(minutes("half", 1).is_err());
    }
}
