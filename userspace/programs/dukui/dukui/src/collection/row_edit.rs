// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a collection renames its items in place, as `.edit_row` and
//! `.edit_row_with` give it (section 13.1 of the design): where an item's
//! name comes from, the command that changes it, how much of the name the
//! field opens with selected, and what is wrong with a name being typed.
//! `rename.rs` is what the list does with it.

use std::any::Any;
use std::fmt::Debug;
use std::hash::Hash;
use std::rc::Rc;

use crate::command::Route;
use crate::element::Act;
use crate::key::ElementKey;
use crate::text::Text;
use crate::{Commands, Component};

/// A method that reads an item's name by its key.
type NameOf<T, K> = Rc<dyn Fn(&T, &K) -> Text>;

/// A method that says what is wrong with a name typed for an item.
type Check<T, K> = Rc<dyn Fn(&T, &K, &str) -> Option<Text>>;

/// A method that says how much of an item's name, in bytes from its start,
/// is selected as the field opens.
type Selects<T, K> = Rc<dyn Fn(&T, &K, &str) -> usize>;

/// How the items of a list, a table, a tree or a grid list are renamed in
/// place, made with [`row_edit`] for `.edit_row_with`: `T` is the component,
/// `K` the items' keys and `C` the component's commands.
pub struct RowEdit<T, K, C> {
    name_of: NameOf<T, K>,
    make: Rc<dyn Fn(K, String) -> C>,
    selects: Option<Selects<T, K>>,
    check: Option<Check<T, K>>,
    cancel: Option<Rc<dyn Fn(K) -> Option<C>>>,
    how: RenameBy,
}

/// How a person renames items in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RenameBy {
    /// A second, slow press on the name of a selected item opens the field.
    pub(crate) slow_press: bool,
    /// Tab in the field goes on to the next item.
    pub(crate) tab_goes_on: bool,
    /// F2 and the standard Rename are left to the window.
    pub(crate) by_window: bool,
}

/// What a collection does with its [`RowEdit`], whose types it does not
/// know: `owner` is the component, and a key is that of an item.
pub(crate) trait Renames {
    /// The name of the item.
    fn name(&self, owner: &dyn Any, key: &ElementKey) -> Option<Text>;

    /// What is wrong with `name` as the item's new one.
    fn problem(&self, owner: &dyn Any, key: &ElementKey, name: &str) -> Option<Text>;

    /// The command that gives the item its new `name`.
    fn command(&self, key: &ElementKey, name: String) -> Option<Act>;

    /// The command for a draft that was dropped.
    fn canceled(&self, key: &ElementKey) -> Option<Act>;

    /// How much of the item's `name` is selected as the field opens, in
    /// bytes.
    fn selected(&self, owner: &dyn Any, key: &ElementKey, name: &str) -> usize;

    fn how(&self) -> RenameBy;
}

/// `command`, sent to the component whose view holds the collection.
fn act<C: Commands>(command: C) -> Act {
    Act::new(Rc::new(command), Route::Own)
}

impl<T, K, C> Renames for RowEdit<T, K, C>
where
    T: 'static,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
    C: Commands,
{
    fn name(&self, owner: &dyn Any, key: &ElementKey) -> Option<Text> {
        Some((self.name_of)(owner.downcast_ref()?, key.downcast()?))
    }

    fn problem(&self, owner: &dyn Any, key: &ElementKey, name: &str) -> Option<Text> {
        (self.check.as_ref()?)(owner.downcast_ref()?, key.downcast()?, name)
    }

    fn command(&self, key: &ElementKey, name: String) -> Option<Act> {
        Some(act((self.make)(key.downcast::<K>()?.clone(), name)))
    }

    fn canceled(&self, key: &ElementKey) -> Option<Act> {
        (self.cancel.as_ref()?)(key.downcast::<K>()?.clone()).map(act)
    }

    fn selected(&self, owner: &dyn Any, key: &ElementKey, name: &str) -> usize {
        let length = || {
            let selects = self.selects.as_ref()?;
            Some(selects(owner.downcast_ref()?, key.downcast()?, name))
        };
        length().unwrap_or(name.len())
    }

    fn how(&self) -> RenameBy {
        self.how
    }
}

/// Renaming that opens a field on the name `name_of` gives for an item's
/// key, and sends the command `make` gives for the key and the name typed.
/// Both are what a list's `.edit_row` takes, and `name_of` is a method of
/// the component or a closure of it and the key.
///
/// ```
/// # use dukui::prelude::*;
/// # use dukui::row_edit;
/// # #[derive(Default)]
/// # struct Files { listed: Vec<u32> }
/// # #[derive(Clone, Debug, PartialEq)]
/// # enum FilesCommand { Rename { file: u32, name: String } }
/// # impl Commands for FilesCommand {
/// #     fn id(&self) -> &'static str { "files.rename" }
/// #     fn attributes(&self) -> dukui::Attributes { dukui::Attributes::new().internal() }
/// # }
/// impl Files {
///     fn name_of(&self, _file: &u32) -> Text { Text::data("notes.txt") }
///     fn name_problem(&self, _file: &u32, name: &str) -> Option<Text> {
///         name.contains('/').then(|| Text::data("A name cannot hold /"))
///     }
///     fn before_ending(&self, _file: &u32, name: &str) -> usize {
///         name.rfind('.').filter(|dot| *dot > 0).unwrap_or(name.len())
///     }
///     fn all(&self) -> &[u32] { &self.listed }
/// }
/// # impl Component for Files {
/// #     type Command = FilesCommand;
/// #     fn view(&self) -> Element<FilesCommand> {
/// list(Files::all, |files: &Files, file: &u32| text(files.name_of(file)))
///     .edit_row_with(
///         row_edit(Files::name_of, |file, name| FilesCommand::Rename { file, name })
///             .selects(Files::before_ending)
///             .check(Files::name_problem)
///             .tab_goes_on()
///             .by_window(),
///     )
/// #     .into_element()
/// #     }
/// #     fn run(&mut self, _command: FilesCommand, _cx: &mut Cx<Files>) {}
/// # }
/// ```
pub fn row_edit<T, K, N>(
    name_of: impl Fn(&T, &K) -> N + 'static,
    make: impl Fn(K, String) -> T::Command + 'static,
) -> RowEdit<T, K, T::Command>
where
    T: Component,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
    N: Into<Text>,
{
    RowEdit {
        name_of: Rc::new(move |component, key| name_of(component, key).into()),
        make: Rc::new(make),
        selects: None,
        check: None,
        cancel: None,
        how: RenameBy { slow_press: true, tab_goes_on: false, by_window: false },
    }
}

impl<T, K, C: Commands> RowEdit<T, K, C> {
    /// Asks `length`, a method of the component, how much of the item's name
    /// is selected when the field opens, in bytes from its start, so that
    /// typing replaces that much: the name without its ending for a file,
    /// and all of it for a folder. All of it, without this. A length within
    /// a character is taken back to its start.
    #[must_use]
    pub fn selects(mut self, length: impl Fn(&T, &K, &str) -> usize + 'static) -> RowEdit<T, K, C> {
        self.selects = Some(Rc::new(length));
        self
    }

    /// Asks `problem`, a method of the component, at each change of the text
    /// what is wrong with it as the item's new name. While it gives a reason
    /// the field shows it underneath, Enter keeps the field open, and
    /// leaving the field drops the draft. The app's `command_state` is still
    /// asked before the command is sent, for what only it knows.
    #[must_use]
    pub fn check(
        mut self,
        problem: impl Fn(&T, &K, &str) -> Option<Text> + 'static,
    ) -> RowEdit<T, K, C> {
        self.check = Some(Rc::new(problem));
        self
    }

    /// Whether a second, slow press on the name of a selected item opens the
    /// field, as it does without this. F2, the standard Rename and
    /// `cx.edit_row` open it all the same.
    #[must_use]
    pub fn slow_press(mut self, opens: bool) -> RowEdit<T, K, C> {
        self.how.slow_press = opens;
        self
    }

    /// Tab in the field renames the item and opens the field of the next
    /// one, and Shift+Tab that of the one before, in place of leaving the
    /// collection.
    #[must_use]
    pub fn tab_goes_on(mut self) -> RowEdit<T, K, C> {
        self.how.tab_goes_on = true;
        self
    }

    /// Leaves F2 and the standard Rename to a command of the window's own,
    /// which knows what may have another name now: it opens the field of one
    /// item with `cx.edit_row`, renames several in its own way, and says why
    /// where nothing can be renamed.
    #[must_use]
    pub fn by_window(mut self) -> RowEdit<T, K, C> {
        self.how.by_window = true;
        self
    }

    /// The command for an item whose draft was dropped, by its key: with
    /// Escape, or with the focus leaving a field that holds a name with
    /// something wrong. A new folder that is named as it is made is taken
    /// away again with it.
    #[must_use]
    pub fn on_cancel(mut self, make: impl Fn(K) -> Option<C> + 'static) -> RowEdit<T, K, C> {
        self.cancel = Some(Rc::new(make));
        self
    }
}
