// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small folder for each rule of the build, which breaks that rule and no
//! other, with what the build says of it.

use super::*;

/// The page that lists the rules by name.
const PAGE: &str = include_str!("../../../../../../docs/man/dukui-commands.5.scd");

/// A file of an app: its path in the folder, and its text.
type File = (String, String);

/// An app that breaks one rule.
struct Breaks {
    /// The severity and the rule, as a finding begins.
    rule: &'static str,
    /// Part of what is said.
    says: &'static str,
    files: Vec<File>,
    /// How a test's chain began, and the rest of its record; none for a
    /// folder no test has run with.
    tested: Option<(&'static str, &'static str)>,
}

/// `commands/note.toml` with `tables` after its first lines.
fn note(tables: &str) -> File {
    group("note", tables)
}

fn group(prefix: &str, tables: &str) -> File {
    let text = format!("format = 1\nprefix = \"{prefix}\"\nowner = \"model\"\n\n{tables}");
    file(&format!("commands/{prefix}.toml"), &text)
}

fn file(path: &str, text: &str) -> File {
    (path.to_owned(), text.to_owned())
}

/// The table of the command `name`, with `keys`.
fn command(name: &str, keys: &str) -> String {
    format!("[commands.{name}]\ndescription = \"Does it.\"\n{keys}\n")
}

fn breaks(rule: &'static str, says: &'static str, files: Vec<File>) -> Breaks {
    Breaks { rule, says, files, tested: Some(("start", "")) }
}

/// A folder whose test left a record that begins with `first`.
fn tested(
    rule: &'static str,
    says: &'static str,
    tables: &str,
    (first, rest): (&'static str, &'static str),
) -> Breaks {
    Breaks { rule, says, files: vec![note(tables)], tested: Some((first, rest)) }
}

/// An app whose last release had `before`, and which has `now`.
fn released(rule: &'static str, says: &'static str, before: &str, now: &str) -> Breaks {
    let (_, text) = note(before);
    breaks(
        rule,
        says,
        vec![
            note(now),
            file("commands/.released/note.toml", &text),
            file("commands/.released/version", "1.3.2\n"),
        ],
    )
}

fn skill(rule: &'static str, says: &'static str, path: &str, text: &str) -> Breaks {
    breaks(rule, says, vec![note(&command("new", "")), file(path, text)])
}

fn of_the_folder() -> Vec<Breaks> {
    vec![
        breaks(
            "error[folder-format]",
            "commands/note.toml is format 2, which a newer DukUI writes",
            vec![file("commands/note.toml", "format = 2\nprefix = \"note\"\nmood = 1\n")],
        ),
        breaks(
            "error[folder-file]",
            "commands/note.toml does not read, at line 7: unknown field `flag`",
            vec![note(&command("new", "flag = [\"confirm\"]"))],
        ),
        breaks(
            "error[folder-file]",
            "says its group's prefix is `task`",
            vec![file("commands/note.toml", "prefix = \"task\"\n")],
        ),
        breaks(
            "error[folder-file]",
            "names `SetPinned`, which is not in kebab case",
            vec![note(&command("SetPinned", ""))],
        ),
        breaks(
            "error[folder-file]",
            "commands/task.toml declares the type item-id, and an earlier file",
            vec![
                note("[types.item-id]\ntype = \"u64\"\n"),
                group("task", "[types.item-id]\ntype = \"u32\"\n"),
            ],
        ),
        breaks(
            "error[prefix-reserved]",
            "The command group `edit` has a prefix DukUI keeps",
            vec![group("edit", &command("sort", ""))],
        ),
        breaks(
            "error[prefix-reserved]",
            "The command group `dukui-standard-edit` has a prefix DukUI keeps",
            vec![group("dukui-standard-edit", &command("sort", ""))],
        ),
        breaks(
            "warning[prefix-reserved]",
            "The command group `edit` has a prefix DukUI keeps",
            vec![
                group("edit", &command("sort", "")),
                file("commands/.released/edit.toml", "prefix = \"edit\"\n"),
                file("commands/.released/version", "1.0.0"),
            ],
        ),
        breaks(
            "error[flag-unknown]",
            "note.new has the flag `asks`",
            vec![note(&command("new", "flags = [\"asks\"]"))],
        ),
        breaks(
            "error[uses-unknown]",
            "note.loaded names `network` in its `uses`",
            vec![note("[internal.loaded]\nuses = [\"network\"]\n")],
        ),
        breaks(
            "error[standard-unknown]",
            "note.new handles the standard command `Remove`",
            vec![note(&command("new", "standard = \"Remove\""))],
        ),
        breaks(
            "error[local-sends]",
            "note.show is `local`, which promises that its work sends nothing out, and its `uses` \
             names `share`",
            vec![note(&command("show", "flags = [\"confirm\", \"local\"]\nuses = [\"share\"]"))],
        ),
        breaks(
            "error[argument-name]",
            "note.new has an argument named `_window`",
            vec![note("[internal.new]\nargs = [{ name = \"_window\", type = \"u64\" }]\n")],
        ),
        breaks(
            "error[type-unknown]",
            "note.new cannot be offered to scripts and clients: it has the type `frame`",
            vec![note(&command("new", "args = [{ name = \"at\", type = \"frame\" }]"))],
        ),
        breaks(
            "error[event-field]",
            "The event note.added has the field `title`, which is no ID",
            vec![note(
                "[events.added]\nfields = [{ name = \"note\", type = \"note-id\" }, { name = \
                 \"title\", type = \"string\" }]\n\n[types.note-id]\ntype = \"u64\"\n",
            )],
        ),
        breaks(
            "error[shortcut-unread]",
            "note.new has the shortcut `Ctrl+Sideways`",
            vec![note(&command("new", "shortcut = [\"Ctrl+Sideways\"]"))],
        ),
        breaks(
            "warning[shortcut-shared]",
            "note.pin and task.plan both have the shortcut shift+ctrl+P",
            vec![
                note(&command("pin", "shortcut = [\"Ctrl+Shift+P\"]")),
                group("task", &command("plan", "bind = { \"shift+ctrl+P\" = 1 }")),
            ],
        ),
    ]
}

fn of_the_offer() -> Vec<Breaks> {
    let long = |count: usize| {
        format!("[queries.all]\ndescription = \"{}\"\nreturns = \"u8\"\n", "a".repeat(count))
    };
    let sends = "args = [{ name = \"to\", type = \"string\" }]\nuses = [\"mail.send\"]\n";
    vec![
        breaks(
            "error[name-too-long]",
            "is `notes_note_show_every_note_of_the_last_full_week` to a client, which has 48 \
             characters",
            vec![note(&command("show-every-note-of-the-last-full-week", ""))],
        ),
        breaks(
            "error[name-shared]",
            "note-window.close and note.window-close are both `notes_note_window_close`",
            vec![note(&command("window-close", "")), group("note-window", &command("close", ""))],
        ),
        breaks(
            "error[description-too-long]",
            "note.all has a description of 1001 characters, and 1000 fit",
            vec![note(&long(1001))],
        ),
        breaks(
            "error[description-characters]",
            "The argument `to` of note.new has a description with a character that does not show",
            vec![note(&command(
                "new",
                "args = [{ name = \"to\", type = \"string\", description = \"Who\\u202E\" }]",
            ))],
        ),
        breaks(
            "error[choices-query]",
            "takes its choices from note.recent, which is no query a client may ask",
            vec![note(&format!(
                "{}\n[queries.recent]\nflags = [\"private\"]\ndescription = \"All.\"\nreturns = \
                 \"u8\"\n",
                command(
                    "open",
                    "args = [{ name = \"note\", type = \"u8\", choices = \"recent\" }]"
                )
            ))],
        ),
        breaks(
            "error[view-takes-link]",
            "note.preview is `view` and takes a link",
            vec![note(&command(
                "preview",
                "flags = [\"view\"]\nargs = [{ name = \"at\", type = \"option\", of = \"url\" }]",
            ))],
        ),
        breaks(
            "note[sends-unasked]",
            "note.mail sends data out: its `uses` names `mail.send`. Mark it `confirm`",
            vec![note(&command("mail", sends))],
        ),
        breaks(
            "warning[card-leaves-out]",
            "The `.card` text of note.rename leaves out `title`",
            vec![note(&command(
                "rename",
                "args = [{ name = \"title\", type = \"string\" }]\ncard-leaves-out = [\"title\"]",
            ))],
        ),
        breaks(
            "error[card-leaves-out]",
            "so its card has to say all of it",
            vec![note(&command(
                "mail",
                &format!("{sends}flags = [\"confirm\"]\ncard-leaves-out = [\"to\"]"),
            ))],
        ),
        breaks(
            "warning[schedule-send]",
            "note.send is always asked about and sends data out, and a client may call \
             `note.send-later` beside it",
            vec![note(&format!(
                "{}{}{}",
                command("send", &format!("{sends}flags = [\"always-ask\"]")),
                command("send-later", ""),
                command("show", "flags = [\"view\"]")
            ))],
        ),
    ]
}

fn of_the_last_release() -> Vec<Breaks> {
    let pin = |args: &str| command("pin", &format!("args = [{args}]"));
    let kinds = |variants: &str| {
        let used = pin("{ name = \"kind\", type = \"kind\" }");
        format!("{used}\n[types.kind]\nvariants = [{variants}]\n")
    };
    let changed = "error[command-changed]";
    vec![
        released(
            "error[command-removed]",
            "Version 1.3.2 of the app had the command note.pin, which key bindings, scripts and \
             clients name, and this one does not. Put it back, with `id = \"pin\"`",
            &pin(""),
            &command("unpin", ""),
        ),
        released(
            changed,
            "note.pin takes fewer arguments, without `note`, than in version 1.3.2 of the app",
            &pin("{ name = \"note\", type = \"u8\" }"),
            &pin(""),
        ),
        released(
            changed,
            "note.pin needs one more argument, `note`, than",
            &pin(""),
            &pin("{ name = \"note\", type = \"u8\" }"),
        ),
        released(
            changed,
            "note.pin has another type for the argument `note` than",
            &pin("{ name = \"note\", type = \"option\", of = \"u8\" }"),
            &pin("{ name = \"note\", type = \"u8\" }"),
        ),
        released(
            changed,
            "note.pin has another type for the argument `kind` than",
            &kinds("\"short\", \"long\""),
            &kinds("\"short\""),
        ),
        released(
            changed,
            "note.pin has a smaller range than",
            &command(
                "pin",
                "args = [{ name = \"a\", type = \"u8\" }]\nvalue = \"a\"\nrange = \"0..=9\"",
            ),
            &command(
                "pin",
                "args = [{ name = \"a\", type = \"u8\" }]\nvalue = \"a\"\nrange = \"0..=8\"",
            ),
        ),
    ]
}

fn of_the_tests() -> Vec<Breaks> {
    let send = format!(
        "{}\n[internal.sent]\n",
        command("send", "flags = [\"confirm\"]\nuses = [\"share\"]")
    );
    let strict = |keys: &str| format!("{}{}", command("tidy", ""), command("empty", keys));
    let ran = "ran = [\"note.tidy\", \"note.empty\"]\n";
    let mut never = breaks(
        "warning[tests-not-run]",
        "The app's tests have not run since its commands changed",
        vec![note(&command("new", ""))],
    );
    never.tested = None;
    let mut unrecorded = breaks(
        "warning[commands-not-recorded]",
        "src/ui/mod.rs derives `Commands` and commands/ has no file of them",
        vec![file("src/ui/mod.rs", "#[derive(Commands)]\nenum NoteCommand {\n    New,\n}\n")],
    );
    unrecorded.tested = None;
    let mut old = breaks(
        "warning[tests-not-run]",
        "Run `dukovo test` in the app's folder, and build again",
        vec![
            note(&command("new", "")),
            file("commands/.tests/00.toml", "format = 1\nfolder = \"00\"\nfirst = \"note.new\"\n"),
        ],
    );
    old.tested = None;
    vec![
        never,
        old,
        unrecorded,
        breaks(
            "warning[record-unreadable]",
            "commands/.tests/00.toml is no record of a test and is passed over",
            vec![note(&command("new", "")), file("commands/.tests/00.toml", "first")],
        ),
        tested(
            "error[tests-saw-uses]",
            "The app's tests saw the work of note.sent use `network.outbound`, which its `uses` \
             leaves out",
            &send,
            ("start", "[[own]]\ncommand = \"note.sent\"\nuses = [\"network.outbound\"]\n"),
        ),
        tested(
            "error[tests-saw-chain-uses]",
            "saw note.send lead to work that uses `network.outbound`, through `note.sent`, and \
             its `uses` leaves it out",
            &send,
            (
                "note.send",
                "ran = [\"note.send\", \"note.sent\"]\nuses = [\"network.outbound\", \"share\"]\n",
            ),
        ),
        tested(
            "warning[chain-stricter]",
            "note.tidy runs note.empty, which has a stricter mark than its own: `destructive`",
            &strict("flags = [\"destructive\"]"),
            ("note.tidy", ran),
        ),
        tested(
            "warning[chain-stricter]",
            "a stricter mark than its own: `confirm`, `location`",
            &strict("flags = [\"confirm\"]\nuses = [\"location\"]"),
            ("note.tidy", ran),
        ),
        tested(
            "warning[acts-on-missing]",
            "note.send sends data out or cannot be undone, and the app's `acts_on` named nothing",
            &send,
            ("note.send", "ran = [\"note.send\"]\nuses = [\"share\"]\nbare = [\"note.send\"]\n"),
        ),
    ]
}

fn of_the_skills() -> Vec<Breaks> {
    const HEAD: &str = "skills/notes-weekly/SKILL.md";
    let head = |tools: &str| {
        format!("---\nname: notes-weekly\ndescription: Reviews.\nallowed-tools: {tools}\n---\n")
    };
    let mut many =
        skill("error[skill-too-big]", "skills/notes-weekly has 65 files", HEAD, &head(""));
    many.files.extend((0..64).map(|i| file(&format!("skills/notes-weekly/{i}"), "")));
    vec![
        skill("error[skill-file]", "skills/README.md is not a folder", "skills/README.md", "Hi"),
        skill(
            "error[skill-file]",
            "skills/notes-weekly has no SKILL.md",
            "skills/notes-weekly/a",
            "",
        ),
        skill(
            "error[skill-head]",
            "allowed-tools names `Bash`, and may name only what this app offers",
            HEAD,
            &head("notes_note_new Bash"),
        ),
        skill(
            "error[skill-head]",
            "its name is `notes-weekly`, and a skill is named as its folder, weekly",
            "skills/weekly/SKILL.md",
            &head(""),
        ),
        skill(
            "error[skill-characters]",
            "skills/notes-weekly/SKILL.md holds a character that does not show",
            HEAD,
            &format!("{}Hi\u{e0041}", head("")),
        ),
        skill("error[skill-too-big]", "1 files of 1048577 bytes", HEAD, &{
            let head = head("");
            format!("{head}{}", "a".repeat((1 << 20) + 1 - head.len()))
        }),
        many,
    ]
}

#[test]
fn each_rule_has_an_app_that_breaks_it_and_no_other() {
    let every =
        [of_the_folder(), of_the_offer(), of_the_last_release(), of_the_tests(), of_the_skills()];
    for Breaks { rule, says, files, tested } in every.into_iter().flatten() {
        let files: Vec<(&str, &str)> =
            files.iter().map(|(p, text)| (p.as_str(), text.as_str())).collect();
        let mut app = App::of(&files);
        if let Some((first, rest)) = tested {
            app = app.tested(first, rest);
        }
        let said = app.said();
        assert_eq!(said.len(), 1, "{rule}: {said:#?}");
        assert!(said[0].starts_with(&format!("{rule}: ")), "{rule}: {said:#?}");
        assert!(said[0].contains(says), "{rule}: no `{says}` in {said:#?}");
        assert_eq!(app.section().is_refused(), rule.starts_with("error"), "{rule}");
        let name = rule.split(['[', ']']).nth(1).unwrap();
        assert!(PAGE.contains(&format!("*{name}*")), "dukui-commands(5) does not list {name}");
    }
}

#[test]
fn an_internal_command_may_have_fields_with_no_name() {
    let moved = "[internal.moved]\nargs = [{ name = \"0\", type = \"u64\" }, { name = \"1\", \
                 type = \"u64\" }]\n";
    let (path, text) = note(&format!("{}{moved}", command("new", "")));
    assert_eq!(App::of(&[(&path, &text)]).tested("note.new", "").said(), Vec::<String>::new());
}

#[test]
fn two_groups_may_both_have_escape_for_their_way_out() {
    let files =
        ["note", "task"].map(|prefix| group(prefix, &command("back", "shortcut = [\"Escape\"]")));
    let files: Vec<(&str, &str)> =
        files.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
    assert_eq!(App::of(&files).tested("start", "").said(), Vec::<String>::new());
}
