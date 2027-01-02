// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dukovo's desktop, desktopd(8), in three layers.
//!
//! What it knows without any panel: the apps its menus show ([`apps`]) and
//! their icons ([`icons`]), how they are used ([`usage`]), the Super menu's
//! search ([`search`]) with the pages of Settings ([`settings_pages`]), the
//! pictures behind the windows ([`wallpaper`]), the state the notification area
//! shows ([`machine`]), the person ([`person`]) and their settings
//! ([`preferences`]).
//!
//! Over those are the models of the panels, which say what a panel shows
//! and take what was pressed: the taskbar's buttons ([`taskbar`]), the
//! Super menu ([`super_menu`]), the right-press menus ([`menus`]), what is
//! asked of the sign-in service ([`session`]), the Run box ([`run`]), what
//! was copied ([`copies`]), the notice of the first time ([`first_time`]),
//! the icons on the desktop ([`desktop_icons`]) and the views over the
//! windows ([`views`]): Alt+Tab ([`switcher`]), Spread ([`spread`]) and the
//! desktops' overview ([`overview`]), whose names [`desktops`] keeps. None of
//! these draws a widget or opens a window. Where a file or a socket is, the
//! caller says: the system's places are constants beside what reads them.
//!
//! What is on the screen: one [`desk`] holds the state, the [`panels`] read
//! it and send it what was pressed, and [`look`] has how they are drawn.
//!
//! What goes wrong is said to the person where they asked for it, and
//! otherwise in the system log, which `log` shows.

#![forbid(unsafe_code)]

pub mod apps;
pub mod copies;
pub mod desk;
pub mod desktop_files;
pub mod desktop_icons;
pub mod desktops;
pub mod files;
pub mod first_time;
pub mod for_clients;
pub mod icons;
pub mod log;
pub mod look;
pub mod machine;
pub mod menus;
pub mod notes;
pub mod overview;
pub mod panels;
pub mod person;
pub mod pictures;
pub mod preferences;
pub mod previews;
pub mod program;
pub mod quick;
pub mod run;
pub mod search;
pub mod session;
pub mod settings_pages;
pub mod slot;
pub mod spread;
pub mod startup;
pub mod steady;
mod store;
pub mod super_menu;
pub mod switcher;
pub mod taskbar;
pub mod text;
mod title_icons;
pub mod usage;
pub mod views;
pub mod wallpaper;

#[cfg(test)]
mod scratch;
