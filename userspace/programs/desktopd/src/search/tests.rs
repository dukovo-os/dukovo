// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::time::{Duration, Instant};

use launchers::{Launcher, Task};

use super::*;
use crate::settings_pages::{Page, Row};

const NOW: u64 = 1_800_000_000;

/// The apps of a made-up machine: ID, name, keywords.
const APPS: &[(&str, &str, &str)] = &[
    ("terminal", "Terminal", "shell,console,command line"),
    ("help", "Help", "manual,man pages"),
    ("logs", "Logs", "journal,messages"),
    ("files/main", "Files", "folders,explorer"),
    ("monitor/main", "System monitor", "processes,task manager,cpu"),
    ("settings/main", "Settings", "preferences,control panel"),
    ("editor/main", "Text editor", "notepad,write"),
    ("calc/main", "Calculator", "math"),
    ("calendar/main", "Calendar", "dates,appointments"),
    ("clock/main", "Clocks", "alarm,timer,stopwatch"),
    ("weather/main", "Weather", "forecast,rain"),
    ("maps/main", "Maps", "navigation"),
    ("camera/main", "Camera", "webcam,photo"),
    ("photos/main", "Photos", "pictures,gallery"),
    ("music/main", "Music", "audio,player,songs"),
    ("video/main", "Videos", "movies,player"),
    ("mail/main", "Mail", "email,inbox"),
    ("chat/main", "Chat", "messenger,talk"),
    ("web/main", "Web browser", "internet,www"),
    ("paint/main", "Paint", "draw,sketch"),
    ("pdf/main", "Document viewer", "pdf,reader"),
    ("archive/main", "Archive manager", "zip,tar,compress"),
    ("disks/main", "Disk usage", "space,storage"),
    ("backup/main", "Backups", "restore,snapshot"),
    ("printers/main", "Printers", "print,scan"),
    ("net/main", "Network", "wifi,ethernet"),
    ("fonts/main", "Fonts", "typeface"),
    ("chars/main", "Character map", "unicode,emoji,symbols"),
    ("shot/main", "Screenshot", "capture,snip"),
    ("record/main", "Screen recorder", "capture,video"),
    ("notes/main", "Notes", "sticky,memo"),
    ("todo/main", "To do", "tasks,checklist"),
    ("contacts/main", "Contacts", "address book,people"),
    ("vault/main", "Password vault", "keys,secrets"),
    ("vm/main", "Virtual machines", "hypervisor,qemu"),
    ("containers/main", "Containers", "podman,docker"),
    ("code/main", "Code studio", "programming,ide"),
    ("sql/main", "Database browser", "sqlite"),
    ("hex/main", "Hex viewer", "binary,bytes"),
    ("diff/main", "Compare files", "diff,merge"),
    ("mosaic/main", "Mine Mosaic", "mines,puzzle,game"),
    ("suits/main", "Four Suits", "cards,solitaire,game"),
    ("meander/main", "Meander", "snake,game"),
    ("rubble/main", "Rubble Rush", "blocks,game"),
    ("zappers/main", "Sky Zappers", "arcade,game"),
    ("chess/main", "Chess", "board,game"),
    ("de.editeur/main", "Éditeur d’images", "retouche,photo"),
    ("de.uebersicht/main", "Übersicht", "dashboard"),
    ("de.woerter/main", "Wörterbuch", "dictionary,sprache"),
    ("de.strassen/main", "Straßenkarte", "route"),
    ("es.musica/main", "Grabación de sonido", "micrófono,grabadora"),
    ("pl.lodz/main", "Łódź tramwaje", "transport"),
    ("cz.pocasi/main", "Počasí", "předpověď"),
    ("el.odos/main", "Οδηγός πόλης", "χάρτης"),
    ("ru.slovar/main", "Словарь", "перевод"),
    ("jp.jisho/main", "辞書 ノート", "jisho"),
    ("tr.ilac/main", "İlaç takibi", "sağlık"),
    ("da.broed/main", "Brødbager", "opskrifter"),
    ("office/writer", "Writer", "word,documents"),
    ("office/sheets", "Spreadsheets", "tables,excel"),
    ("office/slides", "Slide shows", "presentation"),
    ("tweak/main", "Tweaks", "advanced,appearance"),
];

fn launcher((id, name, keywords): (&str, &str, &str)) -> Launcher {
    let task = |id: &str, name: &str| Task { id: id.into(), name: name.into() };
    let tasks = match id {
        "web/main" => vec![task("private", "New private window")],
        "editor/main" => vec![task("new", "New document")],
        "clock/main" => vec![task("timer", "Start a timer")],
        ATLAS => vec![task("trash", "Trash"), task("here", "Files of this folder")],
        _ => Vec::new(),
    };
    Launcher {
        id: id.into(),
        name: name.into(),
        keywords: keywords.split(',').map(Into::into).collect(),
        listed: true,
        tasks,
        ..Launcher::default()
    }
}

fn index(apps: &[Launcher]) -> Index {
    let language = Language::new("en-US");
    let system: Vec<_> = apps
        .iter()
        .filter(|l| !l.id.contains('/'))
        .map(|l| launchers::System {
            launcher: l.clone(),
            program: "/system/commands/log".into(),
            arguments: Vec::new(),
            task_arguments: std::collections::BTreeMap::new(),
            pages: Vec::new(),
            links: None,
            app: None,
            starts: true,
            administrator: Vec::new(),
        })
        .collect();
    Index::new(&Apps::join(apps, &system, &[], &language), &language)
}

fn made_up() -> Index {
    index(&APPS.iter().map(|&app| launcher(app)).collect::<Vec<_>>())
}

fn usage(name: &str) -> Usage {
    Usage::load(crate::scratch::folder(name).join("usage.json")).0
}

fn windows() -> Vec<Window> {
    let window = |id, title: &str, app: &str| Window { id, title: title.into(), app: app.into() };
    vec![
        window(1, "budget.sheet - Spreadsheets", "Spreadsheets"),
        window(2, "alice@desk: ~/src", "Terminal"),
        window(3, "Quarterly report", "Writer"),
    ]
}

fn key(target: &Target) -> String {
    match target {
        Target::App(id) => id.clone(),
        Target::Task { app, task } => format!("{app}#{task}"),
        Target::Window(id) => format!("window:{id}"),
        Target::Action(action) => action.id().into(),
        Target::Run(line) => line.clone(),
        Target::Sum(value) => format!("={value}"),
        Target::Setting(page) => format!("setting:{page}"),
        Target::File(path) => format!("file:{path}"),
        Target::AllFiles(typed) => format!("files:{typed}"),
    }
}

/// What a view shows first.
fn first(results: &Results) -> String {
    let hit = results.sum.as_ref().or(results.best.as_ref());
    hit.map_or_else(|| "nothing".into(), |hit| key(&hit.target))
}

#[test]
fn sixty_queries_have_their_one_right_answer() {
    const QUERIES: [(&str, &str); 60] = [
        ("term", "terminal"),
        ("TERMINAL", "terminal"),
        ("shell", "terminal"),
        ("line command", "terminal"),
        ("cl", "clock/main"),
        ("sm", "monitor/main"),
        ("mon sys", "monitor/main"),
        ("task man", "monitor/main"),
        ("onitor", "monitor/main"),
        ("set", "settings/main"),
        ("control pan", "settings/main"),
        ("notepad", "editor/main"),
        ("txt", "nothing"),
        ("calc", "calc/main"),
        ("calendr", "calendar/main"),
        ("claendar", "calendar/main"),
        ("wether", "weather/main"),
        ("forecats", "weather/main"),
        ("maps", "maps/main"),
        ("webcam", "camera/main"),
        ("gallery", "photos/main"),
        ("songs", "music/main"),
        ("email", "mail/main"),
        ("browser web", "web/main"),
        ("private", "web/main#private"),
        ("new doc", "editor/main#new"),
        ("timer start", "clock/main#timer"),
        ("pdf", "pdf/main"),
        ("zip", "archive/main"),
        ("du", "disks/main"),
        ("emoji", "chars/main"),
        ("screen rec", "record/main"),
        ("snip", "shot/main"),
        ("td", "todo/main"),
        ("address book", "contacts/main"),
        ("password", "vault/main"),
        ("docker", "containers/main"),
        ("ide", "code/main"),
        ("mines", "mosaic/main"),
        ("solitaire", "suits/main"),
        ("rr", "rubble/main"),
        ("editeur", "de.editeur/main"),
        ("ubersicht", "de.uebersicht/main"),
        ("worter", "de.woerter/main"),
        ("strassen", "de.strassen/main"),
        ("grabacion", "es.musica/main"),
        ("lodz", "pl.lodz/main"),
        ("pocasi", "cz.pocasi/main"),
        ("οδηγοσ", "el.odos/main"),
        ("СЛОВ", "ru.slovar/main"),
        ("辞書", "jp.jisho/main"),
        ("ｊｉｓｈｏ", "jp.jisho/main"),
        ("ilac", "tr.ilac/main"),
        ("brodbager", "da.broed/main"),
        ("budget", "window:1"),
        ("quarterly", "window:3"),
        ("reboot", "action:restart"),
        ("log out", "action:sign-out"),
        ("shut", "action:shut-down"),
        ("18*24", "=432"),
    ];
    let (index, usage, windows) = (made_up(), usage("sixty"), windows());
    let wrong: Vec<_> = QUERIES
        .iter()
        .filter_map(|&(query, answer)| {
            let got = first(&index.search(query, &windows, &usage, NOW, '.'));
            (got != answer).then_some((query, answer, got))
        })
        .collect();
    assert!(wrong.is_empty(), "(query, wanted, got): {wrong:?}");
}

fn names(hits: &[Hit]) -> Vec<&str> {
    hits.iter().map(|hit| hit.name.as_str()).collect()
}

#[test]
fn the_kind_of_match_orders_before_use_and_use_before_the_name() {
    let apps = [
        launcher(("a/x", "Bravo pad", "")),
        launcher(("b/x", "Alpha pad", "")),
        launcher(("c/x", "Keypad", "")),
        launcher(("d/x", "Pax", "")),
    ];
    let index = index(&apps);
    let mut usage = usage("order");
    let order = |usage: &Usage, query: &str| {
        let results = index.search(query, &[], usage, NOW, '.');
        let mut all = vec![results.best.unwrap().name];
        all.extend(results.apps.into_iter().map(|hit| hit.name));
        all
    };
    assert_eq!(order(&usage, "pad"), ["Alpha pad", "Bravo pad", "Keypad"]);
    // Use never lifts a match inside a word over one at a start.
    usage.opened("c/x", "", NOW);
    usage.opened("c/x", "", NOW);
    usage.opened("a/x", "", NOW);
    assert_eq!(order(&usage, "pad"), ["Bravo pad", "Alpha pad", "Keypad"]);
    // Opened after this text before use at all.
    usage.opened("b/x", &index.typed(" PAD "), NOW);
    usage.opened("a/x", "", NOW);
    assert_eq!(order(&usage, "pad"), ["Alpha pad", "Bravo pad", "Keypad"]);
}

#[test]
fn what_is_called_just_what_was_typed_comes_before_what_begins_with_it() {
    let mut runner = launcher(("a/runner", "Runner", ""));
    runner.tasks = vec![launchers::Task { id: "work".into(), name: "Running work".into() }];
    let index = index(&[runner]);
    let mut usage = usage("whole");
    let first = |usage: &Usage| first(&index.search("run", &[], usage, NOW, '.'));
    // The action, though apps come before actions.
    assert_eq!(first(&usage), "action:run");
    // But what the person opens by that text is what they mean by it.
    usage.opened("a/runner", "run", NOW);
    assert_eq!(first(&usage), "a/runner");
}

#[test]
fn equal_names_are_ordered_by_id_whatever_order_the_apps_came_in() {
    let apps = [launcher(("b/x", "Same", "")), launcher(("a/x", "Same", ""))];
    let results = index(&apps).search("same", &[], &usage("ties"), NOW, '.');
    assert_eq!(results.best.unwrap().target, Target::App("a/x".into()));
    assert_eq!(results.apps[0].target, Target::App("b/x".into()));
}

#[test]
fn results_come_in_groups_and_the_best_is_in_none() {
    let results = made_up().search("spread", &windows(), &usage("groups"), NOW, '.');
    assert_eq!(results.best.unwrap().name, "Spreadsheets");
    assert!(!names(&results.apps).contains(&"Spreadsheets"));
    assert_eq!(names(&results.windows), ["budget.sheet - Spreadsheets"]);
    assert_eq!(names(&results.actions), [""; 0]);
    let none = made_up().search("  ", &windows(), &usage("groups"), NOW, '.');
    assert_eq!(none, Results::default());
}

#[test]
fn the_letters_that_matched_are_marked_in_the_name() {
    let index = made_up();
    let usage = usage("matched");
    let matched = |query: &str| {
        let hit = index.search(query, &[], &usage, NOW, '.').best.unwrap();
        let marked: Vec<&str> = hit.matched.iter().map(|r| &hit.name[r.clone()]).collect();
        (marked.join("|"), hit.kind)
    };
    assert_eq!(matched("sm"), ("S|m".into(), Kind::Start));
    assert_eq!(matched("system mon"), ("System|mon".into(), Kind::Start));
    assert_eq!(matched("editor"), ("editor".into(), Kind::Start));
    assert_eq!(matched("ubers"), ("Übers".into(), Kind::Start));
    assert_eq!(matched("strass"), ("Straß".into(), Kind::Start));
    assert_eq!(matched("onitor"), ("onitor".into(), Kind::Inside));
    assert_eq!(matched("calxu"), ("Calcu".into(), Kind::Near));
    // A match by a keyword marks nothing.
    assert_eq!(matched("journal"), (String::new(), Kind::Start));
}

#[test]
fn a_short_word_may_miss_or_swap_a_letter_and_a_longer_one_have_one_wrong() {
    let typed =
        |t: &str, w: &str| near(&t.chars().collect::<Vec<_>>(), &w.chars().collect::<Vec<_>>());
    assert_eq!(typed("tarm", "terminal"), None);
    assert_eq!(typed("lake", "lately"), None);
    assert_eq!(typed("tarmi", "terminal"), Some(5));
    assert_eq!(typed("trem", "terminal"), Some(4));
    assert_eq!(typed("trmi", "terminal"), Some(5));
    assert_eq!(typed("term", "ter"), None);
    assert_eq!(typed("termx", "term"), None);
    assert_eq!(typed("tabm", "terminal"), None);
    let index = made_up();
    let usage = usage("near");
    assert_eq!(first(&index.search("chss", &[], &usage, NOW, '.')), "chess/main");
    assert_eq!(first(&index.search("chx", &[], &usage, NOW, '.')), "nothing");
}

#[test]
fn an_app_no_menu_lists_is_not_found() {
    let mut hidden = launcher(("a/x", "Hidden", ""));
    hidden.listed = false;
    let results = index(&[hidden]).search("hidden", &[], &usage("unlisted"), NOW, '.');
    assert_eq!(results, Results::default());
}

#[test]
fn what_atlas_does_with_a_folder_is_not_found_without_one() {
    let index = index(&[launcher((ATLAS, "Atlas", "files"))]);
    let found = |query: &str| {
        let results = index.search(query, &[], &usage("folder"), NOW, '.');
        let hits = results.best.iter().chain(&results.apps);
        hits.map(|hit| key(&hit.target)).collect::<Vec<_>>()
    };
    assert_eq!(found("trash"), ["atlas#trash"]);
    assert_eq!(found("files"), ["atlas"]);
    assert_eq!(found("folder"), [""; 0]);
}

/// How long the slowest of `queries` takes `index`: each the best of several
/// rounds, so that a busy host does not fail a test.
fn slowest_of(index: &Index, usage: &Usage, queries: &[&str]) -> Duration {
    let once = |query: &str| {
        let start = Instant::now();
        std::hint::black_box(index.search(query, &[], usage, NOW, '.'));
        start.elapsed()
    };
    let of = |query: &&str| (0..5).map(|_| once(query)).min().unwrap_or_default();
    queries.iter().map(of).max().unwrap_or_default()
}

#[test]
fn a_letter_over_500_launchers_costs_little() {
    let apps: Vec<Launcher> = (0..500)
        .map(|n| {
            let mut app = launcher(APPS[n % APPS.len()]);
            app.id = format!("org.example.app{n}/main");
            app.name = format!("{} {n}", app.name);
            app
        })
        .collect();
    let index = index(&apps);
    let usage = usage("speed");
    let queries = ["s", "sy", "sys", "syst", "systm", "system mon", "zzzzzz"];
    let slowest = slowest_of(&index, &usage, &queries);
    println!("the slowest letter over 500 launchers: {slowest:?}");
    let most = if cfg!(debug_assertions) { 10 } else { 1 };
    assert!(slowest < Duration::from_millis(most), "{slowest:?}");
}

fn pages(of: &[(&str, &str, &str)]) -> Vec<Page> {
    let page = |&(id, title, words): &(&str, &str, &str)| Page {
        id: id.into(),
        title: title.into(),
        group: "Personalize".into(),
        words: vec![words.to_owned()],
        rows: Vec::new(),
    };
    of.iter().map(page).collect()
}

/// The page `id` with this title, these words, and rows of these titles, each
/// with its sentences and a number for its ID.
fn page_with(id: &str, title: &str, words: &str, rows: &[(&str, &[&str])]) -> Page {
    let row = |(at, (title, words)): (usize, &(&str, &[&str]))| Row {
        id: format!("{at}"),
        title: (*title).into(),
        words: words.iter().map(|&words| words.into()).collect(),
    };
    let page = pages(&[(id, title, words)]).remove(0);
    Page { rows: rows.iter().enumerate().map(row).collect(), ..page }
}

/// What `index` finds of Settings by `query`, each by its ID, in order.
fn of_settings(index: &Index, query: &str) -> Vec<String> {
    let results = index.search(query, &[], &usage("rows"), NOW, '.');
    let hits = results.best.iter().chain(&results.settings);
    let ids = hits.filter_map(|hit| match &hit.target {
        Target::Setting(id) => Some(id.clone()),
        _ => None,
    });
    ids.collect()
}

/// The index of `apps` and `pages`.
fn paged(apps: &[Launcher], pages: &[Page]) -> Index {
    let mut index = index(apps);
    index.set_pages(pages);
    index
}

#[test]
fn a_page_of_settings_is_found_by_its_title_and_its_words_in_its_own_group() {
    let listed = pages(&[("taskbar", "Taskbar", "size edge"), ("colors", "Colors", "theme")]);
    let index = paged(&[], &listed);
    let search = |query: &str| index.search(query, &[], &usage("pages"), NOW, '.');
    let target = |results: Results| results.best.map(|hit| hit.target);
    assert_eq!(target(search("task")), Some(Target::Setting("taskbar".into())));
    assert_eq!(target(search("edge")), Some(Target::Setting("taskbar".into())));
    // Words that happen to stand in a row are no initials.
    assert_eq!(search("se").best.filter(|hit| matches!(hit.target, Target::Setting(_))), None);
}

#[test]
fn what_is_of_settings_comes_by_where_its_words_are_the_pages_first_and_then_from_the_top() {
    let listed = [
        page_with("sound", "Loudness", "volume", &[("Every app", &["battery and screen edge"])]),
        page_with(
            "taskbar",
            "Edge of the screen",
            "",
            &[
                ("Zoom", &["the edge of", "a screen"]),
                ("Screen edge", &["bottom"]),
                ("Beside", &["screen edge"]),
                ("Along an edge of a screen", &[]),
            ],
        ),
        page_with("words", "Desk", "edge screen", &[]),
    ];
    let index = paged(&[], &listed);
    let by_name = ["taskbar", "taskbar/1", "taskbar/3"];
    let in_a_sentence = ["words", "sound/0", "taskbar/2"];
    // The page Loudness has them on a row, and the first row has them apart.
    let apart = ["sound", "taskbar/0"];
    let all = [&by_name[..], &in_a_sentence, &apart].concat();
    assert_eq!(of_settings(&index, "edge screen"), all);
    // What is called just that is before what is called that and more.
    let first = of_settings(&index, "screen edge").swap_remove(0);
    assert_eq!(first, "taskbar/1");
    // Words that are on two rows of a page find the page.
    assert_eq!(of_settings(&index, "zoom bottom"), ["taskbar"]);
}

#[test]
fn a_row_needs_a_word_of_three_letters_that_does_not_ask_for_the_app() {
    let row = ("Settle windows", &["set the quick settings of it"][..]);
    let index = paged(&[], &[page_with("windows", "Windows", "", &[row])]);
    let has_row = |query: &str| of_settings(&index, query).contains(&"windows/0".to_owned());
    for query in ["s", "se", "set", "sett", "setti", "settings", "SETTINGS", "it", "se it of"] {
        assert!(!has_row(query), "{query}");
    }
    for query in ["qui", "sit", "settl", "the settings", "settings quick", "set the"] {
        assert_eq!(has_row(query), query != "sit", "{query}");
    }
    // The page is found by a letter, as it was.
    assert_eq!(of_settings(&index, "w"), ["windows"]);
}

#[test]
fn a_row_ranks_below_an_app_that_matches_as_well_and_is_the_best_where_none_does() {
    let apps = [launcher(("a/x", "Clock", ""))];
    let row = |title| page_with("taskbar", "Taskbar", "", &[(title, &[])]);
    let index = paged(&apps, &[row("Clock")]);
    let best = |index: &Index, query| {
        let results = index.search(query, &[], &usage("rows-best"), NOW, '.');
        key(&results.best.unwrap().target)
    };
    assert_eq!(best(&index, "clock"), "a/x");
    assert_eq!(of_settings(&index, "clock"), ["taskbar/0", "taskbar"]);
    let index = paged(&apps, &[row("Show seconds")]);
    assert_eq!(best(&index, "seconds"), "setting:taskbar/0");
}

/// The list of the system's own Settings.
fn all_of_settings() -> Vec<Page> {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../settings/search.json");
    crate::settings_pages::read(std::path::Path::new(file)).unwrap()
}

#[test]
fn a_setting_is_found_by_its_name_in_the_system_s_own_list() {
    let index = paged(&[], &all_of_settings());
    for (query, first) in [
        ("show seconds", "taskbar/taskbar-seconds"),
        ("battery full", "taskbar/taskbar-battery-percent"),
        ("night light", "display/night-light"),
        ("lid", "power/power-lid-close"),
        ("double click speed", "mouse/pointer-double-click-ms"),
        ("hidden files", "atlas/hidden"),
        ("taskbar", "taskbar"),
        ("wallpaper", "wallpaper"),
    ] {
        assert_eq!(of_settings(&index, query).first().map(String::as_str), Some(first), "{query}");
    }
    for query in ["s", "se", "settings"] {
        assert!(of_settings(&index, query).iter().all(|id| !id.contains('/')), "{query}");
    }
}

#[test]
fn a_letter_over_all_of_settings_costs_little() {
    let index = paged(&[], &all_of_settings());
    let usage = usage("speed-settings");
    let slowest = slowest_of(&index, &usage, &["s", "sho", "show", "scren", "show wind", "zzzzzz"]);
    println!("the slowest letter over Settings: {slowest:?}");
    let most = if cfg!(debug_assertions) { 10 } else { 1 };
    assert!(slowest < Duration::from_millis(most), "{slowest:?}");
}

#[test]
fn a_page_ranks_below_an_app_that_matches_as_well() {
    let apps = [launcher(("a/x", "Zed colors", ""))];
    let index = paged(&apps, &pages(&[("colors", "Colors", "")]));
    let mut used = usage("pages-rank");
    let results = index.search("colors", &[], &used, NOW, '.');
    assert_eq!(results.best.unwrap().target, Target::App("a/x".into()));
    assert_eq!(results.settings[0].target, Target::Setting("colors".into()));
    // Not even the use of the page lifts it over the app.
    used.opened("setting:colors", "colors", NOW);
    let results = index.search("colors", &[], &used, NOW, '.');
    assert_eq!(results.best.unwrap().target, Target::App("a/x".into()));
}

#[test]
fn a_page_that_has_the_words_in_its_title_comes_before_one_that_has_them_on_it() {
    let listed =
        [("shortcuts", "Shortcuts", "To the taskbar's buttons"), ("taskbar", "Taskbar", "")];
    let index = paged(&[], &pages(&listed));
    let mut used = usage("pages-title");
    let best = |used: &Usage| index.search("taskbar", &[], used, NOW, '.').best.unwrap().target;
    assert_eq!(best(&used), Target::Setting("taskbar".into()));
    // Not for being opened often, but for being opened after these words.
    used.opened("setting:shortcuts", "keys", NOW);
    assert_eq!(best(&used), Target::Setting("taskbar".into()));
    used.opened("setting:shortcuts", "taskbar", NOW);
    assert_eq!(best(&used), Target::Setting("shortcuts".into()));
}

#[test]
fn a_page_that_matches_better_than_every_app_is_the_best() {
    let apps = [launcher(("a/x", "Subdisplayer", ""))];
    let mut index = paged(&apps, &pages(&[("display", "Display", "")]));
    let results = index.search("display", &[], &usage("pages-best"), NOW, '.');
    assert_eq!(results.best.unwrap().target, Target::Setting("display".into()));
    assert!(results.settings.is_empty());
    // It stays found as the apps change.
    index.set_apps(&Apps::default());
    let results = index.search("display", &[], &usage("pages-stay"), NOW, '.');
    assert_eq!(results.best.unwrap().target, Target::Setting("display".into()));
    assert!(results.apps.is_empty());
}

/// A file of this name that matches so.
fn file(name: &str, kind: Kind) -> Hit {
    Hit { target: Target::File(name.into()), name: name.into(), kind, matched: Vec::new() }
}

#[test]
fn a_file_is_the_best_match_only_where_its_name_matches_better() {
    let index = made_up();
    let usage = usage("search-files");
    let best = |query: &str, kind: Kind| {
        let found = index.search(query, &[], &usage, NOW, '.');
        let results = found.with_files(vec![file("a", kind), file("b", kind)], Some(query));
        let files: Vec<String> = results.files.iter().map(|hit| hit.name.clone()).collect();
        (results.best.unwrap().name, files.concat())
    };
    let said = |name: &str, files: &str| (name.to_owned(), files.to_owned());
    // An app comes before a file that matches as well.
    assert_eq!(best("calc", Kind::Start), said("Calculator", "ab"));
    // "lend" is in the middle of the calendar's name.
    assert_eq!(best("lend", Kind::Start), said("a", "b"));
    assert_eq!(best("lend", Kind::Inside), said("Calendar", "ab"));
    // One letter of the calculator is wrong.
    assert_eq!(best("calcolator", Kind::Inside), said("a", "b"));
}

#[test]
fn what_was_the_best_match_goes_back_to_its_group() {
    let found = made_up().search("lend", &[], &usage("search-back"), NOW, '.');
    let results = found.with_files(vec![file("lend.txt", Kind::Start)], None);
    assert_eq!(results.apps[0].name, "Calendar");
    assert_eq!((results.files, results.all_files), (Vec::new(), None));
}

#[test]
fn a_file_found_by_what_is_inside_it_is_no_best_match() {
    let results = Results::default().with_files(vec![file("a", Kind::Near)], Some("tax"));
    assert_eq!((results.best, results.files.len()), (None, 1));
    assert_eq!(results.all_files.unwrap().target, Target::AllFiles("tax".into()));
}

#[test]
fn a_file_comes_before_a_page_that_only_has_the_words_on_it() {
    let page = Hit { target: Target::Setting("search".into()), ..file("Search", Kind::Start) };
    let found = Results { best: Some(page.clone()), ..Results::default() };
    let results = found.with_files(vec![file("tax", Kind::Start)], None);
    assert_eq!((results.best.unwrap().name, results.settings), ("tax".into(), vec![page.clone()]));
    #[expect(clippy::single_range_in_vec_init, reason = "it is one range")]
    let titled = Hit { matched: vec![0..3], ..page };
    let found = Results { best: Some(titled.clone()), ..Results::default() };
    let results = found.with_files(vec![file("tax", Kind::Start)], None);
    assert_eq!(results.best, Some(titled));
}
