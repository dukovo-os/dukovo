// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Following a folder with all that is in it: `watch_tree`. It is a
//! [`stream`] of `sysapi::watch::WatchTree`'s gathered changes, which says
//! where to look when one is not told. macOS and Windows, where an app is
//! only shown to its developer, have no such watch.

use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use futures_core::Stream;

use super::{Subscription, stream};
use crate::{Commands, Text, TreeChange};

/// What says which files and folders of the tree are left out.
type LeaveOut = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Sends `make(changes)` when anything in `folder` or the folders in it
/// changes, by any program, but for the files and folders whose paths
/// within `folder` `leave_out` is true of, such as a build's output. What
/// comes in a burst comes together, a tenth of a second after it ends and a
/// second after it began at the latest, each path once. Symbolic links are
/// not followed, and another file system mounted in the folder is not
/// watched.
///
/// The first changes are `TreeChange::Again` of the folder itself, sent as
/// the watching begins, so read the folder then: nothing is missed between
/// the read and the watch. Where the system has no room for more watches,
/// `TreeChange::Unwatched` says which folders to read again when it
/// matters, such as when the window gets the focus, until
/// `TreeChange::Again` names them. After `TreeChange::Gone`, which comes when
/// the folder or one above it is taken away or gets another name, nothing
/// more is sent.
///
/// `leave_out` runs on the pool for files, once or more for each name that
/// changes, so it goes by the path and by what it owns, and reads no files.
///
/// Two are the same when they follow one folder. To leave other things out,
/// give each set of rules its own `.key((folder, rules))`.
///
/// ```ignore
/// subscriptions![watch_tree(
///     &self.folder,
///     |path| path.ends_with("target"),
///     BrowserCommand::Changed,
/// )]
/// ```
pub fn watch_tree<C: Commands>(
    folder: impl Into<PathBuf>,
    leave_out: impl Fn(&Path) -> bool + Send + Sync + 'static,
    make: impl Fn(Vec<TreeChange>) -> C + 'static,
) -> Subscription<C> {
    let folder = folder.into();
    let leave_out: LeaveOut = Arc::new(leave_out);
    let key = ("watch_tree", folder.clone());
    stream(key, move || connect(folder.clone(), leave_out.clone())).map(make)
}

/// The changes of the tree at `folder`, as a stream that has begun.
async fn connect(folder: PathBuf, leave_out: LeaveOut) -> Result<Changes, Text> {
    let next = Box::pin(first(folder, leave_out));
    Ok(Changes { next: Some(next) })
}

/// The next changes, and what gives those after them.
type Next = Pin<Box<dyn Future<Output = (Vec<TreeChange>, Option<Tree>)> + Send>>;

/// The tree's changes, one gathering at a time.
struct Changes {
    next: Option<Next>,
}

impl Stream for Changes {
    type Item = Vec<TreeChange>;

    fn poll_next(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Vec<TreeChange>>> {
        let Some(next) = &mut self.next else { return Poll::Ready(None) };
        let (changes, tree) = ready!(next.as_mut().poll(context));
        self.next = tree.map(|tree| Box::pin(later(tree)) as Next);
        Poll::Ready(Some(changes))
    }
}

/// All of the folder is to be looked at, and nothing more will be told.
fn blind(why: &dyn fmt::Display) -> (Vec<TreeChange>, Option<Tree>) {
    crate::log::debug(format_args!("a tree of folders is not watched: {why}"));
    (vec![TreeChange::Unwatched(PathBuf::new())], None)
}

#[cfg(any(target_os = "linux", target_os = "radix"))]
type Tree = sysapi::watch::AsyncWatchTree;

/// Sets the watches, off the runtime's own threads, as a large tree takes
/// a while to list.
#[cfg(any(target_os = "linux", target_os = "radix"))]
async fn first(folder: PathBuf, leave_out: LeaveOut) -> (Vec<TreeChange>, Option<Tree>) {
    let made = crate::file::on_pool(move || {
        sysapi::watch::WatchTree::new(&folder, move |path| leave_out(path))
    })
    .await;
    match made.and_then(sysapi::watch::AsyncWatchTree::new) {
        Ok(tree) => (vec![TreeChange::Again(PathBuf::new())], Some(tree)),
        Err(error) => blind(&error),
    }
}

#[cfg(any(target_os = "linux", target_os = "radix"))]
async fn later(mut tree: Tree) -> (Vec<TreeChange>, Option<Tree>) {
    loop {
        if let Err(error) = tree.ready().await {
            return blind(&error);
        }
        // A folder that comes with thousands in it takes a while to list.
        let changes;
        (tree, changes) = crate::file::on_pool(move || {
            let changes = tree.changes();
            (tree, changes)
        })
        .await;
        match changes {
            Ok(changes) if changes.is_empty() => {}
            Ok(changes) => return (changes, Some(tree)),
            Err(error) => return blind(&error),
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "radix")))]
type Tree = std::convert::Infallible;

#[cfg(not(any(target_os = "linux", target_os = "radix")))]
async fn first(_: PathBuf, _: LeaveOut) -> (Vec<TreeChange>, Option<Tree>) {
    blind(&"this system has no watches of folders")
}

#[cfg(not(any(target_os = "linux", target_os = "radix")))]
async fn later(tree: Tree) -> (Vec<TreeChange>, Option<Tree>) {
    match tree {}
}

#[cfg(all(test, any(target_os = "linux", target_os = "radix")))]
mod tests {
    use std::fs;
    use std::future::poll_fn;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_first_changes_ask_for_a_look_and_later_ones_name_paths() {
        let folder = std::env::temp_dir().join(format!("watch-tree-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("src")).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut changes = connect(folder.clone(), Arc::new(|_| false)).await.unwrap();
            let mut next = async || {
                let next = poll_fn(|context| Pin::new(&mut changes).poll_next(context));
                tokio::time::timeout(Duration::from_secs(20), next).await.expect("told").unwrap()
            };
            assert_eq!(next().await, [TreeChange::Again(PathBuf::new())]);
            fs::write(folder.join("src/plans"), "one").unwrap();
            assert_eq!(next().await, [TreeChange::Path("src/plans".into())]);
        });
        fs::remove_dir_all(&folder).unwrap();
    }
}
