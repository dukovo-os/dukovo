// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desk does for what opens over everything ([`View`]): it makes a
//! view from what the window server told, takes what the person does in it,
//! and asks the window server what the view asks.

use std::collections::HashSet;

use dukui::layout::Size;
use dukui::prelude::*;
use dukui::shell::{
    SceneTold, Screen, ScreenId, ShellDesktops, ShellKey, ShellKeyKind, ShellKeyPhase,
    ShellRequest, ShellWindow, state,
};

use super::Desk;
use crate::overview::{self, Contents, Overview};
use crate::search::Target;
use crate::spread::Spread;
use crate::spread::places::Direction;
use crate::switcher::{self, Switcher};
use crate::views::{Area, Entry, View, entries, switched};

/// What the person does in a view.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewCommand {
    /// A view opened.
    Open(Box<View>),
    /// Something was done in Alt+Tab's panel.
    Switcher(SwitcherInput),
    /// Something was done in Spread.
    Spread(SpreadInput),
    /// Something was done in the desktops' overview.
    Overview(overview::Input),
    /// The window server's menu of a window, at a point of a screen.
    Menu(u64, ScreenId, (i32, i32)),
}

/// What is done in Alt+Tab's panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SwitcherInput {
    /// A key.
    Key(switcher::Key),
    /// The pointer is over a window, at a point of its card.
    Hover(u64, (i32, i32)),
    /// A window was pressed.
    Press(u64),
    /// A window's close button, or the middle button on it.
    Close(u64),
    /// Escape, or the panel was done with.
    Cancel,
}

/// What is done in Spread.
#[derive(Clone, Debug, PartialEq)]
pub enum SpreadInput {
    /// The field holds this.
    Typed(String),
    /// An arrow.
    Arrow(Direction),
    /// Enter.
    Enter,
    /// Delete.
    Delete,
    /// The pointer is over a window, at a point of it.
    Hover(u64, (i32, i32)),
    /// A window was pressed.
    Press(u64),
    /// A window's close button, or the middle button on it.
    Close(u64),
    /// Escape, or a press on the ground.
    Leave,
}

impl Desk {
    /// What lies over everything, while something does.
    #[must_use]
    pub fn view(&self) -> Option<&View> {
        self.view.as_ref()
    }

    /// How many views opened.
    #[must_use]
    pub fn views_opened(&self) -> u64 {
        self.views
    }

    /// The windows as the views show them.
    pub(super) fn view_entries(&self) -> Vec<Entry> {
        entries(&self.list.windows, &self.list.desktops, &self.apps)
    }

    /// The windows that Alt+Tab's panel on `screen` has.
    fn switched(&self, screen: ScreenId) -> Vec<Entry> {
        let rule = &self.settings().switcher;
        switched(&self.list.windows, &self.list.desktops, &self.apps, rule, screen)
    }

    /// `screen` as the views lay the windows out on it, at the text size
    /// `text` as a factor.
    fn area(&self, screen: &Screen, text: f64) -> Area {
        Area {
            screen: screen.id,
            at: screen.place,
            size: (screen.size.width, screen.size.height),
            free: self.work_area(screen.id, text),
        }
    }

    /// Every screen, as [`Desk::area`].
    fn areas(&self, text: f64) -> Vec<Area> {
        self.screens.iter().map(|screen| self.area(screen, text)).collect()
    }

    /// Alt+Tab's panel for `key`, on a screen of the size `room` in lengths,
    /// if a panel opens for it: not while one is open, nor with no window.
    #[must_use]
    pub fn switcher_for(&self, key: ShellKey, room: Size) -> Option<Switcher> {
        let only_app = key.kind == ShellKeyKind::SwitchApp;
        if matches!(self.view, Some(View::Switcher(_))) {
            return None;
        }
        Switcher::open(key.screen, room, self.switched(key.screen), only_app, key.number)
    }

    /// Spread for `key`, at the text size `text` as a factor; none while it
    /// is open, as the key then closes it.
    #[must_use]
    pub fn spread_for(&self, key: ShellKey, text: f64) -> Option<Spread> {
        if matches!(&self.view, Some(View::Spread(spread)) if !spread.closing()) {
            return None;
        }
        let only_app = key.kind == ShellKeyKind::SpreadApp;
        let entries = self.view_entries();
        let mut spread = Spread::open(key.screen, &self.areas(text), &entries, only_app, text);
        spread.set_minimized(self.settings().spread.minimized, &entries);
        Some(spread)
    }

    /// The desktops of `screen`, once the window server told of them.
    #[must_use]
    pub fn desktops(&self, screen: ScreenId) -> Option<&ShellDesktops> {
        self.list.desktops.iter().find(|desktops| desktops.screen == screen)
    }

    /// What the desktop at `place` of `screen` is called: by its name, or by
    /// its number in the row.
    #[must_use]
    pub fn desktop_name(&self, screen: ScreenId, place: usize) -> Text {
        let number = self.desktops(screen).and_then(|d| d.row.get(place));
        let name = number.map_or("", |&number| self.names.name(screen, number));
        if name.is_empty() { t!("desktop-number", number = place + 1) } else { Text::data(name) }
    }

    /// What the overview of `screen` shows.
    fn contents(&self, screen: ScreenId) -> Option<Contents> {
        let desktops = self.desktops(screen)?;
        let on = |place: u32| {
            let here = |w: &&ShellWindow| w.desktop == place || w.is(state::EVERYWHERE);
            self.windows().iter().filter(|w| w.screen == Some(screen)).filter(here).count()
        };
        let row = (0u32..).zip(&desktops.row).map(|(place, &number)| overview::Desktop {
            number,
            name: self.names.name(screen, number).to_owned(),
            windows: on(place),
        });
        let mut windows = self.view_entries();
        windows.retain(|entry| entry.screen == screen && !entry.minimized);
        Some(Contents { windows, desktops: row.collect(), shown: desktops.shown as usize })
    }

    /// The overview for `screen`, at the text size `text` as a factor, with
    /// the name of the desktop at `naming` ready to type; none while it is
    /// open there, or before the screen's desktops are known.
    #[must_use]
    pub fn overview_for(
        &self,
        screen: ScreenId,
        text: f64,
        naming: Option<usize>,
    ) -> Option<Overview> {
        if matches!(&self.view, Some(View::Overview(open)) if !open.closing()) {
            return None;
        }
        let area = self.area(self.screen(screen)?, text);
        let mut overview = Overview::open(area, self.contents(screen)?, text);
        if let Some(at) = naming {
            overview.name(at);
        }
        Some(overview)
    }

    /// Tells the window server the desktops' names, makes the named ones
    /// that are missing, and keeps what changed.
    pub(super) fn name_desktops(&mut self, cx: &mut ModelCx<Desk>) {
        let kept = &self.preferences.desktop().desktops;
        let changes = self.names.heard(&self.screens, &self.list.desktops, kept);
        Desk::asks(changes.requests, cx);
        for (screen, names) in changes.kept {
            let done = self.preferences.keep_desktops(&screen, &names);
            self.changed(done, cx);
        }
    }

    /// Asks all of `requests` of the window server.
    pub(super) fn asks(requests: Vec<ShellRequest>, cx: &mut ModelCx<Desk>) {
        requests.into_iter().for_each(|request| cx.ask_shell(request));
    }

    fn drop_view_when_over(&mut self) {
        let over = match &self.view {
            Some(View::Switcher(switcher)) => switcher.over(),
            Some(View::Spread(spread)) => spread.over(),
            Some(View::Overview(overview)) => overview.over(),
            None => false,
        };
        if over {
            self.view = None;
        }
    }

    pub(super) fn view_command(&mut self, command: ViewCommand, cx: &mut ModelCx<Desk>) {
        match command {
            ViewCommand::Open(view) => self.open_view(*view, cx),
            ViewCommand::Switcher(input) => self.switcher_input(input, cx),
            ViewCommand::Spread(input) => self.spread_input(input, cx),
            ViewCommand::Overview(input) => self.overview_input(input, cx),
            ViewCommand::Menu(window, screen, at) => {
                cx.ask_shell(ShellRequest::OpenMenu(window, screen, at));
            }
        }
        self.drop_view_when_over();
    }

    fn open_view(&mut self, mut view: View, cx: &mut ModelCx<Desk>) {
        if let View::Switcher(switcher) = &mut view {
            let Some(number) = self.held else {
                // The key was let go or canceled as the panel was made: that
                // one has nothing to close it, and closes as it looks.
                self.end_scenes(&[], cx);
                self.views += 1;
                self.view = None;
                return;
            };
            switcher.hold(number);
        }
        let begun = match &mut view {
            View::Spread(spread) => spread.begin(),
            View::Overview(overview) => overview.commit(),
            View::Switcher(_) => Vec::new(),
        };
        self.end_scenes(&begun, cx);
        Desk::asks(begun, cx);
        self.views += 1;
        self.view = Some(view);
    }

    /// Ends the scenes of the view that another takes the place of, on the
    /// screens where that one begins none. The panels of the old view close,
    /// and a scene left behind keeps its windows small and deaf.
    fn end_scenes(&self, begun: &[ShellRequest], cx: &mut ModelCx<Desk>) {
        let mut ends = match &self.view {
            Some(View::Spread(old)) => old.end(),
            Some(View::Overview(old)) => old.end(),
            Some(View::Switcher(_)) | None => Vec::new(),
        };
        // One scene takes the place of another on its screen by itself.
        ends.retain(|end| {
            !begun.iter().any(|begin| {
                matches!((begin, end), (ShellRequest::Scene(on, ..), ShellRequest::EndScene(of))
                    if on == of)
            })
        });
        Desk::asks(ends, cx);
    }

    fn switcher_input(&mut self, input: SwitcherInput, cx: &mut ModelCx<Desk>) {
        let Some(View::Switcher(switcher)) = &mut self.view else { return };
        let requests = match input {
            SwitcherInput::Key(key) => switcher.key(key),
            SwitcherInput::Hover(window, at) => {
                switcher.hover(window, at);
                Vec::new()
            }
            SwitcherInput::Press(window) => switcher.show(window),
            SwitcherInput::Close(window) => switcher.close(window),
            SwitcherInput::Cancel => {
                switcher.cancel();
                Vec::new()
            }
        };
        Desk::asks(requests, cx);
    }

    fn spread_input(&mut self, input: SpreadInput, cx: &mut ModelCx<Desk>) {
        let found = match &input {
            SpreadInput::Typed(query) => self.windows_found(query, cx.now()),
            _ => HashSet::new(),
        };
        let Some(View::Spread(spread)) = &mut self.view else { return };
        let requests = match input {
            SpreadInput::Typed(query) => spread.typed(&query, found),
            SpreadInput::Arrow(direction) => {
                spread.arrow(direction);
                Vec::new()
            }
            SpreadInput::Enter => spread.enter(),
            SpreadInput::Delete => spread.delete(),
            SpreadInput::Hover(window, at) => {
                spread.hover(window, at);
                Vec::new()
            }
            SpreadInput::Press(window) => spread.show(window),
            SpreadInput::Close(window) => spread.close_window(window),
            SpreadInput::Leave => spread.close(),
        };
        Desk::asks(requests, cx);
    }

    fn overview_input(&mut self, input: overview::Input, cx: &mut ModelCx<Desk>) {
        let Some(View::Overview(overview)) = &mut self.view else { return };
        let requests = overview.input(input, self.clock.steady.now());
        let (screen, named) = (overview.screen(), overview.take_named());
        Desk::asks(requests, cx);
        let Some((number, name)) = named else { return };
        self.names.rename(screen, number, &name);
        self.name_desktops(cx);
        self.view_windows(cx);
    }

    /// The windows that `query` finds, as the Super menu's search does.
    fn windows_found(&self, query: &str, now: DateTime) -> HashSet<u64> {
        let results = self.search(query, now, '.');
        let hits = results.best.iter().chain(&results.windows);
        hits.filter_map(|hit| match hit.target {
            Target::Window(window) => Some(window),
            _ => None,
        })
        .collect()
    }

    /// The keys of a view that the window server tells the desk: how far on
    /// the choice of Alt+Tab is while it is held, and the end of that.
    pub(super) fn view_key(&mut self, key: ShellKey, cx: &mut ModelCx<Desk>) {
        let switching = matches!(key.kind, ShellKeyKind::Switch | ShellKeyKind::SwitchApp);
        if switching {
            self.held = (key.phase == ShellKeyPhase::Held).then_some(key.number);
        }
        match (&mut self.view, key.phase) {
            (Some(View::Switcher(switcher)), ShellKeyPhase::Held) if switching => {
                switcher.hold(key.number);
            }
            (Some(View::Switcher(switcher)), ShellKeyPhase::LetGo) if switching => {
                Desk::asks(switcher.let_go(), cx);
            }
            (Some(View::Switcher(switcher)), ShellKeyPhase::Canceled) if switching => {
                switcher.cancel();
            }
            _ => {}
        }
        self.drop_view_when_over();
    }

    /// The windows changed.
    pub(super) fn view_windows(&mut self, cx: &mut ModelCx<Desk>) {
        let entries = self.view_entries();
        // What is typed in Spread finds other windows than it did.
        let found = match &self.view {
            Some(View::Spread(spread)) => self.windows_found(spread.query(), cx.now()),
            _ => HashSet::new(),
        };
        let switched = match &self.view {
            Some(View::Switcher(switcher)) => self.switched(switcher.screen()),
            _ => Vec::new(),
        };
        let minimized = self.settings().spread.minimized;
        let contents = match &self.view {
            Some(View::Overview(overview)) => self.contents(overview.screen()),
            _ => None,
        };
        match &mut self.view {
            Some(View::Switcher(switcher)) => switcher.refresh(switched),
            Some(View::Spread(spread)) => {
                Desk::asks(spread.follow_minimized(minimized, &entries), cx);
                Desk::asks(spread.refresh(&entries, found), cx);
            }
            Some(View::Overview(overview)) => {
                if let Some(contents) = contents {
                    Desk::asks(overview.refresh(contents), cx);
                }
            }
            None => {}
        }
        self.drop_view_when_over();
    }

    /// The screens changed: a view has no panel on one that is gone, and
    /// lays its windows out again on one that has another size.
    pub(super) fn view_screens(&mut self, cx: &mut ModelCx<Desk>) {
        let text = match &self.view {
            Some(View::Spread(spread)) => spread.text(),
            Some(View::Overview(overview)) => overview.text(),
            Some(View::Switcher(_)) | None => 1.0,
        };
        let areas = self.areas(text);
        let of = |screen: ScreenId| areas.iter().copied().find(|area| area.screen == screen);
        let requests = match &mut self.view {
            Some(View::Spread(spread)) => spread.screens(&areas),
            Some(View::Switcher(switcher)) => {
                if of(switcher.screen()).is_none() {
                    switcher.cancel();
                }
                Vec::new()
            }
            Some(View::Overview(overview)) => {
                if let Some(area) = of(overview.screen()) {
                    overview.resize(area)
                } else {
                    self.view = None;
                    Vec::new()
                }
            }
            None => Vec::new(),
        };
        Desk::asks(requests, cx);
        self.drop_view_when_over();
    }

    /// The window server told of a scene.
    pub(super) fn view_scene(&mut self, screen: ScreenId, told: SceneTold) {
        match &mut self.view {
            Some(View::Spread(spread)) => spread.told(screen, told),
            Some(View::Overview(overview)) if overview.screen() == screen => overview.told(told),
            _ => {}
        }
        self.drop_view_when_over();
    }
}
