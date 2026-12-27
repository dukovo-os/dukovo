// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows of the program that go together as tabs of one frame
//! (`dukovo_tabs_v1`). There may be any number, beside the one window of
//! [`Client`], and each is known by its number.

use wayland_client::protocol::{wl_buffer, wl_surface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};
use window_protocols::client::{self, Tabs, TabsTold};
use window_protocols::tabs::Mode;
use window_protocols::title_bar::{Kind, bar};

use crate::{Client, Outcome, Role, Told};

/// How a window that may be a tab opens.
#[derive(Clone, Debug)]
pub struct TabOf {
    /// Its title.
    pub title: String,
    /// The pattern of its own pixels.
    pub seed: u32,
    /// How large its pixels are, unless the window server asks for another
    /// size.
    pub size: (u32, u32),
    /// Whether it opens as a tab, what its bar shows, and its group's name.
    /// With none, the window has no tabs object.
    pub group: Option<(Mode, u32, String)>,
    /// The application it says it is of.
    pub app: String,
    /// The window it opens beside, by its number.
    pub beside: Option<usize>,
    /// The window it is a modal dialog of, by its number.
    pub dialog_of: Option<usize>,
    /// The name the window server is to know it by again.
    pub name: Option<String>,
    /// Whether no other program is shown it.
    pub private: bool,
    /// Whether it has changes not saved.
    pub edited: bool,
}

impl Default for TabOf {
    fn default() -> TabOf {
        TabOf {
            title: "window-test tab".to_owned(),
            seed: 0,
            size: (400, 240),
            group: Some((Mode::Preferred, 0, String::new())),
            app: "org.dukovo.window-test".to_owned(),
            beside: None,
            dialog_of: None,
            name: None,
            private: false,
            edited: false,
        }
    }
}

/// What the window server last told of such a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabTold {
    /// Whether it is the one the person works in.
    pub active: bool,
    /// Whether it was told that nobody can see it.
    pub suspended: bool,
    /// Whether it is to be maximized.
    pub maximized: bool,
    /// The size it is to have, where 0 leaves a side to the program.
    pub size: (i32, i32),
    /// How often it was asked to close.
    pub closed: u32,
    /// The serial of the configure it is to answer.
    configured: Option<u32>,
}

/// Which window a toplevel is of.
#[derive(Debug)]
pub(crate) struct Numbered(usize);

/// One such window, as the program keeps it.
#[derive(Debug)]
pub(crate) struct TabWindow {
    surface: wl_surface::WlSurface,
    role: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    tabs: Option<Tabs>,
    bar: client::TitleBar,
    shown: Option<wl_buffer::WlBuffer>,
    size: (u32, u32),
    seed: u32,
}

impl Client {
    /// Opens a window as `of` says and has it drawn as the window server
    /// asks. Returns its number once the window server has its pixels.
    ///
    /// # Errors
    ///
    /// When the window server offers no windows, tabs or title bars, or is
    /// gone or does not answer.
    pub fn open_tab(&mut self, of: &TabOf) -> Outcome<usize> {
        let handle = self.queue.handle();
        let number = self.tabs.len();
        let (Some(compositor), Some(shell)) = (&self.told.compositor, &self.told.shell) else {
            return Err("the window server offers no windows".into());
        };
        let surface = compositor.create_surface(&handle, ());
        let role = shell.get_xdg_surface(&surface, &handle, Role::Tab(number));
        let toplevel = role.get_toplevel(&handle, Numbered(number));
        toplevel.set_title(of.title.clone());
        toplevel.set_app_id(of.app.clone());
        let backend = self.connection.backend();
        let registry = self.told.registry.as_ref().ok_or("no registry")?.id();
        let bars = self.told.title_bars.ok_or("the window server offers no title bars")?;
        let bar = client::TitleBar::of(&backend, &registry, bars, &toplevel.id())?;
        bar.keep_full()?;
        let global = self.told.tab_bars.ok_or("the window server offers no tabs")?;
        let tabs = match &of.group {
            None => None,
            Some((mode, flags, group)) => {
                let tabs = Tabs::of(&backend, &registry, global, &toplevel.id())?;
                tabs.set_group(*mode, *flags, group)?;
                if let Some(beside) = of.beside {
                    tabs.open_beside(&self.tab(beside)?.toplevel.id())?;
                }
                Some(tabs)
            }
        };
        if let Some(parent) = of.dialog_of {
            toplevel.set_parent(Some(&self.tab(parent)?.toplevel));
            let modal = self.told.dialogs.manager.as_ref();
            let modal = modal.ok_or("the window server offers no xdg_wm_dialog_v1")?;
            modal.get_xdg_dialog(&toplevel, &handle, ()).set_modal();
        }
        if let Some(name) = &of.name {
            let names = self.told.names.ok_or("the window server keeps no places")?;
            client::name_window(&backend, &registry, names, &toplevel.id(), name)?;
        }
        self.told.tabs.push(TabTold::default());
        self.tabs.push(TabWindow {
            surface,
            role,
            toplevel,
            tabs,
            bar,
            shown: None,
            size: of.size,
            seed: of.seed,
        });
        self.tab_hints(number, of.private, of.edited)?;
        self.tab(number)?.surface.commit();
        self.awaited(|told| told.tabs[number].configured)?;
        self.follow_tabs()?;
        Ok(number)
    }

    fn tab(&self, number: usize) -> Outcome<&TabWindow> {
        self.tabs.get(number).ok_or_else(|| "no such window".into())
    }

    /// Says of the window numbered `number` whether it is private and whether
    /// it has changes not saved, from its next commit.
    ///
    /// # Errors
    ///
    /// When there is no such window, or the window server is gone.
    pub fn tab_hints(&mut self, number: usize, private: bool, edited: bool) -> Outcome {
        let private = if private { bar::PRIVATE } else { 0 };
        let edited = if edited { bar::EDITED } else { 0 };
        self.tab(number)?.bar.hints(private | edited, Kind::Normal)?;
        Ok(())
    }

    /// Has every such window that was asked to be drawn anew be drawn as it
    /// was asked, until none is any more.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn follow_tabs(&mut self) -> Outcome {
        self.caught_up()?;
        while let Some(number) = self.told.tabs.iter().position(|told| told.configured.is_some()) {
            self.draw_tab(number)?;
            self.caught_up()?;
        }
        Ok(())
    }

    /// Draws the window numbered `number` as it was last asked to be.
    fn draw_tab(&mut self, number: usize) -> Outcome {
        let told = &mut self.told.tabs[number];
        let (serial, asked) = (told.configured.take(), told.size);
        let Some(window) = self.tabs.get(number) else { return Ok(()) };
        if !window.surface.is_alive() {
            return Ok(());
        }
        let side = |asked: i32, has: u32| if asked > 0 { asked as u32 } else { has };
        let size = (side(asked.0, window.size.0), side(asked.1, window.size.1));
        let (buffer, _) = self.buffer(size, &Client::pattern(size, window.seed))?;
        let window = &mut self.tabs[number];
        if let Some(serial) = serial {
            window.role.ack_configure(serial);
        }
        window.surface.attach(Some(&buffer), 0, 0);
        window.surface.damage_buffer(0, 0, size.0 as i32, size.1 as i32);
        window.surface.commit();
        window.size = size;
        if let Some(before) = window.shown.replace(buffer) {
            before.destroy();
        }
        self.sent()
    }

    /// Says that the window numbered `number` is of the application `app`.
    ///
    /// # Errors
    ///
    /// When there is no such window, or the window server is gone.
    pub fn tab_app(&mut self, number: usize, app: &str) -> Outcome {
        self.tab(number)?.toplevel.set_app_id(app.into());
        self.sent()
    }

    /// Commits the window numbered `number` as it is, with what the program
    /// said of it since.
    ///
    /// # Errors
    ///
    /// When there is no such window, or the window server is gone.
    pub fn commit_tab(&mut self, number: usize) -> Outcome {
        self.tab(number)?.surface.commit();
        self.sent()
    }

    /// What the window server last told of the window numbered `number`.
    ///
    /// # Errors
    ///
    /// When there is no such window, or the window server is gone.
    pub fn tab_told(&mut self, number: usize) -> Outcome<TabTold> {
        self.sent()?;
        let told = self.told.tabs.get(number).ok_or("no such window")?;
        Ok(TabTold { configured: None, ..*told })
    }

    /// What the tabs object of the window numbered `number` was told since
    /// this was last asked.
    ///
    /// # Errors
    ///
    /// When there is no such window, it has no such object, or the window
    /// server is gone.
    pub fn tabs_told(&mut self, number: usize) -> Outcome<Vec<TabsTold>> {
        self.sent()?;
        Ok(self.tabs_object(number)?.told())
    }

    /// The tabs object of the window numbered `number`.
    ///
    /// # Errors
    ///
    /// When there is no such window or it has none.
    pub fn tabs_object(&self, number: usize) -> Outcome<&Tabs> {
        self.tab(number)?.tabs.as_ref().ok_or_else(|| "the window has no tabs object".into())
    }

    /// Asks for the window numbered `number` to be the tab after the one
    /// numbered `sibling`.
    ///
    /// # Errors
    ///
    /// When one of them is not there, or the window server is gone.
    pub fn tab_beside(&mut self, number: usize, sibling: usize) -> Outcome {
        let sibling = self.tab(sibling)?.toplevel.id();
        self.tabs_object(number)?.open_beside(&sibling)?;
        self.sent()
    }

    /// Asks for the window numbered `number` to be maximized, or no more.
    ///
    /// # Errors
    ///
    /// When there is no such window, or the window server is gone.
    pub fn maximize_tab(&mut self, number: usize, on: bool) -> Outcome {
        let toplevel = &self.tab(number)?.toplevel;
        if on {
            toplevel.set_maximized();
        } else {
            toplevel.unset_maximized();
        }
        self.sent()
    }

    /// Takes the window numbered `number` away. The numbers of the others
    /// stay.
    ///
    /// # Errors
    ///
    /// When there is no such window, or the window server is gone.
    pub fn end_tab(&mut self, number: usize) -> Outcome {
        let window = self.tab(number)?;
        window.toplevel.destroy();
        window.role.destroy();
        window.surface.destroy();
        self.sent()
    }

    /// Which such window the keyboard is on.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn keyboard_on_tab(&mut self) -> Outcome<Option<usize>> {
        self.sent()?;
        let on = self.told.dialogs.keyboard.as_ref();
        Ok(on.and_then(|on| self.tabs.iter().position(|window| window.surface == *on)))
    }
}

/// The xdg_surface of the window numbered `number` was configured.
pub(crate) fn configured(told: &mut Told, number: usize, serial: u32) {
    if let Some(tab) = told.tabs.get_mut(number) {
        tab.configured = Some(serial);
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, Numbered> for Told {
    fn event(
        told: &mut Told,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        number: &Numbered,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let Some(tab) = told.tabs.get_mut(number.0) else { return };
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                let (states, _) = states.as_chunks::<4>();
                let has = |state: xdg_toplevel::State| {
                    states.iter().any(|its| u32::from_ne_bytes(*its) == state as u32)
                };
                tab.active = has(xdg_toplevel::State::Activated);
                tab.suspended = has(xdg_toplevel::State::Suspended);
                tab.maximized = has(xdg_toplevel::State::Maximized);
                tab.size = (width, height);
            }
            xdg_toplevel::Event::Close => tab.closed += 1,
            _ => {}
        }
    }
}
