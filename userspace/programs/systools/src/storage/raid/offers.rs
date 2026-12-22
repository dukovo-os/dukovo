// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `storage raid levels`: which volumes the disks in some bays can make, as
//! [`crate::raid::levels::offers_for`] works them out, the same answer
//! `create` is held to. It changes nothing and needs no rights.

use serde::Serialize;

use super::change::named_disks;
use super::{Raid, lined};
use crate::raid::change::size_given;
use crate::raid::levels::{self, Offer};
use crate::util::{self, Fail, usage};

/// What `levels --json` gives.
#[derive(Serialize)]
struct Offers {
    levels: Vec<Offer>,
}

/// A row for each shape a level can have, and one with the reason for a
/// level that has none.
fn table(offers: &[Offer]) -> String {
    let mut rows =
        vec![["LEVEL", "SPANS", "SIZE", "MAY FAIL", "WHY NOT"].map(str::to_string).to_vec()];
    for offer in offers {
        for shape in &offer.shapes {
            rows.push(vec![
                offer.level.name(),
                shape.spans.to_string(),
                util::human(shape.usable, false),
                shape.survives.to_string(),
                String::new(),
            ]);
        }
        if let Some(why) = &offer.why_not {
            let none = || "-".to_string();
            rows.push(vec![offer.level.name(), none(), none(), none(), why.clone()]);
        }
    }
    lined(&rows, &[false, true, true, true, false])
}

impl Raid<'_> {
    pub(super) fn levels(&mut self) -> Result<(), Fail> {
        let controller = self.controller(None)?;
        let bays = self.options.take("bays");
        let bays = bays.ok_or_else(|| usage("levels needs --bays".into()))?;
        let stripe = self.options.take("stripe");
        let stripe = stripe.map(|text| size_given("stripe", &text).map_err(usage)).transpose()?;
        self.options.finish()?;
        let disks = named_disks(&controller, &bays)?;
        let levels = levels::offers_for(
            &controller.controller,
            &disks,
            stripe.unwrap_or(levels::STRIPE_DEFAULT),
        );
        if self.json {
            return self.print(&Offers { levels });
        }
        write!(self.out, "{}", table(&levels))?;
        Ok(())
    }
}
