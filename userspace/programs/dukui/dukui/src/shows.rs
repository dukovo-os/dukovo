// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether this program could open a window here, for a `main` that has
//! another way to be used, as a game that also plays in a terminal has
//! (`terminal` of `[app]` in bundle.toml(5)).
//!
//! The answer is read from the environment and the file system alone, so it
//! neither opens a connection nor waits. When it says yes and the window
//! still does not open, [`App::launch`](crate::App::launch) says why.

use std::ffi::OsString;

/// Whether this program could open a window here: a display it may use is
/// there. It opens nothing and does not wait.
///
/// ```no_run
/// # fn play_in_text() {}
/// # fn window() -> dukui::Result { Ok(()) }
/// let text = std::env::args().any(|word| word == "--text");
/// if text || !dukui::can_show_windows() {
///     play_in_text();
/// } else {
///     window()?;
/// }
/// # Ok::<(), dukui::Error>(())
/// ```
#[must_use]
pub fn can_show_windows() -> bool {
    // `dukovo preview` shows the windows itself, and `dukovo check` has
    // none to show.
    #[cfg(feature = "preview")]
    if let Some(mode) = std::env::var_os(dukui_host::report::MODE) {
        if mode == dukui_host::report::LIVE {
            return true;
        }
        if mode == dukui_host::report::NO_WINDOW {
            return false;
        }
    }
    here(|name| std::env::var_os(name))
}

/// Of a program that runs on a Dukovo's desktop: whether `var`, its
/// environment, names the desktop's socket, and it is there. A socket that
/// was handed to the program already is a display too.
#[cfg(any(target_os = "radix", feature = "wayland"))]
fn here(var: impl Fn(&str) -> Option<OsString>) -> bool {
    named_desktop(&var)
}

/// Of a program on the developer's own computer, which shows a window only
/// with the feature `window`, in a debug build: whether there is a desktop
/// of that system to show it on.
#[cfg(not(any(target_os = "radix", feature = "wayland")))]
fn here(var: impl Fn(&str) -> Option<OsString>) -> bool {
    let native = cfg!(all(feature = "window", debug_assertions, not(target_os = "macos")));
    let desktop = || ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|name| set(&var, name));
    native && (cfg!(windows) || desktop())
}

#[cfg(not(any(target_os = "radix", feature = "wayland")))]
fn set(var: &impl Fn(&str) -> Option<OsString>, name: &str) -> bool {
    var(name).is_some_and(|value| !value.is_empty())
}

/// Whether `var` names a desktop's socket that is there: `WAYLAND_DISPLAY`,
/// a whole path or a name in `XDG_RUNTIME_DIR`, as the toolkit reads them.
#[cfg(any(test, target_os = "radix", feature = "wayland"))]
fn named_desktop(var: &impl Fn(&str) -> Option<OsString>) -> bool {
    use std::os::unix::fs::FileTypeExt;
    use std::path::Path;

    if var("WAYLAND_SOCKET").is_some_and(|descriptor| !descriptor.is_empty()) {
        return true;
    }
    let Some(named) = var("WAYLAND_DISPLAY").filter(|named| !named.is_empty()) else {
        return false;
    };
    let named = Path::new(&named);
    let socket = if named.is_absolute() {
        named.to_path_buf()
    } else {
        let Some(folder) = var("XDG_RUNTIME_DIR") else { return false };
        let folder = Path::new(&folder);
        if !folder.is_absolute() {
            return false;
        }
        folder.join(named)
    };
    std::fs::metadata(socket).is_ok_and(|found| found.file_type().is_socket())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::path::Path;

    use super::*;

    #[test]
    fn a_window_can_open_only_where_the_named_desktop_is() {
        let folder = std::env::temp_dir().join(format!("dukui-shows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("wayland-7");
        let _listening = UnixListener::bind(&socket).unwrap();
        std::fs::write(folder.join("a-file"), "").unwrap();
        let shows = |said: &[(&str, &Path)]| {
            named_desktop(&|name: &str| {
                said.iter().find(|(n, _)| *n == name).map(|(_, value)| value.into())
            })
        };
        let runtime = ("XDG_RUNTIME_DIR", folder.as_path());
        assert!(shows(&[("WAYLAND_DISPLAY", &socket)]));
        assert!(shows(&[("WAYLAND_DISPLAY", Path::new("wayland-7")), runtime]));
        assert!(shows(&[("WAYLAND_SOCKET", Path::new("5"))]));
        assert!(!shows(&[]));
        assert!(!shows(&[("WAYLAND_DISPLAY", Path::new(""))]));
        assert!(!shows(&[("WAYLAND_DISPLAY", Path::new("wayland-7"))]));
        assert!(!shows(&[("WAYLAND_DISPLAY", Path::new("wayland-8")), runtime]));
        assert!(!shows(&[("WAYLAND_DISPLAY", &folder.join("a-file"))]));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
