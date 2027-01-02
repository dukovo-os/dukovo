// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person drags over a page, drops on it and drags out of it.
//!
//! A page learns of a drag over it only which forms there are, since the
//! person may drag something past a page that is not for it. It gets them
//! when they are dropped there. The page answers in its own time whether it
//! takes them, so the window is told what it said last, and asks again when
//! that changes ([`Target`]).
//!
//! What the person drags out of a page is data that a stranger wrote: text,
//! marked-up text or a picture, and never the name of a file.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::image::{Alpha, Image};
use window_protocols::web::messages::Ask;
use window_protocols::web::{OFFER_MOST, drag as bits};

use super::command::{Inside, WebCommand};
use super::link::Link;
use super::view::Around;
use super::{WebPage, clip, files, input};
use crate::clipboard::{ClipboardData, DataKind};
use crate::controls::Picture;
use crate::drag::{AcceptSource, Begun, DragData, DropData, DropOffer, DropOperation, drop_spec};
use crate::element::{Element, IntoElement};
use crate::image::ImageSource;
use crate::layout::{Length, Point};
use crate::{ModelCx, log};

/// The forms that a page takes.
const FORMS: [DataKind; 4] = [DataKind::Files, DataKind::Image, DataKind::Rich, DataKind::Text];

/// What a page calls a picture that is dropped on it, which has no name.
const PICTURE: &str = "image.png";

/// The longest side of what shows at the pointer, in pixels.
const LONGEST: u32 = 2048;

/// The bytes of a pixel.
const DEEP: usize = 4;

/// What is over a page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Over {
    /// Where, what may be done with it and the modifiers held, as the page
    /// was told last. None while nothing is over it.
    place: Option<(Point, u32, u32)>,
    /// What the page would do with it.
    takes: Option<DropOperation>,
}

impl Over {
    /// The page said that it `does` this with what is over it.
    pub(super) fn answered(&mut self, does: u32) {
        self.takes = DropOperation::ALL.into_iter().find(|operation| bit(*operation) & does != 0);
    }
}

/// `operation` in the protocol's bits.
fn bit(operation: DropOperation) -> u32 {
    match operation {
        DropOperation::Copy => bits::COPY,
        DropOperation::Move => bits::MOVE,
        DropOperation::Link => bits::LINK,
    }
}

/// `element`, which shows the page of `link`, as something that the person
/// drops things on.
pub(super) fn takes_drops(element: Element<Around>, link: &Arc<Link>) -> Element<Around> {
    let kinds: Vec<_> = FORMS.into_iter().chain([DataKind::of_page()]).collect();
    let dropped = |data| WebCommand::Inside(Inside::Dropped(data));
    let target = Target(Arc::clone(link));
    crate::drag::dragging(element, |dragging| {
        dragging.drop = Some(drop_spec::<Around, _>(&kinds, dropped));
        dragging.accepts = Some(Rc::new(target));
        // The page itself shows where a drop goes.
        dragging.unmarked = true;
    })
}

/// A page as the target of a drag.
struct Target(Arc<Link>);

impl AcceptSource for Target {
    fn owner_type(&self) -> &'static str {
        "WebPage"
    }

    fn accepts(&self, _owner: &dyn Any, offer: &DropOffer) -> Option<Option<DropOperation>> {
        let link = &self.0;
        let allowed = offer.allowed.iter().fold(0, |all, operation| all | bit(*operation));
        let place = (offer.point, allowed, input::held(offer.modifiers));
        let before = link.over(|over| over.place.replace(place));
        if before.is_none() {
            offer_empty(link, offer.kinds());
        }
        if before != Some(place) {
            let (Point { x, y }, allowed, modifiers) = place;
            link.ask(Ask::DragOver { x, y, allowed, modifiers });
        }
        Some(link.over(|over| over.takes))
    }

    fn left(&self) {
        left(&self.0);
    }
}

/// What was over the page of `link` went.
fn left(link: &Link) {
    if link.over(std::mem::take).place.is_some() {
        link.ask(Ask::DragLeft);
    }
}

/// Tells the page of `link` which forms of `kinds` there are, with nothing in
/// them.
fn offer_empty(link: &Link, kinds: &[DataKind]) {
    for kind in FORMS.into_iter().filter(|kind| kinds.contains(kind)) {
        let ask = files::put(b"", OFFER_MOST).map(|(file, size)| match kind {
            DataKind::Rich => Ask::Offer { kind: "text/html".to_owned(), file, size },
            DataKind::Text => Ask::Offer { kind: "text/plain".to_owned(), file, size },
            _ => Ask::OfferFile { name: PICTURE.to_owned(), file },
        });
        match ask {
            Ok(ask) => link.ask(ask),
            Err(why) => log::info(format_args!("a page does not hear of a drag: {why}")),
        }
    }
}

/// The person dropped `data` on the page of `link`.
pub(super) fn dropped(data: &DropData, link: &Arc<Link>, cx: &mut ModelCx<WebPage>) {
    link.over(std::mem::take);
    link.hold();
    let forms = [
        ("text/html", data.rich().map(str::as_bytes)),
        ("text/plain", data.text().map(str::as_bytes)),
    ];
    let picture = data.image().filter(|_| data.files().is_none()).map(<[u8]>::to_vec);
    clip::offer_forms(forms, |ask| link.ask_first(ask));
    let given = data.files().unwrap_or_default();
    let to = Arc::clone(link);
    // A disk may be slow.
    let offer = move || {
        for (name, file) in given.iter().filter_map(clip::opened) {
            to.ask_first(Ask::OfferFile { name, file });
        }
        if let Some(picture) = picture {
            match files::put(&picture, OFFER_MOST) {
                Ok((file, _)) => to.ask_first(Ask::OfferFile { name: PICTURE.to_owned(), file }),
                Err(why) => log::info(format_args!("a page does not get a picture: {why}")),
            }
        }
    };
    cx.spawn_blocking(offer, |()| WebCommand::Inside(Inside::DropOffered));
}

/// All of what was dropped on the page of `link` is offered to it.
pub(super) fn drop_offered(link: &Link) {
    link.ask_first(Ask::Drop);
    link.let_go();
}

/// What the page of `link` lets the person drag, as the engine told it: what
/// it `holds`, what may be done with it, and its picture with the pointer at
/// `grab` in it, all in pixels of the page at `scale`.
pub(super) fn begun(
    link: &Arc<Link>,
    holds: Option<ClipboardData>,
    allowed: u32,
    picture: Result<Image, String>,
    (grab, scale): ((i32, i32), f64),
) -> Begun {
    let operations: Vec<_> =
        DropOperation::ALL.into_iter().filter(|operation| bit(*operation) & allowed != 0).collect();
    let to = Arc::clone(link);
    let tell = move |done: Option<DropOperation>| {
        to.ask(Ask::DragEnded { done: done.map_or(0, bit) });
    };
    let picture = picture
        .inspect_err(|why| log::info(format_args!("what a page drags shows no picture: {why}")))
        .ok()
        .map(|image| {
            let [width, height] =
                [image.width(), image.height()].map(|side| f64::from(side) / scale);
            let picture = Picture::<Around>::decorative(ImageSource::held(image)).into_element();
            picture.width(Length::Fixed(width)).height(Length::Fixed(height)).node
        });
    Begun {
        data: Rc::new(RefCell::new(Some(DragData::from_page(holds, &operations, tell)))),
        picture,
        grab: Point::new(f64::from(grab.0) / scale, f64::from(grab.1) / scale),
    }
}

/// The picture of `width` by `height` pixels in `file`, blue first and with
/// the colors multiplied, as the engine draws all that it draws.
pub(super) fn picture_of(file: &std::fs::File, width: u32, height: u32) -> Result<Image, String> {
    if width > LONGEST || height > LONGEST {
        return Err("it is too large".to_owned());
    }
    let mut pixels = vec![0; width as usize * height as usize * DEEP];
    if file.metadata().map_err(|why| why.to_string())?.len() < pixels.len() as u64 {
        return Err("it is cut off".to_owned());
    }
    files::read_at(file, &mut pixels, 0).map_err(|why| why.to_string())?;
    for pixel in pixels.as_chunks_mut::<DEEP>().0 {
        pixel.swap(0, 2);
    }
    let side = |side: u32| u16::try_from(side).map_err(|why| why.to_string());
    Image::new(side(width)?, side(height)?, pixels, Alpha::Premultiplied)
        .map_err(|why| why.to_string())
}
