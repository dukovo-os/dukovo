// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo words`: how much of each language an app has, and the files of
//! a new one.
//!
//! An app's English messages are in `i18n/en-US/*.ftl`, a translation in
//! `i18n/<language>/*.ftl`, and DukUI shows the English of each message a
//! translation does not have. So the place `words add` leaves for a
//! message is a comment: the English, and below it `# id =`. A message
//! with an empty value is no Fluent, and one that is `""` would show as
//! nothing. A place that is filled in loses its `#` and becomes the
//! message.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};
use fluent_syntax::ast::{self, Entry};
use fluent_syntax::parser::ParserError;
use fluent_syntax::serializer;
use serde_json::{Value, json};
use unic_langid::LanguageIdentifier;

use crate::Env;
use crate::cli::{Command, Given};
use crate::outside;
use crate::project::init::with_line_ends_of;
use crate::say::{Say, Tone, printable, wrap};
use crate::work;

/// `dukovo words`.
pub const WORDS: Command = Command {
    name: "words",
    group: None,
    operands: "",
    brief: "how much of each language is there",
    help: "Says for each language of the app how many of the messages of i18n/en-US it\n\
           has, which are missing and which have an argument too many or too few.",
    flags: &[],
    words: &[ADD],
    run: Some(list),
};

const ADD: Command = Command {
    name: "add",
    group: None,
    operands: "LANGUAGE",
    brief: "write the files of a language",
    help: "Writes i18n/LANGUAGE, where LANGUAGE is a BCP 47 tag such as de or pt-BR,\n\
           with a place for each message below its English. What the files hold\n\
           already stays, and only what is missing is added.",
    flags: &[],
    words: &[],
    run: Some(add),
};

/// The language the app's words are written in.
const ENGLISH: &str = "en-US";

/// The folder of the languages, beside the app's `Cargo.toml`.
const FOLDER: &str = "i18n";

/// More Fluent files than an app splits one language into.
const FILES_MOST: usize = 64;

/// More languages than are written today.
const LANGUAGES_MOST: usize = 512;

/// A megabyte of messages in one file is far more than a person reads.
const FILE_MOST: u64 = 1 << 20;

/// The variables each part of a message uses, the value under the empty
/// name, which no attribute can have.
type Parts = BTreeMap<String, Uses>;

/// What one part of a message uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Uses {
    variables: BTreeSet<String>,
    /// The messages it places, each with the part: they are formatted with
    /// the same arguments.
    placed: BTreeSet<(String, String)>,
}

/// An English message.
struct Message {
    id: String,
    parts: Parts,
    /// The comment that holds its English and the place for a translation.
    place: String,
}

/// What the Fluent files of one language hold.
#[derive(Default)]
struct Language {
    messages: BTreeMap<String, Parts>,
    /// The messages that have a place and no translation yet.
    places: BTreeSet<String>,
    /// What is wrong with a file, a sentence each.
    broken: Vec<String>,
}

/// How a translation stands against the English.
#[derive(Debug, Default, PartialEq, Eq)]
struct Count {
    /// The English messages it has whole.
    present: usize,
    /// What it has no words for: `save`, or `save.title` of a message it
    /// has without that attribute.
    missing: Vec<String>,
    /// The messages whose arguments are not the English's.
    arguments: Vec<Arguments>,
}

/// The arguments a translated part of a message gets wrong.
#[derive(Debug, PartialEq, Eq)]
struct Arguments {
    message: String,
    /// Those of the English it leaves out.
    missing: Vec<String>,
    /// Those the English does not have.
    extra: Vec<String>,
}

/// The `.ftl` files of `folder`, by name.
fn files(folder: &Path) -> Result<Vec<PathBuf>> {
    let context = || format!("reading {}", folder.display());
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).context(context)? {
        let path = entry.context(context)?.path();
        if path.extension().is_some_and(|extension| extension == "ftl") && path.is_file() {
            files.push(path);
        }
    }
    if files.len() > FILES_MOST {
        return Err(Error::new(format!(
            "{} has more than {FILES_MOST} Fluent files",
            folder.display()
        )));
    }
    files.sort();
    Ok(files)
}

/// The line of `text` where `error` is, the first being 1.
fn line_of(text: &str, error: &ParserError) -> usize {
    text.as_bytes().iter().take(error.pos.start).filter(|byte| **byte == b'\n').count() + 1
}

/// The entries of `text`, and the lines that are no Fluent.
fn parse(text: &str) -> (ast::Resource<&str>, Vec<usize>) {
    if let Some(at) = app_build::project::nests_too_deep(text) {
        let line = text.as_bytes().iter().take(at).filter(|byte| **byte == b'\n').count() + 1;
        return (ast::Resource { body: Vec::new() }, vec![line]);
    }
    match fluent_syntax::parser::parse(text) {
        Ok(resource) => (resource, Vec::new()),
        Err((resource, errors)) => {
            (resource, errors.iter().map(|error| line_of(text, error)).collect())
        }
    }
}

/// The app's English messages, each file's by its name.
fn english(app: &Path) -> Result<Vec<(String, Vec<Message>)>> {
    let folder = app.join(FOLDER).join(ENGLISH);
    if !folder.is_dir() {
        return Err(Error::new(format!("there is no {FOLDER}/{ENGLISH} in the app")).hint(
            format!(
                "The words the app shows go in {FOLDER}/{ENGLISH}/main.ftl beside its Cargo.toml."
            ),
        ));
    }
    let mut all = Vec::new();
    for path in files(&folder)? {
        let text = outside::read(&path, FILE_MOST)?;
        let (resource, broken) = parse(&text);
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(line) = broken.first() {
            return Err(Error::new(format!(
                "{FOLDER}/{ENGLISH}/{name}: line {line} is not valid Fluent"
            )));
        }
        let messages = resource.body.into_iter().filter_map(|entry| match entry {
            Entry::Message(message) => Some(english_message(message)),
            _ => None,
        });
        all.push((name, messages.collect()));
    }
    Ok(all)
}

fn english_message(mut message: ast::Message<&str>) -> Message {
    message.comment = None;
    let id = message.id.name.to_string();
    let parts = parts_of(&message);
    let attributes: Vec<String> =
        message.attributes.iter().map(|attribute| attribute.id.name.to_string()).collect();
    let resource = ast::Resource { body: vec![Entry::Message(message)] };
    let written = serializer::serialize(&resource);
    let place = place(&id, &attributes, &written);
    Message { id, parts, place }
}

/// The comment a translation of the message `id` is written under: its
/// English as `written`, indented, then `id =` for each part to fill.
fn place(id: &str, attributes: &[String], written: &str) -> String {
    let written = written.strip_prefix(id).and_then(|rest| rest.strip_prefix(" =")).unwrap_or("");
    let mut place = String::new();
    for (i, line) in written.trim_end().lines().enumerate() {
        match (i, line.trim().is_empty()) {
            // The value begins beside the `=` or on the lines below.
            (0, true) => {}
            (0, false) => place.push_str(&format!("#     {}\n", line.trim_start())),
            (_, true) => place.push_str("#\n"),
            (_, false) => place.push_str(&format!("# {line}\n")),
        }
    }
    place.push_str(&format!("# {id} =\n"));
    for attribute in attributes {
        place.push_str(&format!("#     .{attribute} =\n"));
    }
    place
}

fn parts_of(message: &ast::Message<&str>) -> Parts {
    let value = message.value.as_ref().map(|pattern| (String::new(), uses(pattern)));
    let attributes = message
        .attributes
        .iter()
        .map(|attribute| (attribute.id.name.to_string(), uses(&attribute.value)));
    value.into_iter().chain(attributes).collect()
}

fn uses(pattern: &ast::Pattern<&str>) -> Uses {
    let mut uses = Uses::default();
    walk_pattern(pattern, &mut uses);
    uses
}

fn walk_pattern(pattern: &ast::Pattern<&str>, uses: &mut Uses) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            walk_expression(expression, uses);
        }
    }
}

fn walk_expression(expression: &ast::Expression<&str>, uses: &mut Uses) {
    match expression {
        ast::Expression::Select { selector, variants } => {
            walk_inline(selector, uses);
            for variant in variants {
                walk_pattern(&variant.value, uses);
            }
        }
        ast::Expression::Inline(inline) => walk_inline(inline, uses),
    }
}

fn walk_inline(inline: &ast::InlineExpression<&str>, uses: &mut Uses) {
    use ast::InlineExpression as Inline;
    let arguments = match inline {
        Inline::VariableReference { id } => {
            uses.variables.insert(id.name.to_string());
            None
        }
        Inline::MessageReference { id, attribute } => {
            let attribute = attribute.as_ref().map_or("", |attribute| attribute.name);
            uses.placed.insert((id.name.to_string(), attribute.to_string()));
            None
        }
        Inline::Placeable { expression } => {
            walk_expression(expression, uses);
            None
        }
        Inline::FunctionReference { arguments, .. } => Some(arguments),
        Inline::TermReference { arguments, .. } => arguments.as_ref(),
        Inline::StringLiteral { .. } | Inline::NumberLiteral { .. } => None,
    };
    if let Some(arguments) = arguments {
        for argument in &arguments.positional {
            walk_inline(argument, uses);
        }
        for named in &arguments.named {
            walk_inline(&named.value, uses);
        }
    }
}

/// The variables `uses` needs, with those of the messages it places, as
/// `messages` have them, and theirs.
fn variables(uses: &Uses, messages: &dyn Fn(&str) -> Option<Parts>) -> BTreeSet<String> {
    let mut all = uses.variables.clone();
    let mut seen = BTreeSet::new();
    let mut next: Vec<(String, String)> = uses.placed.iter().cloned().collect();
    while let Some(reference) = next.pop() {
        if !seen.insert(reference.clone()) {
            continue;
        }
        let (id, attribute) = reference;
        if let Some(placed) = messages(&id).and_then(|mut parts| parts.remove(&attribute)) {
            all.extend(placed.variables);
            next.extend(placed.placed);
        }
    }
    all
}

/// Whether the comment line `line` is the place of a message, and whose.
fn place_of(line: &str) -> Option<&str> {
    let (id, _) = line.split_once(" =")?;
    let letters = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (id.starts_with(|c: char| c.is_ascii_alphabetic()) && id.chars().all(letters)).then_some(id)
}

/// Adds what the file `text` holds to `language`.
fn read_into(language: &mut Language, name: &str, text: &str) {
    let (resource, broken) = parse(text);
    if let Some(line) = broken.first() {
        language.broken.push(format!("{name}: line {line} is not valid Fluent"));
    }
    for entry in resource.body {
        let comment = match entry {
            Entry::Message(message) => {
                language.messages.insert(message.id.name.to_string(), parts_of(&message));
                message.comment
            }
            Entry::Term(term) => term.comment,
            Entry::Comment(comment)
            | Entry::GroupComment(comment)
            | Entry::ResourceComment(comment) => Some(comment),
            // A message somebody is writing, such as `save =`, has its
            // place too.
            Entry::Junk { content } => {
                language.places.extend(content.lines().filter_map(place_of).map(str::to_string));
                None
            }
        };
        let lines = comment.into_iter().flat_map(|comment| comment.content);
        language.places.extend(lines.filter_map(place_of).map(str::to_string));
    }
}

/// What the files of the language folder `folder` hold.
fn language(folder: &Path) -> Result<Language> {
    let mut language = Language::default();
    if !folder.is_dir() {
        return Ok(language);
    }
    let folder_name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    for path in files(folder)? {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let name = printable(&format!("{FOLDER}/{folder_name}/{file}"), 200);
        read_into(&mut language, &name, &outside::read(&path, FILE_MOST)?);
    }
    Ok(language)
}

/// How `translation` stands against the English messages.
fn count(english: &[&Message], translation: &Language) -> Count {
    let original = |id: &str| {
        english.iter().find(|message| message.id == id).map(|message| message.parts.clone())
    };
    // A message it places and does not have is read in English.
    let translated = |id: &str| translation.messages.get(id).cloned().or_else(|| original(id));
    let mut count = Count::default();
    for message in english {
        let Some(parts) = translation.messages.get(&message.id) else {
            count.missing.push(message.id.clone());
            continue;
        };
        let before = count.missing.len();
        for (attribute, wanted) in &message.parts {
            let shown = if attribute.is_empty() {
                message.id.clone()
            } else {
                format!("{}.{attribute}", message.id)
            };
            let Some(has) = parts.get(attribute) else {
                count.missing.push(shown);
                continue;
            };
            let wanted = variables(wanted, &original);
            let has = variables(has, &translated);
            if wanted != has {
                count.arguments.push(Arguments {
                    message: shown,
                    missing: wanted.difference(&has).cloned().collect(),
                    extra: has.difference(&wanted).cloned().collect(),
                });
            }
        }
        if count.missing.len() == before {
            count.present += 1;
        }
    }
    count
}

/// The language `tag` names: a BCP 47 tag whose first part is a language's
/// code of two or three letters.
fn tag(tag: &str) -> Option<LanguageIdentifier> {
    let first = tag.split('-').next()?;
    let coded = (2..=3).contains(&first.len()) && !tag.contains('_');
    coded.then(|| tag.parse().ok()).flatten()
}

/// The language folders of the app besides English, by name, and the names
/// that are no language.
fn languages(app: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let folder = app.join(FOLDER);
    let context = || format!("reading {}", folder.display());
    let (mut languages, mut others) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(&folder).context(context)?.take(LANGUAGES_MOST) {
        let entry = entry.context(context)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ENGLISH || !entry.path().is_dir() {
            continue;
        }
        // DukUI reads every folder whose name parses, so those count.
        if name.parse::<LanguageIdentifier>().is_ok() {
            languages.push(name);
        } else {
            others.push(printable(&name, 100));
        }
    }
    languages.sort();
    others.sort();
    Ok((languages, others))
}

fn list(env: &Env, _given: &Given) -> Result<()> {
    list_of(env.say, &work::app_folder(env)?)
}

fn list_of(say: Say, app: &Path) -> Result<()> {
    let files = english(app)?;
    let english: Vec<&Message> = files.iter().flat_map(|(_, messages)| messages).collect();
    let total = english.len();
    let messages = if total == 1 { "message" } else { "messages" };
    say.lines(&format!("{ENGLISH:9}{total} {messages}"));
    say.object(&json!({ "kind": "language", "language": ENGLISH, "messages": total }));
    let (languages, others) = languages(app)?;
    let mut missing = false;
    for name in &languages {
        let translation = language(&app.join(FOLDER).join(name))?;
        let count = count(&english, &translation);
        missing |= !count.missing.is_empty();
        say.lines(&report(say, name, &count, &translation.broken, total));
        say.object(&json!({
            "kind": "language", "language": name, "messages": count.present, "of": total,
            "missing": count.missing,
            "arguments": count.arguments.iter().map(arguments_json).collect::<Vec<_>>(),
            "broken": translation.broken,
        }));
    }
    for name in others {
        let text = format!("{FOLDER}/{name} is no language: a folder is named by its BCP 47 tag");
        say.news(Tone::Notice, "ignored", &text, &[("folder", name.into())]);
    }
    if languages.is_empty() {
        say.lines("\n`dukovo words add de` writes the files of a language, here German.");
    } else if missing {
        say.lines("\n`dukovo words add LANGUAGE` writes a place for each missing message.");
    }
    Ok(())
}

fn arguments_json(arguments: &Arguments) -> Value {
    json!({
        "message": arguments.message,
        "missing": arguments.missing,
        "extra": arguments.extra,
    })
}

/// What a person reads about the language `name`.
fn report(say: Say, name: &str, count: &Count, broken: &[String], total: usize) -> String {
    let whole = count.missing.is_empty() && count.arguments.is_empty() && broken.is_empty();
    let tone = if whole { Tone::Good } else { Tone::Notice };
    let space = " ".repeat(9_usize.saturating_sub(name.len()).max(1));
    let mut text = format!("{}{space}{} of {total} messages", say.tone(tone, name), count.present);
    if !count.missing.is_empty() {
        for (i, line) in wrap(&count.missing.join(", "), 62).iter().enumerate() {
            let label = if i == 0 { "missing:" } else { "" };
            text.push_str(&format!("\n         {label:9}{line}"));
        }
    }
    for Arguments { message, missing, extra } in &count.arguments {
        for name in missing {
            text.push_str(&format!("\n         {message}: ${name} is missing"));
        }
        for name in extra {
            text.push_str(&format!("\n         {message}: ${name} is one too many"));
        }
    }
    for why in broken {
        text.push_str(&format!("\n         {why}"));
    }
    text
}

/// The comment at the head of a new file.
fn head(language: &str) -> String {
    format!(
        "### The app's words in {language}. Each message stands under its English:\n\
         ### write it after the `=` and take the `#` and one space off each line.\n"
    )
}

/// `held`, what a file holds already, with `places` after it.
fn with_places(held: &str, language: &str, places: &[&str]) -> String {
    let mut text = if held.is_empty() { head(language) } else { held.to_string() };
    for place in places {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        if !text.ends_with("\n\n") {
            text.push('\n');
        }
        text.push_str(place);
    }
    text
}

fn add(env: &Env, given: &Given) -> Result<()> {
    let typed = given.only_operand("the language's tag")?;
    let app = work::app_folder(env)?;
    add_to(env.say, &app, typed)
}

fn add_to(say: Say, app: &Path, typed: &str) -> Result<()> {
    let wanted = tag(typed).ok_or_else(|| {
        Error::new(format!("`{}` is no language's tag", printable(typed, 100)))
            .hint("A BCP 47 tag begins with the language's code: de, pt-BR, zh-Hant.")
    })?;
    if wanted == ENGLISH {
        return Err(Error::new(format!(
            "{ENGLISH} is the app's own words, which every translation is made from"
        )));
    }
    let files = english(app)?;
    let (folders, _) = languages(app)?;
    // A folder that names the language in another case is that language's.
    let name = folders
        .into_iter()
        .find(|name| name.parse::<LanguageIdentifier>().is_ok_and(|held| held == wanted))
        .unwrap_or_else(|| wanted.to_string());
    let folder = app.join(FOLDER).join(&name);
    let held = language(&folder)?;
    let mut added = 0;
    for (file, messages) in &files {
        let places: Vec<&str> = messages
            .iter()
            .filter(|message| {
                !held.messages.contains_key(&message.id) && !held.places.contains(&message.id)
            })
            .map(|message| message.place.as_str())
            .collect();
        if places.is_empty() {
            continue;
        }
        let path = folder.join(file);
        let before = if path.exists() { outside::read(&path, FILE_MOST)? } else { String::new() };
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        let after = with_line_ends_of(&before, with_places(&before, &name, &places));
        outside::replace(&path, after.as_bytes())?;
        let shown = format!("{FOLDER}/{name}/{}", printable(file, 100));
        let count = places.len();
        let noun = if count == 1 { "message" } else { "messages" };
        say.news(
            Tone::Good,
            if before.is_empty() { "written" } else { "added" },
            &format!("{shown}: {count} {noun} to translate"),
            &[("file", shown.clone().into()), ("messages", count.into())],
        );
        added += count;
    }
    if added == 0 {
        say.done("kept", &format!("{FOLDER}/{name} has a place for every message"));
    }
    let english: Vec<&Message> = files.iter().flat_map(|(_, messages)| messages).collect();
    for part in count(&english, &held).missing {
        if let Some((message, attribute)) = part.split_once('.') {
            say.news(
                Tone::Notice,
                "missing",
                &format!("`{message}` has no .{attribute}: add it below the message"),
                &[("message", part.clone().into())],
            );
        }
    }
    for why in &held.broken {
        say.news(Tone::Notice, "broken", why, &[]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;
    use crate::say::Form;

    const MAIN: &str = "\
# The first thing a person reads.
hello = Hello, { $name }!
save = Save
    .title = Saves the note
notes =
    { $count ->
        [one] One note
       *[other] { $count } notes
    }
search =
    .placeholder = Find a note
-brand = Dukovo
";

    fn app(name: &str) -> Scratch {
        let app = Scratch::new(name);
        app.write("i18n/en-US/main.ftl", MAIN);
        app
    }

    fn quiet() -> Say {
        Say::new(Form::Quiet, false)
    }

    fn counted(app: &Scratch, folder: &str) -> Count {
        let files = english(&app.0).unwrap();
        let english: Vec<&Message> = files.iter().flat_map(|(_, messages)| messages).collect();
        count(&english, &language(&app.0.join("i18n").join(folder)).unwrap())
    }

    #[test]
    fn a_new_language_has_each_message_s_english_above_an_empty_place() {
        let app = app("words-new");
        add_to(quiet(), &app.0, "de").unwrap();
        let written = app.text("i18n/de/main.ftl");
        assert_eq!(
            written,
            head("de")
                + "\n#     Hello, { $name }!\n# hello =\n\
                   \n#     Save\n#     .title = Saves the note\n# save =\n#     .title =\n\
                   \n#     { $count ->\n#         [one] One note\n#        *[other] { $count } notes\n\
                   #     }\n# notes =\n\
                   \n#     .placeholder = Find a note\n# search =\n#     .placeholder =\n"
        );
        // It is valid Fluent with no message, so every one falls back to
        // English.
        let (resource, broken) = parse(&written);
        assert!(broken.is_empty());
        assert!(resource.body.iter().all(|entry| !matches!(entry, Entry::Message(_))));
        assert_eq!(counted(&app, "de").present, 0);
    }

    #[test]
    fn a_place_filled_in_is_the_message() {
        let app = app("words-filled");
        add_to(quiet(), &app.0, "de").unwrap();
        let filled = app
            .text("i18n/de/main.ftl")
            .replace("# save =\n#     .title =\n", "save = Sichern\n    .title = Sichert\n");
        app.write("i18n/de/main.ftl", &filled);
        let count = counted(&app, "de");
        assert_eq!(
            (count.present, count.missing),
            (1, vec!["hello".into(), "notes".into(), "search".into()])
        );
    }

    #[test]
    fn what_a_file_holds_is_kept_and_only_what_is_missing_is_added() {
        let app = app("words-kept");
        let held = "hello = Hallo, { $name }!";
        app.write("i18n/de/main.ftl", held);
        app.write("i18n/de/more.ftl", "save = Sichern\n# notes =\nsearch =\n");
        add_to(quiet(), &app.0, "de").unwrap();
        assert_eq!(app.text("i18n/de/main.ftl"), held, "each message has its place");
        app.write("i18n/de/more.ftl", "save = Sichern\n");
        add_to(quiet(), &app.0, "de").unwrap();
        let written = app.text("i18n/de/main.ftl");
        assert!(written.starts_with("hello = Hallo, { $name }!\n\n#     {"), "{written}");
        assert!(written.contains("# notes =\n") && written.contains("# search =\n"));
        assert!(!written.contains("# save =") && !written.contains("# hello ="));
        // Once more, and nothing changes.
        add_to(quiet(), &app.0, "de").unwrap();
        assert_eq!(app.text("i18n/de/main.ftl"), written);
    }

    #[test]
    fn each_english_file_has_a_file_of_its_name() {
        let app = app("words-files");
        app.write("i18n/en-US/menu.ftl", "quit = Quit\n");
        add_to(quiet(), &app.0, "PT-br").unwrap();
        assert!(app.text("i18n/pt-BR/menu.ftl").ends_with("\n#     Quit\n# quit =\n"));
        assert!(app.text("i18n/pt-BR/main.ftl").contains("# hello =\n"));
    }

    #[test]
    fn missing_messages_and_wrong_arguments_are_named() {
        let app = app("words-count");
        app.write(
            "i18n/sv/main.ftl",
            "hello = Hej { $nmae }\nsave = Spara\nnotes = { $count } anteckningar\n",
        );
        let count = counted(&app, "sv");
        assert_eq!(count.present, 2);
        assert_eq!(count.missing, ["save.title", "search"]);
        assert_eq!(
            count.arguments,
            [Arguments {
                message: "hello".into(),
                missing: vec!["name".into()],
                extra: vec!["nmae".into()],
            }]
        );
        let report = report(quiet(), "sv", &count, &[], 4);
        assert_eq!(
            report,
            "sv       2 of 4 messages\n         missing: save.title, search\n\
             \x20        hello: $name is missing\n         hello: $nmae is one too many"
        );
    }

    #[test]
    fn a_placed_message_brings_its_arguments() {
        let app = Scratch::new("words-placed");
        app.write("i18n/en-US/main.ftl", "who = { $name }\nhello = Hello { who }\n");
        app.write("i18n/de/main.ftl", "hello = Hallo { $name }\n");
        let count = counted(&app, "de");
        assert_eq!((count.present, count.arguments), (1, Vec::new()));
    }

    #[test]
    fn a_broken_file_is_said_with_its_line_and_its_places_are_not_written_twice() {
        let app = app("words-broken");
        app.write("i18n/de/main.ftl", "hello = Hallo\n\nsave =\n");
        let held = language(&app.0.join("i18n/de")).unwrap();
        assert_eq!(held.broken, ["i18n/de/main.ftl: line 3 is not valid Fluent"]);
        add_to(quiet(), &app.0, "de").unwrap();
        assert_eq!(app.text("i18n/de/main.ftl").matches("save =").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_translation_is_not_written_through_a_link() {
        let app = app("words-link");
        app.write("elsewhere", "hello = Hallo, { $name }!\n");
        std::fs::create_dir_all(app.0.join("i18n/de")).unwrap();
        std::os::unix::fs::symlink(app.0.join("elsewhere"), app.0.join("i18n/de/main.ftl"))
            .unwrap();
        add_to(quiet(), &app.0, "de").unwrap();
        assert_eq!(app.text("elsewhere"), "hello = Hallo, { $name }!\n");
        assert!(app.text("i18n/de/main.ftl").contains("# save ="));
    }

    #[test]
    fn a_language_is_a_bcp_47_tag() {
        for good in ["de", "pt-BR", "zh-Hant-TW", "ast", "es-419", "ca-valencia"] {
            assert!(tag(good).is_some(), "{good}");
        }
        for bad in ["", "d", "german", "de_DE", "de-", "../de", "de/..", "12"] {
            assert!(tag(bad).is_none(), "{bad}");
        }
        let app = app("words-tag");
        assert!(add_to(quiet(), &app.0, "en-us").unwrap_err().message.contains("en-US"));
        assert!(add_to(quiet(), &app.0, "german").is_err());
    }

    #[test]
    fn a_folder_that_is_no_language_is_named_apart() {
        let app = app("words-folders");
        app.write("i18n/de/main.ftl", "");
        app.write("i18n/not a language/main.ftl", "");
        let found = languages(&app.0).unwrap();
        assert_eq!(found, (vec!["de".to_string()], vec!["not a language".to_string()]));
        list_of(quiet(), &app.0).unwrap();
        let without = Scratch::new("words-none");
        assert!(list_of(quiet(), &without.0).unwrap_err().hint.unwrap().contains("main.ftl"));
    }

    #[test]
    fn a_file_with_crlf_line_ends_keeps_them() {
        let app = app("words-crlf");
        app.write("i18n/de/main.ftl", "hello = Hallo, { $name }!\r\n");
        add_to(quiet(), &app.0, "de").unwrap();
        let text = app.text("i18n/de/main.ftl");
        assert_eq!(text.matches("\r\n").count(), text.matches('\n').count(), "{text:?}");
    }
}
