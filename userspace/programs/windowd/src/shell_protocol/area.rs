// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktopd shows for the system in its notification area
//! (`dukovo_shell_area_v1`): the notifications, the mark that says which AI
//! clients act for the person, and the one that says which apps see the
//! screen.
//!
//! The first two are windowd's to show while desktopd does not
//! ([`crate::banners`], [`crate::consent`]), and it is taken to do so only
//! while it has its object and runs. One that owes an answer for
//! [`HANGS_NS`] shows neither, until it answers. It is asked for one after
//! each notification that comes and each change of who acts, so that a
//! desktopd that hangs keeps neither from the person. The sign of who sees
//! the screen is windowd's own always ([`crate::capture::sign`]), and
//! desktopd's mark stands beside it.
//!
//! The connection to notifyd(8) comes from the session: it speaks for the
//! person's account, which desktopd could not say of itself. windowd
//! passes it on and does not read it.

use std::ffi::CString;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;

use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use window_protocols::shell::{
    ACTING_MOST, CAPTURING_MOST, ID_MOST, NAME_MOST, TITLE_MOST, area, manager,
};

use super::{Desktopd, Fault, HANGS_NS, cleaned, send, text_of};
use crate::capture::sign::Shares;
use crate::consent::Consents;
use crate::shell::Shell;
use crate::shell_protocol::serials::Use;

/// desktopd's object for the notification area.
#[derive(Debug, Default)]
pub struct Area {
    object: Option<ObjectId>,
    /// The name of its panels that have the mark of the AI clients; empty
    /// for none.
    mark: String,
    /// Whether it asked for a connection to notifyd and has no answer.
    asks: bool,
    /// Whether the session was asked for one and has not answered: that is
    /// good for a desktopd that takes the place of the one it was for.
    underway: bool,
    /// Whether it has the connection it asked for last.
    given: bool,
    /// Whether the person asked for the list of what the AI clients do.
    clients: bool,
    /// Who it was told acts, and how many more.
    told: Option<(String, u32)>,
    /// What it was told of the apps that capture.
    shares: Vec<Shares>,
    /// Whether it is to be asked if it runs, since what it was told is to
    /// show.
    is_to_answer: bool,
    /// Whether it was found to hang, and has not answered since.
    hangs: bool,
}

impl Area {
    /// desktopd answered its ping.
    pub(super) fn answered(&mut self) {
        self.hangs = false;
    }

    /// desktopd let the object go, or ended.
    pub(super) fn lost(&mut self) {
        *self = Area { underway: self.underway, ..Area::default() };
    }

    /// Whether desktopd shows what the area is for.
    fn shows(&self) -> bool {
        self.object.is_some() && !self.hangs
    }
}

/// The names of the AI clients that act, one to a line and the one that
/// began last first, and how many more do whose names have no room.
fn acting(consents: &Consents) -> (String, u32) {
    let (mut names, mut more) = (String::new(), 0);
    let clients: Vec<_> = consents.acting.clients().collect();
    for client in clients.iter().rev() {
        let name = cleaned(client.name, ACTING_MOST);
        let gap = usize::from(!names.is_empty());
        if names.len() + gap + name.len() > ACTING_MOST {
            more += 1;
            continue;
        }
        if gap > 0 {
            names.push('\n');
        }
        names.push_str(&name);
    }
    (names, more)
}

impl Desktopd {
    /// Whether desktopd shows the notifications: it has its object, was
    /// given its connection to notifyd, and does not hang.
    pub fn shows_notifications(&self) -> bool {
        self.area.shows() && self.area.given
    }

    /// The name of the panels that have the mark of the AI clients, while
    /// desktopd shows it.
    pub fn mark(&self) -> Option<&str> {
        Some(self.area.mark.as_str()).filter(|mark| self.area.shows() && !mark.is_empty())
    }

    /// When desktopd is found to hang, on the monotonic clock, if it shows
    /// something and owes an answer.
    pub fn area_hangs_at(&self) -> Option<u64> {
        let since = self.owes_since().filter(|_| self.area.shows())?;
        Some(since.saturating_add(HANGS_NS))
    }

    /// Whether desktopd is to be asked if it runs, for who it was told acts
    /// or since a notification `came`, and does not owe an answer already.
    pub fn area_asks(&self, came: bool) -> bool {
        (came || self.area.is_to_answer) && self.owes_since().is_none()
    }

    /// Finds whether desktopd hangs at `now_ns`, and asks it if it runs when
    /// [`Desktopd::area_asks`] says so. Returns whether either was so.
    pub fn area_step(&mut self, now_ns: u64, came: bool) -> bool {
        let hangs = self.area_hangs_at().is_some_and(|at| at <= now_ns);
        self.area.hangs |= hangs;
        let asks = self.area_asks(came);
        if asks {
            self.area.is_to_answer = false;
            self.ask_alive(now_ns);
        }
        hangs || asks
    }

    /// Tells desktopd who acts for the person, if that changed.
    pub fn tell_acting(&mut self, consents: &Consents) {
        let Some(object) = &self.area.object else { return };
        let told = acting(consents);
        if self.area.told.as_ref() == Some(&told) {
            return;
        }
        // It has no control character, and so no NUL.
        let names = CString::new(told.0.as_str()).unwrap_or_default();
        let args = [Argument::Str(Some(Box::new(names))), Argument::Uint(told.1)];
        send(&self.display, object, area::ACTING, args);
        self.area.is_to_answer |= !told.0.is_empty();
        self.area.told = Some(told);
    }

    /// Whether desktopd was told last that an app captures.
    pub fn knows_captures(&self) -> bool {
        !self.area.shares.is_empty()
    }

    /// Tells desktopd what each of `shares` sees, if that changed.
    pub fn tell_captures(&mut self, shares: &[Shares]) {
        let Some(object) = &self.area.object else { return };
        if self.area.shares == shares {
            return;
        }
        for Shares { bundle, name, sees, .. } in shares.iter().take(CAPTURING_MOST) {
            // It has no control character, and so no NUL.
            let text = |text: &str, most| {
                let text = CString::new(&*cleaned(text, most)).unwrap_or_default();
                Argument::Str(Some(Box::new(text)))
            };
            let (kind, number, title) = sees.told();
            let args = [
                text(bundle, ID_MOST),
                text(name, ID_MOST),
                Argument::Uint(kind),
                Argument::Uint(number),
                text(title, TITLE_MOST),
            ];
            send(&self.display, object, area::CAPTURE, args);
        }
        send(&self.display, object, area::CAPTURES, []);
        self.area.shares = shares.to_vec();
    }

    /// Whether the person asked desktopd for the list of what the AI
    /// clients do, since this was last asked.
    pub fn take_clients_asked(&mut self) -> bool {
        core::mem::take(&mut self.area.clients)
    }

    /// Whether the session is to be asked for a connection to notifyd, since
    /// desktopd asked for one: it is so once, until the answer.
    pub fn take_notifications_asked(&mut self) -> bool {
        self.area.asks && !core::mem::replace(&mut self.area.underway, true)
    }

    /// Whether the session was asked for a connection to notifyd and has not
    /// answered.
    pub fn awaits_notifications(&self) -> bool {
        self.area.underway
    }

    /// The session's answer: desktopd is given its `connection` to notifyd,
    /// or told that there is none for now, if it waits for one.
    pub fn give_notifications(&mut self, connection: Option<&OwnedFd>) {
        self.area.underway = false;
        let Some(object) = self.area.object.as_ref().filter(|_| self.area.asks) else { return };
        match connection {
            Some(connection) => {
                let connection = Argument::Fd(connection.as_raw_fd());
                send(&self.display, object, area::NOTIFICATIONS, [connection]);
            }
            None => send(&self.display, object, area::NO_NOTIFICATIONS, []),
        }
        self.area.given = connection.is_some();
        self.area.asks = false;
    }
}

/// Makes the object `object` of the notification area.
pub fn get(shell: &mut Shell, object: ObjectId) -> Result<Arc<dyn ObjectData<Shell>>, Fault> {
    let desktopd = &mut shell.desktopd;
    if desktopd.area.object.is_some() || !desktopd.is_its(&object) {
        return Err(Fault(manager::ALREADY, c"the desktop has the notification area already"));
    }
    desktopd.area.object = Some(object);
    desktopd.tell_acting(&shell.consents);
    Ok(Arc::new(OfArea))
}

/// desktopd's object for the notification area.
#[derive(Debug)]
struct OfArea;

impl ObjectData<Shell> for OfArea {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let Message { sender_id: sender, opcode, args } = request;
        if shell.desktopd.area.object.as_ref() != Some(&sender) {
            return None;
        }
        let mut args = args.into_iter();
        match (opcode, args.next()) {
            (area::GET_NOTIFICATIONS, _) => {
                // The connection it had is of no more use to it.
                (shell.desktopd.area.asks, shell.desktopd.area.given) = (true, false);
            }
            (area::SET_MARK, Some(Argument::Str(Some(name)))) => match text_of(&name, NAME_MOST) {
                Ok(name) => name.clone_into(&mut shell.desktopd.area.mark),
                // The error is one of the manager's.
                Err(fault) => {
                    let manager = shell.desktopd.object.clone().unwrap_or(sender);
                    fault.post(handle, manager);
                }
            },
            (area::SHOW_CLIENTS, Some(Argument::Uint(serial))) => {
                let asked = shell.person_has(serial, Use::Request, "list the AI clients");
                shell.desktopd.area.clients |= asked;
            }
            (area::STOP_CAPTURE, Some(Argument::Str(Some(app)))) => {
                let Some(Argument::Uint(serial)) = args.next() else { return None };
                // An ID that no app has stops none.
                if shell.person_has(serial, Use::Request, "stop a capture")
                    && let Ok(app) = text_of(&app, ID_MOST)
                {
                    shell.captures.stop(app);
                }
            }
            // `destroy` is told of in `destroyed`.
            _ => {}
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        if shell.desktopd.area.object == Some(object) {
            shell.desktopd.area.lost();
        }
    }
}
