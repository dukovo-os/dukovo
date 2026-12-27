// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who a window belongs to (ADR 1200): the launcher its program was
//! started from, as the menus and the taskbar show it.
//!
//! It comes from who started the program, never from what the program says
//! of itself. A bundle's app is known by the socket its runner brought,
//! and a program of the system by the process that was started
//! ([`Started`]). Only among the launchers of its own bundle does an app
//! choose, by the application ID of its window. Every other window is a
//! program's, whose application ID proves nothing.

use launchers::{LIST_MAX, Launcher, System};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use window_protocols::shell::ID_MOST;

use super::cleaned;
use super::started::{Started, is_of};
use crate::clients::{Kind, Peer};
use crate::shell::Shell;
use crate::terminal;

/// The launcher a bundle has of itself, which stands for the bundle where
/// nothing says which of its launchers a window is of.
const MAIN: &str = "main";

/// Who a window belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Belongs {
    /// The launcher of this ID.
    Launcher(String),
    /// A program with no launcher.
    Program {
        /// The application ID it gave itself, which proves nothing.
        application: String,
        /// Whether it runs as the administrator.
        elevated: bool,
    },
}

/// The launchers there are.
#[derive(Debug, Default)]
pub struct Launchers {
    system: Vec<System>,
    bundles: Vec<Launcher>,
}

impl Belongs {
    /// The ID of the launcher it is of, if it is one's.
    pub fn launcher(self) -> Option<String> {
        match self {
            Belongs::Launcher(id) => Some(id),
            Belongs::Program { .. } => None,
        }
    }
}

impl Launchers {
    /// The system's own launchers are `system`.
    pub fn set_system(&mut self, system: Vec<System>) {
        self.system = system;
    }

    /// The bundles' launchers are `bundles`, as bundled(8) lists them. One
    /// whose ID names no bundle would pass for the system's, and is left
    /// out.
    pub fn set_bundles(&mut self, mut bundles: Vec<Launcher>) {
        bundles.retain(|launcher| launcher.id.contains('/'));
        bundles.truncate(LIST_MAX);
        self.bundles = bundles;
    }

    /// The system's own launcher of the ID `id`, with what it starts.
    pub fn of_system(&self, id: &str) -> Option<&System> {
        self.system.iter().find(|system| system.launcher.id == id)
    }

    /// The system's own launcher whose program AI clients know as the app
    /// `app`.
    pub fn of_app(&self, app: &str) -> Option<&System> {
        self.system.iter().find(|system| system.app.as_deref() == Some(app))
    }

    /// The launcher of the ID `id`.
    pub fn get(&self, id: &str) -> Option<&Launcher> {
        let own = self.of_system(id).map(|system| &system.launcher);
        own.or_else(|| self.bundles.iter().find(|launcher| launcher.id == id))
    }

    /// The command and the arguments that start the system's own launcher
    /// `id`, or its task `task`, if there is such a one: in a terminal, for
    /// one that runs in a terminal.
    pub fn command_of(&self, id: &str, task: Option<&str>) -> Option<Vec<String>> {
        let system = self.of_system(id)?;
        let terminal = system.launcher.terminal.then(|| terminal::PROGRAM.to_owned());
        Some(terminal.into_iter().chain(system.command(task)?).collect())
    }

    /// The ID of the launcher of the bundle `bundle` that a window of the
    /// application ID `application` is of: the one of the same last part,
    /// or else the bundle's main one, or its first. A bundle whose
    /// launchers are not known has its main one.
    fn of_bundle(&self, bundle: &str, application: &str) -> String {
        let last = application.rsplit(['.', '/']).next().unwrap_or_default();
        let own = || self.bundles.iter().filter(|launcher| is_of(&launcher.id, bundle));
        let named = |name: &str| {
            own().find(|launcher| launcher.id.split_once('/').is_some_and(|(_, its)| its == name))
        };
        let its = named(last).or_else(|| named(MAIN)).or_else(|| own().next());
        its.map_or_else(|| format!("{bundle}/{MAIN}"), |launcher| launcher.id.clone())
    }
}

/// What windows are told apart by: what was started, and the launchers.
#[derive(Debug, Default)]
pub struct Owners {
    /// The programs the system started.
    pub started: Started,
    /// The launchers there are.
    pub launchers: Launchers,
}

impl Owners {
    /// Who a window belongs to whose program is of the kind `kind`, runs as
    /// the process `process` and gave it the application ID `application`.
    fn of(&self, kind: &Kind, process: u64, application: String) -> Belongs {
        match kind {
            Kind::App(app) => {
                let with = self.started.launcher_of_bundle(&app.id).map(str::to_owned);
                let or = || self.launchers.of_bundle(&app.id, &application);
                Belongs::Launcher(with.unwrap_or_else(or))
            }
            Kind::Own => match self.started.launcher_of(process) {
                Some(launcher) => Belongs::Launcher(launcher.to_owned()),
                None => Belongs::Program { application, elevated: false },
            },
            Kind::Elevated => Belongs::Program { application, elevated: true },
        }
    }

    /// Who the window whose own surface is `surface` belongs to.
    pub fn of_window(&self, surface: &WlSurface) -> Belongs {
        let application = application_of(surface);
        match surface.client() {
            Some(client) => {
                let who = &Peer::of(&client).who;
                self.of(&who.kind, who.process, application)
            }
            None => Belongs::Program { application, elevated: false },
        }
    }
}

/// The application ID the program of the window `surface` gave it.
fn application_of(surface: &WlSurface) -> String {
    let given = with_states(surface, |states| {
        let role = states.data_map.get::<XdgToplevelSurfaceData>()?;
        role.lock().ok()?.app_id.clone()
    });
    given.map_or_default(|given| cleaned(&given, ID_MOST).into_owned())
}

impl Shell {
    /// Who the window whose own surface is `surface` belongs to.
    pub fn belongs(&self, surface: &WlSurface) -> Belongs {
        self.desktopd.owners.of_window(surface)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use launchers::Task;

    use super::*;
    use crate::clients::App;
    use crate::shell_protocol::started::TERMINAL;

    fn launcher(id: &str) -> Launcher {
        let tasks = vec![Task { id: "new".to_owned(), name: "New".to_owned() }];
        Launcher { id: id.to_owned(), tasks, ..Launcher::default() }
    }

    fn app(id: &str) -> Kind {
        Kind::App(Arc::new(App { id: id.to_owned(), reads_clipboard: false, quiet: false }))
    }

    /// Whose a window of `kind` and the process 40 is that calls itself
    /// `application`.
    fn of(owners: &Owners, kind: &Kind, application: &str) -> Belongs {
        owners.of(kind, 40, application.to_owned())
    }

    fn its(id: &str) -> Belongs {
        Belongs::Launcher(id.to_owned())
    }

    fn owners(bundles: &[&str]) -> Owners {
        let mut owners = Owners::default();
        owners.launchers.set_bundles(bundles.iter().map(|id| launcher(id)).collect());
        owners
    }

    #[test]
    fn a_bundle_s_window_is_of_the_launcher_its_application_id_ends_as_or_of_the_main_one() {
        let owners = owners(&["org.example.office/write", "org.example.office/main"]);
        let office = app("org.example.office");
        assert_eq!(
            of(&owners, &office, "org.example.office.write"),
            its("org.example.office/write")
        );
        for other in ["", "org.example.office", "org.example.office.draw", "write.x"] {
            assert_eq!(of(&owners, &office, other), its("org.example.office/main"), "{other}");
        }
    }

    #[test]
    fn a_bundle_with_no_main_launcher_has_its_first_and_one_not_listed_its_main() {
        let owners = owners(&["org.example.office/write", "org.example.office/draw"]);
        let first = its("org.example.office/write");
        assert_eq!(of(&owners, &app("org.example.office"), ""), first);
        assert_eq!(of(&owners, &app("org.example.notes"), "x"), its("org.example.notes/main"));
    }

    #[test]
    fn a_bundle_s_window_that_claims_another_s_application_id_stays_its_own_bundle_s() {
        let owners = owners(&["org.example.notes/main", "org.dukovo.settings/main"]);
        for claimed in ["org.dukovo.settings", "org.dukovo.settings/main", TERMINAL] {
            let whose = of(&owners, &app("org.example.notes"), claimed);
            assert_eq!(whose, its("org.example.notes/main"), "{claimed}");
        }
    }

    #[test]
    fn an_app_is_the_launcher_s_it_was_started_with_whatever_it_calls_itself() {
        let mut owners = owners(&["org.example.office/main", "org.example.office/write"]);
        owners.started.add(90, "org.example.office/write", None);
        let whose = of(&owners, &app("org.example.office"), "org.example.office.main");
        assert_eq!(whose, its("org.example.office/write"));
    }

    #[test]
    fn a_program_is_a_launcher_s_by_its_process_alone_and_an_elevated_one_never_is() {
        let mut owners = owners(&[]);
        let program = |elevated| Belongs::Program { application: TERMINAL.to_owned(), elevated };
        assert_eq!(of(&owners, &Kind::Own, TERMINAL), program(false));
        owners.started.add(40, TERMINAL, None);
        assert_eq!(of(&owners, &Kind::Own, "x"), its(TERMINAL));
        assert_eq!(of(&owners, &Kind::Elevated, TERMINAL), program(true));
    }

    #[test]
    fn a_bundle_s_list_brings_no_launcher_of_the_system_s() {
        let owners = owners(&["terminal", "org.example.notes/main"]);
        assert!(owners.launchers.get("terminal").is_none());
        assert!(owners.launchers.get("org.example.notes/main").is_some());
    }
}
