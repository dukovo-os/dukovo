// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tools a client can call, and what it calls them with.

use app_build::{Error, Result};
use dukui_host::report::Variant;
use dukui_host::shown::{Allowed, Clock, LONG_WORDS, Shown};
use mcp::tool::{Annotations, Tool};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use unic_langid::LanguageIdentifier;

use crate::check;

/// The longest text of an argument, in bytes: longer than any name of a
/// test or a preview, and than what is typed into a search.
const TEXT_MOST: usize = 200;

/// The text sizes that a preview can be shown with, in percent: past what
/// Settings offers on both sides.
const TEXT_SIZES: std::ops::RangeInclusive<u32> = 50..=400;

/// The word for the language of long words, as `dukovo check` calls it.
const LONG: &str = "long-words";

/// What is said of every tool that builds the project.
const BUILDS: &str = "This builds the project on this computer: its build scripts, macros and \
                      tests run with the developer's own access, without a sandbox. Calls that \
                      build run one at a time.";

/// What a client asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    /// The pages that have these words.
    Search(String),
    /// The page at this address.
    Read(String),
    /// Something of the project.
    Project(Asked),
}

/// What a client asks of the project, as the program that does it reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Asked {
    /// What `dukovo check` finds.
    Check,
    /// The results of the tests whose names contain the filter, or of all.
    Test(Option<String>),
    /// The names of the previews.
    Previews,
    /// The picture of one.
    Picture(Look),
}

/// A preview, and how it is to be shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// The preview's name, the name of its function, or its place.
    pub name: String,
    /// The theme.
    pub scheme: Scheme,
    /// The text size in percent.
    pub text_size: Option<u32>,
    /// The language as a BCP 47 tag, or [`LONG`].
    pub language: Option<String>,
    /// Lines run from right to left.
    pub right_to_left: bool,
    /// The window is as narrow as `dukovo check` makes it.
    pub narrow: bool,
    /// The app is refused everything.
    pub refused: bool,
}

/// A theme, by the names `dukovo check` has for them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scheme {
    /// Dark.
    #[default]
    Dark,
    /// Light.
    Light,
    /// High contrast.
    HighContrast,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Words {
    words: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Address {
    page: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    filter: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

impl Call {
    /// The call of the tool `name` with `arguments`.
    ///
    /// # Errors
    ///
    /// If there is no such tool, or it does not take one of them.
    pub fn read(name: &str, arguments: Map<String, Value>) -> Result<Call> {
        Ok(match name {
            "search_docs" => {
                let Words { words } = given(arguments)?;
                Call::Search(text("words", words)?)
            }
            "read_doc" => {
                let Address { page } = given(arguments)?;
                Call::Read(text("page", page)?)
            }
            "check" => {
                let Nothing {} = given(arguments)?;
                Call::Project(Asked::Check)
            }
            "test" => {
                let Filter { filter } = given(arguments)?;
                Call::Project(Asked::Test(filter.map(of_tests).transpose()?.flatten()))
            }
            "list_previews" => {
                let Nothing {} = given(arguments)?;
                Call::Project(Asked::Previews)
            }
            "picture_of_preview" => {
                let look: Look = given(arguments)?;
                look.is_possible()?;
                Call::Project(Asked::Picture(look))
            }
            _ => return Err(Error::new("there is no such tool")),
        })
    }
}

fn given<T: DeserializeOwned>(arguments: Map<String, Value>) -> Result<T> {
    serde_json::from_value(Value::Object(arguments))
        .map_err(|why| Error::new(format!("the arguments are not what the tool takes: {why}")))
}

/// `text`, if it is one line of a length that a person would type.
fn text(name: &str, text: String) -> Result<String> {
    if text.trim().is_empty() {
        return Err(Error::new(format!("`{name}` is empty")));
    }
    if text.len() > TEXT_MOST {
        return Err(Error::new(format!("`{name}` is longer than {TEXT_MOST} bytes")));
    }
    if text.contains(char::is_control) {
        return Err(Error::new(format!("`{name}` holds a control character")));
    }
    Ok(text)
}

/// A filter of tests, which is an argument of `cargo test`: one that begins
/// as an option does would be one. An empty one is none.
fn of_tests(filter: String) -> Result<Option<String>> {
    if filter.is_empty() {
        return Ok(None);
    }
    let filter = text("filter", filter)?;
    if filter.trim_start().starts_with('-') {
        return Err(Error::new("`filter` begins with a hyphen, which no name of a test does"));
    }
    Ok(Some(filter))
}

impl Asked {
    /// Whether the tests' filter is one that [`Call::read`] lets through:
    /// the program that starts Cargo asks again.
    ///
    /// # Errors
    ///
    /// If it is not.
    pub fn is_possible(&self) -> Result<()> {
        match self {
            Asked::Test(Some(filter)) => of_tests(filter.clone()).map(drop),
            Asked::Picture(look) => look.is_possible(),
            Asked::Check | Asked::Test(None) | Asked::Previews => Ok(()),
        }
    }
}

impl Look {
    fn is_possible(&self) -> Result<()> {
        text("name", self.name.clone())?;
        if self.text_size.is_some_and(|size| !TEXT_SIZES.contains(&size)) {
            let (least, most) = (TEXT_SIZES.start(), TEXT_SIZES.end());
            return Err(Error::new(format!("`text_size` is between {least} and {most} percent")));
        }
        match &self.language {
            Some(language) if language != LONG => {
                let language = text("language", language.clone())?;
                language.parse::<LanguageIdentifier>().map(drop).map_err(|_| {
                    Error::new("`language` is no language tag: write `de`, `pt-BR` or `long-words`")
                })
            }
            _ => Ok(()),
        }
    }

    /// What the preview is shown with: as `dukovo check` has it, but for
    /// what was asked. Its clock begins where that of the check does, so the
    /// same code gives the same picture on another day.
    #[must_use]
    pub fn variant(&self) -> Variant {
        let usual = Shown::default();
        let language = match self.language.as_deref() {
            None => usual.language.clone(),
            Some(LONG) => LONG_WORDS.to_string(),
            Some(tag) => tag.to_string(),
        };
        let shown = Shown {
            scheme: match self.scheme {
                Scheme::Dark => dukui_platform::Scheme::Dark,
                Scheme::Light => dukui_platform::Scheme::Light,
                Scheme::HighContrast => dukui_platform::Scheme::HighContrast,
            },
            text: self.text_size.unwrap_or(usual.text),
            language,
            right_to_left: self.right_to_left.then_some(true),
            size: self.narrow.then_some(check::NARROW),
            still: true,
            allowed: if self.refused { Allowed::Nothing } else { Allowed::AsAsked },
            clock: Clock::From(check::CLOCK.into()),
            ..usual
        };
        Variant { name: "picture".into(), shown }
    }
}

/// The tools about the pages, and with `project` those about the app.
#[must_use]
pub fn list(project: bool) -> Vec<Tool> {
    let mut tools = vec![search_docs(), read_doc()];
    if project {
        tools.extend([check_tool(), test(), list_previews(), picture_of_preview()]);
    }
    tools
}

/// A tool whose arguments are `properties`, of which those of `required`
/// must be given.
fn tool(
    name: &str,
    title: &str,
    description: String,
    properties: &Value,
    required: &[&str],
) -> Tool {
    Tool {
        name: name.into(),
        title: Some(title.into()),
        description,
        input: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        output: None,
        annotations: Annotations::default(),
        icons: Vec::new(),
    }
}

/// A tool that reads the pages on the disk and nothing else.
fn reads(tool: Tool) -> Tool {
    let annotations = Annotations { read_only: true, idempotent: true, ..Annotations::default() };
    Tool { annotations, ..tool }
}

/// A tool that builds the project. What the project's own code does then is
/// not known, so it is said to do anything.
fn builds(tool: Tool) -> Tool {
    let annotations = Annotations { destructive: true, open_world: true, ..Annotations::default() };
    Tool { description: format!("{} {BUILDS}", tool.description), annotations, ..tool }
}

fn search_docs() -> Tool {
    reads(tool(
        "search_docs",
        "Search the developer pages",
        "Searches Dukovo's developer pages, which came with the SDK: guides, the reference of \
         DukUI and of what an app can use of the system, and samples. Gives up to 12 pages, the \
         best first, each with its title, its address for `read_doc` and a sentence of it. Read \
         the pages before writing code for Dukovo: they are of the SDK the app is built with."
            .into(),
        &json!({ "words": {
            "type": "string",
            "description": "A name, such as `button`, or a few words, such as `save a file`. A \
                            page is found when it has every one of them.",
        } }),
        &["words"],
    ))
}

fn read_doc() -> Tool {
    reads(tool(
        "read_doc",
        "Read a developer page",
        "Gives one of Dukovo's developer pages as Markdown. A link in it is relative to the \
         page's own address."
            .into(),
        &json!({ "page": {
            "type": "string",
            "description": "The page's address as `search_docs` gives it, such as `news`.",
        } }),
        &["page"],
    ))
}

fn check_tool() -> Tool {
    builds(tool(
        "check",
        "Check the app",
        "Says what is wrong with the app or could be better, as `dukovo check` does: permissions \
         it uses and does not ask for, shortcuts used twice, words that are not translated, and \
         what a person could not read or reach in its previews, in each theme, size and language. \
         Each finding has its file, its line and what to do. It changes no file of the app."
            .into(),
        &json!({}),
        &[],
    ))
}

fn test() -> Tool {
    builds(tool(
        "test",
        "Test the app",
        "Runs the app's tests on this computer and gives what they say. Tests that need a Dukovo \
         are not run."
            .into(),
        &json!({ "filter": {
            "type": "string",
            "description": "Runs only the tests whose names contain this.",
        } }),
        &[],
    ))
}

fn list_previews() -> Tool {
    builds(tool(
        "list_previews",
        "List the app's previews",
        "Gives the name and the place in the code of each of the app's previews, for \
         `picture_of_preview`, and the languages the app is translated to."
            .into(),
        &json!({}),
        &[],
    ))
}

fn picture_of_preview() -> Tool {
    let (least, most) = (TEXT_SIZES.start(), TEXT_SIZES.end());
    builds(tool(
        "picture_of_preview",
        "Take a picture of a preview",
        "Draws one of the app's previews as the code has it now, and gives the picture.".into(),
        &json!({
            "name": {
                "type": "string",
                "description": "The preview, as `list_previews` names it, or its place, such as \
                                `src/editor.rs:12`.",
            },
            "scheme": {
                "type": "string",
                "enum": ["dark", "light", "high-contrast"],
                "description": "The theme. Dark if left out.",
            },
            "text_size": {
                "type": "integer",
                "minimum": least,
                "maximum": most,
                "description": "The size of text in percent. 100 if left out; `dukovo check` looks \
                                at 200 too.",
            },
            "language": {
                "type": "string",
                "description": "A language the app is translated to, as a tag such as `de`, or \
                                `long-words` for longer words than English has.",
            },
            "right_to_left": {
                "type": "boolean",
                "description": "Whether lines run from right to left, as in Arabic.",
            },
            "narrow": {
                "type": "boolean",
                "description": "Whether the window is as narrow as a phone's, 400 points.",
            },
            "refused": {
                "type": "boolean",
                "description": "Whether the app is refused every permission.",
            },
        }),
        &["name"],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, arguments: &Value) -> Result<Call> {
        Call::read(name, arguments.as_object().unwrap().clone())
    }

    #[test]
    fn every_tool_reads_what_its_schema_offers_and_nothing_else() {
        let value = |schema: &Value| match schema["type"].as_str() {
            Some("integer") => json!(200),
            Some("boolean") => json!(true),
            _ => schema["enum"].get(1).cloned().unwrap_or(json!("de")),
        };
        for tool in list(true) {
            let properties = tool.input["properties"].as_object().unwrap();
            let all: Map<String, Value> =
                properties.iter().map(|(name, schema)| (name.clone(), value(schema))).collect();
            Call::read(&tool.name, all.clone()).unwrap();
            let mut more = all.clone();
            more.insert("folder".into(), json!("/"));
            let why = Call::read(&tool.name, more).unwrap_err();
            assert!(why.message.contains("unknown field `folder`"), "{}: {why}", tool.name);
            let least = tool.input["required"].as_array().unwrap();
            let least = least.iter().map(|name| name.as_str().unwrap());
            let least = least.map(|name| (name.to_string(), all[name].clone())).collect();
            Call::read(&tool.name, least).unwrap();
        }
        assert!(read("search_docs", &json!({})).is_err());
        assert!(read("picture_of_preview", &json!({})).is_err());
        assert!(read("sign", &json!({})).is_err());
    }

    #[test]
    fn a_filter_is_never_an_option() {
        for filter in ["-q", "--manifest-path=/x", " --", "-", "--config", "a\nb", "\u{1b}[2J"] {
            assert!(read("test", &json!({ "filter": filter })).is_err(), "{filter:?}");
            assert!(Asked::Test(Some(filter.into())).is_possible().is_err(), "{filter:?}");
        }
        assert!(read("test", &json!({ "filter": "x".repeat(TEXT_MOST + 1) })).is_err());
        let none = Call::Project(Asked::Test(None));
        assert_eq!(read("test", &json!({})).unwrap(), none);
        assert_eq!(read("test", &json!({ "filter": "" })).unwrap(), none);
        let some = Call::Project(Asked::Test(Some("notes::a-b".into())));
        assert_eq!(read("test", &json!({ "filter": "notes::a-b" })).unwrap(), some);
    }

    #[test]
    fn a_picture_is_shown_as_it_is_asked_for() {
        let look = |arguments: Value| -> Result<Shown> {
            match read("picture_of_preview", &arguments)? {
                Call::Project(Asked::Picture(look)) => Ok(look.variant().shown),
                other => panic!("{other:?}"),
            }
        };
        let usual = look(json!({ "name": "a" })).unwrap();
        assert_eq!((usual.text, usual.size, usual.right_to_left), (100, None, None));
        assert_eq!(usual.scheme, dukui_platform::Scheme::Dark);
        let shown = look(json!({
            "name": "a", "scheme": "high-contrast", "text_size": 200, "language": "long-words",
            "right_to_left": true, "narrow": true, "refused": true,
        }))
        .unwrap();
        assert_eq!(shown.scheme, dukui_platform::Scheme::HighContrast);
        assert_eq!((shown.text, &*shown.language), (200, LONG_WORDS));
        assert_eq!((shown.right_to_left, shown.size), (Some(true), Some(check::NARROW)));
        assert_eq!(shown.allowed, Allowed::Nothing);
        assert_eq!(look(json!({ "name": "a", "language": "pt-BR" })).unwrap().language, "pt-BR");
        for wrong in [
            json!({ "name": "" }),
            json!({ "name": "a", "text_size": 5000 }),
            json!({ "name": "a", "scheme": "blue" }),
            json!({ "name": "a", "language": "../../de" }),
        ] {
            assert!(look(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn what_builds_the_project_says_so_and_what_reads_pages_does_not() {
        for tool in list(true) {
            let hints = &tool.annotations;
            let builds = tool.description.contains("without a sandbox");
            assert_eq!(
                builds,
                !["search_docs", "read_doc"].contains(&&*tool.name),
                "{}",
                tool.name
            );
            assert_eq!(hints.read_only, !builds, "{}", tool.name);
            assert_eq!((hints.destructive, hints.open_world), (builds, builds), "{}", tool.name);
        }
        let names: Vec<String> = list(false).into_iter().map(|tool| tool.name).collect();
        assert_eq!(names, ["search_docs", "read_doc"]);
    }
}
