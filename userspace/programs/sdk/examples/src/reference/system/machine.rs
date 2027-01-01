// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the machine and the person's settings say, by a camera's window.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, TestNetwork};
use dukui::{PowerSource, Thermal};

#[derive(Default)]
struct Camera {
    inspector: Option<WindowId>,
    day: Option<Date>,
}

#[derive(Commands)]
enum CameraCommand {
    /// Hears that the system changed.
    #[command(internal)]
    System(SystemEvent),
}

impl Component for Camera {
    type Command = CameraCommand;

    fn view(&self) -> Element<CameraCommand> {
        col![
            text(t!("camera-mode", mode = video_mode())),
            upload_line(),
            camera_line(),
            text(locale_line()),
        ]
        .padding(Space::Margin)
    }

    // ANCHOR: SystemEvent
    fn subscriptions(&self) -> Subscriptions<CameraCommand> {
        subscriptions![system::events(CameraCommand::System)]
    }

    fn run(&mut self, command: CameraCommand, cx: &mut Cx<Self>) {
        match command {
            CameraCommand::System(SystemEvent::DayChanged(day)) => self.day = Some(day),
            CameraCommand::System(SystemEvent::Sleep) => cx.cancel("recording"),
            CameraCommand::System(_) => {}
        }
    }
    // ANCHOR_END: SystemEvent
}

// ANCHOR: power
// ANCHOR: PowerSource
// ANCHOR: Thermal
/// Records in a lighter format on a battery or a hot machine.
fn video_mode() -> Text {
    let power = system::power();
    if power.source() == PowerSource::Battery || power.thermal() >= Thermal::Serious {
        t!("camera-light")
    } else {
        t!("camera-full")
    }
}
// ANCHOR_END: Thermal
// ANCHOR_END: PowerSource
// ANCHOR_END: power

// ANCHOR: network
// ANCHOR: Connectivity
fn upload_line<C>() -> Element<C> {
    let network = system::network();
    let line = match network.connectivity() {
        Connectivity::Online if !network.metered() => t!("camera-upload"),
        _ => t!("camera-upload-later"),
    };
    text(line).into_element()
}
// ANCHOR_END: Connectivity
// ANCHOR_END: network

// ANCHOR: supports
// ANCHOR: Feature
fn camera_line<C>() -> Option<Element<C>> {
    (!system::supports(Feature::Camera)).then(|| text(t!("camera-missing")).into_element())
}
// ANCHOR_END: Feature
// ANCHOR_END: supports

// ANCHOR: locale
fn locale_line() -> Text {
    t!("camera-language", tag = system::locale().to_string())
}
// ANCHOR_END: locale

// ANCHOR: fonts
// ANCHOR: SystemFont
/// The names for an app's own menu of fonts: those with Latin letters.
fn font_menu() -> Vec<FontFamily> {
    let fonts = system::fonts();
    let latin = fonts.families().iter().filter(|font| font.scripts().contains(b"Latn"));
    latin.map(|font| font.family().clone()).collect()
}
// ANCHOR_END: SystemFont
// ANCHOR_END: fonts

// ANCHOR: size_class
// ANCHOR: SizeClass
/// Whether the controls go beside the picture or under it.
fn beside() -> bool {
    system::size_class() != SizeClass::Compact
}
// ANCHOR_END: SizeClass
// ANCHOR_END: size_class

// ANCHOR: insets
/// Whether to show a hint at the window's foot: not while the keyboard on the
/// screen covers it.
fn shows_hint() -> bool {
    system::insets().bottom() == 0.0
}
// ANCHOR_END: insets

// ANCHOR: idiom
// ANCHOR: Idiom
/// Bigger controls for a person on the couch.
fn big_controls() -> bool {
    system::idiom() == Idiom::Couch
}
// ANCHOR_END: Idiom
// ANCHOR_END: idiom

// ANCHOR: accessibility
fn fade_time() -> Duration {
    let reduced = system::accessibility().reduce_motion();
    if reduced { Duration::ZERO } else { Duration::from_millis(200) }
}
// ANCHOR_END: accessibility

// ANCHOR: window_is_open
fn inspector_open(camera: &Camera) -> bool {
    camera.inspector.is_some_and(system::window_is_open)
}
// ANCHOR_END: window_is_open

fn camera_app() -> App {
    App::new("org.example.camera").window(|| Window::new(Camera::default()).size(360.0, 160.0))
}

#[dukui::preview]
fn supports_picture() -> App {
    camera_app()
}

#[test]
fn a_metered_network_waits_with_the_upload() {
    let mut app = TestApp::new(camera_app());
    app.set_supports(Feature::Camera, false);
    app.expect(Role::Label, "No camera is connected");
    app.set_network(TestNetwork::metered());
    app.expect(Role::Label, "Photos are uploaded later");
    // What a view reads, read outside one.
    assert!(!big_controls());
    assert!(shows_hint());
    assert!(fade_time() > Duration::ZERO);
    assert!(font_menu().contains(&FontFamily::mono()));
    let _ = (beside, inspector_open);
}
