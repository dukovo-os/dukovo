// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar's desktops button, there once a screen has two desktops unless
//! `taskbar.desktops_button` says otherwise: a dot for each, the one that
//! shows a wide one, or words where there are too many for dots. A press opens the overview, the wheel steps through the
//! desktops, and a right press lists them. Also what the taskbar's own menu
//! goes by.

use dukui::CanvasCx;
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::shell::state;
use settings_file::desktop::{DESKTOPS_MOST, DesktopsButton};

use super::super::views::parts::{Takes, surface};
use super::area::{WORDS, line};
use super::{Part, Taskbar, TaskbarCommand, fixed, gap, menu_of, point, space, with_keys};
use crate::desk::Desk;
use crate::look::{Face, plate, toned};
use crate::menus::{self, Action, Entry, RowAct};
use crate::taskbar::ink::Ink;

/// The most desktops that have a dot each.
const DOTS_MOST: usize = 8;

/// The size of a dot, how long the one of the desktop that shows is, and the
/// room between two.
const DOT: f64 = 6.0;
const WIDE: f64 = 16.0;
const BETWEEN: f64 = 4.0;

/// The room at the button's ends, how far it reaches across the bar, and how
/// long the words on it are.
const SIDE: f64 = 8.0;
const DEEP: f64 = 30.0;
const COUNT: f64 = 44.0;

/// The room between the button and the notification area.
const AFTER: f64 = 12.0;

/// How long `count` dots are.
fn long(count: usize) -> f64 {
    WIDE + count.saturating_sub(1) as f64 * (DOT + BETWEEN)
}

/// Draws a dot for each of `count` desktops, along the longer side, the one
/// at `shown` in the ember's color for `ink`.
fn draw(
    painter: &mut Painter<'_>,
    cx: &CanvasCx<'_, '_>,
    (count, shown): (usize, usize),
    ink: Ink,
) {
    let Size { width, height } = cx.size();
    let down = height > width;
    let unit = width.max(height) / long(count);
    let mirrored = !down && cx.right_to_left();
    let ember = Color::hex(match ink {
        Ink::Light => "#ffb866",
        Ink::Dark => "#8c4400",
    });
    let mut from = 0.0;
    for at in 0..count {
        let length = if at == shown { WIDE } else { DOT };
        let start = if mirrored { long(count) - from - length } else { from } * unit;
        let (length, thick) = (length * unit, DOT * unit);
        let dot = if down {
            Rect::new(Point::new((width - thick) / 2.0, start), Size::new(thick, length))
        } else {
            Rect::new(Point::new(start, (height - thick) / 2.0), Size::new(length, thick))
        };
        let color = if at == shown { ember } else { ink.color().with_alpha(0.5) };
        painter.fill(&RoundedRect::new(dot, thick / 2.0), color);
        from += length / unit + BETWEEN;
    }
}

impl Taskbar {
    /// The button, where `taskbar.desktops_button` has it. Its dots lie along
    /// the bar, but for a column that is wide.
    pub(super) fn desktops(&self) -> Option<Element<TaskbarCommand>> {
        let desk = self.desk.get();
        let button = desk.settings().taskbar.desktops_button;
        let row = desk.desktops(self.screen).filter(|row| match button {
            DesktopsButton::WhenUsed => row.row.len() > 1,
            DesktopsButton::Always => !row.row.is_empty(),
            DesktopsButton::Never => false,
        })?;
        let (count, shown) = (row.row.len(), row.shown as usize);
        let tip = with_keys(desk.desktop_name(self.screen, shown), desk.keys().shown("overview"));
        let (side, under) = (self.measures().is_side(), self.under());
        let down = side && !self.measures().is_wide();
        let (mark, width, height) = if count > DOTS_MOST {
            let text = t!("desktops-of", shown = shown + 1, count = count);
            let words = toned(under, |ink| line(ink, &text, WORDS).width(fixed(COUNT)));
            (words, COUNT + 2.0 * SIDE, DEEP)
        } else {
            let (width, height) = if down { (DOT, long(count)) } else { (long(count), DOT) };
            let dots = toned(under, |ink| {
                canvas(move |painter, cx| draw(painter, cx, (count, shown), ink))
                    .into_element()
                    .width(fixed(width))
                    .height(fixed(height))
            });
            let long = long(count) + 2.0 * SIDE;
            if down { (dots, DEEP, long) } else { (dots, long, DEEP) }
        };
        let shows = row.shown;
        let menu = menu_of(move |bar, desk| {
            let names = (0..count).map(|at| desk.desktop_name(bar.screen, at)).collect();
            menus::desktops(bar.screen, names, shows, DESKTOPS_MOST)
        });
        let button = plate(Face::Tray, tip.clone(), TaskbarCommand::Overview)
            .in_points(point())
            .holds([mark])
            .width(fixed(width))
            .height(fixed(height))
            .tooltip(tip)
            .context_menu(menu)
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
        let button = surface(takes, button);
        let button = if side { col![button, space(AFTER)] } else { row![button, gap(AFTER)] };
        Some(button.spacing(0.0).align(Align::Center))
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
        let lies = menus::Desk { screen: self.screen, arranged, layouts, windows };
        menus::taskbar(lies, desk.settings(), desk.rules())
    }
}
