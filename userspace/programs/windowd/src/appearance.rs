// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's look, told to every program (`dukovo_look_v1`,
//! ADR 1024, dukovo-look(7)).
//!
//! windowd already knows the look, because it draws every window's
//! frame in it: the theme resolved for the scheme ([`crate::look`]),
//! and what the person set of motion, transparency, the desktop style,
//! their languages, formats and units ([`crate::settings`]). Every
//! program may bind the global. It is told everything on binding and
//! the events of what changed afterwards, each batch ending in `done`.
//!
//! What a change touches is noted as it happens ([`Appearance::dressed`]
//! and [`Appearance::set`]) and sent once, when the desktop settles
//! ([`Appearance::flush`]), so that a theme change and a setting read
//! together are one batch. The desktop settles after every event, and
//! the look seldom changes: nothing is looked at then unless the look
//! changed or a program bound since.
//!
//! The table of tokens goes to each program in a memory file of its
//! own, which windowd writes once and never changes: a program that
//! writes into its copy changes no other program's.
//!
//! The protocol is spoken from the tables of `window-protocols`, with
//! no code written by a tool.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::sync::Arc;

use smithay::output::{Output, Subpixel};
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use sysapi::memory::MemoryFile;
use window_frame::theme::{Scheme, Size};
use window_protocols::look::{self, LOOK, Renderer, TEXT_MOST, object, reduce};

use crate::clients::Peer;
use crate::look::Dress;
use crate::settings::{LANGUAGE_BUILT, Locale, Settings};
use crate::shell::Shell;

/// The percent of its usual time that what goes away by itself stays for a
/// person who asked for more.
pub const LONGER: u32 = 300;

/// What every program is told of the look, which is what the events
/// say: the same for all but their languages.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Told {
    tokens: Arc<str>,
    scheme: look::Scheme,
    window: (String, u32, u32),
    text_size: u32,
    reduce: u32,
    reading_time: u32,
    logical_cursor: bool,
    renderer: Renderer,
    style: String,
    languages: String,
    formats: String,
    units: (look::Measurement, look::Temperature),
    subpixels: Vec<(Output, look::Subpixel)>,
    /// The keys for the commands of the program's app, as the file says
    /// them; none for a program that is no app's.
    keys: Arc<str>,
}

/// A program's look object, and what it was last told.
#[derive(Debug)]
struct Bound {
    object: ObjectId,
    /// The bundle's ID, if the program is an app: the one whose
    /// language the person may have chosen.
    app: Option<String>,
    told: Option<Told>,
}

/// What windowd keeps for the programs that hear of the look.
#[derive(Debug)]
pub struct Appearance {
    display: DisplayHandle,
    /// The theme's side of it, as the desktop is drawn with it, and
    /// its table of tokens written out, which every program is sent.
    dress: Dress,
    tokens: Arc<str>,
    /// The settings' side: what is reduced, the desktop style, and the
    /// person's languages, formats and units.
    reduce: u32,
    /// How long things are to stay, in percent, and how the cursor moves.
    reading_time: u32,
    logical_cursor: bool,
    style: &'static str,
    locale: Locale,
    /// The subpixel order of each output that shows, from its
    /// description. The person's choice per output, when Settings has
    /// one, replaces it here.
    subpixels: Vec<(Output, look::Subpixel)>,
    objects: Vec<Bound>,
    /// The person's keys for each app's commands, by the bundle's ID, with
    /// none that the desktop has.
    app_keys: BTreeMap<String, Arc<str>>,
    /// The look changed, or a program bound, since programs were last
    /// told.
    stale: bool,
}

/// `text` as an argument of an event, cut to [`TEXT_MOST`] bytes.
fn text(text: &str) -> Argument<ObjectId, RawFd> {
    let mut end = text.len().min(TEXT_MOST);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    // A zero byte ends a string of the protocol's.
    let whole: Vec<u8> = text.as_bytes()[..end].iter().copied().filter(|&byte| byte != 0).collect();
    Argument::Str(Some(Box::new(CString::new(whole).unwrap_or_default())))
}

/// The subpixel order `output`'s description gives. A panel whose
/// stripes are not known, as the firmware's framebuffer, is none.
pub(crate) fn subpixel_of(output: &Output) -> look::Subpixel {
    match output.physical_properties().subpixel {
        Subpixel::HorizontalRgb => look::Subpixel::HorizontalRgb,
        Subpixel::HorizontalBgr => look::Subpixel::HorizontalBgr,
        Subpixel::VerticalRgb => look::Subpixel::VerticalRgb,
        Subpixel::VerticalBgr => look::Subpixel::VerticalBgr,
        _ => look::Subpixel::None,
    }
}

/// `languages` as the event lists them, a space between each: as many
/// whole tags as [`TEXT_MOST`] bytes hold, so that none is cut.
fn listed(languages: &[String]) -> String {
    let mut listed = String::new();
    for language in languages {
        let space = usize::from(!listed.is_empty());
        if listed.len() + space + language.len() > TEXT_MOST {
            break;
        }
        if space == 1 {
            listed.push(' ');
        }
        listed.push_str(language);
    }
    listed
}

/// The percent of the size a theme is designed for that `size` makes
/// its text.
const fn percent_of(size: Size) -> u32 {
    match size {
        Size::Normal => 100,
        Size::Larger => 133,
        Size::Largest => 167,
    }
}

/// `commands` with their keys as the file of an app's keys has them: a line
/// for each, its ID and each key after a tab, as many whole lines as
/// [`look::TOKENS_MOST`] bytes hold.
fn written_keys(commands: &[(&str, Vec<&str>)]) -> String {
    let mut text = String::new();
    for (command, keys) in commands {
        let line: String = [*command].iter().chain(keys).copied().collect::<Vec<_>>().join("\t");
        if text.len() + line.len() + 1 > look::TOKENS_MOST as usize {
            break;
        }
        text.push_str(&line);
        text.push('\n');
    }
    text
}

/// A memory file that holds `tokens` and is not written again.
fn file_of(tokens: &str) -> std::io::Result<OwnedFd> {
    let file = MemoryFile::new().and_then(MemoryFile::into_fd)?;
    let mut file = std::fs::File::from(file);
    file.write_all(tokens.as_bytes())?;
    Ok(file.into())
}

impl Appearance {
    /// What windowd keeps for the programs that hear of the look on
    /// `display`: nobody has bound the global yet, and the look is the
    /// one that is built in.
    pub fn new(display: &DisplayHandle) -> Appearance {
        let settings = Settings::default();
        let dress = Dress::default();
        Appearance {
            display: display.clone(),
            tokens: dress.tokens.write().into(),
            dress,
            reduce: 0,
            reading_time: 100,
            logical_cursor: false,
            style: settings.look.style.word(),
            locale: settings.locale,
            subpixels: Vec::new(),
            objects: Vec::new(),
            app_keys: BTreeMap::new(),
            stale: false,
        }
    }

    /// The desktop is drawn with `dress` from now on.
    pub fn dressed(&mut self, dress: &Dress) {
        self.dress = dress.clone();
        self.tokens = dress.tokens.write().into();
        self.stale = true;
    }

    /// The person's settings are `settings` from now on.
    pub fn set(&mut self, settings: &Settings) {
        let look = &settings.look;
        self.reduce = if look.still { reduce::MOTION } else { 0 };
        self.reduce |= if look.opaque { reduce::TRANSPARENCY } else { 0 };
        self.reading_time = if look.longer { LONGER } else { 100 };
        self.logical_cursor = look.logical_cursor;
        self.style = look.style.word();
        self.locale = settings.locale.clone();
        let table = settings.desktop_keys.table().0;
        let apps = settings.desktop_keys.apps().map(|bundle| {
            let (commands, _) = settings.desktop_keys.app(&table, bundle);
            (bundle.to_owned(), written_keys(&commands).into())
        });
        self.app_keys = apps.collect();
        self.stale = true;
    }

    /// The outputs that show are `outputs` from now on. Windowd's
    /// outputs describe the firmware's framebuffer as `Unknown`, which
    /// is none, so text is gray until a panel's description says more.
    pub fn screens(&mut self, outputs: &[Output]) {
        let now: Vec<_> =
            outputs.iter().map(|output| (output.clone(), subpixel_of(output))).collect();
        if now != self.subpixels {
            self.subpixels = now;
            self.stale = true;
        }
    }

    /// A program bound `wl_output` for `output`, as when a display is
    /// plugged in after it bound the look: each of its look objects at
    /// version 2 that has been told the look hears that output's order
    /// now, since the next telling sends only what changed. One not yet
    /// told hears it with everything else.
    pub fn output_bound(&self, output: &Output, wl_output: &WlOutput) {
        let Some(client) = wl_output.client() else { return };
        let order = self
            .subpixels
            .iter()
            .find(|(shown, _)| shown == output)
            .map_or_else(|| subpixel_of(output), |(_, order)| *order);
        let handle = self.display.backend_handle();
        for bound in self.objects.iter().filter(|bound| bound.told.is_some()) {
            let ours = self
                .display
                .get_client(bound.object.clone())
                .is_ok_and(|of| of.id() == client.id());
            let recent = handle
                .object_info(bound.object.clone())
                .is_ok_and(|info| info.version >= look::SUBPIXEL_SINCE);
            if ours && recent {
                let args = vec![Argument::Object(wl_output.id()), Argument::Uint(order as u32)];
                self.send(&bound.object, object::SUBPIXEL, args);
                self.send(&bound.object, object::DONE, []);
            }
        }
    }

    /// How long what goes away by itself after `usual_ns` as built stays for
    /// this person: what windowd shows, and what they have to answer in time.
    pub fn stays(&self, usual_ns: u64) -> u64 {
        usual_ns.saturating_mul(u64::from(self.reading_time)) / 100
    }

    /// The person's languages, for what is of no one application.
    pub fn languages(&self) -> Vec<String> {
        self.locale.languages_of(None)
    }

    /// What a program of the application `app` is told now.
    fn told(&self, app: Option<&str>) -> Told {
        let dress = &self.dress;
        let scheme = match dress.scheme {
            Scheme::Dark => look::Scheme::Dark,
            Scheme::Light => look::Scheme::Light,
            Scheme::HighContrast => look::Scheme::HighContrast,
        };
        let colour = dress.chosen.colour;
        let rgb =
            u32::from(colour.red) << 16 | u32::from(colour.green) << 8 | u32::from(colour.blue);
        let (least, most) = window_frame::theme::Chosen::INTENSITIES;
        let intensity = u32::from(dress.chosen.intensity.clamp(least, most));
        let glass = dress.chosen.glass && dress.scheme != Scheme::HighContrast;
        let mut languages = self.locale.languages_of(app);
        if languages.is_empty() {
            languages.push(LANGUAGE_BUILT.to_owned());
        }
        let formats = self.locale.formats.clone().unwrap_or_else(|| languages[0].clone());
        Told {
            tokens: self.tokens.clone(),
            scheme,
            window: (dress.color_name.clone(), rgb, intensity),
            text_size: percent_of(dress.size),
            reduce: self.reduce,
            reading_time: self.reading_time,
            logical_cursor: self.logical_cursor,
            renderer: if glass { Renderer::Glass } else { Renderer::Basic },
            style: self.style.to_owned(),
            languages: listed(&languages),
            formats,
            units: (self.locale.measurement, self.locale.temperature),
            subpixels: self.subpixels.clone(),
            // Who the program is, the connection says: it is told of its own
            // app's commands and of no other's.
            keys: app.and_then(|app| self.app_keys.get(app)).cloned().unwrap_or_default(),
        }
    }

    /// Sends the event `opcode` of `object` with `args`.
    fn send(
        &self,
        object: &ObjectId,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>,
    ) {
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        // A program that is gone hears nothing.
        let _ = self.display.backend_handle().send_event(event);
    }

    /// Tells every program of what changed since it was last told, and
    /// each that has not been told anything, everything, each in a
    /// batch that ends in `done`. Returns what could not be sent, a
    /// line for each thing.
    pub fn flush(&mut self) -> Vec<String> {
        if !core::mem::take(&mut self.stale) {
            return Vec::new();
        }
        let mut said = Vec::new();
        let mut objects = core::mem::take(&mut self.objects);
        for bound in &mut objects {
            let now = self.told(bound.app.as_deref());
            if bound.told.as_ref() == Some(&now) {
                continue;
            }
            said.extend(self.tell(&bound.object, bound.told.as_ref(), &now));
            bound.told = Some(now);
        }
        self.objects = objects;
        said
    }

    /// Sends `object` what differs between `before` and `now`, and
    /// `done`. A program that was told nothing is told all.
    fn tell(&self, object: &ObjectId, before: Option<&Told>, now: &Told) -> Option<String> {
        let changed = |value: &dyn Fn(&Told) -> bool| before.is_none_or(|before| !value(before));
        let mut failed = None;
        if changed(&|before| before.tokens == now.tokens) {
            let sent = file_of(&now.tokens).map(|file| {
                let size = u32::try_from(now.tokens.len()).unwrap_or(u32::MAX);
                // The descriptor is the program's once the event is sent.
                self.send(
                    object,
                    object::TOKENS,
                    vec![Argument::Fd(file.as_raw_fd()), Argument::Uint(size)],
                );
            });
            failed = sent
                .err()
                .map(|why| format!("the programs are not told the tokens of the look: {why}"));
        }
        if changed(&|before| before.scheme == now.scheme) {
            self.send(object, object::SCHEME, vec![Argument::Uint(now.scheme as u32)]);
        }
        if changed(&|before| before.window == now.window) {
            let (name, rgb, intensity) = &now.window;
            let args = vec![text(name), Argument::Uint(*rgb), Argument::Uint(*intensity)];
            self.send(object, object::WINDOW_COLOR, args);
        }
        if changed(&|before| before.text_size == now.text_size) {
            self.send(object, object::TEXT_SIZE, vec![Argument::Uint(now.text_size)]);
        }
        if changed(&|before| before.reduce == now.reduce) {
            self.send(object, object::REDUCE, vec![Argument::Uint(now.reduce)]);
        }
        if changed(&|before| before.renderer == now.renderer) {
            self.send(object, object::RENDERER, vec![Argument::Uint(now.renderer as u32)]);
        }
        if changed(&|before| before.style == now.style) {
            self.send(object, object::DESKTOP_STYLE, vec![text(&now.style)]);
        }
        if changed(&|before| before.languages == now.languages) {
            self.send(object, object::LANGUAGES, vec![text(&now.languages)]);
        }
        if changed(&|before| before.formats == now.formats) {
            self.send(object, object::FORMATS, vec![text(&now.formats)]);
        }
        if changed(&|before| before.units == now.units) {
            let (measurement, temperature) = now.units;
            let args = vec![Argument::Uint(measurement as u32), Argument::Uint(temperature as u32)];
            self.send(object, object::UNITS, args);
        }
        let info = self.display.backend_handle().object_info(object.clone());
        if info.is_ok_and(|info| info.version >= look::ACCESS_SINCE) {
            if changed(&|before| before.reading_time == now.reading_time) {
                let args = vec![Argument::Uint(now.reading_time)];
                self.send(object, object::READING_TIME, args);
            }
            if changed(&|before| before.logical_cursor == now.logical_cursor) {
                let args = vec![Argument::Uint(u32::from(now.logical_cursor))];
                self.send(object, object::CURSOR_MOVEMENT, args);
            }
        }
        let version = self.display.backend_handle().object_info(object.clone());
        let knows = version.is_ok_and(|info| info.version >= look::APP_KEYS_SINCE);
        // Nothing to take back is not said.
        if knows && before.map_or(!now.keys.is_empty(), |before| before.keys != now.keys) {
            let sent = file_of(&now.keys).map(|file| {
                let size = u32::try_from(now.keys.len()).unwrap_or(u32::MAX);
                let args = vec![Argument::Fd(file.as_raw_fd()), Argument::Uint(size)];
                self.send(object, object::APP_KEYS, args);
            });
            failed = failed.or(sent.err().map(|why| format!("an app is not told its keys: {why}")));
        }
        self.tell_subpixels(object, before, now);
        self.send(object, object::DONE, []);
        failed
    }

    /// Sends `object` the subpixel order of each output that is not as
    /// `before` had it, for each `wl_output` of the program's that
    /// names it. A program that bound version 1 is sent none.
    fn tell_subpixels(&self, object: &ObjectId, before: Option<&Told>, now: &Told) {
        let handle = self.display.backend_handle();
        let Ok(info) = handle.object_info(object.clone()) else { return };
        if info.version < look::SUBPIXEL_SINCE {
            return;
        }
        let Ok(client) = self.display.get_client(object.clone()) else { return };
        for (output, order) in &now.subpixels {
            let known =
                before.is_some_and(|before| before.subpixels.contains(&(output.clone(), *order)));
            if known {
                continue;
            }
            for named in output.client_outputs(&client) {
                let args = vec![Argument::Object(named.id()), Argument::Uint(*order as u32)];
                self.send(object, object::SUBPIXEL, args);
            }
        }
    }

    /// `object` is bound by a program of the application `app`, if it
    /// is an app: it is told everything when the desktop next settles.
    fn bound(&mut self, object: ObjectId, app: Option<String>) {
        self.objects.push(Bound { object, app, told: None });
        self.stale = true;
    }

    /// `object` is gone: nothing more is sent to it.
    fn unbound(&mut self, object: &ObjectId) {
        self.objects.retain(|bound| bound.object != *object);
    }
}

/// The global, and each program's look object: they keep nothing.
#[derive(Debug)]
struct Global;

/// Offers the look on `display`, to every program. The global stays
/// for as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&LOOK, LOOK.version, Arc::new(Global))
}

impl GlobalHandler<Shell> for Global {
    fn bind(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        _global: GlobalId,
        object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        let data: Option<Arc<dyn ClientData>> = handle.get_client_data(client).ok();
        let app = data.as_ref().and_then(|data| data.downcast_ref::<Peer>()?.app());
        shell.appearance.bound(object, app.map(str::to_owned));
        self
    }
}

impl ObjectData<Shell> for Global {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy` is the one request, and has no arguments: the
        // object is let go of in `destroyed`.
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        shell.appearance.unbound(&object);
    }
}
