// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps' buttons on the taskbar, with the titles of their windows where
//! the person wants them, and the one for those that have no room.

use std::iter;

use desktop_keys::Table;
use dukui::prelude::*;
use dukui::shell::{ShellRequest, state};
use window_protocols::shell::{Progress, WHOLE};

use super::super::{Dragged, FILES, Landed, app_icon, drags, lines, takes, takes_files};
use super::{Part, Taskbar, TaskbarCommand, fixed, gap, point, space, with_keys};
use crate::desk::{DeskCommand, PreviewCommand};
use crate::icons::Side;
use crate::look::{AppFace, Face, Under, asked, mark, plate, toned, words};
use crate::menus;
use crate::taskbar::Press;
use crate::taskbar::titles::{self, BESIDE, GAP, Laid, Slot};

/// The most that a badge says, past which it says "99+".
const BADGE_MOST: u32 = 99;

/// The room around the icon of a button with a title, and how large the
/// title's words are.
const AROUND: f64 = 7.0;
const TITLE: f32 = 12.0;

/// What the button of an app is called: the app, and what there is of it,
/// or the title of the window that it is for.
fn name(slot: &Slot) -> Text {
    let button = &slot.button;
    let mut name = if button.name.is_empty() { t!("a-program") } else { Text::data(&button.name) };
    if button.key.elevated {
        name = t!("app-elevated", app = name);
    }
    let title = slot.label.as_ref().filter(|title| slot.window.is_some() && **title != button.name);
    if let Some(title) = title {
        name = t!("app-window", title = Text::data(title), app = name);
    } else if button.open() {
        name = t!("app-windows", app = name, count = button.windows.len());
    } else if button.starting.is_some() {
        name = t!("app-starting", app = name);
    }
    if let Some((kind, share)) = button.progress {
        name = progress_name(name, kind, share);
    }
    if button.badge > 0 {
        name = t!("app-badge", app = name, count = button.badge);
    }
    if button.attention { t!("app-attention", app = name) } else { name }
}

/// `name` with how far the progress of kind `kind` is, `share` of the whole.
fn progress_name(name: Text, kind: Progress, share: u32) -> Text {
    let percent = share.min(WHOLE) * 100 / WHOLE;
    match kind {
        Progress::None => name,
        Progress::Normal => t!("app-progress", app = name, percent = percent),
        Progress::Paused => t!("app-paused", app = name, percent = percent),
        Progress::Failed => t!("app-failed", app = name, percent = percent),
        Progress::Busy => t!("app-busy", app = name),
    }
}

/// The badge of a button for `count` that waits, in the points of the screen.
pub(super) fn badge(count: u32) -> Element<TaskbarCommand> {
    if count == 0 {
        return spacer().width(Length::Fixed(0.0)).height(Length::Fixed(0.0));
    }
    let said = if count > BADGE_MOST {
        t!("badge-more", most = BADGE_MOST)
    } else {
        Text::data(&count.to_string())
    };
    let width = match count {
        0..10 => 14.0,
        10..=BADGE_MOST => 18.0,
        _ => 24.0,
    };
    let number = words(said.clone()).style(TextStyle::caption()).centered().into_element();
    mark(Face::Badge, said)
        .reached(false)
        .in_points(point())
        .holds([number])
        .width(fixed(width))
        .height(fixed(14.0))
}

/// What a tip says of it: its name and the keys that press it.
fn tip(slot: &Slot, table: &Table) -> Text {
    let keys = slot.button.number.and_then(|number| table.numbered("app", number.into()));
    with_keys(name(slot), keys)
}

/// The least of the icons' sizes that is as large as `across`.
fn side_of(across: f64) -> Side {
    let sides = [Side::Bar, Side::Tile];
    sides.into_iter().find(|side| across <= side.points()).unwrap_or(Side::Large)
}

impl Taskbar {
    /// The apps' buttons in `room`.
    pub(super) fn apps(&self, room: Room) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let measures = self.measures();
        let side = measures.is_side();
        let buttons = desk.buttons(self.screen);
        let long = if side { room.height() } else { room.width() };
        let long = (long / point() - 2.0 * BESIDE).max(0.0) as u32;
        let labels = desk.settings().taskbar.labels;
        let laid = titles::lay(&buttons, desk.windows(), labels, (long, GAP), &measures);
        *self.laid() = Some(laid.clone());
        let shown = laid.row.shown.iter().map(|&at| self.app(&laid, at));
        let more = (!laid.row.more.is_empty()).then(|| Self::more(&laid));
        let past = buttons.len();
        let first = BESIDE - f64::from(GAP);
        let first = if side { space(first) } else { gap(first) }.key("first");
        let all = iter::once(first).chain(shown).chain(more);
        let all = if side { dukui::col(all) } else { dukui::row(all) };
        let all = all
            .spacing(f64::from(GAP) * point())
            .align(Align::Center)
            .width(Length::Fill)
            .height(Length::Fill);
        takes(all, move |app| TaskbarCommand::Drop(app, past))
    }

    /// The button number `at` of `laid`.
    fn app(&self, laid: &Laid, at: usize) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let slot = &laid.slots[at];
        let button = &slot.button;
        let id = button.key.launcher();
        let face = AppFace {
            edges: if button.open() { 1 + button.edges() } else { 0 },
            active: button.active.is_some(),
            attention: button.attention,
            filled: button.starting.map(|until| desk.filled(until)),
            glow: desk.icons().glow(id),
            progress: button.progress,
            phase: desk.busy_phase(),
        };
        let press = |how| match (slot.window, how) {
            (Some(window), Press::Plain) => TaskbarCommand::Window(window),
            _ => TaskbarCommand::Press(button.key.clone(), how),
        };
        let (measures, which) = (self.measures(), slot.which());
        let leave = TaskbarCommand::Preview(PreviewCommand::Unrest);
        let rest = if button.open() {
            PreviewCommand::Rest(self.screen, which.clone())
        } else {
            PreviewCommand::Unrest
        };
        let mut plate = plate(Face::App(face), name(slot), press(Press::Plain))
            .at_edge(measures.edge)
            .rests(TaskbarCommand::Preview(rest), leave)
            .lifts(TaskbarCommand::Lift(at))
            .menus(TaskbarCommand::Preview(PreviewCommand::Close));
        if button.open() {
            let open = PreviewCommand::Open(self.screen, which);
            plate = plate.arrows(TaskbarCommand::Preview(open));
        }
        if id.is_some() {
            plate = plate.another(press(Press::Another));
        }
        if button.can_elevate {
            plate = plate.administrator(press(Press::Administrator));
        }
        let across = f64::from(measures.icon(laid.row.size));
        let icon = app_icon(&desk, id, side_of(across), across * point());
        let content = match &slot.label {
            Some(label) => titled(icon, label, Under { plate: face.white(), ..self.under() }),
            // Under the icons of those with titles.
            None if measures.is_wide() => row![gap(AROUND), icon, spacer().width(Length::Fill)]
                .spacing(0.0)
                .width(Length::Fill),
            None => icon,
        };
        let menu =
            menus::button(button, desk.apps(), desk.settings(), desk.folders(), desk.rules());
        let long = if measures.is_wide() {
            f64::from(measures.thick()) - 2.0 * BESIDE
        } else {
            f64::from(laid.length(slot, &measures))
        };
        let mut element = plate
            .in_points(point())
            .holds([content, badge(button.badge)])
            .width(fixed(long))
            .height(fixed(f64::from(laid.row.size)));
        // An app with windows shows their previews in place of a tip, where
        // resting shows them.
        if !button.open() || !desk.settings().previews.show {
            element = element.tooltip(tip(slot, desk.keys()));
        }
        // On the plate itself, not on the menu around it: a press that the
        // plate took starts no drag of an element that holds it.
        let element = match id {
            Some(id) => {
                let (launcher, elevated) = (id.to_owned(), button.key.elevated);
                let dragged = Dragged { launcher, elevated, from_bar: true };
                let element = drags::<Taskbar>(element, dragged);
                // Along the bar: a drag away from the edge lifts the button.
                if measures.is_side() { element.drag_up_or_down() } else { element.drag_sideways() }
            }
            None => element,
        };
        let element =
            asked(element, &self.asked).context_menu(lines::menu(&desk, menu, TaskbarCommand::Act));
        let place = slot.place;
        let element =
            match id.and_then(|id| desk.apps().get(id)) {
                Some(app) => {
                    let (id, name) = (app.launcher.id.clone(), Text::data(&app.launcher.name));
                    let about = (app.launcher.id.as_str(), name);
                    takes_files::<Taskbar>(element, &self.files.get(), about, move |landed| {
                        match landed {
                            Landed::App(app) => TaskbarCommand::Drop(app, place),
                            Landed::Files(paths) => TaskbarCommand::Files(id.clone(), paths),
                        }
                    })
                }
                None => takes(element, move |app| TaskbarCommand::Drop(app, place)),
            };
        let (screen, held) = (self.screen, slot.which());
        let element = if button.open() {
            let hold = move || PreviewCommand::Hold(screen, held.clone());
            element.spring_loaded(move || TaskbarCommand::Preview(hold())).springs_for(&FILES)
        } else {
            element
        };
        // The outermost is what the row tells its buttons apart by.
        element.id(Part::App(at)).key((button.key.clone(), slot.window))
    }

    /// The button of the apps of `laid` that have no room, as a menu.
    fn more(laid: &Laid) -> Element<TaskbarCommand> {
        let rows = laid.row.more.iter().map(|&at| {
            let slot = &laid.slots[at];
            item(match slot.window {
                Some(window) => TaskbarCommand::ListedWindow(window, name(slot)),
                None => TaskbarCommand::Listed(slot.button.key.clone(), name(slot)),
            })
        });
        let rows: Vec<_> = rows.collect();
        let side = fixed(f64::from(laid.row.size));
        plate(Face::Tray, t!("more-apps"), TaskbarCommand::More)
            .opens(false)
            .in_points(point())
            .holds([dukui::icon::decorative("chevron-up").width(fixed(16.0)).height(fixed(16.0))])
            .width(side)
            .height(side)
            .tooltip(t!("more-apps"))
            .context_menu(context_menu![rows])
            .id(Part::More)
            .key("more")
    }

    /// Shows the window `id`, or minimizes it if the person is on it.
    pub(super) fn press_window(&self, id: u64, cx: &mut Cx<Taskbar>) {
        let active = {
            let desk = self.desk.get();
            let mut windows = desk.windows().iter();
            windows.any(|w| w.id == id && w.active() && !w.is(state::MINIMIZED))
        };
        if active {
            cx.ask_shell(ShellRequest::Minimize(id));
        } else {
            cx.send(&self.desk, DeskCommand::Show(id));
        }
    }

    /// Asks for the icons of the apps on it that a large bar shows larger
    /// than they are drawn for, each once while the app is there.
    pub(super) fn enlarge(&mut self, cx: &mut Cx<Taskbar>) {
        let measures = self.measures();
        let [whole, _] = measures.buttons();
        if side_of(f64::from(measures.icon(whole))) != Side::Large {
            self.enlarged.clear();
            return;
        }
        let buttons = self.desk.get().buttons(self.screen);
        let ids: Vec<String> =
            buttons.iter().filter_map(|b| b.key.launcher()).map(str::to_owned).collect();
        self.enlarged.retain(|id| ids.contains(id));
        for id in ids {
            if self.enlarged.insert(id.clone()) {
                cx.send(&self.desk, DeskCommand::Enlarge(id));
            }
        }
    }
}

/// `icon` with the words `label` beside it, which lie on what `under` says.
fn titled(icon: Element<TaskbarCommand>, label: &str, under: Under) -> Element<TaskbarCommand> {
    let label = label.to_owned();
    let label = toned(under, move |ink| {
        let style = TextStyle::caption().size(TITLE);
        words(Text::data(&label)).style(style).in_ink(ink).into_element()
    });
    row![gap(AROUND), icon, gap(AROUND), label, spacer().width(Length::Fill), gap(AROUND)]
        .spacing(0.0)
        .align(Align::Center)
        .width(Length::Fill)
}
