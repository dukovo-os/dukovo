// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the pointer chooses in a collection of things a person arranges, as
//! files are (`.selecting(..)`, section 13.1 of the design).
//!
//! A list selects as a mail list does: a press selects a row, a press on a
//! section's header folds it, and the room below the last row does nothing.
//! A file manager's collection asks for more, and each part of it is a
//! choice of its own here, so an app takes those it wants. What each does
//! with an event is in `frame.rs` (the frame, and presses on the empty
//! part), `checks.rs` (the check boxes) and `input.rs` (the rest).

/// How the pointer chooses in a list, a table, a tree or a grid list, for
/// `.selecting(..)`. [`Selecting::new`] is how a list chooses without it.
///
/// ```
/// use dukui::Selecting;
///
/// let of_files = Selecting::new().by_frame().by_header().check_boxes(false).one_press(false);
/// # let _ = of_files;
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selecting {
    pub(super) frame: bool,
    pub(super) headers: bool,
    pub(super) check_boxes: CheckBoxes,
    pub(super) one_press: bool,
    /// Whether the app shows itself that the collection has the keyboard.
    pub(super) marked: bool,
    /// Whether Escape is the window's also while something is selected.
    pub(super) leaves_escape: bool,
    /// Whether Space is the window's, and only Ctrl+Space toggles a row.
    pub(super) leaves_space: bool,
}

/// When items have check boxes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CheckBoxes {
    #[default]
    None,
    /// Once a finger has touched the collection.
    ForFingers,
    Shown,
    /// On every item, and a press on one is a press on its check box.
    Alone,
}

impl Selecting {
    /// Presses choose rows, and nothing else does.
    #[must_use]
    pub fn new() -> Selecting {
        Selecting::default()
    }

    /// Lets the person draw a frame around items to choose them, in a
    /// collection that selects many.
    ///
    /// A drag draws the frame when it starts where there is no item, or, in
    /// a list, a table or a tree, past the end of a row's name while the row
    /// is not selected. What the frame touches is selected in place of what
    /// was; with Ctrl it is added, or taken away where it was selected, and
    /// with Shift it is only added. The collection scrolls while the
    /// pointer is past its edge.
    ///
    /// The empty part of the collection then belongs to the selection: a
    /// plain press there selects nothing, and so does Escape, while a
    /// secondary press there keeps the selection for the menu it opens.
    #[must_use]
    pub fn by_frame(mut self) -> Selecting {
        self.frame = true;
        self
    }

    /// Leaves Escape to the window also while something is selected, for a
    /// dialog that Escape closes.
    #[must_use]
    pub fn leaves_escape(mut self, leaves: bool) -> Selecting {
        self.leaves_escape = leaves;
        self
    }

    /// Leaves Space to the window, as where it shows a preview of what is
    /// chosen. Ctrl+Space still toggles the keyboard's row, and a space
    /// within a word that finds a row is a part of the word.
    #[must_use]
    pub fn leaves_space(mut self, leaves: bool) -> Selecting {
        self.leaves_space = leaves;
        self
    }

    /// Whether the ground of an item says that it is selected.
    pub(super) fn grounds(self) -> bool {
        self.check_boxes != CheckBoxes::Alone
    }

    /// Whether frames choose items, which the rows' names are then found for.
    pub(crate) fn draws_frames(self) -> bool {
        self.frame
    }

    /// While `marked`, the collection draws no ring inside its edges when it
    /// has the keyboard and none of its items does: the app shows that in
    /// its own way, as with a bright edge around the side of the window that
    /// is in use.
    #[must_use]
    pub fn marked_by_app(mut self, marked: bool) -> Selecting {
        self.marked = marked;
        self
    }

    /// A press on a section's header selects every item of the section, with
    /// Ctrl beside what is selected; the arrow at the header's start folds
    /// the section, where sections fold.
    #[must_use]
    pub fn by_header(mut self) -> Selecting {
        self.headers = true;
        self
    }

    /// While `shown`, items have a check box that puts them in the selection
    /// and takes them out with no key held. It shows on the item under the
    /// pointer and on those selected, and on every item once a finger has
    /// touched the collection.
    #[must_use]
    pub fn check_boxes(mut self, shown: bool) -> Selecting {
        self.check_boxes = if shown { CheckBoxes::Shown } else { CheckBoxes::None };
        self
    }

    /// Has the check boxes of [`Selecting::check_boxes`] from the first time
    /// a finger touches the collection, and none for a person with a mouse.
    #[must_use]
    pub fn check_boxes_for_fingers(mut self) -> Selecting {
        self.check_boxes = CheckBoxes::ForFingers;
        self
    }

    /// Has a check box on every item, and what is selected changes by them
    /// alone, in a collection that selects many: for things that are all
    /// taken but a few, as photos to copy are, where a press that selected
    /// one in place of the rest would undo the person's work.
    ///
    /// A press anywhere on an item, or Space, puts it in the selection or
    /// takes it out. With Shift, a press does to all items from the last one
    /// on what was done to that one. A press on a section's header does it to
    /// the section where [`Selecting::by_header`] is on: it takes the
    /// section's items out when all are in. The arrows move the keyboard and
    /// select nothing, and a frame ([`Selecting::by_frame`]) adds. The check
    /// box says that an item is selected; its ground does not.
    #[must_use]
    pub fn by_check_boxes(mut self) -> Selecting {
        self.check_boxes = CheckBoxes::Alone;
        self
    }

    /// While `opens`, one press sends `.on_activate`'s command, and the
    /// pointer resting on an item selects it. A press with Ctrl or Shift
    /// held selects as it does without this.
    #[must_use]
    pub fn one_press(mut self, opens: bool) -> Selecting {
        self.one_press = opens;
        self
    }
}
