// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a running app follows the machine's network (section 18.7 of the
//! design, ADR 1174).
//!
//! The network service, netd(8), keeps the state in a file of one line and
//! puts a new file in its place at each change, so the loop waits on the
//! file's folder and the app reads the whole of one state or the next. An
//! app that thinks it is offline: read that file first, then look here.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};

use dukui_platform::Source;
use sysapi::watch::{Changed, Watch};

use crate::log;
use crate::network::Network;

/// The network service's file, replaced whole at each change.
pub(super) const STATE: &str = "/system/live/network/state";

/// The network's state, watched for one app.
#[derive(Default)]
pub(super) struct NetworkWatch {
    file: PathBuf,
    /// The file's name in the folder that is watched.
    watch: Option<(Watch, OsString)>,
    /// The state the file told last.
    network: Network,
}

impl NetworkWatch {
    /// Follows the state in `file`. Where there is no such folder, on a
    /// system without the network service, the machine counts as online for
    /// as long as the app runs.
    pub(super) fn new(file: &Path) -> NetworkWatch {
        let watch = file.parent().zip(file.file_name()).and_then(|(folder, name)| {
            let watch = Watch::new().and_then(|watch| watch.folder(folder).map(|_| watch));
            let watch = watch.inspect_err(|error| {
                log::debug(format_args!("the network's state is not watched: {error}"));
            });
            Some((watch.ok()?, name.to_owned()))
        });
        // Read after the watch began, so no change falls between the two.
        let network = read(file).unwrap_or_default();
        NetworkWatch { file: file.to_owned(), watch, network }
    }

    /// The state it last read.
    pub(super) fn network(&self) -> Network {
        self.network
    }

    /// What the loop waits on for it.
    pub(super) fn source(&self) -> Option<Source<'_>> {
        self.watch.as_ref().map(|(watch, _)| Source::read(watch.as_fd()))
    }

    /// The folder changed. Returns whether the state did.
    pub(super) fn changed(&mut self) -> bool {
        let Some((watch, name)) = &self.watch else { return false };
        let told = match watch.changes() {
            Ok(changes) => changes.iter().any(|change| match change {
                Changed::Of(_, changed) => changed.as_ref() == Some(name),
                Changed::Any => true,
                Changed::Written(_) | Changed::Ended(_) => false,
            }),
            Err(error) => {
                log::info(format_args!("the network's state is no longer watched: {error}"));
                // Nothing would tell the app that the network is back.
                self.watch = None;
                return std::mem::take(&mut self.network) != Network::default();
            }
        };
        let Some(network) = told.then(|| read(&self.file)).flatten() else { return false };
        std::mem::replace(&mut self.network, network) != network
    }
}

/// The state in `file`, or `None` when it cannot be read and the state read
/// before stands. Without the file the network service does not run, and
/// the machine counts as online: nothing would tell the app that it is.
fn read(file: &Path) -> Option<Network> {
    match fs::read_to_string(file) {
        Ok(text) => Some(Network::parse(&text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Some(Network::default()),
        Err(error) => {
            log::info(format_args!("the network's state cannot be read: {error}"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sysapi::poll::wait_readable;

    use super::*;
    use crate::Connectivity;

    /// The network service's folder, gone with the test.
    struct Service(PathBuf);

    impl Service {
        fn new(name: &str) -> Service {
            let folder =
                std::env::temp_dir().join(format!("network-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Service(folder)
        }

        fn file(&self) -> PathBuf {
            self.0.join("state")
        }

        /// Replaces the file as the service does.
        fn says(&self, text: &str) {
            let new = self.0.join("state.new");
            fs::write(&new, text).unwrap();
            fs::rename(new, self.file()).unwrap();
        }
    }

    impl Drop for Service {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Whether the state changed by the time the watch told of something.
    fn hears(watch: &mut NetworkWatch) -> bool {
        let (waited, _) = watch.watch.as_ref().unwrap();
        assert!(wait_readable(waited.as_fd(), Duration::from_secs(10)).unwrap());
        watch.changed()
    }

    #[test]
    fn a_state_put_in_the_files_place_is_heard_and_the_same_one_again_is_not_news() {
        let service = Service::new("replaced");
        service.says("offline\n");
        let mut watch = NetworkWatch::new(&service.file());
        assert_eq!(watch.network().connectivity(), Connectivity::Offline);
        assert!(!watch.changed());
        service.says("online metered\n");
        assert!(hears(&mut watch));
        assert!(watch.network().online());
        assert!(watch.network().metered());
        service.says("online metered\n");
        assert!(!hears(&mut watch));
    }

    #[test]
    fn a_service_that_has_not_written_yet_is_heard_once_it_has() {
        let service = Service::new("late");
        let mut watch = NetworkWatch::new(&service.file());
        assert!(watch.network().online());
        service.says("local\n");
        assert!(hears(&mut watch));
        assert_eq!(watch.network().connectivity(), Connectivity::Local);
        // The service ended.
        fs::remove_file(service.file()).unwrap();
        assert!(hears(&mut watch));
        assert!(watch.network().online());
    }

    #[test]
    fn without_the_service_the_machine_counts_as_online_and_nothing_is_waited_on() {
        let mut watch = NetworkWatch::new(Path::new("/nowhere/network/state"));
        assert!(watch.network().online());
        assert!(watch.source().is_none());
        assert!(!watch.changed());
    }
}
