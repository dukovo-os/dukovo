// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window as a tab of a frame that several windows share (section 7.8 of
//! the design): which windows it goes with, where it is among them, and the
//! commands of the Window group that act on tabs.
//!
//! The window server holds the frame and moves the tabs, so nothing here
//! says what the bar shows: a window says its group as it opens
//! ([`AppHost::tab_group`]), hears its place, and asks for the rest. When
//! two windows that should go together do not, compare their groups: windows
//! with no `.tab_group` go with those of the same component. When New Tab is
//! missing from a bar or a menu, look at [`AppHost::makes_tabs_like`]: only a
//! window of the kind the app opens with has another beside it.

use dukui_platform::{
    Claim, GROUP_NAME_MOST, Platform, PlatformError, TabAct, TabGroup, TabPlace, WindowId,
};

use super::keys::Own;
use super::opening::{MadeWindow, OwnWindow};
use super::windows::{Opening, or_logged};
use super::{AppHost, Common, WindowHost};
use crate::ids::InstanceId;
use crate::log;
use crate::recording::batch::{Opened, OwnKind};
use crate::restore::kind_name;
use crate::stored::disk::digest;
use crate::window::{Tabbing, WindowId as PublicId, WindowSpec};
use crate::{CommandState, Text};

/// What a window knows of its frame's tabs.
#[derive(Debug, Default)]
pub(super) struct Tabs {
    /// The windows it goes with, unless it is never a tab.
    pub(super) group: Option<TabGroup>,
    /// Where it is among them, as last heard.
    pub(super) place: TabPlace,
}

impl Tabs {
    /// What a window opened as a tab of `group` knows at first.
    pub(super) fn of(group: Option<TabGroup>) -> Tabs {
        Tabs { group, place: TabPlace::default() }
    }

    /// What the window asks for as it opens again.
    pub(super) fn again(&self) -> Option<TabGroup> {
        self.group.clone().map(|group| TabGroup { beside: None, ..group })
    }

    /// Whether the app opens another tab beside the window.
    pub(super) fn makes(&self) -> bool {
        self.group.as_ref().is_some_and(|group| group.makes)
    }

    /// Whether the window may have others beside it, in an app that opens
    /// several windows if `several`: a window that is always alone has no
    /// use for the commands of tabs.
    pub(super) fn may_share(&self, several: bool) -> bool {
        let shares = self.place.count > 1 || self.place.others > 0;
        self.group.is_some() && (several || shares)
    }

    /// Whether `own`, one of DukUI's commands, can run in the window now:
    /// those that act on tabs ask for tabs to act on.
    pub(super) fn state_of(&self, own: Own) -> CommandState {
        let why = match own {
            Own::ShowNextTab | Own::ShowPreviousTab | Own::MoveTab if self.place.count < 2 => {
                "dukui-tabs-only-one"
            }
            Own::MergeWindows if self.place.others == 0 => "dukui-tabs-none-to-merge",
            _ => return CommandState::available(),
        };
        CommandState::unavailable(Text::message(why))
    }
}

impl WindowHost {
    /// Has the window server do `act` with the tabs of the window's frame.
    pub(super) fn act_on_tabs<P: Platform>(&mut self, app: &mut Common<P>, act: TabAct) {
        match app.platform.act_on_tabs(self.id, act) {
            Ok(()) => {}
            Err(PlatformError::Lacks(_)) => {
                log::info(format_args!("this window server has no windows as tabs"));
            }
            Err(error) => log::info(format_args!("the tabs were not told: {error}")),
        }
    }
}

impl<P: Platform> AppHost<P> {
    /// The windows that a window of the component `root`, opened as `spec`
    /// and belonging to another if `owned`, goes with as tabs: none for one
    /// that is never a tab.
    pub(super) fn tab_group(
        &self,
        root: InstanceId,
        spec: &WindowSpec,
        owned: bool,
        beside: Option<WindowId>,
    ) -> Option<TabGroup> {
        let tabbing = match spec.tabbing {
            Tabbing::Never => return None,
            Tabbing::Automatic => dukui_platform::Tabbing::Automatic,
            Tabbing::Preferred => dukui_platform::Tabbing::Preferred,
        };
        if owned || spec.panel.is_some() || spec.over.is_some() {
            return None;
        }
        let component = self.app.runtime.component_type(root);
        let name = match &spec.tab_group {
            Some(name) => format!("group {name}"),
            None => format!("kind {}", kind_name(component)),
        };
        let name = if name.len() > GROUP_NAME_MOST { digest(name.as_bytes()) } else { name };
        let makes = self.makes_tabs_like(component);
        Some(TabGroup { tabbing, name, makes, always: spec.tab_bar, beside })
    }

    /// Whether the app opens another window like one of the component type
    /// named `component`: of the kind it opens with, and not one of a kind.
    fn makes_tabs_like(&self, component: &str) -> bool {
        let first = self.own.as_ref().filter(|own| !own.single).map(|own| &own.first);
        first.is_some_and(|first| first.component_name == component)
    }

    /// Opens a window of the app's first kind as the tab after the window
    /// `beside`, as a tab like it: in its group, and private if it is, for
    /// the window server puts no other beside it.
    pub(super) fn open_tab(&mut self, beside: PublicId) {
        let open = |window: &&WindowHost| window.open && window.public == beside;
        let Some(asker) = self.windows.iter().find(open).filter(|asker| asker.tabs.makes()) else {
            return;
        };
        let (beside, like) = (asker.id, asker.lasting.spec().clone());
        let own = self.own.as_ref().and_then(|own| own.of(OwnKind::First));
        let Some(MadeWindow { component, make, mut spec }) = own.map(OwnWindow::window) else {
            return;
        };
        spec.tabbing = like.tabbing;
        (spec.tab_group, spec.tab_bar) = (like.tab_group, like.tab_bar);
        spec.private |= like.private;
        let made = MadeWindow { component, make, spec };
        let opening =
            Opening { claim: Some(Claim::Person), beside: Some(beside), ..Opening::default() };
        or_logged(self.open_made(made, opening, Some(Opened::Own(OwnKind::First))).map(drop));
    }
}
