// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! windowd's own things, as the screen reader is told of them: the
//! window menu, the list of windows, the windows offered for a zone,
//! the sign-out sheet, the notices (ADR 0883), the card that asks the
//! person (ADR 1048) and the mark of the AI clients that act (ADR 1049).
//!
//! They are a tree of nodes as a program's window is
//! (dukovo-accessibility(7)), which the reader hears as the tree of
//! window 0 and reads by the same rules. The tree is small, and is
//! made whole each time the desktop settles; it is sent when it is
//! another than the reader has ([`super::Reader`]).

use std::borrow::Cow;

use display::loan::Asked;
use reading::tree::{Node, Role, State, Update};
use smithay::utils::{Logical, Rectangle};
use window_frame::menu::Check;
use window_frame::panel::Mark;

use crate::banners::Banners;
use crate::cards::{Id, Reads, Sheet, What};
use crate::consent::{Consents, HEADING, Status};
use crate::manager::{Showing, window_of};
use crate::offers::Offers;
use crate::panel::{Panel, Row};
use crate::stuck;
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

/// The mark of the AI clients that act.
const STATUS: u32 = 5;

/// The card that asks the person, the list of apps to pick one of on it,
/// and its first piece: the others follow.
const CARD: u32 = 6;
const PICK: u32 = 7;
const PIECES: u32 = 10_000;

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
    /// The AI clients that act, by number and name.
    acting: Vec<(u32, String)>,
    /// The card that asks.
    card: Option<Asking>,
}

/// The card that asks the person.
#[derive(Clone, Debug, PartialEq)]
pub struct Asking {
    id: Id,
    /// What whoever asks had it say, and none once it was withdrawn.
    sheet: Option<Sheet>,
    /// What is said of it.
    pub said: String,
}

impl Asking {
    /// Whether it is the card `other` with no more asked of it: what the
    /// person made of it, such as details they opened, is not said again.
    pub fn same_as(&self, other: &Asking) -> bool {
        self.id == other.id && self.sheet == other.sheet
    }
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

    /// And the clients that act, of which `consents` knows, unless the
    /// session is `locked`; and windowd's own mark of them, `status`, where
    /// one shows.
    pub fn with_clients(
        mut self,
        consents: &Consents,
        status: Option<&Status>,
        locked: bool,
    ) -> Own {
        if locked {
            return self;
        }
        let clients = consents.acting.clients();
        self.acting = clients.map(|client| (client.number, client.name.to_owned())).collect();
        let Some(status) = status else { return self };
        let names: Vec<&str> = self.acting.iter().map(|(_, name)| name.as_str()).collect();
        let name = format!("{HEADING}: {}", names.join(", "));
        self.on_desktop(Node {
            at: at(status.area()),
            hint: "Super+A".to_owned(),
            ..node(STATUS, Role::Status, &name, Vec::new())
        });
        self
    }

    /// And the card `reads`, if one shows, with the keys where they are on
    /// it.
    pub fn with_card(mut self, reads: Option<Reads>) -> Own {
        let Some(reads) = reads else { return self };
        let said = reads.said();
        self.card = Some(Asking { id: reads.id, sheet: reads.sheet, said });
        let (mut children, mut apps) = (Vec::new(), Vec::new());
        for (id, piece) in (PIECES..).zip(reads.pieces) {
            let (role, state) = match piece.what {
                What::Words => (Role::Label, None),
                What::Choice(picked) => (Role::Radio, picked.then_some(State::Checked)),
                What::Tick(on) => (Role::Check, on.then_some(State::Checked)),
                What::Details(open) => {
                    (Role::Button, Some(if open { State::Expanded } else { State::Collapsed }))
                }
                What::Button => (Role::Button, None),
            };
            if role == Role::Radio {
                if apps.is_empty() {
                    children.push(PICK);
                }
                apps.push(id);
            } else {
                children.push(id);
            }
            if piece.keyed {
                self.focus = id;
            }
            self.nodes.push(Node {
                description: piece.more,
                states: state.into_iter().chain(piece.off.map(|_| State::Disabled)).collect(),
                reason: piece.off.unwrap_or_default().to_owned(),
                at: piece.at.and_then(at),
                ..node(id, role, &piece.words, Vec::new())
            });
        }
        if !apps.is_empty() {
            self.nodes.push(node(PICK, Role::RadioGroup, "Apps", apps));
        }
        let card = node(CARD, Role::AlertDialog, reads.about, children);
        self.on_desktop(Node { at: at(reads.area), ..card });
        self
    }

    /// Adds `node` under the desktop itself.
    fn on_desktop(&mut self, node: Node) {
        let root = self.nodes.iter_mut().find(|node| node.id == ROOT);
        root.into_iter().for_each(|root| root.children.push(node.id));
        self.nodes.push(node);
    }

    /// Adds the panel `showing` and its rows, with the keys on the row
    /// that is chosen, or on the panel while none is.
    fn panel(&mut self, showing: Showing<'_>, windows: &Windows) {
        // The window of each row from the row `first` on.
        let (panel, role, name, listed, first): (&Panel, Role, String, &[_], usize) = match showing
        {
            Showing::Menu(panel, name) => (panel, Role::Menu, name.to_owned(), &[], 0),
            Showing::List(panel, listed, first) => {
                (panel, Role::List, "Windows".to_owned(), listed, first)
            }
            Showing::Offer(offers) => return self.offer(offers, windows),
            Showing::Stuck(sheet) => return self.stuck(sheet),
            Showing::SignOut(panel) => (panel, Role::Dialog, SIGN_OUT.to_owned(), &[], 0),
            Showing::Clients(panel) => (panel, Role::Dialog, HEADING.to_owned(), &[], 0),
        };
        let mut children = Vec::new();
        self.focus = PANEL;
        for (place, (row, area)) in panel.rows().enumerate() {
            let (words, key, mark, off) = match row {
                Row::Line { words, key, mark, off } => {
                    (Cow::Borrowed(words.as_str()), *key, *mark, *off)
                }
                Row::Choice { words, key, check, off, .. } => {
                    // A dot is on the one that is so, as a tick is.
                    let mark = if *check == Check::None { Mark::None } else { Mark::Tick };
                    (Cow::Borrowed(words.as_str()), *key, mark, *off)
                }
                Row::Says(words) => (Cow::Borrowed(words.as_str()), "", Mark::None, false),
                Row::Client { name, doing } => {
                    (Cow::from(format!("{name}: {doing}")), "", Mark::None, false)
                }
                Row::Gap => continue,
            };
            let Ok(place_id) = u32::try_from(place) else { break };
            let id = ROWS.saturating_add(place_id);
            let mut states = Vec::new();
            if off {
                states.push(State::Disabled);
            }
            if mark == Mark::Tick {
                states.push(State::Checked);
            }
            if matches!(row, Row::Choice { opens: true, .. }) {
                states.push(State::Collapsed);
            }
            let window = window_of(listed, first, place);
            let framed = window.and_then(|window| windows.framed(window));
            if framed.is_some_and(Framed::minimized) {
                states.push(State::Minimized);
            }
            if window.is_some_and(elevated) {
                states.push(State::Elevated);
            }
            let role = match role {
                Role::Menu => Role::MenuItem,
                _ if matches!(row, Row::Says(_) | Row::Client { .. }) => Role::Label,
                Role::Dialog if off => Role::Label,
                Role::Dialog => Role::Button,
                _ => Role::Item,
            };
            let name = if words.is_empty() { UNTITLED } else { &words };
            self.nodes.push(Node {
                hint: key.to_owned(),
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

    /// Adds the box over a window whose program does not answer, with the
    /// keys on the button that has them.
    fn stuck(&mut self, sheet: &stuck::Sheet) {
        let reads = sheet.reads();
        self.nodes.push(node(ROWS, Role::Label, reads.what, Vec::new()));
        let mut children = vec![ROWS];
        self.focus = PANEL;
        for (id, button) in (ROWS + 1..).zip(&reads.buttons) {
            let shown = node(id, Role::Button, button.words, Vec::new());
            self.nodes.push(Node { at: at(button.area), ..shown });
            children.push(id);
            if button.keyed {
                self.focus = id;
            }
        }
        let sheet_node = node(PANEL, Role::AlertDialog, &reads.title, children);
        self.nodes.push(Node { at: at(sheet.area()), ..sheet_node });
    }

    /// Adds the windows that are offered for the zone the keys are in,
    /// with the keys on the chosen one.
    fn offer(&mut self, offers: &Offers, windows: &Windows) {
        let Some((zone, offered)) = offers.read() else { return };
        let mut children = Vec::new();
        self.focus = PANEL;
        for (id, (window, title, area, chosen)) in (ROWS..).zip(offered) {
            let mut states = Vec::new();
            if windows.framed(window).is_some_and(Framed::minimized) {
                states.push(State::Minimized);
            }
            if elevated(window) {
                states.push(State::Elevated);
            }
            self.nodes.push(Node {
                states,
                at: at(area),
                ..node(id, Role::Item, title, Vec::new())
            });
            children.push(id);
            if chosen {
                self.focus = id;
            }
        }
        let name = format!("Windows for the {}", zone_name(zone));
        let list = node(PANEL, Role::List, &name, children);
        self.nodes.push(Node { at: at(offers.over_area()), ..list });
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

    /// The AI clients that act, by number and name.
    pub fn acting(&self) -> &[(u32, String)] {
        &self.acting
    }

    /// The card that asks the person.
    pub fn card(&self) -> Option<&Asking> {
        self.card.as_ref()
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
        let own = Own::of(Some(Showing::Menu(&panel, "Window menu")), &banners, &windows);
        assert!(own.has_keys());
        assert_eq!(said(&own), "Window menu, menu");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel, "Window menu")), &banners, &windows);
        assert_eq!(said(&own), "Move, 2 of 4");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel, "Window menu")), &banners, &windows);
        assert_eq!(said(&own), "Full title bar for this app, 3 of 4, checked");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel, "Window menu")), &banners, &windows);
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
    fn the_notices_that_show_are_alerts_with_all_their_words() {
        let dress = Dress::default();
        let mut banners = Banners::default();
        banners.on(&dress, screen());
        let notice = Notice {
            id: None,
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
