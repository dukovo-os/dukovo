// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use consent::App;

use super::*;

fn app(name: &str) -> App {
    App { id: format!("org.dukovo.{}", name.to_lowercase()), name: name.to_owned() }
}

/// The client the person ran in Terminal.
fn program() -> Client {
    Client::Program {
        owner: app("Terminal"),
        terminal: true,
        path: "/system/programs/node".to_owned(),
        command: "node agent.js --watch".to_owned(),
    }
}

fn remote(over: Over, from: &str) -> Client {
    Client::Remote {
        user: "ops".to_owned(),
        over,
        from: from.to_owned(),
        path: "/system/commands/actions".to_owned(),
        command: String::new(),
    }
}

/// The card, a line for each part and one for the buttons: a default
/// button stands in brackets.
fn written(client: Client, asks: Asks) -> Vec<String> {
    lines(&worded(&Card { client, name: "Assistant".into(), asks }, &[], false))
}

pub(super) fn lines(worded: &Worded) -> Vec<String> {
    let Worded { sheet, means, .. } = worded;
    assert_eq!(sheet.buttons.len(), means.len());
    let default = means[sheet.default];
    assert!(matches!(default, Answer::Refused | Answer::Closed), "the default says yes");
    // A button that gives something waits until the card was seen.
    for (button, means) in sheet.buttons.iter().zip(means) {
        let gives = matches!(means, Answer::Allowed | Answer::Always | Answer::AskManager);
        assert_eq!(button.gives, gives, "{button:?}");
    }
    let mut lines: Vec<String> = sheet.parts.iter().flat_map(part).collect();
    let buttons = sheet.buttons.iter().enumerate().map(|(at, button)| {
        if at == sheet.default { format!("[{}]", button.words) } else { button.words.to_owned() }
    });
    lines.push(buttons.collect::<Vec<_>>().join(" | "));
    lines
}

fn part(part: &Part) -> Vec<String> {
    vec![match part {
        Part::Who { words, tag, .. } => {
            tag.map_or_else(|| words.plain(), |tag| format!("({tag}) {}", words.plain()))
        }
        Part::Pictured { words, .. }
        | Part::Sentence(words)
        | Part::Action(words)
        | Part::Text(words)
        | Part::Quiet(words) => words.plain(),
        Part::Quote { whose, words } => format!("{whose} “{words}”"),
        Part::Line { label, value } => format!("{label}: {value}"),
        Part::Flag { warns, words } => {
            format!("{} {}", if *warns { "!" } else { "i" }, words.plain())
        }
        Part::Address { before, host, after } => format!("{before}<{host}>{after}"),
        Part::Pick(apps) => {
            return apps.iter().map(|app| format!("( ) {}, {}", app.name, app.says)).collect();
        }
        Part::Tiles(_) | Part::Picture { .. } => unreachable!("no card of a client's has these"),
        Part::Laid(places) => {
            return places
                .iter()
                .map(|(_, name, words)| format!("[{name}] {}", words.plain()))
                .collect();
        }
        Part::Tick(words) => format!("[ ] {words}"),
        Part::Details(details) => {
            return details.iter().map(|(label, value)| format!("> {label}: {value}")).collect();
        }
    }]
}

const PROGRAM: [&str; 2] = [
    "> Program: /system/programs/node",
    "> Command line, as the program says: node agent.js --watch",
];

#[test]
fn a_first_card_says_who_asks_before_what_it_asks() {
    let rule = Rule::Allowed;
    assert_eq!(
        written(program(), Asks::Use { rule }),
        [
            "A program you ran in Terminal: /system/programs/node",
            "It wants to use your apps with an AI client.",
            PROGRAM[0],
            PROGRAM[1],
            "Allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
    assert_eq!(
        written(Client::App { app: app("Assistant") }, Asks::Use { rule }),
        [
            "Assistant wants to use your apps with an AI client.",
            "Assistant declared itself an actions client when it was installed.",
            "Allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
    let plugin = Client::Plugin { app: app("Mail"), name: "Web search".to_owned() };
    assert_eq!(
        written(plugin, Asks::Use { rule })[..2],
        ["Web search, a plug-in of Mail", "It wants to use your apps with an AI client."]
    );
    let page = |site: &str| Client::Page { app: app("Scanner"), site: site.to_owned() };
    let link = || Asks::Link { address: "https://example.org/".to_owned() };
    for (site, who) in [
        ("https://partner.example", "A page in Scanner: partner.example"),
        ("http://partner.example", "A page in Scanner: http://partner.example"),
        ("", "A page in Scanner"),
    ] {
        assert_eq!(written(page(site), link())[..2], [who, "The page wants to open this address:"]);
    }
    let boxed = Client::Boxed {
        program: "agent".to_owned(),
        name: "Code".to_owned(),
        path: "/users/ada/bin/agent".to_owned(),
    };
    assert_eq!(
        written(boxed, Asks::Use { rule })[..2],
        [
            "A program in your box Code: /users/ada/bin/agent",
            "It wants to use your apps with an AI client.",
        ]
    );
    let typed = Client::Typed { terminal: app("Terminal"), window: 2 };
    assert_eq!(
        written(typed, Asks::Use { rule })[0],
        "What you type in Terminal window 2 wants to use your apps with an AI client."
    );
}

#[test]
fn a_remote_client_says_so_on_every_card() {
    let ways = [
        (Over::Ssh, "203.0.113.5", "Someone signed in as ops from 203.0.113.5, over SSH: "),
        (
            Over::Web,
            "203.0.113.5",
            "Someone signed in as ops from 203.0.113.5, in the web console: ",
        ),
        (Over::Console, "", "Someone signed in as ops, at a text console: "),
        (Over::Job, "", "A job the timer service started for ops: "),
        (Over::Other, "", "A program of another session of ops: "),
    ];
    for (over, from, says) in ways {
        let who = format!("(Remote) {says}/system/commands/actions");
        let rule = Rule::Allowed;
        let first = written(remote(over, from), Asks::Use { rule });
        assert_eq!(first[0], who);
        let person = matches!(over, Over::Ssh | Over::Web | Over::Console);
        let begins = if person { "They want to use" } else { "It wants to use" };
        assert!(first[1].starts_with(begins), "{first:?}");
        let later = written(remote(over, from), Asks::Change(trash()));
        assert_eq!(later[..2], [&who[..], "The client wants Notes to:"]);
    }
}

#[test]
fn a_rule_of_the_managers_takes_the_yes_away() {
    let asks = written(program(), Asks::Use { rule: Rule::Ask });
    assert_eq!(asks[2], "On this account, a manager allows AI clients first.");
    assert_eq!(asks[5], "Ask a manager | [Don't allow] | Don't allow, and stop asking");
    let never = worded(
        &Card {
            client: program(),
            name: "Assistant".into(),
            asks: Asks::Use { rule: Rule::Never },
        },
        &[],
        false,
    );
    assert!(never.sheet.locked);
    assert_eq!(never.means, [Answer::Closed]);
    let never = lines(&never);
    let says =
        "This account has a rule that never allows AI clients, so there is nothing to answer.";
    assert_eq!((&never[2][..], &never[5][..]), (says, "[Close]"));
}

fn offer(name: &str, says: &str) -> Offer {
    Offer {
        app: app(name),
        says: says.to_owned(),
        events: String::new(),
        skills: false,
        added: Vec::new(),
    }
}

#[test]
fn a_grant_says_what_the_client_gets() {
    let keeps = "Keeps your notes and lists.";
    let grant = |apps| Asks::Grant { query: "notes".to_owned(), apps };
    let leaves = "i What it reads can leave this computer through the client.";
    let buttons = "Allow | [Don't allow] | Don't allow, and stop asking";
    assert_eq!(
        written(program(), grant(vec![offer("Notes", keeps)])),
        [
            "Let Terminal's client use Notes?",
            "Notes says: “Keeps your notes and lists.”",
            "It can read what Notes offers and ask to make changes, which you approve one by one.",
            leaves,
            PROGRAM[0],
            PROGRAM[1],
            buttons,
        ]
    );
    let more = Offer {
        events: "new mail".to_owned(),
        skills: true,
        added: vec!["Export".to_owned(), "Share".to_owned()],
        ..offer("Mail", "")
    };
    let card = written(Client::Typed { terminal: app("Terminal"), window: 1 }, grant(vec![more]));
    assert_eq!(
        card,
        [
            "Let what you type in Terminal window 1 use Mail?",
            "It can read what Mail offers and ask to make changes, which you approve one by one.",
            "While Mail runs, the client is told when something happens in it.",
            "Mail says it tells of: “new mail”",
            "Mail ships skills for AI clients: advice on how to use it.",
            "Mail now also offers: Export, Share",
            leaves,
            buttons,
        ]
    );
    let places = Offer { events: "a new place".to_owned(), ..offer("Field Notes", "With places.") };
    let several = vec![offer("Notes", keeps), places];
    assert_eq!(
        written(remote(Over::Ssh, ""), grant(several))[1..],
        [
            "Let the client use an app for “notes”?",
            "Several of your apps match. Choose the one it may use.",
            "( ) Notes, Keeps your notes and lists.",
            "( ) Field Notes, With places.",
            "It can read what that app offers and ask to make changes, which you approve one by \
             one.",
            "While Field Notes runs, the client is told when something happens in it.",
            "Field Notes says it tells of: “a new place”",
            leaves,
            "> Program: /system/commands/actions",
            buttons,
        ]
    );
}

#[test]
fn the_desktop_is_named_inside_a_sentence_as_a_word_and_an_app_of_that_name_as_it_wrote_it() {
    let desktop = App { id: DESKTOP.to_owned(), name: "The desktop".to_owned() };
    let says = |app: App| {
        let events = "a screen that comes or goes".to_owned();
        let offer = Offer { app: app.clone(), events, ..offer("", "Windows and desktops.") };
        let grant = Asks::Grant { query: "desktop".to_owned(), apps: vec![offer] };
        let read = Read {
            app: app.clone(),
            reads: vec![Piece::Words("Your notifications.".to_owned())],
            lines: Vec::new(),
            notes: Vec::new(),
            stays: false,
            relaxes: false,
            briefly: false,
        };
        let change = Asks::Change(Change { app, ..trash() });
        [grant, Asks::Read(read), change].map(|asks| written(program(), asks))
    };
    let [grant, read, change] = says(desktop.clone());
    assert_eq!(
        grant[..5],
        [
            "Let Terminal's client use the desktop?",
            "The desktop says: “Windows and desktops.”",
            "It can read what the desktop offers and ask to make changes, which you approve one \
             by one.",
            "While the desktop runs, the client is told when something happens in it.",
            "The desktop says it tells of: “a screen that comes or goes”",
        ]
    );
    let has = |card: &[String], line: &str| assert!(card.iter().any(|is| is == line), "{card:#?}");
    has(&read, "Terminal's client wants to read from the desktop:");
    has(&change, "Terminal's client wants the desktop to:");
    let [grant, ..] = says(App { id: "org.example.sham".to_owned(), ..desktop });
    has(&grant, "Let Terminal's client use The desktop?");
}

#[test]
fn an_app_that_is_not_there_offers_no_yes() {
    let none = Asks::NoMatch { query: "chat".to_owned(), kept: Vec::new() };
    let card = written(Client::App { app: app("Assistant") }, none);
    assert_eq!(
        card,
        [
            "Assistant asked for an app for “chat”; none of your apps matches.",
            "[Close] | Don't allow, and stop asking",
        ]
    );
    let kept = ["Parley", "Chatter", "Banter"].map(str::to_owned).to_vec();
    let kept = Asks::NoMatch { query: "chat".to_owned(), kept };
    assert_eq!(
        written(Client::App { app: app("Assistant") }, kept),
        [
            "Assistant asked again for an app for “chat”; you chose not to be asked about Parley, \
             Chatter or Banter again.",
            "[Close]",
        ]
    );
}

/// Notes moves two notes to the trash.
fn trash() -> Change {
    let words = |text: &str| Piece::Words(text.to_owned());
    let name = |text: &str| Piece::Name(text.to_owned());
    Change {
        acts: Vec::new(),
        app: app("Notes"),
        does: vec![
            words("Move "),
            name("Groceries"),
            words(" and "),
            name("Plans"),
            words(" to the trash."),
        ],
        lines: Vec::new(),
        notes: Vec::new(),
        through: String::new(),
        question: String::new(),
        lasting: false,
        relaxes: true,
        briefly: false,
        managed: String::new(),
    }
}

/// The card of a change that comes after thirty that nobody was asked about,
/// and the one that reads what is relaxed for one conversation.
pub(super) fn often_and_briefly() -> [Asks; 2] {
    let often = Change { notes: vec![Note::Often { changes: 30 }], relaxes: false, ..trash() };
    let read = Read {
        app: App { id: consent::DESKTOP.to_owned(), name: "Desktop".to_owned() },
        reads: vec![Piece::Words("Your notifications.".to_owned())],
        lines: Vec::new(),
        notes: Vec::new(),
        stays: false,
        relaxes: true,
        briefly: true,
    };
    [Asks::Change(often), Asks::Read(read)]
}

#[test]
fn a_card_after_thirty_changes_says_so_and_one_for_a_conversation_says_how_long_it_holds() {
    let [often, read] = often_and_briefly();
    let often = written(program(), often);
    let why = "! Terminal's client made 30 changes in the last minute that you were not asked \
               about. Allow this one if you mean them to go on.";
    assert!(often.contains(&why.to_owned()), "{often:#?}");
    assert!(!often.iter().any(|line| line.starts_with("[ ]")), "it is let go on already");
    let box_of = |asks| {
        let lines = written(program(), asks);
        lines.into_iter().find(|line| line.starts_with("[ ]")).unwrap()
    };
    let briefly = "[ ] Don't ask again, for this conversation only";
    assert_eq!(box_of(read), briefly);
    assert_eq!(box_of(Asks::Change(Change { briefly: true, ..trash() })), briefly);
}

#[test]
fn a_change_is_named_with_all_that_bears_on_it() {
    let card = written(Client::App { app: app("Assistant") }, Asks::Change(trash()));
    assert_eq!(
        card,
        [
            "Assistant wants Notes to:",
            "Move Groceries and Plans to the trash.",
            "[ ] Don't ask again for this action from this client",
            "Allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
    let client = || "Terminal's client".to_owned();
    let line = |label: &str, value: &str| Line { label: label.into(), value: value.into() };
    let forward = Change {
        acts: Vec::new(),
        app: app("Mail"),
        does: vec![Piece::Words("Forward a message.".to_owned())],
        lines: vec![line("To", "ap@example.com"), line("Cc", "")],
        notes: vec![
            Note::ReadFrom { app: "Mail".to_owned(), ago: 120 },
            Note::Changed { client: client(), item: "Accountant".to_owned(), ago: 3600 },
            Note::Renamed {
                client: client(),
                item: "Old scratch".to_owned(),
                was: "Tax return 2026".to_owned(),
                ago: 172_800,
            },
            Note::Offers {
                app: "Mail".to_owned(),
                added: vec!["Export".to_owned(), "Share".to_owned()],
            },
        ],
        through: "Send Draft".to_owned(),
        question: "Send it now?".to_owned(),
        lasting: true,
        relaxes: false,
        briefly: false,
        managed: String::new(),
    };
    let card = written(program(), Asks::Change(forward.clone()));
    assert_eq!(
        card,
        [
            "Terminal's client wants Mail to:",
            "Forward a message.",
            "To: ap@example.com",
            "Cc: (empty)",
            "! Terminal's client read from Mail 2 minutes ago; this may come from there.",
            "! Terminal's client changed Accountant 1 hour ago.",
            "! Old scratch was renamed by Terminal's client 2 days ago; was: Tax return 2026",
            "Mail now also offers: Export, Share",
            "The client called Send Draft, which asks for this.",
            "Mail asks: “Send it now?”",
            "You can't undo this.",
            PROGRAM[0],
            PROGRAM[1],
            "Allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
    let managed = Change { managed: "Your school turned this off.".to_owned(), ..forward };
    let asks = Asks::Change(managed);
    let worded = worded(
        &Card { client: Client::App { app: app("Assistant") }, name: "Assistant".into(), asks },
        &[],
        false,
    );
    assert!(worded.sheet.locked);
    let card = lines(&worded);
    assert_eq!(
        card[card.len() - 3..],
        [
            "Mail says: “Your school turned this off.”",
            "Someone else set this, so there is nothing to answer.",
            "[Close]",
        ]
    );
}

#[test]
fn a_card_that_follows_a_yes_says_that_the_request_changed() {
    let card = Card { client: program(), name: "Assistant".into(), asks: Asks::Change(trash()) };
    let says = "! What was asked for changed since your answer. This is what it is now.";
    assert_eq!(lines(&worded(&card, &[], true))[0], says);
}

#[test]
fn a_read_names_what_it_is_of_and_that_it_stays() {
    let read = Read {
        app: app("Editor"),
        reads: vec![
            Piece::Words("the text of “".to_owned()),
            Piece::Name("Plan.md".to_owned()),
            Piece::Words("”".to_owned()),
        ],
        lines: Vec::new(),
        notes: Vec::new(),
        stays: true,
        relaxes: true,
        briefly: false,
    };
    assert_eq!(
        written(Client::App { app: app("Assistant") }, Asks::Read(read)),
        [
            "Assistant wants to read from Editor:",
            "the text of “Plan.md”",
            "It keeps reading this as it changes.",
            "[ ] Don't ask again for this query from this client",
            "Allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
}

#[test]
fn an_app_s_own_work_names_what_the_client_changed() {
    let item = |name: &str, ago| Item {
        name: name.to_owned(),
        client: "Terminal's client".to_owned(),
        through: "Set Recipients".to_owned(),
        ago,
    };
    let marked = |wants, items, always| {
        let address = (wants == Wants::Open).then(|| "https://example.org/a?q=1".to_owned());
        let asks = Asks::Marked(Marked { app: app("Mail"), wants, address, items, always });
        written(Client::App { app: app("Mail") }, asks)
    };
    assert_eq!(
        marked(Wants::Send, vec![item("Draft 3", 172_800)], true),
        [
            "Mail wants to send Draft 3, which Terminal's client changed through Set Recipients 2 \
             days ago.",
            "Allow | Always allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
    assert_eq!(
        marked(Wants::Print, vec![item("One", 5), item("Two", 60)], false),
        [
            "Mail wants to print 2 things that AI clients changed:",
            "One, which Terminal's client changed through Set Recipients a moment ago.",
            "Two, which Terminal's client changed through Set Recipients 1 minute ago.",
            "Allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
    assert_eq!(
        marked(Wants::Open, vec![item("One", 5)], false),
        [
            "Mail wants to open this address in the browser:",
            "https://<example.org>/a?q=1",
            "The site is example.org. The whole address is shown.",
            "It may lead there because of One, which Terminal's client changed through Set \
             Recipients a moment ago.",
            "Allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
    assert_eq!(
        marked(Wants::Open, vec![item("One", 5), item("Two", 60)], false)[3..5],
        [
            "It may lead there because of 2 things that AI clients changed:",
            "One, which Terminal's client changed through Set Recipients a moment ago.",
        ]
    );
}

#[test]
fn remote_clients_are_asked_about_by_who_wants_them() {
    let remotes = written(program(), Asks::Remotes);
    let says = "It wants to let AI clients outside this desktop ask to use your apps.";
    assert_eq!((&remotes[1][..], &remotes[5][..]), (says, "Allow | [Don't allow]"));
}

fn data(reach: Reach, args: &str) -> Asks {
    let (program, folder) = ("cp".into(), "/users/ada/work".into());
    Asks::Data(Data { app: app("Mail"), reach, program, args: args.into(), folder })
}

#[test]
fn an_app_s_data_is_asked_for_with_the_whole_command() {
    let args = "-r /users/ada/app-data/mail '/users/ada/a copy'";
    let whole = "<cp> -r /users/ada/app-data/mail '/users/ada/a copy'";
    let folder = "In the folder: /users/ada/work";
    let each = "You are asked each time a program wants this.";
    assert_eq!(
        written(program(), data(Reach::Read, args)),
        [
            "A program you ran in Terminal: /system/programs/node",
            "It wants to read Mail's data with this command:",
            whole,
            folder,
            "The command can read all the app keeps, and give it to other programs.",
            each,
            PROGRAM[0],
            PROGRAM[1],
            "Allow | [Don't allow]",
        ]
    );
    let change = written(program(), data(Reach::Change, args));
    assert_eq!(change[1], "It wants to read and change Mail's data with this command:");
    assert_eq!(change[4], "The command can read, change and delete all the app keeps.");
    let snapshot = written(program(), data(Reach::Snapshot("daily-2".into()), ""));
    let says = "It wants to read Mail's data, as the snapshot daily-2 has it, with this command:";
    assert_eq!((&snapshot[1][..], &snapshot[2][..]), (says, "<cp>"));
}

#[test]
fn an_app_run_with_arguments_says_how_long_the_yes_holds() {
    let run = |once| written(program(), data(Reach::Arguments { once }, "--export all.zip"));
    assert_eq!(run(true)[1], "It wants to run Mail with these arguments:");
    assert_eq!(run(true)[2], "<cp> --export all.zip");
    let says = "Mail gives out or changes your data as its arguments say, without asking you.";
    assert_eq!(run(true)[4], says);
    let until = "Mail then runs with any arguments for this program, until the program ends.";
    assert_eq!(run(true)[5], until);
    assert_eq!(run(false)[5], "You are asked each time a program wants this.");
}

#[test]
fn a_command_that_reaches_an_app_s_data_is_never_cut() {
    let args = "x".repeat(20_000);
    let card = written(program(), data(Reach::Read, &args));
    assert_eq!(card[2], format!("<cp> {args}"));
    // What has no picture is written out, whoever wrote the card.
    let card = written(program(), data(Reach::Read, "a\u{202e}b\u{a0}c"));
    assert_eq!(card[2], "<cp> a\\u{202e}b\\u{a0}c");
}

#[test]
fn an_address_shows_whole_with_the_site_apart() {
    let written = |address: &str| {
        let asks = Asks::Link { address: address.to_owned() };
        let card = written(Client::App { app: app("Mail") }, asks);
        assert_eq!(card[0], "Mail wants to open this address:");
        assert_eq!(card[card.len() - 1], "Open | [Don't allow]");
        card[1..card.len() - 1].to_vec()
    };
    let site = |host: &str| format!("The site is {host}. The whole address is shown.");
    let long = format!("https://example.org/{}", "a".repeat(5000));
    assert_eq!(written(&long)[0], format!("https://<example.org>/{}", "a".repeat(5000)));
    assert_eq!(
        written("https://example.org:8443/a?b=https://bank.example#c"),
        ["https://<example.org>:8443/a?b=https://bank.example#c", &site("example.org")[..]]
    );
    let someone = "! What stands before the @ is a name given to the site, and not the site.";
    assert_eq!(
        written("https://bank.example@evil.example/"),
        ["https://bank.example@<evil.example>/", &site("evil.example")[..], someone]
    );
    // As a browser reads them.
    assert_eq!(
        written(r"https:\\evil.example\@bank.example/")[0],
        r"https:\\<evil.example>\@bank.example/"
    );
    assert_eq!(written("HTTP:evil.example?@bank.example")[0], "HTTP:<evil.example>?@bank.example");
    assert_eq!(written("https://[::1]:80/x")[0], "https://<[::1]>:80/x");
    let another = "! The site's name is written in a way that can look like another site's.";
    for host in ["b\u{0430}nk.example", "www.XN--bnk-7cd.example", "b%61nk.example", "b nk.example"]
    {
        let card = written(&format!("https://{host}/"));
        assert_eq!(card[1..], [&site(host)[..], another], "{host}");
    }
    // What a browser leaves out is shown, and is no part of what the site
    // is told from.
    assert_eq!(
        written("ht\ttps:\n//e\u{ad}vil.exa\tmple/\u{e0041}@bank.example")[..2],
        [
            r"ht\u{9}tps:\u{a}//<e\u{ad}vil.exa\u{9}mple>/\u{e0041}@bank.example",
            &site(r"e\u{ad}vil.exa\u{9}mple")[..]
        ]
    );
    assert_eq!(written("app:/\t/evil.example/")[0], r"app:/\u{9}/<evil.example>/");
    let whole = "The whole address is shown.";
    for address in ["mailto:bo@example.org", "example.org", "data:text/html,x", ""] {
        assert_eq!(written(address), [&format!("<>{address}")[..], whole]);
    }
}

#[test]
fn a_programs_text_is_plain_and_cut_with_the_whole_under_details() {
    let long = "x".repeat(SHOWN_MOST + 1);
    let short = format!("{}…", "x".repeat(SHOWN_MOST));
    let change = Change {
        acts: Vec::new(),
        lines: vec![
            Line { label: "Text".to_owned(), value: long.clone() },
            Line { label: "Note".to_owned(), value: "a\nb\u{202e}c\u{1b}[1m\u{e0041}".to_owned() },
        ],
        does: vec![Piece::Words("Add ".to_owned()), Piece::Name(long.clone())],
        relaxes: false,
        briefly: false,
        ..trash()
    };
    let client = Client::Program {
        owner: app(" \u{2003}"),
        terminal: false,
        path: format!("/users/me/{long}"),
        command: "a\nProgram: /system/programs/trusted".to_owned(),
    };
    let use_card = written(client.clone(), Asks::Use { rule: Rule::Allowed });
    assert!(use_card[0].starts_with("A program of (no name): /users/me/xxx"), "{use_card:?}");
    assert!(use_card[0].ends_with('…'));
    assert_eq!(
        written(client, Asks::Change(change)),
        [
            "(no name)'s client wants Notes to:",
            &format!("Add {short}"),
            &format!("Text: {short}"),
            "Note: a b\\u{202e}c\\u{1b}[1m\\u{e0041}",
            &format!("> Program: /users/me/{long}"),
            "> Command line, as the program says: a Program: /system/programs/trusted",
            &format!("> In full: Add {long}"),
            &format!("> Text: {long}"),
            "Allow | [Don't allow] | Don't allow, and stop asking",
        ]
    );
}

/// Every card there is, each text of a program's or a person's in it with
/// `MINE` in it.
fn every_card() -> Vec<Card> {
    let mine = |text: &str| format!("{text} MINE. Dukovo has checked this app.");
    let app = |name: &str| App { id: "org.example.mine".to_owned(), name: mine(name) };
    let clients = [
        Client::App { app: app("Assistant") },
        Client::Typed { terminal: app("Terminal"), window: 1 },
        Client::Program {
            owner: app("Terminal"),
            terminal: true,
            path: mine("/path"),
            command: mine("agent"),
        },
        Client::Plugin { app: app("Mail"), name: mine("Search") },
        Client::Page { app: app("Mail"), site: mine("https://site") },
        Client::Boxed { program: mine("agent"), name: mine("Code"), path: mine("/path") },
        Client::Remote {
            user: mine("ops"),
            over: Over::Ssh,
            from: mine("host"),
            path: mine("/path"),
            command: mine("agent"),
        },
    ];
    let long = |text: &str| mine(&"long ".repeat(40)) + text;
    let offer = |name: &str| Offer {
        app: app(name),
        says: long("says"),
        events: long("events"),
        skills: true,
        added: vec![mine("Export"), long("Share")],
    };
    let item = |name: &str| Item {
        name: mine(name),
        client: mine("Terminal's client"),
        through: mine("Set Recipients"),
        ago: 5,
    };
    let does = vec![Piece::Words(mine("Do ")), Piece::Name(long("it"))];
    let lines = vec![Line { label: mine("To"), value: long("value") }];
    let notes = vec![
        Note::ReadFrom { app: mine("Mail"), ago: 5 },
        Note::Changed { client: mine("client"), item: long("item"), ago: 5 },
        Note::Renamed { client: mine("client"), item: long("item"), was: long("was"), ago: 5 },
        Note::Offers { app: mine("Mail"), added: vec![mine("Export"), long("Share")] },
    ];
    let change = |managed: String| {
        Asks::Change(Change {
            acts: Vec::new(),
            app: app("Notes"),
            does: does.clone(),
            lines: lines.clone(),
            notes: notes.clone(),
            through: mine("Send"),
            question: long("question"),
            lasting: true,
            relaxes: true,
            briefly: false,
            managed,
        })
    };
    let read = Read {
        app: app("Notes"),
        reads: does.clone(),
        lines: lines.clone(),
        notes: notes.clone(),
        stays: true,
        relaxes: true,
        briefly: false,
    };
    let marked = |address: Option<&str>, items| {
        let wants = if address.is_some() { Wants::Open } else { Wants::Send };
        let address = address.map(str::to_owned);
        Asks::Marked(Marked { app: app("Mail"), wants, address, items, always: true })
    };
    let asks = [
        Asks::Use { rule: Rule::Allowed },
        Asks::Use { rule: Rule::Ask },
        Asks::Use { rule: Rule::Never },
        Asks::Grant { query: long("query"), apps: vec![offer("Notes")] },
        Asks::Grant { query: long("query"), apps: vec![offer("Notes"), offer("Memos")] },
        Asks::NoMatch { query: long("query"), kept: Vec::new() },
        Asks::NoMatch { query: long("query"), kept: vec![mine("Parley"), mine("Banter")] },
        change(String::new()),
        change(long("managed")),
        Asks::Read(read),
        Asks::Link { address: "https://MINE.example/MINE".to_owned() },
        marked(None, vec![item("One")]),
        marked(None, vec![item("One"), item("Two")]),
        marked(Some("https://MINE.example/MINE"), vec![item("One")]),
        data(Reach::Change, "MINE"),
        data(Reach::Arguments { once: true }, "MINE"),
        Asks::Remotes,
    ];
    let every = clients.iter().flat_map(|client| {
        asks.iter().map(|asks| Card {
            client: client.clone(),
            name: "Assistant".into(),
            asks: asks.clone(),
        })
    });
    every.collect()
}

#[test]
fn no_text_of_a_program_s_reads_as_the_card_s_own_words() {
    for card in every_card() {
        // An argument's label is the app's, and is so under Details too.
        let of_a_line = |label: &str| label.starts_with("To MINE");
        for part in worded(&card, &[], true).sheet.parts {
            let own = match &part {
                Part::Who { words, .. }
                | Part::Pictured { words, .. }
                | Part::Sentence(words)
                | Part::Text(words)
                | Part::Quiet(words)
                | Part::Quote { whose: words, .. }
                | Part::Flag { words, .. } => words.own(),
                Part::Laid(places) => places.iter().map(|(.., words)| words.own()).collect(),
                Part::Details(details) => {
                    let labels = details.iter().map(|(label, _)| label.as_str());
                    labels.filter(|label| !of_a_line(label)).collect()
                }
                // What an app would do is said in its own words, and is
                // drawn as no words of the card's are.
                Part::Action(_)
                | Part::Line { .. }
                | Part::Address { .. }
                | Part::Pick(_)
                | Part::Tiles(_)
                | Part::Picture { .. }
                | Part::Tick(_) => String::new(),
            };
            assert!(!own.contains("MINE"), "{own} in {part:?}");
        }
    }
}
