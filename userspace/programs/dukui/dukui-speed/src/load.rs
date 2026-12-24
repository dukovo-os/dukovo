// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every core kept busy by the app itself: one task at the priority
//! `Background` for each CPU it may use, each of which computes without a
//! pause until the program ends. An app that is quick beside it is quick
//! beside any work of its own.

use dukui::prelude::*;

/// The model whose start makes the load.
#[derive(Debug)]
pub struct Load;

/// What its tasks would send, if one ever ended.
#[derive(Commands)]
#[commands(model = Load)]
pub enum LoadCommand {
    /// A task ended.
    #[command(internal)]
    Ended(u64),
}

impl Model for Load {
    type Command = LoadCommand;

    fn start(&self, cx: &mut ModelCx<Load>) {
        let cpus = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        for seed in (1u64..).take(cpus) {
            cx.spawn_compute(move || compute(seed), LoadCommand::Ended)
                .priority(Priority::Background);
        }
    }

    fn run(&mut self, command: LoadCommand, _cx: &mut ModelCx<Load>) {
        match command {
            LoadCommand::Ended(_) => {}
        }
    }
}

/// Numbers from `seed` (xorshift), until one is 0, which none ever is.
fn compute(seed: u64) -> u64 {
    let mut number = seed;
    while number != 0 {
        number ^= number << 13;
        number ^= number >> 7;
        number ^= number << 17;
        number = std::hint::black_box(number);
    }
    number
}
