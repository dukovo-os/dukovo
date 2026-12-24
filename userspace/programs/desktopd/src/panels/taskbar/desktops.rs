// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar's desktops button, there once a screen has two desktops: a dot
//! for each, the one that shows a wide one, or words where there are too many
//! for dots. A press opens the overview, the wheel steps through the
//! desktops, and a right press lists them. Also what the taskbar's own menu
//! goes by.

use dukui::CanvasCx;
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::shell::state;

use super::super::views::parts::{Takes, surface};
use super::{Part, Taskbar, TaskbarCommand, fixed, gap, point};
use crate::desk::Desk;
use crate::look::{Face, plate, words};
use crate::menus::{self, Action, Entry, RowAct};
use settings_file::desktop::DESKTOPS_MOST;

/// The most desktops that have a dot each.
const DOTS_MOST: usize = 8;

/// The size of a dot, of the wide one of the desktop that shows, and the room
/// between two.
const DOT: f64 = 6.0;
const WIDE: f64 = 16.0;
const BETWEEN: f64 = 4.0;

/// The room at the button's sides, and its height.
const SIDE: f64 = 8.0;
/// The room between the button and the notification area.
const AFTER: f64 = 12.0;
const HIGH: f64 = 30.0;

/// The ember of the dot of the desktop that shows.
const EMBER: &str = "#ffb866";

/// How wide `count` dots are.
fn across(count: usize) -> f64 {
    WIDE + count.saturating_sub(1) as f64 * (DOT + BETWEEN)
}

fn draw(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, (count, shown): (usize, usize)) {
    let unit = cx.size().width / across(count);
    let mirrored = cx.right_to_left();
    let mut left = 0.0;
    for at in 0..count {
        let width = if at == shown { WIDE } else { DOT };
        let start = if mirrored { across(count) - left - width } else { left };
        let top = (cx.size().height - DOT * unit) / 2.0;
        let corner = Point::new(start * unit, top);
        let dot = Rect::new(corner, Size::new(width * unit, DOT * unit));
        let color = if at == shown {
            Color::hex(EMBER)
        } else {
            Color::rgb8(255, 255, 255).with_alpha(0.5)
        };
        painter.fill(&RoundedRect::new(dot, DOT * unit / 2.0), color);
        left += width + BETWEEN;
    }
}

impl Taskbar {
    /// The button, or no room at all with one desktop.
    pub(super) fn desktops(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let Some(row) = desk.desktops(self.screen).filter(|row| row.row.len() > 1) else {
            return spacer().width(Length::Fixed(0.0));
        };
        let (count, shown) = (row.row.len(), row.shown as usize);
        let tip = t!("desktops-tip", name = desk.desktop_name(self.screen, shown));
        let (mark, width) = if count > DOTS_MOST {
            let text = t!("desktops-of", shown = shown + 1, count = count);
            let label = words(text).style(TextStyle::caption()).centered().into_element();
            (label.width(fixed(44.0)), 44.0)
        } else {
            let dots = canvas(move |painter, cx| draw(painter, cx, (count, shown))).into_element();
            (dots.width(fixed(across(count))).height(fixed(DOT)), across(count))
        };
        let names = (0..count).map(|at| desk.desktop_name(self.screen, at)).collect();
        let menu = menus::desktops(self.screen, names, row.shown, DESKTOPS_MOST);
        let button = plate(Face::Tray, tip.clone(), TaskbarCommand::Overview)
            .in_points(point())
            .holds([mark])
            .width(fixed(width + 2.0 * SIDE))
            .height(fixed(HIGH))
            .tooltip(tip)
            .context_menu(super::lines::menu(&desk, menu, TaskbarCommand::Act))
            .id(Part::Desktops);
        let takes = Takes {
            keys: Vec::new(),
            any: None,
            mirrors: false,
            ground: None,
            wheel: Some(TaskbarCommand::Step as fn(i32) -> TaskbarCommand),
            focus: false,
            over: None,
        };
        row![surface(takes, button), gap(AFTER)].spacing(0.0).align(Align::Center)
    }

    /// Goes `by` desktops along the row.
    pub(super) fn step(&self, by: i32, cx: &mut Cx<Taskbar>) {
        let to = {
            let desk = self.desk.get();
            let Some(row) = desk.desktops(self.screen) else { return };
            let last = u32::try_from(row.row.len().saturating_sub(1)).unwrap_or(u32::MAX);
            Some(row.shown.saturating_add_signed(by).min(last)).filter(|&to| to != row.shown)
        };
        if let Some(to) = to {
            let action = Action::Row(self.screen, RowAct::Show(to));
            cx.send(&self.desk, crate::desk::DeskCommand::Do(action));
        }
    }

    /// The menu of an empty part of the taskbar.
    pub(super) fn bar_menu(&self, desk: &Desk) -> Vec<Entry> {
        let row = desk.desktops(self.screen);
        let shown = row.map_or(0, |row| row.shown);
        let windows = desk.windows().iter().any(|window| {
            window.screen == Some(self.screen)
                && !window.is(state::MINIMIZED)
                && (window.desktop == shown || window.is(state::EVERYWHERE))
        });
        let arranged = row.is_some_and(|row| row.arranged);
        let layouts = row.map_or(&[][..], |row| &row.layouts);
        menus::taskbar(menus::Desk { screen: self.screen, arranged, layouts, windows })
    }
}
