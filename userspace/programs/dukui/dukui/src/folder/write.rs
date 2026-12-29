// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Writing a group's file of the commands folder (section 27.3 of the
//! design, and dukui-commands(5)): the TOML for a [`GroupSchema`], the
//! same bytes every time, laid out as the design's example is.
//!
//! A declared type is written once in the folder, in the file of the
//! first group in alphabetical order of the prefixes that uses it. One
//! group's test sees only its own group, so [`render`] is told which
//! types the folder's other files use ([`OtherFile`]); a type an earlier
//! file uses is left out of this one. When a file's text is wrong, the
//! test in `check` shows the difference; this module has no log lines.

use std::collections::BTreeSet;

use super::{
    ArgSchema, Bind, CommandSchema, FORMAT, Field, GroupSchema, Owner, PromptSchema, QuerySchema,
    Shape, StoredSchema, TypeRef, Types, Variant,
};

/// Another file of the folder, as far as the choice of where a type is
/// written needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherFile {
    /// The prefix of the group the file belongs to.
    pub prefix: String,
    /// The IDs of the types its commands, queries and prompts use, and
    /// the types those use in turn within the file.
    pub used: BTreeSet<String>,
}

impl OtherFile {
    /// Reads a file's text. `stem` is the file's name without `.toml`,
    /// taken as its prefix when the file names none. A file that is not
    /// TOML gives `None`: its own group's test reports it.
    #[must_use]
    pub fn parse(text: &str, stem: &str) -> Option<OtherFile> {
        let table: toml::Table = text.parse().ok()?;
        let prefix = table.get("prefix").and_then(toml::Value::as_str).unwrap_or(stem).to_owned();
        let mut used = BTreeSet::new();
        for section in ["commands", "internal", "queries", "prompts"] {
            let Some(entries) = table.get(section).and_then(toml::Value::as_table) else {
                continue;
            };
            for entry in entries.values() {
                for key in ["args", "returns"] {
                    if let Some(value) = entry.get(key) {
                        type_names(value, &mut used);
                    }
                }
            }
        }
        if let Some(declared) = table.get("types").and_then(toml::Value::as_table) {
            let mut grew = true;
            while grew {
                let before = used.len();
                for (id, shape) in declared {
                    if used.contains(id) {
                        shape_type_names(shape, &mut used);
                    }
                }
                grew = used.len() > before;
            }
        }
        Some(OtherFile { prefix, used })
    }
}

/// Adds the type names a TOML value refers to: a name, or a table's
/// `type`, `of`, `section` and `fields`, or the same in each item of an
/// array.
fn type_names(value: &toml::Value, names: &mut BTreeSet<String>) {
    match value {
        toml::Value::String(name) => {
            names.insert(name.clone());
        }
        toml::Value::Array(items) => {
            for item in items {
                type_names(item, names);
            }
        }
        toml::Value::Table(table) => {
            for key in ["type", "of", "section", "fields"] {
                if let Some(inner) = table.get(key) {
                    type_names(inner, names);
                }
            }
        }
        _ => {}
    }
}

/// Adds the type names a `[types.<id>]` table refers to. Its `variants`
/// are names, except the fields of a variant that has some.
fn shape_type_names(shape: &toml::Value, names: &mut BTreeSet<String>) {
    for key in ["type", "fields"] {
        if let Some(value) = shape.get(key) {
            type_names(value, names);
        }
    }
    if let Some(variants) = shape.get("variants").and_then(toml::Value::as_array) {
        for fields in variants.iter().filter_map(|variant| variant.get("fields")) {
            type_names(fields, names);
        }
    }
}

/// The text of `group`'s file. `others` are the folder's other files; a
/// type that one with an earlier prefix uses is written there, not here.
#[must_use]
pub fn render(group: &GroupSchema, others: &[OtherFile]) -> String {
    let mut lines =
        vec![format!("format = {FORMAT}"), format!("prefix = {}", string(&group.prefix))];
    if let Some(owner) = group.owner {
        let owner = match owner {
            Owner::Model => "model",
            Owner::Component => "component",
        };
        lines.push(format!("owner = {}", string(owner)));
    }
    if !group.uses.is_empty() {
        lines.push(format!("uses = {}", string_array(group.uses.iter().map(String::as_str))));
    }
    for command in group.commands.iter().filter(|command| !command.internal) {
        let mut entries = command_entries(command);
        let left_out = card_leaves_out(command, &group.types);
        if !left_out.is_empty() {
            entries.push(("card-leaves-out", string_array(left_out.into_iter())));
        }
        table(&mut lines, &format!("commands.{}", command.name), entries);
    }
    for command in group.commands.iter().filter(|command| command.internal) {
        table(&mut lines, &format!("internal.{}", command.name), command_entries(command));
    }
    for query in &group.queries {
        table(&mut lines, &format!("queries.{}", query.name), query_entries(query));
    }
    for prompt in &group.prompts {
        table(&mut lines, &format!("prompts.{}", prompt.name), prompt_entries(prompt));
    }
    if let Some(stored) = &group.stored {
        table(&mut lines, &format!("stored.{}", stored.name), stored_entries(stored));
    }
    for (id, shape) in group.types.iter() {
        let written_earlier =
            others.iter().any(|other| other.prefix < group.prefix && other.used.contains(id));
        if !written_earlier {
            table(&mut lines, &format!("types.{id}"), shape_entries(shape));
        }
    }
    lines.push(String::new());
    lines.join("\n")
}

type Entries = Vec<(&'static str, String)>;

/// Adds a table: a blank line, its header, and a line for each key.
fn table(lines: &mut Vec<String>, header: &str, entries: Entries) {
    lines.push(String::new());
    lines.push(format!("[{header}]"));
    lines.extend(entries.into_iter().map(|(key, value)| format!("{key} = {value}")));
}

fn command_entries(command: &CommandSchema) -> Entries {
    let mut entries = Entries::new();
    if let Some(standard) = &command.standard {
        entries.push(("standard", string(standard)));
    }
    if let Some(icon) = &command.icon {
        entries.push(("icon", string(icon)));
    }
    if !command.flags.is_empty() {
        entries.push(("flags", string_array(command.flags.iter().copied())));
    }
    // An internal command never reaches a person, a script or a client,
    // so the folder gives it no description in any language.
    if let Some(description) = command.description.as_ref().filter(|_| !command.internal) {
        entries.push(("description", string(description)));
    }
    if !command.args.is_empty() {
        entries.push(("args", args(&command.args)));
    }
    if let Some(value) = &command.value {
        entries.push(("value", string(value)));
    }
    if let Some(returns) = &command.returns {
        entries.push(("returns", type_value(returns)));
    }
    if !command.uses.is_empty() {
        entries.push(("uses", string_array(command.uses.iter().copied())));
    }
    if !command.shortcuts.is_empty() {
        entries.push(("shortcut", string_array(command.shortcuts.iter().map(String::as_str))));
    }
    if let Some(global) = &command.global_shortcut {
        entries.push(("global-shortcut", string(global)));
    }
    if !command.gamepad.is_empty() {
        entries.push(("gamepad", string_array(command.gamepad.iter().map(String::as_str))));
    }
    if !command.binds.is_empty() {
        let binds = command
            .binds
            .iter()
            .map(|Bind { keys, value }| format!("{} = {value}", string(keys)))
            .collect::<Vec<_>>();
        entries.push(("bind", format!("{{ {} }}", binds.join(", "))));
    }
    if let Some(range) = &command.range {
        entries.push(("range", string(range)));
    }
    if let Some(id) = &command.id {
        entries.push(("id", string(id)));
    }
    if let Some(message) = command.message.as_ref().filter(|_| !command.internal) {
        entries.push(("message", string(message)));
    }
    entries
}

/// The arguments the text of the command's `.card` does not place, which
/// the card shows on lines of their own. One that only a select uses
/// counts as placed when the select shows its value: a `bool`, or a
/// choice of an enum. A command without a `.card` leaves none out, since
/// its card is the label followed by every argument.
fn card_leaves_out<'a>(command: &'a CommandSchema, types: &Types) -> Vec<&'a str> {
    let Some(card) = &command.card else { return Vec::new() };
    let shown = |arg: &&ArgSchema| {
        let name = arg.name.as_str();
        card.placed.contains(&name) || card.chosen_on.contains(&name) && is_choice(&arg.ty, types)
    };
    command.args.iter().filter(|arg| !shown(arg)).map(|arg| arg.name.as_str()).collect()
}

/// Whether a value of `ty` is wholly said by the variant a select chooses:
/// a `bool`, or an enum whose variants carry nothing.
fn is_choice(ty: &TypeRef, types: &Types) -> bool {
    match ty {
        TypeRef::Builtin(name) => ["bool", "weekday", "hour-cycle"].contains(name),
        TypeRef::Declared(id) => types.iter().any(|(declared, shape)| {
            let Shape::Variants(variants) = shape else { return false };
            declared == id && variants.iter().all(|variant| variant.fields.is_empty())
        }),
        _ => false,
    }
}

fn query_entries(query: &QuerySchema) -> Entries {
    let mut entries = Entries::new();
    if !query.flags.is_empty() {
        entries.push(("flags", string_array(query.flags.iter().copied())));
    }
    entries.push(("description", string(&query.description)));
    if !query.args.is_empty() {
        entries.push(("args", args(&query.args)));
    }
    entries.push(("returns", type_value(&query.returns)));
    if !query.uses.is_empty() {
        entries.push(("uses", string_array(query.uses.iter().copied())));
    }
    entries
}

fn stored_entries(stored: &StoredSchema) -> Entries {
    let defaults: Vec<(&str, String)> =
        stored.defaults.iter().map(|(key, value)| (key.as_str(), value.clone())).collect();
    let mut entries = vec![("version", stored.version.to_string())];
    if stored.checked {
        entries.push(("checked", "true".to_owned()));
    }
    entries.push(("defaults", inline_table(&defaults)));
    entries
}

fn prompt_entries(prompt: &PromptSchema) -> Entries {
    let mut entries = vec![("description", string(&prompt.description))];
    if !prompt.args.is_empty() {
        entries.push(("args", args(&prompt.args)));
    }
    entries
}

fn shape_entries(shape: &Shape) -> Entries {
    match shape {
        Shape::Newtype(ty) => vec![("type", type_value(ty))],
        Shape::Variants(variants) => {
            vec![("variants", array(variants.iter().map(variant)))]
        }
        Shape::Fields(fields) => vec![("fields", fields_array(fields))],
    }
}

fn variant(variant: &Variant) -> String {
    if variant.fields.is_empty() {
        return string(&variant.name);
    }
    inline_table(&[("name", string(&variant.name)), ("fields", fields_array(&variant.fields))])
}

fn fields_array(fields: &[Field]) -> String {
    array(fields.iter().map(|field| inline_table(&named_type(&field.name, &field.ty))))
}

fn args(args: &[ArgSchema]) -> String {
    array(args.iter().map(|arg| {
        let mut entries = named_type(&arg.name, &arg.ty);
        if let Some(query) = &arg.choices {
            entries.push(("choices", string(query)));
        }
        if let Some(description) = &arg.description {
            entries.push(("description", string(description)));
        }
        inline_table(&entries)
    }))
}

/// The keys of a name and a type, which an argument and a field both
/// have: `{ name = "notes", type = "keys", of = "note-id" }`.
fn named_type(name: &str, ty: &TypeRef) -> Entries {
    let mut entries = vec![("name", string(name))];
    entries.extend(type_entries(ty));
    entries
}

/// The keys that name a type: `type`, and `of` for a wrapper or a tuple.
fn type_entries(ty: &TypeRef) -> Entries {
    match ty {
        TypeRef::Builtin(name) => vec![("type", string(name))],
        TypeRef::Declared(id) => vec![("type", string(id))],
        TypeRef::Of { kind, of } => {
            let mut entries = vec![("type", string(kind))];
            if let Some(of) = of {
                entries.push(("of", type_value(of)));
            }
            entries
        }
        TypeRef::Tuple(items) => {
            vec![("type", string("tuple")), ("of", array(items.iter().map(type_value)))]
        }
        TypeRef::Native => vec![("type", string("native"))],
    }
}

/// A type as a value: its name when it is one, and an inline table
/// when it wraps or groups others.
fn type_value(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Builtin(name) => string(name),
        TypeRef::Declared(id) => string(id),
        TypeRef::Of { .. } | TypeRef::Tuple(_) | TypeRef::Native => inline_table(&type_entries(ty)),
    }
}

fn inline_table(entries: &[(&str, String)]) -> String {
    let pairs: Vec<String> =
        entries.iter().map(|(key, value)| format!("{key} = {value}")).collect();
    format!("{{ {} }}", pairs.join(", "))
}

fn array(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(", "))
}

fn string_array<'a>(items: impl Iterator<Item = &'a str>) -> String {
    array(items.map(string))
}

/// A TOML basic string: quotes, backslashes and control characters are
/// escaped, so a doc comment of any text stays on one line.
fn string(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 2);
    escaped.push('"');
    for character in text.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\t' => escaped.push_str("\\t"),
            '\r' => escaped.push_str("\\r"),
            '\u{8}' => escaped.push_str("\\b"),
            '\u{c}' => escaped.push_str("\\f"),
            control if control.is_control() => {
                escaped.push_str(&format!("\\u{:04X}", u32::from(control)));
            }
            other => escaped.push(other),
        }
    }
    escaped.push('"');
    escaped
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Bind, OtherFile, render, string};
    use crate::folder::{
        ArgSchema, Card, CommandSchema, Entry, Field, GroupSchema, Owner, PromptSchema,
        QuerySchema, Shape, TypeRef, Types, Variant,
    };

    pub(crate) fn command(name: &str) -> CommandSchema {
        CommandSchema {
            name: name.to_owned(),
            internal: false,
            description: None,
            args: Vec::new(),
            value: None,
            returns: None,
            uses: Vec::new(),
            flags: Vec::new(),
            standard: None,
            icon: None,
            shortcuts: Vec::new(),
            global_shortcut: None,
            gamepad: Vec::new(),
            binds: Vec::new(),
            range: None,
            id: None,
            message: None,
            card: None,
        }
    }

    pub(crate) fn arg(name: &str, ty: TypeRef) -> ArgSchema {
        ArgSchema { name: name.to_owned(), ty, choices: None, description: None }
    }

    fn note_id(types: &mut Types) -> TypeRef {
        types.declare::<u64>("note-id", |_| Shape::Newtype(TypeRef::Builtin("u64")))
    }

    /// Section 27.3's `note` group, without the C and C++ keys.
    pub(crate) fn note_group() -> GroupSchema {
        let mut types = Types::default();
        let id = note_id(&mut types);
        let summary = types.declare::<str>("note-summary", |types| {
            Shape::Fields(vec![
                Field { name: "id".into(), ty: note_id(types) },
                Field { name: "title".into(), ty: TypeRef::Builtin("string") },
                Field { name: "pinned".into(), ty: TypeRef::Builtin("bool") },
                Field { name: "changed".into(), ty: TypeRef::Builtin("date-time") },
            ])
        });
        let described = |name: &str, text: &str| CommandSchema {
            description: Some(text.to_owned()),
            ..command(name)
        };
        let internal = |name: &str, ty: TypeRef| CommandSchema {
            internal: true,
            args: vec![arg("value", ty)],
            value: Some("value".into()),
            ..command(name)
        };
        GroupSchema {
            prefix: "note".into(),
            owner: Some(Owner::Model),
            uses: Vec::new(),
            commands: vec![
                CommandSchema {
                    returns: Some(id.clone()),
                    ..described("new", "Makes a new, empty note and answers with its ID.")
                },
                CommandSchema {
                    standard: Some("Delete".into()),
                    args: vec![arg("notes", TypeRef::of("keys", id.clone()))],
                    ..described("delete", "Moves notes to the trash.")
                },
                CommandSchema {
                    icon: Some("pin".into()),
                    args: vec![arg("note", id.clone()), arg("pinned", TypeRef::Builtin("bool"))],
                    value: Some("pinned".into()),
                    ..described("set-pinned", "Pins a note to the top of the list, or unpins it.")
                },
                CommandSchema {
                    icon: Some("delete".into()),
                    flags: vec!["destructive", "confirm"],
                    ..described("empty-trash", "Deletes the notes in the trash for good.")
                },
                internal("restore", TypeRef::Native),
                internal("loaded", TypeRef::Native),
            ],
            queries: vec![
                QuerySchema {
                    name: "notes".into(),
                    description: "The notes, most recently changed first, without their text."
                        .into(),
                    args: Vec::new(),
                    returns: TypeRef::of("list", summary),
                    uses: Vec::new(),
                    flags: Vec::new(),
                    message: Entry::of("note-query-notes"),
                },
                QuerySchema {
                    name: "text".into(),
                    description: "The full text of one note.".into(),
                    args: vec![arg("note", id.clone())],
                    returns: TypeRef::Builtin("string"),
                    uses: Vec::new(),
                    flags: vec!["sensitive"],
                    message: Entry::of("note-query-text"),
                },
            ],
            stored: None,
            prompts: vec![PromptSchema {
                name: "summarize-note".into(),
                description: "Asks for a short summary of one note and the tasks it holds.".into(),
                args: vec![arg("note", id)],
                message: Entry::of("note-prompt-summarize-note"),
            }],
            types,
            undeclared: Vec::new(),
        }
    }

    pub(crate) const NOTE_FILE: &str = r#"format = 1
prefix = "note"
owner = "model"

[commands.new]
description = "Makes a new, empty note and answers with its ID."
returns = "note-id"

[commands.delete]
standard = "Delete"
description = "Moves notes to the trash."
args = [{ name = "notes", type = "keys", of = "note-id" }]

[commands.set-pinned]
icon = "pin"
description = "Pins a note to the top of the list, or unpins it."
args = [{ name = "note", type = "note-id" }, { name = "pinned", type = "bool" }]
value = "pinned"

[commands.empty-trash]
icon = "delete"
flags = ["destructive", "confirm"]
description = "Deletes the notes in the trash for good."

[internal.restore]
args = [{ name = "value", type = "native" }]
value = "value"

[internal.loaded]
args = [{ name = "value", type = "native" }]
value = "value"

[queries.notes]
description = "The notes, most recently changed first, without their text."
returns = { type = "list", of = "note-summary" }

[queries.text]
flags = ["sensitive"]
description = "The full text of one note."
args = [{ name = "note", type = "note-id" }]
returns = "string"

[prompts.summarize-note]
description = "Asks for a short summary of one note and the tasks it holds."
args = [{ name = "note", type = "note-id" }]

[types.note-id]
type = "u64"

[types.note-summary]
fields = [{ name = "id", type = "note-id" }, { name = "title", type = "string" }, { name = "pinned", type = "bool" }, { name = "changed", type = "date-time" }]
"#;

    #[test]
    fn the_note_example_of_the_design_is_rendered_exactly() {
        assert_eq!(render(&note_group(), &[]), NOTE_FILE);
    }

    #[test]
    fn the_rendered_file_is_toml_that_reads_back() {
        let table: toml::Table = NOTE_FILE.parse().expect("the example is TOML");
        assert_eq!(table["format"].as_integer(), Some(1));
        assert_eq!(table["queries"]["notes"]["returns"]["of"].as_str(), Some("note-summary"));
    }

    #[test]
    fn strings_escape_quotes_backslashes_newlines_and_control_characters() {
        assert_eq!(string("say \"hi\" \\ now"), r#""say \"hi\" \\ now""#);
        assert_eq!(string("a\nb\tc\r"), r#""a\nb\tc\r""#);
        assert_eq!(string("\u{0}\u{8}\u{c}\u{1b}\u{7f}"), r#""\u0000\b\f\u001B\u007F""#);
        let text = "one \"two\" \\ three\nfour \u{1}";
        let file = format!("key = {}", string(text));
        let table: toml::Table = file.parse().expect("an escaped string is TOML");
        assert_eq!(table["key"].as_str(), Some(text));
    }

    #[test]
    fn wrappers_nest_and_a_tuple_lists_its_types() {
        let mut group = note_group();
        let nested = TypeRef::of("option", TypeRef::of("list", TypeRef::Builtin("date")));
        let pair = TypeRef::Tuple(vec![
            TypeRef::Builtin("u8"),
            TypeRef::of("keys", TypeRef::Builtin("string")),
        ]);
        group.commands = vec![CommandSchema {
            args: vec![
                arg("when", nested),
                ArgSchema { choices: Some("notes".into()), ..arg("pair", pair) },
                arg("outcome", TypeRef::Of { kind: "result", of: None }),
            ],
            ..command("plan")
        }];
        let text = render(&group, &[]);
        assert!(text.contains(
            r#"args = [{ name = "when", type = "option", of = { type = "list", of = "date" } }, { name = "pair", type = "tuple", of = ["u8", { type = "keys", of = "string" }], choices = "notes" }, { name = "outcome", type = "result" }]"#
        ), "{text}");
    }

    #[test]
    fn a_card_leaves_out_what_its_text_does_not_place() {
        let mut group = note_group();
        let order = group.types.declare::<u8>("order", |_| {
            Shape::Variants(vec![Variant { name: "title".into(), fields: vec![], label: None }])
        });
        let due = group.types.declare::<u16>("due", |_| {
            let on = Field { name: "value".into(), ty: TypeRef::Builtin("date") };
            Shape::Variants(vec![Variant { name: "on".into(), fields: vec![on], label: None }])
        });
        let sort = CommandSchema {
            args: vec![
                arg("folder", TypeRef::Builtin("string")),
                arg("reversed", TypeRef::Builtin("bool")),
                arg("order", order),
                arg("due", due),
                arg("rows", TypeRef::Builtin("u8")),
                arg("rest", TypeRef::Builtin("string")),
            ],
            ..command("sort")
        };
        let written = |sort: &CommandSchema, group: &mut GroupSchema| {
            group.commands = vec![sort.clone()];
            let table: toml::Table = render(group, &[]).parse().expect("the file is TOML");
            table["commands"]["sort"].get("card-leaves-out").map(ToString::to_string)
        };
        assert_eq!(written(&sort, &mut group), None, "the label is followed by every argument");
        let card =
            Card { placed: vec!["folder"], chosen_on: vec!["reversed", "order", "due", "rows"] };
        let sort = CommandSchema { card: Some(card), ..sort };
        assert_eq!(written(&sort, &mut group).as_deref(), Some(r#"["due", "rows", "rest"]"#));
        let internal = CommandSchema { internal: true, ..sort };
        group.commands = vec![internal];
        assert!(!render(&group, &[]).contains("card-leaves-out"), "it has no card");
    }

    #[test]
    fn an_arguments_description_and_a_fixed_commands_message_are_recorded() {
        let mut group = note_group();
        let days = ArgSchema {
            description: Some("How many days back.".into()),
            ..arg("days", TypeRef::Builtin("u8"))
        };
        group.commands = vec![CommandSchema {
            args: vec![days],
            id: Some("recent".into()),
            message: Some("note-show-recent".into()),
            ..command("recent")
        }];
        let table: toml::Table = render(&group, &[]).parse().expect("the file is TOML");
        let recent = &table["commands"]["recent"];
        assert_eq!(recent["args"][0]["description"].as_str(), Some("How many days back."));
        assert_eq!(recent["message"].as_str(), Some("note-show-recent"));
    }

    #[test]
    fn the_keys_a_command_asks_for_and_its_bridge_flag_are_recorded() {
        let mut group = note_group();
        group.commands = vec![CommandSchema {
            flags: vec!["bridge"],
            shortcuts: vec!["Ctrl+K Ctrl+C".into()],
            global_shortcut: Some("Ctrl+Alt+Space".into()),
            gamepad: vec!["North".into(), "LeftShoulder+West".into()],
            binds: vec![Bind::of("Ctrl+1", &true)],
            ..command("talk")
        }];
        let text = render(&group, &[]);
        let table: toml::Table = text.parse().expect("the file is TOML");
        let talk = &table["commands"]["talk"];
        assert_eq!(talk["flags"].as_array().map(Vec::len), Some(1));
        assert_eq!(talk["flags"][0].as_str(), Some("bridge"));
        assert_eq!(talk["shortcut"][0].as_str(), Some("Ctrl+K Ctrl+C"));
        assert_eq!(talk["global-shortcut"].as_str(), Some("Ctrl+Alt+Space"));
        assert_eq!(talk["gamepad"][1].as_str(), Some("LeftShoulder+West"));
        assert_eq!(talk["bind"]["Ctrl+1"].as_bool(), Some(true));
        let section =
            text.split("[commands.talk]").nth(1).and_then(|rest| rest.split("\n\n").next());
        let keys: Vec<&str> = section
            .expect("the command has a table")
            .lines()
            .filter_map(|line| line.split_once(" = ").map(|(key, _)| key))
            .filter(|key| ["flags", "shortcut", "global-shortcut", "gamepad", "bind"].contains(key))
            .collect();
        assert_eq!(keys, ["flags", "shortcut", "global-shortcut", "gamepad", "bind"]);
    }

    #[test]
    fn a_type_an_earlier_file_uses_is_left_out() {
        let mut group = note_group();
        group.prefix = "notes".into();
        let earlier = OtherFile { prefix: "note".into(), used: ["note-id".to_owned()].into() };
        let later = OtherFile { prefix: "zebra".into(), used: ["note-summary".to_owned()].into() };
        let text = render(&group, &[earlier, later]);
        assert!(!text.contains("[types.note-id]"));
        assert!(text.contains("[types.note-summary]"));
    }

    #[test]
    fn a_file_reads_back_the_types_its_groups_use() {
        let other = OtherFile::parse(NOTE_FILE, "note").expect("the example is TOML");
        assert_eq!(other.prefix, "note");
        let used: Vec<&str> = other.used.iter().map(String::as_str).collect();
        assert!(used.contains(&"note-id") && used.contains(&"note-summary"));
        assert_eq!(OtherFile::parse("not = [toml", "x"), None);
    }
}
