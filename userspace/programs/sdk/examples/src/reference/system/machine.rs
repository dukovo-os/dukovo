// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the machine and the person's settings say, by a camera's window.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::system::{
    accessibility, idiom, locale, network, power, size_class, supports, window_is_open,
};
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
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    // ANCHOR: SystemEvent
    fn subscriptions(&self) -> Subscriptions<CameraCommand> {
        Subscriptions::none().add(dukui::system::events(CameraCommand::System))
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
    let power = power();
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
    let network = network();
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
    (!supports(Feature::Camera)).then(|| text(t!("camera-missing")).into_element())
}
// ANCHOR_END: Feature
// ANCHOR_END: supports

// ANCHOR: locale
fn locale_line() -> Text {
    t!("camera-language", tag = locale().to_string())
}
// ANCHOR_END: locale

// ANCHOR: size_class
// ANCHOR: SizeClass
/// Whether the controls go beside the picture or under it.
fn beside() -> bool {
    size_class() != SizeClass::Compact
}
// ANCHOR_END: SizeClass
// ANCHOR_END: size_class

// ANCHOR: idiom
// ANCHOR: Idiom
/// Bigger controls for a person on the couch.
fn big_controls() -> bool {
    idiom() == Idiom::Couch
}
// ANCHOR_END: Idiom
// ANCHOR_END: idiom

// ANCHOR: accessibility
fn fade_time() -> Duration {
    if accessibility().reduce_motion() { Duration::ZERO } else { Duration::from_millis(200) }
}
// ANCHOR_END: accessibility

// ANCHOR: window_is_open
fn inspector_open(camera: &Camera) -> bool {
    camera.inspector.is_some_and(window_is_open)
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
    assert!(fade_time() > Duration::ZERO);
    let _ = (beside, inspector_open);
}
