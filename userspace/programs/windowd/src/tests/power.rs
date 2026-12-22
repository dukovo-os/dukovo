// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's power, told to every program (`dukovo_power_v1`, ADR
//! 1183): what a program hears on binding, that a change and a sleep reach
//! every program that listens and no other, and the sleep key.

use window_test::{PowerState, PowerTold};

use super::{Program, World};

/// What `program` was told of the power since it was last asked.
fn told(world: &mut World, program: &Program) -> Vec<PowerTold> {
    world.ask(program, |client| client.power_told().unwrap())
}

#[test]
fn a_program_hears_the_state_when_it_binds_and_each_change_and_sleep_after() {
    let mut world = World::one_screen();
    let mains = PowerState::default();
    let battery = PowerState { on_battery: true, saving: false };
    let first = world.program();
    world.ask(&first, |client| client.hear_power().unwrap());
    assert_eq!(told(&mut world, &first), [PowerTold::State(mains)]);

    world.desktop.power(battery);
    // The same again is no news.
    world.desktop.power(battery);
    assert_eq!(told(&mut world, &first), [PowerTold::State(battery)]);

    let second = world.program();
    world.ask(&second, |client| client.hear_power().unwrap());
    assert_eq!(told(&mut world, &second), [PowerTold::State(battery)]);

    world.desktop.sleeps();
    world.desktop.wakes(3600);
    let slept = [PowerTold::Sleep, PowerTold::Wake(3600)];
    assert_eq!(told(&mut world, &first), slept);
    assert_eq!(told(&mut world, &second), slept);

    // One that let go of it hears no more, and the other goes on hearing.
    world.ask(&first, |client| client.leave_power().unwrap());
    world.desktop.power(mains);
    assert_eq!(told(&mut world, &second), [PowerTold::State(mains)]);
}
