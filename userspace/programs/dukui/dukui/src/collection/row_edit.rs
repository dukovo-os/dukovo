// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a collection renames its items in place, as `.edit_row` and
//! `.edit_row_with` give it (section 13.1 of the design): where an item's
//! name comes from, the command that changes it, how much of the name the
//! field opens with selected, and what is wrong with a name being typed.
//! `rename.rs` is what the list does with it.

use std::fmt::Debug;
use std::hash::Hash;
use std::rc::Rc;

use crate::text::Text;
use crate::{Commands, Component};

/// A method that reads an item's name by its key.
type NameOf<T, K> = Rc<dyn Fn(&T, &K) -> Text>;

/// A method that says what is wrong with a name typed for an item.
type Check<T, K> = Rc<dyn Fn(&T, &K, &str) -> Option<Text>>;

/// Says how much of a name, in bytes from its start, is selected as the
/// field opens.
type Selects = Rc<dyn Fn(&str) -> usize>;

/// How the items of a list, a table, a tree or a grid list are renamed in
/// place, made with [`row_edit`] for `.edit_row_with`: `T` is the component,
/// `K` the items' keys and `C` the component's commands.
pub struct RowEdit<T, K, C> {
    pub(super) name_of: NameOf<T, K>,
    pub(super) make: Rc<dyn Fn(K, String) -> C>,
    pub(super) selects: Option<Selects>,
    pub(super) check: Option<Check<T, K>>,
    pub(super) slow_press: bool,
    pub(super) tab_goes_on: bool,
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
/// # #[derive(Clone, Debug, PartialEq, Commands)]
/// # enum FilesCommand {
/// #     /// Renames a file.
/// #     Rename { file: u32, name: String },
/// # }
/// impl Files {
///     fn name_of(&self, _file: &u32) -> Text { Text::data("notes.txt") }
///     fn name_problem(&self, _file: &u32, name: &str) -> Option<Text> {
///         name.contains('/').then(|| Text::data("A name cannot hold /"))
///     }
///     fn all(&self) -> &[u32] { &self.listed }
/// }
/// # impl Component for Files {
/// #     type Command = FilesCommand;
/// #     fn view(&self) -> Element<FilesCommand> {
/// list(Files::all, |files: &Files, file: &u32| text(files.name_of(file)))
///     .edit_row_with(
///         row_edit(Files::name_of, |file, name| FilesCommand::Rename { file, name })
///             // The name without its ending is selected.
///             .selects(|name| name.rfind('.').filter(|dot| *dot > 0).unwrap_or(name.len()))
///             .check(Files::name_problem)
///             .tab_goes_on(),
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
        slow_press: true,
        tab_goes_on: false,
    }
}

impl<T, K, C: Commands> RowEdit<T, K, C> {
    /// How much of the name is selected when the field opens, in bytes from
    /// its start, so that typing replaces that much: the name without its
    /// ending, for a file. All of it, without this. A length within a
    /// character is taken back to its start.
    #[must_use]
    pub fn selects(mut self, length: impl Fn(&str) -> usize + 'static) -> RowEdit<T, K, C> {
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
        self.slow_press = opens;
        self
    }

    /// Tab in the field renames the item and opens the field of the next
    /// one, and Shift+Tab that of the one before, in place of leaving the
    /// collection.
    #[must_use]
    pub fn tab_goes_on(mut self) -> RowEdit<T, K, C> {
        self.tab_goes_on = true;
        self
    }
}
