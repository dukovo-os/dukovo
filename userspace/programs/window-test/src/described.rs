// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program says what its window holds, as a program does for a
//! screen reader (`dukovo_accessibility_v1`), and may be the screen
//! reader itself where the window server lets it (`dukovo_reader_v1`).

use std::io::Write;
use std::os::fd::AsFd;

use wayland_client::Proxy;
use window_protocols::accessibility::{Action, Spot};
use window_protocols::client::{self, Reader};

use crate::{Client, Outcome};

pub use window_protocols::client::Told as ReaderTold;

impl Client {
    /// Makes the window's accessible object, through which the program
    /// says what the window holds.
    ///
    /// # Errors
    ///
    /// When there is no window, the window server does not offer the
    /// protocol, or it is gone.
    pub fn describe(&mut self) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.describes) else {
            return Err("the window server does not ask what windows hold".into());
        };
        let toplevel = self.window()?.toplevel.id();
        let accessible = client::Accessible::of(&backend, &registry.id(), global, &toplevel)?;
        if let Some(window) = &mut self.window {
            window.accessible = Some(accessible);
        }
        self.sent()
    }

    /// The window's accessible object.
    fn accessible(&self) -> Outcome<&client::Accessible> {
        let accessible = self.window()?.accessible.as_ref();
        accessible.ok_or_else(|| "the program does not say what its window holds".into())
    }

    /// Whether updates of the window's tree are wanted, once the
    /// program has all the window server sent.
    ///
    /// # Errors
    ///
    /// When the program does not describe its window, or the window
    /// server is gone.
    pub fn wants_tree(&mut self) -> Outcome<bool> {
        self.sent()?;
        Ok(self.accessible()?.wants_tree())
    }

    /// Whether the window server wants to be told where the window's
    /// focus and text cursor are, once the program has all the window
    /// server sent.
    ///
    /// # Errors
    ///
    /// When the program does not describe its window, or the window
    /// server is gone.
    pub fn wants_spot(&mut self) -> Outcome<bool> {
        self.sent()?;
        Ok(self.accessible()?.wants_spot())
    }

    /// Says that `spot` is at `(x, y, width, height)` of the window.
    ///
    /// # Errors
    ///
    /// When the program does not describe its window, or the window
    /// server is gone.
    pub fn spot(&mut self, spot: Spot, area: (i32, i32, i32, i32)) -> Outcome {
        self.accessible()?.spot(spot, area)?;
        self.sent()
    }

    /// Sends `update`, an update of the window's tree as JSON
    /// (dukovo-accessibility(7)), said to be `size` bytes long, or as
    /// long as it is.
    ///
    /// # Errors
    ///
    /// When the program does not describe its window, no file can be
    /// made for the update, or the window server is gone or refuses
    /// it.
    pub fn update(&mut self, update: &str, size: Option<u32>) -> Outcome {
        let file = sysapi::memory::MemoryFile::new().and_then(sysapi::memory::MemoryFile::into_fd);
        let mut file = std::fs::File::from(file.map_err(|err| format!("a file: {err}"))?);
        file.write_all(update.as_bytes()).map_err(|err| format!("the update: {err}"))?;
        let size = size.unwrap_or(u32::try_from(update.len()).unwrap_or(u32::MAX));
        self.accessible()?.update(file.as_fd(), size)?;
        self.sent()
    }

    /// What the screen reader asked of the window's nodes since this
    /// was last asked, once the program has all the window server
    /// sent.
    ///
    /// # Errors
    ///
    /// When the program does not describe its window, or the window
    /// server is gone.
    pub fn asked_of_nodes(&mut self) -> Outcome<Vec<(u32, Action)>> {
        self.sent()?;
        Ok(self.accessible()?.asked())
    }

    /// Whether updates of the window's tree are wanted, and what the
    /// screen reader asked of the window's nodes since this was last
    /// asked, as far as the program has read what the window server
    /// sent: for a program that listens ([`Client::listen`]) and serves
    /// its window, which waits for nothing here.
    ///
    /// # Errors
    ///
    /// When the program does not describe its window.
    pub fn described_now(&self) -> Outcome<(bool, Vec<(u32, Action)>)> {
        let accessible = self.accessible()?;
        Ok((accessible.wants_tree(), accessible.asked()))
    }

    /// Stops saying what the window holds.
    ///
    /// # Errors
    ///
    /// When the program does not describe its window, or the window
    /// server is gone.
    pub fn describe_no_more(&mut self) -> Outcome {
        let accessible = self.window.as_mut().and_then(|window| window.accessible.take());
        accessible.ok_or("the program does not say what its window holds")?.stop()?;
        self.sent()
    }

    /// Binds the screen reader's object: the program is the reader.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the program the reader's
    /// protocol, as it offers it to no program but the reader it
    /// started, or it is gone.
    pub fn read_desktop(&mut self) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.reads) else {
            return Err("the window server does not offer the screen reader's protocol".into());
        };
        self.reader = Some(Reader::bind(&backend, &registry.id(), global)?);
        self.sent()
    }

    /// Binds the screen reader's object from the global of the number
    /// `global`, which the window server did not offer the program: a
    /// program that guesses. The window server ends such a program.
    ///
    /// # Errors
    ///
    /// When the window server is gone, as it is for the program once
    /// it has read the request.
    pub fn read_desktop_unasked(&mut self, global: u32) -> Outcome {
        let backend = self.connection.backend();
        let registry = self.told.registry.as_ref().ok_or("no registry")?;
        self.reader = Some(Reader::bind(&backend, &registry.id(), (global, 1))?);
        self.sent()
    }

    /// The number of the global the window server offers the screen
    /// reader's protocol by, if it offers the program that.
    pub fn reader_global(&self) -> Option<u32> {
        self.told.reads.map(|(name, _)| name)
    }

    /// Lets go of the reader's object: the program reads the desktop no
    /// more.
    ///
    /// # Errors
    ///
    /// When the program is not the reader, or the window server is
    /// gone.
    pub fn read_no_more(&mut self) -> Outcome {
        self.reader.take().ok_or("the program is not the screen reader")?.done()?;
        self.sent()
    }

    /// The reader's object, to ask the window server through.
    ///
    /// # Errors
    ///
    /// When the program is not the reader.
    pub fn reader(&self) -> Outcome<&Reader> {
        self.reader.as_ref().ok_or_else(|| "the program is not the screen reader".into())
    }

    /// What the window server told the reader since this was last
    /// asked, once the program has all the window server sent.
    ///
    /// # Errors
    ///
    /// When the program is not the reader, or the window server is
    /// gone.
    pub fn reader_told(&mut self) -> Outcome<Vec<ReaderTold>> {
        self.sent()?;
        Ok(self.reader()?.told())
    }
}
