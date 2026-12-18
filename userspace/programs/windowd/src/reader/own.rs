// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! windowd's own things, as the screen reader is told of them: the
//! window menu, the list of windows, the windows offered for a zone,
//! the sign-out sheet, and the notices (ADR 0883).
//!
//! They are a tree of nodes as a program's window is
//! (dukovo-accessibility(7)), which the reader hears as the tree of
//! window 0 and reads by the same rules. The tree is small, and is
//! made whole each time the desktop settles; it is sent when it is
//! another than the reader has ([`super::Reader`]).

use display::loan::Asked;
use reading::tree::{Node, Role, State, Update};
use smithay::utils::{Logical, Rectangle};
use window_frame::panel::Mark;

use crate::banners::Banners;
use crate::manager::Showing;
use crate::panel::{Panel, Row};
use crate::windows::{Framed, Windows, elevated};

use super::zone_name;

/// The node everything else is under.
const ROOT: u32 = 1;

/// The panel that shows, and its first row: the rows after it follow.
const PANEL: u32 = 2;
const ROWS: u32 = 1000;

/// The notices, the notice of what is asked for at the console's
/// prompt, and the first notification: the others follow.
const NOTICES: u32 = 3;
const PROMPT: u32 = 4;
const NOTIFICATIONS: u32 = 100;

/// What the sign-out sheet is called.
const SIGN_OUT: &str = "Sign out";

/// What a line of the list says for a window without a title, as the
/// list shows it.
const UNTITLED: &str = "Window";

/// What is said of each thing asked for at the console's prompt.
const PASSWORD: &str = "A password is asked for. Press Control Alt Delete to type it at the \
                        system's own prompt.";
const QUESTION: &str = "An answer is asked for. Press Control Alt Delete to give it at the \
                        system's own prompt.";

/// windowd's own things at one time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    nodes: Vec<Node>,
    /// The node that has the keys, or 0 while a program has them.
    focus: u32,
}

/// `area` as a node has it.
fn at(area: Rectangle<i32, Logical>) -> Option<[i32; 4]> {
    Some([area.loc.x, area.loc.y, area.size.w, area.size.h])
}

/// A node with `children` under it.
fn node(id: u32, role: Role, name: &str, children: Vec<u32>) -> Node {
    Node { id, role, name: name.to_owned(), children, ..Node::default() }
}

impl Own {
    /// What shows of windowd's own: the panel `showing`, if one has
    /// the keys, and the notices of `banners`. `windows` says of the
    /// windows a list holds what a row does not.
    pub fn of(showing: Option<Showing<'_>>, banners: &Banners, windows: &Windows) -> Own {
        let mut own = Own::default();
        let mut under_root = Vec::new();
        if let Some(showing) = showing {
            own.panel(showing, windows);
            under_root.push(PANEL);
        }
        let mut notices = Vec::new();
        if let Some((asked, area)) = banners.asked() {
            let words = match asked {
                Asked::Password => PASSWORD,
                Asked::Question => QUESTION,
            };
            own.nodes.push(Node { at: at(area), ..node(PROMPT, Role::Alert, words, Vec::new()) });
            notices.push(PROMPT);
        }
        for (place, (notice, area)) in (NOTIFICATIONS..).zip(banners.notices()) {
            let body = notice.body.split_whitespace().collect::<Vec<&str>>().join(" ");
            let mut words = format!("Notification from {}: {}.", notice.from, notice.title);
            if !body.is_empty() {
                words.push(' ');
                words.push_str(&body);
            }
            own.nodes.push(Node { at: at(area), ..node(place, Role::Alert, &words, Vec::new()) });
            notices.push(place);
        }
        if !notices.is_empty() {
            own.nodes.push(node(NOTICES, Role::Group, "Notifications", notices));
            under_root.push(NOTICES);
        }
        own.nodes.push(node(ROOT, Role::Pane, "Desktop", under_root));
        own
    }

    /// Adds the panel `showing` and its rows, with the keys on the row
    /// that is chosen, or on the panel while none is.
    fn panel(&mut self, showing: Showing<'_>, windows: &Windows) {
        // The window of each row from the row `first` on.
        let (panel, role, name, listed, first): (&Panel, Role, String, &[_], usize) = match showing
        {
            Showing::Menu(panel) => (panel, Role::Menu, "Window menu".to_owned(), &[], 0),
            Showing::List(panel, listed, first) => {
                (panel, Role::List, "Windows".to_owned(), listed, first)
            }
            Showing::Offer(panel, listed, zone) => {
                (panel, Role::List, format!("Windows for the {}", zone_name(zone)), listed, 0)
            }
            Showing::SignOut(panel) => (panel, Role::Dialog, SIGN_OUT.to_owned(), &[], 0),
        };
        let mut children = Vec::new();
        self.focus = PANEL;
        for (place, (row, area)) in panel.rows().enumerate() {
            let Row::Line { words, key, mark, off } = row else { continue };
            let Ok(place_id) = u32::try_from(place) else { break };
            let id = ROWS.saturating_add(place_id);
            let mut states = Vec::new();
            if *off {
                states.push(State::Disabled);
            }
            if *mark == Mark::Tick {
                states.push(State::Checked);
            }
            let window = place.checked_sub(first).and_then(|at| listed.get(at));
            let framed = window.and_then(|window| windows.framed(window));
            if framed.is_some_and(Framed::minimized) {
                states.push(State::Minimized);
            }
            if window.is_some_and(elevated) {
                states.push(State::Elevated);
            }
            let role = match role {
                Role::Menu => Role::MenuItem,
                Role::Dialog if *off => Role::Label,
                Role::Dialog => Role::Button,
                _ => Role::Item,
            };
            let name = if words.is_empty() { UNTITLED } else { words };
            self.nodes.push(Node {
                hint: (*key).to_owned(),
                states,
                at: area.and_then(at),
                ..node(id, role, name, Vec::new())
            });
            children.push(id);
            if panel.chosen() == Some(place) {
                self.focus = id;
            }
        }
        self.nodes.push(Node { at: at(panel.area()), ..node(PANEL, role, &name, children) });
    }

    /// Whether a thing of windowd's own has the keys.
    pub fn has_keys(&self) -> bool {
        self.focus != 0
    }

    /// What is said of each notice that shows, the newest first.
    pub fn notices(&self) -> Vec<String> {
        let alerts = self.nodes.iter().filter(|node| node.role == Role::Alert);
        alerts.map(|node| node.name.clone()).collect()
    }

    /// Where on the desktop the thing of windowd's own that has the
    /// keys is, if one has them.
    pub fn focused_at(&self) -> Option<Rectangle<i32, Logical>> {
        let focused = self.nodes.iter().find(|node| self.has_keys() && node.id == self.focus)?;
        let [x, y, width, height] = focused.at?;
        Some(Rectangle::new((x, y).into(), (width, height).into()))
    }

    /// The tree whole, as an update of window 0.
    pub fn update(&self) -> Update {
        Update {
            root: Some(ROOT),
            focus: Some(self.focus),
            nodes: self.nodes.clone(),
            say: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use reading::tree::Tree;
    use smithay::utils::Rectangle;
    use window_frame::Zoom;

    use super::*;
    use crate::look::Dress;
    use crate::notices::Notice;
    use crate::windows::zones::{Side, Zone};

    fn screen() -> (Rectangle<i32, Logical>, Zoom) {
        (Rectangle::new((0, 0).into(), (1024, 768).into()), Zoom::ONE)
    }

    fn menu() -> Panel {
        let line = |words: &str, key, mark, off| Row::Line { words: words.into(), key, mark, off };
        let rows = vec![
            line("Restore", "", Mark::None, true),
            line("Move", "", Mark::None, false),
            Row::Gap,
            line("Full title bar for this app", "", Mark::Tick, false),
            Row::Gap,
            line("Close", "Alt+F4", Mark::None, false),
        ];
        Panel::new(&Dress::default(), 330, rows, None, (100, 100).into(), screen())
    }

    /// What the reader says of the node with the keys.
    fn said(own: &Own) -> String {
        let mut tree = Tree::default();
        tree.apply(own.update());
        tree.focus().map_or_else(String::new, |node| reading::says::of(&tree, node.id))
    }

    #[test]
    fn with_nothing_of_its_own_showing_a_program_has_the_keys() {
        let own = Own::of(None, &Banners::default(), &Windows::default());
        assert!(!own.has_keys());
        assert!(own.notices().is_empty());
        assert_eq!(own.update().nodes.len(), 1);
    }

    #[test]
    fn the_window_menu_s_rows_say_what_they_show() {
        let dress = Dress::default();
        let (banners, windows) = (Banners::default(), Windows::default());
        let mut panel = menu();
        let own = Own::of(Some(Showing::Menu(&panel)), &banners, &windows);
        assert!(own.has_keys());
        assert_eq!(said(&own), "Window menu, menu");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel)), &banners, &windows);
        assert_eq!(said(&own), "Move, 2 of 4");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel)), &banners, &windows);
        assert_eq!(said(&own), "Full title bar for this app, 3 of 4, checked");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel)), &banners, &windows);
        assert_eq!(said(&own), "Close, 4 of 4, Alt+F4");
        // A row that is off is there, and says so.
        let mut tree = Tree::default();
        tree.apply(own.update());
        assert_eq!(reading::says::of(&tree, ROWS), "Restore, 1 of 4, unavailable");
        // Each row that shows says where it lies.
        let area = panel.area();
        let close = tree.node(ROWS + 5).unwrap().at.unwrap();
        assert!(close[0] >= area.loc.x && close[1] > area.loc.y);
    }

    #[test]
    fn the_windows_offered_for_a_zone_are_a_list_named_for_it() {
        let rows = vec![Row::Line { words: String::new(), key: "", mark: Mark::Icon, off: false }];
        let panel = Panel::in_the_middle(&Dress::default(), 480, rows, Some(0), screen());
        let zone = Zone::Half(Side::Left);
        let showing = Showing::Offer(&panel, &[], zone);
        let own = Own::of(Some(showing), &Banners::default(), &Windows::default());
        let update = own.update();
        let list = update.nodes.iter().find(|node| node.id == PANEL).unwrap();
        assert_eq!((list.role, list.name.as_str()), (Role::List, "Windows for the left half"));
        // A window with no title is the list's "Window".
        assert_eq!(said(&own), "Window, 1 of 1");
    }

    #[test]
    fn the_notices_that_show_are_alerts_with_all_their_words() {
        let dress = Dress::default();
        let mut banners = Banners::default();
        banners.on(&dress, screen());
        let notice = Notice {
            from: "backup".to_owned(),
            title: "Backup done".to_owned(),
            body: "12 files\nNo errors".to_owned(),
            critical: false,
            seconds: None,
        };
        banners.notified(&dress, notice, 0, screen());
        banners.asks(&dress, Some(Asked::Password), 0, screen());
        let own = Own::of(None, &banners, &Windows::default());
        assert!(!own.has_keys());
        assert_eq!(
            own.notices(),
            [PASSWORD, "Notification from backup: Backup done. 12 files No errors"]
        );
    }
}
