// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runs that reach an app's data, whose words bundled has.

use consent::{Asks, Data, Reach};

use super::*;
use crate::state::ClientNumber;

const LS: &str = "ls";

/// `actions data`, run by `bundle` as `number`, which `above` ran.
fn bundle(number: u64, above: Vec<Process>) -> Lineage {
    let mut processes = vec![process(number, "/system/commands/bundle", BUNDLE)];
    processes.extend(above);
    actions(number + 5000, processes)
}

/// The program `agent` of a terminal, and what is above it.
fn by(agent: u64) -> Vec<Process> {
    let mut above = vec![process(agent, "/home/ada/agent", OTHER)];
    above.extend(shell());
    above
}

/// What the run that `process` asked for asks.
fn waits(process: u64, reach: Reach, program: &str) -> Waits {
    Waits {
        app: mail().key,
        process,
        reach,
        folder: "/users/ada".into(),
        program: program.into(),
        args: "-l 'a b'".into(),
    }
}

fn arguments() -> Reach {
    Reach::Arguments { once: false }
}

impl World {
    /// `lineage` asks for `run`, of which bundled says that it `waits`.
    fn asks_for(&mut self, lineage: Lineage, run: u64, waits: Waits) -> Conn {
        let conn = self.greets(lineage, Greeting::Data(run));
        let asked = self.take(|does| (*does == Does::Asked { run }).then_some(()));
        assert_eq!(asked.len(), 1, "{:?}", self.does);
        self.hears(Heard::Asked { run, waits: Ok(Box::new(waits)) });
        conn
    }

    /// The runs that bundled is told to let go on.
    fn allows(&mut self) -> Vec<u64> {
        self.take(|does| match does {
            Does::Allow { run } => Some(*run),
            _ => None,
        })
    }

    fn cards(&self) -> usize {
        self.does.iter().filter(|does| matches!(does, Does::Card { .. })).count()
    }

    /// Why `conn` was told no.
    #[track_caller]
    fn no(&mut self, conn: Conn) -> String {
        let lines = self.lines(conn);
        assert!(self.is_closed(conn));
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["say"], "error", "{lines:?}");
        lines[0]["why"].as_str().unwrap().into()
    }

    /// The results of the log's records of data.
    fn data_log(&mut self) -> Vec<String> {
        let log = self.managed(&json!({"ask": "log"}));
        let of_data = |line: &&Value| line["record"]["what"]["did"] == "data";
        let result = |line: &Value| line["result"].as_str().unwrap().to_owned();
        log.iter().filter(of_data).map(result).collect()
    }
}

#[test]
fn a_command_goes_on_after_the_yes_to_a_card_with_its_words() {
    let mut world = World::new("data-yes");
    let conn = world.asks_for(bundle(400, by(310)), 7, waits(400, Reach::Change, "rm"));
    let (card, asks) = world.card();
    let Asks::Data(data) = asks else { panic!("{asks:?}") };
    let app = Shown { id: "org.example.mail".into(), name: "Mail".into() };
    let wanted = Data {
        app,
        reach: Reach::Change,
        program: "rm".into(),
        args: "-l 'a b'".into(),
        folder: "/users/ada".into(),
    };
    assert_eq!(data, wanted);
    assert!(world.allows().is_empty() && world.lines(conn).is_empty());
    world.hears(Heard::Answered { card, answer: Answer::Allowed, choice: 0 });
    assert_eq!(world.allows(), [7]);
    assert!(!world.is_closed(conn), "bundled may still say no");
    world.hears(Heard::Allowed { run: 7, goes: Ok(()) });
    assert_eq!(world.lines(conn), [json!({"say": "end"})]);
    assert!(world.is_closed(conn));
    let log = world.data_log();
    assert_eq!(log, ["asked to read and change its data with `rm -l 'a b'`: allowed"]);
}

#[test]
fn a_command_that_the_person_refuses_goes_nowhere() {
    let mut world = World::new("data-no");
    // A yes that the card does not offer is none.
    for answer in [Answer::Refused, Answer::Always] {
        let conn = world.asks_for(bundle(400, by(310)), 7, waits(400, Reach::Read, LS));
        world.person_answers(answer);
        assert!(world.no(conn).contains("declined"));
    }
    let conn = world.asks_for(bundle(400, by(310)), 8, waits(400, Reach::Read, LS));
    let (card, _) = world.card();
    world.hears(Heard::Left { conn });
    assert_eq!(world.take(|does| (*does == Does::Withdraw { card }).then_some(())).len(), 1);
    // An answer on its way as whoever asked went away.
    world.hears(Heard::Answered { card, answer: Answer::Allowed, choice: 0 });
    assert!(world.allows().is_empty());
    let log = world.data_log();
    assert_eq!(log.len(), 3, "{log:?}");
    assert!(log[0].contains("not done") && log[2].contains("canceled"), "{log:?}");
}

#[test]
fn each_command_is_asked_about_also_one_the_person_typed() {
    let mut world = World::new("data-each");
    for (run, process) in [(7, 400), (8, 401)] {
        world.asks_for(bundle(process, by(310)), run, waits(process, Reach::Read, LS));
        world.person_answers(Answer::Allowed);
        assert_eq!(world.allows(), [run]);
    }
    let vouches = world.greets(lineage(shell()), Greeting::Typed(402));
    let serial = world.take(|does| match does {
        Does::Typed { serial, .. } => Some(*serial),
        _ => None,
    })[0];
    world.hears(Heard::WasTyped { serial, typed: true });
    world.hears(Heard::Left { conn: vouches });
    let typed = world.greets(bundle(402, shell()), Greeting::Data(9));
    world.hears(Heard::Asked { run: 9, waits: Ok(Box::new(waits(402, Reach::Read, LS))) });
    let client = world.take(|does| match does {
        Does::Card { shows, .. } => Some(shows.client.clone()),
        _ => None,
    });
    assert!(matches!(client[..], [consent::Client::Typed { window: 1, .. }]), "{client:?}");
    assert!(world.allows().is_empty() && !world.is_closed(typed));
}

#[test]
fn a_run_is_asked_about_only_for_the_process_that_asked_for_it() {
    let mut world = World::new("data-other");
    let other = world.asks_for(bundle(401, by(320)), 7, waits(400, Reach::Read, LS));
    assert!(world.no(other).contains("only the program"));
    let conn = world.asks_for(bundle(400, by(310)), 7, waits(400, Reach::Read, LS));
    assert_eq!(world.cards(), 1);
    // The same process asks twice.
    let mut twice = bundle(400, by(310));
    twice.processes[0].number += 1;
    let twice = world.asks_for(twice, 7, waits(400, Reach::Read, LS));
    assert!(world.no(twice).contains("only the program"));
    assert!(!world.is_closed(conn));
    // bundled knows of no such run.
    let gone = world.greets(bundle(402, by(310)), Greeting::Data(9));
    world.hears(Heard::Asked { run: 9, waits: Err("it has ended".into()) });
    assert_eq!(world.no(gone), "it has ended");
}

#[test]
fn only_bundle_asks_and_only_in_the_desktop() {
    let mut world = World::new("data-who");
    // A program of the person's runs `actions data` itself, and one that
    // calls itself bundle.
    let mut fake = by(310);
    fake[0].path = "/system/commands/bundle".into();
    for lineage in [agent(310), actions(900, fake)] {
        let conn = world.greets(lineage, Greeting::Data(7));
        assert!(world.no(conn).contains("bundle(1)"));
    }
    // Something else than `actions`, and `actions` of another sign-in.
    let mut other = bundle(400, by(310));
    other.processes[0].file = Some(OTHER);
    let mut far = bundle(400, by(310));
    far.processes[0].login = 77;
    for lineage in [other, far] {
        let conn = world.greets(lineage, Greeting::Data(7));
        assert!(world.no(conn).contains("bundle(1)"));
    }
    // Over SSH no card is shown, also where those clients are let in.
    world.broker.state.grants.allow_remotes(true);
    let mut ssh = bundle(400, by(310));
    for process in &mut ssh.processes {
        (process.login, process.login_kind) = (77, Some(LoginKind::Ssh));
    }
    let conn = world.greets(ssh, Greeting::Data(7));
    let why = world.no(conn);
    assert!(why.contains("elevate"), "{why}");
    assert!(world.take(|does| matches!(does, Does::Asked { .. }).then_some(())).is_empty());
    assert_eq!(world.cards(), 0);
}

#[test]
fn refusals_pause_the_client_and_its_owners_others() {
    let mut world = World::new("data-pause");
    for (run, process) in [(1, 400), (2, 401), (3, 402)] {
        let conn = world.asks_for(bundle(process, by(310)), run, waits(process, Reach::Read, LS));
        world.person_answers(Answer::Refused);
        world.no(conn);
    }
    let conn = world.asks_for(bundle(410, by(320)), 4, waits(410, Reach::Read, LS));
    let why = world.no(conn);
    assert!(why.contains("Paused after refusals"), "{why}");
    assert_eq!(world.cards(), 0);
}

#[test]
fn an_owners_clients_have_three_cards_an_hour() {
    let mut world = World::new("data-cap");
    let mut run = 0;
    let mut asks = |world: &mut World| {
        run += 1;
        let process = 400 + run;
        world.asks_for(bundle(process, by(310 + run)), run, waits(process, Reach::Read, LS))
    };
    for _ in 0..3 {
        asks(&mut world);
        world.person_answers(Answer::Allowed);
    }
    let conn = asks(&mut world);
    assert_eq!(world.no(conn), Told::TooManyFirstCards.to_string());
    world.passes(Duration::from_hours(1));
    asks(&mut world);
    assert_eq!(world.cards(), 1);
}

#[test]
fn a_client_has_one_card_at_a_time_and_the_next_is_decided_after_it() {
    let mut world = World::new("data-turns");
    let first = world.asks_for(bundle(400, by(310)), 1, waits(400, arguments(), "mail"));
    let next = world.asks_for(bundle(401, by(310)), 2, waits(401, arguments(), "mail"));
    let command = world.asks_for(bundle(402, by(310)), 3, waits(402, Reach::Read, LS));
    assert_eq!(world.cards(), 1);
    world.person_answers(Answer::Allowed);
    // The yes is for the app's arguments, and not for a command.
    assert_eq!(world.allows(), [1, 2]);
    assert_eq!(world.cards(), 1);
    for conn in [first, next, command] {
        assert!(!world.is_closed(conn));
    }
    world.person_answers(Answer::Refused);
    world.no(command);
}

#[test]
fn a_yes_to_an_apps_arguments_holds_for_that_program_until_it_ends() {
    let mut world = World::new("data-kept");
    let asks = |world: &mut World, run, lineage: Lineage| {
        let process = lineage.processes[1].number;
        world.asks_for(lineage, run, waits(process, arguments(), "mail"))
    };
    asks(&mut world, 1, bundle(400, by(310)));
    let (card, shown) = world.card();
    assert!(matches!(shown, Asks::Data(Data { reach: Reach::Arguments { once: true }, .. })));
    world.hears(Heard::Answered { card, answer: Answer::Allowed, choice: 0 });
    asks(&mut world, 2, bundle(401, by(310)));
    assert_eq!((world.allows(), world.cards()), (vec![1, 2], 0));

    // Another program is asked about, and one that ran before it was
    // bundle, whose yes is for that once.
    let mut became = bundle(402, by(310));
    became.processes[1].programs = 2;
    asks(&mut world, 3, became);
    let (card, shown) = world.card();
    assert!(matches!(shown, Asks::Data(Data { reach: Reach::Arguments { once: false }, .. })));
    world.hears(Heard::Answered { card, answer: Answer::Refused, choice: 0 });
    asks(&mut world, 4, bundle(403, by(320)));
    let (card, _) = world.card();
    world.hears(Heard::Answered { card, answer: Answer::Refused, choice: 0 });
    assert!(world.allows().is_empty());

    world.hears(Heard::Ended { process: 310 });
    // Their owner's clients had three cards.
    world.passes(Duration::from_hours(1));
    asks(&mut world, 5, bundle(404, by(310)));
    assert_eq!((world.allows(), world.cards()), (vec![], 1));
    let log = world.data_log();
    assert!(log[0].ends_with(": allowed"), "{log:?}");
    assert!(log[1].ends_with(": allowed without a card"), "{log:?}");
}

#[test]
fn a_line_of_the_persons_own_runs_an_app_with_arguments_without_a_card() {
    let mut world = World::new("data-typed");
    let vouches = world.greets(lineage(shell()), Greeting::Typed(400));
    let serial = world.take(|does| match does {
        Does::Typed { serial, .. } => Some(*serial),
        _ => None,
    })[0];
    world.hears(Heard::WasTyped { serial, typed: true });
    world.hears(Heard::Left { conn: vouches });
    world.asks_for(bundle(400, shell()), 1, waits(400, arguments(), "mail"));
    assert_eq!((world.allows(), world.cards()), (vec![1], 0));
    // The word was for that line, and is no yes for a script's.
    world.asks_for(bundle(401, shell()), 2, waits(401, arguments(), "mail"));
    assert_eq!((world.allows(), world.cards()), (vec![], 1));
}

#[test]
fn a_card_that_the_person_stopped_is_noted_as_stopped_by_them() {
    let mut world = World::new("data-stopped");
    let conn = world.asks_for(bundle(400, by(310)), 1, waits(400, Reach::Change, "rm"));
    let (card, _) = world.card();
    // The window server says so before it answers the cards with a no.
    world.hears(Heard::Stopped { number: 1, stopped: true });
    world.hears(Heard::Answered { card, answer: Answer::Refused, choice: 0 });
    assert_eq!(world.no(conn), Told::StoppedByThePerson.to_string());
    let log = world.data_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].ends_with("canceled by you, who stopped every client"), "{log:?}");
}

#[test]
fn a_program_that_ends_takes_its_card_with_it() {
    let mut world = World::new("data-ended");
    let conn = world.asks_for(bundle(400, by(310)), 1, waits(400, Reach::Read, LS));
    assert!(world.broker.ends_with_clients().contains(&310));
    let (card, _) = world.card();
    world.hears(Heard::Ended { process: 310 });
    assert!(world.does.contains(&Does::Withdraw { card }));
    assert!(world.no(conn).contains("ended"));
    world.hears(Heard::Answered { card, answer: Answer::Allowed, choice: 0 });
    assert!(world.allows().is_empty());
}

#[test]
fn a_no_for_good_to_a_client_is_one_to_every_apps_data() {
    let mut world = World::new("data-never");
    let conn = world.client(agent(310));
    let asks = json!({"name": "request_access", "arguments": {"app": "notes"}});
    world.requests(conn, "tools/call", &asks);
    world.person_answers(Answer::Never);
    let conn = world.asks_for(bundle(400, by(310)), 1, waits(400, Reach::Read, LS));
    assert_eq!(world.no(conn), Told::NotAllowed.to_string());
}

#[test]
fn few_of_these_cards_are_out_at_once() {
    let mut world = World::new("data-cards");
    // Each of these is asked for by the shell of a window of its own, so
    // that none is over the cap of one owner's.
    for one in 0..9 {
        let (terminal, shell) = (500 + one, 600 + one);
        world.hears(Heard::Terminal(terminal));
        let lines = vec![
            process(shell, "/system/commands/nukesh", NUKESH),
            process(terminal, "/system/commands/terminal", OTHER),
        ];
        let line = 700 + one;
        let vouches = world.greets(lineage(lines.clone()), Greeting::Typed(line));
        let serial = world.take(|does| match does {
            Does::Typed { serial, .. } => Some(*serial),
            _ => None,
        })[0];
        world.hears(Heard::WasTyped { serial, typed: true });
        world.hears(Heard::Left { conn: vouches });
        world.asks_for(bundle(line, lines), one, waits(line, Reach::Read, LS));
    }
    assert_eq!(world.cards(), 8);
    let clients: BTreeSet<ClientNumber> = world
        .does
        .iter()
        .filter_map(|does| match does {
            Does::Card { client, .. } => Some(*client),
            _ => None,
        })
        .collect();
    assert_eq!(clients.len(), 8, "each is another client's");
    let first = world.does.iter().find_map(|does| match does {
        Does::Card { card, .. } => Some(*card),
        _ => None,
    });
    let answer = Answer::Allowed;
    world.hears(Heard::Answered { card: first.unwrap(), answer, choice: 0 });
    assert_eq!(world.cards(), 9, "the one that waited");
}

#[test]
fn a_yes_to_an_apps_arguments_counts_for_nothing_while_each_change_is_asked_about() {
    let mut world = World::new("data-asks-each");
    let asks = |world: &mut World, run, process| {
        let lineage = bundle(process, by(310));
        world.asks_for(lineage, run, waits(process, arguments(), "mail"));
    };
    asks(&mut world, 1, 400);
    world.person_answers(Answer::Allowed);
    assert_eq!(world.allows(), [1]);
    world.shown(&json!({"ask": "act", "act": {"does": "ask-each"}}));
    asks(&mut world, 2, 401);
    assert_eq!((world.allows(), world.cards()), (vec![], 1));
}
