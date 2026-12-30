// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags on the platform with no screen, carried as windowd carries them
//! (ADRs 0844 and 1227): the app starts one from a window
//! ([`crate::Platform::start_drag`]), or a test starts one of another
//! program's ([`Headless::drag_in`]). The test moves it over the app's
//! windows ([`Headless::drag_to`]) and off them ([`Headless::drag_off`]),
//! and lets it go ([`Headless::let_go_drag`]), which drops it where the
//! app said that a drop does something ([`crate::Platform::set_drop`]), or
//! drops the app's on another program ([`Headless::let_go_elsewhere`]).
//! Escape, or the window it started from closing, cancels it
//! ([`Headless::cancel_drag`]).

use std::io::{self, PipeReader};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{Headless, refused};
use crate::clipboard::{Offer, pipe_with};
use crate::{
    DragEnd, DragEvent, DragOut, DropEffect, Dropped, Event, Incoming, Modifiers, PicturePlace,
    PlatformError, WindowId,
};

/// The drag that is under way.
#[derive(Debug)]
pub(super) struct Drag {
    whose: Whose,
    /// The window it is over and where on it, if it is over one.
    over: Option<(WindowId, f64, f64)>,
    /// What the app last said a drop there does.
    effect: Option<DropEffect>,
    held: Modifiers,
    picture: PicturePlace,
}

/// Who drags.
#[derive(Debug)]
enum Whose {
    /// The app, from this window.
    Own(WindowId, DragOut),
    /// Another program.
    Theirs(Arc<Brought>),
}

impl Drag {
    fn new(whose: Whose) -> Drag {
        let (held, picture) = (Modifiers::default(), PicturePlace::default());
        Drag { whose, over: None, effect: None, held, picture }
    }

    /// What a window learns of it as it comes there.
    fn incoming(&self) -> Option<Incoming> {
        let Whose::Theirs(brought) = &self.whose else { return None };
        Some(Incoming {
            kinds: brought.offer.kinds(),
            effects: brought.effects.clone(),
            asks: brought.asks,
            held: self.held,
            picture: self.picture,
            data: Arc::clone(brought) as Arc<dyn Dropped>,
        })
    }
}

/// What another program drags over the app's windows, for a test to look at.
#[derive(Debug)]
pub struct Brought {
    offer: Offer,
    effects: Vec<DropEffect>,
    asks: bool,
    done: Mutex<Done>,
}

/// How far the app is with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Done {
    dropped: bool,
    finished: Option<Option<DropEffect>>,
}

impl Brought {
    fn done(&self) -> MutexGuard<'_, Done> {
        // Each change is one assignment.
        self.done.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the app said that it did with it, once it said so.
    pub fn finished(&self) -> Option<Option<DropEffect>> {
        self.done().finished
    }
}

impl Dropped for Brought {
    fn receive(&self, mime: &str) -> Result<PipeReader, PlatformError> {
        let done = *self.done();
        let bytes = self.offer.bytes(mime).filter(|_| done.dropped && done.finished.is_none());
        let bytes = bytes.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        Ok(pipe_with(bytes)?)
    }

    fn finish(&self, effect: Option<DropEffect>) {
        self.done().finished.get_or_insert(effect);
    }
}

impl Headless {
    /// The window the app last brought forward, if it is open.
    pub fn active(&self) -> Option<WindowId> {
        self.active.filter(|window| self.windows.contains_key(window))
    }

    /// The window the app's drag started from, while one runs. One that
    /// windowd would refuse, as the press ended already, runs here.
    pub fn dragging(&self) -> Option<WindowId> {
        match &self.drag.as_ref()?.whose {
            Whose::Own(from, _) => Some(*from),
            Whose::Theirs(_) => None,
        }
    }

    /// What the app's drag brings to other programs, while one runs.
    pub fn dragged(&self) -> Option<&DragOut> {
        match &self.drag.as_ref()?.whose {
            Whose::Own(_, out) => Some(out),
            Whose::Theirs(_) => None,
        }
    }

    /// What the app last said a drop of the drag does where it is.
    pub fn drop_effect(&self) -> Option<DropEffect> {
        self.drag.as_ref()?.effect
    }

    /// Another program starts a drag of `offer`, which lets a drop do
    /// `effects`, or has the app ask the person which if it `asks`. A drag
    /// that runs is canceled for it. Returns what tells how it went.
    pub fn drag_in(&mut self, offer: Offer, effects: &[DropEffect], asks: bool) -> Arc<Brought> {
        self.cancel_drag();
        let (effects, done) = (effects.to_vec(), Mutex::default());
        let brought = Arc::new(Brought { offer, effects, asks, done });
        self.drag = Some(Drag::new(Whose::Theirs(Arc::clone(&brought))));
        brought
    }

    /// The person holds the modifiers `held` while something is dragged.
    pub fn drag_held(&mut self, held: Modifiers) {
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.held != held) else { return };
        drag.held = held;
        if let Some((window, ..)) = drag.over {
            self.events.push_back(Event::Drag { window, event: DragEvent::Held(held) });
        }
    }

    /// The drag's picture lies at `picture` from the pointer.
    pub fn drag_picture(&mut self, picture: PicturePlace) {
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.picture != picture) else { return };
        drag.picture = picture;
        if let Some((window, ..)) = drag.over {
            self.events.push_back(Event::Drag { window, event: DragEvent::Picture(picture) });
        }
    }

    /// The pointer carries the drag to (`x`, `y`) on the app's window
    /// `window`, which the app is told if a drag runs and that window is
    /// open: the drag comes onto it, after it left another, or moves.
    pub fn drag_to(&mut self, window: WindowId, (x, y): (f64, f64)) {
        if !self.windows.contains_key(&window) {
            return;
        }
        if self.drag.as_ref().is_some_and(|drag| drag.over.is_none_or(|(had, ..)| had != window)) {
            self.drag_off();
            let from = self.drag.as_ref().and_then(Drag::incoming);
            self.push(Event::Drag { window, event: DragEvent::Enter { x, y, from } });
        } else if self.drag.is_some() {
            self.push(Event::Drag { window, event: DragEvent::Motion { x, y } });
        }
        if let Some(drag) = &mut self.drag {
            drag.over = Some((window, x, y));
        }
    }

    /// The pointer carries the drag off the window it is over, to none of
    /// the app's.
    pub fn drag_off(&mut self) {
        let Some(drag) = &mut self.drag else { return };
        drag.effect = None;
        if let Some((window, ..)) = drag.over.take() {
            self.events.push_back(Event::Drag { window, event: DragEvent::Leave });
        }
    }

    /// The person lets go of the drag over the app's windows: it is dropped
    /// where it is, if the app said that a drop there does something, and
    /// canceled otherwise.
    pub fn let_go_drag(&mut self) {
        let off = self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.over.is_none() && matches!(drag.whose, Whose::Own(..)));
        if off {
            self.drag = None;
            self.events.push_back(Event::DragEnded(DragEnd::LetGo));
            return;
        }
        let dropped = self.drag.as_mut().and_then(|drag| {
            drag.effect?;
            drag.over.take()
        });
        let Some((window, x, y)) = dropped else { return self.cancel_drag() };
        let drag = self.drag.take();
        self.events.push_back(Event::Drag { window, event: DragEvent::Drop { x, y } });
        match drag.map(|drag| drag.whose) {
            Some(Whose::Theirs(brought)) => brought.done().dropped = true,
            _ => self.events.push_back(Event::DragEnded(DragEnd::Here)),
        }
    }

    /// The person lets go of the app's drag over another program's window,
    /// which does `effect` with what it reads. Returns what it can read, or
    /// none if no drag of the app's runs that other programs are told of.
    pub fn let_go_elsewhere(&mut self, effect: DropEffect) -> Option<Offer> {
        self.drag_off();
        if self.dragged()?.offer.contents.is_empty() {
            self.cancel_drag();
            return None;
        }
        let Whose::Own(_, out) = self.drag.take()?.whose else { return None };
        self.events.push_back(Event::DragEnded(DragEnd::Elsewhere(effect)));
        Some(out.offer)
    }

    /// The window server ends the drag, if one runs, with nothing dropped.
    pub fn cancel_drag(&mut self) {
        self.drag_off();
        if let Some(Drag { whose: Whose::Own(..), .. }) = self.drag.take() {
            self.events.push_back(Event::DragEnded(DragEnd::Nowhere));
        }
    }

    /// The app starts a drag of `out` from `window`.
    pub(super) fn start_dragging(
        &mut self,
        window: WindowId,
        out: DragOut,
    ) -> Result<(), PlatformError> {
        if !self.windows.contains_key(&window) {
            return Err(PlatformError::NoWindow(window));
        }
        if self.drag.is_some() {
            return Err(refused("a drag runs already"));
        }
        self.drag = Some(Drag::new(Whose::Own(window, out)));
        Ok(())
    }

    /// The app says what a drop of the drag does where it is.
    pub(super) fn take_effect(&mut self, effect: Option<DropEffect>) {
        if let Some(drag) = self.drag.as_mut().filter(|drag| drag.over.is_some()) {
            drag.effect = effect;
        }
    }

    /// The app ends its drag, of which it is told nothing more.
    pub(super) fn end_dragging(&mut self) {
        if self.dragging().is_some() {
            self.drag = None;
        }
        self.events.retain(|event| !matches!(event, Event::DragEnded(_)));
    }

    /// The window `window` closed: a drag from it is canceled, and one
    /// over it is over no window.
    pub(super) fn drag_window_closed(&mut self, window: WindowId) {
        let Some(drag) = &mut self.drag else { return };
        if drag.over.is_some_and(|(over, ..)| over == window) {
            (drag.over, drag.effect) = (None, None);
        }
        if matches!(drag.whose, Whose::Own(from, _) if from == window) {
            self.cancel_drag();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{PipeReader, Read};

    use super::super::Headless;
    use crate::{
        Content, DragEnd, DragEvent, DragOut, DropEffect, Event, Modifiers, Offer, PicturePlace,
        Platform, Size, WindowId, WindowOptions,
    };

    fn two_windows() -> (Headless, WindowId, WindowId) {
        let mut platform = Headless::default();
        let options = WindowOptions {
            title: "Notes".into(),
            app_id: "org.example.notes".into(),
            size: Size { width: 320, height: 200 },
            ..WindowOptions::default()
        };
        let first = platform.open(&options).unwrap();
        let second = platform.open(&options).unwrap();
        platform.events();
        (platform, first, second)
    }

    fn told(window: WindowId, event: DragEvent) -> Event {
        Event::Drag { window, event }
    }

    #[test]
    fn a_drag_is_told_over_each_window_and_dropped_where_the_app_takes_it() {
        let (mut platform, first, second) = two_windows();
        platform.drag_to(first, (1.0, 1.0));
        assert!(platform.events().is_empty(), "no drag runs");
        platform.start_drag(first, DragOut::default()).unwrap();
        assert_eq!(platform.dragging(), Some(first));
        platform.drag_to(first, (1.0, 1.0));
        platform.drag_to(second, (4.0, 5.0));
        platform.set_drop(Some(DropEffect::Copy));
        platform.let_go_drag();
        assert_eq!(platform.dragging(), None);
        assert_eq!(
            platform.events(),
            [
                told(first, DragEvent::Enter { x: 1.0, y: 1.0, from: None }),
                told(first, DragEvent::Leave),
                told(second, DragEvent::Enter { x: 4.0, y: 5.0, from: None }),
                told(second, DragEvent::Drop { x: 4.0, y: 5.0 }),
                Event::DragEnded(DragEnd::Here),
            ]
        );
    }

    #[test]
    fn a_drag_let_go_where_a_drop_does_nothing_leaves_and_is_canceled() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(first, DragOut::default()).unwrap();
        platform.drag_to(second, (4.0, 5.0));
        platform.set_drop(Some(DropEffect::Move));
        platform.set_drop(None);
        platform.events();
        platform.let_go_drag();
        let ended = [told(second, DragEvent::Leave), Event::DragEnded(DragEnd::Nowhere)];
        assert_eq!(platform.events(), ended);
        platform.cancel_drag();
        assert!(platform.events().is_empty(), "the drag ended already");
    }

    #[test]
    fn a_drag_let_go_off_the_windows_is_said_to_be_let_go() {
        let (mut platform, first, _) = two_windows();
        platform.start_drag(first, DragOut::default()).unwrap();
        platform.drag_to(first, (4.0, 5.0));
        platform.drag_off();
        platform.events();
        platform.let_go_drag();
        assert_eq!(platform.events(), [Event::DragEnded(DragEnd::LetGo)]);
    }

    #[test]
    fn a_window_the_drag_comes_to_takes_nothing_until_the_app_says() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(first, DragOut::default()).unwrap();
        platform.set_drop(Some(DropEffect::Copy));
        assert_eq!(platform.drop_effect(), None, "the drag is over no window");
        platform.drag_to(first, (1.0, 1.0));
        platform.set_drop(Some(DropEffect::Copy));
        platform.drag_to(first, (2.0, 1.0));
        assert_eq!(platform.drop_effect(), Some(DropEffect::Copy));
        platform.drag_to(second, (1.0, 1.0));
        assert_eq!(platform.drop_effect(), None);
    }

    #[test]
    fn a_drag_the_app_ends_is_told_nothing_more() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(first, DragOut::default()).unwrap();
        platform.cancel_drag();
        platform.end_drag();
        platform.drag_to(second, (1.0, 1.0));
        assert_eq!(platform.dragging(), None);
        assert!(platform.events().is_empty());
    }

    #[test]
    fn a_drag_ends_with_nothing_dropped_when_its_window_closes() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(first, DragOut::default()).unwrap();
        platform.drag_to(second, (1.0, 1.0));
        platform.events();
        platform.close(second);
        assert_eq!(platform.dragging(), Some(first));
        platform.close(first);
        assert_eq!(platform.events(), [Event::DragEnded(DragEnd::Nowhere)]);
    }

    #[test]
    fn a_drag_from_a_closed_window_or_beside_another_is_refused() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(second, DragOut::default()).unwrap();
        assert!(platform.start_drag(second, DragOut::default()).is_err());
        platform.end_drag();
        platform.close(first);
        assert!(platform.start_drag(first, DragOut::default()).is_err());
        assert_eq!(platform.dragging(), None);
    }

    fn words() -> Offer {
        let content = Content { mime: "text/plain".into(), bytes: b"words".to_vec().into() };
        Offer { contents: vec![content], sensitive: false }
    }

    fn read(mut pipe: PipeReader) -> Vec<u8> {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn another_program_s_drag_says_its_kinds_and_is_read_once_it_is_dropped() {
        let (mut platform, first, _) = two_windows();
        let control = Modifiers { control: true, ..Modifiers::default() };
        let brought = platform.drag_in(words(), &[DropEffect::Copy], true);
        platform.drag_held(control);
        platform.drag_to(first, (1.0, 1.0));
        let told = platform.events();
        let [Event::Drag { event: DragEvent::Enter { from: Some(from), .. }, .. }] = &told[..]
        else {
            panic!("{told:?}");
        };
        assert_eq!((&from.kinds[..], from.asks), (&["text/plain".to_owned()][..], true));
        assert_eq!((&from.effects[..], from.held), (&[DropEffect::Copy][..], control));
        assert!(from.data.receive("text/plain").is_err(), "it was not dropped");
        platform.set_drop(Some(DropEffect::Copy));
        platform.let_go_drag();
        assert_eq!(platform.events().len(), 1, "the app hears of the drop alone");
        assert_eq!(read(from.data.receive("text/plain").unwrap()), b"words");
        assert!(from.data.receive("image/png").is_err());
        assert_eq!(brought.finished(), None);
        from.data.finish(Some(DropEffect::Copy));
        assert_eq!(brought.finished(), Some(Some(DropEffect::Copy)));
        assert!(from.data.receive("text/plain").is_err(), "the app is done with it");
    }

    #[test]
    fn what_changes_of_a_drag_is_told_to_the_window_it_is_over() {
        let (mut platform, first, _) = two_windows();
        let shift = Modifiers { shift: true, ..Modifiers::default() };
        let place = PicturePlace { x: -4.0, y: -4.0, width: 60.0, height: 20.0 };
        platform.drag_in(words(), &[DropEffect::Copy], false);
        platform.drag_to(first, (1.0, 1.0));
        platform.events();
        platform.drag_held(shift);
        platform.drag_held(shift);
        platform.drag_picture(place);
        let changes = [DragEvent::Held(shift), DragEvent::Picture(place)];
        assert_eq!(platform.events(), changes.map(|event| told(first, event)));
        platform.cancel_drag();
        assert_eq!(platform.events(), [told(first, DragEvent::Leave)]);
    }

    #[test]
    fn the_app_s_drag_is_dropped_on_another_program_if_it_offers_something() {
        let (mut platform, first, _) = two_windows();
        platform.start_drag(first, DragOut { offer: words(), ..DragOut::default() }).unwrap();
        assert_eq!(platform.let_go_elsewhere(DropEffect::Move), Some(words()));
        assert_eq!(platform.events(), [Event::DragEnded(DragEnd::Elsewhere(DropEffect::Move))]);
        platform.start_drag(first, DragOut::default()).unwrap();
        assert_eq!(platform.let_go_elsewhere(DropEffect::Move), None);
        assert_eq!(platform.events(), [Event::DragEnded(DragEnd::Nowhere)]);
    }
}
