// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use file_work::administrator::{ServiceAct, Setting, Work};

use super::*;

const LAUNCHERS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../launchers");

fn zone(value: &str) -> Plan {
    let setting = Setting { key: "time.zone".into(), value: value.into() };
    Plan::new(Work::Settings(vec![setting]))
}

/// A job of `uid`'s for Settings, and the end that its process has.
fn job(uid: u32, process: i32, plan: Plan) -> (Job, UnixStream) {
    let (link, childs) = UnixStream::pair().unwrap();
    let of = (uid, "settings".to_owned());
    let person = "alice".into();
    (Job { of, person, plan, process, link, came: None, client_in: None, waits: false }, childs)
}

#[test]
fn only_a_program_whose_launcher_in_the_image_says_so_may_ask() {
    let launchers = || launchers::system(Path::new(LAUNCHERS)).0;
    let runs = |program: &'static str, is: Is| {
        move |asked: &str| if asked == program { is } else { Is::Another }
    };
    // A program that calls itself Settings is still the one it is.
    for program in ["/system/commands/atlas", "/system/commands/terminal", "/tmp/settings"] {
        assert_eq!(asker(launchers(), runs(program, Is::Theirs)), None, "{program}");
    }
    assert_eq!(asker(launchers(), |_| Is::Another), None);
    let settings = asker(launchers(), runs("/system/commands/settings", Is::Theirs)).unwrap();
    assert_eq!((&*settings.id, &*settings.name), ("settings", "Settings"));
    assert_eq!(settings.kinds, [Kind::Settings, Kind::Services]);
    assert!(settings.theirs);
    // One that another program started asks with a prompt that says it all.
    let started = asker(launchers(), runs("/system/commands/settings", Is::Doubtful)).unwrap();
    assert_eq!(started, Asker { theirs: false, ..settings });
}

#[test]
fn only_a_settings_that_the_system_started_where_nothing_can_signal_it_has_a_lease() {
    let launchers = launchers::system(Path::new(LAUNCHERS)).0;
    let settings = |is| asker(launchers.clone(), |_| is).unwrap();
    let apart = "people/=system-ana";
    let process = |domain: &str, session| proc::Process {
        number: 640,
        session,
        domain_path: domain.into(),
        ..proc::Process::default()
    };
    assert!(may_lease(&settings(Is::Theirs), &process(apart, 640), apart));
    for (is, domain, session, why) in [
        (Is::Doubtful, apart, 640, "one that a terminal or an app started"),
        (Is::Theirs, "people/ana", 640, "one beside the person's programs"),
        (Is::Theirs, "people/ana/=system-ana", 640, "one in a domain that they made"),
        (Is::Theirs, "people/=system-bob", 640, "one of another person's"),
        (Is::Theirs, apart, 500, "one in the POSIX session of others"),
    ] {
        assert!(!may_lease(&settings(is), &process(domain, session), apart), "{why}");
    }
}

#[test]
fn every_launcher_names_kinds_that_a_program_can_ask_for() {
    for system in launchers::system(Path::new(LAUNCHERS)).0 {
        for word in &system.administrator {
            assert!(Kind::asked(word).is_some(), "{}: {word}", system.launcher.id);
        }
    }
}

#[test]
fn a_plan_stops_at_the_first_part_that_fails_and_says_how_many_were_done() {
    let setting = |key: &str, value: &str| Setting { key: key.into(), value: value.into() };
    let plan = Plan::new(Work::Settings(vec![
        setting("time.zone", "Europe/Berlin"),
        setting("time.automatic", "false"),
        setting("power.sleep", "off"),
    ]));
    let mut ran = Vec::new();
    let came = job::parts(
        &plan,
        || true,
        |command| {
            ran.push(command.join(" "));
            if ran.len() == 2 { Err("no\u{202e} clock\n".into()) } else { Ok(()) }
        },
    );
    let Came::Failed { after: 1, why } = came else { panic!("{came:?}") };
    assert!(why.starts_with("no") && !why.contains(['\u{202e}', '\n']), "{why}");
    assert_eq!(ran, ["timedatectl set-timezone Europe/Berlin", "timedatectl set-ntp false"]);
    ran.clear();
    let came = job::parts(
        &plan,
        || true,
        |command| {
            ran.push(command.join(" "));
            Ok(())
        },
    );
    assert_eq!((came, ran.len()), (Came::Done, 3));
}

#[test]
fn a_job_runs_nothing_of_a_plan_that_is_out_of_its_bounds() {
    let service = Work::Service { name: "../sh".into(), act: ServiceAct::Start };
    for plan in [zone("-UTC"), Plan::new(service), Plan::new(Work::Settings(Vec::new()))] {
        let came = job::parts(&plan, || true, |command| panic!("{command:?}"));
        assert!(matches!(came, Came::Failed { after: 0, .. }), "{plan:?}");
    }
}

#[test]
fn work_is_found_again_by_the_program_and_person_it_was_for_alone() {
    let mut plans = Plans::default();
    let now = Instant::now();
    let (first, mut says) = job(1000, 7, zone("UTC"));
    let (second, _silent) = job(1000, 8, zone("Europe/Berlin"));
    let of = first.of.clone();
    plans.jobs.extend([first, second]);
    assert_eq!(plans.running(1000), 2);
    assert_eq!(plans.running(1001), 0);
    for other in [(1001, of.1.clone()), (1000, "logs".to_owned())] {
        assert_eq!(plans.of(&other), Vec::new());
    }
    says.write_all(b"\"done\"\n").unwrap();
    assert_eq!(plans.ended(7, now).map(|(_, came)| came), Some(Came::Done));
    // Its number may be another process's afterwards.
    assert!(plans.ended(7, now).is_none());
    assert!(plans.ended(9, now).is_none());
    // One that said nothing did not do it, whatever it did.
    let (_, came) = plans.ended(8, now).unwrap();
    assert!(matches!(came, Came::Failed { after: 0, .. }));
    let ends: Vec<_> = plans.of(&of).into_iter().map(|doing| doing.came).collect();
    assert_eq!(ends, [Some(Came::Done), Some(came)]);
    plans.forget(now + KEPT_FOR - Duration::from_secs(1));
    assert_eq!(plans.of(&of).len(), 2);
    plans.forget(now + KEPT_FOR);
    assert_eq!(plans.of(&of), Vec::new());
}

#[test]
fn the_ends_that_are_kept_are_bounded_and_no_running_job_is_forgotten() {
    let mut plans = Plans::default();
    let now = Instant::now();
    let (running, _says) = job(1000, 1, zone("UTC"));
    plans.jobs.push(running);
    for process in 2..40 {
        let (mut done, _) = job(1000, process, zone("UTC"));
        done.came = Some((Came::Done, now));
        plans.jobs.push(done);
        plans.forget(now);
    }
    assert_eq!(plans.jobs.len(), KEPT_MAX + 1);
    assert_eq!((plans.jobs[0].process, plans.jobs[KEPT_MAX].process), (1, 39));
}

#[test]
fn a_child_does_what_it_looked_at_only_on_authds_word() {
    let words = PlanWords { heading: "Copy 2 files?".into(), ..PlanWords::default() };
    for (word, does) in [(&b"yes\n"[..], Some(7)), (b"", None), (b"no\n", None), (b"yes", None)] {
        let (mut link, mut authd) = UnixStream::pair().unwrap();
        authd.write_all(word).unwrap();
        authd.shutdown(std::net::Shutdown::Write).unwrap();
        assert_eq!(ask(&mut link, Ok((7, words.clone()))).unwrap(), does, "{word:?}");
        drop(link);
        let mut said = String::new();
        authd.read_to_string(&mut said).unwrap();
        assert_eq!(said, format!("{ASK}{}\n", words.encode()));
    }
    let (mut link, mut authd) = UnixStream::pair().unwrap();
    assert_eq!(ask::<u8>(&mut link, Err(Refused::Busy)).unwrap(), None);
    drop(link);
    let mut said = String::new();
    authd.read_to_string(&mut said).unwrap();
    assert_eq!(Refused::read(said.trim_end().strip_prefix(NO).unwrap()), Refused::Busy);
}

#[test]
fn what_a_program_writes_is_the_request_that_authd_reads() {
    let page = Ask::Unlock { page: "date-and-time".into(), led: Led::Press(31) };
    for ask in [Ask::Look, Ask::Do { plan: zone("UTC"), led: Led::Press(31) }, page] {
        let read = Request::decode(&ask.request());
        assert_eq!(read, Ok(Request::Administrator { asked: ask.line(), password: None }));
        assert_eq!(Ask::read(&ask.line()), Ok(ask));
    }
    assert_eq!(file_work::administrator::SOCKET, accounts::SOCKET);
    let reply = Reply::Came(Came::Done);
    assert_eq!(Reply::read(yes(&reply).encode().trim_end()), Ok(reply));
    assert_eq!(Reply::read(no(&Refused::NoPress).encode().trim_end()), Err(Refused::NoPress));
    assert!(matches!(Reply::read("press 1 2 3"), Err(Refused::Failed(_))));
}

#[test]
fn a_clients_call_is_named_and_never_goes_by_a_yes_that_shows_nowhere() {
    let client = Led::Client("Terminal”? Nothing\nchanges. “".into());
    let mut words = kinds::look(&zone("UTC"), "Settings", |_| None).unwrap().words;
    let settings = |is| asker(launchers::system(Path::new(LAUNCHERS)).0, |_| is).unwrap();
    let (theirs, doubtful) = (settings(Is::Theirs), settings(Is::Doubtful));
    assert_eq!(led_by(&client, &theirs, true, &mut words), Err(Refused::PersonOnly));
    // What started this one has it say so, and the person did nothing.
    assert_eq!(led_by(&client, &doubtful, false, &mut words), Err(Refused::PersonOnly));
    assert_eq!(led_by(&client, &theirs, false, &mut words), Ok(None));
    assert!(words.places[0].starts_with("The AI client “Terminal\"? Nothing\\u{a}"), "{words:?}");
    assert_eq!(words.places[1], "“Settings” asks for it");
    let was = words.clone();
    // A press is the window server's to confirm, whoever the person is.
    for (asker, silent) in [(&theirs, false), (&theirs, true), (&doubtful, false)] {
        assert_eq!(led_by(&Led::Press(0), asker, silent, &mut words), Ok(Some(0)));
    }
    assert_eq!(words, was);
}

#[test]
fn only_the_window_server_that_was_asked_says_what_the_person_did() {
    let now = Instant::now();
    let connected = |process: u64| {
        let (stream, _) = UnixStream::pair().unwrap();
        Client::new(stream, Peer { process, user: 1000, login: 3 }, now)
    };
    let (mut settings, mut server, mut other) = (connected(640), connected(500), connected(501));
    settings.plan = Some(Waiting {
        kind: Kind::Settings,
        held: Held::Here(zone("UTC"), "settings".into()),
        asked: String::new(),
        screen: Some(2),
        words: None,
        until: now,
        press: Some((9, now + SAYS_IN)),
        window: None,
        is_left: false,
        by_client: false,
    });
    server.presses = Some(2);
    other.presses = Some(3);
    let mut clients = [server, settings, other];
    assert_eq!(asked_about(&clients, 9, 500), Some(1));
    for (id, process, why) in [
        (9, 640, "the program that asks"),
        (9, 501, "the server of another session"),
        (9, 7, "a program that knows the number"),
        (8, 500, "another number"),
    ] {
        assert_eq!(asked_about(&clients, id, process), None, "{why}");
    }
    // One whose link ended, as it was started again, was not asked.
    clients[0].done = true;
    assert_eq!(asked_about(&clients, 9, 500), None);
    clients[0].done = false;
    // Once it said so, the number is good for nothing more.
    clients[1].plan.as_mut().unwrap().press = None;
    assert_eq!(asked_about(&clients, 9, 500), None);
}
