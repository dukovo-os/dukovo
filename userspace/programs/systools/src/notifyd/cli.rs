// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! notify-send(1) and notifications(1).

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read as _, Write};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;

use jiff::Timestamp;
use jiff::civil::DateTime;
use notifications::{
    Action, Change, Group, Heard, History, Kind, List, Minute, Notification, PICTURE_MAX, Picture,
    Progress, Repeat, Request, SECONDS_MAX, SOCKET, Schedule, Send, Settings, Show, Switch, Told,
    Urgency, When, Why,
};

use super::ANSWER_TIME;
use crate::args::{Arg, Args};
use crate::timerd::next::load_zone;
use crate::util::{self, Fail, fail, usage};

/// The words of a reply field that `--reply` gives none.
const REPLY_WORDS: &str = "Reply";

/// The days of the week, as `notifications set schedule` names them.
const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// What `notify-send` was asked for.
#[derive(Debug, Default)]
struct Asked {
    send: Send,
    /// Take back the one with this key, in place of sending one.
    withdraw: Option<String>,
    print_id: bool,
    /// Wait until the person is done with it.
    wait: bool,
    image: Option<String>,
    at: Option<String>,
    repeat: Option<String>,
}

/// notify-send(1).
pub fn notify_send(args: &mut Args) -> Result<i32, Fail> {
    let mut asked = read_arguments(args)?;
    if let Some(key) = asked.withdraw {
        super::ask(&Request::Withdraw { key })?;
        return Ok(0);
    }
    let mut picture = Vec::new();
    if let Some(path) = &asked.image {
        (asked.send.picture, picture) = read_image(path)?;
    }
    if let Some(at) = &asked.at {
        let zone = load_zone(None).map_err(fail)?;
        let first = first_time(at, Timestamp::now().to_zoned(zone).datetime())?;
        asked.send.at = Some(When::Local(first.strftime("%Y-%m-%dT%H:%M").to_string()));
        asked.send.repeat = asked.repeat.map(|how| repeat(&how, first)).transpose()?;
    } else if asked.repeat.is_some() {
        return Err(usage("--repeat needs --at".into()));
    }
    let mut out = io::stdout().lock();
    let mut client = super::connect()?;
    let failed = |e| util::failed(&SOCKET, e);
    if asked.wait {
        // Before it is sent, so that no answer comes too early.
        client.ask(&Request::Answers, &[]).map_err(failed)?;
    }
    client.ask(&Request::Send(Box::new(asked.send)), &picture).map_err(failed)?;
    let mut sent = None;
    loop {
        // Its number comes at once, and the answer when the person likes.
        let wait = sent.is_none().then_some(ANSWER_TIME);
        let Some(Heard { told, .. }) = client.read(wait).map_err(failed)? else {
            return Err(fail("notifyd does not answer".into()));
        };
        match told {
            Told::Error(why) => return Err(fail(why)),
            Told::Id(id) => {
                sent = Some(id);
                if asked.print_id {
                    writeln!(out, "{id}")?;
                    out.flush()?;
                }
                if !asked.wait {
                    return Ok(0);
                }
            }
            Told::Answer(answer) if Some(answer.id) == sent => {
                if let Some(said) = answer.reply.or(answer.action) {
                    writeln!(out, "{said}")?;
                }
                return Ok(0);
            }
            Told::Closed { id, .. } if Some(id) == sent => return Ok(0),
            _ => {}
        }
    }
}

/// Reads the arguments of `notify-send`.
fn read_arguments(args: &mut Args) -> Result<Asked, Fail> {
    let mut asked = Asked::default();
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        let name = match &arg {
            Arg::Operand(operand) => {
                operands.push(operand.to_string_lossy().into_owned());
                continue;
            }
            Arg::Short(letter) => long_name(*letter).ok_or_else(|| args.unknown(&arg))?,
            Arg::Long(name) => name,
        };
        let send = &mut asked.send;
        match name {
            "urgency" => send.urgency = Some(urgency(&args.text()?)?),
            "expire-time" => send.seconds = Some(expire_time(&args.text()?)?),
            "app-name" => send.app = Some(args.text()?),
            "print-id" => asked.print_id = true,
            "replace-id" => send.replaces = Some(args.number()?),
            "key" => send.key = Some(args.text()?),
            "thread" => send.thread = Some(args.text()?),
            "kind" => {
                let kind = args.text()?;
                notifications::check_kind(&kind).map_err(usage)?;
                send.kind = Some(kind);
            }
            "action" => {
                let text = args.text()?;
                send.actions.push(action(&text, send.actions.len()));
                asked.wait = true;
            }
            "reply" => {
                let words = args.optional_value().map(|words| words.to_string_lossy().into_owned());
                send.reply = Some(words.unwrap_or_else(|| REPLY_WORDS.into()));
                asked.wait = true;
            }
            "wait" => asked.wait = true,
            "progress" => send.progress = Some(progress(&args.text()?)?),
            "image" => asked.image = Some(args.text()?),
            "at" => asked.at = Some(args.text()?),
            "repeat" => asked.repeat = Some(args.text()?),
            "withdraw" => asked.withdraw = Some(args.text()?),
            // An icon, a category and hints: notifyd has none.
            "icon" | "category" | "hint" => {
                args.value()?;
            }
            "transient" => {}
            _ => return Err(args.unknown(&arg)),
        }
    }
    let mut operands = operands.into_iter();
    if asked.withdraw.is_some() {
        let more = operands.next().is_some() || asked.send != Send::default();
        return if more { Err(usage("--withdraw goes alone".into())) } else { Ok(asked) };
    }
    asked.send.title = operands.next().ok_or_else(|| usage("no title given".into()))?;
    asked.send.body = operands.next().unwrap_or_default();
    if operands.next().is_some() {
        return Err(usage("too many operands: a title and a body at most".into()));
    }
    Ok(asked)
}

/// The long name of the option `letter` of `notify-send`'s.
fn long_name(letter: char) -> Option<&'static str> {
    Some(match letter {
        'u' => "urgency",
        't' => "expire-time",
        'a' => "app-name",
        'p' => "print-id",
        'r' => "replace-id",
        'k' => "key",
        'A' => "action",
        'w' => "wait",
        'I' => "image",
        'i' => "icon",
        'c' => "category",
        'h' => "hint",
        'e' => "transient",
        _ => return None,
    })
}

fn urgency(text: &str) -> Result<Urgency, Fail> {
    Urgency::parse(text)
        .ok_or_else(|| usage(format!("'{text}' is not an urgency: low, normal or critical")))
}

/// The seconds of `--expire-time`'s milliseconds, rounded up; 0 for until
/// it is answered, as libnotify's 0 is for never.
fn expire_time(text: &str) -> Result<u32, Fail> {
    let ms: u64 =
        text.parse().map_err(|_| usage(format!("'{text}' is not a time in milliseconds")))?;
    Ok(u32::try_from(ms.div_ceil(1000)).unwrap_or(u32::MAX).min(SECONDS_MAX))
}

/// The button of `--action`'s `[NAME=]TEXT`, which without a name goes by
/// how many came `before` it, as libnotify's.
fn action(text: &str, before: usize) -> Action {
    let (id, label) = match text.split_once('=') {
        Some((name, label)) if !name.is_empty() => (name.to_owned(), label),
        _ => (before.to_string(), text),
    };
    Action { id, label: label.into(), does: None }
}

fn progress(text: &str) -> Result<Progress, Fail> {
    if text == "unknown" {
        return Ok(Progress::Unknown);
    }
    let percent = text.parse().ok().filter(|percent| *percent <= 100);
    percent
        .map(Progress::Percent)
        .ok_or_else(|| usage(format!("'{text}' is no progress: 0 to 100, or unknown")))
}

/// The picture at `path`: what its line says of it, and its bytes.
fn read_image(path: &str) -> Result<(Option<Picture>, Vec<u8>), Fail> {
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(|e| util::failed(&path, e))?;
    // One byte more than a picture may have tells that it is too large.
    let read = file.take(u64::from(PICTURE_MAX) + 1).read_to_end(&mut bytes);
    read.map_err(|e| util::failed(&path, e))?;
    let kind =
        Kind::of(&bytes).ok_or_else(|| fail(format!("{path}: neither a PNG nor a JPEG file")))?;
    let size = u32::try_from(bytes.len()).ok().filter(|size| *size <= PICTURE_MAX);
    let size = size
        .ok_or_else(|| fail(format!("{path}: a picture has {} KiB at most", PICTURE_MAX / 1024)))?;
    Ok((Some(Picture { kind, bytes: size }), bytes))
}

/// The time `--at` names, at `now` in the computer's zone: a date and time,
/// or the next time that a clock shows this one.
fn first_time(text: &str, now: DateTime) -> Result<DateTime, Fail> {
    let wrong = || usage(format!("'{text}' is no time, such as \"2026-12-24 08:00\" or 08:00"));
    if let Some((date, time)) = text.trim().split_once([' ', 'T']) {
        let minute = Minute::try_from(time.to_owned()).map_err(|_| wrong())?;
        return format!("{date}T{minute}").parse().map_err(|_| wrong());
    }
    let minute = Minute::try_from(text.trim().to_owned()).map_err(|_| wrong())?;
    let today: DateTime =
        format!("{}T{minute}", now.strftime("%Y-%m-%d")).parse().map_err(|_| wrong())?;
    if today > now {
        return Ok(today);
    }
    let tomorrow = today.date().tomorrow().map_err(|_| wrong())?;
    Ok(tomorrow.to_datetime(today.time()))
}

/// How often `--repeat` says that what is at `first` shows again.
fn repeat(text: &str, first: DateTime) -> Result<Repeat, Fail> {
    match text {
        "daily" => Ok(Repeat::Daily),
        "weekly" => {
            let day = first.date().weekday().to_monday_one_offset();
            Ok(Repeat::Weekly(vec![day.unsigned_abs()]))
        }
        "monthly" => Ok(Repeat::Monthly),
        "yearly" => Ok(Repeat::Yearly),
        _ => Err(usage(format!("'{text}' is not daily, weekly, monthly or yearly"))),
    }
}

/// notifications(1).
pub fn notifications(args: &mut Args) -> Result<i32, Fail> {
    match args.subcommand() {
        Some(command) if command == "settings" => show_settings(args),
        Some(command) if command == "set" => {
            let mut words = Vec::new();
            while let Some(arg) = args.next()? {
                let Arg::Operand(word) = arg else { return Err(args.unknown(&arg)) };
                words.push(word.to_string_lossy().into_owned());
            }
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            super::ask(&Request::Set { change: change(&words)? })?;
            Ok(0)
        }
        Some(other) => {
            Err(usage(format!("'{}' is neither settings nor set", other.to_string_lossy())))
        }
        None => list(args),
    }
}

/// Lists the notifications, or follows them.
fn list(args: &mut Args) -> Result<i32, Fail> {
    let mut list = List::default();
    let mut json = false;
    while let Some(arg) = args.next()? {
        match &arg {
            Arg::Short('f') => list.follow = true,
            Arg::Long(l) if l == "follow" => list.follow = true,
            Arg::Short('n') => list.count = Some(args.number()?),
            Arg::Long(l) if l == "lines" => list.count = Some(args.number()?),
            Arg::Long(l) if l == "json" => json = true,
            _ => return Err(args.unknown(&arg)),
        }
    }
    let failed = |e| util::failed(&SOCKET, e);
    let client = super::connect()?;
    client.ask(&Request::List(list), &[]).map_err(failed)?;
    let stream = UnixStream::from(client.as_fd().try_clone_to_owned().map_err(failed)?);
    stream.set_nonblocking(false).map_err(failed)?;
    let mut out = io::stdout().lock();
    for line in BufReader::new(stream).lines() {
        let line = line.map_err(failed)?;
        if let Ok(Told::Error(why)) = serde_json::from_str(&line) {
            return Err(fail(why));
        }
        let written = if json {
            writeln!(out, "{line}")
        } else {
            match serde_json::from_str::<Notification>(&line) {
                Ok(notification) => out.write_all(show(&notification).as_bytes()),
                Err(_) => Ok(()),
            }
        };
        // Each as it comes, for a follower.
        if written.and_then(|()| out.flush()).is_err() {
            break;
        }
    }
    Ok(0)
}

/// `notification` as `notifications` shows it: when, who, and the title,
/// then the body's lines indented.
fn show(notification: &Notification) -> String {
    let when = notification.time.get(..19).unwrap_or(&notification.time).replace('T', " ");
    let urgency = match notification.urgency {
        Urgency::Normal => "",
        Urgency::Low => " [low]",
        Urgency::Critical => " [critical]",
    };
    let mut text = format!("{when}  {}{urgency}: {}\n", notification.from(), notification.title);
    for line in notification.body.lines() {
        text.push_str("    ");
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// `notifications settings`.
fn show_settings(args: &mut Args) -> Result<i32, Fail> {
    let mut json = false;
    while let Some(arg) = args.next()? {
        match &arg {
            Arg::Long(l) if l == "json" => json = true,
            _ => return Err(args.unknown(&arg)),
        }
    }
    let Told::Settings(settings) = super::ask(&Request::Settings)? else {
        return Err(fail("notifyd gave another answer".into()));
    };
    let text = if json {
        serde_json::to_string(&settings).map_err(|e| fail(e.to_string()))? + "\n"
    } else {
        settings_text(&settings)
    };
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(0)
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// `settings`, a line for each, as `notifications set` takes it.
fn settings_text(settings: &Settings) -> String {
    let quiet = &settings.do_not_disturb;
    let mut text = format!("do-not-disturb {}\n", on_off(quiet.now.is_some()));
    if let Some(now) = quiet.now {
        text.pop();
        text += match now.why {
            Why::Person => " (by hand)\n",
            Why::Schedule => " (the schedule)\n",
            Why::FullScreen => " (a window fills a screen)\n",
        };
    }
    let schedule = quiet.schedule.as_ref().map_or_else(
        || "never".into(),
        |schedule| {
            let day =
                |day: &u8| DAYS.get(usize::from(*day).wrapping_sub(1)).copied().unwrap_or("?");
            let days: Vec<&str> = schedule.days.iter().map(day).collect();
            format!("{} {} {}", days.join(","), schedule.from, schedule.to)
        },
    );
    let history = match settings.history {
        History::Kept => "kept",
        History::Session => "session",
        History::Off => "off",
    };
    // Writing to a String does not fail.
    let _ = writeln!(text, "schedule {schedule}");
    let _ = writeln!(text, "full-screen {}", on_off(quiet.full_screen));
    let _ = writeln!(text, "history {history}");
    for (group, app) in &settings.apps {
        let show = match app.show {
            None | Some(Show::Banner) => "banner",
            Some(Show::Center) => "center",
            Some(Show::Off) => "off",
        };
        let _ = writeln!(text, "show {group} {show}");
        if app.may_be_critical && *group != Group::System {
            let _ = writeln!(text, "critical {group} {}", on_off(app.critical));
        }
        for kind in &app.kinds_off {
            let _ = writeln!(text, "kind {group} {kind} off");
        }
    }
    text
}

/// The change that the words after `notifications set` ask for.
fn change(words: &[&str]) -> Result<Change, Fail> {
    let on = |text: &str| match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(usage(format!("'{text}' is neither on nor off"))),
    };
    let app = |text: &str| text.parse::<Group>().map_err(|why| usage(format!("'{text}': {why}")));
    match *words {
        ["do-not-disturb", "back"] => Ok(Change::DoNotDisturbBack),
        ["do-not-disturb", value] => Ok(Change::DoNotDisturb(match value {
            "on" => Switch::On,
            "off" => Switch::Off,
            "hour" => Switch::Hour,
            "tomorrow" => Switch::Tomorrow,
            _ => return Err(usage(format!("'{value}' is not on, off, hour, tomorrow or back"))),
        })),
        ["schedule", "never"] => Ok(Change::Schedule(None)),
        ["schedule", days, from, to] => {
            let minute = |text: &str| Minute::try_from(text.to_owned()).map_err(usage);
            let schedule =
                Schedule { days: week_days(days)?, from: minute(from)?, to: minute(to)? };
            schedule.check().map_err(usage)?;
            Ok(Change::Schedule(Some(schedule)))
        }
        ["full-screen", value] => Ok(Change::FullScreen(on(value)?)),
        ["history", value] => Ok(Change::History(match value {
            "kept" => History::Kept,
            "session" => History::Session,
            "off" => History::Off,
            _ => return Err(usage(format!("'{value}' is not kept, session or off"))),
        })),
        ["show", sender, value] => {
            let show = match value {
                "banner" => Show::Banner,
                "center" => Show::Center,
                "off" => Show::Off,
                _ => return Err(usage(format!("'{value}' is not banner, center or off"))),
            };
            Ok(Change::Show { app: app(sender)?, show })
        }
        ["critical", sender, value] => Ok(Change::Critical { app: app(sender)?, on: on(value)? }),
        ["kind", sender, kind, value] => {
            notifications::check_kind(kind).map_err(usage)?;
            Ok(Change::Kind { app: app(sender)?, kind: kind.to_owned(), on: on(value)? })
        }
        _ => Err(usage(
            "a setting and its value are needed: do-not-disturb, schedule, full-screen, history, \
             show, critical or kind (see notifications(1))"
                .into(),
        )),
    }
}

/// The days of `mon,wed-fri` or `daily`, from 1 for Monday.
fn week_days(text: &str) -> Result<Vec<u8>, Fail> {
    if text == "daily" {
        return Ok((1..=7).collect());
    }
    let number = |name: &str| {
        let day = (1..).zip(DAYS).find(|(_, day)| *day == name).map(|(number, _)| number);
        day.ok_or_else(|| usage(format!("'{name}' is no day: {} or daily", DAYS.join(", "))))
    };
    let mut days = std::collections::BTreeSet::new();
    for part in text.split(',') {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (mut day, last) = (number(first)?, number(last)?);
        days.insert(day);
        // A span may go on past Sunday.
        while day != last {
            day = day % 7 + 1;
            days.insert(day);
        }
    }
    Ok(days.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(words: &[&str]) -> Result<Asked, Fail> {
        let items = words.iter().map(|word| (*word).into()).collect();
        read_arguments(&mut Args::new("notify-send", items))
    }

    #[test]
    fn expire_times() {
        assert_eq!(expire_time("0").unwrap(), 0);
        assert_eq!(expire_time("1").unwrap(), 1);
        assert_eq!(expire_time("8000").unwrap(), 8);
        assert_eq!(expire_time("99999999999").unwrap(), SECONDS_MAX);
        assert!(expire_time("-1").is_err());
    }

    #[test]
    fn shows_notifications() {
        let notification = Notification {
            time: "2026-10-30T23:40:01.123456Z".into(),
            name: "notify-send".into(),
            urgency: Urgency::Critical,
            title: "Disk full".into(),
            body: "/volumes/usb\nis full".into(),
            ..Notification::default()
        };
        assert_eq!(
            show(&notification),
            "2026-10-30 23:40:01  notify-send [critical]: Disk full\n    /volumes/usb\n    is full\n"
        );
        let low = Notification { urgency: Urgency::Low, body: String::new(), ..notification };
        assert_eq!(show(&low), "2026-10-30 23:40:01  notify-send [low]: Disk full\n");
    }

    #[test]
    fn an_action_without_a_name_goes_by_its_index_and_makes_notify_send_wait() {
        let asked = asked(&["-A", "Open", "-A", "later=In an hour", "--action==x", "t"]).unwrap();
        let ids: Vec<(&str, &str)> =
            asked.send.actions.iter().map(|a| (a.id.as_str(), a.label.as_str())).collect();
        assert_eq!(ids, [("0", "Open"), ("later", "In an hour"), ("2", "=x")]);
        assert!(asked.wait);
    }

    #[test]
    fn a_reply_field_has_the_words_given_to_it_or_its_own() {
        let words = |words: &[&str]| asked(words).unwrap().send.reply;
        assert_eq!(words(&["--reply", "title"]).as_deref(), Some(REPLY_WORDS));
        assert_eq!(words(&["--reply=Answer Ann", "title"]).as_deref(), Some("Answer Ann"));
    }

    #[test]
    fn withdraw_goes_without_a_notification() {
        assert_eq!(asked(&["--withdraw", "copy"]).unwrap().withdraw.as_deref(), Some("copy"));
        assert!(asked(&["--withdraw", "copy", "title"]).is_err());
        assert!(asked(&["--withdraw", "copy", "-u", "low"]).is_err());
        assert!(asked(&[]).is_err());
    }

    #[test]
    fn a_time_without_a_date_is_the_next_that_a_clock_shows() {
        let now: DateTime = "2026-12-31T09:30".parse().unwrap();
        let at = |text| first_time(text, now).map(|at| at.to_string());
        assert_eq!(at("09:31").unwrap(), "2026-12-31T09:31:00");
        assert_eq!(at("09:30").unwrap(), "2027-01-01T09:30:00");
        assert_eq!(at("2026-12-24 08:00").unwrap(), "2026-12-24T08:00:00");
        for wrong in ["25:00", "8", "2026-02-30 08:00", "2026-12-24 8 o'clock", ""] {
            assert!(at(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn weekly_is_on_the_first_times_day() {
        // A Thursday.
        let first = "2026-12-24T08:00".parse().unwrap();
        assert_eq!(repeat("weekly", first).unwrap(), Repeat::Weekly(vec![4]));
        assert!(repeat("hourly", first).is_err());
    }

    #[test]
    fn every_setting_is_shown_as_set_takes_it() {
        let schedule = |from, to| Schedule {
            days: vec![1, 5, 7],
            from: Minute::new(from, 0).unwrap(),
            to: Minute::new(to, 30).unwrap(),
        };
        let mut settings = Settings { history: History::Session, ..Settings::default() };
        settings.do_not_disturb.schedule = Some(schedule(22, 6));
        let app = notifications::App {
            show: Some(Show::Center),
            critical: false,
            may_be_critical: true,
            kinds_off: ["joined".to_owned()].into(),
        };
        settings.apps.insert("org.example.mail".parse().unwrap(), app);
        settings.apps.insert(Group::System, notifications::App::default());
        let text = settings_text(&settings);
        assert_eq!(
            text,
            "do-not-disturb off\nschedule mon,fri,sun 22:00 06:30\nfull-screen on\nhistory \
             session\nshow system banner\nshow org.example.mail center\ncritical org.example.mail \
             off\nkind org.example.mail joined off\n"
        );
        for line in text.lines() {
            change(&line.split(' ').collect::<Vec<_>>()).unwrap();
        }
        let set = change(&["schedule", "mon,fri,sun", "22:00", "06:30"]).unwrap();
        assert_eq!(set, Change::Schedule(Some(schedule(22, 6))));
    }

    #[test]
    fn a_change_that_is_none_is_refused_in_words() {
        for words in [
            &["do-not-disturb", "maybe"][..],
            &["schedule", "someday", "22:00", "06:00"],
            &["schedule", "daily", "22:00", "22:00"],
            &["schedule", "daily", "22", "06"],
            &["show", "no app", "banner"],
            &["kind", "org.example.mail", "Joined", "off"],
            &["kind", "org.example.mail", "joined"],
            &["history"],
            &[],
        ] {
            assert!(change(words).is_err(), "{words:?}");
        }
    }

    #[test]
    fn a_span_of_days_goes_on_past_sunday() {
        assert_eq!(week_days("sat-mon,wed").unwrap(), [1, 3, 6, 7]);
        assert_eq!(week_days("daily").unwrap(), [1, 2, 3, 4, 5, 6, 7]);
    }
}
