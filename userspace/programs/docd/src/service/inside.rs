// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What programs ask about the inside of files.

use file_work::ask::Refusal;
use file_work::inside::{Ask, SIDE_MAX};
use file_work::is_plain;

use super::{Does, Service};
use crate::desk::{Conn, Open};

impl Service {
    /// Has it found out what `ask` asks, which answers the request `id`.
    pub(super) fn inside(&mut self, conn: Conn, id: u32, ask: Ask) -> Result<(), Refusal> {
        if let Ask::Picture { file, side, .. } | Ask::Preview { file, side } = &ask
            && (!is_plain(file) || !(1..=SIDE_MAX).contains(side))
        {
            return Err(Refusal::Words);
        }
        self.open(conn, id, Open::Inside)?;
        self.does.push(Does::Inside { conn, id, ask });
        Ok(())
    }
}
