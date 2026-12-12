// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keeper: the one thread that makes the pools' threads.
//!
//! A thread starts in its maker's scheduling class, and no thread may
//! raise its class again (ADR 0074). So no pool thread makes another: the
//! keeper, which stays in the class the program started in, makes them
//! all, and each lowers itself once to its own class. The keeper also
//! reads the CPUs the app may use every 100 ms while the CPU pool runs a
//! job, since nothing tells a program when its CPU set changes (ADR 1028).

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use super::cpu::CpuRules;
use super::engine::Engine;
use crate::log;

/// How often the keeper reads the CPU set while the CPU pool is busy.
const CPU_SET_PERIOD: Duration = Duration::from_millis(100);

type Body = Box<dyn FnOnce() + Send>;

enum Order {
    /// Make a thread named `name` that runs `body`; `failed` runs if it
    /// cannot be made.
    Thread { name: String, body: Body, failed: Body },
    /// The CPU pool started a job after running none.
    Watch,
    /// Run `call` on the keeper, as building the async runtime does, so
    /// the threads it makes start in the program's class.
    Call(Body),
}

/// How a pool reaches the keeper.
#[derive(Clone)]
pub(crate) struct Keeper {
    orders: mpsc::Sender<Order>,
}

impl Keeper {
    /// A channel to a keeper not yet started, and its other end.
    pub(super) fn channel() -> (Keeper, Orders) {
        let (orders, received) = mpsc::channel();
        (Keeper { orders }, Orders(received))
    }

    pub(super) fn make(&self, name: String, body: Body, failed: Body) {
        // The keeper runs as long as the process: a send cannot fail.
        let _ = self.orders.send(Order::Thread { name, body, failed });
    }

    pub(super) fn watch(&self) {
        // As in `make`: the keeper outlives every sender.
        let _ = self.orders.send(Order::Watch);
    }

    pub(super) fn call(&self, call: Body) {
        // As in `make`: the keeper outlives every sender.
        let _ = self.orders.send(Order::Call(call));
    }
}

/// The keeper's end of its channel.
pub(super) struct Orders(Receiver<Order>);

/// Starts the keeper from the calling thread, which should be the UI
/// thread, in the class the program started in.
pub(super) fn start(orders: Orders, cpu: Arc<Engine<CpuRules>>) {
    let started =
        thread::Builder::new().name("dukui keeper".to_owned()).spawn(move || keep(&orders.0, &cpu));
    if let Err(error) = started {
        panic!("DukUI could not start its pools' keeper: {error}");
    }
}

fn keep(orders: &Receiver<Order>, cpu: &Arc<Engine<CpuRules>>) {
    if let Ok(nice) = sysapi::process::priority(sysapi::process::Who::Process(0))
        && nice > 0
    {
        log::debug(format_args!(
            "DukUI's pools started from a thread at nice {nice}: every pool thread is that low \
             or lower"
        ));
    }
    let mut watching = false;
    let mut last_read = Instant::now();
    loop {
        let order = if watching {
            match orders.recv_timeout(CPU_SET_PERIOD.saturating_sub(last_read.elapsed())) {
                Ok(order) => Some(order),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match orders.recv() {
                Ok(order) => Some(order),
                Err(_) => return,
            }
        };
        match order {
            Some(Order::Thread { name, body, failed }) => {
                if let Err(error) = thread::Builder::new().name(name).spawn(body) {
                    log::info(format_args!("DukUI could not make a pool thread: {error}"));
                    failed();
                }
            }
            Some(Order::Watch) => watching = true,
            Some(Order::Call(call)) => call(),
            None => {}
        }
        if watching && last_read.elapsed() >= CPU_SET_PERIOD {
            last_read = Instant::now();
            let cpus = super::cpu_count();
            cpu.update(|rules| rules.set_allowed(cpus));
            watching = cpu.running() > 0;
        }
    }
}
