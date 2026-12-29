// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture of what the window shows, which a command takes
//! ([`Cx::picture_of`]).
//!
//! The window records what the element draws once the view the command
//! changed is laid out, which costs the UI thread as much as painting the
//! element does. The pixels are drawn on the CPU pool, in a task of the
//! command's, so that a picture as large as the screen holds nothing up.

use std::fmt;
use std::hash::Hash;

use dukui_render::image::{Alpha, Image};
use dukui_render::scene::Scene;
use dukui_render::tiles::{Pixels, Renderer};
use tokio::sync::oneshot;

use super::{Cx, UiCall};
use crate::component::Component;
use crate::key::ElementKey;
use crate::pool;
use crate::render::FrameWorkers;
use crate::task::{Priority, Spawning, TaskRecord};

/// What an element draws, recorded, and its size in device pixels.
#[derive(Debug)]
pub(crate) struct Recorded {
    pub(crate) scene: Scene,
    pub(crate) size: (u16, u16),
}

/// Where what the window recorded goes; dropped, there is no picture.
pub(crate) type Take = oneshot::Sender<Recorded>;

impl<T: Component> Cx<T> {
    /// Takes a picture of the element named `name` with `.id`, in the rebuilt
    /// view, and sends the command `make` builds from it: an
    /// `Option<`[`Image`]`>`, or anything that converts into. It is none when
    /// the view has no such element.
    ///
    /// The picture has the element's size on the screen in the screen's own
    /// pixels, in the person's theme, and is transparent where the element
    /// draws nothing. A game's view shows the last frame its loop drew.
    /// What lies over the element, a dialog or the pointer, is not in it, and
    /// neither is the focus ring.
    ///
    /// To save it, ask for a place with [`Cx::save_file`] and write
    /// `image.encode(ImageKind::Png)` there in a task.
    ///
    /// ```
    /// use dukui::prelude::*;
    ///
    /// #[derive(Commands)]
    /// enum Board {
    ///     #[command(internal)]
    ///     SavePicture,
    ///     #[command(internal)]
    ///     Pictured(Carried<Option<Image>>),
    /// }
    ///
    /// # struct Mosaic { picture: Option<Image> }
    /// # impl Component for Mosaic {
    /// #     type Command = Board;
    /// #     fn view(&self) -> Element<Board> { text(Text::verbatim("Board")).id("board") }
    /// fn run(&mut self, command: Board, cx: &mut Cx<Self>) {
    ///     match command {
    ///         Board::SavePicture => {
    ///             cx.picture_of("board", Board::Pictured);
    ///         }
    ///         Board::Pictured(picture) => self.picture = picture.into_inner(),
    ///     }
    /// }
    /// # }
    /// ```
    pub fn picture_of<N, V>(
        &mut self,
        name: N,
        make: impl FnOnce(V) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command>
    where
        N: Hash + Eq + fmt::Debug + 'static,
        Option<Image>: Into<V>,
    {
        let (take, taken) = oneshot::channel();
        self.core.ui.push(UiCall::Picture(ElementKey::new(name), take));
        let picture = async move { drawn(taken.await.ok()?).await };
        self.core.spawn(TaskRecord::future(move |_| picture, make, false))
    }
}

/// `recorded` drawn on the CPU pool.
async fn drawn(recorded: Recorded) -> Option<Image> {
    let (done, image) = oneshot::channel();
    let job = move || {
        // Nobody waits for the picture of a task that was canceled.
        let _ = done.send(draw(&recorded));
    };
    pool::pools().cpu.push(Priority::UserInitiated, (), false, Box::new(job));
    image.await.ok().flatten()
}

fn draw(recorded: &Recorded) -> Option<Image> {
    let (width, height) = recorded.size;
    let stride = usize::from(width) * 4;
    let mut data = vec![0; stride * usize::from(height)];
    let mut pixels = Pixels::new(&mut data, width, height, stride)?;
    renderer().draw(&recorded.scene, &mut pixels, None, &FrameWorkers);
    Image::new(width, height, data, Alpha::Premultiplied).ok()
}

fn renderer() -> Renderer {
    // A test holds a picture its app saved to a golden image, which is the
    // same on every processor.
    #[cfg(feature = "testing")]
    return dukui_render::golden::scalar_renderer();
    #[cfg(not(feature = "testing"))]
    Renderer::new()
}

#[cfg(test)]
mod tests;
