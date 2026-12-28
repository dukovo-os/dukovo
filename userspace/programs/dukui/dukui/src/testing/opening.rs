// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening files and links with the app in a test (section 7.7 of the
//! design): the app is asked as a launch asks it, its first one if the
//! test has not started it yet.

use std::ffi::OsString;

use super::{TestApp, TestFile};
use crate::launch::{self, Request};
use crate::opened::Opened;
use crate::{FileRef, Origin, Url};

impl TestApp {
    /// Opens `files` with the app in one request, as the person does from
    /// Files or on the command line: they reach `App::opens_files` or
    /// `App::on_open`. An app the test has not started starts with them.
    ///
    /// A document's file is read while its window shows already, so a test
    /// that looks at what is in it calls [`TestApp::settle`] first.
    pub fn open_files<'a>(&mut self, files: impl IntoIterator<Item = &'a TestFile>) {
        let files = files.into_iter().map(|file| FileRef::chosen(file.path().to_owned())).collect();
        self.open(Opened { files, ..Opened::default() }, Origin::Person);
    }

    /// Opens `file` with the app at its line `line`, as `--line N` does.
    pub fn open_file_at(&mut self, file: &TestFile, line: u32) {
        let files = vec![FileRef::chosen(file.path().to_owned())];
        let opened = Opened { files, ..Opened::default() };
        self.request(Request { opened, line: Some(line), ..Request::default() });
    }

    /// Opens the link `address` with the app, as one that was followed in
    /// another program by `by`: [`Origin::Person`]; a client, whose mark what
    /// the app then changes carries; or [`Origin::App`], for an app that
    /// opened it with no press of the person's. An app the test has not
    /// started starts with it.
    ///
    /// # Panics
    ///
    /// When `address` is no address.
    pub fn open_link(&mut self, address: &str, by: Origin) {
        self.follow(address, None, by);
    }

    /// As [`TestApp::open_link`], in the app with the ID `app`, which
    /// [`Opened::sender`] names.
    ///
    /// # Panics
    ///
    /// When `address` is no address.
    pub fn open_link_from(&mut self, app: &str, address: &str, by: Origin) {
        self.follow(address, Some(app.to_owned()), by);
    }

    fn follow(&mut self, address: &str, sender: Option<String>, by: Origin) {
        let link: Url = address.parse().unwrap_or_else(|why| panic!("{address:?} is {why}"));
        let links = if launch::is_refused_link(address) { Vec::new() } else { vec![link] };
        self.open(Opened { links, sender, ..Opened::default() }, by);
    }

    /// Starts the app as a command line with `arguments` does, its first
    /// start or one while it runs: a name is a file, and an address a link.
    pub fn launch_with<A: Into<OsString>>(&mut self, arguments: impl IntoIterator<Item = A>) {
        let opened = launch::opened(arguments.into_iter().map(Into::into));
        self.open(opened, Origin::Person);
    }

    /// Starts the app once more with nothing to open, as the person does
    /// whose app runs already.
    pub fn launch_again(&mut self) {
        self.start();
        self.open(Opened::default(), Origin::Person);
    }

    /// Asks the app to open `opened`, on behalf of `by`.
    pub(super) fn open(&mut self, opened: Opened, by: Origin) {
        self.request(Request { opened, by, ..Request::default() });
    }

    fn request(&mut self, request: Request) {
        if self.waiting.is_some() {
            self.asked = Some(request);
            self.start();
        } else {
            self.engine_mut().host.open_request(request);
        }
        self.show();
    }
}
