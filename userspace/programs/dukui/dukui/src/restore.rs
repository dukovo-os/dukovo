// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows that come back (sections 21.2 and 21.3 of the design):
//! [`Restore`], which a window's component implements to be opened again
//! with what it held, and the files DukUI keeps its windows in.
//!
//! DukUI has two files of its own in `.dukui/` in the app's data folder:
//!
//! - `windows.toml` holds the windows to open again ([`SavedWindows`]): it
//!   is empty after the person quits the app, and holds the open windows
//!   after they sign out or the app crashes.
//! - `places.toml` holds what every window keeps by itself
//!   ([`Places`]): the last place of each window by its name, and how the
//!   person arranged the windows of each kind.
//!
//! `host/saving.rs` writes them and opens the windows.

use std::any::{Any, TypeId};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use toml::Value;

use crate::chain::SavedMark;
use crate::controls::Bars;
use crate::keep::{KindPlace, Place};
use crate::runtime::Runtime;
use crate::stored::decode;
use crate::stored::encode::{NoForm, Tree, Unknown};
use crate::stored::store::Encode;
use crate::window::{MakeRoot, WindowSpec};
use crate::{Component, Stored};

/// The most named windows whose places are kept: those used longest ago
/// go first.
const MOST_NAMED: usize = 256;

/// The most kinds of windows kept apart, far past any app's.
const MOST_KINDS: usize = 64;

/// The longest name of a window, in bytes: a longer one is no window's
/// lasting name, and is not kept.
const LONGEST_NAME: usize = 1024;

/// A window's component that comes back after the person signs in again,
/// after a restart for an update and after a crash, in an app that lists
/// it with [`App::restores`](crate::App::restores).
///
/// The window comes back where it was, with what `save` kept, and with
/// what DukUI keeps of every window: how far its named scrolls and lists
/// are scrolled, the cursor in its named text controls, the sizes of its
/// splits, the columns of its named tables, and the focus. So `save`
/// keeps only what the component holds.
///
/// ```
/// use dukui::prelude::*;
/// # #[derive(Clone, Debug, PartialEq)] enum EditorCommand {}
/// # impl Commands for EditorCommand {
/// #     fn id(&self) -> &'static str { "" }
/// #     fn attributes(&self) -> dukui::Attributes { dukui::Attributes::new() }
/// # }
/// # impl Component for Editor {
/// #     type Command = EditorCommand;
/// #     fn view(&self) -> Element<EditorCommand> { Element::empty() }
/// #     fn run(&mut self, _: EditorCommand, _: &mut Cx<Self>) {}
/// # }
///
/// struct Editor {
///     file: Option<FileToken>,
///     wrap_lines: bool,
/// }
///
/// #[derive(Stored, Clone, Default)]
/// struct EditorSaved {
///     file: Option<FileToken>,
///     wrap_lines: bool,
/// }
///
/// impl Restore for Editor {
///     type Saved = EditorSaved;
///
///     fn name(&self) -> String {
///         match &self.file {
///             Some(file) => format!("doc:{}", file.window_name()),
///             None => "untitled".to_owned(),
///         }
///     }
///
///     fn save(&self) -> EditorSaved {
///         EditorSaved { file: self.file.clone(), wrap_lines: self.wrap_lines }
///     }
///
///     fn restore(saved: EditorSaved) -> Editor {
///         Editor { file: saved.file, wrap_lines: saved.wrap_lines }
///     }
/// }
/// ```
pub trait Restore: Component {
    /// What is kept of the component. It has the form, the `version` and
    /// the `migrate` of a stored model, so state saved by an older build
    /// of the app comes forward.
    type Saved: Stored;

    /// The window's lasting name, by which the window server puts it back
    /// on the same screen, at the same place and size, and DukUI finds
    /// what it keeps of it: that of what the window shows, such as its
    /// document. Two windows open at once have different names.
    fn name(&self) -> String;

    /// What to keep of the component. It is called when the person signs
    /// out, and at most every 30 seconds while the app changes.
    fn save(&self) -> Self::Saved;

    /// Whether the window is one to open again. A window that answers a
    /// program which waits for it, such as a file chooser, is not.
    fn comes_back(&self) -> bool {
        true
    }

    /// The component that `saved` was kept of. It builds the component
    /// and returns: work it implies, such as reading a file, starts in
    /// [`Component::start`] as a task.
    fn restore(saved: Self::Saved) -> Self;
}

/// How the windows of one component are saved and opened again.
pub(crate) struct Restorer {
    pub(crate) component: TypeId,
    pub(crate) kind: String,
    /// The window's lasting name.
    pub(crate) name: fn(&dyn Any) -> Option<String>,
    /// A copy of what the component keeps, to be encoded off the UI
    /// thread.
    pub(crate) save: fn(&dyn Any) -> Option<Encode>,
    /// The component of what was saved, or why it cannot be read.
    pub(crate) open: fn(Value) -> Result<Reopened, String>,
}

/// A component made of what was saved of it.
pub(crate) struct Reopened {
    pub(crate) make: MakeRoot,
    /// What was saved under keys that this build of the app does not know.
    pub(crate) unknown: Option<Unknown>,
}

impl Restorer {
    pub(crate) fn of<C: Restore>() -> Restorer {
        Restorer {
            component: TypeId::of::<C>(),
            kind: kind_name(std::any::type_name::<C>()),
            name: |component| {
                let name = component.downcast_ref::<C>().filter(|c| c.comes_back())?.name();
                (name.len() <= LONGEST_NAME).then_some(name)
            },
            save: |component| {
                let saved = component.downcast_ref::<C>()?.save();
                Some(Box::new(move || Tree::that_reads_back(&saved)))
            },
            open: |saved| {
                let read: C::Saved = decode::read(saved.clone()).map_err(|why| why.to_string())?;
                let unknown = Tree::of(&read).ok().and_then(|read| Unknown::of(saved, read));
                let component = C::restore(read);
                let make = Box::new(move |runtime: &mut Runtime| runtime.open_root(component));
                Ok(Reopened { make, unknown })
            },
        }
    }
}

/// The name of the kind of window whose root component's type is
/// `type_name`: the type without the modules it is in, so that moving it
/// keeps what was saved of its windows.
pub(crate) fn kind_name(type_name: &str) -> String {
    let mut name = String::new();
    let mut word = String::new();
    for c in type_name.chars() {
        match c {
            ':' => word.clear(),
            _ if c.is_alphanumeric() || c == '_' => word.push(c),
            _ => {
                name.push_str(&word);
                word.clear();
                name.push(c);
            }
        }
    }
    name.push_str(&word);
    name
}

/// The windows to open again, the one used last at the end.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct SavedWindows {
    pub(crate) windows: Vec<SavedWindow>,
}

/// A window to open again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct SavedWindow {
    /// Its component's kind.
    pub(crate) component: String,
    /// Its lasting name.
    pub(crate) name: String,
    /// The options it opened with.
    #[serde(default)]
    pub(crate) options: WindowSpec,
    /// The window it belongs to, by its index among the windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) owner: Option<u32>,
    #[serde(default)]
    pub(crate) place: Place,
    /// The marks of clients and pages on its component and its parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) marks: Vec<SavedMark>,
    /// What its component keeps.
    pub(crate) saved: Value,
}

/// A window being saved: all but what its component keeps, which is
/// encoded off the UI thread.
pub(crate) struct Draft {
    window: Result<Tree, NoForm>,
    component: Encode,
    unknown: Option<Unknown>,
}

impl Draft {
    /// `window`, whose component keeps `component`, and kept `unknown` in
    /// the app's last run beside what this build of the app knows.
    pub(crate) fn new(window: &SavedWindow, component: Encode, unknown: Option<Unknown>) -> Draft {
        Draft { window: Tree::of(window), component, unknown }
    }

    fn tree(self) -> Result<Tree, NoForm> {
        let mut window = self.window?;
        let mut component = (self.component)()?;
        if let Some(unknown) = &self.unknown {
            component.keep_unknown(unknown);
        }
        if let Tree::Record(fields) = &mut window {
            fields.insert("saved".to_owned(), component);
        }
        Ok(window)
    }
}

/// The list of the windows of `drafts`, as [`SavedWindows`] reads it.
///
/// # Errors
///
/// When what one of the components keeps has no stored form: a list
/// without its window would close it, so the last list stays.
pub(crate) fn list_of(drafts: Vec<Draft>) -> Result<Tree, NoForm> {
    let windows: Result<Vec<Tree>, NoForm> = drafts.into_iter().map(Draft::tree).collect();
    Ok(Tree::Record(BTreeMap::from([("windows".to_owned(), Tree::List(windows?))])))
}

/// What the app's windows keep by themselves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct Places {
    /// What the windows of each kind have in common, by the kind's name.
    pub(crate) kinds: BTreeMap<String, KindPlace>,
    /// The last place of each window, the one used last at the end.
    windows: Vec<LastPlace>,
}

/// Where a window was left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct LastPlace {
    component: String,
    /// The window's lasting name; none for the window of a component that
    /// gives none, whose last one is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    place: Place,
}

impl LastPlace {
    fn is(&self, kind: &str, name: Option<&str>) -> bool {
        self.component == kind && self.name.as_deref() == name
    }
}

impl Places {
    /// What a window of `kind` with the lasting name `name` starts with:
    /// what it kept last, unless `open` says such a window is open now,
    /// or else what the windows of its kind have in common.
    pub(crate) fn of(&self, kind: &str, name: Option<&str>, open: bool) -> Place {
        let last = self.windows.iter().find(|last| !open && last.is(kind, name));
        let common = || self.kinds.get(kind).map(KindPlace::place);
        last.map(|last| last.place.clone()).or_else(common).unwrap_or_default()
    }

    /// How the command bars of the windows of `kind` are arranged.
    pub(crate) fn bars(&self, kind: &str) -> Bars {
        self.kinds.get(kind).map_or_else(Bars::default, |kind| kind.bars.clone())
    }

    /// Keeps `place` as that of the window of `kind` named `name`, which
    /// was used last of all those kept, and `bars` as how the bars of its
    /// kind are arranged.
    pub(crate) fn keep(&mut self, kind: &str, name: Option<&str>, place: Place, bars: &Bars) {
        if self.kinds.len() < MOST_KINDS || self.kinds.contains_key(kind) {
            let common = self.kinds.entry(kind.to_owned()).or_default();
            common.follow(&place);
            common.bars.clone_from(bars);
        }
        self.windows.retain(|last| !last.is(kind, name));
        if self.windows.len() >= MOST_NAMED {
            self.windows.remove(0);
        }
        let name = name.map(str::to_owned);
        self.windows.push(LastPlace { component: kind.to_owned(), name, place });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DateTime;
    use crate::keep::{Kept, ScrollPlace, SplitPlace};

    fn scrolled(down: f64) -> Place {
        let scroll = Some(ScrollPlace { across: 0.0, down });
        let mut place = Place::default();
        place.keep("\"notes\"", &Kept { scroll, ..Kept::default() });
        place
            .splits
            .insert("\"panes\"".to_owned(), SplitPlace { widths: vec![down], folded: Vec::new() });
        place
    }

    #[test]
    fn a_kind_is_named_without_its_modules() {
        assert_eq!(kind_name("notes::editor::Editor"), "Editor");
        assert_eq!(kind_name("notes::Pane<notes::a::List, u8>"), "Pane<List, u8>");
        assert_eq!(kind_name("Editor"), "Editor");
    }

    #[test]
    fn a_window_starts_where_it_was_left_and_another_with_the_arrangement() {
        let mut places = Places::default();
        places.keep("Editor", Some("a"), scrolled(10.0), &Bars::default());
        places.keep("Editor", Some("b"), scrolled(20.0), &Bars::default());
        assert_eq!(places.of("Editor", Some("a"), false), scrolled(10.0));
        let other = places.of("Editor", Some("c"), false);
        assert!(other.elements.is_empty());
        assert_eq!(other.splits, scrolled(20.0).splits, "as the last one arranged it");
        let second = places.of("Editor", Some("a"), true);
        assert!(second.elements.is_empty(), "the window of that name is open");
        assert_eq!(places.of("Viewer", None, false), Place::default());
    }

    #[test]
    fn the_places_of_windows_used_longest_ago_go_first() {
        let mut places = Places::default();
        for number in 0..MOST_NAMED {
            places.keep("Editor", Some(&number.to_string()), Place::default(), &Bars::default());
        }
        places.keep("Editor", Some("0"), scrolled(1.0), &Bars::default());
        places.keep("Editor", Some("new"), Place::default(), &Bars::default());
        assert_eq!(places.windows.len(), MOST_NAMED);
        let has = |name: &str| places.windows.iter().any(|last| last.is("Editor", Some(name)));
        assert!(has("0") && has("new") && !has("1"));
    }

    #[test]
    fn what_is_saved_reads_back_the_same() {
        let mut places = Places::default();
        places.keep("Editor", Some("a"), scrolled(10.0), &Bars::default());
        places.keep("Viewer", None, scrolled(2.5), &Bars::default());
        let read: Places = decode::read(Tree::of(&places).unwrap().into_value()).unwrap();
        assert_eq!(read, places);

        let saved = Value::Table(toml::toml! { text = "kept" });
        let spec = WindowSpec {
            size: Some((320.0, 200.5)),
            aspect_ratio: Some(2.0),
            kind: crate::WindowKind::Utility,
            tab_group: Some("timers".to_owned()),
            owned: true,
            ..WindowSpec::default()
        };
        let window = SavedWindow {
            component: "Editor".to_owned(),
            name: "a".to_owned(),
            options: spec,
            owner: Some(1),
            place: scrolled(3.0),
            saved,
            marks: vec![SavedMark::of_another_program("windows.toml", Some(DateTime::UNIX_EPOCH))],
        };
        let windows = SavedWindows { windows: vec![window] };
        let read: SavedWindows = decode::read(Tree::of(&windows).unwrap().into_value()).unwrap();
        assert_eq!(read, windows);
    }
}
