// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! windowd's own things, as the screen reader is told of them: the
//! window menu, the list of windows, the layouts to pick from, the
//! windows offered for a zone, the sign-out sheet, the notices (ADR 0883),
//! the card that asks the person (ADR 1048), the mark of the AI clients
//! that act (ADR 1049) and the sign of who sees the screen (ADR 1274).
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
use window_frame::Rect;
use window_frame::menu::Check;
use window_frame::panel::Mark;

use crate::banners::Banners;
use crate::capture::sign::{Sign, stops_what};
use crate::cards::{Id, Reads, Sheet, What};
use crate::consent::{Consents, HEADING, STOPPED, Status};
use crate::manager::{Showing, window_of};
use crate::offers::Offers;
use crate::panel::Row;
use crate::picker::Picker;
use crate::stuck;
use crate::window_menu::LAYOUTS;
use crate::windows::{Framed, Windows, elevated};

use super::{layout_name, place_name, zone_name};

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

/// The sign of the apps that see the screen: for each what it sees, and
/// after that its button.
const SIGN: u32 = 9_000;

/// The bars of tabs that show, each with its tabs after it: so many numbers
/// are for each.
const TABS: u32 = 20_000;
const TABS_EACH: u32 = 1000;

/// What a tab says whose window has changes not saved.
const NOT_SAVED: &str = "not saved";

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

/// What the row `row` of a panel says, the key beside that and its states,
/// or none for a gap. The menu that the row opens is `open` or not.
fn read_row(row: &Row, open: bool) -> Option<(Cow<'_, str>, &str, Vec<State>)> {
    let (words, key, off, ticked, opens) = match row {
        Row::Line { words, key, mark, off } => {
            (Cow::from(words), *key, *off, *mark == Mark::Tick, false)
        }
        // A dot is on the one that is so, as a tick is.
        Row::Choice { words, key, check, off, opens, .. } => {
            (Cow::from(words), key.as_str(), *off, *check != Check::None, *opens)
        }
        Row::Says(words) => (Cow::from(words), "", false, false, false),
        Row::Client { name, doing } => {
            (Cow::from(format!("{name}: {doing}")), "", false, false, false)
        }
        Row::Gap => return None,
    };
    let folds = if open { State::Expanded } else { State::Collapsed };
    let states = [(off, State::Disabled), (ticked, State::Checked), (opens, folds)];
    let states = states.into_iter().filter_map(|(so, state)| so.then_some(state));
    Some((words, key, states.collect()))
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
    /// one shows, with the `keys` that open the list of them.
    pub fn with_clients(
        mut self,
        consents: &Consents,
        status: Option<&Status>,
        locked: bool,
        keys: Option<&str>,
    ) -> Own {
        if locked {
            return self;
        }
        let clients = consents.acting.clients();
        self.acting = clients.map(|client| (client.number, client.name.to_owned())).collect();
        let Some(status) = status else { return self };
        let names: Vec<&str> = self.acting.iter().map(|(_, name)| name.as_str()).collect();
        let name = if consents.is_stopped() {
            STOPPED.to_owned()
        } else {
            format!("{HEADING}: {}", names.join(", "))
        };
        self.on_desktop(Node {
            at: at(status.area()),
            hint: keys.unwrap_or_default().to_owned(),
            ..node(STATUS, Role::Status, &name, Vec::new())
        });
        self
    }

    /// And what each app sees that the `sign` on the first screen is of, with
    /// its button: a press there stops it, and so does the list that `keys`
    /// open. The sign has no keys itself.
    pub fn with_sign(mut self, sign: Option<&Sign>, keys: Option<&str>) -> Own {
        let Some(sign) = sign else { return self };
        for (says, (shares, stop)) in (SIGN..).step_by(2).zip(sign.reads()) {
            self.nodes.push(Node {
                at: at(stop),
                hint: keys.unwrap_or_default().to_owned(),
                ..node(says + 1, Role::Button, &stops_what(&shares.name), Vec::new())
            });
            let status = node(says, Role::Status, &shares.says, vec![says + 1]);
            self.on_desktop(Node { at: at(sign.area()), ..status });
        }
        self
    }

    /// And the card `reads`, if one shows, with the keys where they are on
    /// it. `keys` take the keyboard there, if there are any.
    pub fn with_card(mut self, reads: Option<Reads>, keys: Option<&str>) -> Own {
        let Some(reads) = reads else { return self };
        let said = reads.said(keys);
        let tiles = reads.sheet.as_ref().is_some_and(|sheet| sheet.tiles().is_some());
        let picks = if tiles { "Windows and screens" } else { "Apps" };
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
            self.nodes.push(node(PICK, Role::RadioGroup, picks, apps));
        }
        let card = node(CARD, Role::AlertDialog, reads.about, children);
        self.on_desktop(Node { at: at(reads.area), ..card });
        self
    }

    /// And the bars of tabs of the frames of `windows` that show, from the
    /// front: each a list of tabs named for its window.
    pub fn with_tabs(mut self, windows: &Windows) -> Own {
        let bars = windows.stacked().filter_map(|framed| {
            let laid = framed.layout().tabs?;
            Some((framed, framed.tab_bar()?, laid))
        });
        for (list, (framed, bar, laid)) in (TABS..).step_by(TABS_EACH as usize).zip(bars) {
            let on = |rect: Rect| {
                let corner = framed.at();
                Some([corner.x + rect.x, corner.y + rect.y, rect.w, rect.h])
            };
            let mut children = Vec::new();
            for (place, (id, (title, edited))) in (list + 1..).zip(bar.tabs()).enumerate() {
                let front = place == laid.row().front;
                self.nodes.push(Node {
                    description: edited.then_some(NOT_SAVED).unwrap_or_default().to_owned(),
                    states: front.then_some(State::Selected).into_iter().collect(),
                    at: laid.tab(place).and_then(on),
                    ..node(id, Role::Tab, title, Vec::new())
                });
                children.push(id);
            }
            let name = format!("Tabs of {}", framed.title_shown());
            self.on_desktop(node(list, Role::Tabs, &name, children));
        }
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
        // The window of each row from the row `first` on, and the row whose
        // own menu is open.
        let (panel, role, name, listed, first, open): (_, _, _, &[_], _, _) = match showing {
            Showing::Menu(panel, name, open) => (panel, Role::Menu, name, &[], 0, open),
            Showing::List(panel, listed, first) => {
                (panel, Role::List, "Windows", listed, first, None)
            }
            Showing::Offer(offers) => return self.offer(offers, windows),
            Showing::Picker(picker) => return self.picker(picker),
            Showing::Stuck(sheet) => return self.stuck(sheet),
            Showing::SignOut(panel) => (panel, Role::Dialog, SIGN_OUT, &[], 0, None),
            Showing::Clients(panel) => (panel, Role::Dialog, HEADING, &[], 0, None),
        };
        let mut children = Vec::new();
        self.focus = PANEL;
        for (place, (row, area)) in panel.rows().enumerate() {
            let Some((words, key, mut states)) = read_row(row, open == Some(place)) else {
                continue;
            };
            let Ok(place_id) = u32::try_from(place) else { break };
            let id = ROWS.saturating_add(place_id);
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
                Role::Dialog if states.contains(&State::Disabled) => Role::Label,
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
        self.nodes.push(Node { at: at(panel.area()), ..node(PANEL, role, name, children) });
    }

    /// Adds the zones of a picker of layouts, with the keys on the chosen
    /// one.
    fn picker(&mut self, picker: &Picker) {
        let mut children = Vec::new();
        self.focus = PANEL;
        for (id, read) in (ROWS..).zip(picker.read()) {
            let name = format!("{}, {}", layout_name(read.layout), place_name(read.zone));
            self.nodes.push(Node {
                hint: read.digit.map_or_default(|digit| digit.to_string()),
                at: at(read.area),
                ..node(id, Role::Item, &name, Vec::new())
            });
            children.push(id);
            if read.chosen {
                self.focus = id;
            }
        }
        let list = node(PANEL, Role::List, LAYOUTS, children);
        self.nodes.push(Node { at: at(picker.area()), ..list });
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
    use crate::panel::Panel;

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
        let own = Own::of(Some(Showing::Menu(&panel, "Window menu", None)), &banners, &windows);
        assert!(own.has_keys());
        assert_eq!(said(&own), "Window menu, menu");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel, "Window menu", None)), &banners, &windows);
        assert_eq!(said(&own), "Move, 2 of 4");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel, "Window menu", None)), &banners, &windows);
        assert_eq!(said(&own), "Full title bar for this app, 3 of 4, checked");
        panel.step(&dress, false);
        let own = Own::of(Some(Showing::Menu(&panel, "Window menu", None)), &banners, &windows);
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
    fn a_row_that_opens_a_menu_says_whether_that_is_open() {
        let dress = Dress::default();
        let (banners, windows) = (Banners::default(), Windows::default());
        let opens = Row::Choice {
            words: "Move to desktop".to_owned(),
            key: String::new(),
            icon: None,
            check: Check::None,
            opens: true,
            off: false,
        };
        let mut panel = Panel::new(&dress, 330, vec![opens], None, (100, 100).into(), screen());
        panel.step(&dress, false);
        for (open, says) in [(None, "collapsed"), (Some(0), "expanded")] {
            let showing = Showing::Menu(&panel, "Window menu", open);
            let own = Own::of(Some(showing), &banners, &windows);
            assert_eq!(said(&own), format!("Move to desktop, 1 of 1, {says}"));
        }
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
