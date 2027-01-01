// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reports as the kernel makes them, one for each way a program of the
//! person's could come to be taken for someone else. Each is written from
//! the program that connected upward.

use actions::boxes::Folder;

use super::*;

const ME: u32 = 1000;
const SCREEN: u64 = 40;

const ACTIONS: FileId = FileId { mount: 1, file: 10 };
const SHELL: FileId = FileId { mount: 1, file: 11 };
const OTHER: FileId = FileId { mount: 9, file: 12 };
const MAIL: FileId = FileId { mount: 2, file: 20 };
const SETTINGS: FileId = FileId { mount: 1, file: 14 };
const AUTHD_FILE: FileId = FileId { mount: 1, file: 15 };

/// The processes of the machine in these tests, by their numbers.
const AUTHD: u64 = 5;
const TERMINAL: u64 = 100;
const SECOND_TERMINAL: u64 = 101;
const RUNNER: u64 = 200;
const APP: u64 = 201;

fn runs(number: u64, path: &str, file: FileId) -> Process {
    Process {
        number,
        user: ME,
        login: SCREEN,
        login_kind: Some(LoginKind::Screen),
        terminal: Some(7),
        foreground: true,
        file: Some(file),
        programs: 1,
        path: path.into(),
        path_cut: false,
    }
}

/// `actions`, the first of every report.
fn actions() -> Process {
    runs(900, "/system/commands/actions", ACTIONS)
}

/// The shell a terminal started.
fn shell() -> Process {
    runs(300, "/system/commands/nukesh", SHELL)
}

fn other(number: u64, path: &str) -> Process {
    runs(number, path, OTHER)
}

fn terminal(number: u64) -> Process {
    runs(number, "/system/commands/terminal", OTHER)
}

/// A service of the system's, which every process comes from in the end.
fn service(number: u64, path: &str) -> Process {
    Process { user: 0, login: 0, login_kind: None, terminal: None, ..other(number, path) }
}

/// The first process of the app's sandbox.
fn mail() -> Process {
    runs(APP, "/applications/mail/programs/mail", MAIL)
}

/// The app's runner and what is above it.
fn runner() -> [Process; 2] {
    [other(RUNNER, "/system/commands/bundle"), service(AUTHD, "/system/commands/authd")]
}

fn report(processes: impl IntoIterator<Item = Process>) -> Lineage {
    Lineage { processes: processes.into_iter().collect(), cut: false }
}

fn mail_runs(launched: bool, clients: &[FileId]) -> Known {
    Known::App(Run {
        app: AppKey { id: "org.example.mail".into(), key: "K".into() },
        name: "Mail".into(),
        launched,
        clients: clients.to_vec(),
    })
}

/// What a test changes of what the service knows.
#[derive(Default)]
struct Told {
    typed: bool,
    manage: bool,
    plugin: Option<&'static str>,
    /// What bundled says of the process [`APP`].
    app: Option<Known>,
    /// The boxes the person started.
    boxes: BTreeMap<u64, Boxed>,
}

/// Names the client of `lineage`, with bundled answering what it is asked:
/// the name, or why there is none, and the processes it was asked about.
fn asked(lineage: &Lineage, told: &Told) -> (Result<Named, Refused>, Vec<u64>) {
    let terminal = App { id: "org.dukovo.terminal".into(), name: "Terminal".into() };
    let mut runs = BTreeMap::new();
    let mut questions = Vec::new();
    loop {
        let facts = Facts {
            command: ACTIONS,
            shell: SHELL,
            account: ME,
            account_name: "ops",
            session: SCREEN,
            terminals: &[TERMINAL, SECOND_TERMINAL],
            terminal: &terminal,
            runs: &runs,
            plugin: told.plugin,
            typed: told.typed,
            manage: told.manage,
            settings: Some(SETTINGS),
            authd: Some(AUTHD_FILE),
            boxes: &told.boxes,
        };
        match name(lineage, &facts) {
            Ok(named) => return (Ok(named), questions),
            Err(Unnamed::Refused(why)) => return (Err(why), questions),
            Err(Unnamed::Ask(process)) => {
                questions.push(process);
                let known = told.app.clone().filter(|_| process == APP).unwrap_or(Known::NoApp);
                assert_eq!(runs.insert(process, known), None, "{process} was asked about twice");
            }
        }
    }
}

fn named(processes: impl IntoIterator<Item = Process>, told: &Told) -> Named {
    asked(&report(processes), told).0.unwrap()
}

fn refused(processes: impl IntoIterator<Item = Process>, told: &Told) -> Refused {
    asked(&report(processes), told).0.unwrap_err()
}

fn typed() -> Told {
    Told { typed: true, ..Told::default() }
}

/// The app runs as bundled says, launched by the system, and its program
/// is one it declared a client.
fn declared() -> Told {
    Told { app: Some(mail_runs(true, &[MAIL])), ..Told::default() }
}

/// Checks that the client is `number` alone, and answered for by `owner`.
fn is_one_process(named: &Named, number: u64, owner: &Owner) {
    assert_eq!(named.identity, Identity::Process { process: number }, "{named:?}");
    assert_eq!(&named.owner, owner, "{named:?}");
}

fn mails() -> Owner {
    Owner::App(AppKey { id: "org.example.mail".into(), key: "K".into() })
}

#[test]
fn a_line_typed_at_the_prompt_is_the_person() {
    let person = named([actions(), shell(), terminal(SECOND_TERMINAL)], &typed());
    assert_eq!(person.identity, Identity::Typed { shell: 300 });
    assert_eq!(person.owner, Owner::Terminal);
    assert_eq!(person.name, "What you type in Terminal window 2");
    assert!(matches!(person.shown, Client::Typed { window: 2, .. }));
}

#[test]
fn a_line_nobody_vouched_for_is_one_process() {
    // An alias, a hook, a startup file, a pasted line, `actions mcp`.
    let client = named([actions(), shell(), terminal(TERMINAL)], &Told::default());
    is_one_process(&client, 300, &Owner::Terminal);
    assert_eq!(client.name, "Terminal's client");
}

#[test]
fn a_vouched_line_is_the_person_only_in_a_shell_the_terminal_started() {
    // Each of these shells has a maker that can write its memory.
    let after_another = Process { programs: 2, ..shell() };
    let another = runs(300, "/system/commands/nukesh", OTHER);
    let cases = [
        ("the shell ran in a program's place", vec![after_another, terminal(TERMINAL)]),
        ("another program that calls itself the shell", vec![another, terminal(TERMINAL)]),
        ("a program made the shell", vec![shell(), other(250, "/home/a/x"), terminal(TERMINAL)]),
    ];
    for (what, above) in cases {
        let client = named([actions()].into_iter().chain(above), &typed());
        assert!(matches!(client.identity, Identity::Process { process: 300 }), "{what}");
        assert_eq!(client.owner, Owner::Terminal, "{what}");
    }
}

#[test]
fn a_terminal_that_a_program_started_is_that_program_s() {
    let theirs = terminal(120);
    let made = [actions(), shell(), theirs, other(110, "/home/a/x"), terminal(TERMINAL)];
    is_one_process(&named(made, &typed()), 300, &Owner::Terminal);
    let on_its_own = [actions(), shell(), terminal(120), service(1, "/system/spark")];
    assert_eq!(refused(on_its_own, &typed()), Refused::NoOwner);
}

#[test]
fn a_script_is_the_program_that_reads_it() {
    let sh = other(310, "/system/commands/sh");
    let client = named([actions(), sh, shell(), terminal(TERMINAL)], &typed());
    is_one_process(&client, 310, &Owner::Terminal);
    let Client::Program { path, terminal, .. } = client.shown else { panic!("{client:?}") };
    assert_eq!((path.as_str(), terminal), ("/system/commands/sh", true));
}

#[test]
fn an_app_that_declared_itself_and_was_launched_is_itself() {
    let client = named([actions(), mail()].into_iter().chain(runner()), &declared());
    let app = AppKey { id: "org.example.mail".into(), key: "K".into() };
    assert_eq!(client.identity, Identity::App(app));
    assert_eq!(client.name, "Mail");
    assert!(client.identity.lasts());
}

#[test]
fn an_app_is_one_process_when_it_did_not_declare_or_a_program_started_it() {
    let cases = [
        ("it declared nothing", mail_runs(true, &[])),
        ("it declared another program", mail_runs(true, &[OTHER])),
        ("a program ran it, with its own arguments", mail_runs(false, &[MAIL])),
    ];
    for (what, known) in cases {
        let told = Told { app: Some(known), plugin: Some("Mail"), ..Told::default() };
        let client = named([actions(), mail()].into_iter().chain(runner()), &told);
        assert_eq!(client.identity, Identity::Process { process: APP }, "{what}");
        assert_eq!((client.owner, client.name.as_str()), (mails(), "Mail's client"), "{what}");
    }
}

#[test]
fn what_an_app_starts_is_one_process_of_the_app_s_whatever_file_it_runs() {
    // An app can run its declared program with a plug-in's arguments.
    for file in [OTHER, MAIL] {
        let started = runs(210, "/system/commands/git", file);
        let processes = [actions(), started, mail()].into_iter().chain(runner());
        is_one_process(&named(processes, &declared()), 210, &mails());
    }
}

#[test]
fn an_app_s_plug_in_is_apart_from_it_and_from_the_next_one() {
    let told = Told { plugin: Some("Web search"), ..declared() };
    let first = named([actions(), mail()].into_iter().chain(runner()), &told);
    let again = Process { number: 901, ..actions() };
    let second = named([again, mail()].into_iter().chain(runner()), &told);
    assert_eq!(first.name, "Web search in Mail");
    assert_eq!(first.identity.ends_with(), Some(900));
    assert_ne!(first.identity, second.identity);
    assert_eq!(first.owner, mails());
}

#[test]
fn a_program_in_an_app_run_from_a_terminal_is_the_app_s_and_not_the_terminal_s() {
    let app_first = [actions(), mail(), terminal(TERMINAL)];
    is_one_process(&named(app_first, &Told { typed: true, ..undeclared() }), APP, &mails());
    // A terminal in an app's sandbox would be the app's to drive.
    let inside = [actions(), shell(), terminal(120), mail()].into_iter().chain(runner());
    is_one_process(&named(inside, &Told { typed: true, ..undeclared() }), 300, &mails());
}

fn undeclared() -> Told {
    Told { app: Some(mail_runs(true, &[])), ..Told::default() }
}

#[test]
fn a_client_of_an_app_bundled_forgot_is_refused_and_told_what_to_do() {
    let processes = || [actions(), mail()].into_iter().chain(runner());
    assert_eq!(refused(processes(), &Told::default()), Refused::AppUnknown);
    assert_eq!(Refused::AppUnknown.to_string(), "Start the app again.");
}

#[test]
fn a_client_whose_starter_left_it_has_no_owner() {
    let init = service(1, "/system/spark");
    let detached = [actions(), other(320, "/home/a/agent"), init.clone()];
    assert_eq!(refused(detached, &typed()), Refused::NoOwner);
    let tmux = other(330, "/applications/tmux/programs/tmux");
    assert_eq!(refused([actions(), shell(), tmux, init], &typed()), Refused::NoOwner);
    let long = (0..31).map(|n| other(400 + n, "/home/a/x"));
    let report = Lineage { processes: [actions()].into_iter().chain(long).collect(), cut: true };
    assert_eq!(asked(&report, &typed()).0.unwrap_err(), Refused::NoOwner);
}

#[test]
fn only_actions_connects_and_only_for_its_own_account() {
    let theirs = Process { file: Some(OTHER), ..actions() };
    assert_eq!(refused([theirs, shell(), terminal(TERMINAL)], &typed()), Refused::NotCommand);
    let restored = Process { file: None, ..actions() };
    assert_eq!(refused([restored, shell()], &typed()), Refused::NotCommand);
    assert_eq!(refused([], &typed()), Refused::NotCommand);
    assert_eq!(refused([actions()], &typed()), Refused::NoOwner);
    let root = Process { user: 0, ..shell() };
    assert_eq!(refused([actions(), root, terminal(TERMINAL)], &typed()), Refused::OtherAccount);
    let another = Process { user: 1001, ..actions() };
    assert_eq!(refused([another, shell(), terminal(TERMINAL)], &typed()), Refused::OtherAccount);
}

#[test]
fn a_client_of_another_login_session_is_remote_whatever_started_it() {
    let kinds = [
        (LoginKind::Ssh, Over::Ssh),
        (LoginKind::Web, Over::Web),
        (LoginKind::Console, Over::Console),
        (LoginKind::Job, Over::Job),
        (LoginKind::Screen, Over::Other),
    ];
    for (kind, came) in kinds {
        let there = |process| Process { login: 77, login_kind: Some(kind), ..process };
        // The terminal is one of this session's, as a program that crossed
        // over would have it.
        let processes = [there(actions()), there(shell()), terminal(TERMINAL)];
        let (named, questions) = asked(&report(processes), &typed());
        let named = named.unwrap();
        is_one_process(&named, 300, &Owner::Remote);
        assert!(!named.local && named.app().is_none());
        assert_eq!(questions, [300], "it could be in an app");
        assert!(matches!(named.shown, Client::Remote { over, .. } if over == came), "{named:?}");
    }
}

#[test]
fn an_app_is_known_in_another_login_session_and_does_not_answer_there() {
    let there = |process| Process { login: 77, login_kind: Some(LoginKind::Ssh), ..process };
    let processes = || [there(actions()), there(mail())].into_iter().chain(runner().map(there));
    let client = named(processes(), &declared());
    is_one_process(&client, APP, &Owner::Remote);
    assert_eq!(client.app(), Some(&AppKey { id: "org.example.mail".into(), key: "K".into() }));
    // Nobody could say what it is held to.
    assert_eq!(refused(processes(), &Told::default()), Refused::AppUnknown);
    let local = named([actions(), mail()].into_iter().chain(runner()), &declared());
    assert_eq!(Owner::App(local.app().unwrap().clone()), mails());
    assert_eq!(named([actions(), shell(), terminal(TERMINAL)], &typed()).app(), None);
}

#[test]
fn nobody_is_local_when_the_desktop_s_session_is_unknown() {
    let lineage = report([actions(), shell(), terminal(TERMINAL)]);
    let terminal = App { id: "org.dukovo.terminal".into(), name: "Terminal".into() };
    let facts = Facts {
        command: ACTIONS,
        shell: SHELL,
        account: ME,
        account_name: "ops",
        session: 0,
        terminals: &[TERMINAL],
        terminal: &terminal,
        runs: &BTreeMap::from([(300, Known::NoApp)]),
        plugin: None,
        typed: true,
        manage: false,
        settings: None,
        authd: None,
        boxes: &BTreeMap::new(),
    };
    assert!(!name(&lineage, &facts).unwrap().local);
}

#[test]
fn a_page_of_settings_is_shown_the_log_only_where_nothing_of_the_person_s_had_a_hand_in_it() {
    let terminal_app = App { id: "org.dukovo.terminal".into(), name: "Terminal".into() };
    let (runs_now, boxes) = (BTreeMap::new(), BTreeMap::new());
    let facts = |session, settings| Facts {
        command: ACTIONS,
        shell: SHELL,
        account: ME,
        account_name: "ops",
        session,
        terminals: &[TERMINAL],
        terminal: &terminal_app,
        runs: &runs_now,
        plugin: None,
        typed: false,
        manage: true,
        settings,
        authd: Some(AUTHD_FILE),
        boxes: &boxes,
    };
    let here = facts(SCREEN, Some(SETTINGS));
    let settings = || runs(210, "/system/commands/settings", SETTINGS);
    let authd = || Process { file: Some(AUTHD_FILE), ..service(AUTHD, "/system/commands/authd") };
    let its = report([actions(), settings(), authd()]);
    assert!(is_settings(&its, &here));
    assert!(!is_settings(&its, &facts(0, Some(SETTINGS))), "the desktop's session is unknown");
    // An image without Settings: a file that is unknown is not the one looked for.
    let no_file = Process { file: None, ..settings() };
    assert!(!is_settings(&report([actions(), no_file, authd()]), &facts(SCREEN, None)));
    let far = |process: Process| Process { login: 77, ..process };
    let ran_before = |process: Process| Process { programs: 2, ..process };
    for (above, why) in [
        (vec![settings(), shell(), authd()], "a shell started it"),
        (vec![settings(), other(AUTHD, "/system/commands/authd")], "nothing of the system's did"),
        (vec![settings(), service(AUTHD, "/system/commands/authd")], "another service did"),
        (vec![other(210, "/system/commands/settings"), authd()], "another file of that name"),
        (vec![ran_before(settings()), authd()], "it ran another program before"),
        (vec![far(settings()), authd()], "it is in another sign-in"),
        (vec![shell(), settings(), authd()], "a program that it started asks"),
        (vec![settings()], "nobody says who started it"),
    ] {
        let lineage = report([actions()].into_iter().chain(above));
        assert!(!is_settings(&lineage, &here), "{why}");
    }
    let changed = report([ran_before(actions()), settings(), authd()]);
    assert!(!is_settings(&changed, &here));
}

#[test]
fn bundled_is_asked_from_the_client_up_to_the_first_that_the_system_started() {
    let sh = other(310, "/system/commands/sh");
    let above_the_app = [actions(), sh, mail()].into_iter().chain(runner());
    assert_eq!(asked(&report(above_the_app), &declared()).1, [310, APP]);
    let above_the_terminal = [actions(), shell(), terminal(TERMINAL), other(90, "/x")];
    assert_eq!(asked(&report(above_the_terminal), &typed()).1, [300]);
}

#[test]
fn actions_that_a_terminal_runs_itself_is_the_person_for_their_own_requests_alone() {
    let report = |command: Process| {
        let above = [terminal(TERMINAL)].into_iter().chain(runner());
        [command].into_iter().chain(above)
    };
    let manages = Told { manage: true, ..Told::default() };
    let person = named(report(actions()), &manages);
    assert_eq!(person.identity, Identity::Typed { shell: TERMINAL });
    assert_eq!(person.name, "What you type in Terminal window 1");

    let client = named(report(actions()), &Told::default());
    assert_eq!(client.identity, Identity::Process { process: TERMINAL });
    let ran_another = Process { programs: 2, ..actions() };
    let client = named(report(ran_another), &manages);
    assert_eq!(client.identity, Identity::Process { process: TERMINAL });
    // A terminal that the system did not start is no window of its own.
    let inner = [actions(), terminal(777), shell(), terminal(TERMINAL)];
    let client = named(inner.into_iter().chain(runner()), &manages);
    assert_eq!(client.identity, Identity::Process { process: 777 });
}

/// The process of `actions box`, which became the box's runner.
const BOXES: u64 = 400;

/// The box `Code` for `program`, which [`BOXES`] runs.
fn in_code(program: &[&str]) -> Told {
    let boxed = Boxed {
        name: "Code".into(),
        folders: vec![Folder { path: "/users/ada/Code".into(), write: true }],
        program: program.iter().map(|word| (*word).into()).collect(),
        internet: false,
    };
    Told { boxes: [(BOXES, boxed)].into(), ..typed() }
}

/// A client in the box, up to the terminal.
fn boxed(client: Process) -> [Process; 6] {
    let inner = other(410, "/system/commands/nukesh");
    let runner = other(BOXES, "/system/commands/bundle");
    [actions(), client, inner, runner, shell(), terminal(TERMINAL)]
}

#[test]
fn a_program_in_a_box_is_known_by_the_box() {
    let told = in_code(&["/users/ada/bin/agent", "--fast"]);
    let one = named(boxed(other(420, "/users/ada/x/Settings")), &told);
    assert_eq!(one.name, "agent in the box Code");
    assert_eq!(one.identity, Identity::Boxed(told.boxes[&BOXES].clone()));
    assert_eq!(one.owner, Owner::Terminal);
    assert!(one.local && one.identity.lasts() && one.identity.ends_with().is_none());
    let path = "/users/ada/x/Settings".into();
    let shown = Client::Boxed { program: "agent".into(), name: "Code".into(), path };
    assert_eq!(one.shown, shown);
    // Another process of the box can do all that the first can.
    let other = named(boxed(other(421, "/system/commands/python")), &told);
    assert_eq!(other.identity, one.identity);
}

#[test]
fn a_program_in_a_box_with_a_shell_is_called_by_its_file() {
    let one = named(boxed(other(420, "/users/ada/.box/agent")), &in_code(&[]));
    assert_eq!(one.name, "agent in the box Code");
}

#[test]
fn a_line_typed_in_a_box_is_not_the_person_s() {
    // The shell in the box is one that programs of the box can write to.
    let inner = Process { number: 410, ..shell() };
    let runner = other(BOXES, "/system/commands/bundle");
    let processes = [actions(), inner, runner, shell(), terminal(TERMINAL)];
    let one = named(processes, &in_code(&[]));
    assert!(matches!(one.identity, Identity::Boxed(_)), "{one:?}");
}

#[test]
fn a_box_that_changed_is_another_client() {
    let told = in_code(&["agent"]);
    let one = named(boxed(other(420, "/x/agent")), &told).identity;
    let mut internet = told;
    if let Some(boxed) = internet.boxes.get_mut(&BOXES) {
        boxed.internet = true;
    }
    assert_ne!(named(boxed(other(420, "/x/agent")), &internet).identity, one);
}

#[test]
fn a_program_beside_a_box_is_none_of_its_clients() {
    let told = Told { typed: false, ..in_code(&[]) };
    let beside = named([actions(), shell(), terminal(TERMINAL)], &told);
    is_one_process(&beside, 300, &Owner::Terminal);
}
