// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window's view says about the window (section 7.3 of the design):
//! its title, its unsaved-changes dot, full screen, its title bar's content,
//! its taskbar bar, and where it lies if it is a panel of the desktop's.
//!
//! The modifiers may be on any element. When several set the same thing,
//! the one nearest the keyboard's focus on the focus path wins; when none
//! is on that path, the one nearest the root, and of two at one depth the
//! first in view order. `edited` is any of them. A `None` title or bar sets
//! nothing, so it hides no other element's. When a window shows the wrong
//! title, print its view: each modifier is on the node that has it.

use std::iter;

use dukui_platform::shell::{PanelManner, PanelPlace};

use crate::Text;
use crate::element::{Act, Node};
use crate::modifiers::Modifiers;

/// What one window's view says about it.
#[derive(Clone, Default)]
pub(crate) struct WindowMods {
    pub(crate) title: Option<Text>,
    pub(crate) edited: bool,
    /// Whether the title opens something, which the window's root is asked
    /// for.
    pub(crate) title_opens: bool,
    /// Whether the app keeps the window full screen, and what asking for
    /// the other state sends.
    pub(crate) full_screen: Option<(bool, Act)>,
    /// The path of the element that holds `full_screen`, which says where
    /// its command goes.
    pub(crate) full_screen_at: Option<Vec<usize>>,
    pub(crate) progress: Option<f64>,
    /// Where a panel of the desktop's lies.
    pub(crate) place: Option<PanelPlace>,
    /// How it is.
    pub(crate) manner: Option<PanelManner>,
}

/// A node of the view, as the walk from the root met it.
struct Met<'a> {
    node: &'a Node,
    /// The index among the met nodes of the one that holds it, and its
    /// place among that one's children. The root holds itself.
    holder: usize,
    place: usize,
    /// The index among the met nodes of its first child.
    first_child: usize,
}

/// Every node of `view`, level by level and in view order within a level.
fn by_depth(view: &Node) -> Vec<Met<'_>> {
    let mut met = vec![Met { node: view, holder: 0, place: 0, first_child: 0 }];
    let mut next = 0;
    while next < met.len() {
        let node = met[next].node;
        met[next].first_child = met.len();
        met.extend(node.children.iter().enumerate().map(|(place, child)| Met {
            node: child,
            holder: next,
            place,
            first_child: 0,
        }));
        next += 1;
    }
    met
}

/// The path from the root to the node met at `index`.
fn path_to(met: &[Met<'_>], mut index: usize) -> Vec<usize> {
    let mut path = Vec::new();
    while index != 0 {
        path.push(met[index].place);
        index = met[index].holder;
    }
    path.reverse();
    path
}

/// The indices among `met` of the nodes in the order their word counts,
/// while the element at `focus` has the keyboard: up the focus path, then
/// level by level.
fn ranked(met: &[Met<'_>], focus: Option<&[usize]>) -> impl Iterator<Item = usize> + Clone {
    // The focus path from the root down, as far as the view still has it.
    let mut steps = focus.unwrap_or_default().iter();
    let on_focus: Vec<usize> = iter::successors(focus.map(|_| 0), |&index| {
        let &place = steps.next()?;
        (place < met[index].node.children.len()).then(|| met[index].first_child + place)
    })
    .collect();
    on_focus.into_iter().rev().chain(0..met.len())
}

/// The path of the element of `view` whose modifiers hold the title bar's
/// content, and which says where that content's commands go.
pub(crate) fn title_bar_at(view: &Node, focus: Option<&[usize]>) -> Option<Vec<usize>> {
    let met = by_depth(view);
    let at = ranked(&met, focus).find(|&at| met[at].node.modifiers.title_bar.is_some())?;
    Some(path_to(&met, at))
}

/// What `view`, the window's view with its parts in place, says about the
/// window while the element at `focus` has the keyboard.
pub(crate) fn window_mods(view: &Node, focus: Option<&[usize]>) -> WindowMods {
    let met = by_depth(view);
    let ranked = ranked(&met, focus);
    let ranked = || ranked.clone();
    let modifiers = |index: usize| -> &Modifiers { &met[index].node.modifiers };

    let full_screen =
        ranked().find_map(|index| Some((index, modifiers(index).full_screen.as_ref()?)));
    WindowMods {
        title: ranked().find_map(|index| modifiers(index).window_title.clone().flatten()),
        edited: met.iter().any(|met| met.node.modifiers.edited == Some(true)),
        title_opens: met.iter().any(|met| met.node.modifiers.title_opens == Some(true)),
        full_screen: full_screen.map(|(_, said)| (said.full, said.toggle.clone())),
        full_screen_at: full_screen.map(|(index, _)| path_to(&met, index)),
        progress: ranked().find_map(|index| modifiers(index).taskbar_progress.flatten()),
        place: ranked().find_map(|index| modifiers(index).panel_place),
        manner: ranked().find_map(|index| modifiers(index).panel_manner),
    }
}

/// Whether `view`, one component's own view, writes a title, the dot, the
/// taskbar's bar or a panel's place, `None` and `false` included: DukUI
/// keeps reading such a view while its window is hidden (section 7.3).
pub(crate) fn watches_window(view: &Node) -> bool {
    let modifiers = &view.modifiers;
    modifiers.window_title.is_some()
        || modifiers.edited.is_some()
        || modifiers.title_opens.is_some()
        || modifiers.taskbar_progress.is_some()
        || modifiers.panel_place.is_some()
        || modifiers.panel_manner.is_some()
        || view.children.iter().any(|child| watches_window(child))
}

#[cfg(test)]
mod tests {
    use super::{WindowMods, title_bar_at, watches_window, window_mods};
    use crate::element::test_kind::boxed;
    use crate::{Attributes, Commands, Element, IntoElement, Text};

    #[derive(Clone, Debug, PartialEq)]
    enum Command {
        Present(bool),
    }

    impl Commands for Command {
        fn id(&self) -> &'static str {
            "slides.present"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    fn leaf() -> Element<Command> {
        boxed("leaf", Vec::new())
    }

    fn group(children: Vec<Element<Command>>) -> Element<Command> {
        boxed("group", children)
    }

    fn titled(title: &'static str) -> Element<Command> {
        leaf().window_title(Text::verbatim(title))
    }

    fn read(view: &Element<Command>, focus: Option<&[usize]>) -> WindowMods {
        window_mods(&view.node, focus)
    }

    fn title(view: &Element<Command>, focus: Option<&[usize]>) -> Option<Text> {
        read(view, focus).title
    }

    #[test]
    fn a_view_with_no_window_modifier_says_nothing() {
        let view = group(vec![leaf()]);
        let mods = read(&view, Some(&[0]));
        assert_eq!(mods.title, None);
        assert!(!mods.edited);
        assert!(mods.full_screen.is_none() && mods.full_screen_at.is_none());
        assert_eq!((title_bar_at(&view.node, None), mods.progress), (None, None));
        assert!(!watches_window(&view.node));
    }

    #[test]
    fn a_title_at_the_root_holds_wherever_the_focus_is() {
        let view = group(vec![leaf()]).window_title(Text::verbatim("Write"));
        for focus in [None, Some(&[0][..])] {
            assert_eq!(title(&view, focus), Some(Text::verbatim("Write")));
        }
    }

    #[test]
    fn a_title_on_the_focus_path_wins_over_the_roots() {
        let part = group(vec![leaf()]).window_title(Text::verbatim("Draft"));
        let view = group(vec![leaf(), group(vec![part])]).window_title(Text::verbatim("Write"));
        assert_eq!(title(&view, Some(&[1, 0, 0])), Some(Text::verbatim("Draft")));
        assert_eq!(title(&view, Some(&[0])), Some(Text::verbatim("Write")));
        assert_eq!(title(&view, None), Some(Text::verbatim("Write")));
    }

    #[test]
    fn of_two_titles_on_the_focus_path_the_one_nearer_the_focus_wins() {
        let view = group(vec![group(vec![titled("inner")]).window_title(Text::verbatim("outer"))]);
        assert_eq!(title(&view, Some(&[0, 0])), Some(Text::verbatim("inner")));
    }

    #[test]
    fn away_from_the_focus_the_title_nearest_the_root_wins() {
        let view = group(vec![group(vec![titled("deep")]), titled("near")]);
        assert_eq!(title(&view, None), Some(Text::verbatim("near")));
    }

    #[test]
    fn of_two_titles_at_one_depth_the_first_wins() {
        let view = group(vec![group(vec![titled("first")]), group(vec![titled("second")])]);
        assert_eq!(title(&view, None), Some(Text::verbatim("first")));
    }

    #[test]
    fn a_title_of_none_hides_no_other_title() {
        let none = leaf().window_title(None);
        let view = group(vec![none]).window_title(Text::verbatim("Notes"));
        assert_eq!(title(&view, Some(&[0])), Some(Text::verbatim("Notes")));
    }

    #[test]
    fn a_focus_path_that_leaves_the_view_counts_as_far_as_it_goes() {
        let view = group(vec![titled("tab"), titled("other")]);
        assert_eq!(title(&view, Some(&[1, 4, 2])), Some(Text::verbatim("other")));
        assert_eq!(title(&view, Some(&[9])), Some(Text::verbatim("tab")));
    }

    #[test]
    fn a_window_is_edited_if_any_element_says_so() {
        let view = group(vec![leaf().edited(false), group(vec![leaf().edited(true)])]);
        assert!(read(&view, Some(&[0])).edited);
        assert!(!read(&group(vec![leaf().edited(false)]), None).edited);
    }

    #[test]
    fn the_taskbars_bar_stays_within_the_whole() {
        let progress = |fraction| read(&leaf().taskbar_progress(fraction), None).progress;
        assert_eq!(progress(Some(0.4)), Some(0.4));
        assert_eq!(progress(Some(-1.0)), Some(0.0));
        assert_eq!(progress(Some(f64::INFINITY)), Some(1.0));
        assert_eq!(progress(Some(f64::NAN)), None);
        assert_eq!(progress(None), None);
    }

    #[test]
    fn the_bar_nearest_the_focus_wins() {
        let view = group(vec![leaf().taskbar_progress(Some(0.2))]).taskbar_progress(Some(0.8));
        assert_eq!(read(&view, Some(&[0])).progress, Some(0.2));
        assert_eq!(read(&view, None).progress, Some(0.8));
    }

    #[test]
    fn the_title_bar_is_named_by_the_path_of_the_element_that_has_it() {
        let holder = leaf().title_bar(boxed("tabs", Vec::new()));
        let view = group(vec![leaf(), group(vec![leaf(), holder])]);
        assert_eq!(title_bar_at(&view.node, None), Some(vec![1, 1]));
        let held = &view.node.children[1].children[1].modifiers.title_bar;
        assert_eq!(held.as_ref().map(|content| content.0.kind.name()), Some("tabs"));
    }

    #[test]
    fn full_screen_gives_its_state_and_the_command_for_the_other() {
        for full in [false, true] {
            let view = group(vec![leaf().full_screen(full, Command::Present)]);
            let mods = read(&view, None);
            let (said, act) = mods.full_screen.expect("the view says");
            assert_eq!(said, full);
            assert!(act.command.same(&Command::Present(!full)));
            assert_eq!(mods.full_screen_at, Some(vec![0]));
        }
    }

    #[test]
    fn a_view_that_writes_none_or_false_is_still_read_while_hidden() {
        for view in [
            leaf().window_title(None),
            leaf().edited(false),
            group(vec![leaf().taskbar_progress(None)]),
        ] {
            assert!(watches_window(&view.node));
        }
        let other = leaf().full_screen(true, Command::Present).title_bar(leaf());
        assert!(!watches_window(&other.node));
    }
}
