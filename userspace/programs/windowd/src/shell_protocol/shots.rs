// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd's bar for the pictures of the screen, and the small picture of
//! the one taken last (`dukovo_shell_shots_v1`, ADR 1317).
//!
//! windowd has the marking ([`crate::screen_picture::marking`]) and what the
//! person chose for the picture; desktopd draws the bar and says what was
//! pressed on it. A desktopd that ends or hangs meanwhile takes nothing with
//! it: windowd draws its own bar then (`desktop/picturing.rs`).
//!
//! No request is done without a serial of the person's that is good for a
//! picture ([`Use::Picture`], [`Use::LeavingPicture`]). When a press on the bar does nothing, look at
//! the log: it says that the desktop asked without the person's input.

use std::ffi::CString;
use std::os::fd::{AsRawFd as _, OwnedFd, RawFd};
use std::path::Path;
use std::sync::Arc;

use smithay::output::Output;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use sysapi::memory::MemoryFile;
use window_protocols::shell::held::{ShotChoice, ShotChoices};
use window_protocols::shell::{manager, shots};

use super::serials::Use;
use super::{Desktopd, Fault, send};
use crate::screen_picture::saving::Made;
use crate::shell::Shell;

/// How many presses on the bar wait at the most for the desktop to do them,
/// which it does each time it settles.
const WISHES_MOST: usize = 16;

/// What the person pressed on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// They chose something for the picture.
    Choose(ShotChoice),
    /// The picture is to be taken.
    Take,
    /// None is.
    Leave,
    /// The file of the picture with this number is to be written now.
    Save(u32),
}

/// desktopd's object for the bar.
#[derive(Debug, Default)]
pub struct Shots {
    object: Option<ObjectId>,
    /// The screen that the bar shows on and the choices, as desktopd was
    /// told them.
    told: Option<(Output, ShotChoices)>,
    wishes: Vec<Wish>,
}

impl Shots {
    /// desktopd let the object go, or ended.
    pub(super) fn lost(&mut self) {
        *self = Shots::default();
    }
}

impl Desktopd {
    /// Whether desktopd draws the bar at `now_ns`: it has its object, and does
    /// not hang.
    pub fn draws_shot_bar(&self, now_ns: u64) -> bool {
        self.shots.object.is_some() && self.runs(now_ns)
    }

    /// Tells desktopd that the person marks, with these choices and on this
    /// screen, or that they do not, if that changed.
    pub fn tell_shot_bar(&mut self, bar: Option<(&Output, ShotChoices)>) {
        let same = self.shots.told.as_ref().map(|(screen, choices)| (screen, *choices)) == bar;
        let Some(object) = self.shots.object.as_ref().filter(|_| !same) else { return };
        match bar {
            Some((screen, choices)) => {
                let Some(output) = self.output_of(screen) else { return };
                let ShotChoices { of, delay, pointer, shadow, stays } = choices;
                let numbers = [of as u32, delay, pointer.into(), shadow.into(), stays.into()];
                let args = [Argument::Object(output)].into_iter();
                send(&self.display, object, shots::BAR, args.chain(numbers.map(Argument::Uint)));
            }
            None => {
                self.shots.wishes.retain(|wish| matches!(wish, Wish::Save(_)));
                send(&self.display, object, shots::NO_BAR, []);
            }
        }
        self.shots.told = bar.map(|(screen, choices)| (screen.clone(), choices));
    }

    /// Has desktopd show the picture `made` small on `screen`. Returns whether
    /// it does: not without its object, nor while memory for it is missing.
    pub fn show_shot(&self, screen: &Output, made: &Made) -> bool {
        let Some(object) = &self.shots.object else { return false };
        let Some(output) = self.output_of(screen) else { return false };
        let file = |bytes: &[u8]| MemoryFile::sealed_with([bytes]);
        let (small, png) = match (file(&made.small), file(&made.png)) {
            (Ok(small), Ok(png)) => (small, png),
            (Err(why), _) | (_, Err(why)) => {
                eprintln!("desktop: a picture is not shown: {why}");
                return false;
            }
        };
        let Some(path) = named(&made.path) else { return false };
        let args = [
            Argument::Uint(made.number),
            Argument::Object(output),
            Argument::Uint(made.size.0),
            Argument::Uint(made.size.1),
            Argument::Fd(small.as_raw_fd()),
            Argument::Fd(png.as_raw_fd()),
            path,
        ];
        send(&self.display, object, shots::TAKEN, args);
        true
    }

    /// Tells desktopd that the picture `number` is in the file at `path`, or
    /// could not be saved.
    pub fn tell_shot_saved(&self, number: u32, path: Option<&Path>) {
        let Some(object) = &self.shots.object else { return };
        let Some(path) = named(path.unwrap_or(Path::new(""))) else { return };
        send(&self.display, object, shots::SAVED, [Argument::Uint(number), path]);
    }

    /// Has desktopd show the picture `number` no more.
    pub fn put_shot_away(&self, number: u32) {
        if let Some(object) = &self.shots.object {
            send(&self.display, object, shots::PUT_AWAY, [Argument::Uint(number)]);
        }
    }

    /// What the person pressed on the bar or the small picture since this was
    /// last asked, in its order.
    pub fn take_shot_wishes(&mut self) -> Vec<Wish> {
        core::mem::take(&mut self.shots.wishes)
    }
}

/// `path` as an argument, if it can be one: a string has no zero byte.
fn named(path: &Path) -> Option<Argument<ObjectId, RawFd>> {
    let path = CString::new(path.to_string_lossy().into_owned()).ok()?;
    Some(Argument::Str(Some(Box::new(path))))
}

/// Makes the object `object` of the bar.
pub fn get(shell: &mut Shell, object: ObjectId) -> Result<Arc<dyn ObjectData<Shell>>, Fault> {
    let desktopd = &mut shell.desktopd;
    if desktopd.shots.object.is_some() || !desktopd.is_its(&object) {
        return Err(Fault(manager::ALREADY, c"the desktop has the bar of the pictures already"));
    }
    desktopd.shots.object = Some(object);
    Ok(Arc::new(OfShots))
}

/// desktopd's object for the bar.
#[derive(Debug)]
struct OfShots;

impl ObjectData<Shell> for OfShots {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let Message { sender_id: sender, opcode, args } = request;
        if shell.desktopd.shots.object.as_ref() != Some(&sender) {
            return None;
        }
        let (wish, serial) = match (opcode, &args[..]) {
            (
                shots::CHOOSE,
                &[Argument::Uint(choice), Argument::Uint(value), Argument::Uint(serial)],
            ) => (Wish::Choose(ShotChoice::read(choice, value)?), serial),
            (shots::TAKE, &[Argument::Uint(serial)]) => (Wish::Take, serial),
            (shots::LEAVE, &[Argument::Uint(serial)]) => (Wish::Leave, serial),
            (shots::SAVE, &[Argument::Uint(number), Argument::Uint(serial)]) => {
                (Wish::Save(number), serial)
            }
            // `destroy` is told of in `destroyed`.
            _ => return None,
        };
        let is_for_one = shell.desktopd.shots.told.is_some() || matches!(wish, Wish::Save(_));
        let spent_on = if wish == Wish::Leave { Use::LeavingPicture } else { Use::Picture };
        if is_for_one
            && shell.person_has(serial, spent_on, "work the bar of a picture")
            && shell.desktopd.shots.wishes.len() < WISHES_MOST
        {
            shell.desktopd.shots.wishes.push(wish);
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
        if shell.desktopd.shots.object == Some(object) {
            shell.desktopd.shots.lost();
        }
    }
}
